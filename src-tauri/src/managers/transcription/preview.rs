use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};
use std::time::{Duration, Instant};

use transcribe_cpp::{TimestampKind, Transcript};
mod words;
use words::timed_words;

use super::{
    emit_stream_text, PreviewScript, RunOutcome, RunSetup, StreamFinalizeReply,
    TranscriptionManager,
};
use crate::engine_supervisor::{CancelMark, EngineError};
use crate::settings::{PreviewFinalization, PreviewProfile, PreviewSettings, PreviewTuning};

const SAMPLES_PER_MS: usize = 16;
const TIMESTAMP_TOLERANCE: usize = 100 * SAMPLES_PER_MS;

struct Candidate {
    start: usize,
    end: usize,
    text: String,
    agreement: u32,
}

pub(super) struct Preview<'a> {
    tm: &'a TranscriptionManager,
    tuning: PreviewTuning,
    adaptive: bool,
    visible: bool,
    session_id: u32,
    setup: RunSetup,
    finalization: PreviewFinalization,
    detect_language: bool,
    stopped: Arc<AtomicBool>,
    mark: CancelMark,
    generation: u64,
    audio: Vec<f32>,
    received: usize,
    last_received: usize,
    anchor: usize,
    committed: String,
    previous: Vec<Candidate>,
    gap: bool,
    next: Instant,
    window_ms: u32,
    interval_ms: u32,
    started: Instant,
    emitted: bool,
    skipped: u64,
    script: PreviewScript,
}

impl<'a> Preview<'a> {
    pub(super) fn new(
        tm: &'a TranscriptionManager,
        settings: PreviewSettings,
        mut setup: RunSetup,
        stopped: Arc<AtomicBool>,
        script: PreviewScript,
        detect_language: bool,
        session_id: u32,
        max_timestamps: TimestampKind,
    ) -> Self {
        let tuning = settings.effective_tuning();
        let has_words = matches!(max_timestamps, TimestampKind::Word | TimestampKind::Token);
        log::debug!(
            "Pseudo-streaming: recognition={:?} finalization={:?} tuning={tuning:?} timestamps={max_timestamps:?}",
            settings.recognition,
            settings.finalization
        );
        setup.run_options.timestamps = if has_words {
            max_timestamps
        } else {
            TimestampKind::Auto
        };
        Self {
            tm,
            tuning,
            setup,
            stopped,
            script,
            session_id,
            finalization: settings.finalization,
            detect_language,
            adaptive: settings.profile == PreviewProfile::Adaptive,
            visible: settings.output.shows_preview(),
            mark: tm.engine.cancel_mark(),
            generation: tm.engine.worker_generation(),
            audio: Vec::new(),
            received: 0,
            last_received: 0,
            anchor: 0,
            committed: String::new(),
            previous: Vec::new(),
            gap: false,
            next: Instant::now(),
            window_ms: tuning.window_ms,
            interval_ms: tuning.interval_ms,
            started: Instant::now(),
            emitted: false,
            skipped: 0,
        }
    }

    pub(super) fn push(&mut self, pcm: &[f32]) {
        if self.stopped.load(Ordering::Acquire) {
            return;
        }
        self.received += pcm.len();
        self.audio.extend_from_slice(pcm);
        let overflow = self
            .audio
            .len()
            .saturating_sub(self.tuning.max_window_ms as usize * SAMPLES_PER_MS);
        // Drain in blocks to avoid shifting the whole window on every frame.
        if overflow >= 4000 {
            self.audio.drain(..overflow);
        }
    }

    pub(super) fn tick(&mut self) {
        if self.stopped.load(Ordering::Acquire)
            || self.received < self.tuning.first_ms as usize * SAMPLES_PER_MS
            || self.received == self.last_received
            || Instant::now() < self.next
        {
            return;
        }
        self.last_received = self.received;
        let base = self.received - self.audio.len();
        let overlap = self.tuning.overlap_ms as usize * SAMPLES_PER_MS;
        let available = self.anchor.saturating_sub(overlap);
        let desired = self
            .received
            .saturating_sub(self.window_ms as usize * SAMPLES_PER_MS);
        // Keep the boundary and its context while they fit in the configured
        // maximum. Sliding early makes an unconfirmed word a permanent gap.
        let start = base
            .max(
                self.received
                    .saturating_sub(self.tuning.max_window_ms as usize * SAMPLES_PER_MS),
            )
            .max(
                available
                    .max(desired)
                    .min(self.anchor.saturating_sub(overlap / 2)),
            );
        let start_time = Instant::now();
        let model_audio = self.audio[start - base..].to_vec();
        let result = self.tm.engine.try_preview(
            model_audio,
            self.setup.run_options.clone(),
            self.mark,
            self.generation,
            Arc::clone(&self.stopped),
            false,
        );
        let elapsed = start_time.elapsed();
        if self.stopped.load(Ordering::Acquire) {
            return;
        }
        match result {
            Ok(Some(result)) => self.accept(start, result),
            Ok(None) => self.skipped += 1,
            Err(error) => {
                log::info!("Preview disabled for current recording: {error}");
                self.stopped.store(true, Ordering::Release);
                return;
            }
        }
        if self.adaptive && elapsed > Duration::from_millis(50) {
            self.interval_ms =
                ((elapsed.as_millis() * 2) as u32).clamp(self.tuning.interval_ms, 2500);
            if elapsed.as_millis() * 2 > self.tuning.interval_ms as u128 {
                self.window_ms = self.window_ms.saturating_sub(500).max(3000);
            } else if self.gap {
                self.window_ms = (self.window_ms + 500).min(self.tuning.max_window_ms);
            }
        }
        self.next = start_time + Duration::from_millis(self.interval_ms as u64);
        let loaded = self.tm.engine.loaded();
        log::debug!(
            "Preview: device={:?} pass_ms={} interval_ms={} window_ms={} captured_ms={} skipped={}",
            loaded.map(|model| model.device),
            elapsed.as_millis(),
            self.interval_ms,
            (self.received - start) / SAMPLES_PER_MS,
            self.received / SAMPLES_PER_MS,
            self.skipped
        );
    }

    #[cfg(target_os = "windows")]
    pub(super) fn paste_pause(&mut self, dictation: &Arc<crate::live_dictation::Session>) {
        if !dictation.may_paste_pause() || self.stopped.load(Ordering::Acquire) {
            return;
        }
        self.tick();
        if !self.gap && !self.stopped.load(Ordering::Acquire) {
            let settings = crate::settings::get_settings(&self.tm.app_handle);
            let language = self.setup.output_language(&settings, None);
            let committed = super::post_process_transcription_text(
                self.committed.clone(),
                &settings,
                self.setup.custom_words_prompted(),
                &language,
                &self.setup.languages,
            );
            dictation.paste_pause(&self.tm.app_handle, self.anchor, &committed);
        }
    }

    pub(super) fn finish(mut self, audio: &[f32], model_id: &str) -> StreamFinalizeReply {
        let fallback = |reason| {
            log::debug!("Preview finalization: policy={:?} reuse=skipped reason={reason} confirmed_ms={} total_ms={}",
                self.finalization, self.anchor / SAMPLES_PER_MS, audio.len() / SAMPLES_PER_MS);
            Ok(None)
        };
        if self.finalization == PreviewFinalization::FullQuality {
            return fallback("full_quality_selected");
        }
        if self.committed.is_empty() || self.anchor == 0 {
            return fallback("no_confirmed_prefix");
        }
        if self.received > audio.len() || self.anchor > self.received {
            return fallback("preview_audio_mismatch");
        }
        if self.tm.engine.worker_generation() != self.generation {
            return fallback("engine_changed");
        }
        let origin = self
            .anchor
            .saturating_sub(self.tuning.overlap_ms as usize * SAMPLES_PER_MS);
        if origin == 0 {
            return fallback("overlap_covers_prefix");
        }
        if self.finalization == PreviewFinalization::Adaptive && origin < audio.len() / 2 {
            return fallback("insufficient_coverage_for_adaptive");
        }
        // Auto can reuse the prefix if batch setup would send the same inputs
        // to the model. Use its language decision for the final text metadata.
        if self.detect_language {
            let Ok(context) = self.tm.batch_context(audio) else {
                return fallback("batch_language_setup_failed");
            };
            if self.setup.run_options.language != context.setup.run_options.language
                || self.setup.run_options.task != context.setup.run_options.task
                || self.setup.run_options.target_language
                    != context.setup.run_options.target_language
                || self.setup.run_options.vocabulary != context.setup.run_options.vocabulary
            {
                return fallback("batch_decoder_options_differ");
            }
            self.setup.language = context.setup.language;
        }
        let started = Instant::now();
        let tail_ms = (audio.len() - origin) / SAMPLES_PER_MS;
        log::debug!("Preview tail decode: input_ms={tail_ms}");
        let mut tail = match self.tm.run_batch(
            self.mark,
            audio[origin..].to_vec(),
            &self.setup.run_options,
            model_id,
        ) {
            Ok(tail) => tail,
            Err(EngineError::Cancelled) => return Err(EngineError::Cancelled),
            Err(error) => {
                log::debug!("Preview tail decode failed: {error}");
                return fallback("tail_decode_failed");
            }
        };
        // Inspect both sides of the boundary, so an ambiguous word or absent
        // timestamps fall back to the full recording.
        let words = timed_words(&mut tail);
        let last = self.committed.split_whitespace().last().unwrap_or_default();
        let Some(boundary) =
            tail_boundary(&words, last, self.anchor - origin, audio.len() - origin)
        else {
            return fallback("tail_boundary_unverified");
        };
        let mut text = self.committed;
        for word in &words[boundary + 1..] {
            text.push(' ');
            text.push_str(word.text.trim());
        }
        log::debug!(
            "Preview finalization: policy={:?} applied=ReusePreview coverage_pct={} audio_reused_pct={} tail_audio_ms={tail_ms} tail_decode_ms={}",
            self.finalization,
            self.anchor * 100 / audio.len(),
            origin * 100 / audio.len(),
            started.elapsed().as_millis()
        );
        Ok(Some(RunOutcome {
            setup: self.setup,
            text,
            model_detected_language: tail.language,
        }))
    }

    fn accept(&mut self, origin: usize, mut result: Transcript) {
        self.gap = origin > self.anchor;
        let safe_end = self
            .received
            .saturating_sub(self.tuning.unstable_edge_ms as usize * SAMPLES_PER_MS);
        let timed = timed_words(&mut result);
        let continuation = if self.anchor == 0 && origin == 0 {
            Some(0)
        } else if let Some(last) = self
            .committed
            .split_whitespace()
            .last()
            .filter(|_| !self.gap)
        {
            tail_boundary(&timed, last, self.anchor - origin, self.received - origin)
                .map(|index| index + 1)
        } else {
            None
        };
        let mut words = Vec::new();
        let mut previous_end = origin;
        for (index, word) in timed.into_iter().enumerate() {
            let (Ok(lo), Ok(hi)) = (usize::try_from(word.t0_ms), usize::try_from(word.t1_ms))
            else {
                words.clear();
                break;
            };
            let lo = origin.saturating_add(lo.saturating_mul(SAMPLES_PER_MS));
            let hi = origin.saturating_add(hi.saturating_mul(SAMPLES_PER_MS));
            if lo >= hi || hi < previous_end || hi > self.received.saturating_add(320) {
                words.clear();
                break;
            }
            previous_end = hi;
            if continuation.map_or_else(|| lo + (hi - lo) / 2 > self.anchor, |start| index >= start)
            {
                words.push(Candidate {
                    start: lo,
                    end: hi,
                    text: word.text,
                    agreement: 1,
                });
            }
        }
        let mut confirmed = 0;
        if continuation.is_some() {
            for (index, word) in words.iter_mut().enumerate() {
                if let Some(previous) = self.previous.get(index) {
                    if word.text.to_lowercase() == previous.text.to_lowercase()
                        && word.start.abs_diff(previous.start) <= TIMESTAMP_TOLERANCE
                        && word.end.abs_diff(previous.end) <= TIMESTAMP_TOLERANCE
                    {
                        word.agreement += previous.agreement;
                    }
                }
                if confirmed == index
                    && word.end > self.anchor
                    && word.end <= safe_end
                    && word.agreement >= self.tuning.agreement
                {
                    confirmed += 1;
                }
            }
        }
        // The next pass filters out words whose midpoint is before the
        // anchor. Keep an overlapping group tentative until all of it agrees.
        while confirmed > 0
            && words.get(confirmed).is_some_and(|next| {
                next.start + (next.end - next.start) / 2 <= words[confirmed - 1].end
            })
        {
            confirmed -= 1;
        }
        for word in &words[..confirmed] {
            self.anchor = word.end;
            if !self.committed.is_empty() {
                self.committed.push(' ');
            }
            self.committed.push_str(word.text.trim());
        }
        self.previous = words.into_iter().skip(confirmed).collect();
        let tentative = if self.previous.is_empty() && confirmed == 0 {
            result.text
        } else {
            self.previous
                .iter()
                .map(|word| word.text.trim())
                .collect::<Vec<_>>()
                .join(" ")
        };
        if self.visible && !self.stopped.load(Ordering::Acquire) {
            if !self.emitted && (!self.committed.is_empty() || !tentative.trim().is_empty()) {
                self.emitted = true;
                log::debug!(
                    "First preview text after {} ms",
                    self.started.elapsed().as_millis()
                );
            }
            let (committed, tentative) = self.script.convert(&self.committed, &tentative);
            let tentative = if self.gap {
                format!("… {tentative}")
            } else {
                tentative
            };
            emit_stream_text(
                &self.tm.app_handle,
                &committed,
                &tentative,
                Some(self.session_id),
            );
        }
        log::debug!(
            "Preview text: confirmed_words={} tentative_words={} confirmed_ms={} uncovered_ms={} accepted={confirmed} boundary_verified={}",
            self.committed.split_whitespace().count(),
            self.previous.len(),
            self.anchor / SAMPLES_PER_MS,
            origin.saturating_sub(self.anchor) / SAMPLES_PER_MS,
            continuation.is_some()
        );
    }
}

fn tail_boundary(
    words: &[transcribe_cpp::Word],
    last: &str,
    anchor: usize,
    samples: usize,
) -> Option<usize> {
    let mut boundary = None;
    let mut previous_end = 0;
    let last = last.to_lowercase();
    for (index, word) in words.iter().enumerate() {
        let end = usize::try_from(word.t1_ms)
            .ok()?
            .saturating_mul(SAMPLES_PER_MS);
        if word.t0_ms < 0
            || word.t1_ms <= word.t0_ms
            || end < previous_end
            || end > samples.saturating_add(320)
            || word.text.trim().is_empty()
        {
            return None;
        }
        previous_end = end;
        if end.abs_diff(anchor) <= TIMESTAMP_TOLERANCE && word.text.trim().to_lowercase() == last {
            if boundary.replace(index).is_some() {
                return None;
            }
        }
    }
    boundary
}

#[cfg(test)]
mod tests {
    use super::*;
    use transcribe_cpp::Word;

    fn word(text: &str, t0_ms: i64, t1_ms: i64) -> Word {
        Word {
            text: text.into(),
            t0_ms,
            t1_ms,
            ..Word::default()
        }
    }

    #[test]
    fn tail_preserves_distinct_words_in_the_boundary_frame() {
        let words = [word("Да,", 0, 40), word("да.", 0, 40)];
        assert_eq!(tail_boundary(&words, "да,", 40 * 16, 160 * 16), Some(0));
    }

    #[test]
    fn tail_rejects_ambiguous_repeat_at_the_boundary() {
        let words = [word("да", 0, 40), word("да", 40, 80)];
        assert_eq!(tail_boundary(&words, "да", 40 * 16, 160 * 16), None);
    }
}
