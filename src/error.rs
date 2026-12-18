use serde::{ser::SerializeStruct, ser::Serializer, Serialize};

pub type Result<T> = std::result::Result<T, Error>;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("File not found: {0}")]
    FileNotFound(String),

    #[error("Permission denied: {0}")]
    PermissionDenied(String),

    #[error("Insufficient storage: {0}")]
    InsufficientStorage(String),

    #[error("Unsupported codec: {0}")]
    UnsupportedCodec(String),

    #[error("Invalid time range: start {0}ms, end {1}ms, duration {2}ms")]
    InvalidTimeRange(u64, u64, u64),

    #[error("Unsupported format: {0}")]
    UnsupportedFormat(String),

    #[error("FFmpeg error: {0}")]
    FFmpegError(String),

    #[error("Playback error: {0}")]
    PlaybackError(String),

    #[error("Export failed: {0}")]
    ExportFailed(String),

    #[error("No audio track found")]
    NoAudioTrack,

    #[error("No video track found")]
    NoVideoTrack,

    #[error("No media loaded")]
    NoMediaLoaded,

    #[error("Operation cancelled")]
    Cancelled,

    #[error("Not implemented on this platform")]
    NotImplemented,

    #[error("Invalid path: {0}")]
    InvalidPath(String),

    #[error(transparent)]
    Io(#[from] std::io::Error),

    #[cfg(mobile)]
    #[error(transparent)]
    PluginInvoke(#[from] tauri::plugin::mobile::PluginInvokeError),
}

impl Error {
    /// Stable, machine-readable tag for this error.
    ///
    /// Callers match on this instead of the message text, which is free to
    /// change (and to be translated) without breaking them.
    pub fn code(&self) -> &str {
        match self {
            Error::FileNotFound(_) => "FILE_NOT_FOUND",
            Error::PermissionDenied(_) => "PERMISSION_DENIED",
            Error::InsufficientStorage(_) => "INSUFFICIENT_STORAGE",
            Error::UnsupportedCodec(_) => "UNSUPPORTED_CODEC",
            Error::InvalidTimeRange(..) => "INVALID_TIME_RANGE",
            Error::UnsupportedFormat(_) => "UNSUPPORTED_FORMAT",
            Error::FFmpegError(_) => "FFMPEG_ERROR",
            Error::PlaybackError(_) => "PLAYBACK_ERROR",
            Error::ExportFailed(_) => "EXPORT_FAILED",
            Error::NoAudioTrack => "NO_AUDIO_TRACK",
            Error::NoVideoTrack => "NO_VIDEO_TRACK",
            Error::NoMediaLoaded => "NO_MEDIA_LOADED",
            Error::Cancelled => "CANCELLED",
            Error::NotImplemented => "NOT_IMPLEMENTED",
            Error::InvalidPath(_) => "INVALID_PATH",
            Error::Io(_) => "IO_ERROR",
            // The native plugins reject with the same vocabulary; passing their
            // code through is what makes one `catch` work on every platform.
            #[cfg(mobile)]
            Error::PluginInvoke(inner) => native_code(inner).unwrap_or("PLUGIN_ERROR"),
        }
    }

    /// Human-readable half of the serialized error.
    fn message(&self) -> String {
        match self {
            #[cfg(mobile)]
            Error::PluginInvoke(tauri::plugin::mobile::PluginInvokeError::InvokeRejected(
                response,
            )) => response.message.clone().unwrap_or_else(|| self.to_string()),
            _ => self.to_string(),
        }
    }
}

/// The `code` the Kotlin/Swift side attached to its rejection, if any.
#[cfg(mobile)]
fn native_code(error: &tauri::plugin::mobile::PluginInvokeError) -> Option<&str> {
    match error {
        tauri::plugin::mobile::PluginInvokeError::InvokeRejected(response) => {
            response.code.as_deref()
        }
        _ => None,
    }
}

impl Serialize for Error {
    fn serialize<S>(&self, serializer: S) -> std::result::Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        let mut state = serializer.serialize_struct("MediaToolkitError", 2)?;
        state.serialize_field("code", self.code())?;
        state.serialize_field("message", &self.message())?;
        state.end()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn serializes_code_and_message() {
        let json = serde_json::to_value(Error::NoAudioTrack).unwrap();
        assert_eq!(json["code"], "NO_AUDIO_TRACK");
        assert_eq!(json["message"], "No audio track found");
    }

    #[test]
    fn keeps_the_detail_of_parameterized_variants() {
        let json = serde_json::to_value(Error::InvalidTimeRange(5000, 1000, 9000)).unwrap();
        assert_eq!(json["code"], "INVALID_TIME_RANGE");
        assert!(json["message"].as_str().unwrap().contains("9000ms"));
    }

    #[test]
    fn every_variant_has_a_distinct_code() {
        let variants = [
            Error::FileNotFound(String::new()),
            Error::PermissionDenied(String::new()),
            Error::InsufficientStorage(String::new()),
            Error::UnsupportedCodec(String::new()),
            Error::InvalidTimeRange(0, 0, 0),
            Error::UnsupportedFormat(String::new()),
            Error::FFmpegError(String::new()),
            Error::PlaybackError(String::new()),
            Error::ExportFailed(String::new()),
            Error::NoAudioTrack,
            Error::NoVideoTrack,
            Error::NoMediaLoaded,
            Error::Cancelled,
            Error::NotImplemented,
            Error::InvalidPath(String::new()),
            Error::Io(std::io::Error::other("x")),
        ];
        let codes: Vec<&str> = variants.iter().map(|error| error.code()).collect();
        let unique: std::collections::HashSet<_> = codes.iter().collect();
        assert_eq!(
            unique.len(),
            codes.len(),
            "duplicate error code in {codes:?}"
        );
    }

    #[test]
    fn codes_are_screaming_snake_case() {
        // The TypeScript `MediaToolkitErrorCode` union is written by hand; this
        // keeps the Rust side from drifting into a different casing convention.
        let json = serde_json::to_value(Error::NotImplemented).unwrap();
        let code = json["code"].as_str().unwrap();
        assert!(
            code.chars().all(|c| c.is_ascii_uppercase() || c == '_'),
            "unexpected casing: {code}"
        );
    }
}
