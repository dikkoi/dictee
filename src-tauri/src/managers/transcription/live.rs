//! A recording's live decode: a stream the model decodes as audio arrives,
//! or long-form chunks decoded as the recording goes.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use log::{debug, error, info};
use transcribe_cpp::StreamOptions;

use super::chunked::{ChunkSetup, ChunkedDecode, PendingSetup};
use super::dictation_perf::{LivePerf, PreviewPerf};
use super::policy::LiveDecode;
use super::preview::Preview;
use super::{
    emit_stream_text, join_chunks, lock_perf, PreviewScript, RunOutcome, RunSetup,
    StreamFinalizeReply, StreamPerf, TranscriptionManager,
};
use crate::audio_toolkit::OutputLanguageEvidence;
use crate::engine_supervisor::{EngineError, LoadedInfo, StreamHandle, StreamProgress};
use crate::settings::{get_settings, AppSettings, PreviewSettings};

/// One recording's live decode.
pub(super) struct LiveSession<'a> {
    decoder: LiveDecoder<'a>,
    preview: Option<Preview<'a>>,
    model_id: String,
    vad_chunks: Option<VadChunkDelivery<'a>>,
}

/// A VAD chunk becomes visible only once its final recognition has finished.
struct VadChunkDelivery<'a> {
    tm: &'a TranscriptionManager,
    stopped: Arc<AtomicBool>,
    started: Instant,
    session_id: u32,
    visible: bool,
    paragraphs: bool,
    perf: PreviewPerf,
}

enum LiveDecoder<'a> {
    Idle,
    /// With the run setup its result finishes with.
    Stream(StreamSession<'a>, Box<RunSetup>),
    /// Its setup is resolved by its first chunk.
    Chunked(Box<ChunkedDecode<'a>>),
}

/// A decoded text and the language the model detected in it, if any.
type Decoded = (String, Option<String>);

impl<'a> LiveSession<'a> {
    /// Begins the live decode `mode` picks on the loaded model. `None` when
    /// there is none or it couldn't begin: the recording is then transcribed
    /// in batch when it stops.
    pub(super) fn begin(
        tm: &'a TranscriptionManager,
        mode: LiveDecode,
        info: &LoadedInfo,
        model_id: &str,
        preview: PreviewSettings,
        pseudo: bool,
        stopped: Arc<AtomicBool>,
        session_id: u32,
        started: Instant,
        settings_override: Option<&AppSettings>,
    ) -> Option<Self> {
        if mode == LiveDecode::None && !pseudo {
            return None;
        }
        // The same run setup as the batch path: task + language gated
        // against what the model actually advertises.
        let settings = settings_override.cloned().unwrap_or_else(|| get_settings(&tm.app_handle));
        let plan = tm.language_plan(&settings, model_id, info);
        let visible = !preview.enabled || preview.output.shows_preview();
        let paragraphs = preview.vad_paragraphs
            && preview.paragraph_layout == crate::settings::ParagraphLayout::Current;
        let preview = pseudo.then(|| {
            let setup = tm.setup_for(info, &settings, &plan, &[]);
            let script = PreviewScript::new(
                settings.chinese_script,
                &setup.output_language(&settings, None),
            );
            if visible {
                tm.stream_active.store(true, Ordering::Release);
            }
            Preview::new(
                tm,
                preview,
                setup,
                Arc::clone(&stopped),
                script,
                plan.detects(),
                session_id,
                info.capabilities.max_timestamp_kind,
                started,
            )
        });
        let decoder = match mode {
            LiveDecode::None => LiveDecoder::Idle,
            LiveDecode::Stream => {
                // A stream's language is fixed before any audio, so it can't
                // be detected; a detect plan falls back.
                let setup = tm.setup_for(info, &settings, &plan, &[]);
                let stream =
                    StreamSession::begin(tm, info, &settings, &setup, model_id, visible, started)?;
                LiveDecoder::Stream(stream, Box::new(setup))
            }
            LiveDecode::Chunked | LiveDecode::VadChunks => {
                let backend = (mode == LiveDecode::Chunked).then_some(settings.vad_backend);
                info!("Live chunking started (mode={mode:?}, model='{model_id}')");
                LiveDecoder::Chunked(Box::new(ChunkedDecode::new(
                    tm,
                    tm.engine.cancel_mark(),
                    ChunkSetup::Pending(Box::new(PendingSetup {
                        plan,
                        info: info.clone(),
                        settings,
                    })),
                    model_id,
                    backend,
                )))
            }
        };
        let vad_chunks = (mode == LiveDecode::VadChunks).then(|| {
            tm.stream_active.store(visible, Ordering::Release);
            VadChunkDelivery {
                tm,
                stopped,
                started,
                session_id,
                visible,
                paragraphs,
                perf: PreviewPerf::default(),
            }
        });
        Some(Self {
            decoder,
            preview,
            model_id: model_id.to_owned(),
            vad_chunks,
        })
    }

    pub(super) fn boundary(&mut self, end: usize) {
        let (LiveDecoder::Chunked(chunks), Some(delivery)) =
            (&mut self.decoder, &mut self.vad_chunks)
        else {
            return;
        };
        let started = Instant::now();
        let samples = chunks.close_boundary(end);
        if samples == 0 || delivery.stopped.load(Ordering::Acquire) {
            return;
        }
        let confirmed = if !chunks.failed() && chunks.last_has_text() {
            samples
        } else {
            0
        };
        delivery
            .perf
            .record_chunk(started.elapsed(), chunks.take_work(), confirmed);
        if confirmed > 0 {
            delivery
                .perf
                .first_text
                .get_or_insert_with(|| delivery.started.elapsed());
        }
        if delivery.visible && confirmed > 0 {
            let settings = get_settings(&delivery.tm.app_handle);
            let Some(setup) = chunks.ready_setup() else {
                return;
            };
            let script = PreviewScript::new(
                settings.chinese_script,
                &setup.output_language(&settings, None),
            );
            let (text, _) = script.convert(&chunks.closed_text(delivery.paragraphs), "");
            emit_stream_text(
                &delivery.tm.app_handle,
                &text,
                "",
                Some(delivery.session_id),
            );
        }
    }

    pub(super) fn feed(&mut self, pcm: Vec<f32>) {
        if let Some(preview) = &mut self.preview {
            preview.push(&pcm);
        }
        match &mut self.decoder {
            LiveDecoder::Idle => {}
            LiveDecoder::Stream(stream, _) => stream.feed(pcm),
            LiveDecoder::Chunked(chunks) => chunks.push(pcm),
        }
    }

    pub(super) fn tick(&mut self) {
        if let Some(preview) = &mut self.preview {
            preview.tick();
        }
    }

    /// The live result; `None` to transcribe the recording in batch instead.
    pub(super) fn finish(self, audio: &[f32], perf: &mut LivePerf) -> StreamFinalizeReply {
        if let Some(preview) = self.preview {
            if let Some(outcome) = preview.finish(audio, &self.model_id, perf)? {
                return Ok(Some(outcome));
            }
        }
        match self.decoder {
            LiveDecoder::Idle => Ok(None),
            LiveDecoder::Stream(stream, setup) => {
                let stream_perf = Arc::clone(&stream.perf);
                let result = stream.finish()?;
                let measured = lock_perf(&stream_perf);
                perf.native_first_text = measured.first_text;
                perf.native_compute = measured.stream_compute_elapsed;
                Ok(result.map(|(text, model_detected_language)| {
                    perf.applied = Some("NativeStreaming");
                    RunOutcome {
                        setup: *setup,
                        text,
                        model_detected_language,
                        paragraphs: false,
                    }
                }))
            }
            LiveDecoder::Chunked(chunks) => {
                finish_chunks(*chunks, audio.len(), perf, self.vad_chunks)
            }
        }
    }
}

fn finish_chunks(
    chunks: ChunkedDecode<'_>,
    recorded_samples: usize,
    perf: &mut LivePerf,
    delivery: Option<VadChunkDelivery<'_>>,
) -> Result<Option<RunOutcome>, EngineError> {
    let (vad, paragraphs) = match delivery {
        Some(delivery) => {
            perf.preview = delivery.perf;
            (true, delivery.paragraphs)
        }
        None => (false, false),
    };
    // A failure stops the decode short of the recording; report the failure.
    if chunks.samples() != recorded_samples && !chunks.failed() {
        debug!(
            "Live chunks saw {} of the recording's {} samples; transcribing it in batch",
            chunks.samples(),
            recorded_samples
        );
        if vad {
            perf.fallback = Some("vad_chunk_audio_mismatch");
        }
        return Ok(None);
    }
    let while_recording = chunks.decoded();
    match chunks.finish(&mut perf.batch) {
        Ok((transcripts, setup)) => {
            if while_recording > 0 {
                info!(
                    "{} of {} chunks were decoded while recording",
                    while_recording,
                    transcripts.len()
                );
            }
            let (text, model_detected_language) = join_chunks(transcripts, paragraphs);
            perf.applied = Some(if vad {
                perf.preview.reused_samples = perf.preview.confirmed_samples;
                "VadChunking"
            } else if while_recording == 0 {
                "FullQuality"
            } else {
                "LiveChunks"
            });
            Ok(Some(RunOutcome {
                setup,
                text,
                model_detected_language,
                paragraphs,
            }))
        }
        Err(EngineError::Cancelled) => Err(EngineError::Cancelled),
        Err(e) => {
            info!("Live chunks failed ({}); transcribing in batch", e);
            if vad {
                perf.fallback = Some("vad_chunk_decode_failed");
            }
            Ok(None)
        }
    }
}

/// A stream the model decodes as audio arrives, with preview text emitted
/// to the overlay.
struct StreamSession<'a> {
    tm: &'a TranscriptionManager,
    model_id: String,
    stream: StreamHandle,
    perf: Arc<Mutex<StreamPerf>>,
    /// In auto mode the model's own LID is the best remaining evidence; the
    /// snapshot is only materialized when it can change the outcome.
    want_language: bool,
}

impl<'a> StreamSession<'a> {
    fn begin(
        tm: &'a TranscriptionManager,
        info: &LoadedInfo,
        settings: &AppSettings,
        setup: &RunSetup,
        model_id: &str,
        visible: bool,
        started: Instant,
    ) -> Option<Self> {
        let output_language = setup.output_language(settings, None);

        // Feed results arrive on the engine's thread; this callback only
        // converts and emits preview text.
        let perf = Arc::new(Mutex::new(StreamPerf::new()));
        let on_progress = {
            let perf = Arc::clone(&perf);
            let app_handle = tm.app_handle.clone();
            let preview_script = PreviewScript::new(settings.chinese_script, &output_language);
            move |progress: StreamProgress| {
                let mut perf = lock_perf(&perf);
                perf.record_compute(progress.elapsed);
                perf.record_update(&progress.update);
                if let Some(text) = progress.text {
                    if !text.committed.trim().is_empty() || !text.tentative.trim().is_empty() {
                        perf.first_text.get_or_insert_with(|| started.elapsed());
                    }
                    if visible {
                        perf.record_emit();
                        let (committed, tentative) =
                            preview_script.convert(&text.committed, &text.tentative);
                        emit_stream_text(&app_handle, &committed, &tentative, None);
                    }
                }
                perf.maybe_log();
            }
        };

        // Run the stream in the engine's worker process. Feeds are queued
        // without waiting; a crashed or hung worker makes finalize report no
        // result, and the caller falls back to batch transcription.
        // StreamOptions::default() uses CommitPolicy::Auto and lets the
        // family pick its own streaming strategy (no family-specific ext).
        let stream = match tm.engine.start_stream(
            setup.run_options.clone(),
            StreamOptions::default(),
            on_progress,
        ) {
            Ok(stream) => stream,
            Err(e) => {
                error!("Failed to begin stream: {}", e);
                tm.forget_model_if_engine_dropped(model_id, &e.to_string());
                return None;
            }
        };

        tm.stream_active.store(visible, Ordering::Release);
        info!(
            "Live streaming transcription started (model '{}', backend '{}')",
            model_id, info.backend
        );
        Some(Self {
            tm,
            model_id: model_id.to_string(),
            stream,
            perf,
            want_language: matches!(output_language, OutputLanguageEvidence::Unknown),
        })
    }

    fn feed(&mut self, pcm: Vec<f32>) {
        lock_perf(&self.perf).record_feed(pcm.len());
        self.stream.feed(pcm);
    }

    fn finish(self) -> Result<Option<Decoded>, EngineError> {
        let result = match self.stream.finalize(self.want_language) {
            // After finalize the committed prefix holds the full text;
            // display() = committed + tentative is the safe read.
            Ok(Some(finalized)) => {
                let mut perf = lock_perf(&self.perf);
                perf.record_compute(finalized.elapsed);
                perf.record_update(&finalized.update);
                if finalized.text.full.trim().is_empty() {
                    // A stream can miss what a run over the whole recording
                    // finds, so empty text retries in batch.
                    info!("Live transcription produced no text; retrying in batch");
                    Ok(None)
                } else {
                    Ok(Some((finalized.text.full, finalized.language)))
                }
            }
            Ok(None) => {
                error!(
                    "Live transcription could not be finalized; \
                     falling back to batch transcription"
                );
                self.tm.forget_model_if_engine_dropped(
                    &self.model_id,
                    "live transcription failed and the model could not be restarted",
                );
                Ok(None)
            }
            Err(e) => {
                info!("Live transcription finalize stopped: {}", e);
                Err(e)
            }
        };
        let chars = match &result {
            Ok(Some((text, _))) => text.len(),
            _ => 0,
        };
        lock_perf(&self.perf).log_finalized(chars);
        result
    }
}
