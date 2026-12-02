#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Window {
    pub handle: usize,
    pub thread: u32,
    pub process: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Phase {
    Recording { window: Option<Window>, since: u32 },
    Stopping { window: Option<Window>, since: u32 },
    Finished,
}

impl Phase {
    pub fn observe(&mut self, current: Option<Window>, time: u32) {
        match self {
            Self::Recording { window, since } | Self::Stopping { window, since } => {
                // Ignore queued events from the previous phase. The Windows
                // event clock wraps after 2^32 milliseconds.
                if (time.wrapping_sub(*since) as i32) >= 0 && current != *window {
                    *window = None;
                }
            }
            Self::Finished => {}
        }
    }

    pub fn permits(&mut self, current: Option<Window>, final_part: bool) -> bool {
        let window = match self {
            Self::Recording { window, .. } if !final_part => window,
            Self::Stopping { window, .. } if final_part => window,
            _ => return false,
        };
        if window.is_some() && current == *window {
            true
        } else {
            *window = None;
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn window(handle: usize) -> Option<Window> {
        Some(Window {
            handle,
            thread: 7,
            process: 9,
        })
    }

    #[test]
    fn quick_focus_roundtrip_disables_pause_pastes() {
        let mut phase = Phase::Recording {
            window: window(1),
            since: 0,
        };
        assert!(phase.permits(window(1), false));
        phase.observe(window(2), 10);
        phase.observe(window(1), 20);
        assert!(!phase.permits(window(1), false));
    }

    #[test]
    fn stop_uses_its_own_window_and_rejects_later_changes() {
        let mut phase = Phase::Stopping {
            window: window(2),
            since: 30,
        };
        phase.observe(window(1), 29);
        assert!(phase.permits(window(2), true));
        assert!(!phase.permits(window(2), false));
        phase.observe(window(3), 40);
        phase.observe(window(2), 50);
        assert!(!phase.permits(window(2), true));
    }

    #[test]
    fn focus_event_after_clock_wrap_still_blocks_output() {
        let mut phase = Phase::Stopping {
            window: window(2),
            since: u32::MAX,
        };
        phase.observe(window(3), 1);
        assert!(!phase.permits(window(2), true));
    }
}
