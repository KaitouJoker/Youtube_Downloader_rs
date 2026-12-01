use crate::types::{
    CookieBrowser, DownloadOptions, DownloadStage, PlaylistEntry, QueueItem, ResolutionOption,
    VideoFormatInfo, VideoInfo,
};
use chrono::Local;
use image::imageops::FilterType;
use regex::Regex;
use serde_json::Value;
use std::collections::HashSet;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, BufReader};
use tokio::process::Command;
use tokio::sync::{Notify, Semaphore};
use tokio::task::JoinSet;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

static RE_NON_WORD: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\W+").expect("valid regex"));
static RE_DEST: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\[download\] Destination:\s+(.+)").expect("valid regex"));
static RE_PCT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\[download\]\s+([\d.]+)%\s+of\s+~?\s*([\d.]+\S+)").expect("valid regex")
});
static RE_SIZE_SPLIT: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"([\d.]+)([\w/]+)").expect("valid regex"));
static RE_SPEED: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"at\s+([\d.]+\S+/s)").expect("valid regex"));
static RE_EXTRACT_DEST: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\[ExtractAudio\] Destination:\s+(.+)").expect("valid regex"));

/// Shared cancellation controller for active download queues.
///
/// Tracks whether cancellation has been requested, wakes waiting tasks
/// immediately via [`Notify`], and keeps a set of active child PIDs so
/// entire process trees (including PyInstaller children and `ffmpeg.exe`)
/// are terminated on cancel.
#[derive(Debug, Default)]
pub struct CancelControl {
    cancelled: AtomicBool,
    notify: Notify,
    active_pids: Mutex<HashSet<u32>>,
}

#[allow(dead_code)]
pub type CancelToken = CancelControl;

#[cfg(windows)]
fn kill_pid_tree_sync(pid: u32) {
    use std::os::windows::process::CommandExt;
    let _ = std::process::Command::new("taskkill")
        .args(["/PID", &pid.to_string(), "/T", "/F"])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .stdin(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .status();
}

async fn kill_process_tree(child: &mut tokio::process::Child) {
    #[cfg(windows)]
    if let Some(pid) = child.id() {
        let _ = tokio::task::spawn_blocking(move || kill_pid_tree_sync(pid)).await;
    }
    let _ = child.kill().await;
    let _ = child.wait().await;
}

impl CancelControl {
    pub fn new() -> Self {
        Self::default()
    }

    /// Request cancellation of all queued and active downloads and terminate active process trees.
    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::SeqCst);
        self.notify.notify_waiters();

        #[cfg(windows)]
        {
            let pids: Vec<u32> = self
                .active_pids
                .lock()
                .map(|set| set.iter().copied().collect())
                .unwrap_or_default();
            if !pids.is_empty() {
                std::thread::spawn(move || {
                    for pid in pids {
                        kill_pid_tree_sync(pid);
                    }
                });
            }
        }
    }

    /// Reset cancellation state before starting a new queue run.
    pub fn reset(&self) {
        self.cancelled.store(false, Ordering::SeqCst);
    }

    /// Returns `true` if cancellation has been requested.
    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::SeqCst)
    }

    /// Resolves immediately if already cancelled, or waits until `cancel()` is called.
    pub async fn cancelled(&self) {
        loop {
            let notified = self.notify.notified();
            if self.is_cancelled() {
                return;
            }
            notified.await;
            if self.is_cancelled() {
                return;
            }
        }
    }

    /// Number of currently registered child process IDs.
    #[allow(dead_code)]
    pub fn active_pid_count(&self) -> usize {
        self.active_pids
            .lock()
            .map(|set| set.len())
            .unwrap_or(0)
    }

    fn register_pid(&self, pid: Option<u32>) {
        if let Some(pid) = pid {
            if let Ok(mut set) = self.active_pids.lock() {
                set.insert(pid);
            }
        }
    }

    fn unregister_pid(&self, pid: Option<u32>) {
        if let Some(pid) = pid {
            if let Ok(mut set) = self.active_pids.lock() {
                set.remove(&pid);
            }
        }
    }
}

/// Build an augmented `PATH` value with `deno`, `ffmpeg`, and `yt-dlp` parent directories prepended.
pub fn build_subprocess_env_path(
    yt_dlp: Option<&Path>,
    ffmpeg: Option<&Path>,
    deno: Option<&Path>,
) -> OsString {
    let mut dirs: Vec<PathBuf> = Vec::new();
    let mut seen: HashSet<PathBuf> = HashSet::new();

    for tool in [deno, ffmpeg, yt_dlp].into_iter().flatten() {
        if let Some(parent) = tool.parent() {
            if !parent.as_os_str().is_empty() && seen.insert(parent.to_path_buf()) {
                dirs.push(parent.to_path_buf());
            }
        }
    }

    if let Some(existing) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&existing) {
            if seen.insert(dir.clone()) {
                dirs.push(dir);
            }
        }
    }

    std::env::join_paths(dirs).unwrap_or_else(|_| std::env::var_os("PATH").unwrap_or_default())
}

fn configure_subprocess(
    cmd: &mut Command,
    yt_dlp: Option<&Path>,
    ffmpeg: Option<&Path>,
    deno: Option<&Path>,
) {
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);

    // Prevent GUI-subsystem children from inheriting an invalid console stdin handle.
    cmd.stdin(Stdio::null());
    cmd.env("PYTHONUTF8", "1");
    cmd.env("PYTHONIOENCODING", "utf-8");
    cmd.env("NO_COLOR", "1");
    cmd.env("PATH", build_subprocess_env_path(yt_dlp, ffmpeg, deno));
    cmd.kill_on_drop(true);
}

#[cfg(windows)]
fn decode_windows_acp(bytes: &[u8]) -> Option<String> {
    use windows_sys::Win32::Globalization::{MultiByteToWideChar, CP_ACP, MB_ERR_INVALID_CHARS};

    if bytes.is_empty() {
        return Some(String::new());
    }
    let len_i32 = i32::try_from(bytes.len()).ok()?;
    // SAFETY: `bytes` is a valid non-empty slice for the duration of both Win32 calls.
    let wide_len = unsafe {
        MultiByteToWideChar(
            CP_ACP,
            MB_ERR_INVALID_CHARS,
            bytes.as_ptr(),
            len_i32,
            std::ptr::null_mut(),
            0,
        )
    };
    if wide_len <= 0 {
        return None;
    }
    let mut wide = vec![0u16; wide_len as usize];
    let written = unsafe {
        MultiByteToWideChar(
            CP_ACP,
            MB_ERR_INVALID_CHARS,
            bytes.as_ptr(),
            len_i32,
            wide.as_mut_ptr(),
            wide_len,
        )
    };
    if written <= 0 {
        return None;
    }
    String::from_utf16(&wide[..written as usize]).ok()
}

/// Decode subprocess output bytes as UTF-8, falling back to the Windows active code page
/// (e.g. CP949) and finally lossy UTF-8 so non-UTF-8 bytes never abort pipe reading.
fn decode_subprocess_line(bytes: &[u8]) -> String {
    if let Ok(s) = std::str::from_utf8(bytes) {
        return s.to_owned();
    }
    #[cfg(windows)]
    if let Some(decoded) = decode_windows_acp(bytes) {
        return decoded;
    }
    String::from_utf8_lossy(bytes).into_owned()
}

fn truncate_chars(text: &str, max_chars: usize) -> String {
    text.chars().take(max_chars).collect()
}

fn parse_u64_flexible(val: Option<&Value>) -> Option<u64> {
    let v = val?;
    v.as_u64()
        .or_else(|| v.as_i64().filter(|&n| n >= 0).map(|n| n as u64))
        .or_else(|| v.as_f64().filter(|f| f.is_finite() && *f >= 0.0).map(|f| f.round() as u64))
}

/// Deduplicate raw format entries per height (keeping highest `tbr`), sorted descending,
/// and build UI-ready [`ResolutionOption`] labels matching the Python reference.
pub fn parse_resolutions(formats: &[VideoFormatInfo]) -> Vec<ResolutionOption> {
    let mut best_by_height: std::collections::HashMap<u32, &VideoFormatInfo> =
        std::collections::HashMap::new();

    for fmt in formats {
        let Some(height) = fmt.height.filter(|&h| h > 0) else {
            continue;
        };
        if matches!(fmt.vcodec.as_deref(), None | Some("none") | Some("")) {
            continue;
        }

        let replace = match best_by_height.get(&height) {
            None => true,
            Some(prev) => fmt.tbr.unwrap_or(0.0) > prev.tbr.unwrap_or(0.0),
        };
        if replace {
            best_by_height.insert(height, fmt);
        }
    }

    let mut entries: Vec<(u32, &VideoFormatInfo)> = best_by_height.into_iter().collect();
    entries.sort_by(|a, b| b.0.cmp(&a.0));

    entries
        .into_iter()
        .map(|(h, fmt)| {
            let tag = match h {
                7680 | 4320 => "8K".to_string(),
                3840 | 2160 => "4K".to_string(),
                1440 => "2K (1440P)".to_string(),
                1080 => "FHD (1080P)".to_string(),
                720 => "HD (720P)".to_string(),
                480 => "SD (480P)".to_string(),
                360 => "360P".to_string(),
                240 => "240P".to_string(),
                144 => "144P".to_string(),
                other => format!("{other}P"),
            };

            let fps_part = match fmt.fps {
                Some(fps) if fps > 30.0 => format!(" {fps:.0}fps"),
                _ => String::new(),
            };

            let vcodec_base = fmt
                .vcodec
                .as_deref()
                .unwrap_or("")
                .split('.')
                .next()
                .unwrap_or("");

            let label = format!("{tag} — {h}p{fps_part}  [{vcodec_base}]");

            ResolutionOption {
                label,
                height: Some(h),
                fps: fmt.fps,
                vcodec: fmt.vcodec.clone(),
                tbr: fmt.tbr,
            }
        })
        .collect()
}

async fn run_yt_dlp_stdout(
    yt_dlp: &Path,
    ffmpeg: Option<&Path>,
    deno: Option<&Path>,
    args: &[&str],
    cookie: CookieBrowser,
    url: &str,
    timeout_secs: u64,
    action_label: &str,
) -> Result<String, String> {
    let mut cmd = Command::new(yt_dlp);
    cmd.args(["--encoding", "utf-8"]);
    cmd.args(args);
    if let Some(browser) = cookie.yt_dlp_arg() {
        cmd.args(["--cookies-from-browser", browser]);
    }
    cmd.arg(url);
    cmd.stdout(Stdio::piped()).stderr(Stdio::piped());
    configure_subprocess(&mut cmd, Some(yt_dlp), ffmpeg, deno);

    let mut child = cmd
        .spawn()
        .map_err(|e| format!("Failed to spawn yt-dlp: {e}"))?;

    let mut stdout_pipe = child.stdout.take();
    let mut stderr_pipe = child.stderr.take();

    let stdout_task = tokio::spawn(async move {
        let mut buf = Vec::new();
        if let Some(ref mut out) = stdout_pipe {
            let _ = out.read_to_end(&mut buf).await;
        }
        buf
    });
    let stderr_task = tokio::spawn(async move {
        let mut buf = Vec::new();
        if let Some(ref mut err) = stderr_pipe {
            let _ = err.read_to_end(&mut buf).await;
        }
        buf
    });

    let wait_res = tokio::time::timeout(Duration::from_secs(timeout_secs), child.wait()).await;
    let status = match wait_res {
        Ok(Ok(status)) => status,
        Ok(Err(e)) => {
            kill_process_tree(&mut child).await;
            let _ = stdout_task.await;
            let _ = stderr_task.await;
            return Err(format!("Failed to wait for yt-dlp: {e}"));
        }
        Err(_) => {
            kill_process_tree(&mut child).await;
            let _ = stdout_task.await;
            let _ = stderr_task.await;
            return Err(format!("yt-dlp {action_label} timed out after {timeout_secs}s"));
        }
    };

    let stdout_bytes = stdout_task.await.unwrap_or_default();
    let stderr_bytes = stderr_task.await.unwrap_or_default();

    if !status.success() {
        let stderr = decode_subprocess_line(&stderr_bytes).trim().to_string();
        let msg = if stderr.is_empty() {
            format!("yt-dlp exited with status {status}")
        } else {
            stderr
        };
        return Err(msg);
    }

    Ok(decode_subprocess_line(&stdout_bytes))
}

/// Analyze a single video URL using `yt-dlp --dump-json --no-download --no-playlist` (60s timeout).
pub async fn analyze_url(
    yt_dlp: &Path,
    ffmpeg: Option<&Path>,
    deno: Option<&Path>,
    url: &str,
    cookie: CookieBrowser,
) -> Result<VideoInfo, String> {
    let stdout = run_yt_dlp_stdout(
        yt_dlp,
        ffmpeg,
        deno,
        &["--dump-json", "--no-download", "--no-playlist"],
        cookie,
        url,
        60,
        "analyze",
    )
    .await?;

    let trimmed = stdout.trim();
    let json: Value = serde_json::from_str(trimmed)
        .or_else(|first_err| {
            trimmed
                .lines()
                .rev()
                .find_map(|line| serde_json::from_str::<Value>(line.trim()).ok())
                .ok_or(first_err)
        })
        .map_err(|e| format!("Failed to parse yt-dlp JSON: {e}"))?;

    let id = json
        .get("id")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let title = json
        .get("title")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .unwrap_or("Unknown")
        .to_string();
    let channel = json
        .get("channel")
        .and_then(|v| v.as_str())
        .or_else(|| json.get("uploader").and_then(|v| v.as_str()))
        .unwrap_or("")
        .to_string();
    let duration_secs = parse_u64_flexible(json.get("duration"));
    let view_count = parse_u64_flexible(json.get("view_count"));
    let thumbnail_url = json
        .get("thumbnail")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .map(|s| s.to_string());

    let formats: Vec<VideoFormatInfo> = json
        .get("formats")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .map(|f| VideoFormatInfo {
                    height: parse_u64_flexible(f.get("height")).map(|h| h as u32),
                    fps: f.get("fps").and_then(|v| v.as_f64()),
                    vcodec: f
                        .get("vcodec")
                        .and_then(|v| v.as_str())
                        .map(|s| s.to_string()),
                    tbr: f.get("tbr").and_then(|v| v.as_f64()),
                })
                .collect()
        })
        .unwrap_or_default();

    let resolutions = parse_resolutions(&formats);

    Ok(VideoInfo {
        id,
        title,
        channel,
        duration_secs,
        view_count,
        thumbnail_url,
        formats,
        resolutions,
    })
}

/// Fetch a video thumbnail over HTTP (10s timeout), decode it, and resize with Lanczos3 to `192x108` RGBA.
pub async fn fetch_thumbnail_rgba(url: &str) -> Result<(u32, u32, Vec<u8>), String> {
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(10))
        .user_agent("Mozilla/5.0")
        .build()
        .map_err(|e| format!("Failed to build HTTP client: {e}"))?;

    let resp = client
        .get(url)
        .send()
        .await
        .map_err(|e| format!("Thumbnail request failed: {e}"))?
        .error_for_status()
        .map_err(|e| format!("Thumbnail HTTP error: {e}"))?;

    let bytes = resp
        .bytes()
        .await
        .map_err(|e| format!("Failed to read thumbnail bytes: {e}"))?;

    let rgba = tokio::task::spawn_blocking(move || -> Result<(u32, u32, Vec<u8>), String> {
        let img = image::load_from_memory(&bytes)
            .map_err(|e| format!("Failed to decode thumbnail: {e}"))?;
        let resized = img.resize_exact(192, 108, FilterType::Lanczos3);
        let rgba = resized.into_rgba8().into_raw();
        Ok((192, 108, rgba))
    })
    .await
    .map_err(|e| format!("Thumbnail decode task failed: {e}"))??;

    Ok(rgba)
}

/// Fetch playlist entries using `yt-dlp --flat-playlist --dump-json --no-download` (120s timeout).
pub async fn fetch_playlist(
    yt_dlp: &Path,
    ffmpeg: Option<&Path>,
    deno: Option<&Path>,
    url: &str,
    cookie: CookieBrowser,
) -> Result<Vec<PlaylistEntry>, String> {
    let stdout = run_yt_dlp_stdout(
        yt_dlp,
        ffmpeg,
        deno,
        &["--flat-playlist", "--dump-json", "--no-download"],
        cookie,
        url,
        120,
        "playlist fetch",
    )
    .await?;

    let mut entries = Vec::new();

    for line in stdout.lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let Ok(entry) = serde_json::from_str::<Value>(line) else {
            continue;
        };

        let id = entry
            .get("id")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        let title = entry
            .get("title")
            .and_then(|v| v.as_str())
            .filter(|s| !s.is_empty())
            .unwrap_or(&id)
            .to_string();
        let raw_url = entry
            .get("url")
            .and_then(|v| v.as_str())
            .or_else(|| entry.get("webpage_url").and_then(|v| v.as_str()))
            .unwrap_or("");

        let video_url = if !raw_url.is_empty() && !raw_url.starts_with("http") {
            format!("https://www.youtube.com/watch?v={raw_url}")
        } else if raw_url.is_empty() && !id.is_empty() {
            format!("https://www.youtube.com/watch?v={id}")
        } else {
            raw_url.to_string()
        };

        if video_url.is_empty() {
            continue;
        }

        let duration_secs = parse_u64_flexible(entry.get("duration"));
        entries.push(PlaylistEntry {
            id,
            url: video_url,
            title,
            duration_secs,
            checked: true,
        });
    }

    Ok(entries)
}

fn normalize_for_match(text: &str) -> String {
    RE_NON_WORD.replace_all(text, "").to_lowercase()
}

fn find_longest_match(
    a: &[char],
    alo: usize,
    ahi: usize,
    b: &[char],
    blo: usize,
    bhi: usize,
) -> (usize, usize, usize) {
    let mut best_i = alo;
    let mut best_j = blo;
    let mut best_size = 0usize;
    let b_len = bhi - blo;
    let mut prev = vec![0usize; b_len + 1];
    let mut curr = vec![0usize; b_len + 1];

    for (offset_i, &ca) in a[alo..ahi].iter().enumerate() {
        let i = alo + offset_i;
        curr.fill(0);
        for (bj, &cb) in b[blo..bhi].iter().enumerate() {
            if ca == cb {
                let k = prev[bj] + 1;
                curr[bj + 1] = k;
                if k > best_size {
                    best_size = k;
                    best_i = i + 1 - k;
                    best_j = blo + bj + 1 - k;
                }
            }
        }
        std::mem::swap(&mut prev, &mut curr);
    }

    (best_i, best_j, best_size)
}

fn sequence_matcher_ratio(a: &str, b: &str) -> f64 {
    let a_chars: Vec<char> = a.chars().collect();
    let b_chars: Vec<char> = b.chars().collect();
    let total = a_chars.len() + b_chars.len();
    if total == 0 {
        return 1.0;
    }

    let mut stack = vec![(0usize, a_chars.len(), 0usize, b_chars.len())];
    let mut matches = 0usize;

    while let Some((alo, ahi, blo, bhi)) = stack.pop() {
        if alo >= ahi || blo >= bhi {
            continue;
        }
        let (i, j, k) = find_longest_match(&a_chars, alo, ahi, &b_chars, blo, bhi);
        if k > 0 {
            matches += k;
            if alo < i && blo < j {
                stack.push((alo, i, blo, j));
            }
            if i + k < ahi && j + k < bhi {
                stack.push((i + k, ahi, j + k, bhi));
            }
        }
    }

    2.0 * (matches as f64) / (total as f64)
}

/// Compare playlist entry titles against existing files in `save_dir` using the 2-pass 1-to-1 matcher.
///
/// Returns `true` for missing (unmatched) entries and `false` for matched entries.
pub fn find_missing_playlist_indices(entries: &[PlaylistEntry], save_dir: &Path) -> Vec<bool> {
    let mut available_files: Vec<Option<String>> = if save_dir.exists() {
        match std::fs::read_dir(save_dir) {
            Ok(read_dir) => read_dir
                .filter_map(|res| res.ok())
                .map(|entry| {
                    let path = entry.path();
                    let stem = path
                        .file_stem()
                        .and_then(|s| s.to_str())
                        .unwrap_or_default();
                    Some(normalize_for_match(stem))
                })
                .collect(),
            Err(_) => Vec::new(),
        }
    } else {
        Vec::new()
    };

    let normalized_titles: Vec<String> = entries
        .iter()
        .map(|e| normalize_for_match(&e.title))
        .collect();
    let mut matched = vec![false; entries.len()];

    // Pass 1: High-confidence matches (substring with min_len >= 4 or exact, or ratio > 0.80)
    for (i, s_title) in normalized_titles.iter().enumerate() {
        let title_len = s_title.chars().count();
        if title_len < 2 {
            continue;
        }

        let mut best_idx: Option<usize> = None;
        for (j, slot) in available_files.iter().enumerate() {
            let Some(sf) = slot.as_deref() else {
                continue;
            };
            let sf_len = sf.chars().count();
            if sf_len < 2 {
                continue;
            }

            if s_title.contains(sf) || sf.contains(s_title.as_str()) {
                let min_len = title_len.min(sf_len);
                if min_len >= 4 || s_title == sf {
                    best_idx = Some(j);
                    break;
                }
            }

            if sequence_matcher_ratio(s_title, sf) > 0.80 {
                best_idx = Some(j);
                break;
            }
        }

        if let Some(idx) = best_idx {
            available_files[idx] = None;
            matched[i] = true;
        }
    }

    // Pass 2: Best fuzzy match for remaining entries (ratio > 0.50)
    for (i, s_title) in normalized_titles.iter().enumerate() {
        if matched[i] {
            continue;
        }
        if s_title.chars().count() < 2 {
            continue;
        }

        let mut best_idx: Option<usize> = None;
        let mut best_ratio = 0.0f64;

        for (j, slot) in available_files.iter().enumerate() {
            let Some(sf) = slot.as_deref() else {
                continue;
            };
            if sf.chars().count() < 2 {
                continue;
            }

            let ratio = sequence_matcher_ratio(s_title, sf);
            if ratio > best_ratio {
                best_ratio = ratio;
                best_idx = Some(j);
            }
        }

        if best_ratio > 0.50 {
            if let Some(idx) = best_idx {
                available_files[idx] = None;
                matched[i] = true;
            }
        }
    }

    matched.into_iter().map(|m| !m).collect()
}

/// Convert binary IEC units (`KiB`/`MiB`/`GiB`/`TiB`) to decimal units (`KB`/`MB`/`GB`/`TB`).
pub fn convert_units(text: &str) -> String {
    text.replace("MiB", "MB")
        .replace("GiB", "GB")
        .replace("KiB", "KB")
        .replace("TiB", "TB")
}

/// Parse a single `yt-dlp` progress/status line and update [`QueueItem`] state.
pub fn parse_progress_line(line: &str, item: &mut QueueItem, is_mp3: bool) {
    if RE_DEST.is_match(line) {
        item.download_pass = item.download_pass.saturating_add(1);
        if is_mp3 {
            item.stage = DownloadStage::Mp3Download;
        } else if item.download_pass == 1 {
            item.stage = DownloadStage::VideoDownload;
        } else if item.download_pass == 2 {
            item.stage = DownloadStage::AudioDownload;
        }
        item.stage_progress = 0.0;
        return;
    }

    if let Some(caps) = RE_PCT.captures(line) {
        if let Ok(pct) = caps[1].parse::<f64>() {
            let total = convert_units(&caps[2]);
            item.stage_progress = (pct / 100.0) as f32;
            item.total_size = total.clone();

            if let Some(size_caps) = RE_SIZE_SPLIT.captures(&total) {
                if let Ok(total_val) = size_caps[1].parse::<f64>() {
                    let unit = &size_caps[2];
                    let downloaded_val = total_val * (pct / 100.0);
                    item.downloaded_size = format!("{downloaded_val:.2}{unit}");
                } else {
                    item.downloaded_size.clear();
                }
            } else {
                item.downloaded_size.clear();
            }

            if item.stage.is_active() {
                let (start, end) = item.stage.weights();
                item.overall_progress = start + (end - start) * item.stage_progress;
            }
        }

        if let Some(speed_caps) = RE_SPEED.captures(line) {
            item.speed = convert_units(&speed_caps[1]);
        } else {
            item.speed.clear();
        }
        return;
    }

    if !is_mp3 && (line.contains("[Merger]") || line.contains("Merging")) {
        item.stage = DownloadStage::Merging;
        item.stage_progress = 0.5;
        item.overall_progress = 0.90;
        item.speed.clear();
        return;
    }

    if line.contains("has already been downloaded") {
        item.conflict_detected = true;
        item.download_pass = item.download_pass.saturating_add(1);
        if is_mp3 {
            item.stage = DownloadStage::Mp3Download;
            item.stage_progress = 1.0;
            item.overall_progress = 0.90;
        } else if item.download_pass <= 1 {
            item.stage = DownloadStage::VideoDownload;
            item.stage_progress = 1.0;
            item.overall_progress = 0.40;
        } else if item.download_pass == 2 {
            item.stage = DownloadStage::AudioDownload;
            item.stage_progress = 1.0;
            item.overall_progress = 0.80;
        }
        return;
    }

    if let Some(caps) = RE_EXTRACT_DEST.captures(line) {
        item.output_path = Some(PathBuf::from(caps[1].trim()));
    }

    if line.contains("[FixupM3u8]")
        || line.contains("[ExtractAudio]")
        || line.contains("[FFmpegMetadata]")
    {
        if is_mp3 {
            item.stage = DownloadStage::Mp3Download;
            item.stage_progress = 1.0;
            item.overall_progress = 0.95;
        } else {
            item.stage = DownloadStage::Merging;
            item.stage_progress = 0.7;
            item.overall_progress = 0.95;
        }
        item.speed.clear();
    }
}

fn build_yt_dlp_download_args(
    item: &QueueItem,
    options: &DownloadOptions,
    ffmpeg: Option<&Path>,
) -> Vec<String> {
    let is_mp3 = item.output_format.is_audio_only();
    let output_template = options
        .save_dir
        .join("%(title)s_%(uploader)s.%(ext)s")
        .to_string_lossy()
        .to_string();

    let mut args: Vec<String> = Vec::new();
    if is_mp3 {
        args.extend([
            "-x".to_string(),
            "--audio-format".to_string(),
            "mp3".to_string(),
            "--audio-quality".to_string(),
            "0".to_string(),
            "--embed-metadata".to_string(),
            "--write-thumbnail".to_string(),
            "--convert-thumbnails".to_string(),
            "png".to_string(),
            "--write-info-json".to_string(),
        ]);
    } else {
        let fmt_selector = match item.max_height {
            Some(h) if h > 0 => format!("bestvideo[height<={h}]+bestaudio/best[height<={h}]"),
            _ => "bestvideo+bestaudio/best".to_string(),
        };
        let ext = item.output_format.as_str();
        args.extend([
            "-f".to_string(),
            fmt_selector,
            "--merge-output-format".to_string(),
            ext.to_string(),
            "--recode-video".to_string(),
            ext.to_string(),
        ]);
    }

    if let Some(ffmpeg_path) = ffmpeg {
        if let Some(dir) = ffmpeg_path.parent() {
            if !dir.as_os_str().is_empty() {
                args.push("--ffmpeg-location".to_string());
                args.push(dir.to_string_lossy().to_string());
            }
        }
    }

    if let Some(browser) = options.cookie_browser.yt_dlp_arg() {
        args.push("--cookies-from-browser".to_string());
        args.push(browser.to_string());
    }

    args.extend([
        "-o".to_string(),
        output_template,
        "--encoding".to_string(),
        "utf-8".to_string(),
        "--newline".to_string(),
        "--no-playlist".to_string(),
        "--progress".to_string(),
        "--no-overwrites".to_string(),
        item.url.clone(),
    ]);

    args
}

fn force_square_crop(thumb_path: &Path) -> Result<bool, String> {
    let img = image::open(thumb_path).map_err(|e| format!("Failed to open thumbnail: {e}"))?;
    let w = img.width();
    let h = img.height();
    if w == 0 || h == 0 {
        return Ok(false);
    }

    let aspect = (w as f64) / (h as f64);
    if (0.9..=1.1).contains(&aspect) {
        return Ok(false);
    }

    let new_size = w.min(h);
    let left = (w - new_size) / 2;
    let top = (h - new_size) / 2;
    let cropped = img.crop_imm(left, top, new_size, new_size).to_rgb8();
    cropped
        .save(thumb_path)
        .map_err(|e| format!("Failed to save cropped thumbnail: {e}"))?;
    Ok(true)
}

/// Post-process an extracted MP3 file's thumbnail:
/// - Checks `<stem>.info.json` for official topic tracks (`uploader.ends_with(" - Topic")` or
///   `description.contains("Auto-generated by YouTube.")`).
/// - Center-crops `<stem>.png`/`.jpg`/`.webp` to 1:1 if official track and aspect ratio outside `[0.9, 1.1]`.
/// - Embeds the cover art into the MP3 via `ffmpeg` (30s timeout) and atomically replaces the MP3.
/// - Cleans up `.info.json` and thumbnail files.
pub async fn post_process_mp3_thumbnail(
    mp3_path: &Path,
    ffmpeg: Option<&Path>,
    deno: Option<&Path>,
    yt_dlp: Option<&Path>,
) {
    if !mp3_path.is_file() {
        return;
    }

    let thumb_path = [".png", ".jpg", ".webp"]
        .into_iter()
        .map(|ext| mp3_path.with_extension(&ext[1..]))
        .find(|p| p.is_file());

    let Some(thumb_path) = thumb_path else {
        return;
    };

    let info_json_path = mp3_path.with_extension("info.json");
    let mut is_official_audio = false;
    if info_json_path.is_file() {
        if let Ok(raw) = std::fs::read_to_string(&info_json_path) {
            if let Ok(info) = serde_json::from_str::<Value>(&raw) {
                let uploader = info.get("uploader").and_then(|v| v.as_str()).unwrap_or("");
                let description = info
                    .get("description")
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                if uploader.ends_with(" - Topic")
                    || description.contains("Auto-generated by YouTube.")
                {
                    is_official_audio = true;
                }
            }
        }
        let _ = std::fs::remove_file(&info_json_path);
    }

    if is_official_audio {
        let thumb_clone = thumb_path.clone();
        let _ = tokio::task::spawn_blocking(move || force_square_crop(&thumb_clone)).await;
    }

    if let Some(ffmpeg_exe) = ffmpeg {
        if thumb_path.is_file() {
            let temp_mp3 = PathBuf::from(format!("{}.tmp_thumb.mp3", mp3_path.display()));
            let mut cmd = Command::new(ffmpeg_exe);
            cmd.arg("-i")
                .arg(mp3_path)
                .arg("-i")
                .arg(&thumb_path)
                .args([
                    "-map",
                    "0:a",
                    "-map",
                    "1:0",
                    "-c",
                    "copy",
                    "-id3v2_version",
                    "3",
                    "-metadata:s:v",
                    "title=Album cover",
                    "-metadata:s:v",
                    "comment=Cover (front)",
                    "-disposition:v",
                    "attached_pic",
                    "-y",
                ])
                .arg(&temp_mp3)
                .stdout(Stdio::piped())
                .stderr(Stdio::piped());
            configure_subprocess(&mut cmd, yt_dlp, Some(ffmpeg_exe), deno);

            if let Ok(child) = cmd.spawn() {
                let res =
                    tokio::time::timeout(Duration::from_secs(30), child.wait_with_output()).await;
                if let Ok(Ok(out)) = res {
                    if out.status.success() && temp_mp3.is_file() {
                        let _ = std::fs::rename(&temp_mp3, mp3_path);
                    } else if temp_mp3.is_file() {
                        let _ = std::fs::remove_file(&temp_mp3);
                    }
                } else if temp_mp3.is_file() {
                    let _ = std::fs::remove_file(&temp_mp3);
                }
            }
        }
    }

    for ext in ["png", "webp", "jpg", "jpeg"] {
        let p = mp3_path.with_extension(ext);
        if p.is_file() {
            let _ = std::fs::remove_file(p);
        }
    }
}

async fn finish_cancelled_child(
    child: &mut tokio::process::Child,
    pid: Option<u32>,
    cancel: Option<&CancelControl>,
    stderr_handle: tokio::task::JoinHandle<String>,
    item: &mut QueueItem,
    on_update: Option<&(dyn Fn(&QueueItem) + Send + Sync)>,
) {
    kill_process_tree(child).await;
    if let Some(ctrl) = cancel {
        ctrl.unregister_pid(pid);
    }
    let _ = stderr_handle.await;
    item.stage = DownloadStage::Cancelled;
    item.speed.clear();
    if let Some(cb) = on_update {
        cb(item);
    }
}

/// Download a single [`QueueItem`] with optional cancellation control and progress callback.
pub async fn download_item(
    yt_dlp: &Path,
    ffmpeg: Option<&Path>,
    deno: Option<&Path>,
    item: &mut QueueItem,
    options: &DownloadOptions,
    cancel: Option<&CancelControl>,
    on_update: Option<&(dyn Fn(&QueueItem) + Send + Sync)>,
) -> Result<(), String> {
    if cancel.is_some_and(CancelControl::is_cancelled) {
        item.stage = DownloadStage::Cancelled;
        item.speed.clear();
        if let Some(cb) = on_update {
            cb(item);
        }
        return Ok(());
    }

    if let Err(e) = std::fs::create_dir_all(&options.save_dir) {
        item.stage = DownloadStage::Error;
        item.error_msg = format!("Failed to create save directory: {e}");
        if let Some(cb) = on_update {
            cb(item);
        }
        return Err(item.error_msg.clone());
    }

    let is_mp3 = item.output_format.is_audio_only();
    item.download_pass = 0;
    item.stage = if is_mp3 {
        DownloadStage::Mp3Download
    } else {
        DownloadStage::VideoDownload
    };
    item.stage_progress = 0.0;
    item.overall_progress = 0.0;
    item.speed.clear();
    item.downloaded_size.clear();
    item.total_size.clear();
    item.error_msg.clear();
    item.conflict_detected = false;
    item.output_path = None;

    if let Some(cb) = on_update {
        cb(item);
    }

    let args = build_yt_dlp_download_args(item, options, ffmpeg);
    let mut cmd = Command::new(yt_dlp);
    cmd.args(&args)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    configure_subprocess(&mut cmd, Some(yt_dlp), ffmpeg, deno);

    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => {
            item.stage = DownloadStage::Error;
            item.error_msg = format!("Failed to spawn yt-dlp: {e}");
            if let Some(cb) = on_update {
                cb(item);
            }
            return Err(item.error_msg.clone());
        }
    };

    let pid = child.id();
    if let Some(ctrl) = cancel {
        ctrl.register_pid(pid);
    }

    let stdout = child.stdout.take();
    let stderr = child.stderr.take();

    let stderr_handle = tokio::spawn(async move {
        let mut buf = Vec::new();
        if let Some(mut err) = stderr {
            let _ = err.read_to_end(&mut buf).await;
        }
        decode_subprocess_line(&buf)
    });

    let mut was_cancelled = false;
    if let Some(out) = stdout {
        // Read raw bytes instead of UTF-8 strict `lines()` so Windows ACP/CP949
        // output never triggers InvalidData and prematurely closes the stdout pipe.
        let mut reader = BufReader::new(out);
        let mut raw_buf = Vec::new();
        loop {
            raw_buf.clear();
            let read_res = if let Some(ctrl) = cancel {
                tokio::select! {
                    biased;
                    _ = ctrl.cancelled() => {
                        was_cancelled = true;
                        break;
                    }
                    res = reader.read_until(b'\n', &mut raw_buf) => res,
                }
            } else {
                reader.read_until(b'\n', &mut raw_buf).await
            };

            match read_res {
                Ok(0) => break,
                Ok(_) => {
                    for chunk in raw_buf.split(|&b| b == b'\r' || b == b'\n') {
                        if chunk.is_empty() {
                            continue;
                        }
                        let decoded = decode_subprocess_line(chunk);
                        let line = decoded.trim();
                        if line.is_empty() {
                            continue;
                        }
                        if line.contains("has already been downloaded") {
                            item.conflict_detected = true;
                        }
                        parse_progress_line(line, item, is_mp3);
                        if let Some(cb) = on_update {
                            cb(item);
                        }
                    }
                }
                Err(_) => break,
            }
        }
    }

    if was_cancelled || cancel.is_some_and(CancelControl::is_cancelled) {
        finish_cancelled_child(&mut child, pid, cancel, stderr_handle, item, on_update).await;
        return Ok(());
    }

    let status = if let Some(ctrl) = cancel {
        tokio::select! {
            biased;
            _ = ctrl.cancelled() => {
                finish_cancelled_child(&mut child, pid, cancel, stderr_handle, item, on_update).await;
                return Ok(());
            }
            res = child.wait() => res,
        }
    } else {
        child.wait().await
    };

    if let Some(ctrl) = cancel {
        ctrl.unregister_pid(pid);
    }

    let stderr_output = stderr_handle.await.unwrap_or_default();

    match status {
        Ok(exit) if exit.success() => {
            if is_mp3 {
                if let Some(mp3_path) = item.output_path.clone() {
                    post_process_mp3_thumbnail(&mp3_path, ffmpeg, deno, Some(yt_dlp)).await;
                }
            }
            item.stage = DownloadStage::Done;
            item.stage_progress = 1.0;
            item.overall_progress = 1.0;
            item.speed.clear();
            if let Some(cb) = on_update {
                cb(item);
            }
            Ok(())
        }
        Ok(exit) => {
            let trimmed_err = stderr_output.trim();
            let detail = if trimmed_err.is_empty() {
                format!("exit code {}", exit)
            } else {
                truncate_chars(trimmed_err, 200)
            };
            item.stage = DownloadStage::Error;
            item.error_msg = format!("yt-dlp error: {detail}");
            item.speed.clear();
            if let Some(cb) = on_update {
                cb(item);
            }
            Err(item.error_msg.clone())
        }
        Err(e) => {
            item.stage = DownloadStage::Error;
            item.error_msg = format!("yt-dlp wait failed: {e}");
            item.speed.clear();
            if let Some(cb) = on_update {
                cb(item);
            }
            Err(item.error_msg.clone())
        }
    }
}

/// Write `download_log_YYYYMMDD_HHMMSS.txt` in `save_dir` summarizing the completed queue.
pub fn write_download_log(save_dir: &Path, items: &[QueueItem]) -> Result<PathBuf, String> {
    std::fs::create_dir_all(save_dir)
        .map_err(|e| format!("Failed to create log directory: {e}"))?;

    let now = Local::now();
    let filename = format!("download_log_{}.txt", now.format("%Y%m%d_%H%M%S"));
    let log_path = save_dir.join(filename);

    let done_count = items
        .iter()
        .filter(|q| q.stage == DownloadStage::Done)
        .count();
    let err_count = items
        .iter()
        .filter(|q| q.stage == DownloadStage::Error)
        .count();
    let cancel_count = items
        .iter()
        .filter(|q| q.stage == DownloadStage::Cancelled)
        .count();

    let mut content = String::new();
    content.push_str("=== YouTube Downloader Log ===\n");
    content.push_str(&format!("Date: {}\n", now.format("%Y-%m-%d %H:%M:%S")));
    content.push_str(&format!("Total Items: {}\n", items.len()));
    content.push_str(&format!("Success: {done_count}\n"));
    content.push_str(&format!("Errors: {err_count}\n"));
    content.push_str(&format!("Cancelled: {cancel_count}\n"));
    content.push_str("==============================\n\n");

    content.push_str("[Error Items]\n");
    let mut has_error = false;
    for (idx, item) in items.iter().enumerate() {
        if item.stage == DownloadStage::Error {
            has_error = true;
            content.push_str(&format!("- {}. {}\n", idx + 1, item.title));
            content.push_str(&format!("  URL: {}\n", item.url));
            content.push_str(&format!("  Reason: {}\n\n", item.error_msg));
        }
    }
    if !has_error {
        content.push_str("None\n\n");
    }

    content.push_str("[Cancelled Items]\n");
    let mut has_cancel = false;
    for (idx, item) in items.iter().enumerate() {
        if item.stage == DownloadStage::Cancelled {
            has_cancel = true;
            content.push_str(&format!(
                "- {}. {} (URL: {})\n",
                idx + 1,
                item.title,
                item.url
            ));
        }
    }
    if !has_cancel {
        content.push_str("None\n\n");
    }

    content.push_str("[Success Items]\n");
    let mut has_success = false;
    for (idx, item) in items.iter().enumerate() {
        if item.stage == DownloadStage::Done {
            has_success = true;
            content.push_str(&format!("- {}. {}\n", idx + 1, item.title));
        }
    }
    if !has_success {
        content.push_str("None\n\n");
    }

    std::fs::write(&log_path, content)
        .map_err(|e| format!("Failed to write log file: {e}"))?;

    Ok(log_path)
}

/// Process all [`DownloadStage::Waiting`] items concurrently (bounded by `options.parallel_workers`),
/// emitting updates via `on_update` and writing `download_log_YYYYMMDD_HHMMSS.txt` on completion.
pub async fn run_queue_downloads_with_log(
    yt_dlp: PathBuf,
    ffmpeg: Option<PathBuf>,
    deno: Option<PathBuf>,
    mut items: Vec<QueueItem>,
    options: DownloadOptions,
    cancel: Arc<CancelControl>,
    on_update: impl Fn(QueueItem) + Send + Sync + 'static,
) -> (Vec<QueueItem>, Option<PathBuf>) {
    let workers = options.parallel_workers.max(1);
    let semaphore = Arc::new(Semaphore::new(workers));
    let on_update = Arc::new(on_update);
    let options = Arc::new(options);

    let mut join_set: JoinSet<(usize, QueueItem)> = JoinSet::new();

    for (idx, item) in items.iter().enumerate() {
        if item.stage != DownloadStage::Waiting {
            continue;
        }

        let mut item = item.clone();
        let sem = Arc::clone(&semaphore);
        let cancel = Arc::clone(&cancel);
        let on_update = Arc::clone(&on_update);
        let options = Arc::clone(&options);
        let yt_dlp = yt_dlp.clone();
        let ffmpeg = ffmpeg.clone();
        let deno = deno.clone();

        join_set.spawn(async move {
            let permit = tokio::select! {
                biased;
                _ = cancel.cancelled() => {
                    item.stage = DownloadStage::Cancelled;
                    item.speed.clear();
                    on_update(item.clone());
                    return (idx, item);
                }
                res = sem.acquire_owned() => res,
            };

            let Ok(_permit) = permit else {
                item.stage = DownloadStage::Cancelled;
                item.speed.clear();
                on_update(item.clone());
                return (idx, item);
            };

            if cancel.is_cancelled() {
                item.stage = DownloadStage::Cancelled;
                item.speed.clear();
                on_update(item.clone());
                return (idx, item);
            }

            let cb = |updated: &QueueItem| on_update(updated.clone());
            let _ = download_item(
                &yt_dlp,
                ffmpeg.as_deref(),
                deno.as_deref(),
                &mut item,
                &options,
                Some(cancel.as_ref()),
                Some(&cb),
            )
            .await;

            (idx, item)
        });
    }

    while let Some(res) = join_set.join_next().await {
        if let Ok((idx, updated)) = res {
            if let Some(slot) = items.get_mut(idx) {
                *slot = updated;
            }
        }
    }

    let log_path = if !items.is_empty() {
        write_download_log(&options.save_dir, &items).ok()
    } else {
        None
    };

    (items, log_path)
}

/// Process all [`DownloadStage::Waiting`] items concurrently (bounded by `options.parallel_workers`),
/// emitting updates via `on_update` and writing `download_log_YYYYMMDD_HHMMSS.txt` on completion.
#[allow(dead_code)]
pub async fn run_queue_downloads(
    yt_dlp: PathBuf,
    ffmpeg: Option<PathBuf>,
    deno: Option<PathBuf>,
    items: Vec<QueueItem>,
    options: DownloadOptions,
    cancel: Arc<CancelControl>,
    on_update: impl Fn(QueueItem) + Send + Sync + 'static,
) -> Vec<QueueItem> {
    let (updated, _) =
        run_queue_downloads_with_log(yt_dlp, ffmpeg, deno, items, options, cancel, on_update)
            .await;
    updated
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let unique = format!(
            "yt_dl_rs_test_{}_{}_{}",
            name,
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        );
        let dir = std::env::temp_dir().join(unique);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn test_convert_units() {
        assert_eq!(convert_units("12.34MiB"), "12.34MB");
        assert_eq!(convert_units("1.50GiB"), "1.50GB");
        assert_eq!(convert_units("512KiB/s"), "512KB/s");
        assert_eq!(convert_units("2.0TiB"), "2.0TB");
        assert_eq!(convert_units("10.00MB at 2.50MB/s"), "10.00MB at 2.50MB/s");
    }

    #[test]
    fn test_parse_progress_line_video_flow() {
        let mut item = QueueItem::new(1, "https://example.com", "Test Video");

        parse_progress_line("[download] Destination: video.f137.mp4", &mut item, false);
        assert_eq!(item.download_pass, 1);
        assert_eq!(item.stage, DownloadStage::VideoDownload);
        assert_eq!(item.stage_progress, 0.0);

        parse_progress_line(
            "[download]  50.0% of ~ 100.00MiB at  10.00MiB/s ETA 00:05",
            &mut item,
            false,
        );
        assert_eq!(item.stage, DownloadStage::VideoDownload);
        assert!((item.stage_progress - 0.5).abs() < 1e-4);
        assert!((item.overall_progress - 0.20).abs() < 1e-4);
        assert_eq!(item.total_size, "100.00MB");
        assert_eq!(item.downloaded_size, "50.00MB");
        assert_eq!(item.speed, "10.00MB/s");

        parse_progress_line("[download] Destination: audio.f251.webm", &mut item, false);
        assert_eq!(item.download_pass, 2);
        assert_eq!(item.stage, DownloadStage::AudioDownload);
        assert_eq!(item.stage_progress, 0.0);

        parse_progress_line(
            "[download]  25.0% of 20.00KiB at 5.00KiB/s",
            &mut item,
            false,
        );
        assert!((item.stage_progress - 0.25).abs() < 1e-4);
        assert!((item.overall_progress - 0.50).abs() < 1e-4);
        assert_eq!(item.downloaded_size, "5.00KB");
        assert_eq!(item.total_size, "20.00KB");
        assert_eq!(item.speed, "5.00KB/s");

        parse_progress_line("[Merger] Merging formats into \"out.mp4\"", &mut item, false);
        assert_eq!(item.stage, DownloadStage::Merging);
        assert!((item.stage_progress - 0.5).abs() < 1e-4);
        assert!((item.overall_progress - 0.90).abs() < 1e-4);
        assert!(item.speed.is_empty());

        parse_progress_line("[FFmpegMetadata] Adding metadata to 'out.mp4'", &mut item, false);
        assert_eq!(item.stage, DownloadStage::Merging);
        assert!((item.stage_progress - 0.7).abs() < 1e-4);
        assert!((item.overall_progress - 0.95).abs() < 1e-4);
    }

    #[test]
    fn test_parse_progress_line_mp3_and_already_downloaded() {
        let mut item = QueueItem::new(2, "https://example.com", "Test Audio");

        parse_progress_line("[download] Destination: song.webm", &mut item, true);
        assert_eq!(item.stage, DownloadStage::Mp3Download);
        assert_eq!(item.download_pass, 1);

        parse_progress_line("[download] 100.0% of 10.00MiB at 5.00MiB/s", &mut item, true);
        assert!((item.stage_progress - 1.0).abs() < 1e-4);
        assert!((item.overall_progress - 0.90).abs() < 1e-4);

        parse_progress_line(
            "[ExtractAudio] Destination: D:\\Downloads\\Song_Artist.mp3",
            &mut item,
            true,
        );
        assert_eq!(
            item.output_path.as_deref(),
            Some(Path::new("D:\\Downloads\\Song_Artist.mp3"))
        );
        assert_eq!(item.stage, DownloadStage::Mp3Download);
        assert!((item.overall_progress - 0.95).abs() < 1e-4);

        let mut dup_item = QueueItem::new(3, "https://example.com", "Existing");
        parse_progress_line("[download] song.mp4 has already been downloaded", &mut dup_item, false);
        assert!(dup_item.conflict_detected);
        assert_eq!(dup_item.stage, DownloadStage::VideoDownload);
        assert!((dup_item.overall_progress - 0.40).abs() < 1e-4);

        parse_progress_line("[download] audio.m4a has already been downloaded", &mut dup_item, false);
        assert_eq!(dup_item.stage, DownloadStage::AudioDownload);
        assert!((dup_item.overall_progress - 0.80).abs() < 1e-4);
    }

    #[test]
    fn test_parse_resolutions() {
        let formats = vec![
            VideoFormatInfo {
                height: None,
                fps: Some(48.0),
                vcodec: Some("none".to_string()),
                tbr: Some(128.0),
            },
            VideoFormatInfo {
                height: Some(1080),
                fps: Some(30.0),
                vcodec: Some("none".to_string()),
                tbr: Some(9999.0),
            },
            VideoFormatInfo {
                height: Some(1080),
                fps: Some(30.0),
                vcodec: Some("avc1.640028".to_string()),
                tbr: Some(2500.0),
            },
            VideoFormatInfo {
                height: Some(1080),
                fps: Some(60.0),
                vcodec: Some("vp9.0".to_string()),
                tbr: Some(4200.0),
            },
            VideoFormatInfo {
                height: Some(2160),
                fps: Some(60.0),
                vcodec: Some("av01.0.12M.08".to_string()),
                tbr: Some(15000.0),
            },
            VideoFormatInfo {
                height: Some(1440),
                fps: Some(24.0),
                vcodec: Some("vp9".to_string()),
                tbr: Some(8000.0),
            },
            VideoFormatInfo {
                height: Some(900),
                fps: Some(30.0),
                vcodec: Some("avc1.4d401f".to_string()),
                tbr: Some(1500.0),
            },
        ];

        let parsed = parse_resolutions(&formats);
        assert_eq!(parsed.len(), 4);
        assert_eq!(parsed[0].height, Some(2160));
        assert_eq!(parsed[0].label, "4K — 2160p 60fps  [av01]");
        assert_eq!(parsed[1].height, Some(1440));
        assert_eq!(parsed[1].label, "2K (1440P) — 1440p  [vp9]");
        assert_eq!(parsed[2].height, Some(1080));
        assert_eq!(parsed[2].label, "FHD (1080P) — 1080p 60fps  [vp9]");
        assert_eq!(parsed[3].height, Some(900));
        assert_eq!(parsed[3].label, "900P — 900p  [avc1]");
    }

    #[test]
    fn test_find_missing_playlist_indices() {
        let dir = temp_dir("playlist_match");
        std::fs::write(dir.join("Official MV — Cool Song! [4K].mp4"), b"x").unwrap();
        std::fs::write(dir.join("아이유(IU) - 밤편지 (Through the Night).mp3"), b"x").unwrap();
        std::fs::write(dir.join("Rust Async Deep Dive Part 1.mkv"), b"x").unwrap();

        let entries = vec![
            PlaylistEntry {
                id: "1".into(),
                url: "https://www.youtube.com/watch?v=1".into(),
                title: "Cool Song!".into(), // Pass 1 substring (>=4 chars)
                duration_secs: None,
                checked: true,
            },
            PlaylistEntry {
                id: "2".into(),
                url: "https://www.youtube.com/watch?v=2".into(),
                title: "아이유(IU) - 밤편지 (Through the Night) Official".into(), // Pass 1 ratio > 0.80
                duration_secs: None,
                checked: true,
            },
            PlaylistEntry {
                id: "3".into(),
                url: "https://www.youtube.com/watch?v=3".into(),
                title: "Rust Async Deep Dive Episode 01".into(), // Pass 2 fuzzy > 0.50
                duration_secs: None,
                checked: true,
            },
            PlaylistEntry {
                id: "4".into(),
                url: "https://www.youtube.com/watch?v=4".into(),
                title: "Rust Async Deep Dive Part 1".into(), // File already consumed by #1/#3 check -> wait, #3 consumed it, so #4 should be missing!
                duration_secs: None,
                checked: true,
            },
            PlaylistEntry {
                id: "5".into(),
                url: "https://www.youtube.com/watch?v=5".into(),
                title: "Completely Unrelated Brand New Video".into(),
                duration_secs: None,
                checked: true,
            },
        ];

        // Note: entry #4 ("Rust Async Deep Dive Part 1") is matched in Pass 1 BEFORE entry #3 is checked in Pass 2!
        // So #4 consumes "Rust Async Deep Dive Part 1.mkv" in Pass 1, leaving #3 unmatched in Pass 2.
        let missing = find_missing_playlist_indices(&entries, &dir);
        assert_eq!(missing, vec![false, false, true, false, true]);

        // Also test Pass 2 matching directly when no Pass 1 match consumes the file
        let entries_pass2 = vec![PlaylistEntry {
            id: "3".into(),
            url: "https://www.youtube.com/watch?v=3".into(),
            title: "Rust Async Deep Dive Episode 01".into(),
            duration_secs: None,
            checked: true,
        }];
        let missing_pass2 = find_missing_playlist_indices(&entries_pass2, &dir);
        assert_eq!(missing_pass2, vec![false]);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_find_missing_playlist_indices_nonexistent_dir() {
        let dir = PathBuf::from("Z:\\nonexistent_youtube_downloader_rs_test_dir_12345");
        let entries = vec![PlaylistEntry {
            id: "1".into(),
            url: "https://www.youtube.com/watch?v=1".into(),
            title: "Anything".into(),
            duration_secs: None,
            checked: true,
        }];
        assert_eq!(find_missing_playlist_indices(&entries, &dir), vec![true]);
    }

    #[test]
    fn test_write_download_log() {
        let dir = temp_dir("log_test");
        let mut done_item = QueueItem::new(1, "https://youtu.be/1", "Done Track");
        done_item.stage = DownloadStage::Done;

        let mut err_item = QueueItem::new(2, "https://youtu.be/2", "Err Track");
        err_item.stage = DownloadStage::Error;
        err_item.error_msg = "HTTP 403".into();

        let mut cancel_item = QueueItem::new(3, "https://youtu.be/3", "Cancel Track");
        cancel_item.stage = DownloadStage::Cancelled;

        let log_path = write_download_log(&dir, &[done_item, err_item, cancel_item]).unwrap();
        assert!(log_path.is_file());
        let text = std::fs::read_to_string(&log_path).unwrap();
        assert!(text.contains("Total Items: 3"));
        assert!(text.contains("Success: 1"));
        assert!(text.contains("Errors: 1"));
        assert!(text.contains("Cancelled: 1"));
        assert!(text.contains("Err Track"));
        assert!(text.contains("HTTP 403"));
        assert!(text.contains("Cancel Track"));
        assert!(text.contains("Done Track"));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_build_yt_dlp_download_args_video_and_mp3() {
        let save_dir = PathBuf::from("D:\\Downloads");
        let ffmpeg = PathBuf::from("D:\\bin\\ffmpeg.exe");

        let video_item = QueueItem::with_options(
            1,
            "https://youtu.be/abc",
            "Video",
            crate::types::OutputFormat::Mp4,
            Some(1440),
            "2K (1440P)",
        );
        let video_opts = DownloadOptions {
            output_format: crate::types::OutputFormat::Mp4,
            max_height: Some(1440),
            save_dir: save_dir.clone(),
            cookie_browser: CookieBrowser::Chrome,
            parallel_workers: 4,
        };
        let v_args = build_yt_dlp_download_args(&video_item, &video_opts, Some(&ffmpeg));
        assert!(v_args.windows(2).any(|w| w == ["-f", "bestvideo[height<=1440]+bestaudio/best[height<=1440]"]));
        assert!(v_args.windows(2).any(|w| w == ["--merge-output-format", "mp4"]));
        assert!(v_args.windows(2).any(|w| w == ["--recode-video", "mp4"]));
        assert!(v_args.windows(2).any(|w| w == ["--ffmpeg-location", "D:\\bin"]));
        assert!(v_args.windows(2).any(|w| w == ["--cookies-from-browser", "chrome"]));
        assert!(v_args.windows(2).any(|w| w == ["--encoding", "utf-8"]));
        assert!(v_args.contains(&"--no-overwrites".to_string()));
        assert_eq!(v_args.last().map(String::as_str), Some("https://youtu.be/abc"));

        let mp3_item = QueueItem::with_options(
            2,
            "https://youtu.be/xyz",
            "Audio",
            crate::types::OutputFormat::Mp3,
            None,
            "",
        );
        let mp3_opts = DownloadOptions {
            output_format: crate::types::OutputFormat::Mp3,
            max_height: None,
            save_dir,
            cookie_browser: CookieBrowser::None,
            parallel_workers: 2,
        };
        let a_args = build_yt_dlp_download_args(&mp3_item, &mp3_opts, None);
        assert!(a_args.contains(&"-x".to_string()));
        assert!(a_args.windows(2).any(|w| w == ["--audio-format", "mp3"]));
        assert!(a_args.windows(2).any(|w| w == ["--convert-thumbnails", "png"]));
        assert!(a_args.windows(2).any(|w| w == ["--encoding", "utf-8"]));
        assert!(a_args.contains(&"--write-info-json".to_string()));
        assert!(!a_args.contains(&"--cookies-from-browser".to_string()));
    }

    #[test]
    fn test_mixed_queue_items_build_distinct_args() {
        let shared_options = DownloadOptions {
            output_format: crate::types::OutputFormat::Mkv,
            max_height: Some(360),
            save_dir: PathBuf::from("D:\\Downloads"),
            cookie_browser: CookieBrowser::None,
            parallel_workers: 4,
        };

        let mut item_mp4 = QueueItem::with_options(
            1,
            "https://youtu.be/video1080",
            "Video 1080p",
            crate::types::OutputFormat::Mp4,
            Some(1080),
            "FHD (1080P)",
        );
        let item_mp3 = QueueItem::with_options(
            2,
            "https://youtu.be/audio_only",
            "Audio MP3",
            crate::types::OutputFormat::Mp3,
            None,
            "",
        );

        let args_1 = build_yt_dlp_download_args(&item_mp4, &shared_options, None);
        assert!(args_1
            .windows(2)
            .any(|w| w == ["-f", "bestvideo[height<=1080]+bestaudio/best[height<=1080]"]));
        assert!(args_1
            .windows(2)
            .any(|w| w == ["--merge-output-format", "mp4"]));
        assert!(args_1
            .windows(2)
            .any(|w| w == ["--recode-video", "mp4"]));
        assert!(!args_1.contains(&"-x".to_string()));

        let args_2 = build_yt_dlp_download_args(&item_mp3, &shared_options, None);
        assert!(args_2.contains(&"-x".to_string()));
        assert!(args_2.windows(2).any(|w| w == ["--audio-format", "mp3"]));
        assert!(!args_2.contains(&"-f".to_string()));
        assert!(!args_2.contains(&"--recode-video".to_string()));

        item_mp4.stage = DownloadStage::Error;
        item_mp4.reset_for_retry();
        assert_eq!(item_mp4.output_format, crate::types::OutputFormat::Mp4);
        assert_eq!(item_mp4.max_height, Some(1080));
        assert_eq!(item_mp4.resolution_label, "FHD (1080P)");
    }

    #[test]
    fn test_decode_subprocess_line_handles_utf8_and_non_utf8() {
        let utf8 = "[download] Destination: [MV] TAK - ‘PPPP’ feat. 初音ミク.mp4";
        assert_eq!(decode_subprocess_line(utf8.as_bytes()), utf8);

        // Simulated non-UTF-8 bytes (e.g. Windows CP949 `‘` = 0xA1 0xAE) must decode cleanly.
        let non_utf8 = b"[download] Destination: \xA1\xAETAK\xA1\xAF.mp4";
        let decoded = decode_subprocess_line(non_utf8);
        assert!(decoded.starts_with("[download] Destination: "));
        assert!(decoded.contains("TAK"));
    }

    #[test]
    fn test_build_subprocess_env_path_and_cancel_control() {
        let yt = PathBuf::from("D:\\tools\\yt\\yt-dlp.exe");
        let ff = PathBuf::from("D:\\tools\\ff\\ffmpeg.exe");
        let dn = PathBuf::from("D:\\tools\\deno\\deno.exe");
        let path_os = build_subprocess_env_path(Some(&yt), Some(&ff), Some(&dn));
        let dirs: Vec<PathBuf> = std::env::split_paths(&path_os).collect();
        assert_eq!(dirs[0], PathBuf::from("D:\\tools\\deno"));
        assert_eq!(dirs[1], PathBuf::from("D:\\tools\\ff"));
        assert_eq!(dirs[2], PathBuf::from("D:\\tools\\yt"));

        let cancel = CancelControl::new();
        assert!(!cancel.is_cancelled());
        assert_eq!(cancel.active_pid_count(), 0);
        cancel.register_pid(Some(999_999_991));
        assert_eq!(cancel.active_pid_count(), 1);
        cancel.unregister_pid(Some(999_999_991));
        assert_eq!(cancel.active_pid_count(), 0);
        cancel.cancel();
        assert!(cancel.is_cancelled());
        cancel.reset();
        assert!(!cancel.is_cancelled());
    }
}
