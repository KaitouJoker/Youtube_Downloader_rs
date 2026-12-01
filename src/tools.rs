use crate::config::AppConfig;
use crate::ffmpeg_embed;
use crate::types::ToolStatus;
use serde::{Deserialize, Serialize};
use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};
use std::ffi::{OsStr, OsString};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;
use tokio::io::AsyncWriteExt;
use tokio::sync::Mutex;

pub const CREATE_NO_WINDOW: u32 = 0x0800_0000;

const GITHUB_USER_AGENT: &str = "YoutubeDownloaderRs";
const YT_DLP_LATEST_API: &str = "https://api.github.com/repos/yt-dlp/yt-dlp/releases/latest";
const YT_DLP_RELEASES_API: &str = "https://api.github.com/repos/yt-dlp/yt-dlp/releases";
const DENO_WINDOWS_ZIP_URL: &str =
    "https://github.com/denoland/deno/releases/latest/download/deno-x86_64-pc-windows-msvc.zip";
const MIN_EXE_SIZE_BYTES: u64 = 1_000_000;

static YT_DLP_INSTALL_LOCK: Mutex<()> = Mutex::const_new(());
static DENO_INSTALL_LOCK: Mutex<()> = Mutex::const_new(());

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct YtDlpRelease {
    pub tag: String,
    pub published_at: String,
    pub download_url: String,
    pub is_installed: bool,
    pub is_active: bool,
}

#[derive(Debug, Deserialize)]
struct GitHubRelease {
    tag_name: String,
    #[serde(default)]
    published_at: Option<String>,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    assets: Vec<GitHubAsset>,
}

#[derive(Debug, Deserialize)]
struct GitHubAsset {
    name: String,
    browser_download_url: String,
}

#[cfg(windows)]
pub fn apply_no_window_std(cmd: &mut std::process::Command) {
    use std::os::windows::process::CommandExt;
    cmd.creation_flags(CREATE_NO_WINDOW);
}

#[cfg(not(windows))]
pub fn apply_no_window_std(_cmd: &mut std::process::Command) {}

#[cfg(windows)]
pub fn apply_no_window_tokio(cmd: &mut tokio::process::Command) {
    cmd.creation_flags(CREATE_NO_WINDOW);
}

#[cfg(not(windows))]
pub fn apply_no_window_tokio(_cmd: &mut tokio::process::Command) {}

fn is_safe_tag(tag: &str) -> bool {
    !tag.is_empty()
        && tag != "."
        && tag != ".."
        && !tag.contains('/')
        && !tag.contains('\\')
        && !tag.contains('\0')
        && !tag.contains("..")
}

fn is_valid_managed_exe(path: &Path) -> bool {
    let Ok(meta) = std::fs::metadata(path) else {
        return false;
    };
    meta.is_file() && meta.len() > MIN_EXE_SIZE_BYTES
}

/// Returns `%LOCALAPPDATA%\youtube_downloader_rs\tools\yt-dlp`.
pub fn yt_dlp_root_dir() -> Result<PathBuf, String> {
    let base = AppConfig::app_data_dir()
        .ok_or_else(|| "Unable to resolve local app data directory".to_string())?;
    Ok(base.join("tools").join("yt-dlp"))
}

/// Returns the managed `yt-dlp.exe` path for a given release tag.
pub fn yt_dlp_exe_for_tag(tag: &str) -> Result<PathBuf, String> {
    if !is_safe_tag(tag) {
        return Err(format!("Invalid yt-dlp version tag: {tag}"));
    }
    Ok(yt_dlp_root_dir()?.join(tag).join("yt-dlp.exe"))
}

#[derive(Debug, PartialEq, Eq)]
enum VersionPart<'a> {
    Num(u64),
    Text(&'a str),
}

fn parse_version_parts(tag: &str) -> Vec<VersionPart<'_>> {
    let trimmed = tag.trim().trim_start_matches(['v', 'V']);
    trimmed
        .split(['.', '-', '_'])
        .filter(|s| !s.is_empty())
        .map(|seg| match seg.parse::<u64>() {
            Ok(n) => VersionPart::Num(n),
            Err(_) => VersionPart::Text(seg),
        })
        .collect()
}

/// Compares two version tags in ascending order (numeric segment aware).
pub fn compare_version_tags(a: &str, b: &str) -> Ordering {
    let pa = parse_version_parts(a);
    let pb = parse_version_parts(b);
    for (sa, sb) in pa.iter().zip(pb.iter()) {
        let ord = match (sa, sb) {
            (VersionPart::Num(na), VersionPart::Num(nb)) => na.cmp(nb),
            (VersionPart::Text(ta), VersionPart::Text(tb)) => ta.cmp(tb),
            (VersionPart::Num(_), VersionPart::Text(_)) => Ordering::Greater,
            (VersionPart::Text(_), VersionPart::Num(_)) => Ordering::Less,
        };
        if ord != Ordering::Equal {
            return ord;
        }
    }
    pa.len().cmp(&pb.len()).then_with(|| a.cmp(b))
}

fn list_installed_yt_dlp_versions_in(root: &Path) -> Vec<String> {
    let Ok(entries) = std::fs::read_dir(root) else {
        return Vec::new();
    };
    let mut versions = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        let Some(tag) = entry.file_name().to_str().map(str::to_string) else {
            continue;
        };
        if !is_safe_tag(&tag) {
            continue;
        }
        if is_valid_managed_exe(&path.join("yt-dlp.exe")) {
            versions.push(tag);
        }
    }
    versions.sort_by(|a, b| compare_version_tags(b, a));
    versions
}

/// Lists all locally installed managed `yt-dlp` version tags, sorted descending.
pub fn list_installed_yt_dlp_versions() -> Vec<String> {
    let Ok(root) = yt_dlp_root_dir() else {
        return Vec::new();
    };
    list_installed_yt_dlp_versions_in(&root)
}

/// Resolves the active `yt-dlp.exe`: prefers the configured managed `active_version`,
/// otherwise the newest managed version, otherwise `PATH`.
pub fn resolve_active_yt_dlp(active_version: Option<&str>) -> Option<PathBuf> {
    if let Some(tag) = active_version.map(str::trim).filter(|t| !t.is_empty()) {
        if let Ok(candidate) = yt_dlp_exe_for_tag(tag) {
            if is_valid_managed_exe(&candidate) {
                return Some(candidate);
            }
        }
    }

    if let Ok(root) = yt_dlp_root_dir() {
        for tag in list_installed_yt_dlp_versions_in(&root) {
            let candidate = root.join(&tag).join("yt-dlp.exe");
            if is_valid_managed_exe(&candidate) {
                return Some(candidate);
            }
        }
    }

    find_in_path("yt-dlp.exe").or_else(|| find_in_path("yt-dlp"))
}

pub fn find_yt_dlp() -> Option<PathBuf> {
    resolve_active_yt_dlp(None)
}

/// Runs `<exe> --version` hidden (`CREATE_NO_WINDOW`) and returns the first non-empty output line.
pub async fn probe_exe_version(exe: &Path) -> Option<String> {
    let mut cmd = tokio::process::Command::new(exe);
    cmd.arg("--version")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    apply_no_window_tokio(&mut cmd);

    let output = tokio::time::timeout(Duration::from_secs(10), cmd.output())
        .await
        .ok()?
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&output.stdout);
    text.lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .map(str::to_string)
}

fn map_github_release(rel: GitHubRelease, installed: &HashSet<String>) -> Option<YtDlpRelease> {
    if rel.draft || !is_safe_tag(&rel.tag_name) {
        return None;
    }
    let asset = rel
        .assets
        .into_iter()
        .find(|a| a.name.eq_ignore_ascii_case("yt-dlp.exe") && !a.browser_download_url.is_empty())?;

    let is_installed = installed.contains(&rel.tag_name);
    Some(YtDlpRelease {
        tag: rel.tag_name,
        published_at: rel.published_at.unwrap_or_default(),
        download_url: asset.browser_download_url,
        is_installed,
        is_active: false,
    })
}

/// Fetches metadata for the latest `yt-dlp` GitHub release.
pub async fn fetch_latest_yt_dlp_release(client: &reqwest::Client) -> Result<YtDlpRelease, String> {
    let resp = client
        .get(YT_DLP_LATEST_API)
        .header(reqwest::header::USER_AGENT, GITHUB_USER_AGENT)
        .header(reqwest::header::ACCEPT, "application/vnd.github+json")
        .send()
        .await
        .map_err(|e| format!("Failed to fetch latest yt-dlp release: {e}"))?;

    if !resp.status().is_success() {
        return Err(format!(
            "GitHub API returned status {} while checking latest yt-dlp release",
            resp.status()
        ));
    }

    let gh: GitHubRelease = resp
        .json()
        .await
        .map_err(|e| format!("Failed to parse latest yt-dlp release JSON: {e}"))?;

    let installed: HashSet<String> = list_installed_yt_dlp_versions().into_iter().collect();
    map_github_release(gh, &installed)
        .ok_or_else(|| "Latest yt-dlp release did not contain a yt-dlp.exe asset".to_string())
}

/// Fetches recent `yt-dlp` releases containing `yt-dlp.exe` for install/rollback selection.
pub async fn fetch_recent_yt_dlp_releases(
    client: &reqwest::Client,
    per_page: usize,
) -> Result<Vec<YtDlpRelease>, String> {
    let count = per_page.clamp(1, 100);
    let url = format!("{YT_DLP_RELEASES_API}?per_page={count}");

    let resp = client
        .get(&url)
        .header(reqwest::header::USER_AGENT, GITHUB_USER_AGENT)
        .header(reqwest::header::ACCEPT, "application/vnd.github+json")
        .send()
        .await
        .map_err(|e| format!("Failed to fetch yt-dlp releases: {e}"))?;

    if !resp.status().is_success() {
        return Err(format!(
            "GitHub API returned status {} while listing yt-dlp releases",
            resp.status()
        ));
    }

    let releases: Vec<GitHubRelease> = resp
        .json()
        .await
        .map_err(|e| format!("Failed to parse yt-dlp releases JSON: {e}"))?;

    let installed: HashSet<String> = list_installed_yt_dlp_versions().into_iter().collect();
    Ok(releases
        .into_iter()
        .filter_map(|rel| map_github_release(rel, &installed))
        .collect())
}

/// Atomically downloads and installs `yt-dlp.exe` for `tag` into `tools/yt-dlp/<tag>/yt-dlp.exe`.
/// Verifies PE `"MZ"` header and size > 1 MB; never deletes older installed versions.
pub async fn install_yt_dlp_release(
    client: &reqwest::Client,
    tag: &str,
    download_url: &str,
) -> Result<PathBuf, String> {
    let target_exe = yt_dlp_exe_for_tag(tag)?;
    let _guard = YT_DLP_INSTALL_LOCK.lock().await;

    let target_dir = target_exe
        .parent()
        .ok_or_else(|| "Invalid yt-dlp target directory".to_string())?;
    tokio::fs::create_dir_all(target_dir)
        .await
        .map_err(|e| format!("Failed to create yt-dlp directory: {e}"))?;

    let tmp_path = target_dir.join("yt-dlp.exe.tmp");
    let download_result = async {
        let mut resp = client
            .get(download_url)
            .header(reqwest::header::USER_AGENT, GITHUB_USER_AGENT)
            .send()
            .await
            .map_err(|e| format!("Failed to download yt-dlp {tag}: {e}"))?;

        if !resp.status().is_success() {
            return Err(format!(
                "Failed to download yt-dlp {tag}: HTTP {}",
                resp.status()
            ));
        }

        let mut file = tokio::fs::File::create(&tmp_path)
            .await
            .map_err(|e| format!("Failed to create temp yt-dlp file: {e}"))?;

        let mut header = [0u8; 2];
        let mut header_len = 0usize;
        let mut total_bytes = 0u64;

        while let Some(chunk) = resp
            .chunk()
            .await
            .map_err(|e| format!("Error reading yt-dlp download stream: {e}"))?
        {
            for &b in chunk.iter().take(2 - header_len) {
                header[header_len] = b;
                header_len += 1;
            }
            total_bytes += chunk.len() as u64;
            file.write_all(&chunk)
                .await
                .map_err(|e| format!("Failed to write yt-dlp temp file: {e}"))?;
        }
        file.flush()
            .await
            .map_err(|e| format!("Failed to flush yt-dlp temp file: {e}"))?;
        drop(file);

        if header_len < 2 || header != [b'M', b'Z'] {
            return Err("Downloaded yt-dlp.exe failed PE (MZ) header check".to_string());
        }
        if total_bytes <= MIN_EXE_SIZE_BYTES {
            return Err(format!(
                "Downloaded yt-dlp.exe is unexpectedly small ({total_bytes} bytes)"
            ));
        }
        Ok(())
    }
    .await;

    if let Err(err) = download_result {
        let _ = tokio::fs::remove_file(&tmp_path).await;
        return Err(err);
    }

    if let Err(err) = tokio::fs::rename(&tmp_path, &target_exe).await {
        let _ = tokio::fs::remove_file(&tmp_path).await;
        return Err(format!("Failed to finalize yt-dlp.exe: {err}"));
    }

    Ok(target_exe)
}

/// Merges locally installed version tags and remote GitHub releases, deduplicated by tag
/// and sorted descending by version.
pub fn build_version_list(
    installed: &[String],
    remote: &[YtDlpRelease],
    active_tag: Option<&str>,
) -> Vec<YtDlpRelease> {
    let installed_set: HashSet<&str> = installed.iter().map(String::as_str).collect();
    let mut by_tag: HashMap<String, YtDlpRelease> = HashMap::new();

    for rel in remote {
        let mut entry = rel.clone();
        entry.is_installed = installed_set.contains(entry.tag.as_str());
        entry.is_active = active_tag == Some(entry.tag.as_str());
        by_tag.insert(entry.tag.clone(), entry);
    }

    for tag in installed {
        by_tag
            .entry(tag.clone())
            .and_modify(|entry| {
                entry.is_installed = true;
                entry.is_active = active_tag == Some(entry.tag.as_str());
            })
            .or_insert_with(|| YtDlpRelease {
                tag: tag.clone(),
                published_at: String::new(),
                download_url: String::new(),
                is_installed: true,
                is_active: active_tag == Some(tag.as_str()),
            });
    }

    let mut list: Vec<YtDlpRelease> = by_tag.into_values().collect();
    list.sort_by(|a, b| compare_version_tags(&b.tag, &a.tag));
    list
}

/// Returns `%LOCALAPPDATA%\youtube_downloader_rs\bin\deno.exe`.
pub fn deno_managed_path() -> Result<PathBuf, String> {
    let base = AppConfig::app_data_dir()
        .ok_or_else(|| "Unable to resolve local app data directory".to_string())?;
    Ok(base.join("bin").join("deno.exe"))
}

/// Searches managed `bin/deno.exe`, `PATH`, `~/.deno/bin/deno.exe`, and `C:\Program Files\deno\deno.exe`.
pub fn find_deno() -> Option<PathBuf> {
    if let Ok(managed) = deno_managed_path() {
        if managed.is_file() {
            return Some(managed);
        }
    }
    if let Some(p) = find_in_path("deno.exe").or_else(|| find_in_path("deno")) {
        return Some(p);
    }
    if let Some(home) = dirs::home_dir() {
        let candidate = home.join(".deno").join("bin").join("deno.exe");
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    let pf = PathBuf::from(r"C:\Program Files\deno\deno.exe");
    if pf.is_file() {
        return Some(pf);
    }
    None
}

/// Ensures `deno.exe` is available, downloading and extracting it to
/// `%LOCALAPPDATA%\youtube_downloader_rs\bin\deno.exe` if missing.
pub async fn ensure_deno_installed(client: &reqwest::Client) -> Result<PathBuf, String> {
    if let Some(existing) = find_deno() {
        return Ok(existing);
    }

    let _guard = DENO_INSTALL_LOCK.lock().await;
    if let Some(existing) = find_deno() {
        return Ok(existing);
    }

    let target_exe = deno_managed_path()?;
    let bin_dir = target_exe
        .parent()
        .ok_or_else(|| "Invalid deno target directory".to_string())?
        .to_path_buf();
    tokio::fs::create_dir_all(&bin_dir)
        .await
        .map_err(|e| format!("Failed to create bin directory for deno: {e}"))?;

    let zip_tmp = bin_dir.join("deno.zip.tmp");
    let exe_tmp = bin_dir.join("deno.exe.tmp");

    let download_res = async {
        let mut resp = client
            .get(DENO_WINDOWS_ZIP_URL)
            .header(reqwest::header::USER_AGENT, GITHUB_USER_AGENT)
            .send()
            .await
            .map_err(|e| format!("Failed to download deno archive: {e}"))?;

        if !resp.status().is_success() {
            return Err(format!(
                "Failed to download deno archive: HTTP {}",
                resp.status()
            ));
        }

        let mut zip_file = tokio::fs::File::create(&zip_tmp)
            .await
            .map_err(|e| format!("Failed to create temp deno zip file: {e}"))?;
        while let Some(chunk) = resp
            .chunk()
            .await
            .map_err(|e| format!("Error reading deno archive stream: {e}"))?
        {
            zip_file
                .write_all(&chunk)
                .await
                .map_err(|e| format!("Failed to write temp deno zip file: {e}"))?;
        }
        zip_file
            .flush()
            .await
            .map_err(|e| format!("Failed to flush temp deno zip file: {e}"))?;
        Ok(())
    }
    .await;

    if let Err(err) = download_res {
        let _ = tokio::fs::remove_file(&zip_tmp).await;
        return Err(err);
    }

    let zip_for_extract = zip_tmp.clone();
    let exe_tmp_for_extract = exe_tmp.clone();
    let target_for_extract = target_exe.clone();

    let extract_res = tokio::task::spawn_blocking(move || -> Result<(), String> {
        let file = std::fs::File::open(&zip_for_extract)
            .map_err(|e| format!("Failed to open deno zip archive: {e}"))?;
        let mut archive = zip::ZipArchive::new(file)
            .map_err(|e| format!("Failed to parse deno zip archive: {e}"))?;

        let mut found_index = None;
        for i in 0..archive.len() {
            let entry = archive
                .by_index(i)
                .map_err(|e| format!("Failed to read zip entry {i}: {e}"))?;
            let name = entry.name();
            if Path::new(name)
                .file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.eq_ignore_ascii_case("deno.exe"))
            {
                found_index = Some(i);
                break;
            }
        }

        let idx = found_index
            .ok_or_else(|| "deno.exe was not found inside downloaded archive".to_string())?;
        let mut entry = archive
            .by_index(idx)
            .map_err(|e| format!("Failed to open deno.exe zip entry: {e}"))?;

        let mut out = std::fs::File::create(&exe_tmp_for_extract)
            .map_err(|e| format!("Failed to create temp deno.exe: {e}"))?;
        let mut buf = vec![0u8; 256 * 1024];
        let mut header = [0u8; 2];
        let mut header_len = 0usize;
        let mut total_bytes = 0u64;

        loop {
            let n = entry
                .read(&mut buf)
                .map_err(|e| format!("Failed to extract deno.exe: {e}"))?;
            if n == 0 {
                break;
            }
            for &b in buf[..n].iter().take(2 - header_len) {
                header[header_len] = b;
                header_len += 1;
            }
            total_bytes += n as u64;
            out.write_all(&buf[..n])
                .map_err(|e| format!("Failed to write temp deno.exe: {e}"))?;
        }
        out.flush()
            .map_err(|e| format!("Failed to flush temp deno.exe: {e}"))?;
        drop(out);

        if header_len < 2 || header != [b'M', b'Z'] {
            return Err("Extracted deno.exe failed PE (MZ) header check".to_string());
        }
        if total_bytes <= MIN_EXE_SIZE_BYTES {
            return Err(format!(
                "Extracted deno.exe is unexpectedly small ({total_bytes} bytes)"
            ));
        }

        std::fs::rename(&exe_tmp_for_extract, &target_for_extract)
            .map_err(|e| format!("Failed to finalize deno.exe: {e}"))?;
        Ok(())
    })
    .await
    .map_err(|e| format!("Deno extraction task failed: {e}"))?;

    let _ = tokio::fs::remove_file(&zip_tmp).await;
    if let Err(err) = extract_res {
        let _ = tokio::fs::remove_file(&exe_tmp).await;
        return Err(err);
    }

    Ok(target_exe)
}

/// Resolves `ffmpeg.exe`, preferring the bundled embedded binary and falling back to `PATH`
/// only if embedded extraction fails.
pub fn find_ffmpeg() -> Option<PathBuf> {
    ffmpeg_embed::ensure_embedded_ffmpeg()
        .ok()
        .or_else(|| find_in_path("ffmpeg.exe").or_else(|| find_in_path("ffmpeg")))
}

fn build_subprocess_path_with_base(
    yt_dlp: Option<&Path>,
    ffmpeg: Option<&Path>,
    deno: Option<&Path>,
    base_path: Option<&OsStr>,
) -> OsString {
    let mut dirs: Vec<PathBuf> = Vec::new();
    let mut seen: HashSet<PathBuf> = HashSet::new();

    for exe in [deno, ffmpeg, yt_dlp].into_iter().flatten() {
        if let Some(parent) = exe.parent() {
            if !parent.as_os_str().is_empty() && seen.insert(parent.to_path_buf()) {
                dirs.push(parent.to_path_buf());
            }
        }
    }

    if let Some(existing) = base_path {
        for dir in std::env::split_paths(existing) {
            if !dir.as_os_str().is_empty() && seen.insert(dir.clone()) {
                dirs.push(dir);
            }
        }
    }

    std::env::join_paths(dirs).unwrap_or_else(|_| base_path.unwrap_or_default().to_os_string())
}

/// Prepends parent directories of `deno`, `ffmpeg`, and `yt_dlp` to the current `PATH`.
pub fn build_subprocess_path(
    yt_dlp: Option<&Path>,
    ffmpeg: Option<&Path>,
    deno: Option<&Path>,
) -> OsString {
    let current = std::env::var_os("PATH");
    build_subprocess_path_with_base(yt_dlp, ffmpeg, deno, current.as_deref())
}

/// Probes tool paths synchronously (kept compatible with existing `main.rs` stub).
pub fn probe_tool_status() -> ToolStatus {
    probe_tool_status_for_version(None)
}

/// Probes tool paths synchronously for the specified active `yt-dlp` tag.
pub fn probe_tool_status_for_version(active_yt_dlp_version: Option<&str>) -> ToolStatus {
    ToolStatus {
        yt_dlp_path: resolve_active_yt_dlp(active_yt_dlp_version),
        yt_dlp_version: None,
        deno_path: find_deno(),
        deno_version: None,
        ffmpeg_path: find_ffmpeg(),
    }
}

/// Probes tool paths and versions asynchronously.
pub async fn probe_tool_status_async(active_yt_dlp_version: Option<&str>) -> ToolStatus {
    let active_owned = active_yt_dlp_version.map(str::to_string);
    let (yt_dlp_path, deno_path, ffmpeg_path) = tokio::task::spawn_blocking(move || {
        (
            resolve_active_yt_dlp(active_owned.as_deref()),
            find_deno(),
            find_ffmpeg(),
        )
    })
    .await
    .unwrap_or((None, None, None));

    let (yt_dlp_version, deno_version) = tokio::join!(
        async {
            match yt_dlp_path.as_deref() {
                Some(p) => probe_exe_version(p).await,
                None => None,
            }
        },
        async {
            match deno_path.as_deref() {
                Some(p) => probe_exe_version(p).await,
                None => None,
            }
        }
    );

    ToolStatus {
        yt_dlp_path,
        yt_dlp_version,
        deno_path,
        deno_version,
        ffmpeg_path,
    }
}

fn find_in_path(exe_name: &str) -> Option<PathBuf> {
    let path_var = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path_var) {
        let candidate = dir.join(exe_name);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn build_version_list_merges_dedups_and_sorts_descending() {
        let installed = vec![
            "2025.12.08".to_string(),
            "2026.08.19".to_string(),
            "2025.01.15".to_string(),
        ];
        let remote = vec![
            YtDlpRelease {
                tag: "2026.09.01".to_string(),
                published_at: "2026-09-01T00:00:00Z".to_string(),
                download_url: "https://example.com/2026.09.01/yt-dlp.exe".to_string(),
                is_installed: false,
                is_active: false,
            },
            YtDlpRelease {
                tag: "2026.08.19".to_string(),
                published_at: "2026-08-19T00:00:00Z".to_string(),
                download_url: "https://example.com/2026.08.19/yt-dlp.exe".to_string(),
                is_installed: false,
                is_active: false,
            },
        ];

        let list = build_version_list(&installed, &remote, Some("2026.08.19"));
        let tags: Vec<&str> = list.iter().map(|r| r.tag.as_str()).collect();
        assert_eq!(
            tags,
            vec!["2026.09.01", "2026.08.19", "2025.12.08", "2025.01.15"]
        );

        assert!(!list[0].is_installed);
        assert!(!list[0].is_active);

        assert!(list[1].is_installed);
        assert!(list[1].is_active);
        assert_eq!(
            list[1].download_url,
            "https://example.com/2026.08.19/yt-dlp.exe"
        );

        assert!(list[2].is_installed);
        assert!(!list[2].is_active);
        assert!(list[2].download_url.is_empty());

        assert!(list[3].is_installed);
        assert!(!list[3].is_active);
    }

    #[test]
    fn build_subprocess_path_prepends_in_order_and_deduplicates() {
        let deno = Path::new(r"C:\app\bin\deno.exe");
        let ffmpeg = Path::new(r"C:\app\bin\ffmpeg.exe");
        let yt_dlp = Path::new(r"C:\app\tools\yt-dlp\2026.08.19\yt-dlp.exe");
        let base = std::env::join_paths([
            Path::new(r"C:\Windows\System32"),
            Path::new(r"C:\app\bin"),
            Path::new(r"C:\Tools"),
        ])
        .unwrap();

        let result = build_subprocess_path_with_base(
            Some(yt_dlp),
            Some(ffmpeg),
            Some(deno),
            Some(base.as_os_str()),
        );
        let parsed: Vec<PathBuf> = std::env::split_paths(&result).collect();
        assert_eq!(
            parsed,
            vec![
                PathBuf::from(r"C:\app\bin"),
                PathBuf::from(r"C:\app\tools\yt-dlp\2026.08.19"),
                PathBuf::from(r"C:\Windows\System32"),
                PathBuf::from(r"C:\Tools"),
            ]
        );
    }

    #[test]
    fn compare_version_tags_handles_numeric_and_prerelease_segments() {
        assert_eq!(
            compare_version_tags("2026.10.01", "2026.08.19"),
            Ordering::Greater
        );
        assert_eq!(
            compare_version_tags("2026.08.19", "2026.08.19"),
            Ordering::Equal
        );
        assert_eq!(
            compare_version_tags("2026.08.19.1", "2026.08.19"),
            Ordering::Greater
        );
    }
}
