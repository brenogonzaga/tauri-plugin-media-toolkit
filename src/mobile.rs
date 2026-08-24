use std::sync::{Mutex, MutexGuard};

use tauri::{
    ipc::Channel,
    plugin::{PluginApi, PluginHandle},
    AppHandle, Emitter, Runtime,
};

use crate::error::{Error, Result};
use crate::models::*;

#[cfg(target_os = "ios")]
tauri::ios_plugin_binding!(init_plugin_media_editor);

/// Locks a mutex without turning a poisoned lock into a panic.
fn lock<'a, T>(mutex: &'a Mutex<T>, what: &str) -> Result<MutexGuard<'a, T>> {
    mutex.lock().map_err(|_| {
        Error::PlaybackError(format!(
            "{what} state was left inconsistent by an earlier failure; restart the operation"
        ))
    })
}

// initializes the Kotlin or Swift plugin classes
pub fn init<R: Runtime>(
    app: &AppHandle<R>,
    api: PluginApi<R, Option<Config>>,
) -> Result<MediaEditor<R>> {
    let cache_max_age_hours = api
        .config()
        .as_ref()
        .and_then(|c| c.cache_max_age_hours)
        .unwrap_or(DEFAULT_CACHE_MAX_AGE_HOURS);
    #[cfg(target_os = "android")]
    let handle = api.register_android_plugin("com.media_editor", "MediaEditorPlugin")?;
    #[cfg(target_os = "ios")]
    let handle = api.register_ios_plugin(init_plugin_media_editor)?;
    Ok(MediaEditor {
        handle,
        app: app.clone(),
        relay_channel: Mutex::new(None),
        cache_max_age_hours,
    })
}

/// Default retention window for `cleanupCache()`, overridable through
/// `plugins.media-toolkit.cacheMaxAgeHours`.
const DEFAULT_CACHE_MAX_AGE_HOURS: u64 = 24;

/// Access to the media-editor APIs.
pub struct MediaEditor<R: Runtime> {
    handle: PluginHandle<R>,
    app: AppHandle<R>,
    /// Keeps the Channel alive so Kotlin/Swift can call send() at any point after
    /// setup — dropping it would silence all events.
    relay_channel: Mutex<Option<Channel<ProgressEvent>>>,
    cache_max_age_hours: u64,
}

impl<R: Runtime> MediaEditor<R> {
    /// Ensures the progress-event relay is registered exactly once. Safe to call
    /// multiple times. Called automatically by trim/convert/extractAudio — users
    /// do not need to call this manually.
    pub fn ensure_relay_registered(&self) -> Result<()> {
        if lock(&self.relay_channel, "event relay")?.is_some() {
            return Ok(());
        }
        self.setup_event_relay(&self.app.clone())
    }

    /// Sets up a persistent event relay: native code calls `channel.send(ProgressEvent)`,
    /// Rust receives it and re-emits via `app.emit("media-toolkit://progress", payload)`
    /// so that JS `listen("media-toolkit://progress", ...)` works on mobile exactly
    /// like desktop.
    pub fn setup_event_relay(&self, app: &AppHandle<R>) -> Result<()> {
        if lock(&self.relay_channel, "event relay")?.is_some() {
            return Ok(());
        }

        let app_handle = app.clone();
        let channel = Channel::<ProgressEvent>::new(move |body| {
            use tauri::ipc::InvokeResponseBody;
            let payload: ProgressEvent = match body {
                InvokeResponseBody::Json(json) => match serde_json::from_str(&json) {
                    Ok(p) => p,
                    Err(e) => {
                        log::warn!("Failed to parse progress relay event JSON: {e}");
                        return Ok(());
                    }
                },
                InvokeResponseBody::Raw(bytes) => match serde_json::from_slice(&bytes) {
                    Ok(p) => p,
                    Err(e) => {
                        log::warn!("Failed to parse progress relay event bytes: {e}");
                        return Ok(());
                    }
                },
            };
            let _ = app_handle.emit("media-toolkit://progress", &payload);
            Ok(())
        });

        #[derive(serde::Serialize)]
        struct RelayArgs<'a> {
            channel: &'a Channel<ProgressEvent>,
        }

        self.handle
            .run_mobile_plugin::<serde_json::Value>(
                "setupEventRelay",
                RelayArgs { channel: &channel },
            )
            .map_err(Error::from)?;

        // Store AFTER the mobile plugin call succeeds so the Channel is kept alive
        // for the lifetime of this MediaEditor instance.
        *lock(&self.relay_channel, "event relay")? = Some(channel);

        Ok(())
    }

    pub fn get_media_info(&self, path: &str) -> Result<MediaInfo> {
        self.handle
            .run_mobile_plugin("getMediaInfo", serde_json::json!({ "filePath": path }))
            .map_err(Into::into)
    }

    pub fn trim(&self, config: TrimConfig) -> Result<OperationResult> {
        self.ensure_relay_registered()?;
        self.handle
            .run_mobile_plugin("trim", config)
            .map_err(Into::into)
    }

    pub fn convert(&self, config: ConvertConfig) -> Result<OperationResult> {
        self.ensure_relay_registered()?;
        self.handle
            .run_mobile_plugin("convert", config)
            .map_err(Into::into)
    }

    pub fn extract_audio(&self, config: ExtractAudioConfig) -> Result<OperationResult> {
        self.ensure_relay_registered()?;
        self.handle
            .run_mobile_plugin("extractAudio", config)
            .map_err(Into::into)
    }

    /// Native exports run to completion; AVAssetExportSession/MediaMuxer expose
    /// no handle we keep across the bridge, so cancellation is desktop-only.
    pub fn cancel(&self) -> Result<()> {
        Err(Error::NotImplemented)
    }

    pub fn play(&self, config: PlayConfig) -> Result<()> {
        self.handle
            .run_mobile_plugin("play", config)
            .map_err(Into::into)
    }

    pub fn pause(&self) -> Result<()> {
        self.handle
            .run_mobile_plugin("pause", serde_json::json!({}))
            .map_err(Into::into)
    }

    pub fn resume(&self) -> Result<()> {
        self.handle
            .run_mobile_plugin("resume", serde_json::json!({}))
            .map_err(Into::into)
    }

    pub fn stop(&self) -> Result<()> {
        self.handle
            .run_mobile_plugin("stop", serde_json::json!({}))
            .map_err(Into::into)
    }

    pub fn seek(&self, config: SeekConfig) -> Result<()> {
        self.handle
            .run_mobile_plugin("seek", config)
            .map_err(Into::into)
    }

    pub fn get_playback_status(&self) -> Result<PlaybackStatus> {
        self.handle
            .run_mobile_plugin("getPlaybackStatus", serde_json::json!({}))
            .map_err(Into::into)
    }

    pub fn set_volume(&self, volume: f32) -> Result<()> {
        self.handle
            .run_mobile_plugin("setVolume", serde_json::json!({ "volume": volume }))
            .map_err(Into::into)
    }

    pub fn select_media_file(&self) -> Result<FileSelectionResult> {
        self.handle
            .run_mobile_plugin("selectMediaFile", serde_json::json!({}))
            .map_err(Into::into)
    }

    pub fn check_permission(&self) -> Result<PermissionResponse> {
        self.handle
            .run_mobile_plugin("checkPermission", serde_json::json!({}))
            .map_err(Into::into)
    }

    pub fn request_permission(&self) -> Result<PermissionResponse> {
        self.handle
            .run_mobile_plugin("requestPermission", serde_json::json!({}))
            .map_err(Into::into)
    }

    pub fn cleanup_cache(&self) -> Result<CleanupResult> {
        self.handle
            .run_mobile_plugin(
                "cleanupCache",
                serde_json::json!({ "maxAgeHours": self.cache_max_age_hours }),
            )
            .map_err(Into::into)
    }
}

