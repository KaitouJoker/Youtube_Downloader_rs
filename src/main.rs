#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

slint::include_modules!();

mod config;
mod downloader;
mod ffmpeg_embed;
mod i18n;
mod tools;
mod types;

use crate::config::{AppConfig, AppTheme};
use crate::downloader::CancelControl;
use crate::i18n::Language;
use crate::tools::YtDlpRelease;
use crate::types::{
    CookieBrowser, DownloadOptions, DownloadStage, OutputFormat, PlaylistEntry, QueueItem,
    ToolStatus, VideoInfo,
};
use slint::{ComponentHandle, Image, Model, ModelRc, SharedPixelBuffer, SharedString, VecModel};
use std::cell::RefCell;
use std::cmp::Ordering;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

const APP_ICON_PNG: &[u8] = include_bytes!("../assets/app.png");

struct UiState {
    config: AppConfig,
    lang: Language,
    tool_status: ToolStatus,
    analyzed_video: Option<VideoInfo>,
    analyzed_url: Option<String>,
    queue: Vec<QueueItem>,
    queue_model: Rc<VecModel<QueueRowData>>,
    queue_last_clicked: Option<usize>,
    next_queue_id: u64,
    playlist_entries: Vec<PlaylistEntry>,
    playlist_model: Rc<VecModel<PlaylistRowData>>,
    playlist_last_clicked: Option<usize>,
    remote_releases: Vec<YtDlpRelease>,
    latest_release: Option<YtDlpRelease>,
    ytdlp_versions_model: Rc<VecModel<YtDlpVersionRowData>>,
    cancel_control: Arc<CancelControl>,
    is_downloading: bool,
    is_analyzing: bool,
    ytdlp_busy: bool,
    deno_busy: bool,
}

fn load_embedded_icon() -> Option<Image> {
    let decoded = image::load_from_memory(APP_ICON_PNG).ok()?.to_rgba8();
    let (w, h) = decoded.dimensions();
    let buffer = SharedPixelBuffer::<slint::Rgba8Pixel>::clone_from_slice(decoded.as_raw(), w, h);
    Some(Image::from_rgba8(buffer))
}

#[cfg(windows)]
fn apply_windows_dark_titlebar(dark: bool) {
    use windows_sys::Win32::Foundation::{BOOL, HWND, LPARAM};
    use windows_sys::Win32::Graphics::Dwm::DwmSetWindowAttribute;
    use windows_sys::Win32::System::Threading::GetCurrentThreadId;
    use windows_sys::Win32::UI::WindowsAndMessaging::{EnumThreadWindows, IsWindowVisible};

    const DWMWA_USE_IMMERSIVE_DARK_MODE_20: u32 = 20;
    const DWMWA_USE_IMMERSIVE_DARK_MODE_19: u32 = 19;

    unsafe extern "system" fn enum_cb(hwnd: HWND, lparam: LPARAM) -> BOOL {
        if IsWindowVisible(hwnd) != 0 {
            let value: i32 = if lparam != 0 { 1 } else { 0 };
            let size = std::mem::size_of::<i32>() as u32;
            let hr = DwmSetWindowAttribute(
                hwnd,
                DWMWA_USE_IMMERSIVE_DARK_MODE_20,
                (&value as *const i32).cast(),
                size,
            );
            if hr != 0 {
                let _ = DwmSetWindowAttribute(
                    hwnd,
                    DWMWA_USE_IMMERSIVE_DARK_MODE_19,
                    (&value as *const i32).cast(),
                    size,
                );
            }
        }
        1
    }

    unsafe {
        let tid = GetCurrentThreadId();
        let _ = EnumThreadWindows(tid, Some(enum_cb), if dark { 1 } else { 0 });
    }
}

#[cfg(not(windows))]
fn apply_windows_dark_titlebar(_dark: bool) {}

fn stage_code(stage: DownloadStage) -> i32 {
    match stage {
        DownloadStage::Waiting => 0,
        DownloadStage::VideoDownload => 1,
        DownloadStage::AudioDownload => 2,
        DownloadStage::Merging => 3,
        DownloadStage::Mp3Download => 4,
        DownloadStage::Done => 5,
        DownloadStage::Error => 6,
        DownloadStage::Cancelled => 7,
    }
}

fn stage_label(stage: DownloadStage, lang: Language) -> &'static str {
    let s = i18n::strings(lang);
    match stage {
        DownloadStage::Waiting => s.stage_waiting,
        DownloadStage::VideoDownload => s.stage_video_download,
        DownloadStage::AudioDownload => s.stage_audio_download,
        DownloadStage::Merging => s.stage_merging,
        DownloadStage::Mp3Download => s.stage_mp3_download,
        DownloadStage::Done => s.stage_done,
        DownloadStage::Error => s.stage_error,
        DownloadStage::Cancelled => s.stage_cancelled,
    }
}

fn format_badge_label(item: &QueueItem) -> String {
    let fmt = item.output_format.as_str().to_ascii_uppercase();
    if item.output_format.is_audio_only() {
        return fmt;
    }
    if let Some(h) = item.max_height {
        return format!("{fmt} · {h}p");
    }
    if !item.resolution_label.is_empty() {
        return format!("{fmt} · {}", item.resolution_label);
    }
    fmt
}

fn snapshot_queue_options(app: &AppWindow, st: &UiState) -> (OutputFormat, Option<u32>, String) {
    let output_format = index_to_format(app.get_format_index());
    if output_format.is_audio_only() {
        return (output_format, None, String::new());
    }
    let res_idx = app.get_resolution_index();
    if res_idx > 0 {
        if let Some(res) = st
            .analyzed_video
            .as_ref()
            .and_then(|v| v.resolutions.get((res_idx - 1) as usize))
        {
            return (output_format, res.height, res.label.clone());
        }
    }
    (output_format, None, String::new())
}

fn to_queue_row(idx: usize, item: &QueueItem, lang: Language) -> QueueRowData {
    QueueRowData {
        id: item.id as i32,
        index_label: format!("#{}", idx + 1).into(),
        title: item.title.clone().into(),
        url: item.url.clone().into(),
        format_label: format_badge_label(item).into(),
        checked: item.checked,
        stage_code: stage_code(item.stage),
        stage_label: stage_label(item.stage, lang).into(),
        progress: item.stage_progress.clamp(0.0, 1.0),
        speed: item.speed.clone().into(),
        error_msg: item.error_msg.clone().into(),
        is_active: item.stage.is_active(),
        is_error: item.stage == DownloadStage::Error,
    }
}

fn format_duration(secs: Option<u64>) -> String {
    let Some(total) = secs else {
        return "--:--".to_string();
    };
    let h = total / 3600;
    let m = (total % 3600) / 60;
    let s = total % 60;
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m:02}:{s:02}")
    }
}

fn format_number_commas(n: u64) -> String {
    let s = n.to_string();
    let mut out = String::with_capacity(s.len() + s.len() / 3);
    for (i, ch) in s.chars().rev().enumerate() {
        if i > 0 && i % 3 == 0 {
            out.push(',');
        }
        out.push(ch);
    }
    out.chars().rev().collect()
}

fn format_to_index(fmt: OutputFormat) -> i32 {
    match fmt {
        OutputFormat::Mp4 => 0,
        OutputFormat::Mkv => 1,
        OutputFormat::Webm => 2,
        OutputFormat::Mp3 => 3,
    }
}

fn index_to_format(idx: i32) -> OutputFormat {
    match idx {
        1 => OutputFormat::Mkv,
        2 => OutputFormat::Webm,
        3 => OutputFormat::Mp3,
        _ => OutputFormat::Mp4,
    }
}

fn cookie_to_index(c: CookieBrowser) -> i32 {
    match c {
        CookieBrowser::None => 0,
        CookieBrowser::Chrome => 1,
        CookieBrowser::Edge => 2,
        CookieBrowser::Firefox => 3,
        CookieBrowser::Brave => 4,
        CookieBrowser::Opera => 5,
        CookieBrowser::Vivaldi => 6,
        CookieBrowser::Safari => 7,
    }
}

fn index_to_cookie(idx: i32) -> CookieBrowser {
    match idx {
        1 => CookieBrowser::Chrome,
        2 => CookieBrowser::Edge,
        3 => CookieBrowser::Firefox,
        4 => CookieBrowser::Brave,
        5 => CookieBrowser::Opera,
        6 => CookieBrowser::Vivaldi,
        7 => CookieBrowser::Safari,
        _ => CookieBrowser::None,
    }
}

fn apply_strings(app: &AppWindow, lang: Language) {
    let s = i18n::strings(lang);
    let gs = app.global::<Strings>();

    gs.set_window_title(s.window_title.into());
    gs.set_app_title(s.app_title.into());
    gs.set_app_subtitle(s.app_subtitle.into());
    gs.set_nav_downloader(s.nav_downloader.into());
    gs.set_nav_settings(s.nav_settings.into());

    gs.set_url_placeholder(s.url_placeholder.into());
    gs.set_btn_analyze(s.btn_analyze.into());
    gs.set_btn_analyzing(s.btn_analyzing.into());
    gs.set_btn_download(s.btn_download.into());
    gs.set_btn_cancel(s.btn_cancel.into());

    gs.set_info_card_title(s.info_card_title.into());
    gs.set_no_video_analyzed(s.no_video_analyzed.into());
    gs.set_no_formats(s.no_formats_available.into());

    gs.set_options_card_title(s.options_card_title.into());
    gs.set_label_resolution(s.label_resolution.into());
    gs.set_best_quality(s.best_quality.into());
    gs.set_label_format(s.label_output_format.into());
    gs.set_label_save_folder(s.label_save_folder.into());
    gs.set_btn_change(s.btn_change.into());
    gs.set_btn_open_folder(s.btn_open_folder.into());
    gs.set_label_cookies(s.label_cookies.into());
    gs.set_no_cookies(s.no_cookies.into());
    gs.set_label_workers(s.label_parallel_workers.into());

    gs.set_queue_title(s.queue_title.into());
    gs.set_queue_empty_hint(s.queue_empty_hint.into());
    gs.set_btn_add(s.btn_add.into());
    gs.set_btn_add_multiple(s.btn_add_multiple.into());
    gs.set_btn_playlist(s.btn_playlist.into());
    gs.set_btn_remove_selected(s.btn_remove_selected.into());
    gs.set_btn_clear_done(s.btn_remove_done.into());
    gs.set_btn_retry_errors(s.btn_retry_errors.into());
    gs.set_btn_clear_all(s.btn_clear_all.into());
    gs.set_btn_retry(s.btn_retry.into());

    gs.set_label_step_progress(s.label_step_progress.into());
    gs.set_label_overall_progress(s.label_overall_progress.into());
    gs.set_status_ready(s.status_ready.into());

    gs.set_multi_modal_title(s.modal_add_multiple_title.into());
    gs.set_multi_modal_hint(s.modal_add_multiple_instructions.into());
    gs.set_btn_add_urls(s.btn_modal_add.into());
    gs.set_btn_modal_cancel(s.btn_modal_cancel.into());

    gs.set_playlist_modal_title(s.modal_playlist_title.into());
    gs.set_playlist_url_placeholder(s.modal_playlist_placeholder.into());
    gs.set_btn_fetch(s.btn_fetch.into());
    gs.set_btn_fetching(s.btn_fetching.into());
    gs.set_btn_select_all(s.btn_select_all.into());
    gs.set_btn_deselect_all(s.btn_deselect_all.into());
    gs.set_btn_select_missing(s.btn_select_missing.into());
    gs.set_btn_add_selected(s.btn_add_selected.into());

    gs.set_settings_language_title(s.settings_language_title.into());
    gs.set_settings_language_desc(s.settings_language_hint.into());
    gs.set_settings_language_ko(s.settings_language_ko.into());
    gs.set_settings_language_en(s.settings_language_en.into());
    gs.set_settings_theme_title(s.settings_appearance_title.into());
    gs.set_theme_dark(s.settings_theme_dark.into());
    gs.set_theme_light(s.settings_theme_light.into());
    gs.set_settings_ui_scale_title(s.settings_ui_scale_title.into());
    gs.set_settings_ui_scale_desc(s.settings_ui_scale_hint.into());
    gs.set_btn_reset_scale(s.btn_reset_scale.into());
    gs.set_settings_folder_title(s.settings_folder_title.into());
    gs.set_settings_folder_desc(s.settings_folder_hint.into());

    gs.set_settings_ytdlp_title(s.settings_ytdlp_title.into());
    gs.set_label_active_version(s.ytdlp_current_version.into());
    gs.set_label_latest_version(s.ytdlp_latest_version.into());
    gs.set_label_auto_update(s.ytdlp_auto_update.into());
    gs.set_btn_check_updates(s.btn_check_updates.into());
    gs.set_btn_update_latest(s.btn_update_to_latest.into());
    gs.set_label_versions_list(s.ytdlp_versions_list_title.into());
    gs.set_btn_activate_rollback(s.btn_activate_rollback.into());
    gs.set_badge_active(s.ytdlp_active.into());
    gs.set_badge_installed(s.ytdlp_installed.into());
    gs.set_badge_pinned(s.ytdlp_pinned_rollback.into());

    gs.set_settings_runtime_title(s.settings_runtime_title.into());
    gs.set_label_ffmpeg(s.runtime_ffmpeg_embedded.into());
    gs.set_label_deno(s.runtime_deno_js.into());
    gs.set_btn_install_repair(s.btn_install_repair.into());

    // Refresh cookie combo first entry ("No Cookies" / "사용 안 함")
    let prev_cookie_idx = app.get_cookie_index();
    let cookie_items: Vec<SharedString> = vec![
        s.no_cookies.into(),
        "chrome".into(),
        "edge".into(),
        "firefox".into(),
        "brave".into(),
        "opera".into(),
        "vivaldi".into(),
        "safari".into(),
    ];
    app.set_cookie_model(ModelRc::new(VecModel::from(cookie_items)));
    app.set_cookie_index(prev_cookie_idx);

    let cores = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(4);
    app.set_cpu_cores_text(format!("({}: {cores})", s.label_cpu_cores).into());
}

fn apply_theme(app: &AppWindow, dark: bool) {
    app.set_is_dark_mode(dark);
    app.invoke_apply_theme_mode(dark);
    apply_windows_dark_titlebar(dark);
}

fn apply_ui_scale(app: &AppWindow, scale: f32) {
    let clamped = config::clamp_ui_scale(scale);
    app.invoke_apply_ui_scale(clamped);
}

fn step_ui_scale(current: f32, delta: f32) -> f32 {
    let pct = ((current + delta) * 100.0 / 5.0).round() * 5.0;
    config::clamp_ui_scale(pct / 100.0)
}

fn update_ui_scale(app_opt: Option<AppWindow>, st: &mut UiState, new_scale: f32) {
    let _ = st.config.set_ui_scale(new_scale);
    let applied = st.config.ui_scale;
    if let Some(app) = app_opt {
        apply_ui_scale(&app, applied);
        app.set_status_text(i18n::strings(st.lang).msg_settings_saved.into());
    }
}

fn rebuild_queue_ui(app: &AppWindow, state: &UiState) {
    let rows: Vec<QueueRowData> = state
        .queue
        .iter()
        .enumerate()
        .map(|(i, item)| to_queue_row(i, item, state.lang))
        .collect();
    state.queue_model.set_vec(rows);
    let s = i18n::strings(state.lang);
    app.set_queue_count_badge(format!("{} {}", state.queue.len(), s.queue_count_unit).into());
}

fn rebuild_playlist_ui(app: &AppWindow, state: &UiState) {
    let rows: Vec<PlaylistRowData> = state
        .playlist_entries
        .iter()
        .enumerate()
        .map(|(i, entry)| PlaylistRowData {
            index_label: format!("{}.", i + 1).into(),
            title: entry.title.clone().into(),
            duration_label: format_duration(entry.duration_secs).into(),
            url: entry.url.clone().into(),
            checked: entry.checked,
        })
        .collect();
    state.playlist_model.set_vec(rows);

    let s = i18n::strings(state.lang);
    let selected = state.playlist_entries.iter().filter(|e| e.checked).count();
    app.set_playlist_status_text(
        format!(
            "{}: {} · {}: {}",
            s.playlist_item_count,
            state.playlist_entries.len(),
            s.playlist_selected_count,
            selected
        )
        .into(),
    );
}

fn refresh_video_info_ui(app: &AppWindow, state: &UiState) {
    let s = i18n::strings(state.lang);
    let prev_res_idx = app.get_resolution_index();
    let mut res_items: Vec<SharedString> = vec![s.best_quality.into()];

    if let Some(info) = &state.analyzed_video {
        app.set_video_title(info.title.clone().into());
        let dur = format_duration(info.duration_secs);
        let views = info
            .view_count
            .map(format_number_commas)
            .unwrap_or_else(|| "-".to_string());
        app.set_video_meta(
            format!(
                "📺 {}   ⏱ {}   ·   {} {}",
                info.channel, dur, s.label_views, views
            )
            .into(),
        );

        let max_h = info.resolutions.iter().filter_map(|r| r.height).max();
        if let Some(h) = max_h {
            app.set_max_res_summary(
                format!(
                    "{} {}p ({} {})",
                    s.best_resolution_prefix,
                    h,
                    info.resolutions.len(),
                    s.resolutions_count_suffix
                )
                .into(),
            );
        } else {
            app.set_max_res_summary(s.no_formats_available.into());
        }

        for r in &info.resolutions {
            res_items.push(r.label.clone().into());
        }
    } else {
        app.set_video_title("".into());
        app.set_video_meta("".into());
        app.set_max_res_summary("".into());
    }

    let max_idx = (res_items.len().saturating_sub(1)) as i32;
    app.set_resolution_model(ModelRc::new(VecModel::from(res_items)));
    app.set_resolution_index(prev_res_idx.clamp(0, max_idx));
}

fn refresh_progress_ui(app: &AppWindow, state: &UiState) {
    let s = i18n::strings(state.lang);
    let total = state.queue.len();
    if total == 0 {
        app.set_active_summary_text("".into());
        app.set_step_progress(0.0);
        app.set_step_percent_text("0%".into());
        app.set_overall_progress(0.0);
        app.set_overall_percent_text("0.0%".into());
        app.set_speed_text("".into());
        return;
    }

    let active_items: Vec<&QueueItem> = state
        .queue
        .iter()
        .filter(|q| q.stage.is_active())
        .collect();
    let done_count = state
        .queue
        .iter()
        .filter(|q| q.stage == DownloadStage::Done)
        .count();

    if state.is_downloading {
        app.set_active_summary_text(
            format!(
                "⚡ {} {} · {}: {done_count}/{total}",
                active_items.len(),
                s.active_downloads_label,
                s.completed_label
            )
            .into(),
        );
    } else {
        app.set_active_summary_text("".into());
    }

    if let Some(latest) = active_items.last() {
        let step = latest.stage_progress.clamp(0.0, 1.0);
        app.set_step_progress(step);
        app.set_step_percent_text(format!("{}%", (step * 100.0).round() as i32).into());
        if latest.speed.is_empty() {
            app.set_speed_text("".into());
        } else {
            app.set_speed_text(format!("⚡ {}: {}", s.label_speed, latest.speed).into());
        }
    } else if !state.is_downloading {
        app.set_speed_text("".into());
    }

    let sum: f32 = state
        .queue
        .iter()
        .map(|q| {
            if q.stage.is_terminal() {
                1.0
            } else {
                q.overall_progress.clamp(0.0, 1.0)
            }
        })
        .sum();
    let overall = (sum / total as f32).clamp(0.0, 1.0);
    app.set_overall_progress(overall);
    app.set_overall_percent_text(format!("{:.1}%", overall * 100.0).into());
}

fn active_ytdlp_tag(state: &UiState) -> Option<String> {
    state
        .config
        .active_yt_dlp_version
        .clone()
        .or_else(|| state.tool_status.yt_dlp_version.clone())
}

fn refresh_settings_ui(app: &AppWindow, state: &UiState) {
    let s = i18n::strings(state.lang);
    app.set_is_korean(state.lang == Language::Ko);
    app.set_is_dark_mode(state.config.theme.is_dark());
    app.set_save_dir(state.config.resolved_save_dir().to_string_lossy().as_ref().into());
    app.set_ytdlp_auto_update(state.config.yt_dlp_auto_update);
    app.set_ytdlp_busy(state.ytdlp_busy);
    app.set_deno_busy(state.deno_busy);

    // FFmpeg status
    if let Some(p) = &state.tool_status.ffmpeg_path {
        app.set_ffmpeg_ready(true);
        app.set_ffmpeg_status(s.runtime_ready.into());
        app.set_ffmpeg_path(p.to_string_lossy().as_ref().into());
    } else {
        app.set_ffmpeg_ready(false);
        app.set_ffmpeg_status(s.runtime_missing.into());
        app.set_ffmpeg_path(s.runtime_missing.into());
    }

    // Deno status
    if state.deno_busy {
        app.set_deno_ready(false);
        app.set_deno_status(s.runtime_downloading.into());
    } else if let Some(p) = &state.tool_status.deno_path {
        app.set_deno_ready(true);
        let ver = state
            .tool_status
            .deno_version
            .as_deref()
            .unwrap_or(s.runtime_ready);
        app.set_deno_status(ver.into());
        app.set_deno_path(p.to_string_lossy().as_ref().into());
    } else {
        app.set_deno_ready(false);
        app.set_deno_status(s.runtime_missing.into());
        app.set_deno_path(s.runtime_missing.into());
    }

    // yt-dlp version info & list
    let active_tag = active_ytdlp_tag(state);
    app.set_ytdlp_active_version(
        active_tag
            .as_deref()
            .unwrap_or(s.ytdlp_not_installed)
            .into(),
    );
    let latest_tag = state.latest_release.as_ref().map(|r| r.tag.as_str());
    app.set_ytdlp_latest_version(latest_tag.unwrap_or("-").into());

    let update_available = match (active_tag.as_deref(), latest_tag) {
        (Some(active), Some(latest)) => {
            tools::compare_version_tags(active, latest) == Ordering::Less
        }
        (None, Some(_)) => true,
        _ => false,
    };
    app.set_ytdlp_update_available(update_available);

    if state.ytdlp_busy {
        app.set_ytdlp_status_text(s.badge_updating.into());
        app.set_ytdlp_update_badge(s.badge_updating.into());
        app.set_ytdlp_update_badge_is_busy(true);
    } else if update_available {
        app.set_ytdlp_status_text(s.ytdlp_update_available.into());
        let badge = latest_tag
            .map(|t| format!("{} ({t})", s.badge_update_available))
            .unwrap_or_else(|| s.badge_update_available.to_string());
        app.set_ytdlp_update_badge(badge.into());
        app.set_ytdlp_update_badge_is_busy(false);
    } else if active_tag.is_some() {
        app.set_ytdlp_status_text(s.ytdlp_up_to_date.into());
        app.set_ytdlp_update_badge("".into());
        app.set_ytdlp_update_badge_is_busy(false);
    } else {
        app.set_ytdlp_status_text(s.ytdlp_not_installed.into());
        app.set_ytdlp_update_badge("".into());
        app.set_ytdlp_update_badge_is_busy(false);
    }

    let installed = tools::list_installed_yt_dlp_versions();
    let merged = tools::build_version_list(&installed, &state.remote_releases, active_tag.as_deref());
    let pinned = state.config.pinned_yt_dlp_version.as_deref();
    let rows: Vec<YtDlpVersionRowData> = merged
        .into_iter()
        .map(|rel| {
            let date_short = rel
                .published_at
                .split('T')
                .next()
                .unwrap_or("")
                .to_string();
            YtDlpVersionRowData {
                is_pinned: pinned == Some(rel.tag.as_str()),
                can_download: !rel.download_url.is_empty(),
                tag: rel.tag.into(),
                published_at: date_short.into(),
                is_installed: rel.is_installed,
                is_active: rel.is_active,
            }
        })
        .collect();
    state.ytdlp_versions_model.set_vec(rows);
}

fn spawn_ytdlp_check_and_optional_auto_update(
    rt: &tokio::runtime::Handle,
    client: reqwest::Client,
    weak: slint::Weak<AppWindow>,
    state: Rc<RefCell<UiState>>,
    allow_auto_install: bool,
) {
    let (active_cfg, auto_update, pinned) = {
        let mut st = state.borrow_mut();
        st.ytdlp_busy = true;
        (
            st.config.active_yt_dlp_version.clone(),
            st.config.yt_dlp_auto_update,
            st.config.pinned_yt_dlp_version.clone(),
        )
    };
    if let Some(app) = weak.upgrade() {
        refresh_settings_ui(&app, &state.borrow());
        let s = i18n::strings(state.borrow().lang);
        app.set_ytdlp_status_text(s.ytdlp_checking.into());
    }

    let state_ptr_guard = weak.clone();
    // Background work communicates back via invoke_from_event_loop capturing only Send values.
    // We keep state updates on UI thread by cloning `state`? Rc is !Send, so we store results in Send structs
    // and look up UI state from a static/closure? Wait: invoke_from_event_loop takes FnOnce() + Send!
    // So in main.rs we can pass a thread-safe handle or better: wrap the UI callbacks via a channel or
    // keep `Rc<RefCell<UiState>>` on UI thread using `thread_local!`!
    let _ = state_ptr_guard;

    rt.spawn(async move {
        let (latest_res, recent_res) = tokio::join!(
            tools::fetch_latest_yt_dlp_release(&client),
            tools::fetch_recent_yt_dlp_releases(&client, 15)
        );

        let latest_ok = latest_res.as_ref().ok().cloned();
        let recent_ok = recent_res.unwrap_or_default();
        let err_msg = latest_res.err();

        let status_now = tools::probe_tool_status_async(active_cfg.as_deref()).await;
        let current_ver = active_cfg.clone().or_else(|| status_now.yt_dlp_version.clone());

        let should_auto_install = allow_auto_install
            && pinned.is_none()
            && (status_now.yt_dlp_path.is_none()
                || (auto_update
                    && latest_ok.as_ref().is_some_and(|lat| {
                        current_ver
                            .as_deref()
                            .is_none_or(|cur| tools::compare_version_tags(cur, &lat.tag) == Ordering::Less)
                    })));

        let mut installed_tag: Option<String> = None;
        let mut install_err: Option<String> = None;
        let mut final_status = status_now;

        if should_auto_install {
            if let Some(lat) = &latest_ok {
                let tag_copy = lat.tag.clone();
                let weak_busy = weak.clone();
                let _ = slint::invoke_from_event_loop(move || {
                    with_ui_state(|app_opt, st| {
                        st.ytdlp_busy = true;
                        if let Some(app) = app_opt {
                            refresh_settings_ui(&app, st);
                        }
                    }, &weak_busy);
                });

                match tools::install_yt_dlp_release(&client, &tag_copy, &lat.download_url).await {
                    Ok(_) => {
                        installed_tag = Some(tag_copy.clone());
                        final_status = tools::probe_tool_status_async(Some(&tag_copy)).await;
                    }
                    Err(e) => {
                        install_err = Some(e);
                    }
                }
            }
        }

        let _ = slint::invoke_from_event_loop(move || {
            with_ui_state(
                |app_opt, st| {
                    st.ytdlp_busy = false;
                    st.tool_status = final_status;
                    if let Some(lat) = latest_ok {
                        st.latest_release = Some(lat);
                    }
                    if !recent_ok.is_empty() {
                        st.remote_releases = recent_ok;
                    }
                    if let Some(tag) = installed_tag {
                        st.config.active_yt_dlp_version = Some(tag);
                        let _ = st.config.save();
                        if let Some(app) = &app_opt {
                            let s = i18n::strings(st.lang);
                            app.set_status_text(s.msg_ytdlp_updated.into());
                        }
                    } else if let Some(err) = install_err.or(err_msg) {
                        if let Some(app) = &app_opt {
                            let s = i18n::strings(st.lang);
                            app.set_status_text(format!("{}: {err}", s.msg_update_check_failed).into());
                        }
                    }
                    if let Some(app) = app_opt {
                        refresh_settings_ui(&app, st);
                    }
                },
                &weak,
            );
        });
    });
}

thread_local! {
    static UI_STATE_SLOT: RefCell<Option<Rc<RefCell<UiState>>>> = const { RefCell::new(None) };
}

fn with_ui_state(f: impl FnOnce(Option<AppWindow>, &mut UiState), weak: &slint::Weak<AppWindow>) {
    UI_STATE_SLOT.with(|slot| {
        if let Some(rc) = slot.borrow().as_ref().cloned() {
            let mut st = rc.borrow_mut();
            f(weak.upgrade(), &mut st);
        }
    });
}

fn main() -> Result<(), slint::PlatformError> {
    let config = AppConfig::load();
    let lang = config.effective_language();
    let dark = config.theme.is_dark();

    let app = AppWindow::new()?;
    if let Some(icon) = load_embedded_icon() {
        app.set_window_icon(icon);
    }

    let queue_model = Rc::new(VecModel::<QueueRowData>::default());
    let playlist_model = Rc::new(VecModel::<PlaylistRowData>::default());
    let ytdlp_versions_model = Rc::new(VecModel::<YtDlpVersionRowData>::default());

    app.set_queue_items(ModelRc::from(queue_model.clone()));
    app.set_playlist_entries(ModelRc::from(playlist_model.clone()));
    app.set_ytdlp_versions(ModelRc::from(ytdlp_versions_model.clone()));

    let state = Rc::new(RefCell::new(UiState {
        config: config.clone(),
        lang,
        tool_status: ToolStatus::default(),
        analyzed_video: None,
        analyzed_url: None,
        queue: Vec::new(),
        queue_model,
        queue_last_clicked: None,
        next_queue_id: 1,
        playlist_entries: Vec::new(),
        playlist_model,
        playlist_last_clicked: None,
        remote_releases: Vec::new(),
        latest_release: None,
        ytdlp_versions_model,
        cancel_control: Arc::new(CancelControl::new()),
        is_downloading: false,
        is_analyzing: false,
        ytdlp_busy: false,
        deno_busy: false,
    }));

    UI_STATE_SLOT.with(|slot| {
        *slot.borrow_mut() = Some(state.clone());
    });

    // Apply initial theme, scale, strings, and config values
    apply_theme(&app, dark);
    apply_ui_scale(&app, config.ui_scale);
    apply_strings(&app, lang);
    app.set_format_index(format_to_index(config.output_format));
    app.set_cookie_index(cookie_to_index(config.cookie_browser));
    app.set_parallel_workers(config.parallel_workers as i32);
    {
        let st = state.borrow();
        refresh_video_info_ui(&app, &st);
        rebuild_queue_ui(&app, &st);
        refresh_progress_ui(&app, &st);
        refresh_settings_ui(&app, &st);
        app.set_status_text(i18n::strings(lang).msg_tools_initializing.into());
    }

    // Apply DWM immersive dark mode once the native HWND is shown
    let weak_dwm = app.as_weak();
    let dark_initial = dark;
    slint::Timer::single_shot(Duration::from_millis(60), move || {
        if let Some(_app) = weak_dwm.upgrade() {
            apply_windows_dark_titlebar(dark_initial);
        }
    });

    // Tokio runtime & shared HTTP client
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .expect("Failed to initialize Tokio runtime");
    let rt_handle = runtime.handle().clone();
    let http_client = reqwest::Client::builder()
        .timeout(Duration::from_secs(120))
        .build()
        .expect("Failed to create HTTP client");

    // Startup tool probe (embedded ffmpeg extraction, deno, yt-dlp) + optional auto-update
    {
        let weak = app.as_weak();
        let active_ver = config.active_yt_dlp_version.clone();
        let rt_clone = rt_handle.clone();
        let client_clone = http_client.clone();
        rt_handle.spawn(async move {
            let status = tools::probe_tool_status_async(active_ver.as_deref()).await;
            let _ = slint::invoke_from_event_loop(move || {
                with_ui_state(
                    |app_opt, st| {
                        st.tool_status = status;
                        if let Some(app) = app_opt {
                            let s = i18n::strings(st.lang);
                            app.set_status_text(s.status_ready.into());
                            refresh_settings_ui(&app, st);
                        }
                    },
                    &weak,
                );
                if let Some(rc) = UI_STATE_SLOT.with(|s| s.borrow().clone()) {
                    spawn_ytdlp_check_and_optional_auto_update(
                        &rt_clone,
                        client_clone,
                        weak.clone(),
                        rc,
                        true,
                    );
                }
            });
        });
    }

    // --- Analyze URL ---
    {
        let weak = app.as_weak();
        let state_c = state.clone();
        let rt_c = rt_handle.clone();
        app.on_analyze_clicked(move |url_raw| {
            let url = url_raw.trim().to_string();
            let (yt_dlp_opt, ffmpeg_opt, deno_opt, cookie, lang_now) = {
                let mut st = state_c.borrow_mut();
                if st.is_analyzing || st.is_downloading {
                    return;
                }
                let s = i18n::strings(st.lang);
                if url.is_empty() {
                    if let Some(app) = weak.upgrade() {
                        app.set_status_text(s.msg_enter_url.into());
                    }
                    return;
                }
                if st.tool_status.yt_dlp_path.is_none() {
                    if let Some(app) = weak.upgrade() {
                        app.set_status_text(s.msg_ytdlp_missing.into());
                    }
                    return;
                }
                if st.tool_status.deno_path.is_none() {
                    if let Some(app) = weak.upgrade() {
                        app.set_status_text(s.msg_deno_missing.into());
                    }
                    return;
                }
                st.is_analyzing = true;
                (
                    st.tool_status.yt_dlp_path.clone(),
                    st.tool_status.ffmpeg_path.clone(),
                    st.tool_status.deno_path.clone(),
                    st.config.cookie_browser,
                    st.lang,
                )
            };

            let Some(yt_dlp) = yt_dlp_opt else { return };
            if let Some(app) = weak.upgrade() {
                app.set_is_analyzing(true);
                app.set_status_text(i18n::strings(lang_now).msg_analyzing.into());
            }

            let weak_cb = weak.clone();
            let url_for_task = url.clone();
            rt_c.spawn(async move {
                let res = downloader::analyze_url(
                    &yt_dlp,
                    ffmpeg_opt.as_deref(),
                    deno_opt.as_deref(),
                    &url_for_task,
                    cookie,
                )
                .await;

                let thumb_data = match &res {
                    Ok(info) => match info.thumbnail_url.as_deref() {
                        Some(t_url) => downloader::fetch_thumbnail_rgba(t_url).await.ok(),
                        None => None,
                    },
                    Err(_) => None,
                };

                let _ = slint::invoke_from_event_loop(move || {
                    with_ui_state(
                        |app_opt, st| {
                            st.is_analyzing = false;
                            let s = i18n::strings(st.lang);
                            match res {
                                Ok(info) => {
                                    st.analyzed_video = Some(info);
                                    st.analyzed_url = Some(url_for_task);
                                    if let Some(app) = &app_opt {
                                        app.set_is_analyzing(false);
                                        app.set_resolution_index(0);
                                        refresh_video_info_ui(app, st);
                                        if let Some((w, h, rgba)) = thumb_data {
                                            let buf = SharedPixelBuffer::<slint::Rgba8Pixel>::clone_from_slice(&rgba, w, h);
                                            app.set_thumbnail(Image::from_rgba8(buf));
                                            app.set_has_thumbnail(true);
                                        } else {
                                            app.set_has_thumbnail(false);
                                        }
                                        app.set_status_text(s.status_ready.into());
                                    }
                                }
                                Err(err) => {
                                    if let Some(app) = &app_opt {
                                        app.set_is_analyzing(false);
                                        app.set_status_text(
                                            format!("{}: {err}", s.msg_analysis_failed).into(),
                                        );
                                    }
                                }
                            }
                        },
                        &weak_cb,
                    );
                });
            });
        });
    }

    // --- Options Callbacks ---
    {
        let state_c = state.clone();
        app.on_resolution_changed(move |_idx| {
            let _ = &state_c;
        });
    }
    {
        let state_c = state.clone();
        app.on_format_changed(move |idx| {
            let mut st = state_c.borrow_mut();
            st.config.output_format = index_to_format(idx);
            let _ = st.config.save();
        });
    }
    {
        let state_c = state.clone();
        app.on_cookie_changed(move |idx| {
            let mut st = state_c.borrow_mut();
            st.config.cookie_browser = index_to_cookie(idx);
            let _ = st.config.save();
        });
    }
    {
        let weak = app.as_weak();
        let state_c = state.clone();
        app.on_workers_delta(move |delta| {
            let mut st = state_c.borrow_mut();
            let next = (st.config.parallel_workers as i32 + delta).clamp(1, 32) as usize;
            st.config.parallel_workers = next;
            let _ = st.config.save();
            if let Some(app) = weak.upgrade() {
                app.set_parallel_workers(next as i32);
            }
        });
    }
    {
        let weak = app.as_weak();
        let state_c = state.clone();
        app.on_change_save_dir(move || {
            let current = state_c.borrow().config.resolved_save_dir();
            if let Some(picked) = rfd::FileDialog::new().set_directory(&current).pick_folder() {
                let mut st = state_c.borrow_mut();
                let _ = st.config.set_save_dir(picked);
                if let Some(app) = weak.upgrade() {
                    refresh_settings_ui(&app, &st);
                    let s = i18n::strings(st.lang);
                    app.set_status_text(s.msg_settings_saved.into());
                }
            }
        });
    }
    {
        let state_c = state.clone();
        app.on_open_save_dir(move || {
            let dir: PathBuf = state_c.borrow().config.resolved_save_dir();
            let _ = std::fs::create_dir_all(&dir);
            #[cfg(windows)]
            {
                let _ = std::process::Command::new("explorer").arg(&dir).spawn();
            }
            #[cfg(not(windows))]
            {
                let _ = std::process::Command::new("xdg-open").arg(&dir).spawn();
            }
        });
    }

    // --- Queue Callbacks ---
    {
        let weak = app.as_weak();
        let state_c = state.clone();
        app.on_add_single_clicked(move || {
            let Some(app) = weak.upgrade() else { return };
            let url = app.get_url_text().trim().to_string();
            let mut st = state_c.borrow_mut();
            let s = i18n::strings(st.lang);
            if url.is_empty() {
                app.set_status_text(s.msg_enter_url.into());
                return;
            }
            let title = match (&st.analyzed_video, &st.analyzed_url) {
                (Some(info), Some(a_url)) if a_url == &url || (!info.id.is_empty() && url.contains(&info.id)) => {
                    info.title.clone()
                }
                _ => url.clone(),
            };
            let id = st.next_queue_id;
            st.next_queue_id += 1;
            let (fmt, max_h, res_label) = snapshot_queue_options(&app, &st);
            st.queue.push(QueueItem::with_options(id, url, title, fmt, max_h, res_label));
            rebuild_queue_ui(&app, &st);
            refresh_progress_ui(&app, &st);
            app.set_status_text(s.msg_added_to_queue.into());
        });
    }
    {
        let weak = app.as_weak();
        let state_c = state.clone();
        app.on_add_multiple_submitted(move |text| {
            let Some(app) = weak.upgrade() else { return };
            let mut st = state_c.borrow_mut();
            let (fmt, max_h, res_label) = snapshot_queue_options(&app, &st);
            let mut added = 0usize;
            for line in text.lines() {
                let u = line.trim();
                if u.is_empty() {
                    continue;
                }
                let id = st.next_queue_id;
                st.next_queue_id += 1;
                st.queue.push(QueueItem::with_options(
                    id,
                    u,
                    u,
                    fmt,
                    max_h,
                    res_label.clone(),
                ));
                added += 1;
            }
            if added > 0 {
                rebuild_queue_ui(&app, &st);
                refresh_progress_ui(&app, &st);
                let s = i18n::strings(st.lang);
                app.set_status_text(format!("{} (+{added})", s.msg_added_to_queue).into());
            }
        });
    }
    {
        let weak = app.as_weak();
        let state_c = state.clone();
        app.on_queue_toggle_check(move |idx_i32, shift| {
            let Ok(idx) = usize::try_from(idx_i32) else {
                return;
            };
            let mut st = state_c.borrow_mut();
            if idx >= st.queue.len() {
                return;
            }
            let target_val = !st.queue[idx].checked;
            if shift {
                if let Some(anchor) = st.queue_last_clicked {
                    let lo = anchor.min(idx);
                    let hi = anchor.max(idx).min(st.queue.len() - 1);
                    for i in lo..=hi {
                        st.queue[i].checked = target_val;
                        let row = to_queue_row(i, &st.queue[i], st.lang);
                        st.queue_model.set_row_data(i, row);
                    }
                } else {
                    st.queue[idx].checked = target_val;
                    let row = to_queue_row(idx, &st.queue[idx], st.lang);
                    st.queue_model.set_row_data(idx, row);
                }
            } else {
                st.queue[idx].checked = target_val;
                let row = to_queue_row(idx, &st.queue[idx], st.lang);
                st.queue_model.set_row_data(idx, row);
            }
            st.queue_last_clicked = Some(idx);
            let _ = &weak;
        });
    }
    {
        let weak = app.as_weak();
        let state_c = state.clone();
        app.on_remove_selected_clicked(move || {
            let mut st = state_c.borrow_mut();
            let downloading = st.is_downloading;
            st.queue
                .retain(|item| !item.checked || (downloading && item.stage.is_active()));
            st.queue_last_clicked = None;
            if let Some(app) = weak.upgrade() {
                rebuild_queue_ui(&app, &st);
                refresh_progress_ui(&app, &st);
            }
        });
    }
    {
        let weak = app.as_weak();
        let state_c = state.clone();
        app.on_clear_done_clicked(move || {
            let mut st = state_c.borrow_mut();
            st.queue.retain(|item| item.stage != DownloadStage::Done);
            st.queue_last_clicked = None;
            if let Some(app) = weak.upgrade() {
                rebuild_queue_ui(&app, &st);
                refresh_progress_ui(&app, &st);
            }
        });
    }
    {
        let weak = app.as_weak();
        let state_c = state.clone();
        app.on_retry_errors_clicked(move || {
            let mut st = state_c.borrow_mut();
            for item in &mut st.queue {
                if item.stage == DownloadStage::Error {
                    item.reset_for_retry();
                }
            }
            if let Some(app) = weak.upgrade() {
                rebuild_queue_ui(&app, &st);
                refresh_progress_ui(&app, &st);
            }
        });
    }
    {
        let weak = app.as_weak();
        let state_c = state.clone();
        app.on_clear_all_clicked(move || {
            let mut st = state_c.borrow_mut();
            if st.is_downloading {
                st.queue.retain(|item| item.stage.is_active());
            } else {
                st.queue.clear();
            }
            st.queue_last_clicked = None;
            if let Some(app) = weak.upgrade() {
                rebuild_queue_ui(&app, &st);
                refresh_progress_ui(&app, &st);
            }
        });
    }
    {
        let weak = app.as_weak();
        let state_c = state.clone();
        app.on_queue_retry_row(move |idx_i32| {
            let Ok(idx) = usize::try_from(idx_i32) else {
                return;
            };
            let mut st = state_c.borrow_mut();
            let lang = st.lang;
            if let Some(item) = st.queue.get_mut(idx) {
                if item.stage == DownloadStage::Error {
                    item.reset_for_retry();
                    let row = to_queue_row(idx, item, lang);
                    st.queue_model.set_row_data(idx, row);
                }
            }
            if let Some(app) = weak.upgrade() {
                refresh_progress_ui(&app, &st);
            }
        });
    }

    // --- Playlist Modal Callbacks ---
    {
        let weak = app.as_weak();
        let state_c = state.clone();
        let rt_c = rt_handle.clone();
        app.on_playlist_fetch_clicked(move |url_raw| {
            let url = url_raw.trim().to_string();
            let (yt_dlp_opt, ffmpeg_opt, deno_opt, cookie) = {
                let st = state_c.borrow();
                let s = i18n::strings(st.lang);
                if url.is_empty() {
                    if let Some(app) = weak.upgrade() {
                        app.set_playlist_status_text(s.msg_enter_url.into());
                    }
                    return;
                }
                if st.tool_status.yt_dlp_path.is_none() {
                    if let Some(app) = weak.upgrade() {
                        app.set_playlist_status_text(s.msg_ytdlp_missing.into());
                    }
                    return;
                }
                (
                    st.tool_status.yt_dlp_path.clone(),
                    st.tool_status.ffmpeg_path.clone(),
                    st.tool_status.deno_path.clone(),
                    st.config.cookie_browser,
                )
            };
            let Some(yt_dlp) = yt_dlp_opt else { return };
            if let Some(app) = weak.upgrade() {
                app.set_playlist_fetching(true);
                let s = i18n::strings(state_c.borrow().lang);
                app.set_playlist_status_text(s.btn_fetching.into());
            }
            let weak_cb = weak.clone();
            rt_c.spawn(async move {
                let res = downloader::fetch_playlist(
                    &yt_dlp,
                    ffmpeg_opt.as_deref(),
                    deno_opt.as_deref(),
                    &url,
                    cookie,
                )
                .await;
                let _ = slint::invoke_from_event_loop(move || {
                    with_ui_state(
                        |app_opt, st| {
                            let s = i18n::strings(st.lang);
                            if let Some(app) = &app_opt {
                                app.set_playlist_fetching(false);
                            }
                            match res {
                                Ok(entries) => {
                                    st.playlist_entries = entries;
                                    st.playlist_last_clicked = None;
                                    if let Some(app) = &app_opt {
                                        if st.playlist_entries.is_empty() {
                                            app.set_playlist_status_text(s.msg_playlist_empty.into());
                                        }
                                        rebuild_playlist_ui(app, st);
                                    }
                                }
                                Err(err) => {
                                    if let Some(app) = &app_opt {
                                        app.set_playlist_status_text(err.into());
                                    }
                                }
                            }
                        },
                        &weak_cb,
                    );
                });
            });
        });
    }
    {
        let weak = app.as_weak();
        let state_c = state.clone();
        app.on_playlist_select_all(move || {
            let mut st = state_c.borrow_mut();
            for e in &mut st.playlist_entries {
                e.checked = true;
            }
            if let Some(app) = weak.upgrade() {
                rebuild_playlist_ui(&app, &st);
            }
        });
    }
    {
        let weak = app.as_weak();
        let state_c = state.clone();
        app.on_playlist_deselect_all(move || {
            let mut st = state_c.borrow_mut();
            for e in &mut st.playlist_entries {
                e.checked = false;
            }
            if let Some(app) = weak.upgrade() {
                rebuild_playlist_ui(&app, &st);
            }
        });
    }
    {
        let weak = app.as_weak();
        let state_c = state.clone();
        app.on_playlist_select_missing(move || {
            let mut st = state_c.borrow_mut();
            let dir = st.config.resolved_save_dir();
            let missing = downloader::find_missing_playlist_indices(&st.playlist_entries, &dir);
            for (entry, is_missing) in st.playlist_entries.iter_mut().zip(missing.into_iter()) {
                entry.checked = is_missing;
            }
            if let Some(app) = weak.upgrade() {
                rebuild_playlist_ui(&app, &st);
            }
        });
    }
    {
        let weak = app.as_weak();
        let state_c = state.clone();
        app.on_playlist_toggle_entry(move |idx_i32, shift| {
            let Ok(idx) = usize::try_from(idx_i32) else {
                return;
            };
            let mut st = state_c.borrow_mut();
            if idx >= st.playlist_entries.len() {
                return;
            }
            let target_val = !st.playlist_entries[idx].checked;
            if shift {
                if let Some(anchor) = st.playlist_last_clicked {
                    let lo = anchor.min(idx);
                    let hi = anchor.max(idx).min(st.playlist_entries.len() - 1);
                    for i in lo..=hi {
                        st.playlist_entries[i].checked = target_val;
                    }
                } else {
                    st.playlist_entries[idx].checked = target_val;
                }
            } else {
                st.playlist_entries[idx].checked = target_val;
            }
            st.playlist_last_clicked = Some(idx);
            if let Some(app) = weak.upgrade() {
                rebuild_playlist_ui(&app, &st);
            }
        });
    }
    {
        let weak = app.as_weak();
        let state_c = state.clone();
        app.on_playlist_add_selected(move || {
            let Some(app) = weak.upgrade() else { return };
            let mut st = state_c.borrow_mut();
            let selected: Vec<(String, String)> = st
                .playlist_entries
                .iter()
                .filter(|e| e.checked)
                .map(|e| (e.url.clone(), e.title.clone()))
                .collect();
            let s = i18n::strings(st.lang);
            if selected.is_empty() {
                app.set_playlist_status_text(s.msg_no_items_selected.into());
                return;
            }
            let count = selected.len();
            let (fmt, max_h, res_label) = snapshot_queue_options(&app, &st);
            for (u, t) in selected {
                let id = st.next_queue_id;
                st.next_queue_id += 1;
                st.queue.push(QueueItem::with_options(
                    id,
                    u,
                    t,
                    fmt,
                    max_h,
                    res_label.clone(),
                ));
            }
            app.set_show_playlist_modal(false);
            rebuild_queue_ui(&app, &st);
            refresh_progress_ui(&app, &st);
            app.set_status_text(format!("{} (+{count})", s.msg_added_to_queue).into());
        });
    }

    // --- Download & Cancel ---
    {
        let weak = app.as_weak();
        let state_c = state.clone();
        let rt_c = rt_handle.clone();
        app.on_download_clicked(move || {
            let Some(app) = weak.upgrade() else { return };
            let res_idx = app.get_resolution_index();
            let (yt_dlp, ffmpeg, deno, items_snapshot, options, cancel) = {
                let mut st = state_c.borrow_mut();
                let s = i18n::strings(st.lang);
                if st.is_downloading {
                    return;
                }
                let has_waiting = st.queue.iter().any(|q| q.stage == DownloadStage::Waiting);
                if st.queue.is_empty() || !has_waiting {
                    app.set_status_text(s.msg_queue_empty.into());
                    return;
                }
                let Some(yt_dlp) = st.tool_status.yt_dlp_path.clone() else {
                    app.set_status_text(s.msg_ytdlp_missing.into());
                    return;
                };
                if st.tool_status.ffmpeg_path.is_none() {
                    app.set_status_text(s.msg_ffmpeg_missing.into());
                    return;
                }

                let max_height = if res_idx > 0 {
                    st.analyzed_video
                        .as_ref()
                        .and_then(|v| v.resolutions.get((res_idx - 1) as usize))
                        .and_then(|r| r.height)
                } else {
                    None
                };

                let opts = DownloadOptions {
                    output_format: st.config.output_format,
                    max_height,
                    save_dir: st.config.resolved_save_dir(),
                    cookie_browser: st.config.cookie_browser,
                    parallel_workers: st.config.parallel_workers.clamp(1, 32),
                };

                st.cancel_control.reset();
                st.is_downloading = true;
                app.set_is_downloading(true);
                app.set_status_text(s.msg_downloading.into());
                refresh_progress_ui(&app, &st);

                (
                    yt_dlp,
                    st.tool_status.ffmpeg_path.clone(),
                    st.tool_status.deno_path.clone(),
                    st.queue.clone(),
                    opts,
                    Arc::clone(&st.cancel_control),
                )
            };

            let weak_cb = weak.clone();
            rt_c.spawn(async move {
                let weak_item = weak_cb.clone();
                let cancel_for_cb = Arc::clone(&cancel);
                let (final_items, log_path) = downloader::run_queue_downloads_with_log(
                    yt_dlp,
                    ffmpeg,
                    deno,
                    items_snapshot,
                    options,
                    cancel,
                    move |updated_item| {
                        let weak_inner = weak_item.clone();
                        let _ = slint::invoke_from_event_loop(move || {
                            with_ui_state(
                                |app_opt, st| {
                                    if let Some(pos) =
                                        st.queue.iter().position(|q| q.id == updated_item.id)
                                    {
                                        st.queue[pos] = updated_item;
                                        let row = to_queue_row(pos, &st.queue[pos], st.lang);
                                        st.queue_model.set_row_data(pos, row);
                                    }
                                    if let Some(app) = app_opt {
                                        refresh_progress_ui(&app, st);
                                    }
                                },
                                &weak_inner,
                            );
                        });
                    },
                )
                .await;

                let was_cancelled = cancel_for_cb.is_cancelled();
                let _ = slint::invoke_from_event_loop(move || {
                    with_ui_state(
                        |app_opt, st| {
                            st.is_downloading = false;
                            for finished in final_items {
                                if let Some(pos) = st.queue.iter().position(|q| q.id == finished.id)
                                {
                                    st.queue[pos] = finished;
                                }
                            }
                            if let Some(app) = app_opt {
                                app.set_is_downloading(false);
                                rebuild_queue_ui(&app, st);
                                refresh_progress_ui(&app, st);
                                let s = i18n::strings(st.lang);
                                if was_cancelled {
                                    app.set_step_progress(0.0);
                                    app.set_step_percent_text("0%".into());
                                    app.set_overall_progress(0.0);
                                    app.set_overall_percent_text("0.0%".into());
                                    app.set_status_text(s.msg_cancelled.into());
                                } else {
                                    let log_suffix = log_path
                                        .as_ref()
                                        .and_then(|p| p.file_name())
                                        .and_then(|n| n.to_str())
                                        .map(|n| format!(" ({n})"))
                                        .unwrap_or_default();
                                    app.set_status_text(
                                        format!("{}{log_suffix}", s.msg_downloads_complete).into(),
                                    );
                                }
                            }
                        },
                        &weak_cb,
                    );
                });
            });
        });
    }
    {
        let weak = app.as_weak();
        let state_c = state.clone();
        app.on_cancel_clicked(move || {
            let st = state_c.borrow();
            st.cancel_control.cancel();
            if let Some(app) = weak.upgrade() {
                app.set_status_text(i18n::strings(st.lang).msg_cancelled.into());
            }
        });
    }

    // --- Settings Callbacks ---
    {
        let weak = app.as_weak();
        let state_c = state.clone();
        app.on_language_selected(move |is_korean| {
            let new_lang = if is_korean { Language::Ko } else { Language::En };
            let mut st = state_c.borrow_mut();
            st.lang = new_lang;
            st.config.language = Some(new_lang);
            let _ = st.config.save();
            if let Some(app) = weak.upgrade() {
                apply_strings(&app, new_lang);
                refresh_video_info_ui(&app, &st);
                rebuild_queue_ui(&app, &st);
                rebuild_playlist_ui(&app, &st);
                refresh_progress_ui(&app, &st);
                refresh_settings_ui(&app, &st);
                app.set_status_text(i18n::strings(new_lang).msg_settings_saved.into());
            }
        });
    }
    {
        let weak = app.as_weak();
        let state_c = state.clone();
        app.on_theme_selected(move |is_dark| {
            let mut st = state_c.borrow_mut();
            st.config.theme = if is_dark {
                AppTheme::Dark
            } else {
                AppTheme::Light
            };
            let _ = st.config.save();
            if let Some(app) = weak.upgrade() {
                apply_theme(&app, is_dark);
                refresh_settings_ui(&app, &st);
                app.set_status_text(i18n::strings(st.lang).msg_settings_saved.into());
            }
        });
    }
    {
        let weak = app.as_weak();
        let state_c = state.clone();
        app.on_ui_scale_delta(move |delta| {
            let mut st = state_c.borrow_mut();
            let next = step_ui_scale(st.config.ui_scale, delta);
            update_ui_scale(weak.upgrade(), &mut st, next);
        });
    }
    {
        let weak = app.as_weak();
        let state_c = state.clone();
        app.on_ui_scale_set(move |scale| {
            let mut st = state_c.borrow_mut();
            update_ui_scale(weak.upgrade(), &mut st, scale);
        });
    }
    {
        let weak = app.as_weak();
        let state_c = state.clone();
        app.on_auto_update_toggled(move |val| {
            let mut st = state_c.borrow_mut();
            st.config.yt_dlp_auto_update = val;
            let _ = st.config.save();
            if let Some(app) = weak.upgrade() {
                app.set_status_text(i18n::strings(st.lang).msg_settings_saved.into());
            }
        });
    }
    {
        let weak = app.as_weak();
        let state_c = state.clone();
        let rt_c = rt_handle.clone();
        let client_c = http_client.clone();
        app.on_check_ytdlp_updates(move || {
            spawn_ytdlp_check_and_optional_auto_update(
                &rt_c,
                client_c.clone(),
                weak.clone(),
                state_c.clone(),
                false,
            );
        });
    }
    {
        let weak = app.as_weak();
        let state_c = state.clone();
        let rt_c = rt_handle.clone();
        let client_c = http_client.clone();
        app.on_update_ytdlp_latest(move || {
            let (latest_opt, active_busy) = {
                let mut st = state_c.borrow_mut();
                if st.ytdlp_busy {
                    return;
                }
                st.ytdlp_busy = true;
                (st.latest_release.clone(), false)
            };
            let _ = active_busy;
            if let Some(app) = weak.upgrade() {
                refresh_settings_ui(&app, &state_c.borrow());
            }

            let weak_cb = weak.clone();
            let client_task = client_c.clone();
            rt_c.spawn(async move {
                let release = match latest_opt {
                    Some(r) => Ok(r),
                    None => tools::fetch_latest_yt_dlp_release(&client_task).await,
                };
                let result = match release {
                    Ok(rel) => {
                        let tag = rel.tag.clone();
                        match tools::install_yt_dlp_release(&client_task, &tag, &rel.download_url).await
                        {
                            Ok(_) => {
                                let status = tools::probe_tool_status_async(Some(&tag)).await;
                                Ok((rel, status))
                            }
                            Err(e) => Err(e),
                        }
                    }
                    Err(e) => Err(e),
                };

                let _ = slint::invoke_from_event_loop(move || {
                    with_ui_state(
                        |app_opt, st| {
                            st.ytdlp_busy = false;
                            let s = i18n::strings(st.lang);
                            match result {
                                Ok((rel, status)) => {
                                    let tag = rel.tag.clone();
                                    st.latest_release = Some(rel);
                                    st.tool_status = status;
                                    st.config.active_yt_dlp_version = Some(tag);
                                    st.config.pinned_yt_dlp_version = None;
                                    let _ = st.config.save();
                                    if let Some(app) = &app_opt {
                                        app.set_status_text(s.msg_ytdlp_updated.into());
                                    }
                                }
                                Err(err) => {
                                    if let Some(app) = &app_opt {
                                        app.set_status_text(err.into());
                                    }
                                }
                            }
                            if let Some(app) = app_opt {
                                refresh_settings_ui(&app, st);
                            }
                        },
                        &weak_cb,
                    );
                });
            });
        });
    }
    {
        let weak = app.as_weak();
        let state_c = state.clone();
        let rt_c = rt_handle.clone();
        let client_c = http_client.clone();
        app.on_activate_ytdlp_version(move |tag_raw| {
            let tag = tag_raw.to_string();
            let download_url = {
                let mut st = state_c.borrow_mut();
                if st.ytdlp_busy {
                    return;
                }
                st.ytdlp_busy = true;
                st.remote_releases
                    .iter()
                    .find(|r| r.tag == tag)
                    .map(|r| r.download_url.clone())
                    .unwrap_or_default()
            };
            if let Some(app) = weak.upgrade() {
                refresh_settings_ui(&app, &state_c.borrow());
            }

            let weak_cb = weak.clone();
            let client_task = client_c.clone();
            rt_c.spawn(async move {
                let need_download = tools::yt_dlp_exe_for_tag(&tag)
                    .map(|p| !p.is_file())
                    .unwrap_or(true);
                let install_res = if need_download {
                    if download_url.is_empty() {
                        Err(format!("No download URL available for yt-dlp {tag}"))
                    } else {
                        tools::install_yt_dlp_release(&client_task, &tag, &download_url)
                            .await
                            .map(|_| ())
                    }
                } else {
                    Ok(())
                };

                let status_after = match install_res {
                    Ok(()) => Ok(tools::probe_tool_status_async(Some(&tag)).await),
                    Err(e) => Err(e),
                };

                let _ = slint::invoke_from_event_loop(move || {
                    with_ui_state(
                        |app_opt, st| {
                            st.ytdlp_busy = false;
                            let s = i18n::strings(st.lang);
                            match status_after {
                                Ok(status) => {
                                    st.tool_status = status;
                                    st.config.active_yt_dlp_version = Some(tag.clone());
                                    let reference_latest = st
                                        .latest_release
                                        .as_ref()
                                        .map(|lat| lat.tag.clone())
                                        .or_else(|| {
                                            tools::list_installed_yt_dlp_versions()
                                                .into_iter()
                                                .next()
                                        });
                                    let is_older_than_ref =
                                        reference_latest.as_deref().is_some_and(|ref_tag| {
                                            tools::compare_version_tags(&tag, ref_tag)
                                                == Ordering::Less
                                        });
                                    let preserve_offline_pin = st.latest_release.is_none()
                                        && reference_latest.as_deref() == Some(tag.as_str())
                                        && st.config.pinned_yt_dlp_version.as_deref()
                                            == Some(tag.as_str());
                                    st.config.pinned_yt_dlp_version =
                                        if is_older_than_ref || preserve_offline_pin {
                                            Some(tag.clone())
                                        } else {
                                            None
                                        };
                                    let _ = st.config.save();
                                    if let Some(app) = &app_opt {
                                        app.set_status_text(
                                            format!("{} ({tag})", s.msg_ytdlp_switched).into(),
                                        );
                                    }
                                }
                                Err(err) => {
                                    if let Some(app) = &app_opt {
                                        app.set_status_text(err.into());
                                    }
                                }
                            }
                            if let Some(app) = app_opt {
                                refresh_settings_ui(&app, st);
                            }
                        },
                        &weak_cb,
                    );
                });
            });
        });
    }
    {
        let weak = app.as_weak();
        let state_c = state.clone();
        let rt_c = rt_handle.clone();
        let client_c = http_client.clone();
        app.on_install_repair_deno(move || {
            let active_ver = {
                let mut st = state_c.borrow_mut();
                if st.deno_busy {
                    return;
                }
                st.deno_busy = true;
                st.config.active_yt_dlp_version.clone()
            };
            if let Some(app) = weak.upgrade() {
                refresh_settings_ui(&app, &state_c.borrow());
            }

            let weak_cb = weak.clone();
            let client_task = client_c.clone();
            rt_c.spawn(async move {
                let res = tools::ensure_deno_installed(&client_task).await;
                let status = tools::probe_tool_status_async(active_ver.as_deref()).await;
                let _ = slint::invoke_from_event_loop(move || {
                    with_ui_state(
                        |app_opt, st| {
                            st.deno_busy = false;
                            st.tool_status = status;
                            let s = i18n::strings(st.lang);
                            if let Some(app) = app_opt {
                                match res {
                                    Ok(_) => app.set_status_text(s.msg_deno_installed.into()),
                                    Err(err) => app.set_status_text(err.into()),
                                }
                                refresh_settings_ui(&app, st);
                            }
                        },
                        &weak_cb,
                    );
                });
            });
        });
    }

    app.run()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn format_badge_label_renders_compact_pills() {
        let mp4_best = QueueItem::with_options(1, "u", "t", OutputFormat::Mp4, None, "");
        assert_eq!(format_badge_label(&mp4_best), "MP4");

        let mp4_1080 = QueueItem::with_options(
            2,
            "u",
            "t",
            OutputFormat::Mp4,
            Some(1080),
            "FHD (1080P) — 1080p [avc1]",
        );
        assert_eq!(format_badge_label(&mp4_1080), "MP4 · 1080p");

        let mkv_4k = QueueItem::with_options(
            3,
            "u",
            "t",
            OutputFormat::Mkv,
            Some(2160),
            "4K — 2160p [vp09]",
        );
        assert_eq!(format_badge_label(&mkv_4k), "MKV · 2160p");

        let mp3 = QueueItem::with_options(4, "u", "t", OutputFormat::Mp3, Some(1080), "1080p");
        assert_eq!(format_badge_label(&mp3), "MP3");
    }

    #[test]
    fn step_ui_scale_snaps_and_clamps_to_bounds() {
        assert!((step_ui_scale(1.0, 0.05) - 1.05).abs() < 1e-6);
        assert!((step_ui_scale(1.05, 0.05) - 1.10).abs() < 1e-6);
        assert!((step_ui_scale(1.0, -0.05) - 0.95).abs() < 1e-6);
        assert!((step_ui_scale(0.80, -0.05) - 0.80).abs() < 1e-6);
        assert!((step_ui_scale(1.50, 0.05) - 1.50).abs() < 1e-6);
    }
}
