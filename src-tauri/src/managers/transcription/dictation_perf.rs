use std::time::{Duration, Instant};

use transcribe_cpp::Transcript;

use crate::settings::{PreviewFinalization, PreviewSettings};

#[derive(Default)]
pub(super) struct DecodeWork {
    samples: usize,
    model_ms: f64,
    timings_missing: bool,
}

impl DecodeWork {
    pub fn record(&mut self, samples: usize, transcript: Option<&Transcript>) {
        self.samples += samples;
        if let Some(ms) = transcript.and_then(model_ms) {
            self.model_ms += ms;
        } else {
            self.timings_missing = true;
        }
    }

    pub fn merge(&mut self, next: Self) {
        self.samples += next.samples;
        self.model_ms += next.model_ms;
        self.timings_missing |= next.timings_missing;
    }
}

fn model_ms(transcript: &Transcript) -> Option<f64> {
    let t = &transcript.timings;
    let total = f64::from(t.mel_ms + t.encode_ms + t.decode_ms);
    (total.is_finite() && total > 0.0).then_some(total)
}

#[derive(Default)]
pub(super) struct PreviewPerf {
    wall_ms: Vec<f64>,
    pub skipped: u64,
    pub first_text: Option<Duration>,
    pub confirmed_samples: usize,
    pub reused_samples: usize,
    pub blocked_preview_stitches: usize,
    pub preview_gap_ranges: Vec<(usize, usize)>,
    pub tail: DecodeWork,
    work: DecodeWork,
}

impl PreviewPerf {
    pub(super) fn passes(&self) -> usize {
        self.wall_ms.len()
    }

    pub(super) fn pass_total_ms(&self) -> f64 {
        self.wall_ms.iter().sum()
    }

    pub fn record_chunk(&mut self, elapsed: Duration, work: DecodeWork, confirmed: usize) {
        self.wall_ms.push(elapsed.as_secs_f64() * 1000.0);
        self.work.merge(work);
        self.confirmed_samples += confirmed;
    }

    pub fn record_pass(
        &mut self,
        elapsed: Duration,
        samples: usize,
        transcript: Option<&Transcript>,
    ) {
        self.wall_ms.push(elapsed.as_secs_f64() * 1000.0);
        self.work.record(samples, transcript);
    }
}

#[derive(Default)]
pub(super) struct LivePerf {
    pub requested: Option<PreviewSettings>,
    pub applied: Option<&'static str>,
    pub fallback: Option<&'static str>,
    pub preview: PreviewPerf,
    pub batch: DecodeWork,
    pub native_first_text: Option<Duration>,
    pub native_compute: Duration,
}

pub(crate) struct DictationPerf {
    raw_samples: usize,
    vad_samples: usize,
    stop: Instant,
    requested: PreviewSettings,
    model: Option<String>,
    device: Option<String>,
    pub(super) live: LivePerf,
    pub(super) finalization: Option<Duration>,
    pub(super) final_text_at: Option<Instant>,
}

impl DictationPerf {
    pub(crate) fn new(
        raw_samples: usize,
        vad_samples: usize,
        stop: Instant,
        requested: PreviewSettings,
    ) -> Self {
        Self {
            raw_samples,
            vad_samples,
            stop,
            requested,
            model: None,
            device: None,
            live: LivePerf::default(),
            finalization: None,
            final_text_at: None,
        }
    }

    pub(super) fn set_engine(&mut self, model: Option<String>, device: Option<String>) {
        self.model = model;
        self.device = device;
    }

    pub(super) fn note_batch_fallback(&mut self, supports_streaming: bool) {
        let settings = self.live.requested.unwrap_or(self.requested);
        if self.live.applied == Some("FullQuality") && settings.vad_chunking(true) {
            self.live.fallback.get_or_insert("vad_chunking_unavailable");
        }
        if self.live.applied == Some("FullQuality")
            && settings.pseudo(supports_streaming)
            && settings.finalization != PreviewFinalization::FullQuality
        {
            self.live.fallback.get_or_insert("preview_unavailable");
        }
    }

    pub(crate) fn log(mut self, paste: Option<(Instant, Instant)>, outcome: &dyn std::fmt::Debug) {
        let preview = &mut self.live.preview;
        let (avg, median, max, p95, sum) = pass_stats(&mut preview.wall_ms);
        let first_text = preview
            .first_text
            .or(self.live.native_first_text)
            .or_else(|| {
                self.final_text_at.map(|end| {
                    Duration::from_secs_f64(seconds(self.raw_samples))
                        + end.saturating_duration_since(self.stop)
                })
            });
        let applied = self.live.applied.unwrap_or("none");
        let requested = self.live.requested.unwrap_or(self.requested);
        let mode = if requested.during_recording() {
            format!("{:?}", requested.recognition)
        } else {
            "Standard".to_owned()
        };
        let requested = if requested.vad_chunking(true) {
            mode
        } else {
            format!("{mode}/{:?}", requested.finalization)
        };
        let redo = preview.tail.samples + self.live.batch.samples;
        let redo_known = applied != "NativeStreaming";
        log::debug!(
            "Dictation performance | model={:?} device={:?} outcome={outcome:?}\n  \
             recording={:.3}s vad={:.3}s policy={requested}->{applied} fallback={} first_text={}ms\n  \
             preview: passes={} skipped={} avg={}ms median={}ms max={}ms p95={}ms total={sum:.1}ms windows={:.3}s model={}ms window_rtf={}x\n  \
             confirmed={:.3}s ({:.1}%) reused={:.1}% decoded_after_stop={}s tail_rtf={}x effective_final_rtf={}x\n  \
             final={}ms paste={}ms stop_to_paste={}ms",
            self.model.as_deref().unwrap_or("n/a"),
            self.device.as_deref().unwrap_or("n/a"),
            seconds(self.raw_samples), seconds(self.vad_samples),
            self.live.fallback.unwrap_or("-"), millis(first_text),
            preview.passes(), preview.skipped, avg, median, max, p95,
            seconds(preview.work.samples),
            number((!preview.work.timings_missing && preview.work.samples > 0).then_some(preview.work.model_ms)),
            work_rtf(&preview.work),
            seconds(preview.confirmed_samples),
            percent(preview.confirmed_samples, self.vad_samples),
            percent(preview.reused_samples, self.vad_samples),
            number(redo_known.then(|| seconds(redo))),
            work_rtf(if applied == "VadChunking" { &self.live.batch } else { &preview.tail }),
            number(self.finalization.and_then(|d| ratio(self.vad_samples, d.as_secs_f64()))),
            millis(self.finalization),
            millis(paste.map(|(start, end)| end.saturating_duration_since(start))),
            millis(paste.map(|(_, end)| end.saturating_duration_since(self.stop))),
        );
    }
}

fn seconds(samples: usize) -> f64 {
    samples as f64 / 16_000.0
}
fn percent(samples: usize, total: usize) -> f64 {
    if total == 0 {
        0.0
    } else {
        100.0 * samples.min(total) as f64 / total as f64
    }
}
fn number(value: Option<f64>) -> String {
    value.map_or_else(|| "-".to_owned(), |value| format!("{value:.2}"))
}
fn millis(value: Option<Duration>) -> String {
    number(value.map(|d| d.as_secs_f64() * 1000.0))
}
fn ratio(samples: usize, elapsed: f64) -> Option<f64> {
    (samples > 0 && elapsed > 0.0).then(|| seconds(samples) / elapsed)
}
fn work_rtf(work: &DecodeWork) -> String {
    number(
        (!work.timings_missing)
            .then(|| ratio(work.samples, work.model_ms / 1000.0))
            .flatten(),
    )
}

fn pass_stats(values: &mut [f64]) -> (String, String, String, String, f64) {
    if values.is_empty() {
        return (number(None), number(None), number(None), number(None), 0.0);
    }
    values.sort_unstable_by(f64::total_cmp);
    let n = values.len();
    let sum: f64 = values.iter().sum();
    let median = (values[(n - 1) / 2] + values[n / 2]) / 2.0;
    (
        number(Some(sum / n as f64)),
        number(Some(median)),
        number(Some(values[n - 1])),
        number(Some(values[(95 * n).div_ceil(100) - 1])),
        sum,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pass_stats_use_midpoint_median_and_nearest_rank_p95() {
        let mut times = std::array::from_fn::<_, 20, _>(|index| (20 - index) as f64);
        let (avg, median, max, p95, sum) = pass_stats(&mut times);
        assert_eq!(
            (
                avg.as_str(),
                median.as_str(),
                max.as_str(),
                p95.as_str(),
                sum
            ),
            ("10.50", "10.50", "20.00", "19.00", 210.0)
        );
        assert_eq!(pass_stats(&mut []).4, 0.0);
    }
}
