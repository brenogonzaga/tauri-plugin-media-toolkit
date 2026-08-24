use std::fs;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};
use tauri::{plugin::PluginApi, AppHandle, Emitter, Runtime};

use crate::error::{Error, Result};
use crate::models::*;
use crate::paths::validate_path;

/// How often the playback watcher checks whether ffplay is still alive.
const PLAYBACK_WATCH_INTERVAL: Duration = Duration::from_millis(250);

/// Default retention window for `cleanupCache()`, overridable through
/// `plugins.media-toolkit.cacheMaxAgeHours`.
const DEFAULT_CACHE_MAX_AGE_HOURS: u64 = 24;

/// Cache for FFmpeg availability check.
///
/// Only a successful probe is memoized: if ffmpeg is missing we re-check on the
/// next call, so a user who installs it after seeing the error message does not
/// have to restart the app.
static FFMPEG_AVAILABLE: OnceLock<()> = OnceLock::new();

fn probe_ffmpeg() -> bool {
    let ffmpeg_ok = Command::new("ffmpeg")
        .arg("-version")
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false);

    let ffprobe_ok = Command::new("ffprobe")
        .arg("-version")
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false);

    ffmpeg_ok && ffprobe_ok
}

/// Check if FFmpeg is installed and available.
fn check_ffmpeg_available() -> bool {
    if FFMPEG_AVAILABLE.get().is_some() {
        return true;
    }
    if probe_ffmpeg() {
        let _ = FFMPEG_AVAILABLE.set(());
        log::info!("FFmpeg and ffprobe are available");
        true
    } else {
        log::warn!("FFmpeg or ffprobe not found. Media editing features will not work on desktop.");
        false
    }
}

/// Ensure FFmpeg is available before running operations
fn ensure_ffmpeg() -> Result<()> {
    if !check_ffmpeg_available() {
        return Err(Error::FFmpegError(
            "FFmpeg is not installed. Please install FFmpeg to use media editing features on desktop.".to_string()
        ));
    }
    Ok(())
}

/// Locks a mutex without turning a poisoned lock into a panic.
///
/// A panic while any of these locks is held would otherwise make every later
/// call panic too, killing playback for the rest of the process lifetime.
fn lock<'a, T>(mutex: &'a Mutex<T>, what: &str) -> Result<MutexGuard<'a, T>> {
    mutex.lock().map_err(|_| {
        Error::PlaybackError(format!(
            "{what} state was left inconsistent by an earlier failure; restart the operation"
        ))
    })
}

/// Sends SIGKILL (or the Windows equivalent) to a process we spawned.
fn kill_pid(pid: u32) -> bool {
    #[cfg(unix)]
    {
        Command::new("kill")
            .args(["-KILL", &pid.to_string()])
            .status()
            .map(|s| s.success())
            .unwrap_or(false)
    }
    #[cfg(not(unix))]
    {
        Command::new("taskkill")
            .args(["/F", "/PID", &pid.to_string()])
            .status()
            .map(|s| s.success())
            .unwrap_or(false)
    }
}

/// The most informative line of an ffmpeg failure.
///
/// ffmpeg prints its real complaint last and pads it with banner noise; handing
/// the whole dump to the frontend makes callers parse a wall of text.
fn last_meaningful_line(stderr: &str) -> String {
    let is_banner = |line: &str| {
        line.is_empty()
            || line.starts_with("ffmpeg version")
            || line.starts_with("built with")
            || line.starts_with("configuration:")
            || line.starts_with("lib")
    };

    stderr
        .lines()
        .map(str::trim)
        .rfind(|line| !is_banner(line))
        .unwrap_or("ffmpeg exited with a failure and no diagnostics")
        .to_string()
}

/// Turns an ffmpeg failure into the typed error the API documents, instead of
/// funnelling every cause through `FFmpegError`.
fn classify_ffmpeg_failure(stderr: &str, output_path: &str) -> Error {
    let detail = last_meaningful_line(stderr);
    let lower = stderr.to_ascii_lowercase();

    if lower.contains("no space left on device") {
        Error::InsufficientStorage(format!("ran out of disk space writing {output_path}"))
    } else if lower.contains("permission denied") {
        Error::PermissionDenied(detail)
    } else if lower.contains("unknown encoder")
        || lower.contains("encoder not found")
        || lower.contains("unknown decoder")
        || lower.contains("decoder not found")
    {
        Error::UnsupportedCodec(detail)
    } else if lower.contains("invalid data found")
        || lower.contains("could not find codec parameters")
        || lower.contains("does not contain any stream")
    {
        Error::UnsupportedFormat(detail)
    } else if lower.contains("no such file or directory") {
        Error::InvalidPath(detail)
    } else {
        Error::ExportFailed(detail)
    }
}

/// Time remaining, derived from ffmpeg's own `speed=` reading.
fn estimate_remaining_ms(total_duration_ms: u64, done_ms: u64, speed: f64) -> Option<u64> {
    if speed <= 0.0 || !speed.is_finite() || total_duration_ms == 0 || done_ms >= total_duration_ms {
        return None;
    }
    let remaining_media_ms = (total_duration_ms - done_ms) as f64;
    let wall_ms = remaining_media_ms / speed;
    if wall_ms.is_finite() && wall_ms >= 0.0 {
        Some(wall_ms as u64)
    } else {
        None
    }
}

/// The percentage to report for one closing `progress=` line, if any.
///
/// ffmpeg's last frame lands one frame short of the nominal duration — a 20s
/// file finishes reporting `out_time_ms=19933333` — so deriving the final
/// percentage from the timestamp leaves the caller's progress bar stuck at 99%
/// forever. `progress=end` means done, whatever the timestamp says.
fn block_percent(line: &str, done_ms: u64, total_duration_ms: u64) -> Option<u32> {
    if !line.starts_with("progress=") {
        return None;
    }
    if line == "progress=end" {
        return Some(100);
    }
    if total_duration_ms == 0 {
        return None;
    }
    Some((done_ms * 100 / total_duration_ms).min(100) as u32)
}

/// Parses `speed=12.3x` out of an ffmpeg `-progress` line.
fn parse_speed(line: &str) -> Option<f64> {
    line.strip_prefix("speed=")?
        .trim()
        .trim_end_matches('x')
        .parse::<f64>()
        .ok()
}

/// Tracks the single ffplay process the plugin itself spawned, so stop/pause/seek/
/// volume only ever touch our own playback — never another ffplay window the user
/// has open — and so getPlaybackStatus can report real position/duration instead
/// of a static stub.
#[derive(Default)]
struct PlayerState {
    child: Option<Child>,
    file_path: Option<String>,
    duration_ms: u64,
    volume: f32,
    /// Wall-clock instant the current segment (since last play/seek/resume) started.
    /// `None` while paused.
    segment_start: Option<Instant>,
    /// Position at the start of the current segment.
    position_offset_ms: u64,
    paused: bool,
    /// Bumped on every play/seek/setVolume so a watcher thread started for an
    /// older process knows it has been superseded and exits quietly.
    generation: u64,
}

impl PlayerState {
    /// Reaps the tracked child if it already exited on its own, so we don't
    /// report a stale "playing" state or leak a zombie process.
    ///
    /// Returns `true` when this call is the one that observed the exit.
    fn reap_if_exited(&mut self) -> bool {
        if let Some(child) = self.child.as_mut() {
            if matches!(child.try_wait(), Ok(Some(_))) {
                self.child = None;
                self.paused = false;
                self.segment_start = None;
                return true;
            }
        }
        false
    }

    fn current_position_ms(&self) -> u64 {
        let elapsed = self
            .segment_start
            .map(|start| start.elapsed().as_millis() as u64)
            .unwrap_or(0);
        let raw = self.position_offset_ms + elapsed;
        if self.duration_ms > 0 {
            raw.min(self.duration_ms)
        } else {
            raw
        }
    }

    fn kill(&mut self) {
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
        self.paused = false;
        self.segment_start = None;
    }
}

/// The ffmpeg job currently running, so `cancel()` has something to stop.
#[derive(Default)]
struct JobState {
    /// Set while an ffmpeg child is alive; `cancel()` signals this process.
    pid: Option<u32>,
    /// Set for as long as a public operation owns the slot, which can span more
    /// than one ffmpeg run (a trim first attempts a stream copy).
    operation: Option<&'static str>,
    cancelled: bool,
}

/// Holds the cancellation slot for one public operation and always frees it.
///
/// Claiming it per ffmpeg invocation instead meant a concurrent call could slip
/// in between a trim's stream-copy attempt and its re-encode fallback, making
/// the fallback fail with "another operation is already running" — a message
/// that then got reported to the caller as if it were a codec problem.
struct JobGuard {
    job: Arc<Mutex<JobState>>,
}

impl Drop for JobGuard {
    fn drop(&mut self) {
        if let Ok(mut job) = self.job.lock() {
            *job = JobState::default();
        }
    }
}

/// Directories the plugin is allowed to write into.
///
/// Empty means unrestricted, which is the default so existing callers keep
/// working. Configure `plugins.media-toolkit.writeScope` in `tauri.conf.json`
/// to lock writes down to a set of roots.
#[derive(Debug, Default, Clone)]
struct WriteScope(Vec<PathBuf>);

impl WriteScope {
    fn check(&self, path: &str) -> Result<()> {
        if self.0.is_empty() {
            return Ok(());
        }

        // The file usually does not exist yet, so the nearest existing ancestor
        // is what we canonicalize — that is what defeats symlink escapes.
        let target = PathBuf::from(path);
        let mut probe = target.as_path();
        let anchor = loop {
            if let Ok(resolved) = probe.canonicalize() {
                break resolved;
            }
            match probe.parent() {
                Some(parent) if parent != probe => probe = parent,
                _ => {
                    return Err(Error::InvalidPath(format!(
                        "'{path}' has no resolvable parent directory"
                    )))
                }
            }
        };

        let allowed = self.0.iter().any(|root| {
            root.canonicalize()
                .map(|root| anchor.starts_with(root))
                .unwrap_or(false)
        });

        if allowed {
            Ok(())
        } else {
            Err(Error::PermissionDenied(format!(
                "writing to '{path}' is outside the configured writeScope"
            )))
        }
    }
}

pub struct MediaEditor<R: Runtime> {
    app: AppHandle<R>,
    player: Arc<Mutex<PlayerState>>,
    job: Arc<Mutex<JobState>>,
    scope: WriteScope,
    cache_max_age_hours: u64,
    generation: AtomicU64,
}

pub fn init<R: Runtime>(
    app: &AppHandle<R>,
    api: PluginApi<R, Option<Config>>,
) -> Result<MediaEditor<R>> {
    // Warm the availability probe (logs a warning if ffmpeg is not installed).
    check_ffmpeg_available();
    let config = api.config().clone().unwrap_or_default();
    Ok(MediaEditor {
        app: app.clone(),
        player: Arc::new(Mutex::new(PlayerState::default())),
        job: Arc::new(Mutex::new(JobState::default())),
        scope: WriteScope(config.write_scope),
        cache_max_age_hours: config
            .cache_max_age_hours
            .unwrap_or(DEFAULT_CACHE_MAX_AGE_HOURS),
        generation: AtomicU64::new(0),
    })
}

impl<R: Runtime> MediaEditor<R> {
    /// Creates the output file's parent directory.
    ///
    /// iOS and Android both do this; without it the desktop fails with a raw
    /// ffmpeg "No such file or directory" dump for the same call that succeeds
    /// on mobile.
    fn ensure_output_dir(&self, output_path: &str) -> Result<()> {
        if let Some(parent) = Path::new(output_path).parent() {
            if !parent.as_os_str().is_empty() && !parent.exists() {
                fs::create_dir_all(parent).map_err(|e| {
                    Error::InvalidPath(format!(
                        "could not create output directory {}: {e}",
                        parent.display()
                    ))
                })?;
            }
        }
        Ok(())
    }

    /// Validates an input path and confirms the file is there.
    fn check_input(&self, path: &str) -> Result<()> {
        validate_path(path)?;
        if !Path::new(path).exists() {
            return Err(Error::FileNotFound(path.to_string()));
        }
        Ok(())
    }

    /// Validates an output path against the traversal rules and the write scope.
    fn check_output(&self, path: &str) -> Result<()> {
        validate_path(path)?;
        self.scope.check(path)
    }

    /// Claims the cancellation slot for one public operation.
    fn begin_job(&self, operation: &'static str) -> Result<JobGuard> {
        let mut job = lock(&self.job, "operation")?;
        if let Some(running) = job.operation {
            return Err(Error::ExportFailed(format!(
                "another operation ({running}) is already running; cancel it first"
            )));
        }
        *job = JobState {
            pid: None,
            operation: Some(operation),
            cancelled: false,
        };
        drop(job);
        Ok(JobGuard {
            job: Arc::clone(&self.job),
        })
    }

    /// Aborts the ffmpeg operation currently running, if any.
    pub fn cancel(&self) -> Result<()> {
        let mut job = lock(&self.job, "operation")?;
        if job.operation.is_none() {
            return Err(Error::NoMediaLoaded);
        }
        job.cancelled = true;
        let pid = job.pid;
        drop(job);

        // No pid yet means ffmpeg has not been spawned for this operation; the
        // `cancelled` flag above makes it stop before it starts.
        let Some(pid) = pid else { return Ok(()) };

        if kill_pid(pid) {
            Ok(())
        } else {
            Err(Error::ExportFailed(
                "could not stop the running ffmpeg process".to_string(),
            ))
        }
    }

    /// Runs an ffmpeg command built with `-progress pipe:1 -nostats`, parsing the
    /// key=value progress stream from stdout and emitting a `ProgressEvent` (throttled
    /// to whole-percent changes) via `media-toolkit://progress` — the desktop-side
    /// equivalent of the progress the iOS/Android plugins send over the relay channel.
    ///
    /// Registers the child so `cancel()` can stop it, and reports a cancelled run
    /// as [`Error::Cancelled`] rather than as a generic ffmpeg failure.
    fn run_ffmpeg_with_progress(
        &self,
        mut cmd: Command,
        operation: &'static str,
        total_duration_ms: u64,
        output_path: &str,
    ) -> Result<()> {
        cmd.stdout(Stdio::piped()).stderr(Stdio::piped());

        let mut child = cmd.spawn().map_err(|e| {
            Error::FFmpegError(format!(
                "Failed to run ffmpeg: {e}. Make sure ffmpeg is installed."
            ))
        })?;

        {
            // The slot is already owned by the caller's JobGuard; this only
            // publishes the pid so `cancel()` knows what to signal.
            let mut job = lock(&self.job, "operation")?;
            if job.cancelled {
                let _ = child.kill();
                let _ = child.wait();
                return Err(Error::Cancelled);
            }
            job.pid = Some(child.id());
        }

        let stderr_pipe = child.stderr.take();
        let stderr_thread = std::thread::spawn(move || {
            use std::io::Read;
            let mut buf = String::new();
            if let Some(mut stderr) = stderr_pipe {
                let _ = stderr.read_to_string(&mut buf);
            }
            buf
        });

        if let Some(stdout) = child.stdout.take() {
            // ffmpeg writes one key=value block per update and closes it with
            // `progress=`. Emitting on `out_time_us` *and* on `speed=` sent two
            // events per block carrying the same percentage, the first of them
            // with no ETA — so a UI bound to `estimatedTimeMs` flickered.
            let mut last_percent = u32::MAX;
            let mut done_ms = 0u64;
            let mut speed: Option<f64> = None;

            for line in BufReader::new(stdout).lines().map_while(|l| l.ok()) {
                let line = line.trim();

                if line.starts_with("speed=") {
                    // ffmpeg reports `speed=N/A` until it has a measurement.
                    // Assigning through keeps a stale reading from producing a
                    // confident ETA the numbers no longer support.
                    speed = parse_speed(line);
                    continue;
                }

                if let Some(raw) = line.strip_prefix("out_time_us=") {
                    if let Ok(out_time_us) = raw.trim().parse::<i64>() {
                        if out_time_us >= 0 {
                            done_ms = out_time_us as u64 / 1000;
                        }
                    }
                    continue;
                }

                let Some(percent) = block_percent(line, done_ms, total_duration_ms) else {
                    continue;
                };
                if percent != last_percent {
                    last_percent = percent;
                    let estimated_time_ms = speed
                        .and_then(|speed| estimate_remaining_ms(total_duration_ms, done_ms, speed));
                    self.emit_progress(operation, percent, estimated_time_ms);
                }
            }
        }

        let status = child
            .wait()
            .map_err(|e| Error::FFmpegError(format!("ffmpeg process error: {e}")));
        let stderr = stderr_thread.join().unwrap_or_default();

        let cancelled = {
            let mut job = lock(&self.job, "operation")?;
            job.pid = None;
            job.cancelled
        };

        if cancelled {
            // A cancelled export leaves a truncated file that would otherwise
            // pass a later `exists()` check as a finished result.
            let _ = fs::remove_file(output_path);
            return Err(Error::Cancelled);
        }

        let status = status?;
        if !status.success() {
            let _ = fs::remove_file(output_path);
            return Err(classify_ffmpeg_failure(&stderr, output_path));
        }

        Ok(())
    }

    fn emit_progress(&self, operation: &str, progress: u32, estimated_time_ms: Option<u64>) {
        let _ = self.app.emit(
            "media-toolkit://progress",
            ProgressEvent {
                operation: operation.to_string(),
                progress,
                estimated_time_ms,
            },
        );
    }

    /// Get media information using ffprobe
    pub fn get_media_info(&self, path: &str) -> Result<MediaInfo> {
        ensure_ffmpeg()?;
        self.check_input(path)?;

        let path = Path::new(path);
        let file_size = fs::metadata(path)?.len();
        let path_str = path.to_str().ok_or_else(|| {
            Error::InvalidPath(format!("'{}' is not valid UTF-8", path.display()))
        })?;

        // Use ffprobe to get media info
        let output = Command::new("ffprobe")
            .args([
                "-v",
                "quiet",
                "-print_format",
                "json",
                "-show_format",
                "-show_streams",
                path_str,
            ])
            .output()
            .map_err(|e| {
                Error::FFmpegError(format!(
                    "Failed to run ffprobe: {e}. Make sure ffmpeg is installed."
                ))
            })?;

        if !output.status.success() {
            return Err(Error::UnsupportedFormat(format!(
                "ffprobe could not read {}",
                path.display()
            )));
        }

        let json: serde_json::Value =
            serde_json::from_slice(&output.stdout).map_err(|e| Error::FFmpegError(e.to_string()))?;

        // Parse duration
        let duration_ms = json["format"]["duration"]
            .as_str()
            .and_then(|d| d.parse::<f64>().ok())
            .filter(|d| d.is_finite() && *d >= 0.0)
            .map(|d| (d * 1000.0) as u64)
            .unwrap_or(0);

        let format = json["format"]["format_name"]
            .as_str()
            .unwrap_or("unknown")
            .split(',')
            .next()
            .unwrap_or("unknown")
            .to_string();

        let mut media_type = MediaType::Unknown;
        let mut audio_codec = None;
        let mut video_codec = None;
        let mut sample_rate = None;
        let mut channels = None;
        let mut audio_bitrate = None;
        let mut width = None;
        let mut height = None;
        let mut frame_rate = None;
        let mut video_bitrate = None;
        let mut has_audio = false;
        let mut has_video = false;

        if let Some(streams) = json["streams"].as_array() {
            for stream in streams {
                let codec_type = stream["codec_type"].as_str().unwrap_or("");

                match codec_type {
                    "audio" => {
                        has_audio = true;
                        if media_type == MediaType::Unknown {
                            media_type = MediaType::Audio;
                        }
                        audio_codec = stream["codec_name"].as_str().map(String::from);
                        sample_rate = stream["sample_rate"].as_str().and_then(|s| s.parse().ok());
                        channels = stream["channels"].as_u64().map(|c| c as u32);
                        audio_bitrate = stream["bit_rate"].as_str().and_then(|s| s.parse().ok());
                    }
                    "video" => {
                        has_video = true;
                        media_type = MediaType::Video;
                        video_codec = stream["codec_name"].as_str().map(String::from);
                        width = stream["width"].as_u64().map(|w| w as u32);
                        height = stream["height"].as_u64().map(|h| h as u32);
                        video_bitrate = stream["bit_rate"].as_str().and_then(|s| s.parse().ok());

                        // Parse frame rate from "30/1" format
                        if let Some(fr) = stream["r_frame_rate"].as_str() {
                            let parts: Vec<&str> = fr.split('/').collect();
                            if parts.len() == 2 {
                                if let (Ok(num), Ok(den)) =
                                    (parts[0].parse::<f64>(), parts[1].parse::<f64>())
                                {
                                    if den > 0.0 {
                                        frame_rate = Some(num / den);
                                    }
                                }
                            }
                        }
                    }
                    _ => {}
                }
            }
        }

        Ok(MediaInfo {
            path: path.display().to_string(),
            media_type,
            duration_ms,
            file_size,
            format,
            has_audio,
            has_video,
            audio_codec,
            video_codec,
            sample_rate,
            channels,
            audio_bitrate,
            width,
            height,
            frame_rate,
            video_bitrate,
        })
    }
}

// ffmpeg argument construction
//
// Kept as free functions over plain data so the encoding decisions can be
// unit-tested without ffmpeg installed and without a running Tauri app — the
// three operations used to carry three copies of the same 40-line codec match.

/// Whether a trim should attempt a plain remux before falling back to encoding.
///
/// `preserveQuality` means "keep the original streams" — and that is exactly as
/// meaningful for an mp3 as for an mp4. The previous rule additionally required
/// a video container, so every audio trim silently re-encoded (and, with the
/// default `AudioQuality::Medium`, dropped a 320k source to 192k).
fn should_try_stream_copy(config: &TrimConfig) -> bool {
    config.preserve_quality
}

/// ffmpeg flags for a stream copy.
///
/// `-vn` is not optional for an audio target: `-c copy` alone happily muxes an
/// h264 stream into an `.m4a` and exits 0, so the caller gets a file that is
/// reported as audio, named as audio, and contains video.
fn stream_copy_args(format: &OutputFormat) -> Vec<String> {
    let mut args = Vec::new();
    if is_audio_format(format) {
        args.push("-vn".to_string());
    }
    args.extend(["-c".to_string(), "copy".to_string()]);
    args
}

fn is_audio_format(format: &OutputFormat) -> bool {
    matches!(
        format,
        OutputFormat::Mp3
            | OutputFormat::Wav
            | OutputFormat::Aac
            | OutputFormat::M4a
            | OutputFormat::Aiff
            | OutputFormat::Caf
            | OutputFormat::Ogg
            | OutputFormat::Flac
    )
}

/// Output format when the caller did not pick one: keep the input's container.
fn format_from_extension(input_path: &str) -> OutputFormat {
    match Path::new(input_path)
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)
        .as_deref()
    {
        Some("mp3") => OutputFormat::Mp3,
        Some("mp4") | Some("m4v") => OutputFormat::Mp4,
        Some("wav") => OutputFormat::Wav,
        Some("aac") => OutputFormat::Aac,
        Some("m4a") => OutputFormat::M4a,
        Some("aiff") | Some("aif") => OutputFormat::Aiff,
        Some("caf") => OutputFormat::Caf,
        Some("webm") => OutputFormat::Webm,
        Some("ogg") => OutputFormat::Ogg,
        Some("flac") => OutputFormat::Flac,
        _ => OutputFormat::Mp4,
    }
}

/// Appends the format's extension unless the caller already wrote it.
fn build_output_path(base: &str, format: &OutputFormat) -> String {
    let ext = format.extension();
    if base
        .rsplit_once('.')
        .is_some_and(|(_, tail)| tail.eq_ignore_ascii_case(ext))
    {
        base.to_string()
    } else {
        format!("{base}.{ext}")
    }
}

fn audio_codec_args(format: &OutputFormat, quality: &AudioQuality) -> Vec<String> {
    let bitrate = quality.bitrate();
    let kbps = |b: u32| format!("{}k", b / 1000);

    let mut args: Vec<String> = Vec::new();
    match format {
        OutputFormat::Mp3 => {
            args.extend(["-c:a".into(), "libmp3lame".into()]);
            args.extend([
                "-b:a".into(),
                kbps(if bitrate > 0 { bitrate } else { 192_000 }),
            ]);
        }
        OutputFormat::Aac | OutputFormat::M4a | OutputFormat::Mp4 => {
            args.extend(["-c:a".into(), "aac".into()]);
            if bitrate > 0 {
                args.extend(["-b:a".into(), kbps(bitrate)]);
            }
        }
        OutputFormat::Wav | OutputFormat::Caf => {
            args.extend(["-c:a".into(), "pcm_s16le".into()]);
        }
        OutputFormat::Aiff => {
            args.extend(["-c:a".into(), "pcm_s16be".into()]);
        }
        OutputFormat::Flac => {
            args.extend(["-c:a".into(), "flac".into()]);
        }
        OutputFormat::Ogg => {
            args.extend(["-c:a".into(), "libvorbis".into()]);
            if bitrate > 0 {
                args.extend(["-b:a".into(), kbps(bitrate)]);
            }
        }
        OutputFormat::Webm => {
            args.extend(["-c:a".into(), "libopus".into()]);
            if bitrate > 0 {
                args.extend(["-b:a".into(), kbps(bitrate)]);
            }
        }
    }
    args
}

fn video_codec_args(quality: &VideoQuality, explicit_encoder: bool) -> Vec<String> {
    let crf_preset = |crf: &str, preset: &str| -> Vec<String> {
        let mut args: Vec<String> = Vec::new();
        if explicit_encoder {
            args.extend(["-c:v".into(), "libx264".into()]);
        }
        args.extend([
            "-crf".into(),
            crf.into(),
            "-preset".into(),
            preset.into(),
        ]);
        args
    };

    match quality {
        VideoQuality::Low => crf_preset("28", "fast"),
        VideoQuality::Medium => crf_preset("23", "medium"),
        VideoQuality::High => crf_preset("18", "slow"),
        VideoQuality::Original => vec!["-c:v".into(), "copy".into()],
    }
}

/// The encoding half of a trim/convert/extract invocation, after the input.
fn encode_args(
    format: &OutputFormat,
    audio_quality: &AudioQuality,
    video_quality: &VideoQuality,
    source_is_video: bool,
    explicit_video_encoder: bool,
) -> Vec<String> {
    let audio_only = is_audio_format(format);
    let mut args: Vec<String> = Vec::new();

    if audio_only {
        args.push("-vn".into());
    }
    args.extend(audio_codec_args(format, audio_quality));
    if !audio_only && source_is_video {
        args.extend(video_codec_args(video_quality, explicit_video_encoder));
    }
    args
}

impl<R: Runtime> MediaEditor<R> {
    /// Runs one ffmpeg invocation built from a prepared argument list.
    fn run_ffmpeg(
        &self,
        leading: &[String],
        args: &[String],
        output_path: &str,
        operation: &'static str,
        total_duration_ms: u64,
    ) -> Result<()> {
        let mut cmd = Command::new("ffmpeg");
        cmd.args(["-y", "-progress", "pipe:1", "-nostats"]);
        cmd.args(leading);
        cmd.args(args);
        cmd.arg(output_path);
        self.run_ffmpeg_with_progress(cmd, operation, total_duration_ms, output_path)
    }

    /// Trim media file.
    ///
    /// With `preserveQuality: true` this first attempts a real stream copy —
    /// for audio just as much as for video, which is what the API documents.
    /// If the source codecs cannot be remuxed into the requested container,
    /// it falls back to re-encoding and says so in `warning`.
    pub fn trim(&self, config: TrimConfig) -> Result<OperationResult> {
        let _job = self.begin_job("trim")?;
        ensure_ffmpeg()?;
        self.check_input(&config.input_path)?;
        self.check_output(&config.output_path)?;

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
            .clone()
            .unwrap_or_else(|| format_from_extension(&config.input_path));

        if is_audio_format(&format) && !info.has_audio {
            return Err(Error::NoAudioTrack);
        }

        let output_path = build_output_path(&config.output_path, &format);
        self.ensure_output_dir(&output_path)?;

        let duration_ms = config.end_ms - config.start_ms;
        let leading = vec![
            "-ss".to_string(),
            format!("{:.3}", config.start_ms as f64 / 1000.0),
            "-i".to_string(),
            config.input_path.clone(),
            "-t".to_string(),
            format!("{:.3}", duration_ms as f64 / 1000.0),
        ];

        let mut warning = None;

        if should_try_stream_copy(&config) {
            // A plain remux. Costs nothing when it works and fails fast when the
            // codecs do not fit the container, so trying first is strictly better
            // than guessing from the file extension.
            match self.run_ffmpeg(
                &leading,
                &stream_copy_args(&format),
                &output_path,
                "trim",
                duration_ms,
            ) {
                Ok(()) => return self.finish_trim(output_path, duration_ms, None),
                Err(Error::Cancelled) => return Err(Error::Cancelled),
                Err(e) => {
                    log::info!("stream copy not possible ({e}); re-encoding instead");
                    warning = Some(format!(
                        "preserveQuality could not stream copy into {} ({}); the output was re-encoded",
                        format.extension(),
                        e
                    ));
                }
            }
        }

        let args = encode_args(
            &format,
            &config.audio_quality.clone().unwrap_or_default(),
            &config.video_quality.clone().unwrap_or_default(),
            info.media_type == MediaType::Video,
            false,
        );
        self.run_ffmpeg(&leading, &args, &output_path, "trim", duration_ms)?;
        self.finish_trim(output_path, duration_ms, warning)
    }

    fn finish_trim(
        &self,
        output_path: String,
        duration_ms: u64,
        warning: Option<String>,
    ) -> Result<OperationResult> {
        let file_size = fs::metadata(&output_path)?.len();
        Ok(OperationResult {
            success: true,
            output_path,
            duration_ms,
            file_size,
            warning,
        })
    }

    /// Convert media file
    pub fn convert(&self, config: ConvertConfig) -> Result<OperationResult> {
        let _job = self.begin_job("convert")?;
        ensure_ffmpeg()?;
        self.check_input(&config.input_path)?;
        self.check_output(&config.output_path)?;

        let info = self.get_media_info(&config.input_path)?;

        if is_audio_format(&config.format) && !info.has_audio {
            return Err(Error::NoAudioTrack);
        }

        let output_path = build_output_path(&config.output_path, &config.format);
        self.ensure_output_dir(&output_path)?;

        let leading = vec!["-i".to_string(), config.input_path.clone()];
        let args = encode_args(
            &config.format,
            &config.audio_quality.clone().unwrap_or_default(),
            &config.video_quality.clone().unwrap_or_default(),
            info.media_type == MediaType::Video,
            true,
        );

        self.run_ffmpeg(&leading, &args, &output_path, "convert", info.duration_ms)?;

        let output_info = self.get_media_info(&output_path)?;
        Ok(OperationResult {
            success: true,
            output_path,
            duration_ms: output_info.duration_ms,
            file_size: output_info.file_size,
            warning: None,
        })
    }

    /// Extract audio from video
    pub fn extract_audio(&self, config: ExtractAudioConfig) -> Result<OperationResult> {
        let _job = self.begin_job("extractAudio")?;
        ensure_ffmpeg()?;
        self.check_input(&config.input_path)?;
        self.check_output(&config.output_path)?;

        let info = self.get_media_info(&config.input_path)?;
        if !info.has_audio {
            return Err(Error::NoAudioTrack);
        }

        let output_path = build_output_path(&config.output_path, &config.format);
        self.ensure_output_dir(&output_path)?;

        let leading = vec!["-i".to_string(), config.input_path.clone()];
        let mut args = vec!["-vn".to_string()];
        args.extend(audio_codec_args(
            &config.format,
            &config.audio_quality.clone().unwrap_or_default(),
        ));

        self.run_ffmpeg(
            &leading,
            &args,
            &output_path,
            "extractAudio",
            info.duration_ms,
        )?;

        let output_info = self.get_media_info(&output_path)?;
        Ok(OperationResult {
            success: true,
            output_path,
            duration_ms: output_info.duration_ms,
            file_size: output_info.file_size,
            warning: None,
        })
    }
}

impl<R: Runtime> MediaEditor<R> {
    /// Spawns ffplay for `file_path` starting at `start_ms`, tracking stderr in the
    /// background so failures show up in the logs even though we don't block on them.
    fn spawn_ffplay(
        &self,
        file_path: &str,
        start_ms: u64,
        volume: f32,
        has_video: bool,
        has_audio: bool,
        loop_playback: bool,
    ) -> Result<Child> {
        let mut cmd = Command::new("ffplay");
        cmd.args([
            "-autoexit",
            "-volume",
            &format!("{}", (volume.clamp(0.0, 1.0) * 100.0) as u32),
        ]);

        if loop_playback {
            cmd.args(["-loop", "0"]); // 0 = repeat forever
        }

        if start_ms > 0 {
            cmd.args(["-ss", &format!("{:.3}", start_ms as f64 / 1000.0)]);
        }

        if !has_video {
            cmd.arg("-nodisp");
        } else {
            cmd.args(["-window_title", "Media Player"]);
            if !has_audio {
                cmd.arg("-an"); // Video-only source (e.g. muted clip): disable audio processing
            }
        }

        cmd.arg(file_path);
        cmd.stdout(Stdio::null()).stderr(Stdio::piped());

        let mut child = cmd.spawn().map_err(|e| {
            Error::PlaybackError(format!(
                "Failed to run ffplay: {e}. Make sure ffmpeg is installed."
            ))
        })?;

        if let Some(mut stderr) = child.stderr.take() {
            std::thread::spawn(move || {
                use std::io::Read;
                let mut buf = String::new();
                let _ = stderr.read_to_string(&mut buf);
                if !buf.trim().is_empty() {
                    log::warn!("ffplay: {}", buf.trim());
                }
            });
        }

        Ok(child)
    }

    /// Watches the playback we just started and emits `media-toolkit://playback-ended`
    /// when it finishes on its own, so the frontend does not have to poll
    /// `getPlaybackStatus()` on a timer to notice the track is over.
    fn watch_playback(&self, generation: u64) {
        let app = self.app.clone();
        let player = Arc::clone(&self.player);
        std::thread::spawn(move || loop {
            std::thread::sleep(PLAYBACK_WATCH_INTERVAL);

            let Ok(mut state) = player.lock() else { return };
            if state.generation != generation {
                return; // superseded by a newer play/seek/setVolume
            }
            let exited = state.reap_if_exited();
            let still_tracked = state.child.is_some();
            let file_path = state.file_path.clone();
            drop(state);

            if exited {
                let _ = app.emit(
                    "media-toolkit://playback-ended",
                    PlaybackEndedEvent { file_path },
                );
                return;
            }
            if !still_tracked {
                return; // stopped explicitly; stop() is the caller's own signal
            }
        });
    }

    /// Replaces the tracked player with a freshly spawned one.
    fn start_tracked_playback(
        &self,
        file_path: String,
        info: &MediaInfo,
        start_ms: u64,
        volume: f32,
        loop_playback: bool,
    ) -> Result<()> {
        let child = self.spawn_ffplay(
            &file_path,
            start_ms,
            volume,
            info.has_video,
            info.has_audio,
            loop_playback,
        )?;

        let generation = self.generation.fetch_add(1, Ordering::Relaxed) + 1;
        {
            let mut player = lock(&self.player, "player")?;
            player.kill();
            *player = PlayerState {
                child: Some(child),
                file_path: Some(file_path),
                duration_ms: info.duration_ms,
                volume,
                segment_start: Some(Instant::now()),
                position_offset_ms: start_ms,
                paused: false,
                generation,
            };
        }

        if !loop_playback {
            self.watch_playback(generation);
        }
        Ok(())
    }

    /// Start playback using ffplay. Only one file plays at a time — starting a new
    /// one stops whatever was tracked before.
    pub fn play(&self, config: PlayConfig) -> Result<()> {
        ensure_ffmpeg()?;
        self.check_input(&config.file_path)?;

        let info = self.get_media_info(&config.file_path)?;
        let volume = config.volume.unwrap_or(1.0).clamp(0.0, 1.0);
        let start_ms = config.start_ms.unwrap_or(0).min(info.duration_ms);

        self.start_tracked_playback(
            config.file_path.clone(),
            &info,
            start_ms,
            volume,
            config.loop_playback,
        )?;

        log::info!("Playback started: {}", config.file_path);
        Ok(())
    }

    /// Pause playback by suspending the ffplay process (SIGSTOP).
    // ponytail: Unix-only — Windows has no simple process-suspend primitive without
    // extra native APIs, so pause/resume stay NotImplemented there.
    pub fn pause(&self) -> Result<()> {
        let mut player = lock(&self.player, "player")?;
        player.reap_if_exited();
        if player.child.is_none() {
            return Err(Error::NoMediaLoaded);
        }
        if player.paused {
            return Ok(());
        }

        #[cfg(unix)]
        {
            let Some(pid) = player.child.as_ref().map(|c| c.id()) else {
                return Err(Error::NoMediaLoaded);
            };
            let ok = Command::new("kill")
                .args(["-STOP", &pid.to_string()])
                .status()
                .map(|s| s.success())
                .unwrap_or(false);
            if !ok {
                return Err(Error::PlaybackError("Failed to pause ffplay".to_string()));
            }
            if let Some(start) = player.segment_start.take() {
                player.position_offset_ms += start.elapsed().as_millis() as u64;
            }
            player.paused = true;
            Ok(())
        }
        #[cfg(not(unix))]
        {
            log::warn!("Pause is not supported on this platform with the ffplay backend");
            Err(Error::NotImplemented)
        }
    }

    /// Resume playback by resuming the suspended ffplay process (SIGCONT).
    // ponytail: Unix-only, see `pause()`.
    pub fn resume(&self) -> Result<()> {
        let mut player = lock(&self.player, "player")?;
        player.reap_if_exited();
        if player.child.is_none() {
            return Err(Error::NoMediaLoaded);
        }
        if !player.paused {
            return Ok(());
        }

        #[cfg(unix)]
        {
            let Some(pid) = player.child.as_ref().map(|c| c.id()) else {
                return Err(Error::NoMediaLoaded);
            };
            let ok = Command::new("kill")
                .args(["-CONT", &pid.to_string()])
                .status()
                .map(|s| s.success())
                .unwrap_or(false);
            if !ok {
                return Err(Error::PlaybackError("Failed to resume ffplay".to_string()));
            }
            player.segment_start = Some(Instant::now());
            player.paused = false;
            Ok(())
        }
        #[cfg(not(unix))]
        {
            log::warn!("Resume is not supported on this platform with the ffplay backend");
            Err(Error::NotImplemented)
        }
    }

    /// Stop playback — kills only the ffplay process this plugin itself started,
    /// never other ffplay windows the user might have open.
    pub fn stop(&self) -> Result<()> {
        let mut player = lock(&self.player, "player")?;
        let generation = player.generation;
        player.kill();
        *player = PlayerState {
            generation,
            ..PlayerState::default()
        };
        log::info!("Playback stopped");
        Ok(())
    }

    /// Seek by killing and respawning ffplay at the new position.
    // ponytail: ffplay has no live control channel, so seeking always means a
    // kill+respawn (which also un-pauses). A real fix needs a proper playback
    // backend (e.g. rodio) with in-process seek/pause control.
    pub fn seek(&self, config: SeekConfig) -> Result<()> {
        let (file_path, volume) = {
            let mut player = lock(&self.player, "player")?;
            player.reap_if_exited();
            let Some(file_path) = player.file_path.clone() else {
                return Err(Error::NoMediaLoaded);
            };
            (file_path, player.volume)
        };

        let info = self.get_media_info(&file_path)?;
        let target_ms = config.position_ms.min(info.duration_ms);
        self.start_tracked_playback(file_path, &info, target_ms, volume, false)
    }

    /// Get playback status from the tracked ffplay process — real isPlaying/position
    /// data now, instead of the previous always-zero stub.
    pub fn get_playback_status(&self) -> Result<PlaybackStatus> {
        let mut player = lock(&self.player, "player")?;
        player.reap_if_exited();

        Ok(PlaybackStatus {
            is_playing: player.child.is_some() && !player.paused,
            is_paused: player.paused,
            current_position_ms: player.current_position_ms(),
            duration_ms: player.duration_ms,
            volume: player.volume,
            file_path: player.file_path.clone(),
        })
    }

    /// Set volume by killing and respawning ffplay at the current position with the
    /// new volume — see `seek()` for why.
    pub fn set_volume(&self, volume: f32) -> Result<()> {
        let (file_path, position_ms) = {
            let mut player = lock(&self.player, "player")?;
            player.reap_if_exited();
            let Some(file_path) = player.file_path.clone() else {
                return Err(Error::NoMediaLoaded);
            };
            (file_path, player.current_position_ms())
        };

        let volume = volume.clamp(0.0, 1.0);
        let info = self.get_media_info(&file_path)?;
        self.start_tracked_playback(file_path, &info, position_ms, volume, false)
    }

    /// Select media file (not supported on desktop - use dialog plugin instead)
    pub fn select_media_file(&self) -> Result<FileSelectionResult> {
        log::warn!(
            "select_media_file is only supported on Android/iOS. Use tauri-plugin-dialog on desktop."
        );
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
        Ok(PermissionResponse {
            granted: true,
            can_request: false,
        })
    }

    /// Deletes stale files from the plugin's media cache directory.
    ///
    /// The retention window defaults to 24h and is configurable through
    /// `plugins.media-toolkit.cacheMaxAgeHours`.
    pub fn cleanup_cache(&self) -> Result<CleanupResult> {
        let (files_deleted, bytes_freed) =
            crate::paths::cleanup_old_cache(&self.app, self.cache_max_age_hours)?;
        Ok(CleanupResult {
            success: true,
            files_deleted: files_deleted as u32,
            bytes_freed,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn trim_config(input: &str, preserve: bool, format: Option<OutputFormat>) -> TrimConfig {
        TrimConfig {
            input_path: input.to_string(),
            output_path: "/tmp/out".to_string(),
            start_ms: 0,
            end_ms: 1000,
            format,
            audio_quality: None,
            video_quality: None,
            preserve_quality: preserve,
        }
    }

    #[test]
    fn a_stream_copy_into_an_audio_container_drops_the_video() {
        // `-c copy` on its own muxes h264 straight into an .m4a and ffmpeg
        // exits 0, so the caller gets a "successful" audio file full of video.
        let audio = stream_copy_args(&OutputFormat::M4a);
        assert_eq!(audio, ["-vn", "-c", "copy"]);
        assert_eq!(stream_copy_args(&OutputFormat::Mp3), ["-vn", "-c", "copy"]);

        // A video target must keep both streams.
        assert_eq!(stream_copy_args(&OutputFormat::Mp4), ["-c", "copy"]);
        assert_eq!(stream_copy_args(&OutputFormat::Webm), ["-c", "copy"]);
    }

    #[test]
    fn preserve_quality_stream_copies_audio_too() {
        // Regression guard: the old rule required a video container, so an audio
        // trim silently re-encoded (320k -> 192k) despite the caller explicitly
        // asking for the original quality.
        for input in ["/tmp/song.mp3", "/tmp/take.wav", "/tmp/voice.m4a"] {
            let config = trim_config(input, true, None);
            assert!(
                should_try_stream_copy(&config),
                "preserveQuality must attempt a stream copy for {input}"
            );
        }
        assert_eq!(stream_copy_args(&OutputFormat::Mp3), ["-vn", "-c", "copy"]);
    }

    #[test]
    fn without_preserve_quality_there_is_no_stream_copy_attempt() {
        let config = trim_config("/tmp/clip.mp4", false, Some(OutputFormat::Mp4));
        assert!(!should_try_stream_copy(&config));
    }

    #[test]
    fn output_path_gains_the_extension_once() {
        assert_eq!(build_output_path("/a/b", &OutputFormat::Mp3), "/a/b.mp3");
        assert_eq!(
            build_output_path("/a/b.mp3", &OutputFormat::Mp3),
            "/a/b.mp3"
        );
        assert_eq!(
            build_output_path("/a/b.MP3", &OutputFormat::Mp3),
            "/a/b.MP3",
            "an extension the caller already wrote must not be duplicated"
        );
        // A dot inside a name is not an extension match.
        assert_eq!(
            build_output_path("/a/take.1", &OutputFormat::Mp4),
            "/a/take.1.mp4"
        );
    }

    #[test]
    fn format_defaults_to_the_input_container() {
        assert_eq!(
            format_from_extension("/x/clip.WEBM").extension(),
            OutputFormat::Webm.extension()
        );
        assert_eq!(
            format_from_extension("/x/no_extension").extension(),
            OutputFormat::Mp4.extension()
        );
    }

    #[test]
    fn audio_only_targets_drop_the_video_stream() {
        let args = encode_args(
            &OutputFormat::Mp3,
            &AudioQuality::High,
            &VideoQuality::Medium,
            true,
            true,
        );
        assert!(args.contains(&"-vn".to_string()));
        assert!(args.windows(2).any(|w| w == ["-c:a", "libmp3lame"]));
        assert!(
            !args.iter().any(|a| a == "-c:v"),
            "an audio output must never carry video encoder flags: {args:?}"
        );
        assert!(args.windows(2).any(|w| w == ["-b:a", "320k"]));
    }

    #[test]
    fn video_targets_keep_both_streams() {
        let args = encode_args(
            &OutputFormat::Mp4,
            &AudioQuality::Medium,
            &VideoQuality::High,
            true,
            true,
        );
        assert!(!args.contains(&"-vn".to_string()));
        assert!(args.windows(2).any(|w| w == ["-c:a", "aac"]));
        assert!(args.windows(2).any(|w| w == ["-c:v", "libx264"]));
        assert!(args.windows(2).any(|w| w == ["-crf", "18"]));
    }

    #[test]
    fn audio_only_sources_get_no_video_flags_even_for_video_containers() {
        let args = encode_args(
            &OutputFormat::Mp4,
            &AudioQuality::Low,
            &VideoQuality::Original,
            false,
            true,
        );
        assert!(!args.iter().any(|a| a == "-c:v"));
    }

    #[test]
    fn lossless_audio_quality_leaves_the_bitrate_alone() {
        let args = audio_codec_args(&OutputFormat::M4a, &AudioQuality::Lossless);
        assert!(
            !args.iter().any(|a| a == "-b:a"),
            "lossless must not pin a bitrate: {args:?}"
        );
    }

    #[test]
    fn eta_falls_out_of_ffmpeg_speed() {
        // 100s of media left at 2x realtime = 50s of wall clock.
        assert_eq!(estimate_remaining_ms(200_000, 100_000, 2.0), Some(50_000));
        // Finished, stalled or nonsensical readings produce no estimate at all
        // rather than a made-up number.
        assert_eq!(estimate_remaining_ms(200_000, 200_000, 2.0), None);
        assert_eq!(estimate_remaining_ms(200_000, 100_000, 0.0), None);
        assert_eq!(estimate_remaining_ms(0, 0, 1.0), None);
        assert_eq!(estimate_remaining_ms(200_000, 100_000, f64::NAN), None);
    }

    #[test]
    fn the_final_block_reports_one_hundred_percent() {
        // Captured from a real run: a 20s source finishes at out_time_ms
        // 19933333, i.e. 99%. Without special-casing `progress=end` the
        // caller's bar never fills.
        assert_eq!(block_percent("progress=end", 19_933, 20_000), Some(100));
        assert_eq!(block_percent("progress=continue", 19_933, 20_000), Some(99));
        // Still useful when the duration could not be probed.
        assert_eq!(block_percent("progress=end", 0, 0), Some(100));
        assert_eq!(block_percent("progress=continue", 5_000, 0), None);
        // Non-progress lines are not progress blocks.
        assert_eq!(block_percent("speed=1.2x", 1, 2), None);
        assert_eq!(block_percent("out_time_us=5", 1, 2), None);
    }

    #[test]
    fn percentage_never_exceeds_one_hundred() {
        assert_eq!(block_percent("progress=continue", 50_000, 20_000), Some(100));
    }

    #[test]
    fn speed_is_parsed_from_the_progress_stream() {
        assert_eq!(parse_speed("speed=1.03x"), Some(1.03));
        assert_eq!(parse_speed("speed= 12x"), Some(12.0));
        // ffmpeg emits this until it has a measurement; it must clear the
        // previous reading rather than leave a stale ETA in place.
        assert_eq!(parse_speed("speed=N/A"), None);
        assert_eq!(parse_speed("out_time_us=5"), None);
    }

    #[test]
    fn ffmpeg_failures_map_to_the_documented_error_codes() {
        let cases = [
            ("Error ...: No space left on device", "INSUFFICIENT_STORAGE"),
            ("out.mp4: Permission denied", "PERMISSION_DENIED"),
            ("Unknown encoder 'libfdk_aac'", "UNSUPPORTED_CODEC"),
            ("Invalid data found when processing input", "UNSUPPORTED_FORMAT"),
            ("in.mp4: No such file or directory", "INVALID_PATH"),
            ("Conversion failed!", "EXPORT_FAILED"),
        ];
        for (stderr, expected) in cases {
            let error = classify_ffmpeg_failure(stderr, "/tmp/out.mp4");
            assert_eq!(error.code(), expected, "for stderr {stderr:?}");
        }
    }

    #[test]
    fn the_reported_detail_skips_ffmpeg_banner_noise() {
        let stderr = "ffmpeg version 8.1.2 Copyright (c)\n\
                      built with Apple clang\n\
                      configuration: --prefix=/opt\n\
                      libavutil 60. 12.100\n\
                      Output file #0 does not contain any stream\n";
        assert_eq!(
            last_meaningful_line(stderr),
            "Output file #0 does not contain any stream"
        );
    }

    #[test]
    fn an_empty_write_scope_allows_everything() {
        assert!(WriteScope::default().check("/anywhere/at/all.mp4").is_ok());
    }

    #[test]
    fn a_configured_write_scope_rejects_paths_outside_it() {
        let root = std::env::temp_dir().join("media-toolkit-scope-test");
        std::fs::create_dir_all(&root).unwrap();
        let scope = WriteScope(vec![root.clone()]);

        assert!(scope.check(root.join("ok.mp4").to_str().unwrap()).is_ok());

        let outside = scope.check("/etc/definitely-not-here.mp4");
        assert_eq!(
            outside.unwrap_err().code(),
            "PERMISSION_DENIED",
            "writes outside the scope must be refused"
        );

        // ..-escapes are caught before the scope check, but a path that walks
        // back out through an allowed root must not slip through either.
        let escape = root.join("..").join("escaped.mp4");
        assert!(scope.check(escape.to_str().unwrap()).is_err());

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn player_position_is_clamped_to_the_track_length() {
        let state = PlayerState {
            duration_ms: 5_000,
            position_offset_ms: 9_000,
            ..PlayerState::default()
        };
        assert_eq!(state.current_position_ms(), 5_000);
    }

    #[test]
    fn player_position_without_a_known_duration_is_not_clamped() {
        let state = PlayerState {
            duration_ms: 0,
            position_offset_ms: 9_000,
            ..PlayerState::default()
        };
        assert_eq!(state.current_position_ms(), 9_000);
    }
}
