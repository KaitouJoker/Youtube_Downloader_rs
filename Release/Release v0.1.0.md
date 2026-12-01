# Release v0.1.0

**Initial Rust port of `Youtube_Downloader`** — a native Windows desktop application rewritten in Rust (`youtube_downloader_rs` `0.1.0`) with a modern Fluent Design UI, zero external dev-environment dependencies, and built-in runtime management.

---

## Highlights

- **Fluent Design UI (Dark & Light Themes + Windows Immersive Titlebar)**
  - Built with Slint (`fluent-dark` style) featuring **Fluent Dark** and **Fluent Light** color themes, subtle surface hierarchy, and segmented navigation between **Downloader** and **Settings**.
  - Integrates with Windows DWM (`DwmSetWindowAttribute`) so the native window titlebar automatically matches the active Dark/Light theme on startup and when toggled.

- **OS Default Language Detection & Instant Live Switching**
  - Automatically detects the Windows UI language on first launch (`GetUserDefaultUILanguage()`): Korean locales default to **한국어**, and all other locales default to **English**.
  - Switch between **한국어** and **English** at any time in **Settings** — every label, placeholder, status badge, modal, and queue row updates immediately without restarting, and the choice is saved to `config.json`.

- **Persistent Download Folder**
  - Remembers your most recently selected download folder across sessions in `%APPDATA%\youtube_downloader_rs\config.json` (defaulting to the OS Downloads folder and falling back safely if a previously saved path no longer exists).

- **Embedded Standalone FFmpeg (`9.0.2`)**
  - Bundles standalone `ffmpeg.exe` (`9.0.2-full_build-www.gyan.dev`, compressed with `zstd`) directly inside `youtube_downloader_rs.exe`.
  - Automatically extracts and stamp-verifies `ffmpeg.exe` under `%LOCALAPPDATA%\youtube_downloader_rs\bin\ffmpeg.exe` on startup — no manual FFmpeg installation or `PATH` setup required.

- **Automatic `yt-dlp` Updates, Version History & Pinned Rollback**
  - Checks GitHub Releases (`yt-dlp/yt-dlp`) on startup and automatically updates `yt-dlp.exe` when **Auto-update on startup** is enabled.
  - Keeps downloaded releases side-by-side in `%LOCALAPPDATA%\youtube_downloader_rs\tools\yt-dlp\<tag>\yt-dlp.exe` with full PE (`MZ`) and file-size validation.
  - Switch to or download any recent/installed version in **Settings** via **Activate / Rollback**; rolling back pins that version (`Pinned (Rollback)`) so startup auto-update will not overwrite it until you click **Update to Latest**.

- **Zero-Dev-Env `Deno` JS Runtime Provisioning**
  - Requires no Python, Node.js, or developer toolchain on the user's machine.
  - Detects an existing `deno.exe` or lets you install/repair the standalone Windows `deno.exe` directly from **Settings → Runtime Dependencies** into `%LOCALAPPDATA%\youtube_downloader_rs\bin\deno.exe`.

- **High-Resolution Video & Audio Downloading**
  - **URL Analysis**: Inspects video metadata (`--dump-json --no-download --no-playlist`), displays a Lanczos-resized `192×108` thumbnail, channel, duration, view count, and highest available resolution (`1440P` / `4K` / `8K` support with fps & codec tags).
  - **Output Formats**: `mp4`, `mkv`, `webm`, and `mp3` (`--audio-quality 0` with embedded metadata), plus browser cookie extraction (`chrome`, `edge`, `firefox`, `brave`, `opera`, `vivaldi`, `safari`).
  - **MP3 Official-Track Square Cover Embedding**: Automatically detects YouTube Topic / auto-generated official audio tracks, center-crops non-square thumbnails to `1:1`, and embeds ID3v2.3 album cover art via `ffmpeg`.

- **Parallel Queue, Shift+Click Selection & Playlist Missing-Item Matching**
  - Bounded concurrent downloads (`1–32` parallel workers, default `CPU cores - 1`) with per-row and overall progress bars, decimal speed/size readouts (`KB`/`MB`/`GB`/`TB`), error retry, full Windows process-tree cancellation (`taskkill /T /F`), and `download_log_YYYYMMDD_HHMMSS.txt` summaries.
  - **Shift+Click** range selection in both the download queue and the playlist picker modal.
  - **Select Missing** in the playlist modal performs 2-pass 1-to-1 fuzzy matching against existing file stems in your save folder so you only queue tracks you haven't downloaded yet.

- **Custom Multi-Resolution Application Icon**
  - Includes a custom Fluent-style multi-resolution Windows icon (`16`, `24`, `32`, `48`, `64`, `128`, `256` px in `assets/app.ico`) embedded into the executable resource table and window/header UI.

---

## Runtime Paths (Windows)

| Item | Path |
| :--- | :--- |
| Configuration | `%APPDATA%\youtube_downloader_rs\config.json` |
| Embedded FFmpeg | `%LOCALAPPDATA%\youtube_downloader_rs\bin\ffmpeg.exe` |
| Managed Deno | `%LOCALAPPDATA%\youtube_downloader_rs\bin\deno.exe` |
| Managed `yt-dlp` versions | `%LOCALAPPDATA%\youtube_downloader_rs\tools\yt-dlp\<tag>\yt-dlp.exe` |
| Download logs | `<save_dir>\download_log_YYYYMMDD_HHMMSS.txt` |

---

## License

Licensed under the **GNU Affero General Public License v3.0 (AGPL-3.0)** — see [LICENSE](../LICENSE).
