//! Windows audio.cpp C ABI adapter. All handles stay on the worker thread.

use super::{write_message, DeviceSelector, Incoming, LoadedInfo, Request, Response};
use std::ffi::{c_char, c_void, CStr, CString};
use std::fs::File;
use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use std::ptr::null_mut;
use std::sync::mpsc::Receiver;
use transcribe_cpp::{Capabilities, StreamText, StreamUpdate, TimestampKind, Transcript, Word};
use windows::core::{PCSTR, PCWSTR};
use windows::Win32::System::LibraryLoader::{
    GetProcAddress, LoadLibraryExW, LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR, LOAD_LIBRARY_SEARCH_SYSTEM32,
};

type Handle = *mut c_void;
type Status = i32;
type SetRequestOption = unsafe extern "C" fn(Handle, *const c_char, *const c_char) -> Status;
type WordCount = unsafe extern "C" fn(Handle) -> usize;
type ReadWord =
    unsafe extern "C" fn(Handle, usize, *mut *const c_char, *mut i64, *mut i64, *mut f32) -> Status;
const TEXT_NOT_AVAILABLE: Status = 7;

#[repr(C)]
struct Backend {
    name: *const c_char,
    device: i32,
    threads: i32,
}

macro_rules! api {
    ($($name:ident: ($($arg:ty),*) -> $ret:ty),+ $(,)?) => {
        struct Api {
            $($name: unsafe extern "C" fn($($arg),*) -> $ret,)+
            word_api: Option<(SetRequestOption, WordCount, ReadWord)>,
        }
        impl Api {
            fn load(path: &Path) -> Result<Self, String> {
                let path: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
                // The path is absolute and the library lives with its own dependencies.
                // Keep the library loaded for this worker's lifetime.
                unsafe {
                    let library = LoadLibraryExW(PCWSTR(path.as_ptr()), None,
                        LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_SYSTEM32)
                        .map_err(|e| format!("Could not load audio.cpp: {e}"))?;
                    Ok(Self {
                        $($name: std::mem::transmute::<_, unsafe extern "C" fn($($arg),*) -> $ret>(
                            GetProcAddress(library, PCSTR(concat!("audiocpp_", stringify!($name), "\0").as_ptr()))
                                .ok_or_else(|| format!("Missing audio.cpp symbol: {}", stringify!($name)))?
                        )),+
                        ,word_api: (|| Some((
                            std::mem::transmute::<_, SetRequestOption>(GetProcAddress(library, PCSTR(c"audiocpp_request_set_option".as_ptr().cast()))?),
                            std::mem::transmute::<_, WordCount>(GetProcAddress(library, PCSTR(c"audiocpp_result_word_count".as_ptr().cast()))?),
                            std::mem::transmute::<_, ReadWord>(GetProcAddress(library, PCSTR(c"audiocpp_result_word".as_ptr().cast()))?),
                        )))(),
                    })
                }
            }
        }
    }
}

api! {
    abi_version: () -> u32,
    last_error: () -> *const c_char,
    registry_create: (*const c_char, *mut Handle) -> Status,
    model_load: (Handle, *const c_char, Handle, Handle, *mut Handle) -> Status,
    session_create: (Handle, *const c_char, *const c_char, *const Backend, Handle, *mut Handle) -> Status,
    options_create: () -> Handle,
    options_set: (Handle, *const c_char, *const c_char) -> Status,
    options_free: (Handle) -> (),
    request_create: () -> Handle,
    request_set_audio: (Handle, *const f32, usize, i32, i32) -> Status,
    request_free: (Handle) -> (),
    session_run: (Handle, Handle, *mut Handle) -> Status,
    stream_start: (Handle, Handle) -> Status,
    stream_push: (Handle, *const f32, usize, i32, i32, i64, *mut Handle) -> Status,
    stream_finish: (Handle, *mut Handle) -> Status,
    stream_reset: (Handle) -> Status,
    event_as_result: (Handle) -> Handle,
    event_free: (Handle) -> (),
    result_text: (Handle, *mut *const c_char, *mut *const c_char) -> Status,
    result_free: (Handle) -> (),
}

impl Api {
    fn check(&self, status: Status) -> Result<(), String> {
        if status == 0 {
            return Ok(());
        }
        let detail = unsafe { (self.last_error)() };
        if detail.is_null() {
            return Err(format!("audio.cpp returned status {status}"));
        }
        Err(unsafe { CStr::from_ptr(detail) }
            .to_string_lossy()
            .into_owned())
    }

    fn text(&self, result: Handle) -> Result<Option<String>, String> {
        let mut text = std::ptr::null();
        let status = unsafe { (self.result_text)(result, &mut text, null_mut()) };
        if status == TEXT_NOT_AVAILABLE {
            return Ok(None);
        }
        self.check(status)?;
        Ok(Some(
            unsafe { CStr::from_ptr(text) }
                .to_string_lossy()
                .into_owned(),
        ))
    }

    fn words(&self, result: Handle, text: &str, samples: usize) -> Option<Vec<Word>> {
        let (_, count, read) = self.word_api?;
        let mut words = Vec::new();
        let mut previous_end = 0;
        for index in 0..unsafe { count(result) } {
            let (mut word, mut start, mut end) = (std::ptr::null(), 0, 0);
            self.check(unsafe { read(result, index, &mut word, &mut start, &mut end, null_mut()) })
                .ok()?;
            if word.is_null()
                || start < 0
                || end / 16 <= start / 16
                || end < previous_end
                || end > samples as i64
            {
                return None;
            }
            words.push(Word {
                text: unsafe { CStr::from_ptr(word) }.to_str().ok()?.to_owned(),
                t0_ms: start / 16,
                t1_ms: end / 16,
                ..Word::default()
            });
            previous_end = end;
        }
        words
            .iter()
            .map(|word| word.text.as_str())
            .eq(text.split_whitespace())
            .then_some(words)
    }
}

struct Engine {
    api: Api,
    offline: Handle,
    streaming: Handle,
    stream: Option<StreamState>,
}

#[derive(Default)]
struct StreamState {
    samples: i64,
    revision: i32,
    text: String,
}

impl Engine {
    fn load(
        path: &Path,
        library: &Path,
        device: i32,
        cpu: bool,
        context_ms: u16,
    ) -> Result<Self, String> {
        let api = Api::load(library)?;
        if unsafe { (api.abi_version)() } >> 8 != 5 {
            return Err("Expected audio.cpp C API version 0.5.x".into());
        }
        let model_path =
            CString::new(path.to_str().ok_or("Invalid GGUF path")?).map_err(|e| e.to_string())?;
        let mut registry = null_mut();
        let mut model = null_mut();
        let mut offline = null_mut();
        let mut streaming = null_mut();
        let context = match context_ms {
            160 => c"160",
            320 => c"320",
            640 => c"640",
            _ => return Err("Invalid GigaAM streaming context".into()),
        };
        let backend = Backend {
            name: if cpu { c"cpu" } else { c"vulkan" }.as_ptr(),
            device,
            threads: 4,
        };
        // Worker exits on unload. The process owns these long-lived handles.
        unsafe {
            api.check((api.registry_create)(std::ptr::null(), &mut registry))?;
            api.check((api.model_load)(
                registry,
                model_path.as_ptr(),
                null_mut(),
                null_mut(),
                &mut model,
            ))?;
            api.check((api.session_create)(
                model,
                c"asr".as_ptr(),
                c"offline".as_ptr(),
                &backend,
                null_mut(),
                &mut offline,
            ))?;
            let options = (api.options_create)();
            let opened = api
                .check((api.options_set)(
                    options,
                    c"gigaam_asr.future_context_ms".as_ptr(),
                    context.as_ptr(),
                ))
                .and_then(|()| {
                    api.check((api.session_create)(
                        model,
                        c"asr".as_ptr(),
                        c"streaming".as_ptr(),
                        &backend,
                        options,
                        &mut streaming,
                    ))
                });
            (api.options_free)(options);
            opened?;
        }
        Ok(Self {
            api,
            offline,
            streaming,
            stream: None,
        })
    }

    fn run(&self, pcm: &[f32], timestamps: TimestampKind) -> Result<Response, String> {
        unsafe {
            let request = (self.api.request_create)();
            let mut result = null_mut();
            let requested = matches!(timestamps, TimestampKind::Word)
                && self.api.word_api.is_some_and(|(set, _, _)| {
                    set(request, c"return_timestamps".as_ptr(), c"true".as_ptr()) == 0
                });
            let text = self
                .api
                .check((self.api.request_set_audio)(
                    request,
                    pcm.as_ptr(),
                    pcm.len(),
                    16000,
                    1,
                ))
                .and_then(|()| {
                    self.api
                        .check((self.api.session_run)(self.offline, request, &mut result))
                })
                .and_then(|()| self.api.text(result));
            let response = text.map(|text| {
                let text = text.unwrap_or_default();
                let words = if requested {
                    self.api.words(result, &text, pcm.len()).unwrap_or_default()
                } else {
                    Vec::new()
                };
                Response::Transcript(Transcript {
                    raw_text: text.clone(),
                    text,
                    words,
                    ..Default::default()
                })
            });
            (self.api.request_free)(request);
            (self.api.result_free)(result);
            response
        }
    }

    fn feed(&mut self, pcm: &[f32]) -> Result<Response, String> {
        let state = self.stream.as_mut().ok_or("No active audio.cpp stream")?;
        let mut event = null_mut();
        self.api.check(unsafe {
            (self.api.stream_push)(
                self.streaming,
                pcm.as_ptr(),
                pcm.len(),
                16000,
                1,
                state.samples,
                &mut event,
            )
        })?;
        state.samples += pcm.len() as i64;
        let mut text = None;
        if !event.is_null() {
            let result = self.api.text(unsafe { (self.api.event_as_result)(event) });
            unsafe { (self.api.event_free)(event) };
            if let Some(result) = result?.filter(|result| *result != state.text) {
                state.text = result.clone();
                state.revision += 1;
                text = Some(StreamText {
                    full: result.clone(),
                    tentative: result,
                    ..Default::default()
                });
            }
        }
        Ok(Response::Fed {
            update: StreamUpdate {
                result_changed: text.is_some(),
                tentative_changed: text.is_some(),
                revision: state.revision,
                input_received_ms: state.samples / 16,
                ..Default::default()
            },
            text,
        })
    }

    fn handle(&mut self, request: Request, pcm: &[f32]) -> Result<Response, String> {
        match request {
            Request::Run { options } if self.stream.is_none() => self.run(pcm, options.timestamps),
            Request::StreamBegin { .. } if self.stream.is_none() => {
                self.api
                    .check(unsafe { (self.api.stream_start)(self.streaming, null_mut()) })?;
                self.stream = Some(StreamState::default());
                Ok(Response::Ok)
            }
            Request::Feed => self.feed(pcm),
            Request::Finalize { .. } => {
                let state = self.stream.take().ok_or("No active audio.cpp stream")?;
                let mut result = null_mut();
                let text = self
                    .api
                    .check(unsafe { (self.api.stream_finish)(self.streaming, &mut result) })
                    .and_then(|()| self.api.text(result));
                unsafe { (self.api.result_free)(result) };
                let text = text?.unwrap_or_default();
                Ok(Response::Finalized {
                    update: StreamUpdate {
                        result_changed: true,
                        committed_changed: true,
                        is_final: true,
                        revision: state.revision + 1,
                        input_received_ms: state.samples / 16,
                        audio_committed_ms: state.samples / 16,
                        ..Default::default()
                    },
                    text: StreamText {
                        full: text.clone(),
                        committed: text,
                        tentative: String::new(),
                    },
                    language: None,
                })
            }
            Request::StreamReset => {
                self.stream = None;
                self.api
                    .check(unsafe { (self.api.stream_reset)(self.streaming) })?;
                Ok(Response::Ok)
            }
            _ => Err("Unexpected request for audio.cpp".into()),
        }
    }
}

pub(super) fn serve(requests: Receiver<Incoming>, mut output: File) -> i32 {
    let mut engine = None;
    while let Ok(Incoming { request, pcm }) = requests.recv() {
        let response = match request {
            Request::Hello { .. } => Ok(Response::Hello { devices: None }),
            Request::Load {
                path,
                backend,
                device:
                    DeviceSelector::AudioCpp {
                        library,
                        device,
                        context_ms,
                    },
            } if engine.is_none() => {
                let cpu = backend == transcribe_cpp::Backend::Cpu;
                Engine::load(&path, &library, device, cpu, context_ms.unwrap_or(640)).map(
                    |loaded| {
                        let max_timestamp_kind = if loaded.api.word_api.is_some() {
                            TimestampKind::Word
                        } else {
                            TimestampKind::None
                        };
                        engine = Some(loaded);
                        Response::Loaded(LoadedInfo {
                            arch: "gigaam".into(),
                            variant: "v4-rnnt".into(),
                            backend: if cpu { "cpu" } else { "vulkan" }.into(),
                            device: if cpu {
                                "CPU".into()
                            } else {
                                format!("Vulkan {device}")
                            },
                            on_gpu: !cpu,
                            capabilities: Capabilities {
                                native_sample_rate: 16000,
                                languages: vec!["ru".into(), "en".into()],
                                translate_target_languages: Vec::new(),
                                max_timestamp_kind,
                                supports_language_detect: false,
                                supports_translate: false,
                                supports_streaming: true,
                                supports_spec_decode: false,
                                max_audio_ms: 0,
                            },
                            supports_initial_prompt: false,
                            supports_long_form: false,
                            supports_vocabulary: false,
                        })
                    },
                )
            }
            other => match engine.as_mut() {
                Some(loaded) => loaded.handle(other, &pcm),
                None => Err("No audio.cpp model loaded".into()),
            },
        };
        if write_message(&mut output, &response.unwrap_or_else(Response::Error), None).is_err() {
            return 1;
        }
    }
    0
}
