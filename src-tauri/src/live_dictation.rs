//! Optional Windows insertion of stable dictation fragments.

use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, Mutex, Once,
};
use tauri::AppHandle;
use windows::Win32::{
    Foundation::HWND,
    System::SystemInformation::GetTickCount,
    UI::{
        Accessibility::{SetWinEventHook, UnhookWinEvent, HWINEVENTHOOK},
        WindowsAndMessaging::{
            DispatchMessageW, GetForegroundWindow, GetMessageW, GetWindowThreadProcessId,
            EVENT_SYSTEM_FOREGROUND, MSG, WINEVENT_OUTOFCONTEXT,
        },
    },
};

use crate::clipboard::{paste_dictation, DictationPaste};

mod focus;
mod tail;
use focus::{Phase, Window};

static SESSION: Mutex<Option<Arc<Session>>> = Mutex::new(None);
static WATCH_STARTED: Once = Once::new();
static WATCH_READY: AtomicBool = AtomicBool::new(false);

impl Window {
    fn foreground() -> Option<Self> {
        Self::from_hwnd(unsafe { GetForegroundWindow() })
    }

    fn from_hwnd(hwnd: HWND) -> Option<Self> {
        let mut process = 0;
        let thread = unsafe { GetWindowThreadProcessId(hwnd, Some(&mut process)) };
        if thread == 0 || process == 0 {
            return None;
        }
        Some(Self {
            handle: hwnd.0 as usize,
            thread,
            process,
        })
    }
}

struct State {
    phase: Phase,
    sent_prefix: String,
    sent_samples: usize,
    uncertain: Option<String>,
}

pub(crate) struct Session {
    state: Mutex<State>,
    origin: Option<Window>,
    pub pause_ms: u32,
}

pub(crate) fn watch_focus() {
    WATCH_STARTED.call_once(|| {
        std::thread::spawn(|| unsafe {
            let hook = SetWinEventHook(
                EVENT_SYSTEM_FOREGROUND,
                EVENT_SYSTEM_FOREGROUND,
                None,
                Some(on_focus),
                0,
                0,
                WINEVENT_OUTOFCONTEXT,
            );
            if hook.is_invalid() {
                log::warn!("Live dictation focus watcher unavailable");
                return;
            }
            WATCH_READY.store(true, Ordering::Release);
            // The frontend can be busy waiting for the clipboard. Keep
            // foreground observation on an independent message loop.
            let mut message = MSG::default();
            while GetMessageW(&mut message, None, 0, 0).0 > 0 {
                let _ = DispatchMessageW(&message);
            }
            WATCH_READY.store(false, Ordering::Release);
            let _ = UnhookWinEvent(hook);
        });
    });
}

unsafe extern "system" fn on_focus(
    _hook: HWINEVENTHOOK,
    _event: u32,
    hwnd: HWND,
    _object: i32,
    _child: i32,
    _thread: u32,
    time: u32,
) {
    if let Some(session) = active() {
        session.observe(Window::from_hwnd(hwnd), time);
    }
}

pub(crate) fn reset() {
    let previous = SESSION
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .take();
    if let Some(session) = previous {
        session.state.lock().unwrap().phase = Phase::Finished;
    }
}

pub(crate) fn begin(pause_ms: u32) {
    let since = unsafe { GetTickCount() };
    let origin = Window::foreground();
    let window = origin.filter(|_| WATCH_READY.load(Ordering::Acquire));
    let session = Arc::new(Session {
        origin,
        pause_ms,
        state: Mutex::new(State {
            phase: Phase::Recording { window, since },
            sent_prefix: String::new(),
            sent_samples: 0,
            uncertain: None,
        }),
    });
    *SESSION.lock().unwrap_or_else(|error| error.into_inner()) = Some(session);
}

pub(crate) fn active() -> Option<Arc<Session>> {
    SESSION
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .clone()
}

pub(crate) fn stop() -> Option<Arc<Session>> {
    let since = unsafe { GetTickCount() };
    let window = Window::foreground().filter(|_| WATCH_READY.load(Ordering::Acquire));
    let session = active()?;
    {
        let mut state = session.state.lock().unwrap();
        if !matches!(state.phase, Phase::Recording { .. }) {
            return None;
        }
        state.phase = Phase::Stopping { window, since };
    }
    Some(session)
}

impl Session {
    fn observe(&self, current: Option<Window>, time: u32) {
        self.state.lock().unwrap().phase.observe(current, time);
    }

    fn permits(&self, final_part: bool) -> bool {
        if !WATCH_READY.load(Ordering::Acquire) {
            return false;
        }
        self.state
            .lock()
            .unwrap()
            .phase
            .permits(Window::foreground(), final_part)
    }

    pub(crate) fn may_paste_pause(&self) -> bool {
        self.permits(false)
    }

    pub(crate) fn paste_pause(self: &Arc<Self>, app: &AppHandle, samples: usize, committed: &str) {
        let text = {
            let state = self.state.lock().unwrap();
            if samples <= state.sent_samples || state.uncertain.is_some() {
                return;
            }
            let Some(text) = committed.strip_prefix(&state.sent_prefix) else {
                return;
            };
            if text.trim().is_empty() {
                return;
            }
            text.to_owned()
        };
        let session = self.clone();
        let result = paste_dictation(app, text.clone(), false, move || session.permits(false));
        if matches!(result, DictationPaste::Skipped) {
            return;
        }
        let mut state = self.state.lock().unwrap();
        state.sent_samples = samples;
        state.sent_prefix = committed.to_owned();
        if matches!(result, DictationPaste::Uncertain) {
            state.uncertain = Some(text);
        }
    }

    /// The caller waits for the stream worker, including any pause paste,
    /// before giving this function the final text.
    pub(crate) fn paste_final(
        self: &Arc<Self>,
        app: &AppHandle,
        text: String,
    ) -> Result<(), String> {
        let (remaining, uncertain) = {
            let state = self.state.lock().unwrap();
            let Some(remaining) = tail::unsent(&state.sent_prefix, &text) else {
                return Err(text);
            };
            let same_window =
                matches!(state.phase, Phase::Stopping { window, .. } if window == self.origin);
            let remaining = if same_window && !state.sent_prefix.is_empty() && !remaining.is_empty()
            {
                format!(" {remaining}")
            } else {
                remaining.to_owned()
            };
            (remaining, state.uncertain.clone())
        };
        let session = self.clone();
        let sent = remaining.is_empty()
            || matches!(
                paste_dictation(app, remaining.clone(), true, move || session.permits(true)),
                DictationPaste::Sent
            );
        if sent {
            uncertain.map_or(Ok(()), Err)
        } else if let Some(uncertain) = uncertain {
            Err(format!("{} {}", uncertain.trim(), remaining.trim()))
        } else {
            Err(remaining.trim().to_owned())
        }
    }

    pub(crate) fn complete(&self) {
        let mut state = self.state.lock().unwrap();
        state.phase = Phase::Finished;
        state.sent_prefix.clear();
        state.uncertain = None;
    }
}
