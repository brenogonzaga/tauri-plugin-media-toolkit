//! Playback through ffplay, one file at a time.
//!
//! ffplay has no control channel, so pausing ends the process and resuming,
//! seeking or changing the volume starts a new one where the last one was. It
//! reports its clock on stderr, which is what makes that position exact.

use std::io::Read;
use std::process::{Child, ChildStderr, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use super::lock;
use super::tools::{command, kill, launch_error};
use crate::error::{Error, Result};
use crate::models::{MediaInfo, PlaybackStatus};

/// Called with the file's path when it plays through to its end.
type OnEnded = Arc<dyn Fn(String) + Send + Sync>;

#[derive(Clone)]
pub(super) struct Player {
    state: Arc<Mutex<State>>,
    on_ended: OnEnded,
}

struct State {
    track: Option<Track>,
    /// `None` while paused.
    child: Option<Child>,
    /// Written by the thread following the current process.
    position_ms: Arc<AtomicU64>,
    volume: f32,
}

struct Track {
    path: String,
    duration_ms: u64,
    has_video: bool,
    looping: bool,
}

impl Player {
    pub fn new(on_ended: impl Fn(String) + Send + Sync + 'static) -> Self {
        Self {
            state: Arc::new(Mutex::new(State {
                track: None,
                child: None,
                position_ms: Arc::default(),
                volume: 1.0,
            })),
            on_ended: Arc::new(on_ended),
        }
    }

    /// Plays `media`, replacing whatever was playing.
    pub fn play(
        &self,
        media: MediaInfo,
        start_ms: u64,
        volume: Option<f32>,
        looping: bool,
    ) -> Result<()> {
        let mut state = lock(&self.state);
        state.kill();
        state.volume = volume.unwrap_or(state.volume).clamp(0.0, 1.0);
        state.track = Some(Track {
            path: media.path,
            duration_ms: media.duration_ms,
            has_video: media.has_video,
            looping,
        });
        let started = self.start(&mut state, start_ms.min(media.duration_ms));
        if started.is_err() {
            state.track = None;
        }
        started
    }

    pub fn pause(&self) -> Result<()> {
        let mut state = self.loaded()?;
        state.kill();
        Ok(())
    }

    pub fn resume(&self) -> Result<()> {
        let mut state = self.loaded()?;
        if state.child.is_some() {
            return Ok(());
        }
        let position_ms = state.position_ms.load(Ordering::Relaxed);
        self.start(&mut state, position_ms)
    }

    pub fn stop(&self) {
        let mut state = lock(&self.state);
        state.kill();
        state.track = None;
    }

    pub fn seek(&self, position_ms: u64) -> Result<()> {
        let mut state = self.loaded()?;
        let position_ms = position_ms.min(state.track.as_ref().map_or(0, |t| t.duration_ms));
        self.restart_at(&mut state, position_ms)
    }

    /// Also applies to whatever is played next.
    pub fn set_volume(&self, volume: f32) -> Result<()> {
        let mut state = lock(&self.state);
        state.volume = volume.clamp(0.0, 1.0);
        let position_ms = state.position_ms.load(Ordering::Relaxed);
        self.restart_at(&mut state, position_ms)
    }

    pub fn status(&self) -> PlaybackStatus {
        let state = lock(&self.state);
        let duration_ms = state.track.as_ref().map_or(0, |track| track.duration_ms);
        PlaybackStatus {
            is_playing: state.child.is_some(),
            is_paused: state.track.is_some() && state.child.is_none(),
            current_position_ms: match state.track {
                Some(_) => state.position_ms.load(Ordering::Relaxed).min(duration_ms),
                None => 0,
            },
            duration_ms,
            volume: state.volume,
            file_path: state.track.as_ref().map(|track| track.path.clone()),
        }
    }

    fn loaded(&self) -> Result<std::sync::MutexGuard<'_, State>> {
        let state = lock(&self.state);
        if state.track.is_none() {
            return Err(Error::NoMediaLoaded);
        }
        Ok(state)
    }

    /// Moves to `position_ms`, keeping a paused track paused.
    fn restart_at(&self, state: &mut State, position_ms: u64) -> Result<()> {
        if state.child.is_some() {
            state.kill();
            self.start(state, position_ms)
        } else {
            state.position_ms.store(position_ms, Ordering::Relaxed);
            Ok(())
        }
    }

    fn start(&self, state: &mut State, start_ms: u64) -> Result<()> {
        let Some(track) = state.track.as_ref() else {
            return Err(Error::NoMediaLoaded);
        };

        let mut ffplay = command("ffplay");
        ffplay.args(["-hide_banner", "-autoexit", "-volume"]);
        ffplay.arg(((state.volume * 100.0).round() as u32).to_string());
        if track.looping && start_ms == 0 {
            ffplay.args(["-loop", "0"]);
        }
        if start_ms > 0 {
            ffplay.args(["-ss", &format!("{:.3}", start_ms as f64 / 1000.0)]);
        }
        if track.has_video {
            ffplay.args(["-window_title", "Media Player"]);
        } else {
            ffplay.args(["-nodisp", "-vn"]);
        }
        let mut child = ffplay
            .args(["-i", &track.path])
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| launch_error("ffplay", e))?;

        // Fresh for each process, so a late update from the previous one
        // cannot overwrite the position.
        let position_ms = Arc::new(AtomicU64::new(start_ms));
        let stderr = child.stderr.take().expect("stderr is piped");
        state.position_ms = position_ms.clone();
        state.child = Some(child);

        let player = self.clone();
        std::thread::spawn(move || {
            follow_clock(stderr, &position_ms);
            player.finished(&position_ms, start_ms);
        });
        Ok(())
    }

    /// The process that owned `position_ms`, started at `start_ms`, is gone.
    fn finished(&self, position_ms: &Arc<AtomicU64>, start_ms: u64) {
        let mut state = lock(&self.state);
        if !Arc::ptr_eq(&state.position_ms, position_ms) {
            return;
        }
        // Killed by a pause or a stop rather than finished.
        let Some(mut child) = state.child.take() else {
            return;
        };
        let succeeded = child.wait().is_ok_and(|status| status.success());

        // `-loop` repeats from `-ss`, so a loop that began mid-file is only
        // handed over to ffplay from its second round on.
        let loops = state.track.as_ref().is_some_and(|track| track.looping);
        if loops && succeeded && start_ms > 0 && self.start(&mut state, 0).is_ok() {
            return;
        }

        let Some(track) = state.track.take() else {
            return;
        };
        drop(state);
        if !succeeded {
            log::warn!("ffplay failed while playing {}", track.path);
        }
        (self.on_ended)(track.path);
    }
}

impl State {
    fn kill(&mut self) {
        if let Some(mut child) = self.child.take() {
            let _ = kill(&mut child);
            let _ = child.wait();
        }
    }
}

/// Keeps `position_ms` up to date until the process closes its stderr.
fn follow_clock(mut stderr: ChildStderr, position_ms: &AtomicU64) {
    let mut pending = Vec::new();
    let mut chunk = [0; 1024];
    while let Ok(read @ 1..) = stderr.read(&mut chunk) {
        for byte in &chunk[..read] {
            // Status lines overwrite each other, so they end in `\r`.
            if matches!(byte, b'\r' | b'\n') {
                if let Some(ms) = clock_ms(&String::from_utf8_lossy(&pending)) {
                    position_ms.store(ms, Ordering::Relaxed);
                }
                pending.clear();
            } else {
                pending.push(*byte);
            }
        }
    }
}

/// Reads the clock out of `"   1.05 M-A:  0.000 fd=   0 aq=  178KB …"`.
fn clock_ms(line: &str) -> Option<u64> {
    if !line.contains("fd=") {
        return None;
    }
    let seconds: f64 = line.split_whitespace().next()?.parse().ok()?;
    // "nan" until the first frame is out.
    (seconds.is_finite() && seconds >= 0.0).then_some((seconds * 1000.0) as u64)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_clock_is_read_from_status_lines_only() {
        let line = "   1.05 M-A:  0.000 fd=   0 aq=  178KB vq=    0KB sq=    0B ";
        assert_eq!(clock_ms(line), Some(1_050));
        assert_eq!(clock_ms("    nan    :  0.000 fd=   0 aq=    0KB"), None);
        assert_eq!(clock_ms("  Duration: 00:00:04.00, bitrate: 705 kb/s"), None);
        assert_eq!(clock_ms("    2024            : a metadata tag"), None);
    }

    #[test]
    fn nothing_can_be_controlled_before_something_plays() {
        let player = Player::new(|_| {});
        for outcome in [player.pause(), player.resume(), player.seek(10)] {
            assert_eq!(outcome.unwrap_err().code(), "NO_MEDIA_LOADED");
        }
        player.stop();

        // The volume is remembered instead, as on mobile.
        player.set_volume(3.0).unwrap();
        player.set_volume(0.25).unwrap();
        let status = player.status();
        assert_eq!(status.volume, 0.25);
        assert!(!status.is_playing && !status.is_paused && status.file_path.is_none());
    }
}
