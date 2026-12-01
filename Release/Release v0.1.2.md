# Release v0.1.2

Polish and reliability release for `youtube_downloader_rs` (`0.1.2`), isolating intermediate download artifacts from the user's save folder, adding video thumbnail and metadata embedding for MP4/MKV outputs, and completing `Theme.ui-scale` (`80%–150%`) support across all UI controls.

---

## Enhancements

- **Clean Download Directory Isolation (`TempWorkDir` + `-P` Paths)**
  - Added an RAII `TempWorkDir` guard under `%TEMP%\youtube_downloader_rs_work\dl_<id>_<pid>_<nanos>_<seq>` that removes all intermediate working files across success, error, and cancellation paths.
  - Passes `-P home:<save_dir>`, `-P temp:<work_dir>`, `-P thumbnail:<work_dir>`, and `-P infojson:<work_dir>` to `yt-dlp`, keeping `.part`, `.ytdl`, `.info.json`, downloaded thumbnails, and temporary FFmpeg outputs out of the destination folder.
  - Only the finished media files and a single `download_log_YYYYMMDD_HHMMSS.txt` report remain in the download folder.

- **Video Thumbnail & Metadata Embedding (`MP4` / `MKV` / `WebM`)**
  - **MP4**: Embeds video metadata and cover thumbnail directly via `yt-dlp` (`--embed-metadata --embed-thumbnail`).
  - **MKV**: Uses `--embed-metadata` and embeds cover art via `--embed-thumbnail` when `ffprobe` is available alongside `ffmpeg`, or falls back automatically to fetching a PNG thumbnail into `work_dir` and attaching it with `ffmpeg.exe -attach` (`mimetype=image/...`, `filename=cover.*`) when only the embedded `ffmpeg.exe` is present.
  - **WebM**: Embeds container metadata with `--embed-metadata` (since WebM rejects `--embed-thumbnail` in `yt-dlp`).
  - **MP3**: Continues embedding ID3 metadata and cover art (with `1:1` square cropping for official YouTube Topic / auto-generated tracks) using `TempWorkDir` and cross-drive safe replacement.

- **Complete UI Scaling (`80%–150%`) Across All Controls**
  - Replaced standard Slint widgets that ignored `Theme.ui-scale` with custom theme-aware components in `ui/theme.slint`: `FluentButton`, `FluentLineEdit`, `FluentComboBox`, and `FluentSwitch`, alongside scalable `Path` vector icons (checkbox checkmarks, dropdown chevrons, and dialog `✕` close icons).
  - Applied live `Theme.ui-scale` scaling uniformly across the URL bar, Analyze/Download/Cancel buttons, Download Options dropdowns and worker controls, Queue toolbar and row Retry buttons, **Add Multiple** / **Playlist** dialogs, and **Settings** controls.
  - Wrapped the **Downloader** tab in a `ScrollView` so all cards and controls remain accessible and scroll cleanly at high UI scales (`125%–150%`) or smaller window sizes.

---

## License

Licensed under the **GNU Affero General Public License v3.0 (AGPL-3.0)** — see [LICENSE](../LICENSE).
