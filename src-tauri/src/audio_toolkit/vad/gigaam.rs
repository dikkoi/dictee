use std::ffi::c_void;
use std::ops::Range;
use std::os::windows::ffi::OsStrExt;
use std::ptr::{null, NonNull};

use anyhow::{ensure, Context, Result};
use windows::core::{PCSTR, PCWSTR};
use windows::Win32::Foundation::{FreeLibrary, HMODULE};
use windows::Win32::System::LibraryLoader::{
    GetModuleHandleExW, GetProcAddress, LoadLibraryExW, GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS,
    GET_MODULE_HANDLE_EX_FLAG_PIN, LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR, LOAD_LIBRARY_SEARCH_SYSTEM32,
};

use super::{check_whole_frames, SpeechScorer, VadFrame, VoiceActivityDetector};

// The fork's live endpoint path scores a 3.2 s rolling window every 160 ms.
const FRAME: usize = 2_560;
const WINDOW: usize = FRAME * 20;
const STEP_MS: usize = 40;
const SCORES_PER_FRAME: usize = 4;
const SPEECH: f32 = 0.5;
const SILENCE: f32 = 0.35;

#[repr(C)]
struct Span {
    start: usize,
    end: usize,
}

type Close = unsafe extern "C" fn(*mut c_void);
type Score = unsafe extern "C" fn(*mut c_void, *const f32, usize, *mut f32, usize) -> i32;
type Segments = unsafe extern "C" fn(*mut c_void, *const f32, usize, *mut *const Span) -> i32;

struct Library(HMODULE);

impl Drop for Library {
    fn drop(&mut self) {
        let _ = unsafe { FreeLibrary(self.0) };
    }
}

pub struct GigaamVad {
    handle: NonNull<c_void>,
    close: Close,
    score_window: Score,
    segments: Segments,
    _library: Library,
    window: Vec<f32>,
    speech: bool,
    quiet_tail_ms: usize,
}

// The native context has no thread affinity. Only &mut self reaches it, just
// as with the other capture scorers; shared access reads Rust-owned counters.
unsafe impl Send for GigaamVad {}
unsafe impl Sync for GigaamVad {}

impl GigaamVad {
    pub fn new(app: &tauri::AppHandle) -> Result<Self> {
        let dir = crate::storage::audio_cpp_dir()?;
        let wide = |path: &std::path::Path| -> Vec<u16> {
            path.as_os_str().encode_wide().chain([0]).collect()
        };
        let dll = wide(&dir.join("gigaam_vad.dll"));
        let model = wide(&crate::storage::audio_cpp_weights(app, crate::storage::GIGAAM_VAD_WEIGHTS)?);
        // Both UTF-16 paths are absolute and nul-terminated.
        let library = Library(
            unsafe {
                LoadLibraryExW(
                    PCWSTR(dll.as_ptr()),
                    None,
                    LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_SYSTEM32,
                )
            }
            .context("Could not load GigaAM VAD library")?,
        );
        let symbol = |name: &std::ffi::CStr| {
            unsafe { GetProcAddress(library.0, PCSTR(name.as_ptr().cast())) }
                .with_context(|| format!("Missing GigaAM VAD function {name:?}"))
        };
        // Signatures match the pinned bridge's extern "C" exports.
        let open: unsafe extern "C" fn(*const u16) -> *mut c_void =
            unsafe { std::mem::transmute(symbol(c"dictee_vad_open")?) };
        let close: Close = unsafe { std::mem::transmute(symbol(c"dictee_vad_close")?) };
        let score_window: Score = unsafe { std::mem::transmute(symbol(c"dictee_vad_score")?) };
        let segments: Segments = unsafe { std::mem::transmute(symbol(c"dictee_vad_segments")?) };
        let handle = NonNull::new(unsafe { open(model.as_ptr()) })
            .context("Could not open gigaam-v4-vad.gguf")?;
        // Native ggml/OpenMP runtime state outlives an individual detector.
        // Keep its code mapped when capture and file jobs drop their handles.
        let mut pinned = HMODULE::default();
        if let Err(error) = unsafe {
            GetModuleHandleExW(
                GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_PIN,
                PCWSTR(open as *const u16),
                &mut pinned,
            )
        } {
            unsafe { close(handle.as_ptr()) };
            return Err(error).context("Could not pin the GigaAM VAD library");
        }
        Ok(Self {
            handle,
            close,
            score_window,
            segments,
            _library: library,
            window: vec![0.0; WINDOW],
            speech: false,
            quiet_tail_ms: 0,
        })
    }

    pub fn file_segments(&mut self, audio: &[f32]) -> Result<Vec<Range<usize>>> {
        if audio.is_empty() {
            return Ok(Vec::new());
        }
        let mut spans = null();
        let count = unsafe {
            (self.segments)(
                self.handle.as_ptr(),
                audio.as_ptr(),
                audio.len(),
                &mut spans,
            )
        };
        ensure!(count >= 0, "GigaAM VAD could not segment the file");
        if count == 0 {
            return Ok(Vec::new());
        }
        ensure!(!spans.is_null(), "GigaAM VAD returned no segment data");
        // The bridge owns the array until the next call. Copy all entries now.
        let spans = unsafe { std::slice::from_raw_parts(spans, count as usize) };
        spans
            .iter()
            .map(|span| {
                ensure!(
                    span.start < span.end && span.end <= audio.len(),
                    "Invalid GigaAM VAD segment"
                );
                Ok(span.start..span.end)
            })
            .collect()
    }

    fn score_frame(&mut self, frame: &[f32]) -> Result<f32> {
        self.window.copy_within(FRAME.., 0);
        self.window[WINDOW - FRAME..].copy_from_slice(frame);
        let mut scores = [0.0_f32; WINDOW / 640 + 1];
        let count = unsafe {
            (self.score_window)(
                self.handle.as_ptr(),
                self.window.as_ptr(),
                self.window.len(),
                scores.as_mut_ptr(),
                scores.len(),
            )
        };
        ensure!(
            count >= SCORES_PER_FRAME as i32 && count as usize <= scores.len(),
            "GigaAM VAD did not return enough scores"
        );
        let scores = &scores[..count as usize];
        self.quiet_tail_ms = scores.iter().rev().take_while(|&&p| p < SILENCE).count() * STEP_MS;
        Ok(scores[scores.len() - SCORES_PER_FRAME..]
            .iter()
            .copied()
            .fold(0.0, f32::max))
    }
}

impl Drop for GigaamVad {
    fn drop(&mut self) {
        unsafe { (self.close)(self.handle.as_ptr()) };
    }
}

impl VoiceActivityDetector for GigaamVad {
    fn push_frame<'a>(&'a mut self, frame: &'a [f32]) -> Result<VadFrame<'a>> {
        ensure!(
            frame.len() == FRAME,
            "GigaAM VAD requires one {FRAME}-sample frame"
        );
        let probability = self.score_frame(frame)?;
        self.speech = probability >= if self.speech { SILENCE } else { SPEECH };
        Ok(if self.speech {
            VadFrame::Speech(frame)
        } else {
            VadFrame::Noise
        })
    }

    fn frame_samples(&self) -> usize {
        FRAME
    }

    fn endpoint_ready(&self) -> bool {
        // Same endpoint silence as the fork's live GigaAM VAD comparison.
        self.quiet_tail_ms >= 500
    }

    fn reset(&mut self) {
        self.window.fill(0.0);
        self.speech = false;
        self.quiet_tail_ms = 0;
    }
}

impl SpeechScorer for GigaamVad {
    fn score(&mut self, frames: &[f32]) -> Result<Vec<f32>> {
        check_whole_frames(frames, FRAME)?;
        frames
            .chunks_exact(FRAME)
            .map(|frame| self.score_frame(frame))
            .collect()
    }
}
