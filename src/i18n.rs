use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum Language {
    #[default]
    Ko,
    En,
}

impl Language {
    pub fn code(self) -> &'static str {
        match self {
            Self::Ko => "ko",
            Self::En => "en",
        }
    }

    pub fn display_name(self) -> &'static str {
        match self {
            Self::Ko => "한국어",
            Self::En => "English",
        }
    }
}

/// Detect the preferred UI language from the OS locale.
pub fn detect_system_language() -> Language {
    #[cfg(target_os = "windows")]
    {
        // Primary language ID 0x12 is LANG_KOREAN.
        let lang_id = unsafe { windows_sys::Win32::Globalization::GetUserDefaultUILanguage() };
        if (lang_id & 0x03FF) == 0x12 {
            return Language::Ko;
        }
        Language::En
    }

    #[cfg(not(target_os = "windows"))]
    {
        Language::En
    }
}

pub fn app_title(lang: Language) -> &'static str {
    strings(lang).window_title
}

#[derive(Debug, Clone, Copy)]
pub struct UiStrings {
    // Window & Header & Navigation
    pub window_title: &'static str,
    pub app_title: &'static str,
    pub app_subtitle: &'static str,
    pub nav_downloader: &'static str,
    pub nav_settings: &'static str,
    pub badge_update_available: &'static str,
    pub badge_updating: &'static str,

    // URL Bar & Primary Actions
    pub url_label: &'static str,
    pub url_placeholder: &'static str,
    pub btn_analyze: &'static str,
    pub btn_analyzing: &'static str,
    pub btn_download: &'static str,
    pub btn_cancel: &'static str,

    // Info Card
    pub info_card_title: &'static str,
    pub no_video_analyzed: &'static str,
    pub best_resolution_prefix: &'static str,
    pub resolutions_count_suffix: &'static str,
    pub no_formats_available: &'static str,
    pub label_views: &'static str,
    pub label_channel: &'static str,
    pub label_duration: &'static str,

    // Options Card
    pub options_card_title: &'static str,
    pub label_resolution: &'static str,
    pub best_quality: &'static str,
    pub label_output_format: &'static str,
    pub label_save_folder: &'static str,
    pub btn_change: &'static str,
    pub btn_open_folder: &'static str,
    pub label_cookies: &'static str,
    pub no_cookies: &'static str,
    pub label_parallel_workers: &'static str,
    pub label_cpu_cores: &'static str,

    // Queue Section
    pub queue_title: &'static str,
    pub queue_count_unit: &'static str,
    pub btn_add: &'static str,
    pub btn_add_multiple: &'static str,
    pub btn_playlist: &'static str,
    pub btn_remove_selected: &'static str,
    pub btn_remove_done: &'static str,
    pub btn_retry_errors: &'static str,
    pub btn_clear_all: &'static str,
    pub btn_retry: &'static str,
    pub queue_empty_hint: &'static str,

    // Queue Stages
    pub stage_waiting: &'static str,
    pub stage_video_download: &'static str,
    pub stage_audio_download: &'static str,
    pub stage_merging: &'static str,
    pub stage_mp3_download: &'static str,
    pub stage_done: &'static str,
    pub stage_error: &'static str,
    pub stage_cancelled: &'static str,

    // Progress Section
    pub progress_title: &'static str,
    pub label_step_progress: &'static str,
    pub label_overall_progress: &'static str,
    pub label_speed: &'static str,
    pub label_status: &'static str,
    pub status_ready: &'static str,
    pub active_downloads_label: &'static str,
    pub completed_label: &'static str,

    // Add Multiple Modal
    pub modal_add_multiple_title: &'static str,
    pub modal_add_multiple_instructions: &'static str,
    pub modal_add_multiple_placeholder: &'static str,
    pub btn_modal_add: &'static str,
    pub btn_modal_cancel: &'static str,

    // Playlist Modal
    pub modal_playlist_title: &'static str,
    pub modal_playlist_placeholder: &'static str,
    pub btn_fetch: &'static str,
    pub btn_fetching: &'static str,
    pub btn_select_all: &'static str,
    pub btn_deselect_all: &'static str,
    pub btn_select_missing: &'static str,
    pub btn_add_selected: &'static str,
    pub playlist_item_count: &'static str,
    pub playlist_selected_count: &'static str,

    // Settings Page
    pub settings_title: &'static str,
    pub settings_language_title: &'static str,
    pub settings_language_ko: &'static str,
    pub settings_language_en: &'static str,
    pub settings_language_hint: &'static str,
    pub settings_appearance_title: &'static str,
    pub settings_theme_dark: &'static str,
    pub settings_theme_light: &'static str,
    pub settings_ui_scale_title: &'static str,
    pub settings_ui_scale_hint: &'static str,
    pub btn_reset_scale: &'static str,
    pub settings_folder_title: &'static str,
    pub settings_folder_hint: &'static str,
    pub settings_ytdlp_title: &'static str,
    pub ytdlp_current_version: &'static str,
    pub ytdlp_latest_version: &'static str,
    pub ytdlp_auto_update: &'static str,
    pub btn_check_updates: &'static str,
    pub btn_update_to_latest: &'static str,
    pub ytdlp_versions_list_title: &'static str,
    pub btn_activate_rollback: &'static str,
    pub ytdlp_active: &'static str,
    pub ytdlp_pinned_rollback: &'static str,
    pub ytdlp_installed: &'static str,
    pub ytdlp_checking: &'static str,
    pub ytdlp_up_to_date: &'static str,
    pub ytdlp_update_available: &'static str,
    pub ytdlp_not_installed: &'static str,
    pub settings_runtime_title: &'static str,
    pub runtime_ffmpeg_embedded: &'static str,
    pub runtime_deno_js: &'static str,
    pub runtime_ready: &'static str,
    pub runtime_downloading: &'static str,
    pub runtime_missing: &'static str,
    pub btn_install_repair: &'static str,

    // Common Status & Error Messages
    pub msg_enter_url: &'static str,
    pub msg_queue_empty: &'static str,
    pub msg_tools_initializing: &'static str,
    pub msg_downloads_complete: &'static str,
    pub msg_cancelled: &'static str,
    pub msg_downloading: &'static str,
    pub msg_analyzing: &'static str,
    pub msg_analysis_failed: &'static str,
    pub msg_playlist_empty: &'static str,
    pub msg_no_items_selected: &'static str,
    pub msg_ytdlp_missing: &'static str,
    pub msg_deno_missing: &'static str,
    pub msg_ffmpeg_missing: &'static str,
    pub msg_added_to_queue: &'static str,
    pub msg_settings_saved: &'static str,
    pub msg_update_check_failed: &'static str,
    pub msg_ytdlp_updated: &'static str,
    pub msg_ytdlp_switched: &'static str,
    pub msg_deno_installed: &'static str,
    pub msg_ffmpeg_repaired: &'static str,
}

pub static KO_STRINGS: UiStrings = UiStrings {
    window_title: "YouTube Downloader — High Resolution",
    app_title: "YouTube Downloader",
    app_subtitle: "고해상도 다운로드 · 1440P / 4K / 8K 지원",
    nav_downloader: "다운로더",
    nav_settings: "설정",
    badge_update_available: "업데이트 가능",
    badge_updating: "업데이트 중…",

    url_label: "영상 URL",
    url_placeholder: "https://www.youtube.com/watch?v=...",
    btn_analyze: "분석",
    btn_analyzing: "분석 중…",
    btn_download: "다운로드",
    btn_cancel: "중단",

    info_card_title: "영상 정보",
    no_video_analyzed: "아직 분석된 영상이 없습니다",
    best_resolution_prefix: "최고 해상도:",
    resolutions_count_suffix: "개 해상도",
    no_formats_available: "사용 가능한 형식 없음",
    label_views: "조회수",
    label_channel: "채널",
    label_duration: "길이",

    options_card_title: "다운로드 옵션",
    label_resolution: "해상도",
    best_quality: "최고 해상도",
    label_output_format: "출력 형식",
    label_save_folder: "저장 폴더",
    btn_change: "변경",
    btn_open_folder: "폴더 열기",
    label_cookies: "쿠키",
    no_cookies: "사용 안 함",
    label_parallel_workers: "동시 작업 수",
    label_cpu_cores: "CPU 코어",

    queue_title: "다운로드 대기열",
    queue_count_unit: "개",
    btn_add: "+ 추가",
    btn_add_multiple: "+ 여러 개 추가",
    btn_playlist: "+ 플레이리스트",
    btn_remove_selected: "선택 삭제",
    btn_remove_done: "완료 제거",
    btn_retry_errors: "오류 재시도",
    btn_clear_all: "전체 삭제",
    btn_retry: "재시도",
    queue_empty_hint: "대기열이 비어 있습니다. URL을 입력해 추가하세요.",

    stage_waiting: "대기 중",
    stage_video_download: "영상 다운로드",
    stage_audio_download: "오디오 다운로드",
    stage_merging: "병합 중",
    stage_mp3_download: "MP3 다운로드",
    stage_done: "완료",
    stage_error: "오류",
    stage_cancelled: "취소됨",

    progress_title: "진행 상태",
    label_step_progress: "단계 진행률",
    label_overall_progress: "전체 진행률",
    label_speed: "속도",
    label_status: "상태",
    status_ready: "준비 완료",
    active_downloads_label: "동시 다운로드 중",
    completed_label: "완료",

    modal_add_multiple_title: "여러 URL 추가",
    modal_add_multiple_instructions: "다운로드할 유튜브 URL을 한 줄에 하나씩 입력하세요.",
    modal_add_multiple_placeholder: "https://www.youtube.com/watch?v=...\nhttps://youtu.be/...",
    btn_modal_add: "추가",
    btn_modal_cancel: "취소",

    modal_playlist_title: "플레이리스트에서 추가",
    modal_playlist_placeholder: "https://www.youtube.com/playlist?list=...",
    btn_fetch: "불러오기",
    btn_fetching: "불러오는 중…",
    btn_select_all: "전체 선택",
    btn_deselect_all: "전체 해제",
    btn_select_missing: "누락된 항목만 선택",
    btn_add_selected: "선택 항목 추가",
    playlist_item_count: "항목 수",
    playlist_selected_count: "선택됨",

    settings_title: "설정",
    settings_language_title: "언어",
    settings_language_ko: "한국어",
    settings_language_en: "English",
    settings_language_hint: "즉시 적용되며 자동으로 저장됩니다.",
    settings_appearance_title: "화면 테마",
    settings_theme_dark: "Fluent 다크",
    settings_theme_light: "Fluent 라이트",
    settings_ui_scale_title: "UI 크기 / 글꼴 크기",
    settings_ui_scale_hint: "텍스트와 요소 크기를 조절합니다 (80%~150%). 즉시 적용되며 자동 저장됩니다.",
    btn_reset_scale: "100% 초기화",
    settings_folder_title: "기본 / 최근 다운로드 폴더",
    settings_folder_hint: "마지막으로 선택한 폴더가 기본 경로로 저장됩니다.",
    settings_ytdlp_title: "yt-dlp 버전 관리",
    ytdlp_current_version: "현재 버전",
    ytdlp_latest_version: "최신 버전",
    ytdlp_auto_update: "시작 시 자동 업데이트",
    btn_check_updates: "업데이트 확인",
    btn_update_to_latest: "최신 버전으로 업데이트",
    ytdlp_versions_list_title: "설치된 버전 및 사용 가능한 버전",
    btn_activate_rollback: "적용 / 롤백",
    ytdlp_active: "사용 중",
    ytdlp_pinned_rollback: "고정됨 (롤백)",
    ytdlp_installed: "설치됨",
    ytdlp_checking: "확인 중…",
    ytdlp_up_to_date: "최신 상태",
    ytdlp_update_available: "업데이트 가능",
    ytdlp_not_installed: "미설치",
    settings_runtime_title: "런타임 구성 요소",
    runtime_ffmpeg_embedded: "FFmpeg (내장)",
    runtime_deno_js: "Deno JS 런타임",
    runtime_ready: "준비됨",
    runtime_downloading: "다운로드 중…",
    runtime_missing: "미설치",
    btn_install_repair: "설치 / 복구",

    msg_enter_url: "URL을 입력해 주세요.",
    msg_queue_empty: "대기열이 비어 있습니다.",
    msg_tools_initializing: "도구를 초기화하는 중입니다…",
    msg_downloads_complete: "다운로드가 완료되었습니다.",
    msg_cancelled: "취소되었습니다.",
    msg_downloading: "다운로드 중…",
    msg_analyzing: "영상 정보를 분석하는 중…",
    msg_analysis_failed: "영상 분석에 실패했습니다.",
    msg_playlist_empty: "플레이리스트에서 영상을 찾지 못했습니다.",
    msg_no_items_selected: "선택된 항목이 없습니다.",
    msg_ytdlp_missing: "yt-dlp가 없습니다. 설정에서 설치해 주세요.",
    msg_deno_missing: "Deno JS 런타임이 없습니다. 설정에서 설치해 주세요.",
    msg_ffmpeg_missing: "FFmpeg를 사용할 수 없습니다. 설정에서 복구해 주세요.",
    msg_added_to_queue: "대기열에 추가되었습니다.",
    msg_settings_saved: "설정이 저장되었습니다.",
    msg_update_check_failed: "업데이트 확인에 실패했습니다.",
    msg_ytdlp_updated: "yt-dlp를 최신 버전으로 업데이트했습니다.",
    msg_ytdlp_switched: "yt-dlp 버전을 전환했습니다.",
    msg_deno_installed: "Deno JS 런타임이 설치되었습니다.",
    msg_ffmpeg_repaired: "FFmpeg가 복구되었습니다.",
};

pub static EN_STRINGS: UiStrings = UiStrings {
    window_title: "YouTube Downloader — High Resolution",
    app_title: "YouTube Downloader",
    app_subtitle: "High-Resolution · 1440P / 4K / 8K Support",
    nav_downloader: "Downloader",
    nav_settings: "Settings",
    badge_update_available: "Update available",
    badge_updating: "Updating…",

    url_label: "Video URL",
    url_placeholder: "https://www.youtube.com/watch?v=...",
    btn_analyze: "Analyze",
    btn_analyzing: "Analyzing…",
    btn_download: "Download",
    btn_cancel: "Cancel",

    info_card_title: "Video Info",
    no_video_analyzed: "No video analyzed yet",
    best_resolution_prefix: "Best resolution:",
    resolutions_count_suffix: "resolutions",
    no_formats_available: "No formats available",
    label_views: "Views",
    label_channel: "Channel",
    label_duration: "Duration",

    options_card_title: "Download Options",
    label_resolution: "Resolution",
    best_quality: "Best Quality",
    label_output_format: "Output Format",
    label_save_folder: "Save Folder",
    btn_change: "Change",
    btn_open_folder: "Open Folder",
    label_cookies: "Cookies",
    no_cookies: "No Cookies",
    label_parallel_workers: "Parallel Workers",
    label_cpu_cores: "CPU Cores",

    queue_title: "Download Queue",
    queue_count_unit: "items",
    btn_add: "+ Add",
    btn_add_multiple: "+ Add Multiple",
    btn_playlist: "+ Playlist",
    btn_remove_selected: "Remove Selected",
    btn_remove_done: "Remove Done",
    btn_retry_errors: "Retry Errors",
    btn_clear_all: "Clear All",
    btn_retry: "Retry",
    queue_empty_hint: "Queue is empty. Enter a URL and add it to begin.",

    stage_waiting: "Waiting",
    stage_video_download: "Video Download",
    stage_audio_download: "Audio Download",
    stage_merging: "Merging",
    stage_mp3_download: "MP3 Download",
    stage_done: "Done",
    stage_error: "Error",
    stage_cancelled: "Cancelled",

    progress_title: "Progress",
    label_step_progress: "Step Progress",
    label_overall_progress: "Overall Progress",
    label_speed: "Speed",
    label_status: "Status",
    status_ready: "Ready",
    active_downloads_label: "active downloads",
    completed_label: "Done",

    modal_add_multiple_title: "Add Multiple URLs",
    modal_add_multiple_instructions: "Enter one YouTube URL per line to add to the queue.",
    modal_add_multiple_placeholder: "https://www.youtube.com/watch?v=...\nhttps://youtu.be/...",
    btn_modal_add: "Add",
    btn_modal_cancel: "Cancel",

    modal_playlist_title: "Add from Playlist",
    modal_playlist_placeholder: "https://www.youtube.com/playlist?list=...",
    btn_fetch: "Fetch",
    btn_fetching: "Fetching…",
    btn_select_all: "Select All",
    btn_deselect_all: "Deselect All",
    btn_select_missing: "Select Missing",
    btn_add_selected: "Add Selected",
    playlist_item_count: "Items",
    playlist_selected_count: "Selected",

    settings_title: "Settings",
    settings_language_title: "Language",
    settings_language_ko: "한국어",
    settings_language_en: "English",
    settings_language_hint: "Immediate apply & saved",
    settings_appearance_title: "Appearance",
    settings_theme_dark: "Fluent Dark",
    settings_theme_light: "Fluent Light",
    settings_ui_scale_title: "UI Scale / Font Size",
    settings_ui_scale_hint: "Adjust text and control sizes (80%–150%). Applies immediately and saves automatically.",
    btn_reset_scale: "100% Reset",
    settings_folder_title: "Default / Recent Download Folder",
    settings_folder_hint: "Your most recently selected folder is remembered automatically.",
    settings_ytdlp_title: "yt-dlp Management",
    ytdlp_current_version: "Current Version",
    ytdlp_latest_version: "Latest Version",
    ytdlp_auto_update: "Auto-update on startup",
    btn_check_updates: "Check Updates",
    btn_update_to_latest: "Update to Latest",
    ytdlp_versions_list_title: "Installed & Available Versions",
    btn_activate_rollback: "Activate / Rollback",
    ytdlp_active: "Active",
    ytdlp_pinned_rollback: "Pinned (Rollback)",
    ytdlp_installed: "Installed",
    ytdlp_checking: "Checking…",
    ytdlp_up_to_date: "Up to date",
    ytdlp_update_available: "Update available",
    ytdlp_not_installed: "Not installed",
    settings_runtime_title: "Runtime Dependencies",
    runtime_ffmpeg_embedded: "FFmpeg (Embedded)",
    runtime_deno_js: "Deno JS Runtime",
    runtime_ready: "Ready",
    runtime_downloading: "Downloading…",
    runtime_missing: "Missing",
    btn_install_repair: "Install / Repair",

    msg_enter_url: "Enter a URL",
    msg_queue_empty: "Queue is empty",
    msg_tools_initializing: "Tools initializing...",
    msg_downloads_complete: "Downloads complete",
    msg_cancelled: "Cancelled",
    msg_downloading: "Downloading...",
    msg_analyzing: "Analyzing video...",
    msg_analysis_failed: "Video analysis failed",
    msg_playlist_empty: "No items found in playlist",
    msg_no_items_selected: "No items selected",
    msg_ytdlp_missing: "yt-dlp not found. Please install it in Settings.",
    msg_deno_missing: "Deno JS runtime not found. Please install it in Settings.",
    msg_ffmpeg_missing: "FFmpeg is unavailable. Please repair it in Settings.",
    msg_added_to_queue: "Added to queue",
    msg_settings_saved: "Settings saved",
    msg_update_check_failed: "Failed to check for updates",
    msg_ytdlp_updated: "yt-dlp updated to latest",
    msg_ytdlp_switched: "yt-dlp version switched",
    msg_deno_installed: "Deno JS runtime installed",
    msg_ffmpeg_repaired: "FFmpeg repaired",
};

pub fn strings(lang: Language) -> &'static UiStrings {
    match lang {
        Language::Ko => &KO_STRINGS,
        Language::En => &EN_STRINGS,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strings_returns_valid_non_empty_entries() {
        for lang in [Language::Ko, Language::En] {
            let s = strings(lang);
            assert!(!s.app_title.is_empty());
            assert!(!s.nav_downloader.is_empty());
            assert!(!s.nav_settings.is_empty());
            assert!(!s.best_quality.is_empty());
            assert!(!s.no_cookies.is_empty());
            assert!(!s.msg_enter_url.is_empty());
            assert!(!s.settings_ui_scale_title.is_empty());
            assert!(!s.settings_ui_scale_hint.is_empty());
            assert!(!s.btn_reset_scale.is_empty());
        }
        assert_eq!(strings(Language::Ko).best_quality, "최고 해상도");
        assert_eq!(strings(Language::Ko).no_cookies, "사용 안 함");
        assert_eq!(strings(Language::En).best_quality, "Best Quality");
    }
}
