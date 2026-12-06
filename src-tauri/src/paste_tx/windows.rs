//! Windows reliable paste.
//!
//! Publishes the transcript as a *delayed-render* clipboard format
//! (`SetClipboardData(CF_UNICODETEXT, NULL)`) owned by a hidden message-only
//! window. Windows sends the owner `WM_RENDERFORMAT` when a consumer actually
//! requests the data — that message is the read receipt. The previous
//! clipboard contents (snapshotted with full format fidelity) are restored
//! once receipts go quiet (see `paste_tx::evaluate`), guarded by the clipboard
//! owner so we never clobber a newer user copy.
//!
//! Threading: clipboard ownership and delayed rendering are per-thread and
//! need a message pump, so the whole transaction lives on a dedicated worker
//! thread. After sending the paste chord, the regular mode waits for
//! restoration. The reliable mode waits for a read on the worker.

use std::sync::{
    atomic::{AtomicUsize, Ordering},
    mpsc::Sender,
    Arc, Mutex, Once,
};
use std::thread;
use std::time::{Duration, Instant};

use log::{error, info, warn};
use tauri::Manager;
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{
    SetLastError, ERROR_SUCCESS, HANDLE, HGLOBAL, HINSTANCE, HWND, LPARAM, LRESULT, WPARAM,
};

use super::{evaluate, send_chord, TxState, WaitDecision, CHORD_HOLD_MS};
use crate::clipboard::send_return_key;
use crate::input::EnigoState;
use crate::notices::{self, Notice, NoticeCode, NoticeSource};
use crate::settings::{AutoSubmitKey, ClipboardHandling, PasteMethod};
use windows::Win32::Foundation::GlobalFree;
use windows::Win32::Graphics::Gdi::{DeleteObject, HGDIOBJ};
use windows::Win32::System::Com::{CoTaskMemFree, DATADIR_GET, FORMATETC, TYMED_HGLOBAL};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, EnumClipboardFormats, GetClipboardData, GetClipboardOwner,
    GetClipboardSequenceNumber, IsClipboardFormatAvailable, OpenClipboard,
    RegisterClipboardFormatW, SetClipboardData,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Memory::{
    GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock, GMEM_MOVEABLE,
};
use windows::Win32::System::Ole::{
    OleGetClipboard, OleInitialize, OleUninitialize, CF_BITMAP, CF_DSPBITMAP, CF_DSPENHMETAFILE,
    CF_DSPMETAFILEPICT, CF_DSPTEXT, CF_ENHMETAFILE, CF_LOCALE, CF_METAFILEPICT, CF_OEMTEXT,
    CF_OWNERDISPLAY, CF_PALETTE, CF_TEXT, CF_UNICODETEXT,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CopyImage, CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetMessageW,
    GetWindowLongPtrW, KillTimer, PostQuitMessage, RegisterClassW, SetTimer, SetWindowLongPtrW,
    GDI_IMAGE_TYPE, GWLP_USERDATA, HWND_MESSAGE, IMAGE_FLAGS, MSG, WINDOW_EX_STYLE, WINDOW_STYLE,
    WM_DESTROYCLIPBOARD, WM_RENDERALLFORMATS, WM_RENDERFORMAT, WM_TIMER, WNDCLASSW,
};

const CLASS_NAME: PCWSTR = w!("HandyPasteTxWindow");
const TIMER_ID: usize = 1;
const TIMER_INTERVAL_MS: u32 = 25;
/// Refuse to replace the clipboard if a format exceeds this snapshot limit.
const MAX_FORMAT_BYTES: usize = 64 * 1024 * 1024;

const IMAGE_BITMAP_TYPE: GDI_IMAGE_TYPE = GDI_IMAGE_TYPE(0);
const LR_CREATEDIBSECTION_FLAG: IMAGE_FLAGS = IMAGE_FLAGS(0x2000);

struct SavedFormat {
    format: u32,
    handle: usize,
}

impl SavedFormat {
    unsafe fn from_bytes(format: u32, data: &[u8]) -> Result<Self, String> {
        let hg = GlobalAlloc(GMEM_MOVEABLE, data.len()).map_err(|e| e.to_string())?;
        let saved = Self {
            format,
            handle: hg.0 as usize,
        };
        let ptr = GlobalLock(hg) as *mut u8;
        if ptr.is_null() {
            return Err(format!("Cannot allocate clipboard format {format}"));
        }
        std::ptr::copy_nonoverlapping(data.as_ptr(), ptr, data.len());
        let _ = GlobalUnlock(hg);
        Ok(saved)
    }

    unsafe fn publish(&mut self) -> Result<(), String> {
        SetClipboardData(self.format, Some(HANDLE(self.handle as *mut _)))
            .map_err(|e| format!("Cannot write clipboard format {}: {e}", self.format))?;
        self.handle = 0;
        Ok(())
    }
}

impl Drop for SavedFormat {
    fn drop(&mut self) {
        if self.handle != 0 {
            unsafe {
                if self.format == CF_BITMAP.0 as u32 {
                    let _ = DeleteObject(HGDIOBJ(self.handle as *mut _));
                } else {
                    let _ = GlobalFree(Some(HGLOBAL(self.handle as *mut _)));
                }
            }
        }
    }
}

#[derive(Default)]
struct PasteTiming {
    prepare: Duration,
    publish: Duration,
    publish_open: Duration,
    ready_wait: Duration,
    before: Duration,
    chord: Option<Duration>,
    shift_hold: Option<Duration>,
    settle: Duration,
    settle_open: Duration,
    settle_attempts: usize,
}

pub(super) struct WinTxShared {
    state: Mutex<TxState>,
    timing: Mutex<PasteTiming>,
    started: Instant,
    paste_method: PasteMethod,
    transcript: Mutex<Option<SavedFormat>>,
    snapshot: Mutex<Vec<SavedFormat>>,
    owner: AtomicUsize,
    fixed_delay_after: Option<Duration>,
    chord_done_at: Mutex<Option<Instant>>,
    finished: Mutex<Option<Sender<Result<bool, String>>>>,
    settled: Mutex<Option<Sender<Instant>>>,
    app_handle: tauri::AppHandle,
    auto_submit: bool,
    auto_submit_key: AutoSubmitKey,
    clipboard_handling: ClipboardHandling,
}

/// The transaction currently holding the clipboard, if any. A new
/// transaction settles it before snapshotting (see `flush_pending`).
static PENDING: Mutex<Option<Arc<WinTxShared>>> = Mutex::new(None);

unsafe fn shared_ptr(hwnd: HWND) -> *const WinTxShared {
    GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const WinTxShared
}

/// Sends the auto-submit Enter. Uses `try_lock` because the paste caller may
/// currently hold the enigo lock while waiting for this worker.
fn send_auto_submit(shared: &WinTxShared) {
    {
        let mut st = match shared.state.lock() {
            Ok(st) => st,
            Err(_) => return,
        };
        if st.auto_submit_sent {
            return;
        }
        st.auto_submit_sent = true;
    }
    if let Some(enigo_state) = shared.app_handle.try_state::<EnigoState>() {
        match enigo_state.0.try_lock() {
            Ok(mut enigo) => {
                let _ = send_return_key(&mut enigo, shared.auto_submit_key);
            }
            Err(_) => warn!("[reliable-paste] skipping auto-submit: input state busy"),
        }
    }
}

/// Renders the promised transcript into the clipboard, which must already be
/// open: the system opens it on our behalf for WM_RENDERFORMAT; every other
/// caller has to wrap this in OpenClipboard/CloseClipboard itself.
unsafe fn render_text(shared: &WinTxShared) -> Result<(), String> {
    let mut pending = shared.transcript.lock().unwrap();
    if let Some(text) = pending.as_mut() {
        text.publish()?;
        *pending = None;
    }
    Ok(())
}

unsafe fn transcript_format(text: &str) -> Result<SavedFormat, String> {
    let wide_text: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
    let bytes = std::slice::from_raw_parts(wide_text.as_ptr().cast(), wide_text.len() * 2);
    SavedFormat::from_bytes(CF_UNICODETEXT.0 as u32, bytes)
}

unsafe extern "system" fn paste_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let shared = shared_ptr(hwnd);
    match msg {
        WM_RENDERFORMAT => {
            if !shared.is_null() {
                let shared = &*shared;
                if wparam.0 as u32 == CF_UNICODETEXT.0 as u32 {
                    match render_text(shared) {
                        Ok(()) => shared.state.lock().unwrap().record_receipt(Instant::now()),
                        Err(e) => error!("[clipboard-paste] delayed publication failed: {e}"),
                    }
                }
            }
            LRESULT(0)
        }
        WM_RENDERALLFORMATS => {
            // Sent when the window is destroyed while an unrendered promise is
            // still on the clipboard — not a consumer read, so no receipt.
            // Unlike WM_RENDERFORMAT the system does not open the clipboard on
            // our behalf here: open it and confirm we still own it first.
            if !shared.is_null() {
                let shared = &*shared;
                if OpenClipboard(Some(hwnd)).is_ok() {
                    if GetClipboardOwner()
                        .map(|owner| owner == hwnd)
                        .unwrap_or(false)
                    {
                        if let Err(e) = render_text(shared) {
                            error!("[clipboard-paste] {e}");
                        }
                    }
                    let _ = CloseClipboard();
                }
            }
            LRESULT(0)
        }
        WM_DESTROYCLIPBOARD => {
            if !shared.is_null() {
                if let Ok(mut st) = (&*shared).state.lock() {
                    st.ownership_lost = true;
                }
            }
            LRESULT(0)
        }
        WM_TIMER => {
            if !shared.is_null() {
                on_timer(&*shared);
            }
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

fn ensure_window_class(hinstance: HINSTANCE) {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        let wc = WNDCLASSW {
            lpfnWndProc: Some(paste_wnd_proc),
            hInstance: hinstance,
            lpszClassName: CLASS_NAME,
            ..Default::default()
        };
        unsafe {
            RegisterClassW(&wc);
        }
    });
}

/// If a previous transaction is still holding the clipboard, settle it now so
/// the snapshot below captures the user's original clipboard content. The
/// previous worker observes `cancelled` on its next timer tick and tears down
/// without restoring.
fn flush_pending() -> Result<(), String> {
    let previous = PENDING.lock().unwrap().clone();
    let Some(previous) = previous else {
        return Ok(());
    };
    let settled = unsafe { settle_clipboard(&previous)? };
    let receipt = {
        let mut st = previous.state.lock().unwrap();
        st.cancelled = true;
        !st.injection_failed && st.any_receipt_after_injection()
    };
    if previous.auto_submit && settled && receipt {
        send_auto_submit(&previous);
    }
    Ok(())
}

unsafe fn settle_clipboard(shared: &WinTxShared) -> Result<bool, String> {
    let owner = shared.owner.load(Ordering::Acquire);
    if owner == 0 {
        return Ok(false);
    }
    let hwnd = HWND(owner as *mut _);
    let started = Instant::now();
    let open_result = OpenClipboard(Some(hwnd));
    let open_elapsed = started.elapsed();
    {
        let mut timing = shared.timing.lock().unwrap();
        timing.settle_attempts += 1;
        timing.settle_open += open_elapsed;
    }
    open_result.map_err(|e| format!("Cannot open clipboard to restore: {e}"))?;
    // A delayed render can change the sequence number. The dedicated owner
    // window identifies this transaction, and checking under the clipboard
    // lock prevents a new user copy from racing with EmptyClipboard.
    let result = if shared.owner.load(Ordering::Acquire) == owner
        && GetClipboardOwner().is_ok_and(|current| current == hwnd)
    {
        match shared.clipboard_handling {
            ClipboardHandling::DontModify => restore_snapshot(shared).map(|()| true),
            ClipboardHandling::CopyToClipboard | ClipboardHandling::KeepWithoutHistory => {
                render_text(shared).map(|()| true)
            }
            ClipboardHandling::ClearAfterPaste => {
                // The Arc allocation identifies this operation independently of its HWND.
                let pending = PENDING.lock().unwrap();
                if pending
                    .as_ref()
                    .is_some_and(|tx| std::ptr::eq(Arc::as_ptr(tx), shared))
                {
                    EmptyClipboard().map(|()| true).map_err(|e| e.to_string())
                } else {
                    Ok(false)
                }
            }
        }
    } else {
        Ok(false)
    };
    if result.is_ok()
        || matches!(
            shared.clipboard_handling,
            ClipboardHandling::CopyToClipboard | ClipboardHandling::KeepWithoutHistory
        )
    {
        shared.owner.store(0, Ordering::Release);
    }
    let _ = CloseClipboard();
    shared.timing.lock().unwrap().settle += started.elapsed().saturating_sub(open_elapsed);
    result
}

/// The caller holds the clipboard open. Publish the opt-out alongside the
/// restored data so the previous item is not added again to Windows history.
unsafe fn restore_snapshot(shared: &WinTxShared) -> Result<(), String> {
    let mut formats = shared.snapshot.lock().unwrap();
    EmptyClipboard().map_err(|e| e.to_string())?;
    // Once restoration starts, a write failure must not trigger a second
    // EmptyClipboard and erase formats that have already been restored.
    shared.owner.store(0, Ordering::Release);
    let mut result = Ok(());
    for mut saved in formats.drain(..) {
        if let Err(e) = saved.publish() {
            result = Err(e);
        }
    }
    result
}

fn standard_text_format(format: u32) -> bool {
    [CF_UNICODETEXT, CF_TEXT, CF_OEMTEXT, CF_LOCALE]
        .iter()
        .any(|text| u32::from(text.0) == format)
}

/// Inspect the actual OLE representations before acquiring our Win32 lock.
unsafe fn validate_ole_text(metadata: &[u32]) -> Result<(), String> {
    OleInitialize(None).map_err(|e| format!("Cannot initialize OLE: {e}"))?;
    let result = (|| {
        let object = OleGetClipboard().map_err(|e| format!("Cannot read clipboard object: {e}"))?;
        let formats = object
            .EnumFormatEtc(DATADIR_GET.0 as u32)
            .map_err(|e| format!("Cannot enumerate clipboard object: {e}"))?;
        let mut unicode = false;
        loop {
            let mut item = FORMATETC::default();
            let mut count = 0;
            let status = formats.Next(std::slice::from_mut(&mut item), Some(&mut count));
            let has_target = !item.ptd.is_null();
            if has_target {
                CoTaskMemFree(Some(item.ptd.cast()));
            }
            status
                .ok()
                .map_err(|e| format!("Cannot inspect clipboard object: {e}"))?;
            if count == 0 {
                break;
            }
            let format = u32::from(item.cfFormat);
            if metadata.contains(&format) {
                continue;
            }
            if !standard_text_format(format)
                || item.tymed & TYMED_HGLOBAL.0 as u32 == 0
                || has_target
                || item.lindex != -1
                || item.dwAspect != 1
            {
                return Err(format!("Cannot preserve clipboard object format {format}"));
            }
            unicode |= format == u32::from(CF_UNICODETEXT.0);
        }
        if !unicode {
            return Err("Clipboard object does not offer restorable Unicode text".into());
        }
        Ok(())
    })();
    OleUninitialize();
    result
}

/// Capture every restorable format before replacing any of the owner's data.
unsafe fn snapshot_clipboard(
    ole_text: bool,
    ole_formats: &[u32],
    metadata: &[u32],
) -> Result<Vec<SavedFormat>, String> {
    let mut available = Vec::new();
    let mut format = 0u32;
    loop {
        SetLastError(ERROR_SUCCESS);
        format = EnumClipboardFormats(format);
        if format == 0 {
            let error = windows::core::Error::from_win32();
            if error.code().is_err() {
                return Err(format!("Cannot enumerate clipboard formats: {error}"));
            }
            break;
        }
        available.push(format);
    }
    if available.iter().any(|format| ole_formats.contains(format)) {
        if !ole_text || !available.contains(&u32::from(CF_UNICODETEXT.0)) {
            return Err("Cannot safely preserve clipboard OLE object".into());
        }
        if let Some(format) = available
            .iter()
            .find(|format| !standard_text_format(**format) && !metadata.contains(format))
        {
            return Err(format!("Cannot preserve clipboard object format {format}"));
        }
    }
    let mut formats = vec![history_marker()?];
    for format in available {
        if metadata.contains(&format) {
            continue;
        }
        if format == CF_ENHMETAFILE.0 as u32
            || format == CF_METAFILEPICT.0 as u32
            || format == CF_DSPENHMETAFILE.0 as u32
            || format == CF_DSPBITMAP.0 as u32
            || format == CF_DSPMETAFILEPICT.0 as u32
            || format == CF_DSPTEXT.0 as u32
            || format == CF_OWNERDISPLAY.0 as u32
            || format == CF_PALETTE.0 as u32
            || (0x0200..=0x03ff).contains(&format)
        {
            return Err(format!("Cannot preserve clipboard format {format}"));
        }
        let handle = GetClipboardData(format)
            .map_err(|e| format!("Cannot read clipboard format {format}: {e}"))?;
        if format == CF_BITMAP.0 as u32 {
            let copy = CopyImage(handle, IMAGE_BITMAP_TYPE, 0, 0, LR_CREATEDIBSECTION_FLAG)
                .map_err(|e| format!("Cannot copy clipboard bitmap: {e}"))?;
            formats.push(SavedFormat {
                format,
                handle: copy.0 as usize,
            });
            continue;
        }
        let hg = HGLOBAL(handle.0);
        let size = GlobalSize(hg);
        if size == 0 || size > MAX_FORMAT_BYTES {
            return Err(format!(
                "Cannot preserve clipboard format {format} ({size} bytes)"
            ));
        }
        let ptr = GlobalLock(hg) as *const u8;
        if ptr.is_null() {
            return Err(format!("Cannot lock clipboard format {format}"));
        }
        let saved = SavedFormat::from_bytes(format, std::slice::from_raw_parts(ptr, size));
        let _ = GlobalUnlock(hg);
        formats.push(saved?);
    }
    Ok(formats)
}

unsafe fn history_marker() -> Result<SavedFormat, String> {
    let format = RegisterClipboardFormatW(w!("ExcludeClipboardContentFromMonitorProcessing"));
    if format == 0 {
        return Err("Cannot register the Windows clipboard history exclusion".into());
    }
    SavedFormat::from_bytes(format, &1u32.to_ne_bytes())
}

/// Snapshot and publication share one clipboard lock.
unsafe fn publish(hwnd: HWND, shared: &WinTxShared) -> Result<(), String> {
    let snapshot = shared.clipboard_handling == ClipboardHandling::DontModify;
    let marker = (shared.clipboard_handling != ClipboardHandling::CopyToClipboard)
        .then(|| history_marker())
        .transpose()?;
    let mut ole_formats = [0; 2];
    let mut metadata = Vec::new();
    let mut validated = None;
    if snapshot {
        ole_formats = [
            RegisterClipboardFormatW(w!("DataObject")),
            RegisterClipboardFormatW(w!("Ole Private Data")),
        ];
        metadata.extend(ole_formats);
        metadata.extend([
            RegisterClipboardFormatW(w!("ExcludeClipboardContentFromMonitorProcessing")),
            RegisterClipboardFormatW(w!("CanIncludeInClipboardHistory")),
            RegisterClipboardFormatW(w!("CanUploadToCloudClipboard")),
            RegisterClipboardFormatW(w!("ClipboardHistoryItemId")),
        ]);
        if metadata.contains(&0) {
            return Err("Cannot register clipboard format names".into());
        }
        let sequence = GetClipboardSequenceNumber();
        if ole_formats
            .iter()
            .any(|format| IsClipboardFormatAvailable(*format).is_ok())
        {
            validate_ole_text(&metadata)?;
            validated = Some(sequence);
        }
    }
    let open_started = Instant::now();
    let open_result = OpenClipboard(Some(hwnd));
    shared.timing.lock().unwrap().publish_open = open_started.elapsed();
    open_result.map_err(|e| format!("OpenClipboard failed: {e}"))?;
    let result = (|| {
        if let Some(sequence) = validated {
            if sequence == 0 || sequence != GetClipboardSequenceNumber() {
                return Err("Clipboard changed while inspecting its OLE object".into());
            }
        }
        if snapshot {
            *shared.snapshot.lock().unwrap() =
                snapshot_clipboard(validated.is_some(), &ole_formats, &metadata)?;
        }
        EmptyClipboard().map_err(|e| format!("EmptyClipboard failed: {e}"))?;
        if let Err(error) = marker
            .map_or(Ok(()), |mut marker| marker.publish())
            .and_then(|()| publish_text(shared))
        {
            if !snapshot {
                return Err(format!(
                    "Clipboard was cleared, but writing the transcription failed: {error}"
                ));
            }
            if let Err(restore_error) = restore_snapshot(shared) {
                return Err(format!("{error}; restoration failed: {restore_error}"));
            }
            return Err(error);
        }
        shared.owner.store(hwnd.0 as usize, Ordering::Release);
        Ok(())
    })();
    let _ = CloseClipboard();
    result
}

unsafe fn publish_text(shared: &WinTxShared) -> Result<(), String> {
    if shared.fixed_delay_after.is_some() {
        return render_text(shared);
    }
    // NULL handle = delayed rendering: we are only asked for the data (via
    // WM_RENDERFORMAT) when a consumer actually reads it. SetClipboardData
    // returns the handle it was given, so for delayed rendering success is
    // also NULL and the windows crate reports it as an Err carrying
    // GetLastError(). Only a nonzero thread error is a real failure, and the
    // thread error must be cleared first so a stale value from an earlier
    // call can't masquerade as one.
    SetLastError(ERROR_SUCCESS);
    if let Err(e) = SetClipboardData(CF_UNICODETEXT.0 as u32, None) {
        if e.code().is_err() {
            return Err(format!("SetClipboardData failed: {e}"));
        }
    }
    Ok(())
}

fn on_timer(shared: &WinTxShared) {
    let now = Instant::now();
    let finish = {
        let mut st = match shared.state.lock() {
            Ok(st) => st,
            Err(_) => return,
        };
        if st.cancelled || st.ownership_lost {
            true
        } else if let Some(delay) = shared.fixed_delay_after {
            shared
                .chord_done_at
                .lock()
                .unwrap()
                .is_some_and(|at| now.saturating_duration_since(at) >= delay)
        } else {
            match evaluate(&st, now) {
                WaitDecision::KeepWaiting => false,
                WaitDecision::Finish => {
                    st.cancelled = true;
                    true
                }
            }
        }
    };
    if !finish {
        return;
    }

    let (receipt, first_read, ownership_lost, injection_failed) = {
        let st = match shared.state.lock() {
            Ok(st) => st,
            Err(_) => return,
        };
        (
            st.any_receipt_after_injection(),
            st.injected_at.and_then(|injected| {
                st.receipts
                    .iter()
                    .find_map(|at| at.checked_duration_since(injected))
            }),
            st.ownership_lost,
            st.injection_failed,
        )
    };
    let result = unsafe { settle_clipboard(shared) };
    if let Err(e) = &result {
        if shared.owner.load(Ordering::Acquire) != 0 {
            // The target may still hold the clipboard open. Try on the next tick.
            return;
        }
        error!("[clipboard-paste] clipboard settlement failed: {e}");
        if shared.fixed_delay_after.is_none() {
            notices::raise_without_overlay(
                &shared.app_handle,
                Notice::new(NoticeCode::PasteFailed, NoticeSource::Dictation)
                    .with_detail(e.clone()),
            );
        }
    }

    if ownership_lost || matches!(&result, Ok(false)) {
        info!("[reliable-paste] settling: clipboard ownership lost");
    } else if matches!(&result, Ok(true)) {
        let disposition = match shared.clipboard_handling {
            ClipboardHandling::DontModify => "restored previous contents",
            ClipboardHandling::ClearAfterPaste => "cleared temporary transcription",
            ClipboardHandling::CopyToClipboard | ClipboardHandling::KeepWithoutHistory => {
                "kept transcription"
            }
        };
        info!("[clipboard-paste] {disposition}; read_after_shortcut={receipt}; shortcut_failed={injection_failed}");
    }

    if shared.clipboard_handling == ClipboardHandling::ClearAfterPaste
        && matches!(&result, Ok(true))
        && !receipt
        && !injection_failed
    {
        notices::raise_without_overlay(
            &shared.app_handle,
            Notice::new(NoticeCode::PasteFailed, NoticeSource::Dictation)
                .with_detail("No clipboard read was observed after the paste shortcut".to_owned()),
        );
    }

    // Auto-submit only when a clipboard read request was observed;
    // pressing Enter after an unconfirmed paste could submit stale content.
    if shared.auto_submit && receipt && !injection_failed && matches!(&result, Ok(true)) {
        send_auto_submit(shared);
    }
    let after_chord = shared
        .chord_done_at
        .lock()
        .unwrap()
        .map(|at| now.saturating_duration_since(at));
    let timing = shared.timing.lock().unwrap();
    let ms = |duration: Duration| duration.as_secs_f64() * 1000.0;
    let keys = timing
        .chord
        .zip(timing.shift_hold)
        .map(|(chord, hold)| ms(chord.saturating_sub(hold)));
    log::debug!(
        "[paste-profile] method={:?} clipboard={:?} fixed={} prepare_ms={:.3} ready_wait_ms={:.3} publish_ms={:.3} publish_open_ms={:.3} before_wait_ms={:.3} chord_ms={:?} shift_hold_ms={:?} key_calls_ms={keys:?} first_clipboard_read_ms={:?} after_chord_wait_ms={:?} settle_open_ms={:.3} settle_ms={:.3} settle_attempts={} settled={} total_ms={:.3}",
        shared.paste_method, shared.clipboard_handling, shared.fixed_delay_after.is_some(),
        ms(timing.prepare), ms(timing.ready_wait), ms(timing.publish), ms(timing.publish_open),
        ms(timing.before), timing.chord.map(ms), timing.shift_hold.map(ms), first_read.map(ms),
        after_chord.map(ms), ms(timing.settle_open), ms(timing.settle), timing.settle_attempts,
        matches!(&result, Ok(true)), ms(shared.started.elapsed()),
    );
    drop(timing);
    if let Some(finished) = shared.finished.lock().unwrap().take() {
        let _ = finished.send(result);
    }

    if let Some(settled) = shared.settled.lock().unwrap().take() {
        let _ = settled.send(Instant::now());
    }

    if let Ok(mut slot) = PENDING.lock() {
        let is_us = slot
            .as_ref()
            .map(|pending| Arc::as_ptr(pending) as *const WinTxShared == shared as *const _)
            .unwrap_or(false);
        if is_us {
            *slot = None;
        }
    }

    unsafe {
        PostQuitMessage(0);
    }
}

unsafe fn destroy_window_and_shared(hwnd: HWND) {
    let ptr = shared_ptr(hwnd);
    let _ = DestroyWindow(hwnd);
    if !ptr.is_null() {
        drop(Arc::from_raw(ptr));
    }
}

fn pump_thread(shared: Arc<WinTxShared>, ready: Sender<Result<(), String>>) {
    unsafe {
        // Settle any previous transaction first so the snapshot captures the
        // user's original clipboard, not the previous transcript.
        if let Err(e) = flush_pending() {
            let _ = ready.send(Err(e));
            return;
        }

        let hinstance = match GetModuleHandleW(PCWSTR::null()) {
            Ok(hmodule) => HINSTANCE(hmodule.0),
            Err(e) => {
                let _ = ready.send(Err(format!("GetModuleHandle failed: {e}")));
                return;
            }
        };
        ensure_window_class(hinstance);

        let hwnd = match CreateWindowExW(
            WINDOW_EX_STYLE::default(),
            CLASS_NAME,
            w!("HandyPasteTx"),
            WINDOW_STYLE::default(),
            0,
            0,
            0,
            0,
            Some(HWND_MESSAGE),
            None,
            Some(hinstance),
            None,
        ) {
            Ok(hwnd) => hwnd,
            Err(e) => {
                let _ = ready.send(Err(format!("CreateWindowEx failed: {e}")));
                return;
            }
        };
        SetWindowLongPtrW(
            hwnd,
            GWLP_USERDATA,
            Arc::into_raw(shared.clone()) as *const _ as isize,
        );

        if SetTimer(Some(hwnd), TIMER_ID, TIMER_INTERVAL_MS, None) == 0 {
            destroy_window_and_shared(hwnd);
            let _ = ready.send(Err("Cannot start the clipboard restore timer".into()));
            return;
        }
        let publish_started = Instant::now();
        let publication = publish(hwnd, &shared);
        shared.timing.lock().unwrap().publish = publish_started.elapsed();
        if let Err(e) = publication {
            destroy_window_and_shared(hwnd);
            let _ = ready.send(Err(e));
            return;
        }
        shared.state.lock().unwrap().published_at = Instant::now();
        if let Ok(mut slot) = PENDING.lock() {
            *slot = Some(shared.clone());
        }
        let _ = ready.send(Ok(()));

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = DispatchMessageW(&msg);
        }

        let _ = KillTimer(Some(hwnd), TIMER_ID);
        destroy_window_and_shared(hwnd);
    }
}

pub(crate) fn run(
    text: &str,
    app_handle: &tauri::AppHandle,
    paste_method: &PasteMethod,
    enigo: &mut enigo::Enigo,
    auto_submit: bool,
    auto_submit_key: AutoSubmitKey,
    clipboard_handling: ClipboardHandling,
    fixed_delays: Option<(Duration, Duration)>,
    settled: Option<Sender<Instant>>,
) -> Result<(), String> {
    let started = Instant::now();
    let transcript = unsafe { transcript_format(text)? };
    let prepare = started.elapsed();
    let (finished_tx, finished_rx) = std::sync::mpsc::channel();
    let shared = Arc::new(WinTxShared {
        state: Mutex::new(TxState::new()),
        timing: Mutex::new(PasteTiming {
            prepare,
            ..PasteTiming::default()
        }),
        started,
        paste_method: *paste_method,
        transcript: Mutex::new(Some(transcript)),
        snapshot: Mutex::new(Vec::new()),
        owner: AtomicUsize::new(0),
        fixed_delay_after: fixed_delays.map(|(_, after)| after),
        chord_done_at: Mutex::new(None),
        finished: Mutex::new(fixed_delays.map(|_| finished_tx)),
        settled: Mutex::new(settled),
        app_handle: app_handle.clone(),
        auto_submit,
        auto_submit_key,
        clipboard_handling,
    });

    let (ready_tx, ready_rx) = std::sync::mpsc::channel();
    let shared_for_pump = shared.clone();
    let ready_started = Instant::now();
    thread::spawn(move || pump_thread(shared_for_pump, ready_tx));

    // Wait until the transcript is actually published (or the worker reports
    // why it could not) before injecting the chord.
    match ready_rx.recv() {
        Ok(Ok(())) => {}
        Ok(Err(error)) => return Err(error),
        Err(_) => return Err("reliable paste worker died before publishing".to_string()),
    }
    let ready_wait = ready_started.elapsed();
    let before_started = Instant::now();
    if let Some((before, _)) = fixed_delays {
        thread::sleep(before);
    }
    let mut timing = shared.timing.lock().unwrap();
    timing.ready_wait = ready_wait;
    if fixed_delays.is_some() {
        timing.before = before_started.elapsed();
    }
    drop(timing);

    // Mark injection *before* sending: enigo holds the chord for ~100ms and a
    // fast target may legitimately read while the chord is still held.
    shared.state.lock().unwrap().injected_at = Some(Instant::now());
    let current_owner = unsafe { GetClipboardOwner() };
    let expected_owner = shared.owner.load(Ordering::Acquire);
    let result = if current_owner.is_ok_and(|owner| owner.0 as usize == expected_owner) {
        let chord_started = Instant::now();
        let sent = if *paste_method == PasteMethod::ShiftInsert {
            crate::input::send_paste_shift_insert_timed(enigo, CHORD_HOLD_MS).map(Some)
        } else {
            send_chord(enigo, paste_method).map(|()| None)
        };
        let mut timing = shared.timing.lock().unwrap();
        timing.chord = Some(chord_started.elapsed());
        timing.shift_hold = sent.as_ref().ok().copied().flatten();
        sent.map(|_| ())
    } else {
        Err("Clipboard changed before the paste shortcut was sent".into())
    };
    match &result {
        Ok(()) => {
            info!("[reliable-paste] paste chord sent ({paste_method:?})");
        }
        Err(e) => {
            // Keep the transaction alive: the worker restores the clipboard
            // after the short failed-injection timeout.
            shared.state.lock().unwrap().injection_failed = true;
            error!("[reliable-paste] failed to send paste chord: {e}");
        }
    }

    *shared.chord_done_at.lock().unwrap() = Some(Instant::now());
    if let Some((_, after)) = fixed_delays {
        let restored = finished_rx
            .recv_timeout(after.saturating_add(Duration::from_secs(2)))
            .map_err(|_| "Clipboard restoration did not finish in time".to_string())?;
        result?;
        let still_owned = restored?;
        if auto_submit && still_owned {
            submit_after_insert(enigo, auto_submit_key);
        }
        return Ok(());
    }
    result
}

fn submit_after_insert(enigo: &mut enigo::Enigo, auto_submit_key: AutoSubmitKey) {
    thread::sleep(Duration::from_millis(50));
    if let Err(e) = send_return_key(enigo, auto_submit_key) {
        warn!("Paste succeeded, but auto-submit failed: {e}");
    }
}
