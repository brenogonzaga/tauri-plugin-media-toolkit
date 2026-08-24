use tauri::{command, AppHandle, Runtime};

use crate::models::*;
use crate::Error;
use crate::MediaToolkitExt;
use crate::Result;

/// Runs a plugin call on a blocking-friendly thread.
///
/// Every operation here shells out to ffmpeg/ffprobe and waits for it. Doing
/// that directly inside an `async` command parks one of Tauri's async-runtime
/// workers for the whole encode — long enough that a couple of concurrent
/// conversions starve the runtime and stall unrelated IPC across the app.
async fn blocking<R, T, F>(app: AppHandle<R>, work: F) -> Result<T>
where
    R: Runtime,
    T: Send + 'static,
    F: FnOnce(&crate::MediaEditor<R>) -> Result<T> + Send + 'static,
{
    tauri::async_runtime::spawn_blocking(move || work(app.media_toolkit()))
        .await
        .map_err(|e| Error::ExportFailed(format!("Command did not complete: {e}")))?
}

#[command]
pub(crate) async fn get_media_info<R: Runtime>(
    app: AppHandle<R>,
    path: String,
) -> Result<MediaInfo> {
    blocking(app, move |m| m.get_media_info(&path)).await
}

#[command]
pub(crate) async fn trim<R: Runtime>(
    app: AppHandle<R>,
    config: TrimConfig,
) -> Result<OperationResult> {
    blocking(app, move |m| m.trim(config)).await
}

#[command]
pub(crate) async fn convert<R: Runtime>(
    app: AppHandle<R>,
    config: ConvertConfig,
) -> Result<OperationResult> {
    blocking(app, move |m| m.convert(config)).await
}

#[command]
pub(crate) async fn extract_audio<R: Runtime>(
    app: AppHandle<R>,
    config: ExtractAudioConfig,
) -> Result<OperationResult> {
    blocking(app, move |m| m.extract_audio(config)).await
}

/// Aborts the trim/convert/extractAudio currently running.
#[command]
pub(crate) async fn cancel<R: Runtime>(app: AppHandle<R>) -> Result<()> {
    blocking(app, |m| m.cancel()).await
}

#[command]
pub(crate) async fn play<R: Runtime>(app: AppHandle<R>, config: PlayConfig) -> Result<()> {
    blocking(app, move |m| m.play(config)).await
}

#[command]
pub(crate) async fn pause<R: Runtime>(app: AppHandle<R>) -> Result<()> {
    blocking(app, |m| m.pause()).await
}

#[command]
pub(crate) async fn resume<R: Runtime>(app: AppHandle<R>) -> Result<()> {
    blocking(app, |m| m.resume()).await
}

#[command]
pub(crate) async fn stop<R: Runtime>(app: AppHandle<R>) -> Result<()> {
    blocking(app, |m| m.stop()).await
}

#[command]
pub(crate) async fn seek<R: Runtime>(app: AppHandle<R>, config: SeekConfig) -> Result<()> {
    blocking(app, move |m| m.seek(config)).await
}

#[command]
pub(crate) async fn get_playback_status<R: Runtime>(app: AppHandle<R>) -> Result<PlaybackStatus> {
    blocking(app, |m| m.get_playback_status()).await
}

#[command]
pub(crate) async fn set_volume<R: Runtime>(app: AppHandle<R>, volume: f32) -> Result<()> {
    blocking(app, move |m| m.set_volume(volume)).await
}

#[command]
pub(crate) async fn select_media_file<R: Runtime>(app: AppHandle<R>) -> Result<FileSelectionResult> {
    blocking(app, |m| m.select_media_file()).await
}

#[command]
pub(crate) async fn check_permission<R: Runtime>(app: AppHandle<R>) -> Result<PermissionResponse> {
    blocking(app, |m| m.check_permission()).await
}

#[command]
pub(crate) async fn request_permission<R: Runtime>(app: AppHandle<R>) -> Result<PermissionResponse> {
    blocking(app, |m| m.request_permission()).await
}

#[command]
pub(crate) async fn cleanup_cache<R: Runtime>(app: AppHandle<R>) -> Result<CleanupResult> {
    blocking(app, |m| m.cleanup_cache()).await
}

#[command]
pub(crate) async fn register_listener<R: Runtime>(app: AppHandle<R>) -> Result<()> {
    #[cfg(not(mobile))]
    let _ = app;
    #[cfg(mobile)]
    {
        let app_clone = app.clone();
        app.media_toolkit().setup_event_relay(&app_clone)?;
    }
    Ok(())
}
