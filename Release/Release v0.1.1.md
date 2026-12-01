# Release v0.1.1

Bug-fix and usability release for `youtube_downloader_rs` (`0.1.1`), resolving Windows GUI `yt-dlp` stdout pipe failures, adding per-queue-item format/resolution snapshots, and introducing persisted live UI & font scaling.

---

## Bug Fixes

- **Windows GUI `yt-dlp` `Invalid argument` / `flushing sys.stdout` Error**
  - Fixed `[Errno 22] Invalid argument` and `Exception ignored while flushing sys.stdout` errors triggered when spawning `yt-dlp.exe` from a Windows GUI-subsystem process (`subsystem = "windows"`).
  - Subprocess spawning now attaches `Stdio::null()` for `stdin` (preventing inherited invalid console handles), sets `NO_COLOR=1`, `PYTHONUTF8=1`, and `PYTHONIOENCODING=utf-8`, and passes `--encoding utf-8` to `yt-dlp`.
  - Replaced strict UTF-8 line reading in `download_item` with raw byte line splitting (`\r` / `\n`) and fallback decoding (`UTF-8` → Windows `CP_ACP` via `MultiByteToWideChar` → lossy UTF-8), preventing premature stdout pipe closure on non-UTF-8 output bytes.

- **Per-Queue-Item Format & Resolution Snapshot**
  - Fixed an issue where changing **Output Format** or **Resolution** after adding items to the queue caused all queued items to download using the latest UI selection instead of the options active when each item was queued.
  - **+ Add**, **+ Add Multiple**, and **+ Playlist** now capture a per-item snapshot (`output_format`, `max_height`, and `resolution_label`) at enqueue time, so queuing e.g. an `MP4` item and then switching to `MP3` downloads each item in its own captured format and resolution (and preserves those options across retries).
  - Added compact format badges on each queue row (such as `MP4`, `MP4 · 1080p`, or `MP3`) to make each queued item's captured target format/resolution visible at a glance.

---

## Enhancements

- **Persisted UI & Font Scale Setting (`80%–150%`)**
  - Added a **UI & Font Scale** card in **Settings** supporting live adjustment between `80%` and `150%` using `−` / `+` (`5%` steps), quick preset pills (`85%`, `100%`, `115%`, `125%`, `140%`), and a **Reset** (`100%`) button.
  - Scales fonts, controls, spacing, queue rows, and modals smoothly in real time without restarting, and persists `ui_scale` (clamped to `0.80..=1.50`) in `%APPDATA%\youtube_downloader_rs\config.json`.

---

## License

Licensed under the **GNU Affero General Public License v3.0 (AGPL-3.0)** — see [LICENSE](../LICENSE).
