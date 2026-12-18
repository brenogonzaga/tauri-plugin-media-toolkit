use serde::{Deserialize, Serialize};

/// Plugin configuration, read from `plugins.media-toolkit` in `tauri.conf.json`.
///
/// ```json
/// { "plugins": { "media-toolkit": {
///     "writeScope": ["$APPDATA", "$TEMP"],
///     "cacheMaxAgeHours": 6
/// } } }
/// ```
#[derive(Debug, Default, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Config {
    /// Directories the plugin may write output files into.
    ///
    /// Absent or empty means unrestricted, which is the default so existing
    /// callers keep working. Setting it confines every `trim`/`convert`/
    /// `extractAudio` output to the listed roots.
    #[serde(default)]
    pub write_scope: Vec<std::path::PathBuf>,
    /// Age in hours after which `cleanupCache()` deletes a cached file.
    /// Defaults to 24.
    #[serde(default)]
    pub cache_max_age_hours: Option<u64>,
}

/// Media type
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum MediaType {
    Audio,
    Video,
    Unknown,
}

/// Output format for conversion/trim
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum OutputFormat {
    Mp3,
    Mp4,
    Wav,
    Aac,
    M4a,
    Aiff,
    Caf,
    Webm,
    Ogg,
    Flac,
}

impl OutputFormat {
    pub fn extension(&self) -> &'static str {
        match self {
            OutputFormat::Mp3 => "mp3",
            OutputFormat::Mp4 => "mp4",
            OutputFormat::Wav => "wav",
            OutputFormat::Aac => "aac",
            OutputFormat::M4a => "m4a",
            OutputFormat::Aiff => "aiff",
            OutputFormat::Caf => "caf",
            OutputFormat::Webm => "webm",
            OutputFormat::Ogg => "ogg",
            OutputFormat::Flac => "flac",
        }
    }
}

/// Audio quality preset
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum AudioQuality {
    Low,
    #[default]
    Medium,
    High,
    Lossless,
}

impl AudioQuality {
    pub fn bitrate(&self) -> u32 {
        match self {
            AudioQuality::Low => 96_000,
            AudioQuality::Medium => 192_000,
            AudioQuality::High => 320_000,
            AudioQuality::Lossless => 0, // Use original
        }
    }
}

/// Video quality preset
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum VideoQuality {
    Low,
    #[default]
    Medium,
    High,
    Original,
}

/// Trim configuration
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrimConfig {
    /// Input file path
    pub input_path: String,
    /// Output file path; the extension is added unless already there
    pub output_path: String,
    /// Start time in milliseconds
    pub start_ms: u64,
    /// End time in milliseconds
    pub end_ms: u64,
    /// Output format (optional, defaults to same as input)
    pub format: Option<OutputFormat>,
    /// Audio quality (for audio output)
    pub audio_quality: Option<AudioQuality>,
    /// Video quality (for video output)
    pub video_quality: Option<VideoQuality>,
    /// Whether to copy the streams instead of re-encoding them
    #[serde(default)]
    pub preserve_quality: bool,
}

/// Convert configuration
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConvertConfig {
    /// Input file path
    pub input_path: String,
    /// Output file path; the extension is added unless already there
    pub output_path: String,
    /// Output format
    pub format: OutputFormat,
    /// Audio quality
    pub audio_quality: Option<AudioQuality>,
    /// Video quality
    pub video_quality: Option<VideoQuality>,
}

/// Extract audio configuration
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExtractAudioConfig {
    /// Input video file path
    pub input_path: String,
    /// Output audio file path; the extension is added unless already there
    pub output_path: String,
    /// Output format
    pub format: OutputFormat,
    /// Audio quality
    pub audio_quality: Option<AudioQuality>,
}

/// Media information
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MediaInfo {
    /// File path
    pub path: String,
    /// Media type (audio/video)
    pub media_type: MediaType,
    /// Duration in milliseconds
    pub duration_ms: u64,
    /// File size in bytes
    pub file_size: u64,
    /// Format/container name
    pub format: String,
    /// Whether the file has audio stream
    pub has_audio: bool,
    /// Whether the file has video stream
    pub has_video: bool,
    /// Audio codec (if present)
    #[serde(skip_serializing_if = "Option::is_none")]
    pub audio_codec: Option<String>,
    /// Video codec (if present)
    #[serde(skip_serializing_if = "Option::is_none")]
    pub video_codec: Option<String>,
    /// Audio sample rate (if present)
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sample_rate: Option<u32>,
    /// Audio channels (if present)
    #[serde(skip_serializing_if = "Option::is_none")]
    pub channels: Option<u32>,
    /// Audio bitrate in bps (if present)
    #[serde(skip_serializing_if = "Option::is_none")]
    pub audio_bitrate: Option<u32>,
    /// Video width (if present)
    #[serde(skip_serializing_if = "Option::is_none")]
    pub width: Option<u32>,
    /// Video height (if present)
    #[serde(skip_serializing_if = "Option::is_none")]
    pub height: Option<u32>,
    /// Video frame rate (if present)
    #[serde(skip_serializing_if = "Option::is_none")]
    pub frame_rate: Option<f64>,
    /// Video bitrate in bps (if present)
    #[serde(skip_serializing_if = "Option::is_none")]
    pub video_bitrate: Option<u32>,
}

/// Operation result
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OperationResult {
    /// Whether the operation succeeded
    pub success: bool,
    /// Output file path
    pub output_path: String,
    /// Duration of output in milliseconds
    pub duration_ms: u64,
    /// File size in bytes
    pub file_size: u64,
    /// Set when the output is not quite what was asked for, saying how
    #[serde(skip_serializing_if = "Option::is_none")]
    pub warning: Option<String>,
}

/// Playback status.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlaybackStatus {
    /// Whether media is currently playing
    pub is_playing: bool,
    /// Whether playback is paused
    pub is_paused: bool,
    /// Current position in milliseconds
    pub current_position_ms: u64,
    /// Total duration in milliseconds
    pub duration_ms: u64,
    /// Current volume (0.0 to 1.0)
    pub volume: f32,
    /// Currently playing file
    #[serde(skip_serializing_if = "Option::is_none")]
    pub file_path: Option<String>,
}

/// Play configuration
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlayConfig {
    /// File path to play
    pub file_path: String,
    /// Start position in milliseconds (optional)
    pub start_ms: Option<u64>,
    /// Volume (0.0 to 1.0, defaults to the last one used)
    pub volume: Option<f32>,
    /// Whether to loop
    #[serde(default)]
    pub loop_playback: bool,
}

/// Seek configuration
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SeekConfig {
    /// Position to seek to in milliseconds
    pub position_ms: u64,
}

/// File selection result (iOS and Android)
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FileSelectionResult {
    /// Whether the selection succeeded
    pub success: bool,
    /// Path of the app's own copy of the selected file
    pub file_path: String,
}

/// Permission status response
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PermissionResponse {
    /// Whether permission is granted
    pub granted: bool,
    /// Whether permission can be requested (not permanently denied)
    pub can_request: bool,
}

/// Progress update emitted during trim/convert/extractAudio.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProgressEvent {
    /// Operation type: "trim", "convert", "extractAudio"
    pub operation: String,
    /// Progress percentage (0-100)
    pub progress: u32,
    /// Estimated time remaining in milliseconds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub estimated_time_ms: Option<u64>,
}

/// Emitted when playback finishes on its own, so the frontend does not have to
/// poll `getPlaybackStatus()` on a timer to notice the track is over.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlaybackEndedEvent {
    /// The file that just finished playing.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub file_path: Option<String>,
}

/// Cache cleanup result
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CleanupResult {
    /// Whether cleanup succeeded
    pub success: bool,
    /// Number of files deleted
    pub files_deleted: u32,
    /// Bytes freed
    pub bytes_freed: u64,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_media_type_serialization() {
        assert_eq!(
            serde_json::to_string(&MediaType::Audio).unwrap(),
            "\"audio\""
        );
        assert_eq!(
            serde_json::to_string(&MediaType::Video).unwrap(),
            "\"video\""
        );
        assert_eq!(
            serde_json::to_string(&MediaType::Unknown).unwrap(),
            "\"unknown\""
        );
    }

    #[test]
    fn test_media_type_deserialization() {
        assert_eq!(
            serde_json::from_str::<MediaType>("\"audio\"").unwrap(),
            MediaType::Audio
        );
        assert_eq!(
            serde_json::from_str::<MediaType>("\"video\"").unwrap(),
            MediaType::Video
        );
    }

    #[test]
    fn test_output_format_extension() {
        assert_eq!(OutputFormat::Mp3.extension(), "mp3");
        assert_eq!(OutputFormat::Mp4.extension(), "mp4");
        assert_eq!(OutputFormat::Wav.extension(), "wav");
        assert_eq!(OutputFormat::Flac.extension(), "flac");
    }

    #[test]
    fn test_audio_quality_bitrate() {
        assert_eq!(AudioQuality::Low.bitrate(), 96_000);
        assert_eq!(AudioQuality::Medium.bitrate(), 192_000);
        assert_eq!(AudioQuality::High.bitrate(), 320_000);
        assert_eq!(AudioQuality::Lossless.bitrate(), 0);
    }

    #[test]
    fn test_trim_config_deserialization() {
        let json = r#"{
            "inputPath": "/path/to/input.mp4",
            "outputPath": "/path/to/output",
            "startMs": 1000,
            "endMs": 5000
        }"#;

        let config: TrimConfig = serde_json::from_str(json).unwrap();
        assert_eq!(config.input_path, "/path/to/input.mp4");
        assert_eq!(config.output_path, "/path/to/output");
        assert_eq!(config.start_ms, 1000);
        assert_eq!(config.end_ms, 5000);
        assert!(config.format.is_none());
    }

    #[test]
    fn test_cleanup_result_matches_mobile_shape() {
        let json = r#"{
            "success": true,
            "filesDeleted": 3,
            "bytesFreed": 4096
        }"#;

        let result: CleanupResult = serde_json::from_str(json).unwrap();
        assert!(result.success);
        assert_eq!(result.files_deleted, 3);
        assert_eq!(result.bytes_freed, 4096);
    }

    #[test]
    fn test_operation_result_matches_mobile_shape() {
        let json = r#"{
            "success": true,
            "outputPath": "/tmp/out.m4a",
            "durationMs": 20000,
            "fileSize": 512000,
            "warning": "converted to m4a"
        }"#;

        let result: OperationResult = serde_json::from_str(json).unwrap();
        assert_eq!(result.output_path, "/tmp/out.m4a");
        assert_eq!(result.duration_ms, 20000);
        assert_eq!(result.warning.as_deref(), Some("converted to m4a"));
    }

    #[test]
    fn test_operation_result_warning_is_optional() {
        let json = r#"{
            "success": true,
            "outputPath": "/tmp/out.mp4",
            "durationMs": 1,
            "fileSize": 2
        }"#;

        let result: OperationResult = serde_json::from_str(json).unwrap();
        assert!(result.warning.is_none());
    }

    #[test]
    fn test_file_selection_result_matches_mobile_shape() {
        let json = r#"{ "success": true, "filePath": "/data/cache/clip.mp4" }"#;
        let result: FileSelectionResult = serde_json::from_str(json).unwrap();
        assert_eq!(result.file_path, "/data/cache/clip.mp4");
    }

    #[test]
    fn test_permission_response_matches_mobile_shape() {
        let json = r#"{ "granted": false, "canRequest": true }"#;
        let response: PermissionResponse = serde_json::from_str(json).unwrap();
        assert!(!response.granted);
        assert!(response.can_request);
    }

    #[test]
    fn test_progress_event_matches_mobile_shape() {
        // Mobile sends no ETA; the field has to stay optional or the relay
        // channel drops every native progress event.
        let json = r#"{ "operation": "trim", "progress": 42 }"#;
        let event: ProgressEvent = serde_json::from_str(json).unwrap();
        assert_eq!(event.progress, 42);
        assert!(event.estimated_time_ms.is_none());

        let serialized = serde_json::to_value(&event).unwrap();
        assert!(
            serialized.get("estimatedTimeMs").is_none(),
            "absent ETA must not serialize as null"
        );
    }

    #[test]
    fn test_play_config_accepts_every_documented_field() {
        let json = r#"{
            "filePath": "/tmp/a.mp3",
            "startMs": 5000,
            "volume": 0.5,
            "loopPlayback": true
        }"#;

        let config: PlayConfig = serde_json::from_str(json).unwrap();
        assert_eq!(config.start_ms, Some(5000));
        assert!(config.loop_playback);
    }

    #[test]
    fn test_playback_status_matches_mobile_shape() {
        let json = r#"{
            "isPlaying": true,
            "isPaused": false,
            "currentPositionMs": 1500,
            "durationMs": 60000,
            "volume": 0.8
        }"#;

        let status: PlaybackStatus = serde_json::from_str(json).unwrap();
        assert!(status.is_playing);
        assert_eq!(status.current_position_ms, 1500);
        assert!(status.file_path.is_none());
    }

    #[test]
    fn missing_values_are_left_out_rather_than_null() {
        let result = OperationResult {
            success: true,
            output_path: "/tmp/out.m4a".into(),
            duration_ms: 1,
            file_size: 1,
            warning: None,
        };
        let json = serde_json::to_value(&result).unwrap();
        assert!(json.get("warning").is_none(), "{json}");
    }
}
