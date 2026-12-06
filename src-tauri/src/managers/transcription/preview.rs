use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};
use std::time::{Duration, Instant};

use transcribe_cpp::{TimestampKind, Transcript};
mod stability;
mod words;
use stability::{compare, confirmed_range, tail_is_worth_decoding, Candidate};
use words::timed_words;

use super::dictation_perf::{LivePerf, PreviewPerf};

use super::{
    emit_stream_text, PreviewScript, RunOutcome, RunSetup, StreamFinalizeReply,
    TranscriptionManager,
};
use crate::engine_supervisor::{CancelMark, EngineError};
use crate::settings::{PreviewFinalization, PreviewProfile, PreviewSettings, PreviewTuning};

const SAMPLES_PER_MS: usize = 16;
const TIMESTAMP_TOLERANCE: usize = 100 * SAMPLES_PER_MS;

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
    committed_words: Vec<Candidate>,
    previous: Vec<Candidate>,
    has_hole: bool,
    boundary_verified: bool,
    next: Instant,
    window_ms: u32,
    interval_ms: u32,
    started: Instant,
    perf: PreviewPerf,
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
        started: Instant,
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
            committed_words: Vec::new(),
            previous: Vec::new(),
            has_hole: false,
            boundary_verified: false,
            next: Instant::now(),
            window_ms: tuning.window_ms,
            interval_ms: tuning.interval_ms,
            started,
            perf: PreviewPerf::default(),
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
        let window_samples = model_audio.len();
        let result = self.tm.engine.try_preview(
            model_audio,
            self.setup.run_options.clone(),
            self.mark,
            self.generation,
            Arc::clone(&self.stopped),
            false,
        );
        let elapsed = start_time.elapsed();
        match &result {
            Ok(Some(transcript)) => {
                self.perf
                    .record_pass(elapsed, window_samples, Some(transcript))
            }
            Ok(None) => self.perf.skipped += 1,
            Err(_) => self.perf.record_pass(elapsed, window_samples, None),
        }
        if self.stopped.load(Ordering::Acquire) {
            return;
        }
        match result {
            Ok(Some(result)) => self.accept(start, result),
            Ok(None) => {}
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
            } else if !self.boundary_verified {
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
            self.perf.skipped
        );
    }

    pub(super) fn finish(
        mut self,
        audio: &[f32],
        model_id: &str,
        perf: &mut LivePerf,
    ) -> StreamFinalizeReply {
        perf.preview = std::mem::take(&mut self.perf);
        let mut fallback = |reason| {
            if self.finalization != PreviewFinalization::FullQuality {
                perf.fallback = Some(reason);
            }
            log::debug!("Preview finalization: policy={:?} reuse=skipped reason={reason} confirmed_ms={} total_ms={}",
                self.finalization, self.anchor / SAMPLES_PER_MS, audio.len() / SAMPLES_PER_MS);
            Ok(None)
        };
        if self.finalization == PreviewFinalization::FullQuality {
            return fallback("full_quality_selected");
        }
        if perf.preview.passes() == 0 {
            return fallback("preview_no_passes");
        }
        if self.committed.is_empty() || self.anchor == 0 {
            return fallback(
                if matches!(
                    self.setup.run_options.timestamps,
                    TimestampKind::Word | TimestampKind::Token
                ) {
                    "no_confirmed_prefix"
                } else {
                    "model_has_no_word_timestamps"
                },
            );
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
        if !tail_is_worth_decoding(audio.len(), origin, self.has_hole, self.boundary_verified) {
            return fallback(if self.has_hole {
                "unrepaired_preview_gap"
            } else if !self.boundary_verified {
                "recent_boundary_unverified"
            } else {
                "tail_would_decode_most_of_recording"
            });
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
        let tail_result = self.tm.run_batch(
            self.mark,
            audio[origin..].to_vec(),
            &self.setup.run_options,
            model_id,
        );
        let mut tail = match tail_result {
            Ok(tail) => tail,
            Err(EngineError::Cancelled) => return Err(EngineError::Cancelled),
            Err(error) => {
                log::debug!("Preview tail decode failed: {error}");
                let outcome = fallback("tail_decode_failed");
                perf.preview.tail.record(audio.len() - origin, None);
                return outcome;
            }
        };
        // Inspect both sides of the boundary, so an ambiguous word or absent
        // timestamps fall back to the full recording.
        let words = timed_words(&mut tail);
        let last = self.committed.split_whitespace().last().unwrap_or_default();
        let Some(boundary) =
            tail_boundary(&words, last, self.anchor - origin, audio.len() - origin).filter(
                |&index| matches_committed_overlap(&self.committed_words, &words[..=index], origin),
            )
        else {
            let outcome = fallback("tail_boundary_unverified");
            perf.preview.tail.record(audio.len() - origin, Some(&tail));
            return outcome;
        };
        perf.preview.tail.record(audio.len() - origin, Some(&tail));
        perf.preview.reused_samples = origin;
        perf.applied = Some("ReusePreview");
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
            paragraphs: false,
        }))
    }

    fn accept(&mut self, origin: usize, mut result: Transcript) {
        let old_anchor = self.anchor;
        let safe_end = self
            .received
            .saturating_sub(self.tuning.unstable_edge_ms as usize * SAMPLES_PER_MS);
        let timed = timed_words(&mut result);
        let continuation = if self.anchor == 0 && origin == 0 {
            Some(0)
        } else if origin <= self.anchor {
            self.committed.split_whitespace().last().and_then(|last| {
                tail_boundary(&timed, last, self.anchor - origin, self.received - origin)
                    .filter(|&index| {
                        matches_committed_overlap(&self.committed_words, &timed[..=index], origin)
                    })
                    .map(|index| index + 1)
            })
        } else {
            None
        };
        let mut words = Vec::new();
        let mut previous_end = origin;
        for word in timed {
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
            words.push(Candidate::new(lo, hi, word.text));
        }
        let continuation = continuation.filter(|&index| !words.is_empty() && index <= words.len());
        self.boundary_verified = continuation.is_some();
        compare(&mut words, &self.previous);
        let selection = confirmed_range(
            &words,
            continuation,
            self.anchor,
            safe_end,
            self.tuning.agreement,
        );
        if continuation.is_none() && old_anchor > 0 && !words.is_empty() {
            self.perf.blocked_preview_stitches += 1;
        }
        let selection = selection.filter(|range| {
            // A changed hypothesis is temporary while a later window can
            // still cover the last confirmed word. Re-anchor only after
            // losing that audio, otherwise one bad pass creates a permanent gap.
            if continuation.is_none() && origin < old_anchor {
                return false;
            }
            let start = continuation.map_or(words[range.start].start, |_| old_anchor);
            // Agreement of individual words can jump over a word that an
            // earlier pass heard. Stop before that unresolved interval.
            let missing = self.previous.iter().any(|prior| {
                prior.end > start.saturating_add(TIMESTAMP_TOLERANCE)
                    && prior.end < words[range.end - 1].end.saturating_sub(TIMESTAMP_TOLERANCE)
                    && !words[range.clone()].iter().any(|word| word.matches(prior))
            });
            if missing {
                self.perf.blocked_preview_stitches += 1;
            }
            !missing
        });
        let mut recovered = false;
        if let Some(run) = &selection {
            if continuation.is_none() {
                recovered = true;
                self.has_hole = true;
                self.perf
                    .preview_gap_ranges
                    .push((old_anchor, words[run.start].start));
                self.committed_words.clear();
                if !self.committed.is_empty() {
                    self.committed.push(' ');
                }
                self.committed.push('…');
                log::debug!(
                    "Preview resynchronized: unverified_range_ms={}..{}",
                    old_anchor / SAMPLES_PER_MS,
                    words[run.start].start / SAMPLES_PER_MS
                );
            }
            let covered_from = if recovered {
                words[run.start].start
            } else {
                old_anchor
            };
            self.perf.confirmed_samples += words[run.end - 1].end.saturating_sub(covered_from);
            for word in &words[run.clone()] {
                self.anchor = word.end;
                if !self.committed.is_empty() {
                    self.committed.push(' ');
                }
                self.committed.push_str(word.text.trim());
                self.committed_words
                    .push(Candidate::new(word.start, word.end, word.text.clone()));
            }
            let keep_from = self
                .anchor
                .saturating_sub(self.tuning.overlap_ms as usize * SAMPLES_PER_MS);
            let first = self
                .committed_words
                .partition_point(|word| word.end < keep_from);
            self.committed_words.drain(..first);
        }
        let confirmed = selection.as_ref().map_or(0, |run| run.len());
        let tentative_start = selection
            .as_ref()
            .map(|run| run.end)
            .or(continuation)
            .unwrap_or_else(|| words.partition_point(|word| word.end <= self.anchor));
        let tentative = if words.is_empty() {
            result.text
        } else {
            words[tentative_start..]
                .iter()
                .map(|word| word.text.trim())
                .collect::<Vec<_>>()
                .join(" ")
        };
        self.previous = words;
        if self.perf.first_text.is_none()
            && !self.stopped.load(Ordering::Acquire)
            && (!self.committed.is_empty() || !tentative.trim().is_empty())
        {
            let elapsed = self.started.elapsed();
            self.perf.first_text = Some(elapsed);
            log::debug!("First preview text after {} ms", elapsed.as_millis());
        }
        if self.visible && !self.stopped.load(Ordering::Acquire) {
            let (committed, tentative) = self.script.convert(&self.committed, &tentative);
            let tentative = if !self.boundary_verified && !recovered && !tentative.is_empty() {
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
            self.previous.len().saturating_sub(tentative_start),
            self.anchor / SAMPLES_PER_MS,
            origin.saturating_sub(old_anchor) / SAMPLES_PER_MS,
            self.boundary_verified
        );
    }
}

fn matches_committed_overlap(
    committed: &[Candidate],
    current: &[transcribe_cpp::Word],
    origin: usize,
) -> bool {
    let interior = origin.saturating_add(TIMESTAMP_TOLERANCE);
    let expected = committed.iter().filter(|word| word.start >= interior);
    let actual = current
        .iter()
        .filter(|word| origin + word.t0_ms as usize * SAMPLES_PER_MS >= interior);
    let expected = expected.collect::<Vec<_>>();
    let actual = actual.collect::<Vec<_>>();
    if expected.is_empty() || actual.is_empty() {
        // The left edge can clip the last word. Only accept an empty
        // interior when neither decode has a whole word inside it.
        return expected.is_empty() && actual.is_empty();
    }
    expected.len() == actual.len()
        && expected.into_iter().zip(actual).all(|(expected, word)| {
            expected.matches(&Candidate::new(
                origin + word.t0_ms as usize * SAMPLES_PER_MS,
                origin + word.t1_ms as usize * SAMPLES_PER_MS,
                word.text.clone(),
            ))
        })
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
