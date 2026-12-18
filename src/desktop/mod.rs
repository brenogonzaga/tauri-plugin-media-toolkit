//! Desktop implementation, built on the ffmpeg command-line tools.

use std::path::Path;
use std::sync::{Mutex, MutexGuard, PoisonError};

use tauri::{plugin::PluginApi, AppHandle, Emitter, Runtime};

mod args;
mod job;
mod player;
mod probe;
mod tools;

use job::{Job, Jobs, PartialFile};
use player::Player;

use crate::error::{Error, Result};
use crate::models::*;
use crate::paths::{cleanup_old_cache, validate_path, DEFAULT_CACHE_MAX_AGE_HOURS};
use crate::scope::WriteScope;

/// Access to the media-toolkit APIs.
pub struct MediaEditor<R: Runtime> {
    app: AppHandle<R>,
    jobs: Jobs,
    player: Player,
    scope: WriteScope,
    cache_max_age_hours: u64,
}

pub fn init<R: Runtime>(
    app: &AppHandle<R>,
    api: PluginApi<R, Option<Config>>,
) -> Result<MediaEditor<R>> {
    let config = api.config().clone().unwrap_or_default();
    let scope = WriteScope::from_config(app, &config)?;

    let emitter = app.clone();
    Ok(MediaEditor {
        app: app.clone(),
        jobs: Jobs::default(),
        player: Player::new(move |path| {
            let _ = emitter.emit(
                "media-toolkit://playback-ended",
                PlaybackEndedEvent {
                    file_path: Some(path),
                },
            );
        }),
        scope,
        cache_max_age_hours: config
            .cache_max_age_hours
            .unwrap_or(DEFAULT_CACHE_MAX_AGE_HOURS),
    })
}

/// One trim, conversion or extraction, ready to run.
struct Export<'a> {
    job: &'a Job<'a>,
    operation: &'static str,
    /// Selects the input: `-i`, after `-ss` and before `-t` for a trim.
    source: &'a [String],
    destination: &'a str,
    duration_ms: u64,
}

impl<R: Runtime> MediaEditor<R> {
    /// Get media information using ffprobe
    pub fn get_media_info(&self, path: &str) -> Result<MediaInfo> {
        validate_path(path)?;
        if !Path::new(path).exists() {
            return Err(Error::FileNotFound(path.to_string()));
        }
        probe::media_info(path)
    }

    /// Cuts a file to a time range.
    ///
    /// With `preserveQuality` it first tries to copy the streams, and falls
    /// back to encoding — saying so in `warning` — when the source codecs do
    /// not fit the requested container.
    pub fn trim(&self, config: TrimConfig) -> Result<OperationResult> {
        let job = self.jobs.begin("trim")?;
        let info = self.get_media_info(&config.input_path)?;
        if config.start_ms >= config.end_ms || config.end_ms > info.duration_ms {
            return Err(Error::InvalidTimeRange(
                config.start_ms,
                config.end_ms,
                info.duration_ms,
            ));
        }

        let format = config
            .format
            .unwrap_or_else(|| args::format_from_extension(&config.input_path, info.has_video));
        let destination = self.destination(&config.output_path, &format, &info)?;
        let duration_ms = config.end_ms - config.start_ms;
        let seconds = |ms: u64| format!("{:.3}", ms as f64 / 1000.0);
        let export = Export {
            job: &job,
            operation: "trim",
            source: &[
                "-ss".into(),
                seconds(config.start_ms),
                "-i".into(),
                config.input_path,
                "-t".into(),
                seconds(duration_ms),
            ],
            destination: &destination,
            duration_ms,
        };

        let mut warning = None;
        if config.preserve_quality {
            match self.export(&export, &args::stream_copy(&format)) {
                Err(Error::Cancelled) => return Err(Error::Cancelled),
                Err(reason) => {
                    warning = Some(format!(
                        "The streams could not be copied into {} ({reason}); the output was re-encoded",
                        format.extension(),
                    ));
                }
                copied => return copied,
            }
        }

        let encoding = args::encode(
            &format,
            &config.audio_quality.unwrap_or_default(),
            &config.video_quality.unwrap_or_default(),
            info.has_video,
        );
        Ok(OperationResult {
            warning,
            ..self.export(&export, &encoding)?
        })
    }

    /// Convert media file
    pub fn convert(&self, config: ConvertConfig) -> Result<OperationResult> {
        let job = self.jobs.begin("convert")?;
        let info = self.get_media_info(&config.input_path)?;
        let encoding = args::encode(
            &config.format,
            &config.audio_quality.unwrap_or_default(),
            &config.video_quality.unwrap_or_default(),
            info.has_video,
        );
        self.export(
            &Export {
                job: &job,
                operation: "convert",
                source: &["-i".into(), config.input_path],
                destination: &self.destination(&config.output_path, &config.format, &info)?,
                duration_ms: info.duration_ms,
            },
            &encoding,
        )
    }

    /// Extract audio from video
    pub fn extract_audio(&self, config: ExtractAudioConfig) -> Result<OperationResult> {
        let job = self.jobs.begin("extractAudio")?;
        let info = self.get_media_info(&config.input_path)?;
        if !info.has_audio {
            return Err(Error::NoAudioTrack);
        }
        let encoding = args::encode(
            &config.format,
            &config.audio_quality.unwrap_or_default(),
            &VideoQuality::default(),
            false,
        );
        self.export(
            &Export {
                job: &job,
                operation: "extractAudio",
                source: &["-i".into(), config.input_path],
                destination: &self.destination(&config.output_path, &config.format, &info)?,
                duration_ms: info.duration_ms,
            },
            &encoding,
        )
    }

    /// Aborts the ffmpeg operation currently running, if any.
    pub fn cancel(&self) -> Result<()> {
        self.jobs.cancel()
    }

    /// Where an output in `format` goes, once it is known to be allowed there
    /// and to have something to put in it.
    fn destination(
        &self,
        requested: &str,
        format: &OutputFormat,
        source: &MediaInfo,
    ) -> Result<String> {
        if args::is_audio_format(format) && !source.has_audio {
            return Err(Error::NoAudioTrack);
        }
        let destination = args::output_path(requested, format);
        self.scope.check(&destination)?;
        if let Some(parent) = Path::new(&destination).parent() {
            std::fs::create_dir_all(parent).map_err(|e| {
                Error::InvalidPath(format!("could not create {}: {e}", parent.display()))
            })?;
        }
        Ok(destination)
    }

    fn export(&self, export: &Export, encoding: &[String]) -> Result<OperationResult> {
        let partial = PartialFile::for_destination(export.destination);
        let mut ffmpeg = tools::command("ffmpeg");
        ffmpeg
            .args(["-y", "-v", "error", "-nostats", "-progress", "pipe:1"])
            .args(export.source)
            .args(encoding)
            .arg(partial.path());

        export
            .job
            .run(ffmpeg, export.duration_ms, |progress, estimated_time_ms| {
                let _ = self.app.emit(
                    "media-toolkit://progress",
                    ProgressEvent {
                        operation: export.operation.to_string(),
                        progress,
                        estimated_time_ms,
                    },
                );
            })?;
        partial.commit()?;

        let written = probe::media_info(export.destination)?;
        Ok(OperationResult {
            success: true,
            output_path: written.path,
            duration_ms: written.duration_ms,
            file_size: written.file_size,
            warning: None,
        })
    }
}

impl<R: Runtime> MediaEditor<R> {
    /// Plays a file through ffplay, replacing whatever was playing.
    pub fn play(&self, config: PlayConfig) -> Result<()> {
        let info = self.get_media_info(&config.file_path)?;
        self.player.play(
            info,
            config.start_ms.unwrap_or(0),
            config.volume,
            config.loop_playback,
        )
    }

    pub fn pause(&self) -> Result<()> {
        self.player.pause()
    }

    pub fn resume(&self) -> Result<()> {
        self.player.resume()
    }

    pub fn stop(&self) -> Result<()> {
        self.player.stop();
        Ok(())
    }

    /// Moves to another position; a paused file stays paused.
    pub fn seek(&self, config: SeekConfig) -> Result<()> {
        self.player.seek(config.position_ms)
    }

    pub fn get_playback_status(&self) -> Result<PlaybackStatus> {
        Ok(self.player.status())
    }

    /// Sets the volume of the current file and of the ones played next.
    pub fn set_volume(&self, volume: f32) -> Result<()> {
        self.player.set_volume(volume)
    }

    /// Select media file (not supported on desktop - use dialog plugin instead)
    pub fn select_media_file(&self) -> Result<FileSelectionResult> {
        Err(Error::NotImplemented)
    }

    /// Check permission (always granted on desktop)
    pub fn check_permission(&self) -> Result<PermissionResponse> {
        Ok(PermissionResponse {
            granted: true,
            can_request: false,
        })
    }

    /// Request permission (always granted on desktop)
    pub fn request_permission(&self) -> Result<PermissionResponse> {
        self.check_permission()
    }

    /// Deletes stale files from the plugin's media cache directory.
    ///
    /// The retention window defaults to 24h and is configurable through
    /// `plugins.media-toolkit.cacheMaxAgeHours`.
    pub fn cleanup_cache(&self) -> Result<CleanupResult> {
        cleanup_old_cache(&self.app, self.cache_max_age_hours)
    }

    /// Ends the processes that would otherwise outlive the app.
    pub(crate) fn shutdown(&self) {
        self.player.stop();
        let _ = self.jobs.cancel();
    }
}

/// Locks a mutex, carrying on if a panic elsewhere poisoned it: none of the
/// state guarded here can be left half-updated.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}
