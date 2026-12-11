use std::path::PathBuf;
use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant};

use anyhow::{ensure, Result};
use handy_recorder::{AudioChunk, Sink};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use specta::Type;
use tauri::{AppHandle, Manager};
use tauri_plugin_dialog::DialogExt;

use super::dictation_perf::LivePerf;
use super::policy::LiveDecode;
use super::{
    apply_paragraph_layout, engine_error, finish_text, join_chunks, BatchContext, DecodeWork,
    LiveSession, RunOutcome, TranscriptionManager,
};
use crate::audio_toolkit::{decode_audio_file, CaptureSink, VadPolicy};
use crate::engine_supervisor::{DeviceSelector, EngineSupervisor, LoadSpec};
use crate::managers::audio::{create_capture_vad, create_detector};
use crate::managers::history::HistoryManager;
use crate::managers::model::AUDIO_CPP_MODEL;
use crate::storage::audio_cpp_dir;
use crate::settings::{
    get_settings, PreviewFinalization, RecognitionMode, RecognitionOutput, VadBackend,
};
use transcribe_cpp::Backend;

#[derive(Clone, Serialize, Deserialize, Type)]
pub struct BenchmarkModel {
    id: String,
    name: String,
    engine: String,
    streaming: bool,
}

#[derive(Serialize, Type)]
pub struct BenchmarkCatalog {
    models: Vec<BenchmarkModel>,
    vulkan: bool,
    gigaam_vad: bool,
}

#[derive(Deserialize, Type)]
pub struct BenchmarkCase {
    history_id: Option<i64>,
    path: Option<String>,
    model: String,
    vad: Option<VadBackend>,
    mode: RecognitionMode,
    live: bool,
    #[serde(default)]
    fast: bool,
    vulkan: bool,
    context_ms: Option<u16>,
    phrase_end: Option<PhraseEnd>,
}

#[derive(Debug, Clone, Copy, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
enum PhraseEnd {
    Gigaam,
    Pause,
}

#[derive(Serialize, Type)]
pub struct BenchmarkResult {
    text: String,
    actual_mode: String,
    device: String,
    fallback: Option<String>,
    audio_ms: f64,
    kept_ms: f64,
    kept_samples: usize,
    pcm_sha256: String,
    fast: bool,
    load_ms: f64,
    warmup_ms: Option<f64>,
    vad_ms: f64,
    decode_ms: f64,
    first_text_ms: Option<f64>,
    total_ms: f64,
    stop_to_text_ms: Option<f64>,
    chunks: Option<usize>,
    boundary_samples: Option<Vec<usize>>,
    decoded_at_boundaries: Option<usize>,
    pause_ms: Option<u32>,
    preview: Option<BenchmarkPreview>,
}

#[derive(Serialize, Type)]
struct BenchmarkPreview {
    finalization: PreviewFinalization,
    passes: usize,
    skipped: u64,
    confirmed_ms: f64,
    reused_ms: f64,
    blocked_stitches: usize,
    gap_ranges_ms: Vec<(f64, f64)>,
}

#[tauri::command]
#[specta::specta]
pub async fn benchmark_catalog(app: AppHandle) -> Result<BenchmarkCatalog, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let tm = app.state::<Arc<TranscriptionManager>>();
        let mut models: Vec<_> = tm
            .model_manager
            .get_available_models()
            .into_iter()
            .filter(|model| model.is_downloaded)
            .map(|m| BenchmarkModel {
                id: m.id,
                name: m.name,
                engine: "transcribe.cpp".into(),
                streaming: m.supports_streaming,
            })
            .collect();
        let assets = audio_cpp_dir().ok();
        if cfg!(all(windows, target_arch = "x86_64"))
            && assets
                .as_ref()
                .is_some_and(|dir| dir.join("audiocpp.dll").is_file())
        {
            if let Some(m) = tm
                .model_manager
                .get_model_info(AUDIO_CPP_MODEL)
                .filter(|m| m.is_downloaded)
            {
                models.push(BenchmarkModel {
                    id: m.id,
                    name: m.name,
                    engine: "audio.cpp".into(),
                    streaming: true,
                });
            }
        }
        let vulkan = super::transcribe_compute_devices(&tm.engine)
            .unwrap_or_default()
            .iter()
            .any(|d| d.is_gpu() && d.kind.eq_ignore_ascii_case("vulkan"));
        BenchmarkCatalog {
            models,
            vulkan,
            gigaam_vad: cfg!(all(windows, target_arch = "x86_64"))
                && assets.is_some_and(|dir| {
                    dir.join("gigaam_vad.dll").is_file() && dir.join("gigaam-v4-vad.gguf").is_file()
                }),
        }
    })
    .await
    .map_err(|error| error.to_string())
}

#[tauri::command]
#[specta::specta]
pub async fn benchmark_export(app: AppHandle, json: String) -> Result<Option<String>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let mut dialog = app.dialog().file();
        if let Some(path) = crate::storage::documents_path(&app).filter(|path| path.is_dir()) {
            dialog = dialog.set_directory(path);
        }
        let Some(destination) = dialog
            .set_file_name("dictee-benchmark.json")
            .add_filter("JSON", &["json"])
            .blocking_save_file()
        else {
            return Ok(None);
        };
        let path = destination.into_path().map_err(|error| error.to_string())?;
        std::fs::write(&path, json).map_err(|error| error.to_string())?;
        Ok(Some(path.to_string_lossy().into_owned()))
    })
    .await
    .map_err(|error| error.to_string())?
}

#[tauri::command]
#[specta::specta]
pub async fn benchmark_run(app: AppHandle, case: BenchmarkCase) -> Result<BenchmarkResult, String> {
    let path = match (&case.history_id, &case.path) {
        (Some(id), None) => {
            let history = app.state::<Arc<HistoryManager>>();
            let entry = history
                .get_entry_by_id(*id)
                .await
                .map_err(|e| e.to_string())?
                .ok_or_else(|| "Recording no longer exists".to_string())?;
            history.get_audio_file_path(&entry.file_name)
        }
        (None, Some(path)) => PathBuf::from(path),
        _ => return Err("Choose a single recording".into()),
    };
    tauri::async_runtime::spawn_blocking(move || {
        let tm = app.state::<Arc<TranscriptionManager>>();
        execute(&tm, case, path).map_err(|e| format!("{e:#}"))
    })
    .await
    .map_err(|e| e.to_string())?
}

fn ms(duration: Duration) -> f64 {
    duration.as_secs_f64() * 1000.0
}

fn pcm_sha256(parts: impl IntoIterator<Item = impl AsRef<[f32]>>) -> String {
    let mut hash = Sha256::new();
    for part in parts {
        for sample in part.as_ref() {
            hash.update(sample.to_le_bytes());
        }
    }
    format!("{:x}", hash.finalize())
}

enum CaptureEvent {
    Samples(Vec<f32>),
    Boundary(usize),
}

fn execute(
    base: &TranscriptionManager,
    case: BenchmarkCase,
    path: PathBuf,
) -> Result<BenchmarkResult> {
    let whole_mode = !case.live && case.mode != RecognitionMode::Standard;
    ensure!(
        !whole_mode || case.mode == RecognitionMode::VadChunking,
        "This mode requires live replay"
    );
    ensure!(
        case.mode != RecognitionMode::VadChunking || case.vad.is_some(),
        "VAD Chunking requires a detector"
    );
    let live_chunks = case.live && case.mode == RecognitionMode::VadChunking;
    ensure!(
        !case.fast || (case.live && (case.mode == RecognitionMode::Standard || live_chunks)),
        "Fast Simulation is available for live Standard and VAD Chunking"
    );
    ensure!(
        case.phrase_end.is_none() || (live_chunks && case.vad == Some(VadBackend::Gigaam)),
        "Phrase ending can be selected for live VAD Chunking with GigaAM"
    );
    let audio_cpp = case.model == AUDIO_CPP_MODEL;
    let context_supported = audio_cpp && case.live && case.mode == RecognitionMode::NativeStreaming;
    ensure!(
        case.context_ms.is_none() || context_supported,
        "Context is unavailable for this combination"
    );
    let pcm = decode_audio_file(&path)?;
    ensure!(!pcm.is_empty(), "Empty recording");
    let model_path = base.model_manager.get_model_path(&case.model)?;
    let backend = if case.vulkan {
        Backend::Vulkan
    } else {
        Backend::Cpu
    };
    let device = if audio_cpp {
        let dir = audio_cpp_dir()?;
        let device = if case.vulkan {
            std::fs::read_to_string(dir.join("vulkan-device.txt"))?
                .trim()
                .parse()?
        } else {
            0
        };
        DeviceSelector::AudioCpp {
            library: dir.join("audiocpp.dll"),
            device,
            context_ms: case.context_ms,
        }
    } else {
        DeviceSelector::Auto
    };

    // The lab owns its worker and never changes the live app's loaded model,
    // settings, overlay, History entries, or clipboard.
    let mut tm = base.clone();
    tm.engine = EngineSupervisor::new(case.vulkan);
    tm.stream_active = Arc::new(std::sync::atomic::AtomicBool::new(false));
    tm.last_activity = Arc::new(std::sync::atomic::AtomicU64::new(0));
    tm.current_model_id = Arc::default();
    tm.shutdown_signal = Arc::default();
    tm.watcher_handle = Arc::default();
    let mut settings = get_settings(&tm.app_handle);
    settings.use_audio_cpp = audio_cpp;
    settings.selected_model = case.model.clone();
    settings.vad_enabled = case.vad.is_some();
    if let Some(vad) = case.vad {
        settings.vad_backend = vad;
    }
    settings.preview.enabled = true;
    settings.preview.recognition = case.mode;
    settings.preview.output = RecognitionOutput::BackgroundRecognition;
    if let Some(phrase_end) = case.phrase_end {
        settings.preview.vad_gigaam_endpoint = matches!(phrase_end, PhraseEnd::Gigaam);
    }
    let pause_ms = (live_chunks
        && !(settings.vad_backend == VadBackend::Gigaam && settings.preview.vad_gigaam_endpoint))
        .then(|| settings.preview.vad_pause_ms());

    let load = Instant::now();
    let info = tm
        .engine
        .load(LoadSpec {
            path: model_path,
            backend,
            device,
        })
        .map_err(engine_error)?;
    let load_ms = ms(load.elapsed());
    ensure!(
        info.on_gpu == case.vulkan,
        "The requested compute backend was unavailable"
    );
    ensure!(
        case.mode != RecognitionMode::NativeStreaming || info.capabilities.supports_streaming,
        "This model does not support native streaming"
    );
    let pseudo = case.live
        && settings
            .preview
            .pseudo(info.capabilities.supports_streaming);
    let warmup_ms = if pseudo && info.on_gpu {
        let warmup = Instant::now();
        ensure!(
            tm.warmup_loaded(Arc::default()).map_err(engine_error)?,
            "Could not warm up the GPU for Sliding Window"
        );
        Some(ms(warmup.elapsed()))
    } else {
        None
    };
    let audio_ms = pcm.len() as f64 / 16.0;
    let started = Instant::now();
    let mut perf = LivePerf::default();
    let mut vad_ms = 0.0;
    let chunks;
    let kept_samples;
    let fingerprint;
    let mut decode_ms = 0.0;
    let mut boundary_samples = live_chunks.then(Vec::new);
    let (outcome, stop) = if case.live {
        let native = settings
            .preview
            .native(info.capabilities.supports_streaming);
        let mode = if live_chunks {
            LiveDecode::VadChunks
        } else if native {
            LiveDecode::Stream
        } else {
            LiveDecode::None
        };
        let mut live = LiveSession::begin(
            &tm,
            mode,
            &info,
            &case.model,
            settings.preview,
            pseudo,
            Arc::default(),
            0,
            started,
            Some(&settings),
        );
        ensure!(
            (mode == LiveDecode::None && !pseudo) || live.is_some(),
            "Could not start the selected live mode"
        );
        let policy = if let Some(pause_ms) = pause_ms {
            VadPolicy::Pauses { pause_ms }
        } else if live_chunks {
            VadPolicy::GigaamPauses
        } else if native {
            VadPolicy::Streaming
        } else {
            VadPolicy::Offline
        };
        let (send, events) = mpsc::channel();
        let on_pcm = send.clone();
        let mut sink = if let Some(vad) = case.vad {
            let capture = create_capture_vad(vad, &tm.app_handle)?;
            let (ready, _) = mpsc::channel();
            Some(
                CaptureSink::new(
                    capture,
                    policy,
                    Arc::new(|_| {}),
                    Arc::new(move |block| {
                        let _ = on_pcm.send(CaptureEvent::Samples(block.to_vec()));
                    }),
                    ready,
                )
                .with_boundaries(Arc::new(move |end| {
                    let _ = send.send(CaptureEvent::Boundary(end));
                })),
            )
        } else {
            None
        };
        let frame = sink.as_ref().map_or(512, |s| s.frame_samples());
        let start_audio = Instant::now();
        let mut offset = 0;
        for block in pcm.chunks(frame) {
            offset += block.len();
            if !case.fast {
                let deadline = start_audio + Duration::from_secs_f64(offset as f64 / 16_000.0);
                std::thread::sleep(deadline.saturating_duration_since(Instant::now()));
            }
            if let Some(sink) = &mut sink {
                let start = Instant::now();
                let mut padded = vec![0.0; frame];
                padded[..block.len()].copy_from_slice(block);
                sink.process_chunk(AudioChunk {
                    samples: &padded,
                    sample_rate: 16_000,
                    channels: 1,
                    valid_frames: block.len(),
                });
                vad_ms += ms(start.elapsed());
                for event in events.try_iter() {
                    match event {
                        CaptureEvent::Samples(block) => {
                            if let Some(live) = &mut live {
                                live.feed(block);
                            }
                        }
                        CaptureEvent::Boundary(end) => {
                            if let Some(boundaries) = &mut boundary_samples {
                                boundaries.push(end);
                            }
                            if let Some(live) = &mut live {
                                live.boundary(end);
                            }
                        }
                    }
                }
            } else if let Some(live) = &mut live {
                live.feed(block.to_vec());
            }
            if let Some(live) = &mut live {
                live.tick();
            }
        }
        let stop = start_audio + Duration::from_secs_f64(pcm.len() as f64 / 16000.0);
        let filtered = sink.map_or(pcm, |s| s.finish().samples);
        kept_samples = filtered.len();
        fingerprint = pcm_sha256([&filtered]);
        chunks = boundary_samples.as_ref().map(Vec::len);
        let result = match live {
            Some(live) => live.finish(&filtered, &mut perf).map_err(engine_error)?,
            None => None,
        };
        decode_ms += ms(perf.native_compute) + perf.preview.pass_total_ms();
        let outcome = match result {
            Some(result) => result,
            None => {
                let full_quality =
                    pseudo && settings.preview.finalization == PreviewFinalization::FullQuality;
                if !full_quality
                    && !matches!(case.mode, RecognitionMode::Standard | RecognitionMode::Auto)
                {
                    perf.fallback.get_or_insert("batch_after_live");
                }
                let batch_started = Instant::now();
                let result = batch(
                    &tm,
                    filtered,
                    &info,
                    &case.model,
                    &settings,
                    &mut perf.batch,
                )?;
                decode_ms += ms(batch_started.elapsed());
                result
            }
        };
        (outcome, stop)
    } else {
        let setup = tm.setup_for(
            &info,
            &settings,
            &tm.language_plan(&settings, &case.model, &info),
            &pcm,
        );
        let segmentation = Instant::now();
        let parts = if case.mode == RecognitionMode::VadChunking {
            segment(&tm, &pcm, settings.vad_backend)?
        } else if let Some(vad) = case.vad {
            let capture = create_capture_vad(vad, &tm.app_handle)?;
            let (ready, _) = mpsc::channel();
            let mut sink = CaptureSink::new(
                capture,
                VadPolicy::Offline,
                Arc::new(|_| {}),
                Arc::new(|_| {}),
                ready,
            );
            let frame = sink.frame_samples();
            for block in pcm.chunks(frame) {
                let mut padded = vec![0.0; frame];
                padded[..block.len()].copy_from_slice(block);
                sink.process_chunk(AudioChunk {
                    samples: &padded,
                    sample_rate: 16_000,
                    channels: 1,
                    valid_frames: block.len(),
                });
            }
            let kept = sink.finish().samples;
            if kept.is_empty() {
                Vec::new()
            } else {
                vec![kept]
            }
        } else {
            vec![pcm]
        };
        vad_ms = ms(segmentation.elapsed());
        kept_samples = parts.iter().map(Vec::len).sum();
        fingerprint = pcm_sha256(parts.iter());
        chunks = Some(parts.len());
        let mut transcripts = Vec::new();
        let decode_started = Instant::now();
        for part in parts {
            transcripts.push(
                tm.engine
                    .transcribe(part, setup.run_options.clone())
                    .map_err(engine_error)?,
            );
        }
        decode_ms = ms(decode_started.elapsed());
        let (text, model_detected_language) =
            join_chunks(transcripts, case.mode == RecognitionMode::VadChunking);
        (
            RunOutcome {
                setup,
                text,
                model_detected_language,
                paragraphs: false,
            },
            started,
        )
    };
    let paragraphs = outcome.paragraphs;
    let text = apply_paragraph_layout(
        finish_text(outcome, &settings),
        settings.preview,
        paragraphs,
    );
    let total_ms = ms(started.elapsed());
    let final_ms = (!case.fast).then(|| ms(stop.elapsed()));
    let kept_ms = kept_samples as f64 / 16.0;
    let result = BenchmarkResult {
        text,
        actual_mode: perf
            .applied
            .unwrap_or(if whole_mode { "FileChunks" } else { "Standard" })
            .into(),
        device: format!("{} ({})", info.device, info.backend),
        fallback: perf.fallback.map(str::to_owned),
        audio_ms,
        kept_ms,
        kept_samples,
        pcm_sha256: fingerprint,
        fast: case.fast,
        load_ms,
        warmup_ms,
        vad_ms,
        decode_ms,
        first_text_ms: perf
            .native_first_text
            .or(perf.preview.first_text)
            .filter(|_| !case.fast)
            .map(ms),
        total_ms,
        stop_to_text_ms: final_ms,
        chunks,
        boundary_samples,
        decoded_at_boundaries: live_chunks.then(|| perf.preview.passes()),
        pause_ms,
        preview: pseudo.then(|| BenchmarkPreview {
            finalization: settings.preview.finalization,
            passes: perf.preview.passes(),
            skipped: perf.preview.skipped,
            confirmed_ms: perf.preview.confirmed_samples as f64 / 16.0,
            reused_ms: perf.preview.reused_samples as f64 / 16.0,
            blocked_stitches: perf.preview.blocked_preview_stitches,
            gap_ranges_ms: perf
                .preview
                .preview_gap_ranges
                .iter()
                .map(|&(start, end)| (start as f64 / 16.0, end as f64 / 16.0))
                .collect(),
        }),
    };
    log::info!("Benchmark | model={} vad={:?} requested={:?} actual={} device={} context={:?} live={} fast={} audio={:.0}ms kept={:.0}ms load={:.1}ms vad={:.1}ms total={:.1}ms finish_ms={:?} chunks={:?} phrase_end={:?} pause_ms={:?} fallback={:?}",
        case.model, case.vad, case.mode, result.actual_mode, result.device, case.context_ms,
        case.live, case.fast, audio_ms, kept_ms, load_ms, vad_ms, total_ms, final_ms, chunks, case.phrase_end, pause_ms, result.fallback);
    Ok(result)
}

fn batch(
    tm: &TranscriptionManager,
    audio: Vec<f32>,
    info: &super::LoadedInfo,
    model: &str,
    settings: &crate::settings::AppSettings,
    work: &mut DecodeWork,
) -> Result<RunOutcome> {
    let setup = tm.setup_for(
        info,
        settings,
        &tm.language_plan(settings, model, info),
        &audio,
    );
    if audio.is_empty() {
        return Ok(RunOutcome {
            setup,
            text: String::new(),
            model_detected_language: None,
            paragraphs: false,
        });
    }
    if !settings.vad_enabled {
        let result = tm
            .engine
            .transcribe(audio, setup.run_options.clone())
            .map_err(engine_error)?;
        return Ok(RunOutcome {
            setup,
            text: result.text,
            model_detected_language: result.language,
            paragraphs: false,
        });
    }
    tm.transcribe_cpp(
        tm.engine.cancel_mark(),
        BatchContext {
            info: info.clone(),
            settings: settings.clone(),
            active_model: model.into(),
            setup,
        },
        audio,
        work,
    )
}

fn segment(tm: &TranscriptionManager, pcm: &[f32], backend: VadBackend) -> Result<Vec<Vec<f32>>> {
    #[cfg(all(windows, target_arch = "x86_64"))]
    if backend == VadBackend::Gigaam {
        return Ok(crate::audio_toolkit::vad::GigaamVad::new(&tm.app_handle)?
            .file_segments(pcm)?
            .into_iter()
            .map(|span| pcm[span].to_vec())
            .collect());
    }
    let app = tm.app_handle.clone();
    let mut chunker = crate::audio_toolkit::chunking::Chunker::new(Box::new(move || {
        create_detector(backend, &app)
    }));
    let mut parts = chunker.push(pcm);
    parts.extend(chunker.finish());
    Ok(parts)
}
