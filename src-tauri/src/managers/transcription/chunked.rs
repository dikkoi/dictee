//! Long-form chunked decoding, shared by a live recording and a batch clip:
//! both cut the same audio at the same pauses and decode it the same way.

use std::time::Instant;

use log::info;
use transcribe_cpp::Transcript;

use super::{DecodeWork, RunSetup, TranscriptionManager};
use crate::audio_toolkit::chunking::Chunker;
use crate::engine_supervisor::{CancelMark, EngineError, LoadedInfo};
use crate::language_detection::Plan;
use crate::managers::audio::create_detector;
use crate::settings::{AppSettings, VadBackend};

/// How a chunked decode's runs are set up: known up front (a whole clip), or
/// once the first chunk's audio can pick the language (a live recording).
pub(super) enum ChunkSetup {
    Ready(Box<RunSetup>),
    Pending(Box<PendingSetup>),
}

/// What a chunked decode's setup is resolved from.
pub(super) struct PendingSetup {
    pub plan: Plan,
    pub info: LoadedInfo,
    pub settings: AppSettings,
}

impl ChunkSetup {
    /// The setup, resolving a pending one with `audio`.
    fn resolve(&mut self, tm: &TranscriptionManager, audio: &[f32]) -> &RunSetup {
        if let Self::Pending(pending) = self {
            let setup = tm.setup_for(&pending.info, &pending.settings, &pending.plan, audio);
            *self = Self::Ready(Box::new(setup));
        }
        match self {
            Self::Ready(setup) => setup,
            Self::Pending(_) => unreachable!("resolved above"),
        }
    }
}

/// Cuts audio at pauses as it arrives and decodes each chunk once its cut is
/// certain, so a recording has only its last chunk left when it stops.
pub(super) struct ChunkedDecode<'a> {
    tm: &'a TranscriptionManager,
    /// Every chunk's run stops with one cancel.
    mark: CancelMark,
    setup: ChunkSetup,
    model_id: String,
    input: ChunkInput,
    transcripts: Vec<Transcript>,
    /// The first run that failed or was cancelled; nothing more is decoded
    /// after it.
    failure: Option<EngineError>,
    work: DecodeWork,
}

enum ChunkInput {
    LongForm(Chunker),
    Pauses { pending: Vec<f32>, samples: usize },
}

impl<'a> ChunkedDecode<'a> {
    pub(super) fn new(
        tm: &'a TranscriptionManager,
        mark: CancelMark,
        setup: ChunkSetup,
        model_id: &str,
        long_form_backend: Option<VadBackend>,
    ) -> Self {
        // The VAD is only loaded if the audio turns out long enough to cut.
        let input = match long_form_backend {
            Some(backend) => {
                let app_handle = tm.app_handle.clone();
                ChunkInput::LongForm(Chunker::new(Box::new(move || {
                    create_detector(backend, &app_handle)
                })))
            }
            None => ChunkInput::Pauses {
                pending: Vec::new(),
                samples: 0,
            },
        };
        Self {
            tm,
            mark,
            setup,
            model_id: model_id.to_string(),
            input,
            transcripts: Vec::new(),
            failure: None,
            work: DecodeWork::default(),
        }
    }

    /// A whole clip's chunks, decoded in order, and the setup they ran with.
    pub(super) fn decode_clip(
        tm: &'a TranscriptionManager,
        mark: CancelMark,
        setup: ChunkSetup,
        audio: Vec<f32>,
        model_id: &str,
        backend: VadBackend,
        work: &mut DecodeWork,
    ) -> Result<(Vec<Transcript>, RunSetup), EngineError> {
        let mut decode = Self::new(tm, mark, setup, model_id, Some(backend));
        decode.push(audio);
        work.merge(std::mem::take(&mut decode.work));
        decode.finish(work)
    }

    /// Samples pushed so far.
    pub(super) fn samples(&self) -> usize {
        match &self.input {
            ChunkInput::LongForm(chunker) => chunker.samples(),
            ChunkInput::Pauses { samples, .. } => *samples,
        }
    }

    /// Chunks decoded so far.
    pub(super) fn decoded(&self) -> usize {
        self.transcripts.len()
    }

    /// Whether a failure already ended the decode; [`finish`](Self::finish)
    /// reports it.
    pub(super) fn failed(&self) -> bool {
        self.failure.is_some()
    }

    /// Adds audio, decoding each chunk it makes certain.
    pub(super) fn push(&mut self, pcm: Vec<f32>) {
        if self.failure.is_some() {
            return;
        }
        match &mut self.input {
            ChunkInput::LongForm(chunker) => {
                let chunks = chunker.push(pcm);
                self.decode(chunks);
            }
            ChunkInput::Pauses { pending, samples } => {
                *samples += pcm.len();
                pending.extend(pcm);
            }
        }
    }

    /// Capture sends a cut after the corresponding audio on the same FIFO.
    pub(super) fn close_boundary(&mut self, end: usize) -> usize {
        let ChunkInput::Pauses { pending, samples } = &mut self.input else {
            return 0;
        };
        if *samples != end || pending.is_empty() || self.failure.is_some() {
            return 0;
        }
        let pcm = std::mem::take(pending);
        let size = pcm.len();
        self.decode([pcm]);
        size
    }

    pub(super) fn take_work(&mut self) -> DecodeWork {
        std::mem::take(&mut self.work)
    }

    pub(super) fn closed_text(&self, paragraphs: bool) -> String {
        let texts: Vec<_> = self
            .transcripts
            .iter()
            .map(|part| part.text.as_str())
            .collect();
        crate::audio_toolkit::chunking::join_transcripts(&texts, paragraphs)
    }

    pub(super) fn last_has_text(&self) -> bool {
        self.transcripts
            .last()
            .is_some_and(|part| !part.text.trim().is_empty())
    }

    pub(super) fn ready_setup(&self) -> Option<&RunSetup> {
        match &self.setup {
            ChunkSetup::Ready(setup) => Some(setup),
            ChunkSetup::Pending(_) => None,
        }
    }

    /// Decodes what is left. Every chunk's transcript in order and the setup
    /// they ran with, or the run that failed or was cancelled.
    pub(super) fn finish(
        mut self,
        work: &mut DecodeWork,
    ) -> Result<(Vec<Transcript>, RunSetup), EngineError> {
        if self.failure.is_none() {
            let chunks = match &mut self.input {
                ChunkInput::LongForm(chunker) => chunker.finish(),
                ChunkInput::Pauses { pending, .. } if !pending.is_empty() => {
                    vec![std::mem::take(pending)]
                }
                ChunkInput::Pauses { .. } => Vec::new(),
            };
            self.decode(chunks);
        }
        work.merge(std::mem::take(&mut self.work));
        if let Some(failure) = self.failure {
            return Err(failure);
        }
        if self.transcripts.len() > 1 {
            info!(
                "Decoded {:.1}s of audio in {} chunks",
                self.samples() as f64 / 16_000.0,
                self.transcripts.len()
            );
        }
        // No chunk at all (no audio) still needs a setup to finish with.
        self.setup.resolve(self.tm, &[]);
        let ChunkSetup::Ready(setup) = self.setup else {
            unreachable!("resolved above")
        };
        Ok((self.transcripts, *setup))
    }

    fn decode(&mut self, chunks: impl IntoIterator<Item = Vec<f32>>) {
        for chunk in chunks {
            if self.failure.is_some() {
                return;
            }
            // The first chunk picks the language for every chunk.
            let run_options = self.setup.resolve(self.tm, &chunk).run_options.clone();
            let audio_secs = chunk.len() as f64 / 16_000.0;
            let started = Instant::now();
            let samples = chunk.len();
            let result = self
                .tm
                .run_batch(self.mark, chunk, &run_options, &self.model_id);
            self.work.record(samples, result.as_ref().ok());
            match result {
                Ok(transcript) => {
                    self.transcripts.push(transcript);
                    // Real-time factor: audio seconds decoded per second of
                    // wall clock. Floored so a near-instant decode reports a
                    // large factor instead of infinity.
                    let elapsed_secs = started.elapsed().as_secs_f64().max(1e-6);
                    info!(
                        "Decoded long-form chunk {} ({:.1}s of audio) in {:.2}s ({:.0}x real time)",
                        self.transcripts.len(),
                        audio_secs,
                        elapsed_secs,
                        audio_secs / elapsed_secs
                    );
                }
                Err(e) => {
                    info!("Chunk decoding stopped: {}", e);
                    self.failure = Some(e);
                }
            }
        }
    }
}
