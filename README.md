# Dictée

Dictée is a free and open-source desktop application for local speech recognition and voice dictation, developed as an independent fork of [Handy](https://github.com/cjpais/Handy). A global keyboard shortcut starts and stops recording, and the recognized text is inserted directly into the active application. Speech recognition runs locally once a model is installed. Model downloads and optional online text post-processing use the network.

The fork focuses on long-form dictation, Russian and mixed-language speech recognition, lower transcription and text insertion latency, and more reliable voice input on Windows. It adds alternative recognition engines, models and processing modes, along with changes to text formatting, clipboard handling, dictation history, and local data management. Most additions are configurable alternatives to the existing functionality rather than replacements for it. All modifications in this fork were made using AI tools, with a small amount of human assistance. The original application was created by CJ Pais and the Handy contributors.

[Releases](https://github.com/dikkoi/dictee/releases) · [Changes compared to Handy](#what-dictée-adds) · [Quick Start](#quick-start) · [Performance and Benchmarks](#performance-benchmarks) · [Technical documentation](#technical-documentation) · [Original Handy](https://github.com/cjpais/Handy)

## What Dictée adds

### Recognition during recording

In Standard mode, speech recognition begins after the recording ends. With long dictations, this can leave a noticeable delay while the entire recording is processed. Dictée supports native streaming and adds methods that allow compatible models without native streaming support to process speech during recording.

- **Native Streaming** processes incoming audio incrementally using a compatible recognition engine and model.
- **VAD Chunking** recognizes completed speech segments in the background while recording continues. Segment boundaries can be determined by a configurable pause or, with GigaAM VAD, by the detector's own phrase boundaries.
- **Sliding Window (pseudo-streaming)** repeatedly recognizes overlapping portions of incoming audio and produces intermediate transcription results. This mode is experimental.
- **Auto** selects a supported recognition mode for the current configuration.

A model does not have to support native streaming for speech recognition to take place during dictation. In particular, VAD Chunking allows compatible conventional recognition models to complete much of the processing before the recording ends. The optional live preview displays intermediate results; it is also possible to keep recognition in the background and insert the finalized text once, after recording stops.

In an internal test using a 9-minute 46-second recording, post-recording finalization took 16.9 seconds in Standard mode, 384 ms with VAD Chunking, and 76 ms with Native Streaming, using different audio.cpp configurations. In comparative tests, VAD Chunking produced transcripts closer to standard full-recording recognition than Native Streaming. The fastest mode is therefore not necessarily the most suitable one for every recording. See [Performance benchmarks](#performance-benchmarks) for configurations, measurements, and limitations.

### Russian and mixed-language speech recognition

Russian dictation frequently contains English names, software terminology, abbreviations, and other foreign words. Different models handle this mixture differently, so adding alternatives is more useful than replacing the existing model catalog with a single preferred model.

Dictée includes GigaAM v4 E2E RNN-T and compatible quantized variants as additional options for Russian and Russian-English speech. Models such as Parakeet Ultra and the inherited catalog remain available. In informal comparisons during development, Parakeet Ultra sometimes produced a better overall transcript, while GigaAM v4 handled individual English words in Russian speech better. These observations motivated keeping both options rather than selecting a universal default. Their recognition output and processing times can be compared on the same recordings using Benchmark Lab.

### Recognition engines, voice detection, and model loading

The original transcribe.cpp engine remains available alongside the optional [audio.cpp](https://github.com/0xShug0/audio.cpp) engine. The latter supports Vulkan-accelerated GigaAM v4 recognition and native streaming on compatible Windows x64 systems. Switching engines preserves the previously selected transcribe.cpp model.

Voice activity detection (VAD) distinguishes speech from silence and helps determine where speech segments begin and end. Dictée adds GigaAM VAD as an alternative to Silero and Earshot. The model, recognition engine, device, VAD and recognition mode can be selected independently within compatible combinations. VAD can also be disabled where supported.

Loading and initializing a model can add latency to the first recognition pass. Configurable startup loading, warm-up and model retention options allow compatible models to remain ready between dictations, at the cost of additional memory usage. Model retention and some of the available loading controls build on functionality inherited from Handy.

### Automatic paragraph formatting

Long dictations often produce a continuous block of text that needs to be formatted manually. Dictée adds optional paragraph formatting, either based on sentence-ending pauses or on grouping sentences around a configurable target paragraph length.

The paragraph layout can be assembled sequentially or calculated using the complete transcript, so the latter strategy can account for short remaining fragments when choosing boundaries. Paragraph separators are independently configurable, including single and double line breaks, spaces, ellipses, dashes, and decorative separators. The settings include explanations and examples of the available formatting options.

Formatting operates locally and does not require a separate language model to rewrite the text. The layout can also be applied or reused when re-transcribing saved recordings, where supported.

### Text insertion latency

Speech recognition is only part of the delay between the end of a dictation and the appearance of the text in the target application. Windows clipboard-based insertion also involves preparing the clipboard, sending the paste shortcut, and allowing the receiving application to read the text.

Dictée extends the Windows paste timing controls with configurable modifier hold duration, in addition to the delays before and after insertion. Practical measurements with adjusted timing settings reduced the paste operation from approximately 250 ms to 53–69 ms. The timings remain configurable because different applications may require different delays.

### Windows clipboard management

Clipboard-based dictation can add every transcript to Windows clipboard history. Preserving and restoring the previous active clipboard contents can also cause problems when applications use complex clipboard formats; this was encountered during testing with content copied from Telegram.

Dictée provides four configurable clipboard behaviors:

| Clipboard behavior | Active clipboard after insertion (Ctrl+V) | Dictation added to Windows history (Win+V) |
| --- | --- | --- |
| Copy dictation | Dictated text | Yes, if clipboard history is enabled |
| Preserve clipboard | Previous clipboard contents | No |
| Keep dictation without history | Dictated text | No |
| Clear clipboard after paste | Empty | No |

The last two modes avoid saving and restoring the previous clipboard object. They provide alternatives when preserving complex clipboard content is unnecessary or unreliable. The existing Win+V history is not deliberately cleared. Deferred clipboard cleanup and restoration are designed not to overwrite newer content copied manually during insertion.

### Benchmark Lab

Published speech recognition benchmarks do not necessarily reflect how well a model handles a particular person's voice, vocabulary, language switching, or recording conditions. Comparing models by dictating the same text repeatedly is also difficult, since each recording is different.

Dictée includes an integrated benchmarking tool that processes the same audio recordings using multiple selected configurations. Recordings can be selected from History, including favorites, or imported as WAV files. The resulting transcripts and processing times can then be compared directly, without repeating the dictation or preparing a separate test script.

Benchmark Lab supports comparisons between models, engines, CPU and GPU devices, voice activity detectors, recognition modes, and supported settings within the same model, including native streaming contexts of 160, 320 and 640 ms and alternative phrase-ending strategies. The actual processing mode, fallback behavior, timing and available segmentation diagnostics are included in the results.

Real-time replay reproduces the original recording cadence for measuring dictation behavior. Fast Simulation feeds the same audio blocks without waiting between them in compatible Standard and VAD Chunking configurations. In a separate paired test, a two-minute recording took 25.1 seconds instead of 121.2 seconds to replay and process, with identical audio data, segment boundaries and transcription output. Results can be exported as JSON. Further details are in [Performance benchmarks](#performance-benchmarks).

### Dictation history

The existing history of transcripts and recordings has been extended with search, favorites, and sorting by date, text length or favorites. Saved recordings can be re-transcribed using a different compatible recognition configuration and formatting settings; the most recent transcript can also be reinserted without recording it again.

Favorites and sorting by length make it easier to maintain a collection of recordings for model comparisons in Benchmark Lab. New installations retain dictation history indefinitely by default.

### Model and history storage

Speech recognition models and accumulated recordings can occupy substantial disk space. Dictée allows their directories to be configured independently, including on different drives, rather than requiring all data to remain on the system drive.

Existing history folders can be connected to the application. The history database and its recordings are kept together. Compatible models already present in the shared Hugging Face cache can be reused, and Dictée-controlled model downloads use the configured model directory. The inherited portable storage mode remains available.

### History protection and configuration recovery

If a damaged settings file causes an application to fall back to defaults, it can lose track of the active history directory or reapply a short history retention limit. In the original configuration examined during development, the default history limit was five entries. This posed a risk to accumulated recordings.

Dictée maintains a separate last-known-good configuration and validates settings before initializing dependent storage. If the primary configuration cannot be read, the application can start a recovery session using the backup, without overwriting either file. Automatic history cleanup is suspended during recovery. If neither configuration is usable, a recovery interface is shown instead of silently applying defaults.

A pending history move does not replace the previously working history path in the backup until the move succeeds. These safeguards complement, rather than replace, backups of the history database and audio files.

### Windows microphone capture and interruption recovery

Dictée incorporates the WASAPI buffer fallback from [Handy PR #2613](https://github.com/cjpais/Handy/pull/2613). If an audio device rejects the requested buffer size, the recorder retries initialization using the system buffer. Speech frames still held by VAD at the end of a recording are also flushed to reduce the risk of losing a final word or syllable.

If recording is interrupted, for example by disconnecting a USB microphone, Dictée can recognize and insert the usable audio already captured and notify the user. Recording can resume after reconnection without restarting the application. The local Windows microphone path was checked with automated tests and manual USB microphone interruption and reconnection tests.

Audio diagnostics distinguish platform-level overruns and underruns from audio blocks lost within Dictée's capture queue. These measures help diagnose recording problems; they cannot recover audio that was never captured.

### Appearance

Dictée replaces Handy's hand icon in the application and system tray with its own **é** icon and adds Terracotta Light and Terracotta Dark themes alongside the original System, Light and Dark themes.

The light variant uses a cream background, while the dark variant retains the original dark background. The recording overlay follows the selected light or dark background and uses matching terracotta accents. Theme selection is saved and applied immediately.

## Inherited functionality

Dictée retains Handy's local dictation workflow, including global recording shortcuts, hold-to-record and toggle recording, local Whisper and other compatible models, voice activity detection, saved transcripts and recordings, configurable paste methods, tray controls, recording overlay, optional text post-processing, debugging and command-line controls. These are part of the original application's foundation rather than new features introduced by this fork.

Windows x64 is the primary development and testing platform for Dictée. The inherited macOS, Linux and Windows ARM64 build paths remain in the source, but Dictée-specific changes have not been comprehensively verified on these platforms. The optional audio.cpp and GigaAM VAD integrations require Windows x64.

## Quick Start

1. Build Dictée from this repository, or use a package from [Dictée Releases](https://github.com/dikkoi/dictee/releases) if available for your platform.
2. Launch Dictée and grant microphone access. On macOS, grant Accessibility access for shortcuts and text insertion.
3. Open **Models**, download or install a model, and select it. Configure the recording shortcut in **General**.
4. Put the cursor in a text field. Hold the shortcut and release it when you finish speaking, or tap twice if you use toggle recording. Hold-only and Toggle-only modes are also available.

On Debian or Ubuntu, use `sudo apt install ./your-package.deb` to install a locally built or downloaded Debian package with its dependencies. If you already used `dpkg` and dependencies are missing, run `sudo apt --fix-broken install`.

## Development status

Native Streaming and VAD Chunking are available in compatible configurations. Sliding Window remains experimental, particularly the reuse of partial recognition results during finalization. Normal dictation inserts the final text once, after recording stops. Inserting individual phrases into the target application while recording remains a separate development area.

More robust benchmark result persistence, further streaming quality work, and dedicated history backup/restore and batch transcription workflows remain development areas. File transcription through the existing CLI is available. The settings layout may change as development continues.

## Performance benchmarks

The following results come from internal development measurements on Windows using an NVIDIA GeForce GTX 1660 Ti and Vulkan acceleration. The main experiment, on December 6, 2026, completed 234 runs across six recordings (39 configurations per recording), comparing two recognition engines, compatible GigaAM v4 RNN-T GGUF conversions, three VADs, and multiple recognition modes and streaming contexts. The source data consisted of everyday dictation recordings, not a standardized ASR accuracy corpus. The 234 runs include real-time replay and whole-file tests; the latency comparisons below use real-time replay only. The [redacted benchmark measurements](docs/dictee-benchmark-summary.json) retain configurations and numerical results without the original transcripts or personal recording metadata.

### Post-recording latency by recording duration

Time from the simulated end of dictation to finalized text, excluding clipboard insertion. All rows below use audio.cpp. Standard uses Earshot, VAD Chunking is shown with Silero and GigaAM VAD, and Native Streaming uses Earshot with a 640 ms context.

| Recording duration | Standard | VAD Chunking (Silero) | VAD Chunking (GigaAM) | Native Streaming (640 ms) |
| --- | ---: | ---: | ---: | ---: |
| 20 s | 523 ms | 425 ms | 446 ms | 60 ms |
| 45 s | 652 ms | 474 ms | 695 ms | 95 ms |
| 2 min | 1,741 ms | 393 ms | 338 ms | 66 ms |
| 2 min 26 s | 2,878 ms | 423 ms | 337 ms | 94 ms |
| 6 min 18 s | 5,261 ms | 3,082 ms | 461 ms | 68 ms |
| 9 min 46 s | 16,916 ms | 601 ms | 384 ms | 76 ms |

![Post-recording latency by recording duration](docs/dictee-latency.svg)

On the longest recording, the tested GigaAM VAD Chunking configuration had about **1/44 of the post-recording latency** of Standard with Earshot. Native Streaming was faster still, but produced more differences from the batch transcript. These are comparisons of selected configurations, including different VADs, not an isolated measurement of one algorithm or a direct comparison with an unmodified Handy release.

### Recognition engines and quality trade-offs

Median Stop-to-text latency across the tested recordings and applicable detectors:

| Recognition mode | transcribe.cpp | audio.cpp |
| --- | ---: | ---: |
| Standard | 6,028 ms | 2,358 ms |
| VAD Chunking | 984 ms | 454 ms |
| Native Streaming | Not available in the tested configuration | 69 ms |

![Median post-recording latency by engine and mode](docs/dictee-engines.svg)

The Standard and VAD Chunking configurations using audio.cpp reduced median post-recording latency by factors of approximately 2.56 and 2.17 compared with the corresponding tested transcribe.cpp configurations. These used different GGUF conversions of GigaAM v4, so the figures describe the combined engine/model configuration rather than an isolated engine comparison.

The transcript comparison uses word-level Levenshtein distance divided by the reference word count, ignoring case, punctuation and the distinction between Russian е and ё. For each recording the reference is the audio.cpp + Silero + Standard transcript. Each row below is the mean across 18 real-time runs (six recordings and three VAD choices).

| Configuration | Mean word-level difference |
| --- | ---: |
| audio.cpp Standard | 0.45% |
| transcribe.cpp Standard | 0.70% |
| audio.cpp VAD Chunking | 1.20% |
| transcribe.cpp VAD Chunking | 1.22% |
| Native Streaming, 640 ms | 4.59% |
| Native Streaming, 320 ms | 4.69% |
| Native Streaming, 160 ms | 5.65% |

![Word-level difference from Standard recognition](docs/dictee-recognition-agreement.svg)

This is a measure of agreement with a reference transcript, not true word error rate (WER) against a manually verified ground truth. In these tests, VAD Chunking offered a useful balance between short finalization latency and agreement with batch recognition. GigaAM VAD also incurred more detector compute time than Silero or Earshot.

### Sliding Window results

All 36 Sliding Window runs in the December 6 experiment fell back to Standard final recognition (`no_confirmed_prefix`). Subsequent investigation identified skipped preview passes on the cold Vulkan engine in Benchmark Lab; warm-up and preview diagnostics were added afterward. The original run set therefore does not establish the speed or quality of a successful Sliding Window finalization.

### Windows text insertion

Separate practical tests measured the paste operation itself at approximately 250 ms before tuning and 53–69 ms with a 10/10/10 ms before/after/modifier-hold profile. The insertion stage therefore took roughly 21–28% of its previous duration (a speedup of approximately 3.6–4.7×). It is not a measurement of total speech-to-text latency and does not establish a minimum safe timing for every target application.

### Fast Simulation

Four paired Vulkan tests compared the real-time replay path with Fast Simulation using audio.cpp. The original recording and the resulting text were held constant within each tested pair.

| Recording and mode | Real-time replay | Fast Simulation | Speedup |
| --- | ---: | ---: | ---: |
| 24.5 s, Standard | 33.7 s | 4.4 s | 7.57× |
| 24.5 s, VAD Chunking (GigaAM boundaries) | 24.9 s | 5.2 s | 4.78× |
| 24.5 s, VAD Chunking (800 ms pause) | 25.2 s | 5.3 s | 4.78× |
| 120.1 s, VAD Chunking (GigaAM boundaries) | 121.2 s | 25.1 s | 4.83× |

Reported speedup ratios are based on the underlying measurements; displayed timings are rounded. All four pairs matched in sample count, saved PCM SHA-256, exact speech segment boundaries, transcript, punctuation, and paragraph layout. This verifies those tested configurations, not all possible inputs and modes. Fast Simulation removes waiting time in the testing pipeline; it does not claim to make live speech arrive faster or measure real-world Stop-to-paste latency.

Actual performance and transcription quality depend on hardware, drivers, model, recording, and configuration. Internal development results should not be treated as a universal guarantee or as a direct performance comparison with the upstream Handy application.

## Technical documentation

The reference below includes Dictée-specific requirements and applicable documentation inherited from Handy. Legacy executable names, environment variables and platform-specific commands are retained where required by the implementation.

[Build](#development-setup) · [Engines and models](#recognition-engines-and-models) · [Dictation modes](#dictation-and-streaming-modes) · [Storage](#data-and-history) · [CLI](#cli-parameters) · [Troubleshooting](#troubleshooting) · [License](#license)

### Development Setup

Install Rust, Bun, and your platform’s dependencies from [BUILD.md](BUILD.md). That guide comes from Handy. Use the Dictée checkout and commands below; if necessary, check out the `dictee` branch before building.

```
git clone https://github.com/dikkoi/dictee.git
cd dictee
bun install
```

Place [silero-vad-v6.2-F32.gguf](https://huggingface.co/handy-computer/silero-vad-v6.2-gguf/resolve/main/silero-vad-v6.2-F32.gguf) in `src-tauri/resources/models/` if it is missing. Then start development or build a release executable.

```
bun run tauri dev
bun run tauri build --no-bundle
```

For an installer, use `bun run tauri build` with the bundling tools for your platform. The Cargo executable is still called `klavishnitsa` (`klavishnitsa.exe` on Windows). A distributed Windows executable may be named `Dictée.exe`. Built-in update checking is disabled in Dictée.

### Recognition Engines and Models

| **Engine**     | **Models and platform**                                                                                                                                                                                                                                                                                                                                       |
| -------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| transcribe.cpp | Default local engine for Whisper GGML and compatible GGUF models. The catalog includes Whisper, Parakeet, GigaAM, Moonshine, SenseVoice, Canary, Nemotron, Cohere Transcribe, Fun-ASR, Qwen3-ASR, Granite Speech, and other families. Acceleration depends on the build and model. Windows x64 builds include Vulkan, and Apple Silicon builds include Metal. |
| audio.cpp      | Optional Windows x64 engine using GigaAM v4 RNN-T Q8_0 on Vulkan. It requires a compatible audio.cpp 0.5.x runtime in `audio-cpp/` beside the executable and `gigaam-v4-rnnt-q8_0.gguf` in the active model folder. Dictée keeps your transcribe.cpp model selection when you change engines.                                                                      |

Supported languages, quantizations, and compatibility with live modes vary by model. See **Models** in the app or the [model catalog](src-tauri/src/catalog/catalog.json) for specific variants. Use `--list-models` for CLI model IDs.

Voice activity detection (VAD) identifies speech in the audio. Silero and Earshot remain available; GigaAM VAD is an additional detector. On Windows x64, you can select GigaAM VAD with `gigaam_vad.dll` in the same `audio-cpp/` directory and `gigaam-v4-vad.gguf` in the active model folder. For a plain source build, supply the optional runtime files and weights separately.

### Dictation and streaming modes

The recognition mode controls how and when audio is processed. The Live Preview option can be configured separately; normal completion inserts the finalized transcript once, after recording stops.

| Mode | During recording | After Stop |
| --- | --- | --- |
| Standard | Capture audio | Recognize the recording using the standard path |
| VAD Chunking | Recognize completed speech segments in the background | Finish the last segment and assemble the transcript |
| Native Streaming | Incrementally recognize audio through a compatible streaming engine | Flush and finalize the stream |
| Sliding Window (pseudo-streaming, experimental) | Recognize overlapping audio windows to produce a preview | Apply the selected finalization policy or fall back to a full recognition pass |
| Auto | Select a supported mode based on the current configuration | Finalize according to the selected mode |

The optional audio.cpp integration supports native streaming contexts of 160, 320, and 640 ms in Benchmark Lab. VAD Chunking supports configurable pause-based segmentation; with GigaAM VAD, phrase boundaries can instead follow the detector's own segmentation. Silero, Earshot, and GigaAM VAD are available in compatible configurations. Disabling VAD or selecting incompatible combinations may limit the available modes.

Sliding Window uses overlapping recognition windows and checks for continuity of confirmed text. Reuse depends on the recognizer exposing sufficient timing information. The Full Quality, Reuse Preview, and Adaptive finalization policies involve different trade-offs. If the preview cannot be reliably reused, Dictée performs a full recognition pass rather than risk dropping text. In two later targeted Vulkan tests, 69.3% and 88.1% of audio were confirmed respectively, but gaps remained, so both used full recognition at Stop. Their final text matched Standard, including punctuation. A consistent speed benefit from reuse has not yet been established.

### Formatting and Windows paste controls

Paragraph formatting is optional. The available strategies include the original behavior, sequential paragraph assembly, and whole-transcript layout. Configure pauses, target paragraph length, and separators according to the chosen strategy. A history retry can reuse the saved paragraph layout where supported.

In Windows Debug settings, the paste timing controls include delay before insertion, delay after insertion, and modifier hold duration (0–100 ms, in 1 ms steps). The hold setting applies to supported keyboard-based paste shortcuts such as Ctrl+V, Ctrl+Shift+V, and Shift+Insert. Very short delays are not universally safe: test them in the application where you dictate. The `paste-profile` log records individual stages of the insertion operation.

The clipboard-preserving mode attempts to retain the previous active content, while the keep-without-history and clear-after-paste modes avoid restoring the previous object. These modes deliberately change what the next Ctrl+V will paste; choose the behavior you prefer. Preservation of all possible Windows clipboard formats is not guaranteed.

### Windows microphone capture and recovery

Dictée incorporates the WASAPI fallback from [Handy PR #2613](https://github.com/cjpais/Handy/pull/2613), using a locally adapted `handy-recorder` 0.1.2. The recorder first requests a 500 ms WASAPI buffer and retries with the system buffer if initialization rejects that request. The requested buffer duration is not itself the measured input or transcription latency.

At Stop, speech frames that are still held by VAD are flushed so a short final word is less likely to be lost. A confirmed capture interruption preserves usable recorded audio for recognition and displays a warning. Recorder `Xrun` counts are propagated into the session result separately from queue-loss diagnostics and reset for the next session. A discontinuity count is a diagnostic, not a guarantee that audio has been recovered.

The local Windows microphone milestone was checked with automated recorder and Dictée tests, and manual USB microphone checks of phrase boundaries, interruption, and subsequent recording. Remote Desktop audio and broader device coverage are separate areas for further validation.

### Benchmark Lab configuration

Benchmark Lab supports whole-file input and dictation replay on saved or imported WAV audio. Compare compatible engines, models, CPU/GPU devices, VAD choices, recognition modes, streaming contexts, and phrase-ending strategies. Inspect complete transcripts, actual selected configurations, timings, chunk boundaries, and fallback diagnostics, and export the results as JSON.

- **Real-time replay:** feed audio in the original recording cadence, for measurements of behavior during dictation and latency after Stop.
- **Fast Simulation:** feed the same blocks, samples, and pauses without waiting between them. Currently validated for Standard and VAD Chunking; it is not a measurement of real microphone-to-paste latency.

Export important results before closing the application. Automatic persistence of individual completed benchmark runs is an area of ongoing development; do not assume unexported results are durable.

### Data and History

| **Setup** | **Default data directory**                                                                                                           |
| --------- | ------------------------------------------------------------------------------------------------------------------------------------ |
| Windows   | `%LOCALAPPDATA%\Dictée`                                                                                                              |
| macOS     | `~/Library/Application Support/com.arthur.klavishnitsa/`                                                                             |
| Linux     | `$XDG_DATA_HOME/com.arthur.klavishnitsa/` or `~/.local/share/com.arthur.klavishnitsa/`                                               |
| Portable  | `Data/` next to the executable. To enable it, create a file named `portable` beside the executable containing `Handy Portable Mode`. |

Open **General → Storage** to see or change the active model and history folders. By default, settings live in `settings_store.json`, the settings backup in `backup/settings_store.json.bak`, models in `models/`, and logs in `logs/`. Text history is stored in `history/history.db` and its audio in `history/recordings/`. For backup and recovery details, see the storage layout below.

#### Windows storage layout

By default, the application data directory has the following structure (optional directories may only appear when needed):

```text
%LOCALAPPDATA%\Dictée\
├── settings_store.json
├── backup\
│   └── settings_store.json.bak
├── models\
│   └── huggingface-hub\
├── history\
│   ├── history.db
│   └── recordings\
├── cache\
└── logs\
```

The application executable and its packaged resources and optional DLLs are kept with the application, not in the history folder. Model and history directories can be changed independently; the actual active paths are shown in the Storage settings. When moving an existing history, keep the database and its recordings together. Do not delete the old copy until the new location has been verified. For a manual backup, completely quit Dictée (including its tray instance) and copy the entire active history folder, not just the database.

The standard shared Hugging Face cache (`~/.cache/huggingface/hub`) remains a separate, compatible model source. The `huggingface-hub/` directory inside the selected model folder is used for Dictée-controlled GGUF downloads. Cached model files may be the actual weights used for recognition; do not treat them as disposable temporary files.

#### Configuration recovery

The active settings JSON and its last-known-good backup are checked before dependent storage initialization. Normal successful settings saves refresh the backup. If the active file is invalid and the backup is usable, the application starts a recovery session with the validated backup in memory. Both files are preserved, the reason is logged and shown in Storage, and changes made during this session are temporary. Automatic history cleanup is disabled for the recovery session. The active settings file is checked again at the next launch.

If neither settings file is usable, Dictée displays a recovery interface rather than silently resetting to defaults. New installations default to indefinite history retention. A pending history move must not cause the backup to forget the currently active history location before the move succeeds.

Configuration recovery protects settings and reduces accidental history deletion; it is not a replacement for backing up the actual history and recordings. The dedicated history backup/restore workflow is still an area of development.

## Configuration and CLI

### Debug Mode

Dictée includes an advanced debug mode for development and troubleshooting. Access it by pressing:

- **macOS**: `Cmd+Shift+D`
- **Windows/Linux**: `Ctrl+Shift+D`

### CLI Parameters

The examples use the Cargo executable name `klavishnitsa`. On Windows, use the path to your executable, for example `.\Dictée.exe`. For a macOS app bundle, invoke its executable directly from `Contents/MacOS/`.

**Control a running instance**

```
klavishnitsa --toggle-transcription    # Toggle recording
klavishnitsa --toggle-post-process     # Toggle recording with post-processing
klavishnitsa --cancel                  # Cancel the current operation
```

**Startup flags**

```
klavishnitsa --start-hidden            # Start without showing the main window
klavishnitsa --no-tray                 # Start without the tray icon
klavishnitsa --debug                   # Enable verbose debug logging
klavishnitsa --help                    # Show available flags
klavishnitsa --start-hidden --no-tray  # Combine startup flags
```

**File transcription and benchmarking**

```
klavishnitsa --list-models --json
klavishnitsa --list-devices
klavishnitsa --transcribe-file recording.wav --model MODEL_ID --repeat 3 --json
```

Use a 16 kHz mono WAV with `--transcribe-file` (or `-f`). The command runs without the app window or microphone and uses the selected model unless you specify an installed model by ID. It skips model downloads and silence removal. Long audio can still be split at pauses. Use `--device-index N` with a transcribe.cpp model to select an index from `--list-devices`. `--repeat N` reports the best run time and `--json` produces machine-readable results.

### Transcription hook

Advanced users on macOS and Linux can rewrite text right before Dictée pastes it. Put an executable at `hooks/transcription` in Dictée's app data folder (`~/Library/Application Support/com.arthur.klavishnitsa/` on macOS, `~/.local/share/com.arthur.klavishnitsa/` on Linux). Dictée writes the text to its stdin, after any LLM post-processing, and pastes its stdout. One trailing newline is removed, and empty output pastes nothing. If the hook fails or runs longer than 30 seconds, the original text is pasted.

On macOS, Dictée started from the Dock or Finder uses the system `PATH` `/usr/bin:/bin:/usr/sbin:/sbin`. Use absolute paths for anything else, such as `/opt/homebrew/bin/opencc`.

Example that prefixes `#` when Terminal is the frontmost app (macOS):

```
mkdir -p ~/Library/Application\ Support/com.arthur.klavishnitsa/hooks
cd ~/Library/Application\ Support/com.arthur.klavishnitsa/hooks
cat > transcription << 'EOF'
#!/bin/bash
app=$(osascript -e 'tell application "System Events" to get name of first application process whose frontmost is true')
if [ "$app" = "Terminal" ]; then echo "# $(cat)"; else cat; fi
EOF
chmod +x transcription
```

## Known Issues & Current Limitations

The following platform notes and known issues are inherited from Handy where applicable. They are retained for users building Dictée on those platforms; not all have been independently reproduced in the fork. See [Handy issues](https://github.com/cjpais/Handy/issues) for upstream reports.

### Bluetooth Headset Microphones (macOS)

Using a Bluetooth headset microphone on macOS may temporarily reduce playback quality or volume while recording because Bluetooth switches to bidirectional audio. Keep your headphones as the output device and select your Mac's built-in or an external microphone in Dictée to avoid this.

### fn and Globe Key Shortcuts (macOS)

Shortcuts that include the `fn` (Globe) key **only work on Apple keyboards**, such as a MacBook keyboard or an Apple external keyboard.

`fn` is not part of the standard USB HID keyboard specification. Apple reports it through a vendor-specific usage that macOS honors only from Apple devices, while third-party keyboards handle their `Fn` key entirely in firmware and send nothing to the computer. There is no event for Dictée to listen for.

If you switch between a MacBook keyboard and an external one, pick a shortcut built from standard modifiers (`ctrl`, `option`, `shift`, `command`) or a regular key instead.

### Administrator Apps (Windows)

Windows doesn't let Dictée paste into apps that are running as administrator, so Dictée shows an error and the transcript is saved in History. With the Handy Keys keyboard implementation, the shortcut also won't work while an administrator app is focused. This is expected. To use Dictée with these apps, run Dictée as administrator too.

### Linux Notes

**Paste Method:**

On Linux, new installs paste with **Shift+Insert** (**Clipboard (Shift+Insert)** in **Advanced → Paste Method**). It puts the transcript on both the clipboard and the primary selection, so the same key pastes in GUI apps (which read the clipboard) and in terminals such as kitty, Ghostty, Alacritty and GNOME Terminal (which read the primary selection), then restores both. **Direct** typing depends on your keyboard layout and can drop capitals and accented characters or type the wrong characters on non-US layouts.

**Text Input Tools:**

Dictée needs a tool to send the paste key (or to type, with Direct). Install the appropriate one for your display server:

| **Display Server** | **Recommended Tool** | **Install Command**                                |
| ------------------ | -------------------- | -------------------------------------------------- |
| X11                | `xdotool`            | `sudo apt install xdotool`                         |
| Wayland            | `wtype`              | `sudo apt install wtype`                           |
| Both               | `dotool`             | `sudo apt install dotool` (requires `input` group) |

- **X11**: Install `xdotool` for both direct typing and clipboard paste shortcuts
- **Ubuntu 26.04**: Has Wayland display server by default. `wtype` does not work, you need to install `ydotool` and configure systemd as described [here](https://github.com/cjpais/Handy/pull/557#issuecomment-3781249267).
- **Wayland**: Install `wtype` (preferred) or `dotool` for text input to work correctly
- **dotool setup**: Requires adding your user to the `input` group: `sudo usermod -aG input $USER` (then log out and back in)

Without these tools, Dictée falls back to enigo which may have limited compatibility, especially on Wayland.

**Wayland Support (Linux):**

- Limited support for Wayland display server
- Requires [`wtype`](https://github.com/atx/wtype) or [`dotool`](https://sr.ht/~geb/dotool/) for text input to work correctly

**Other Notes:**

- **Runtime library dependency (`libgtk-layer-shell.so.0`)**:
  - Dictée links `gtk-layer-shell` on Linux. If startup fails with `error while loading shared libraries: libgtk-layer-shell.so.0`, install the runtime package for your distro:
    | **Distro**    | **Package to install** | **Example command**                    |
    | ------------- | ---------------------- | -------------------------------------- |
    | Ubuntu/Debian | `libgtk-layer-shell0`  | `sudo apt install libgtk-layer-shell0` |
    | Fedora/RHEL   | `gtk-layer-shell`      | `sudo dnf install gtk-layer-shell`     |
    | Arch Linux    | `gtk-layer-shell`      | `sudo pacman -S gtk-layer-shell`       |
  - For building from source on Ubuntu/Debian, you may also need `libgtk-layer-shell-dev`.
- The recording overlay is disabled by default on Linux (`Overlay Position: None`) because certain compositors treat it as the active window. When the overlay is visible it can steal focus, which prevents Dictée from pasting back into the application that triggered transcription. If you enable the overlay anyway, be aware that clipboard-based pasting might fail or end up in the wrong window.
- Dictée picks the WebKit renderer on Linux from the linked WebKitGTK version: 2.54 and newer keep the compositor on shared memory (`WEBKIT_DMABUF_RENDERER_FORCE_SHM=1`), older releases disable DMA-BUF rendering (`WEBKIT_DISABLE_DMABUF_RENDERER=1`). Explicit values for either variable are preserved. For rendering workarounds, see [Troubleshooting → Configure the WebKit renderer](#3-configure-the-webkit-renderer).
- If Dictée fails to start reliably on Linux, see [Troubleshooting → Linux Startup Crashes or Instability](#linux-startup-crashes-or-instability).
- **Global keyboard shortcuts (Wayland):** On Wayland, system-level shortcuts must be configured through your desktop environment or window manager. Use the [CLI flags](#cli-parameters) as the command for your custom shortcut.

  **GNOME:**
  1. Open **Settings > Keyboard > Keyboard Shortcuts > Custom Shortcuts**
  2. Click the **+** button to add a new shortcut
  3. Set the **Name** to `Toggle Dictée Transcription`
  4. Set the **Command** to `klavishnitsa --toggle-transcription`
  5. Click **Set Shortcut** and press your desired key combination (e.g., `Super+O`)

  **KDE Plasma:**
  1. Open **System Settings > Shortcuts > Custom Shortcuts**
  2. Click **Edit > New > Global Shortcut > Command/URL**
  3. Name it `Toggle Dictée Transcription`
  4. In the **Trigger** tab, set your desired key combination
  5. In the **Action** tab, set the command to `klavishnitsa --toggle-transcription`

  **Sway / i3:**

  Add to your config file (`~/.config/sway/config` or `~/.config/i3/config`):
  ```
  bindsym $mod+o exec klavishnitsa --toggle-transcription
  ```
  **Hyprland:**

  Add to your config file (`~/.config/hypr/hyprland.conf`):
  ```
  bind = $mainMod, O, exec, klavishnitsa --toggle-transcription
  ```
- You can also trigger Dictée externally via Unix signals or the CLI flags, which lets Wayland window managers or other hotkey daemons keep ownership of keybindings:
  | **Action**                                | **Trigger**                                                            |
  | ----------------------------------------- | ---------------------------------------------------------------------- |
  | Toggle transcription                      | `pkill -USR2 -n klavishnitsa` or `klavishnitsa --toggle-transcription` |
  | Toggle transcription with post-processing | `klavishnitsa --toggle-post-process`                                   |
  Example Sway config:
  ```
  bindsym $mod+o exec pkill -USR2 -n klavishnitsa
  bindsym $mod+p exec klavishnitsa --toggle-post-process
  ```
  `pkill` here simply delivers the signal—it does not terminate the process.
  > **Behavior change:** older releases also accepted `SIGUSR1` for toggling transcription with post-processing. WebKitGTK uses SIGUSR1 internally to coordinate JavaScript garbage collection, so listening for it caused phantom recordings and interrupted dictations every few minutes ([#1660](https://github.com/cjpais/Handy/issues/1660)). Dictée leaves SIGUSR1 to WebKitGTK on Linux. Toggle post-processing with `klavishnitsa --toggle-post-process`. Remove any `pkill -USR1` bindings because the signal is now delivered straight to WebKit's internal handler and can crash the app.

**Overlay & Pasting Issues (Linux):**

- The recording overlay window can interfere with pasting transcribed text into target applications on Linux (X11)
- **Solution:** Open **Settings > Advanced** and set **"Overlay Position"** to **"None"** to disable the overlay
- Enable **"Audio Feedback"** (also in Advanced) if you still want audible confirmation of recording state
- Users who upgrade from older versions or import settings from other platforms may need to manually apply this change

## Verify Upstream Handy Release Signatures

Handy release artifacts are signed with Tauri's updater signature format. Use the public key from the matching Handy release tag under `plugins.updater.pubkey`. This example applies to upstream artifacts and their matching signature files. [Handy releases](https://github.com/cjpais/Handy/releases)

To verify a release manually, set `ARTIFACT` to the filename you downloaded, save the `pubkey` value from `src-tauri/tauri.conf.json` to `handy.pub.b64`, then decode the public key and matching `.sig` file from base64 and verify the artifact with `minisign`:

```
# Replace with the file you downloaded
ARTIFACT="Handy_0.8.1_amd64.AppImage"

python3 - "$ARTIFACT" <<'PY'
import base64, pathlib, sys

artifact = sys.argv[1]

pub = pathlib.Path("handy.pub.b64").read_text().strip()
pathlib.Path("handy.pub").write_bytes(base64.b64decode(pub))

sig = pathlib.Path(f"{artifact}.sig").read_text().strip()
pathlib.Path(f"{artifact}.minisig").write_bytes(base64.b64decode(sig))
PY

minisign -Vm "$ARTIFACT" \
  -p handy.pub \
  -x "$ARTIFACT.minisig"
```

On success, `minisign` prints:

```
Signature and comment signature verified

```

These signature files use minisign format.

## Troubleshooting

### Previous Clipboard Content Is Pasted Instead of the Transcription

If the transcription is correct in **History** but Dictée inserts text you copied earlier, see [issue #502](https://github.com/cjpais/Handy/issues/502). With the standard clipboard paste method, Dictée restores your previous clipboard after a fixed delay. Under load, the receiving application may read the clipboard only after that restoration.

1. Open Dictée's settings window and press `Cmd+Shift+D` (macOS) or `Ctrl+Shift+D` (Windows/Linux) to reveal **Debug**.
2. On **macOS and Windows**, try **Reliable Paste (Beta)** in Debug with a clipboard paste method selected. This experimental mode uses clipboard read notifications to decide when to restore the clipboard. Test it in the application where the problem occurs.
3. If Reliable Paste is disabled or unavailable, increase **Paste Delay (After)** in Debug and test again. This controls the wait before restoring your previous clipboard. **Paste Delay (Before)** controls the wait before sending the paste keystroke and addresses a different part of the operation. These delay settings apply to the standard paste path, not Reliable Paste.

On Windows, the alternative clipboard modes described in [Windows clipboard management](#windows-clipboard-management) can also avoid restoring the previous clipboard object when that behavior is not required.

If the problem persists, add your Dictée version, operating system, receiving application, paste method, Reliable Paste setting, and before/after delays to the existing issue. Redact private dictated text before sharing logs.

### Manual Model Installation

If Dictée cannot download a model through your network, download the file in a browser or on another computer.

1. Open **General → Storage** and locate the active **Model folder**. The default is `models/` under your [data directory](#data-and-history).
2. Download the files and keep their original names. These are examples from the catalog and the inherited Whisper downloads.
   | **Model**                     | **Download**                                                                                                                                              |
   | ----------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------- |
   | Whisper Small                 | [ggml-small.bin](https://blob.handy.computer/ggml-small.bin)                                                                                              |
   | Whisper Medium                | [whisper-medium-q4_1.bin](https://blob.handy.computer/whisper-medium-q4_1.bin)                                                                            |
   | Whisper Large v3 Turbo        | [ggml-large-v3-turbo.bin](https://blob.handy.computer/ggml-large-v3-turbo.bin)                                                                            |
   | Whisper Large v3              | [ggml-large-v3-q5_0.bin](https://blob.handy.computer/ggml-large-v3-q5_0.bin)                                                                              |
   | Parakeet Unified English 0.6B | [parakeet-unified-en-0.6b-Q8_0.gguf](https://huggingface.co/handy-computer/parakeet-unified-en-0.6b-gguf/resolve/main/parakeet-unified-en-0.6b-Q8_0.gguf) |
3. Place `.bin` or compatible `.gguf` files directly in the active model folder. Dictée also scans the shared Hugging Face cache, typically `~/.cache/huggingface/hub`. In-app GGUF downloads use the `huggingface-hub/` cache inside the active model folder.
4. Restart Dictée, open **Models**, and select the installed model.

### Custom Whisper Models

Dictée can auto-discover custom Whisper GGML models placed in the `models` directory. This is useful for users who want to use fine-tuned or community models not included in the default model list.

**How to use:**

1. Obtain a Whisper model in GGML `.bin` format (e.g., from [Hugging Face](https://huggingface.co/models?search=whisper%20ggml))
2. Place the `.bin` file in your `models` directory (see paths above)
3. Restart Dictée to discover the new model
4. The model will appear in the "Custom Models" section of the Models settings page

**Important:**

- Community models are user-provided and may not receive troubleshooting assistance
- The model must be a valid Whisper GGML format (`.bin` file)
- Model name is derived from the filename (e.g., `my-custom-model.bin` → "My Custom Model")

### Linux Startup Crashes or Instability

If Dictée crashes at startup on Linux, fails to display a window, or reports a Wayland protocol error, try the following steps.

#### 1. Install or reinstall `gtk-layer-shell`

Dictée uses `gtk-layer-shell` for its recording overlay and links against it at runtime. A missing or broken installation is the most common cause of startup failures and can manifest as a crash or a hang well before any window is shown. Make sure the runtime package is installed for your distro:

| **Distro**    | **Package to install** | **Example command**                    |
| ------------- | ---------------------- | -------------------------------------- |
| Ubuntu/Debian | `libgtk-layer-shell0`  | `sudo apt install libgtk-layer-shell0` |
| Fedora/RHEL   | `gtk-layer-shell`      | `sudo dnf install gtk-layer-shell`     |
| Arch Linux    | `gtk-layer-shell`      | `sudo pacman -S gtk-layer-shell`       |

If it is already installed and you still see startup problems, try reinstalling it (e.g. `sudo pacman -S gtk-layer-shell` again) in case the library files were corrupted by a partial upgrade.

#### 2. Disable the GTK layer shell overlay

If installing the library does not help, you can skip `gtk-layer-shell` initialization entirely as a workaround. On some compositors (notably KDE Plasma under Wayland) it has been reported to interact poorly with the recording overlay. With this variable set, the overlay falls back to a regular always-on-top window:

```
HANDY_NO_GTK_LAYER_SHELL=1 klavishnitsa
```

#### 3. Configure the WebKit renderer

Dictée picks the renderer at startup from the WebKitGTK build it links, because the DMA-BUF renderer crashes on some GPU/driver combinations but the non-composited fallback loses pixels on the 2.54 series:

- **WebKitGTK 2.54 and newer:** the compositor stays enabled and is forced onto shared memory with `WEBKIT_DMABUF_RENDERER_FORCE_SHM=1`. 2.54 composites only the damaged region of every frame, so the previous workaround (`WEBKIT_DISABLE_DMABUF_RENDERER=1`) left transparent windows such as the recording overlay showing only their animated parts ([#2166](https://github.com/cjpais/Handy/issues/2166)).
- **Older releases:** DMA-BUF rendering is disabled with `WEBKIT_DISABLE_DMABUF_RENDERER=1`, which can cause blank windows but matches the previous behavior.

Explicit environment-variable values are preserved, including in the Nix package:

```
# Force the legacy non-composited renderer (2.54: partial frames may reappear)
WEBKIT_DISABLE_DMABUF_RENDERER=1 klavishnitsa

# Keep the compositor on shared memory (the 2.54 default below)
WEBKIT_DMABUF_RENDERER_FORCE_SHM=1 klavishnitsa

# Let WebKit use DMA-BUF when supported (may reintroduce the GPU/driver crashes)
WEBKIT_DISABLE_DMABUF_RENDERER=0 klavishnitsa
```

Fully quit Dictée, including its tray instance, before testing a value. Running a second instance with `--toggle-transcription` does not change the running process's environment.

**Making a workaround permanent**

Set the variable in the environment of the launcher that actually starts Dictée. Shell profile exports may not apply to desktop-menu or autostart launches. If you launch Dictée from a `.desktop` file, you can prefix the `Exec=` line, e.g.:

```
Exec=env HANDY_NO_GTK_LAYER_SHELL=1 klavishnitsa
```

Dictée's built-in autostart rewrites its generated desktop entry, so editing that entry is not a durable workaround. For autostart, use an appropriate session/service environment, or disable Dictée's built-in autostart and manage your own startup entry with the required variable.

If a workaround helps you, please [open a Dictée issue](https://github.com/dikkoi/dictee/issues) and include your distro, desktop environment, and session type.

### Empty recording overlay on Hyprland / Omarchy

If the recording overlay is empty or bordered, fully quit Dictée and launch a [native installation](https://github.com/dikkoi/dictee/blob/dictee/BUILD.md#linux-install-from-source) with Wayland enabled:

```
env -u HANDY_NO_GTK_LAYER_SHELL GDK_BACKEND=wayland klavishnitsa
```

If this works, apply `GDK_BACKEND=wayland` only to Dictée's launcher.

The inherited Handy AppImage launcher forces `GDK_BACKEND=x11` in its launch script, after your environment, so `GDK_BACKEND=wayland ./Handy.AppImage` has no effect. Use `HANDY_GDK_BACKEND` instead; Handy copies it into `GDK_BACKEND` before GTK starts:

```
HANDY_GDK_BACKEND=wayland ./Handy_x.y.z_amd64.AppImage
```

For a launcher, put the variable in the `.desktop` entry, for example `Exec=env HANDY_GDK_BACKEND=wayland /path/to/Handy_x.y.z_amd64.AppImage`.

Try native Wayland if the AppImage shows a frozen Language dropdown, a black window after closing to the tray and relaunching ([#1729](https://github.com/cjpais/Handy/issues/1729)), or exits with `Failed to initialize gtk backend` on a Wayland-only compositor such as Niri without XWayland ([#2034](https://github.com/cjpais/Handy/issues/2034)). The AppImage defaults to X11 because of [tauri#8541](https://github.com/tauri-apps/tauri/issues/8541), so this stays opt-in.

### Vulkan Overlays and Capture Tools on Windows (`HANDY_KEEP_VULKAN_IMPLICIT_LAYERS`)

On Windows, Dictée asks the Vulkan loader to skip implicit layers to avoid crashes caused by overlay and capture hooks ([#2049](https://github.com/cjpais/Handy/issues/2049)). GPU acceleration remains enabled; this does not change system-wide settings.

To opt out for GPU selection or debugging tools, fully quit Dictée (including the tray icon), then run both commands in the same PowerShell window:

```
$env:HANDY_KEEP_VULKAN_IMPLICIT_LAYERS = "1"
& ".\Dictée.exe"
```

Adjust the executable path if needed. This override only applies to apps launched from that PowerShell session, not the Start menu. Dictée also preserves any existing `VK_LOADER_LAYERS_DISABLE` value.

## Contributing

1. Check [Dictée’s issues](https://github.com/dikkoi/dictee/issues) for existing reports and proposals.
2. Fork Dictée and make your changes on a branch.
3. Test on the affected platforms and describe the change and verification in your pull request.

## Upstream and Related Projects

- [Handy](https://github.com/cjpais/Handy) is the original project by CJ Pais and contributors. Its README credits its sponsors and lists its community integrations, including the Raycast extension by Mattia Colombo.
- [Handy CLI](https://github.com/cjpais/handy-cli) is the original Python command-line project.
- [handy.computer](https://handy.computer/) has upstream demos and documentation.

## License

Dictée carries forward Handy’s MIT license and copyright notice, Copyright (c) 2025 CJ Pais. See the [MIT license](https://github.com/dikkoi/dictee/blob/dictee/LICENSE) and the bundled notices for [ggml](https://github.com/dikkoi/dictee/blob/dictee/LICENSE-ggml), [transcribe.cpp](https://github.com/dikkoi/dictee/blob/dictee/LICENSE-transcribe.cpp), and [handy-recorder](https://github.com/dikkoi/dictee/blob/dictee/src-tauri/vendor/handy-recorder/LICENSE).

The Handy name, logo, icon, and brand assets remain subject to the upstream brand terms. Dictée uses its own branding and is not affiliated with or endorsed by Handy. Third-party runtimes and model weights may have separate licenses; consult their respective distributions. [Handy’s brand terms](https://github.com/cjpais/Handy#license)

## Acknowledgments

- **Whisper** by OpenAI for the speech recognition model
- **ggml** for the cross-platform tensor library
- **Silero** for lightweight voice activity detection
- **Tauri** team for the Rust-based application framework
- **CJ Pais and the Handy contributors** for the original app and its documentation
- [**audio.cpp**](https://github.com/0xShug0/audio.cpp) and **transcribe.cpp** for local recognition engines
- [**GigaAM**](https://github.com/salute-developers/GigaAM) and its [v4 model](https://huggingface.co/ai-sage/GigaAM-v4) developers for speech recognition models
- **NVIDIA Parakeet**, **Earshot**, and the **handy-recorder** contributors for speech recognition, voice detection and audio capture
