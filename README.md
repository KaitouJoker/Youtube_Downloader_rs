# YouTube Downloader (Rust)

**English** | [한국어](README_kr.md)

A native Windows desktop YouTube downloader (`youtube_downloader_rs` `v0.1.2`) rewritten in Rust with a **Fluent Design** UI ([Slint](https://slint.dev/)), asynchronous download orchestration ([Tokio](https://tokio.rs/)), and self-contained runtime management — **no Python, Node.js, or external developer environment required**.

---

## Key Features

- **Fluent Design UI, Themes & UI Scaling**: Built with Slint's Fluent style, offering **Fluent Dark** and **Fluent Light** themes, synchronized Windows DWM immersive titlebars, and live **UI & Font Scale** (`80%–150%`) persisted in `config.json`.
- **Automatic Language Detection & Live Switching**: Detects your Windows UI language on first launch (Korean for Korean Windows locales, English otherwise) and supports instant **한국어 / English** switching in **Settings** with automatic persistence.
- **Persistent Recent Download Folder**: Remembers the most recently chosen download folder in `config.json` across restarts.
- **Zero-Dev-Env Standalone Deployment**:
  - **Embedded FFmpeg (`9.0.2`)**: Bundled inside `youtube_downloader_rs.exe` and automatically extracted to `%LOCALAPPDATA%\youtube_downloader_rs\bin\ffmpeg.exe` on startup.
  - **Managed `yt-dlp` with Auto-Update & Rollback**: Automatically checks and updates `yt-dlp.exe` on startup, keeps previous versions side-by-side, and supports pinned rollback in Settings.
  - **Managed `Deno` JS Runtime**: Detects an existing `deno.exe` or installs/repairs it in one click from Settings.
- **High-Resolution & Audio Support**:
  - Analyzes available streams (`1440P`, `4K`, `8K`, fps, and video codec) with thumbnail preview and metadata.
  - Outputs **MP4**, **MKV**, **WebM**, or **MP3** — embedding metadata and cover thumbnails for **MP4**/**MKV** videos, metadata for **WebM**, and ID3 metadata with automatic `1:1` square-cropped cover art for official YouTube Topic / auto-generated **MP3** tracks.
  - Supports browser cookies (`chrome`, `edge`, `firefox`, `brave`, `opera`, `vivaldi`, `safari`).
- **Parallel Queue & Playlist Tools**:
  - Configurable `1–32` concurrent download workers with real-time per-item and overall progress, speed readouts, per-row/bulk error retry, clean process-tree cancellation, and `download_log_YYYYMMDD_HHMMSS.txt` reports.
  - **Per-Item Format & Resolution Snapshot**: Each queued entry captures the selected output format and resolution at the time it is added (displayed as a row badge such as `MP4 · 1080p` or `MP3`), allowing mixed formats and resolutions in the same queue.
  - **Shift+Click** range selection in both the queue and the playlist modal.
  - **Select Missing** playlist matcher compares playlist titles against files already in your save folder (2-pass 1-to-1 fuzzy matching).

---

## Installation

### Option 1: Run the Standalone Windows Executable (Recommended)

1. Download `youtube_downloader_rs.exe` from the [Releases](Release/Release%20v0.1.2.md) page.
2. Double-click `youtube_downloader_rs.exe` — **no Python, Node.js, FFmpeg, or other developer tools need to be pre-installed**.
3. On first run, the app automatically prepares its local runtime components under `%LOCALAPPDATA%\youtube_downloader_rs\`:
   - **FFmpeg (`9.0.2`)** is extracted automatically from the executable to `%LOCALAPPDATA%\youtube_downloader_rs\bin\ffmpeg.exe` (verified with `ffmpeg.stamp`).
   - **`yt-dlp.exe`** is automatically downloaded from GitHub Releases to `%LOCALAPPDATA%\youtube_downloader_rs\tools\yt-dlp\<tag>\yt-dlp.exe` (when **Auto-update on startup** is enabled and internet access is available).
   - **`Deno` JS Runtime**: If `deno.exe` is not already present on your system, open **Settings → Runtime Dependencies** and click **Install / Repair** to download `deno.exe` automatically to `%LOCALAPPDATA%\youtube_downloader_rs\bin\deno.exe`.

> **Note:** Preferences (theme, UI scale, language, save folder, format, cookies, worker count, and `yt-dlp` version settings) are saved to `%APPDATA%\youtube_downloader_rs\config.json`.

### Option 2: Build from Source

Requires the [Rust toolchain](https://rustup.rs/) (Edition 2021, MSVC target on Windows) and `assets/ffmpeg.exe.zst` present in the repository:

```powershell
cargo build --release
```

The compiled executable will be at:

```text
target\release\youtube_downloader_rs.exe
```

Run tests with:

```powershell
cargo test
```

---

## Usage

1. **Ensure Runtime Dependencies Are Ready**
   - Open the **Settings** tab if needed and verify **FFmpeg (Embedded)**, **Deno JS Runtime**, and **yt-dlp** show ready/installed status. (Both `yt-dlp` and `Deno` are required to analyze URLs.)
2. **Analyze a Single Video (Optional) & Choose Options**
   - Paste a YouTube link into the URL bar and click **Analyze** (or press `Enter`).
   - Review the video thumbnail, title, channel, duration, views, and detected resolutions.
   - Under **Download Options**:
     - **Resolution**: Choose `Best Quality` or a specific detected resolution (up to `4K` / `8K`).
     - **Output Format**: Select `mp4`, `mkv`, `webm`, or `mp3`.
     - **Save Folder**: Click **Change** to pick a destination folder (remembered automatically) or **Open Folder** to open it in Explorer.
     - **Cookies**: Select `No Cookies` or a browser (`chrome`, `edge`, `firefox`, `brave`, `opera`, `vivaldi`, `safari`) for age-restricted or member/private videos.
     - **Parallel Workers**: Adjust concurrent downloads between `1` and `32` with `−` / `+`.
3. **Add Items to the Queue**
   - **+ Add**: Adds the URL currently in the URL bar (with its analyzed title if available).
   - **+ Add Multiple**: Opens a modal to paste multiple URLs, one per line.
   - **+ Playlist**: Opens the Playlist modal. Paste a playlist URL and click **Fetch**, then use **Select All**, **Deselect All**, **Select Missing** (auto-checks only videos not already found in your save folder), or **Shift+Click** range selection, and click **Add Selected**.
   - Each added item captures the active **Output Format** and **Resolution** at enqueue time (shown as a badge on its queue row), so changing options afterward won't alter items already in the queue.
4. **Manage & Run the Queue**
   - Use **Shift+Click** on queue rows to select a range, then **Remove Selected**, **Remove Done**, **Retry Errors**, or **Clear All**.
   - Click **Download** to start processing the queue, or **Cancel** to immediately stop active downloads and child processes.
   - Completed runs save a summary log (`download_log_YYYYMMDD_HHMMSS.txt`) inside your save folder.
5. **Settings (Language, Theme, UI Scale & Folder)**
   - Switch **Language** (`한국어` / `English`), **Appearance** (`Fluent Dark` / `Fluent Light`), **UI & Font Scale** (`80%–150%` via `−` / `+`, `85%`–`140%` presets, or `100%` reset), or **Default / Recent Download Folder** at any time; changes apply immediately and persist automatically.

---

## Updating & Rollback

### `yt-dlp` Automatic Updates
- By default, **Auto-update on startup** is enabled in **Settings → yt-dlp Management**.
- Each time the app starts, it queries GitHub Releases (`yt-dlp/yt-dlp`) for the latest release and recent 15 releases. If a newer `yt-dlp.exe` is available (and you haven't pinned an older version), it downloads and activates it automatically.
- When an update is available while auto-update is off or a version is pinned, an **Update available** badge appears in the top header; clicking it opens **Settings**.

### Manual Update & Pinned Rollback
- **Check Updates**: Fetches the latest and recent `yt-dlp` releases from GitHub without installing anything.
- **Rollback to a Previous Version**: In the **Installed & Available Versions** list, click **Activate / Rollback** next to any installed or downloadable older tag.
  - All installed versions are stored independently under `%LOCALAPPDATA%\youtube_downloader_rs\tools\yt-dlp\<tag>\yt-dlp.exe`, so switching between cached versions works even offline.
  - Activating an older version automatically marks it as **Pinned (Rollback)**. While pinned, startup auto-update will **not** silently overwrite your selected version.
- **Resume Latest / Update to Latest**: Click **Update to Latest** in Settings to install and switch to the newest `yt-dlp` release and clear the rollback pin.

### Application, FFmpeg & Deno Updates
- **FFmpeg (`9.0.2`)** is embedded inside `youtube_downloader_rs.exe` with a version-and-size stamp (`ffmpeg.stamp`). Upgrading `youtube_downloader_rs.exe` automatically updates the extracted `ffmpeg.exe` on next launch.
- **Deno** can be installed or repaired anytime from **Settings → Runtime Dependencies → Install / Repair**.

---

## License

This project is licensed under the **GNU Affero General Public License v3.0 (AGPL-3.0)**. See [LICENSE](LICENSE) for details.
