use serde::{Deserialize, Serialize};
use specta::Type;

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum RecognitionMode {
    #[default]
    Auto,
    NativeStreaming,
    PseudoStreaming,
    Standard,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum RecognitionOutput {
    #[default]
    LivePreview,
    LiveDictation,
    BackgroundRecognition,
    Standard,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum PreviewProfile {
    Fast,
    #[default]
    Balanced,
    Quality,
    Adaptive,
    Custom,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum PreviewFinalization {
    #[default]
    FullQuality,
    ReusePreview,
    Adaptive,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, Type)]
#[serde(default)]
pub struct PreviewTuning {
    pub first_ms: u32,
    pub interval_ms: u32,
    pub window_ms: u32,
    pub max_window_ms: u32,
    pub overlap_ms: u32,
    pub pause_ms: u32,
    pub agreement: u32,
    pub unstable_edge_ms: u32,
}

impl Default for PreviewTuning {
    fn default() -> Self {
        Self {
            first_ms: 2000,
            interval_ms: 1000,
            window_ms: 6000,
            max_window_ms: 8000,
            overlap_ms: 1000,
            pause_ms: 1000,
            agreement: 2,
            unstable_edge_ms: 500,
        }
    }
}

impl PreviewTuning {
    pub fn validate(self) -> Result<(), String> {
        if !(500..=4000).contains(&self.first_ms)
            || !(250..=2500).contains(&self.interval_ms)
            || !(3000..=20000).contains(&self.window_ms)
            || !(6000..=30000).contains(&self.max_window_ms)
            || !(250..=3000).contains(&self.overlap_ms)
            || !(300..=2500).contains(&self.pause_ms)
            || !(1..=4).contains(&self.agreement)
            || !(250..=2000).contains(&self.unstable_edge_ms)
            || self.window_ms > self.max_window_ms
            || self.overlap_ms + self.unstable_edge_ms >= self.window_ms
        {
            return Err("Invalid streaming window or preview timing".into());
        }
        Ok(())
    }
}

#[derive(Debug, Default, Clone, Copy, Serialize, Deserialize, Type)]
#[serde(default)]
pub struct PreviewSettings {
    pub enabled: bool,
    pub recognition: RecognitionMode,
    pub output: RecognitionOutput,
    pub profile: PreviewProfile,
    pub finalization: PreviewFinalization,
    pub tuning: PreviewTuning,
    pub preload: bool,
    pub warmup: bool,
}

impl PreviewSettings {
    #[cfg(target_os = "windows")]
    pub fn live_dictation(self) -> bool {
        self.during_recording() && self.output == RecognitionOutput::LiveDictation
    }

    pub fn during_recording(self) -> bool {
        self.enabled
            && self.recognition != RecognitionMode::Standard
            && self.output != RecognitionOutput::Standard
    }

    pub fn native(self, supported: bool) -> bool {
        supported
            && (!self.enabled
                || (self.during_recording()
                    && matches!(
                        self.recognition,
                        RecognitionMode::Auto | RecognitionMode::NativeStreaming
                    )))
    }

    pub fn pseudo(self, native_supported: bool) -> bool {
        self.during_recording()
            && match self.recognition {
                RecognitionMode::Auto => !native_supported,
                RecognitionMode::PseudoStreaming => true,
                _ => false,
            }
    }

    pub fn show_live(self, native_supported: bool) -> bool {
        (!self.enabled || self.output.shows_preview())
            && (self.native(native_supported) || self.pseudo(native_supported))
    }

    pub fn effective_tuning(self) -> PreviewTuning {
        let default = PreviewTuning::default();
        match self.profile {
            PreviewProfile::Fast => PreviewTuning {
                first_ms: 1200,
                interval_ms: 650,
                window_ms: 4500,
                max_window_ms: 6000,
                ..default
            },
            PreviewProfile::Quality => PreviewTuning {
                first_ms: 2500,
                interval_ms: 1400,
                window_ms: 9000,
                max_window_ms: 14000,
                agreement: 3,
                unstable_edge_ms: 850,
                ..default
            },
            PreviewProfile::Custom if self.tuning.validate().is_ok() => self.tuning,
            _ => default,
        }
    }
}

impl RecognitionOutput {
    pub fn shows_preview(self) -> bool {
        matches!(self, Self::LivePreview | Self::LiveDictation)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn disabled_preview_preserves_existing_native_selection() {
        let settings = PreviewSettings::default();
        assert!(settings.native(true));
        assert!(!settings.pseudo(true));
        assert!(!settings.pseudo(false));
    }

    #[test]
    fn auto_chooses_preview_only_without_native_support() {
        let settings = PreviewSettings {
            enabled: true,
            ..PreviewSettings::default()
        };
        assert!(settings.native(true));
        assert!(!settings.pseudo(true));
        assert!(settings.pseudo(false));
    }

    #[test]
    fn standard_output_disables_both_live_paths() {
        let settings = PreviewSettings {
            enabled: true,
            output: RecognitionOutput::Standard,
            ..PreviewSettings::default()
        };
        assert!(!settings.native(true));
        assert!(!settings.pseudo(false));
    }

    #[test]
    fn rejects_a_window_that_cannot_advance() {
        let tuning = PreviewTuning {
            window_ms: 3000,
            overlap_ms: 2500,
            ..PreviewTuning::default()
        };
        assert!(tuning.validate().is_err());
    }
}
