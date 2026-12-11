# Dictée

**Local desktop dictation with a focus on Windows and Russian-language recognition.**

Dictée is an independent fork of Handy. Press a shortcut, speak, and insert the resulting text into the app you are using. Recognition runs on your computer once a model is installed. Dictée adds live previews, GigaAM recognition, and Windows-specific recording and clipboard controls. [Original Handy project](https://github.com/cjpais/Handy)

## Why Dictée?

The fork adapts Handy’s local dictation workflow for longer dictation, Russian-language models, and more reliable recording and insertion on Windows. Dictée is developed with extensive use of AI-assisted software engineering, guided by human design decisions, practical testing, and everyday use. The original application was created by CJ Pais and the Handy contributors.

### What Dictée adds

- **Live dictation.** Native Streaming feeds audio into a compatible recognizer as you speak and shows partial results. Sliding Window previews recent audio, and VAD Chunking recognizes completed speech segments with a configurable pause length. Dictée inserts the final text once, when dictation ends. Optional paragraph formatting follows sentence-ending pauses or groups sentences near a target length. You can also apply it when retranscribing a history entry.
- **Windows microphone capture.** The recorder requests a 500 ms WASAPI buffer and uses the system buffer if the device rejects it. If the microphone disconnects, Dictée warns you and can insert the speech already captured. VAD preserves audio around speech boundaries and flushes buffered speech at stop so a trailing syllable can reach the recognizer. Debug logs report platform buffer overruns or underruns (xruns) separately from frames dropped by Dictée’s capture queue.
- **Recognition and voice detection.** Dictée adds GigaAM v4 for Russian and English. The optional audio.cpp engine provides native streaming with GigaAM v4 RNN-T on Windows x64. GigaAM VAD can be selected independently of the recognition engine.
- **Windows clipboard controls.** Restore the previous clipboard, keep the dictated text with or without Windows clipboard history, or clear the active clipboard after inserting. Debug settings include control over how long the Windows paste modifier is held.
- **Benchmarks and diagnostics.** Benchmark Lab replays the same saved audio across recognition engines, models, VAD backends, and supported settings such as streaming context size. It exports results as JSON. Fast Simulation supports Standard and VAD Chunking in live replay. Debug logs report dictation timings and Windows paste stages.
- **Storage and history.** Connect existing model and history folders. New profiles keep dictation text and recordings indefinitely by default. Dictée can start from a settings backup if the primary configuration cannot be read. Search and sort dictations, including favorites first or longest first.
- **Appearance.** Dictée has its own icon and Terracotta Light and Terracotta Dark themes for the app and recording overlay, alongside System, Light, and Dark.

## Quick Start

1. Build Dictée from this repository, or use a package from [Dictée Releases](https://github.com/dikkoi/dictee/releases) if available for your platform.
2. Launch Dictée and grant microphone access. On macOS, grant Accessibility access for shortcuts and text insertion.
3. Open **Models**, download or install a model, and select it. Configure the recording shortcut in **General**.
4. Put the cursor in a text field. Hold the shortcut and release it when you finish speaking, or tap twice if you use toggle recording. Hold-only and Toggle-only modes are also available.

Windows x64 is Dictée’s primary target. Capture and interruption recovery were tested with local Windows microphones. Windows ARM64, macOS, and Linux retain Handy’s build paths and have yet to receive the same Dictée testing. The optional audio.cpp and GigaAM VAD integrations require Windows x64.

On Debian or Ubuntu, use `sudo apt install ./your-package.deb` to install a locally built or downloaded Debian package with its dependencies. If you already used `dpkg` and dependencies are missing, run `sudo apt --fix-broken install`.

### Development Setup

Install Rust, Bun, and your platform’s dependencies from [BUILD.md](BUILD.md). That guide comes from Handy. Use the Dictée checkout and commands below.

```bash
git clone https://github.com/dikkoi/dictee.git
cd dictee
bun install
```

Place [silero-vad-v6.2-F32.gguf](https://huggingface.co/handy-computer/silero-vad-v6.2-gguf/resolve/main/silero-vad-v6.2-F32.gguf) in `src-tauri/resources/models/` if it is missing. Then start development or build a release executable.

```bash
bun run tauri dev
bun run tauri build --no-bundle
```

For an installer, use `bun run tauri build` with the bundling tools for your platform. The Cargo executable is still called `klavishnitsa` (`klavishnitsa.exe` on Windows). A distributed Windows executable may be named `Dictée.exe`. Built-in update checking is disabled in Dictée.

### Recognition Engines and Models

| Engine | Models and platform |
| --- | --- |
| transcribe.cpp | Default local engine for Whisper GGML and compatible GGUF models. The catalog includes Whisper, Parakeet, GigaAM, Moonshine, SenseVoice, Canary, Nemotron, Cohere Transcribe, Fun-ASR, Qwen3-ASR, Granite Speech, and other families. Acceleration depends on the build and model. Windows x64 builds include Vulkan, and Apple Silicon builds include Metal. |
| audio.cpp | Optional Windows x64 engine using GigaAM v4 RNN-T on Vulkan. It requires a compatible audio.cpp 0.5.x runtime in `audio-cpp/` beside the executable and `gigaam-v4-rnnt-q8_0.gguf` in the active model folder. Dictée keeps your transcribe.cpp model selection when you change engines. |

#### GigaAM v4 in Dictée

| Engine | Variant | Live recognition |
| --- | --- | --- |
| transcribe.cpp | E2E-RNN-T, Q8_0, model ID `gigaam-v4-e2e-rnnt` | Sliding Window and VAD Chunking can use batch inference on portions of the recording. |
| audio.cpp | RNN-T, Q8_0, model ID `audio-cpp-gigaam-v4` | Native Streaming carries the model’s stream state across audio chunks and flushes it when you stop. |

GigaAM was developed by the Salute Developers team. The audio.cpp integration uses the GigaAM port from the amx-community fork. [Original GigaAM repository](https://github.com/salute-developers/GigaAM) · [GigaAM v4 model card](https://huggingface.co/ai-sage/GigaAM-v4) · [audio.cpp upstream](https://github.com/0xShug0/audio.cpp) · [audio.cpp GigaAM port](https://github.com/amx-community/audio.cpp)

Supported languages, quantizations, and compatibility with live modes vary by model. See **Models** in the app or the [model catalog](src-tauri/src/catalog/catalog.json) for specific variants. Use `--list-models` for CLI model IDs.

Voice activity detection (VAD) identifies speech in the audio. On Windows x64, you can select GigaAM VAD with `gigaam_vad.dll` in the same `audio-cpp/` directory and `gigaam-v4-vad.gguf` in the active model folder. For a plain source build, supply the optional runtime files and weights separately.

### Data and History

| Setup | Default data directory |
| --- | --- |
| Windows | `%LOCALAPPDATA%\Dictée` |
| macOS | `~/Library/Application Support/com.arthur.klavishnitsa/` |
| Linux | `$XDG_DATA_HOME/com.arthur.klavishnitsa/` or `~/.local/share/com.arthur.klavishnitsa/` |
| Portable | `Data/` next to the executable. To enable it, create a file named `portable` beside the executable containing `Handy Portable Mode`. |

Open **Advanced → Storage** to see or change the active model and history folders. Select an existing model folder to use compatible files already on disk. To open an existing history, select the folder containing both `history.db` and `recordings/`. Folder changes take effect after a restart.

By default, settings live in `settings_store.json`, models in `models/`, and logs in `logs/`. The history database is `history/history.db` and its audio is in `history/recordings/`. New profiles retain text and recordings indefinitely unless you set a retention limit or delete entries. To back up dictations, quit Dictée and copy the whole active history folder.

#### Settings Recovery

If an existing profile’s settings file is missing or invalid at startup, Dictée automatically tries `backup/settings_store.json.bak`. A valid backup lets you continue dictating in recovery mode. Settings changes in that session stay in memory, the primary file is left as found, and automatic history cleanup is paused. The settings backup covers configuration. The history database and recordings are stored separately.

#### Privacy

Speech recognition processes audio locally. Saved dictations and their audio remain in the active history folder. Model downloads contact the model host. If you enable post-processing with a remote provider, Dictée sends the recognized text to that provider for processing.

## Configuration and CLI

### Debug Mode

Dictée includes an advanced debug mode for development and troubleshooting. Access it by pressing:

- **macOS**: `Cmd+Shift+D`
- **Windows/Linux**: `Ctrl+Shift+D`

### CLI Parameters

The examples use the Cargo executable name `klavishnitsa`. On Windows, use the path to your executable, for example `.\Dictée.exe`. For a macOS app bundle, invoke its executable directly from `Contents/MacOS/`.

**Control a running instance**

```bash
klavishnitsa --toggle-transcription    # Toggle recording
klavishnitsa --toggle-post-process     # Toggle recording with post-processing
klavishnitsa --cancel                  # Cancel the current operation
```

**Startup flags**

```bash
klavishnitsa --start-hidden            # Start without showing the main window
klavishnitsa --no-tray                 # Start without the tray icon
klavishnitsa --debug                   # Enable verbose debug logging
klavishnitsa --help                    # Show available flags
klavishnitsa --start-hidden --no-tray  # Combine startup flags
```

**File transcription and benchmarking**

```bash
klavishnitsa --list-models --json
klavishnitsa --list-devices
klavishnitsa --transcribe-file recording.wav --model MODEL_ID --repeat 3 --json
```

Use a 16 kHz mono 16-bit PCM WAV with `--transcribe-file` (or `-f`). The command runs without the app window or microphone and uses the selected model unless you specify an installed model by ID. It skips model downloads and silence removal. Long audio can still be split at pauses. Use `--device-index N` with a transcribe.cpp model to select an index from `--list-devices`. `--repeat N` reports the fastest run as `best_ms`, and `--json` produces machine-readable results.

### Transcription hook

Advanced users on macOS and Linux can rewrite text right before Dictée pastes it. Put an executable at `hooks/transcription` in Dictée's app data folder (`~/Library/Application Support/com.arthur.klavishnitsa/` on macOS, `~/.local/share/com.arthur.klavishnitsa/` on Linux). Dictée writes the text to its stdin, after any LLM post-processing, and pastes its stdout. One trailing newline is removed, and empty output pastes nothing. If the hook fails or runs longer than 30 seconds, the original text is pasted.

On macOS, Dictée started from the Dock or Finder uses the system `PATH` `/usr/bin:/bin:/usr/sbin:/sbin`. Use absolute paths for anything else, such as `/opt/homebrew/bin/opencc`.

Example that prefixes `#` when Terminal is the frontmost app (macOS):

```bash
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

This project is actively being developed and has some [known issues](https://github.com/cjpais/Handy/issues). We believe in transparency about the current state:

### Bluetooth Headset Microphones (macOS)

Using a Bluetooth headset microphone on macOS may temporarily reduce playback quality or volume while recording because Bluetooth switches to bidirectional audio. Keep your headphones as the output device and select your Mac's built-in or an external microphone in Dictée to avoid this.

### fn and Globe Key Shortcuts (macOS)

Shortcuts that include the `fn` (Globe) key **only work on Apple keyboards**, such as a MacBook keyboard or an Apple external keyboard.

`fn` is not part of the standard USB HID keyboard specification. Apple reports it through a vendor-specific usage that macOS honors only from Apple devices, while third-party keyboards handle their `Fn` key entirely in firmware and send nothing to the computer. There is no event for Dictée to listen for.

If you switch between a MacBook keyboard and an external one, pick a shortcut built from standard modifiers (`ctrl`, `option`, `shift`, `command`) or a regular key instead.

### Administrator Apps (Windows)

Windows doesn't let Dictée paste into apps that are running as administrator, so Dictée shows an error and the transcript is saved in History. With the Handy Keys keyboard implementation, the shortcut also won't work while an administrator app is focused. This is expected. To use Dictée with these apps, run Dictée as administrator too.

<details>
<summary>Linux setup, clipboard, and global shortcuts</summary>

### Linux Notes

**Paste Method:**

On Linux, new installs paste with **Shift+Insert** (**Clipboard (Shift+Insert)** in **Advanced → Paste Method**). It puts the transcript on both the clipboard and the primary selection, so the same key pastes in GUI apps (which read the clipboard) and in terminals such as kitty, Ghostty, Alacritty and GNOME Terminal (which read the primary selection), then restores both. **Direct** typing depends on your keyboard layout and can drop capitals and accented characters or type the wrong characters on non-US layouts.

**Text Input Tools:**

Dictée needs a tool to send the paste key (or to type, with Direct). Install the appropriate one for your display server:

| Display Server | Recommended Tool | Install Command                                    |
| -------------- | ---------------- | -------------------------------------------------- |
| X11            | `xdotool`        | `sudo apt install xdotool`                         |
| Wayland        | `wtype`          | `sudo apt install wtype`                           |
| Both           | `dotool`         | `sudo apt install dotool` (requires `input` group) |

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

    | Distro        | Package to install    | Example command                        |
    | ------------- | --------------------- | -------------------------------------- |
    | Ubuntu/Debian | `libgtk-layer-shell0` | `sudo apt install libgtk-layer-shell0` |
    | Fedora/RHEL   | `gtk-layer-shell`     | `sudo dnf install gtk-layer-shell`     |
    | Arch Linux    | `gtk-layer-shell`     | `sudo pacman -S gtk-layer-shell`       |

  - For building from source on Ubuntu/Debian, you may also need `libgtk-layer-shell-dev`.

- The recording overlay is disabled by default on Linux (`Overlay Position: None`) because certain compositors treat it as the active window. When the overlay is visible it can steal focus, which prevents Dictée from pasting back into the application that triggered transcription. If you enable the overlay anyway, be aware that clipboard-based pasting might fail or end up in the wrong window.
- Dictée picks the WebKit renderer on Linux from the linked WebKitGTK version: 2.54 and newer keep the compositor on shared memory (`WEBKIT_DMABUF_RENDERER_FORCE_SHM=1`), older releases disable DMA-BUF rendering (`WEBKIT_DISABLE_DMABUF_RENDERER=1`). Explicit values for either variable are preserved. For rendering workarounds, see [the Linux renderer instructions](#3-configure-the-webkit-renderer).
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

  ```ini
  bindsym $mod+o exec klavishnitsa --toggle-transcription
  ```

  **Hyprland:**

  Add to your config file (`~/.config/hypr/hyprland.conf`):

  ```ini
  bind = $mainMod, O, exec, klavishnitsa --toggle-transcription
  ```

- You can also trigger Dictée externally via Unix signals or the CLI flags, which lets Wayland window managers or other hotkey daemons keep ownership of keybindings:

  | Action                                    | Trigger                                                  |
  | ----------------------------------------- | -------------------------------------------------------- |
  | Toggle transcription                      | `pkill -USR2 -n klavishnitsa` or `klavishnitsa --toggle-transcription` |
  | Toggle transcription with post-processing | `klavishnitsa --toggle-post-process`                            |

  Example Sway config:

  ```ini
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

</details>

<details>
<summary>Verify signatures on upstream Handy releases</summary>

## Verify Upstream Handy Release Signatures

Handy release artifacts are signed with Tauri's updater signature format. Use the public key from the matching Handy release tag under `plugins.updater.pubkey`. This example applies to upstream artifacts and their matching signature files. [Handy releases](https://github.com/cjpais/Handy/releases)

To verify a release manually, set `ARTIFACT` to the filename you downloaded, save the `pubkey` value from `src-tauri/tauri.conf.json` to `handy.pub.b64`, then decode the public key and matching `.sig` file from base64 and verify the artifact with `minisign`:

```bash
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

```text
Signature and comment signature verified
```

These signature files use minisign format.

</details>

## Troubleshooting

### Previous Clipboard Content Is Pasted Instead of the Transcription

If the transcription is correct in **History** but Dictée inserts text you copied earlier, see [issue #502](https://github.com/cjpais/Handy/issues/502). With the standard clipboard paste method, Dictée restores your previous clipboard after a fixed delay. Under load, the receiving application may read the clipboard only after that restoration.

1. Open Dictée's settings window and press `Cmd+Shift+D` (macOS) or `Ctrl+Shift+D` (Windows/Linux) to reveal **Debug**.
2. On **macOS and Windows**, try **Reliable Paste (Beta)** in Debug with a clipboard paste method selected. This experimental mode uses clipboard read notifications to decide when to restore the clipboard. Test it in the application where the problem occurs.
3. If Reliable Paste is disabled or unavailable, increase **Paste Delay (After)** in Debug and test again. This controls the wait before restoring your previous clipboard. **Paste Delay (Before)** controls the wait before sending the paste keystroke and addresses a different part of the operation. These delay settings apply to the standard paste path, not Reliable Paste.

If the problem persists, add your Dictée version, operating system, receiving application, paste method, Reliable Paste setting, and before/after delays to the existing issue. Redact private dictated text before sharing logs.

### Manual Model Installation

If Dictée cannot download a model through your network, download the file in a browser or on another computer.

1. Open **Advanced → Storage** and locate the active **Model folder**. The default is `models/` under your [data directory](#data-and-history).
2. Download the files and keep their original names. These are examples from the catalog and the inherited Whisper downloads.

   | Model | Download |
   | --- | --- |
   | Whisper Small | [ggml-small.bin](https://blob.handy.computer/ggml-small.bin) |
   | Whisper Medium | [whisper-medium-q4_1.bin](https://blob.handy.computer/whisper-medium-q4_1.bin) |
   | Whisper Large v3 Turbo | [ggml-large-v3-turbo.bin](https://blob.handy.computer/ggml-large-v3-turbo.bin) |
   | Whisper Large v3 | [ggml-large-v3-q5_0.bin](https://blob.handy.computer/ggml-large-v3-q5_0.bin) |
   | Parakeet Unified English 0.6B | [parakeet-unified-en-0.6b-Q8_0.gguf](https://huggingface.co/handy-computer/parakeet-unified-en-0.6b-gguf/resolve/main/parakeet-unified-en-0.6b-Q8_0.gguf) |
   | GigaAM v4 E2E-RNN-T for transcribe.cpp | [gigaam-v4-e2e-rnnt-Q8_0.gguf](https://huggingface.co/70sh1/gigaam-v4-e2e-rnnt-gguf/resolve/2a312d783963ca3433768281faea00cdcf2569c5/gigaam-v4-e2e-rnnt-Q8_0.gguf) |
   | GigaAM v4 RNN-T for audio.cpp | [gigaam-v4-rnnt-q8_0.gguf](https://huggingface.co/amx-community/GigaAM-v4-GGUF/resolve/main/gigaam-v4-rnnt-q8_0.gguf) |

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

<details>
<summary>Troubleshoot Linux startup, rendering, and overlays</summary>

### Linux Startup Crashes or Instability

If Dictée crashes at startup on Linux, fails to display a window, or reports a Wayland protocol error, try the following steps.

#### 1. Install or reinstall `gtk-layer-shell`

Dictée uses `gtk-layer-shell` for its recording overlay and links against it at runtime. A missing or broken installation is the most common cause of startup failures and can manifest as a crash or a hang well before any window is shown. Make sure the runtime package is installed for your distro:

| Distro        | Package to install    | Example command                        |
| ------------- | --------------------- | -------------------------------------- |
| Ubuntu/Debian | `libgtk-layer-shell0` | `sudo apt install libgtk-layer-shell0` |
| Fedora/RHEL   | `gtk-layer-shell`     | `sudo dnf install gtk-layer-shell`     |
| Arch Linux    | `gtk-layer-shell`     | `sudo pacman -S gtk-layer-shell`       |

If it is already installed and you still see startup problems, try reinstalling it (e.g. `sudo pacman -S gtk-layer-shell` again) in case the library files were corrupted by a partial upgrade.

#### 2. Disable the GTK layer shell overlay

If installing the library does not help, you can skip `gtk-layer-shell` initialization entirely as a workaround. On some compositors (notably KDE Plasma under Wayland) it has been reported to interact poorly with the recording overlay. With this variable set, the overlay falls back to a regular always-on-top window:

```bash
HANDY_NO_GTK_LAYER_SHELL=1 klavishnitsa
```

#### 3. Configure the WebKit renderer

Dictée picks the renderer at startup from the WebKitGTK build it links, because the DMA-BUF renderer crashes on some GPU/driver combinations but the non-composited fallback loses pixels on the 2.54 series:

- **WebKitGTK 2.54 and newer:** the compositor stays enabled and is forced onto shared memory with `WEBKIT_DMABUF_RENDERER_FORCE_SHM=1`. 2.54 composites only the damaged region of every frame, so the previous workaround (`WEBKIT_DISABLE_DMABUF_RENDERER=1`) left transparent windows such as the recording overlay showing only their animated parts ([#2166](https://github.com/cjpais/Handy/issues/2166)).
- **Older releases:** DMA-BUF rendering is disabled with `WEBKIT_DISABLE_DMABUF_RENDERER=1`, which can cause blank windows but matches the previous behavior.

Explicit environment-variable values are preserved, including in the Nix package:

```bash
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

```ini
Exec=env HANDY_NO_GTK_LAYER_SHELL=1 klavishnitsa
```

Dictée's built-in autostart rewrites its generated desktop entry, so editing that entry is not a durable workaround. For autostart, use an appropriate session/service environment, or disable Dictée's built-in autostart and manage your own startup entry with the required variable.

If a workaround helps you, please [open a Dictée issue](https://github.com/dikkoi/dictee/issues) and include your distro, desktop environment, and session type.

### Empty recording overlay on Hyprland / Omarchy

If the recording overlay is empty or bordered, fully quit Dictée and launch a
[native installation](BUILD.md#linux-install-from-source) with Wayland enabled:

```bash
env -u HANDY_NO_GTK_LAYER_SHELL GDK_BACKEND=wayland klavishnitsa
```

If this works, apply `GDK_BACKEND=wayland` only to Dictée's launcher.

The inherited Handy AppImage launcher forces `GDK_BACKEND=x11` in its launch script, after your environment, so
`GDK_BACKEND=wayland ./Handy.AppImage` has no effect. Use `HANDY_GDK_BACKEND` instead; Handy copies it
into `GDK_BACKEND` before GTK starts:

```bash
HANDY_GDK_BACKEND=wayland ./Handy_x.y.z_amd64.AppImage
```

For a launcher, put the variable in the `.desktop` entry, for example
`Exec=env HANDY_GDK_BACKEND=wayland /path/to/Handy_x.y.z_amd64.AppImage`.

Try native Wayland if the AppImage shows a frozen Language dropdown, a black window after closing
to the tray and relaunching ([#1729](https://github.com/cjpais/Handy/issues/1729)), or exits with
`Failed to initialize gtk backend` on a Wayland-only compositor such as Niri without XWayland
([#2034](https://github.com/cjpais/Handy/issues/2034)). The AppImage defaults to X11 because of
[tauri#8541](https://github.com/tauri-apps/tauri/issues/8541), so this stays opt-in.

</details>

### Vulkan Overlays and Capture Tools on Windows (`HANDY_KEEP_VULKAN_IMPLICIT_LAYERS`)

On Windows, Dictée asks the Vulkan loader to skip implicit layers to avoid crashes caused by overlay and capture hooks ([#2049](https://github.com/cjpais/Handy/issues/2049)). GPU acceleration remains enabled; this does not change system-wide settings.

To opt out for GPU selection or debugging tools, fully quit Dictée (including the tray icon), then run both commands in the same PowerShell window:

```powershell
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
- [handy.computer](https://handy.computer) has upstream demos and documentation.

## License

Dictée carries forward Handy’s MIT license and copyright notice, Copyright (c) 2025 CJ Pais. See the [MIT license](LICENSE) and the bundled notices for [ggml](LICENSE-ggml), [transcribe.cpp](LICENSE-transcribe.cpp), and [handy-recorder](src-tauri/vendor/handy-recorder/LICENSE).

The Handy name, logo, icon, and brand assets remain subject to the upstream brand terms. Dictée uses its own branding. [Handy’s brand terms](https://github.com/cjpais/Handy#license)

## Acknowledgments

- **Whisper** by OpenAI for the speech recognition model
- **ggml** for an amazing cross-platform tensor library
- **Silero** for great lightweight VAD
- **Tauri** team for the excellent Rust-based app framework
- **CJ Pais and the Handy contributors** for the original app and its documentation
