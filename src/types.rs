use serde::{Deserialize, Serialize};
use std::fmt;
use std::path::PathBuf;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum OutputFormat {
    #[default]
    Mp4,
    Mkv,
    Webm,
    Mp3,
}

impl OutputFormat {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Mp4 => "mp4",
            Self::Mkv => "mkv",
            Self::Webm => "webm",
            Self::Mp3 => "mp3",
        }
    }

    pub fn is_audio_only(self) -> bool {
        matches!(self, Self::Mp3)
    }

    pub fn all() -> &'static [OutputFormat] {
        &[Self::Mp4, Self::Mkv, Self::Webm, Self::Mp3]
    }
}

impl fmt::Display for OutputFormat {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum CookieBrowser {
    #[default]
    None,
    Chrome,
    Edge,
    Firefox,
    Brave,
    Opera,
    Vivaldi,
    Safari,
}

impl CookieBrowser {
    pub fn yt_dlp_arg(self) -> Option<&'static str> {
        match self {
            Self::None => None,
            Self::Chrome => Some("chrome"),
            Self::Edge => Some("edge"),
            Self::Firefox => Some("firefox"),
            Self::Brave => Some("brave"),
            Self::Opera => Some("opera"),
            Self::Vivaldi => Some("vivaldi"),
            Self::Safari => Some("safari"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum DownloadStage {
    #[default]
    Waiting,
    VideoDownload,
    AudioDownload,
    Merging,
    Mp3Download,
    Done,
    Error,
    Cancelled,
}

impl DownloadStage {
    pub fn is_active(self) -> bool {
        matches!(
            self,
            Self::VideoDownload | Self::AudioDownload | Self::Merging | Self::Mp3Download
        )
    }

    pub fn is_terminal(self) -> bool {
        matches!(self, Self::Done | Self::Error | Self::Cancelled)
    }

    pub fn weights(self) -> (f32, f32) {
        match self {
            Self::VideoDownload => (0.0, 0.40),
            Self::AudioDownload => (0.40, 0.80),
            Self::Merging => (0.80, 1.00),
            Self::Mp3Download => (0.0, 0.90),
            Self::Done => (1.0, 1.0),
            Self::Waiting | Self::Error | Self::Cancelled => (0.0, 0.0),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VideoFormatInfo {
    pub height: Option<u32>,
    pub fps: Option<f64>,
    pub vcodec: Option<String>,
    pub tbr: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ResolutionOption {
    pub label: String,
    pub height: Option<u32>,
    pub fps: Option<f64>,
    pub vcodec: Option<String>,
    pub tbr: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VideoInfo {
    pub id: String,
    pub title: String,
    pub channel: String,
    pub duration_secs: Option<u64>,
    pub view_count: Option<u64>,
    pub thumbnail_url: Option<String>,
    pub formats: Vec<VideoFormatInfo>,
    pub resolutions: Vec<ResolutionOption>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlaylistEntry {
    pub id: String,
    pub url: String,
    pub title: String,
    pub duration_secs: Option<u64>,
    pub checked: bool,
}

#[derive(Debug, Clone)]
pub struct QueueItem {
    pub id: u64,
    pub url: String,
    pub title: String,
    pub output_format: OutputFormat,
    pub max_height: Option<u32>,
    pub resolution_label: String,
    pub checked: bool,
    pub stage: DownloadStage,
    pub stage_progress: f32,
    pub overall_progress: f32,
    pub speed: String,
    pub downloaded_size: String,
    pub total_size: String,
    pub error_msg: String,
    pub download_pass: u8,
    pub conflict_detected: bool,
    pub output_path: Option<PathBuf>,
}

impl QueueItem {
    pub fn new(id: u64, url: impl Into<String>, title: impl Into<String>) -> Self {
        Self {
            id,
            url: url.into(),
            title: title.into(),
            output_format: OutputFormat::Mp4,
            max_height: None,
            resolution_label: String::new(),
            checked: false,
            stage: DownloadStage::Waiting,
            stage_progress: 0.0,
            overall_progress: 0.0,
            speed: String::new(),
            downloaded_size: String::new(),
            total_size: String::new(),
            error_msg: String::new(),
            download_pass: 0,
            conflict_detected: false,
            output_path: None,
        }
    }

    pub fn with_options(
        id: u64,
        url: impl Into<String>,
        title: impl Into<String>,
        output_format: OutputFormat,
        max_height: Option<u32>,
        resolution_label: impl Into<String>,
    ) -> Self {
        let mut item = Self::new(id, url, title);
        item.output_format = output_format;
        item.max_height = max_height;
        item.resolution_label = resolution_label.into();
        item
    }

    pub fn reset_for_retry(&mut self) {
        self.stage = DownloadStage::Waiting;
        self.stage_progress = 0.0;
        self.overall_progress = 0.0;
        self.speed.clear();
        self.downloaded_size.clear();
        self.total_size.clear();
        self.error_msg.clear();
        self.download_pass = 0;
        self.conflict_detected = false;
        self.output_path = None;
    }
}

#[derive(Debug, Clone, Default)]
pub struct ToolStatus {
    pub yt_dlp_path: Option<PathBuf>,
    pub yt_dlp_version: Option<String>,
    pub deno_path: Option<PathBuf>,
    pub deno_version: Option<String>,
    pub ffmpeg_path: Option<PathBuf>,
}

#[derive(Debug, Clone)]
pub struct DownloadOptions {
    pub output_format: OutputFormat,
    pub max_height: Option<u32>,
    pub save_dir: PathBuf,
    pub cookie_browser: CookieBrowser,
    pub parallel_workers: usize,
}

#[derive(Debug, Clone)]
pub enum UiEvent {
    AnalyzeFinished(Result<VideoInfo, String>),
    ThumbnailLoaded(Vec<u8>),
    PlaylistLoaded(Result<Vec<PlaylistEntry>, String>),
    QueueItemUpdated(QueueItem),
    AllDownloadsFinished {
        log_path: Option<PathBuf>,
    },
    ToolStatusUpdated(ToolStatus),
    StatusMessage(String),
}
