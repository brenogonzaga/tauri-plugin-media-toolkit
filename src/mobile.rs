use serde::{de::DeserializeOwned, Deserialize, Serialize};
use serde_json::{json, Value};
use tauri::{
    ipc::{Channel, InvokeResponseBody},
    plugin::{PluginApi, PluginHandle},
    AppHandle, Emitter, Runtime,
};

use crate::error::Result;
use crate::models::*;
use crate::paths::{
    cleanup_old_cache, get_media_cache_dir, mobile_output_path, DEFAULT_CACHE_MAX_AGE_HOURS,
};
use crate::scope::WriteScope;

#[cfg(target_os = "ios")]
tauri::ios_plugin_binding!(init_plugin_media_editor);

/// Access to the media-toolkit APIs.
pub struct MediaEditor<R: Runtime> {
    app: AppHandle<R>,
    handle: PluginHandle<R>,
    scope: WriteScope,
    cache_max_age_hours: u64,
}

/// What the native side sends: `event` is the part after `media-toolkit://`.
#[derive(Deserialize)]
struct RelayedEvent {
    event: String,
    payload: Value,
}

// initializes the Kotlin or Swift plugin classes
pub fn init<R: Runtime>(
    app: &AppHandle<R>,
    api: PluginApi<R, Option<Config>>,
) -> Result<MediaEditor<R>> {
    let config = api.config().clone().unwrap_or_default();
    let scope = WriteScope::from_config(app, &config)?;

    #[cfg(target_os = "android")]
    let handle = api.register_android_plugin("com.media_editor", "MediaEditorPlugin")?;
    #[cfg(target_os = "ios")]
    let handle = api.register_ios_plugin(init_plugin_media_editor)?;

    // Native events become app events, so listeners on either side of the
    // bridge work exactly as they do on desktop.
    let emitter = app.clone();
    let relay = Channel::<Value>::new(move |body| {
        let event = match &body {
            InvokeResponseBody::Json(json) => serde_json::from_str::<RelayedEvent>(json),
            InvokeResponseBody::Raw(bytes) => serde_json::from_slice(bytes),
        };
        match event {
            Ok(RelayedEvent { event, payload }) => {
                emitter.emit(&format!("media-toolkit://{event}"), payload)
            }
            Err(e) => {
                log::warn!("ignoring a malformed event from the native plugin: {e}");
                Ok(())
            }
        }
    });
    handle.run_mobile_plugin::<Value>("setupEventRelay", json!({ "channel": relay }))?;

    Ok(MediaEditor {
        app: app.clone(),
        handle,
        scope,
        cache_max_age_hours: config
            .cache_max_age_hours
            .unwrap_or(DEFAULT_CACHE_MAX_AGE_HOURS),
    })
}

impl<R: Runtime> MediaEditor<R> {
    fn call<T: DeserializeOwned>(&self, command: &str, args: impl Serialize) -> Result<T> {
        Ok(self.handle.run_mobile_plugin(command, args)?)
    }

    /// The native side receives exactly the path that passed `writeScope`.
    fn output_path(&self, path: &str) -> Result<String> {
        let path = mobile_output_path(path, &get_media_cache_dir(&self.app)?)?;
        self.scope.check(&path)?;
        Ok(path)
    }

    pub fn get_media_info(&self, path: &str) -> Result<MediaInfo> {
        self.call("getMediaInfo", json!({ "filePath": path }))
    }

    pub fn trim(&self, mut config: TrimConfig) -> Result<OperationResult> {
        config.output_path = self.output_path(&config.output_path)?;
        self.call("trim", config)
    }

    pub fn convert(&self, mut config: ConvertConfig) -> Result<OperationResult> {
        config.output_path = self.output_path(&config.output_path)?;
        self.call("convert", config)
    }

    pub fn extract_audio(&self, mut config: ExtractAudioConfig) -> Result<OperationResult> {
        config.output_path = self.output_path(&config.output_path)?;
        self.call("extractAudio", config)
    }

    /// Aborts the export currently running, if any.
    pub fn cancel(&self) -> Result<()> {
        self.call("cancel", ())
    }

    /// Plays a file, replacing whatever was playing.
    pub fn play(&self, config: PlayConfig) -> Result<()> {
        self.call("play", config)
    }

    pub fn pause(&self) -> Result<()> {
        self.call("pause", ())
    }

    pub fn resume(&self) -> Result<()> {
        self.call("resume", ())
    }

    pub fn stop(&self) -> Result<()> {
        self.call("stop", ())
    }

    /// Moves to another position; a paused file stays paused.
    pub fn seek(&self, config: SeekConfig) -> Result<()> {
        self.call("seek", config)
    }

    pub fn get_playback_status(&self) -> Result<PlaybackStatus> {
        self.call("getPlaybackStatus", ())
    }

    /// Sets the volume of the current file and of the ones played next.
    pub fn set_volume(&self, volume: f32) -> Result<()> {
        self.call("setVolume", json!({ "volume": volume }))
    }

    /// Opens the system picker and copies the chosen file into the media cache.
    pub fn select_media_file(&self) -> Result<FileSelectionResult> {
        let cache = get_media_cache_dir(&self.app)?;
        self.call("selectMediaFile", json!({ "cacheDir": cache }))
    }

    pub fn check_permission(&self) -> Result<PermissionResponse> {
        self.call("checkPermission", ())
    }

    pub fn request_permission(&self) -> Result<PermissionResponse> {
        self.call("requestPermission", ())
    }

    /// Deletes stale files from the plugin's media cache directory.
    ///
    /// The retention window defaults to 24h and is configurable through
    /// `plugins.media-toolkit.cacheMaxAgeHours`.
    pub fn cleanup_cache(&self) -> Result<CleanupResult> {
        cleanup_old_cache(&self.app, self.cache_max_age_hours)
    }
}
