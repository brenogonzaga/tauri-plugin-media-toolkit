//! Running ffmpeg: one cancellable operation at a time, with progress.

use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Mutex;

use super::lock;
use super::tools::{classify_failure, kill, launch_error};
use crate::error::{Error, Result};

/// The slot the running operation occupies, so `cancel()` has something to stop.
#[derive(Default)]
pub(super) struct Jobs(Mutex<State>);

#[derive(Default)]
struct State {
    operation: Option<&'static str>,
    child: Option<Child>,
    cancelled: bool,
}

/// Occupies the slot for a whole operation, which can take more than one
/// ffmpeg run: a trim tries a stream copy before re-encoding.
pub(super) struct Job<'a>(&'a Jobs);

impl Jobs {
    pub fn begin(&self, operation: &'static str) -> Result<Job<'_>> {
        let mut state = lock(&self.0);
        if let Some(running) = state.operation {
            return Err(Error::ExportFailed(format!(
                "another operation ({running}) is already running; cancel it first"
            )));
        }
        state.operation = Some(operation);
        Ok(Job(self))
    }

    /// Kills the running ffmpeg; its operation then fails with `Cancelled`.
    pub fn cancel(&self) -> Result<()> {
        let mut state = lock(&self.0);
        if state.operation.is_none() {
            return Err(Error::NoMediaLoaded);
        }
        state.cancelled = true;
        if let Some(child) = state.child.as_mut() {
            kill(child)?;
        }
        Ok(())
    }
}

impl Drop for Job<'_> {
    fn drop(&mut self) {
        *lock(&self.0 .0) = State::default();
    }
}

impl Job<'_> {
    /// Runs one ffmpeg command built with `-progress pipe:1`, reporting each
    /// new percentage together with the estimated time left in milliseconds.
    pub fn run(
        &self,
        mut command: Command,
        total_ms: u64,
        mut on_progress: impl FnMut(u32, Option<u64>),
    ) -> Result<()> {
        let (stdout, mut stderr) = {
            let mut state = lock(&self.0 .0);
            if state.cancelled {
                return Err(Error::Cancelled);
            }
            let mut child = command
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
                .map_err(|e| launch_error("ffmpeg", e))?;
            let pipes = (child.stdout.take(), child.stderr.take());
            state.child = Some(child);
            (
                pipes.0.expect("stdout is piped"),
                pipes.1.expect("stderr is piped"),
            )
        };

        // Drained on the side: a full stderr pipe would stall ffmpeg.
        let complaints = std::thread::spawn(move || {
            let mut text = Vec::new();
            let _ = stderr.read_to_end(&mut text);
            String::from_utf8_lossy(&text).into_owned()
        });

        let mut progress = Progress::new(total_ms);
        for line in BufReader::new(stdout).lines().map_while(|line| line.ok()) {
            if let Some((percent, eta_ms)) = progress.read(line.trim()) {
                on_progress(percent, eta_ms);
            }
        }
        let complaints = complaints.join().unwrap_or_default();

        // ffmpeg closed its output, so this does not wait long with the lock.
        let mut state = lock(&self.0 .0);
        let status = match state.child.take() {
            Some(mut child) => child.wait()?,
            None => return Err(Error::Cancelled),
        };
        if state.cancelled {
            return Err(Error::Cancelled);
        }
        if status.success() {
            Ok(())
        } else {
            Err(classify_failure(&complaints))
        }
    }
}

/// Follows ffmpeg's `-progress` stream: `key=value` lines in blocks that end
/// with `progress=continue` or `progress=end`.
struct Progress {
    total_ms: u64,
    done_ms: u64,
    speed: Option<f64>,
    last_percent: Option<u32>,
}

impl Progress {
    fn new(total_ms: u64) -> Self {
        Self {
            total_ms,
            done_ms: 0,
            speed: None,
            last_percent: None,
        }
    }

    /// The percentage and estimate to report, when `line` changes them.
    fn read(&mut self, line: &str) -> Option<(u32, Option<u64>)> {
        let (key, value) = line.split_once('=')?;
        match key {
            "out_time_us" => {
                // Negative, or "N/A", until the first frame is out.
                // It can also step back a little, when there is more than one stream.
                if let Ok(us) = value.trim().parse::<u64>() {
                    self.done_ms = self.done_ms.max(us / 1000);
                }
                None
            }
            "speed" => {
                self.speed = value.trim().trim_end_matches('x').parse().ok();
                None
            }
            "progress" => {
                let percent = match value {
                    // The last frame lands one frame short of the duration, so
                    // the timestamp alone would stop at 99.
                    "end" => 100,
                    _ if self.total_ms == 0 => return None,
                    _ => (self.done_ms * 100 / self.total_ms).min(99) as u32,
                };
                if self.last_percent.replace(percent) == Some(percent) {
                    return None;
                }
                Some((percent, self.remaining_ms()))
            }
            _ => None,
        }
    }

    fn remaining_ms(&self) -> Option<u64> {
        let left_ms = self
            .total_ms
            .checked_sub(self.done_ms)
            .filter(|ms| *ms > 0)?;
        let speed = self.speed.filter(|speed| *speed > 0.0)?;
        Some((left_ms as f64 / speed) as u64)
    }
}

/// An output written under another name and moved into place once complete.
///
/// ffmpeg truncates its output before it knows whether it can write it, so
/// aiming it at the destination would lose whatever was there on failure —
/// including the input itself, when both paths are the same.
pub(super) struct PartialFile {
    path: PathBuf,
    destination: PathBuf,
}

impl PartialFile {
    pub fn for_destination(destination: &str) -> Self {
        let destination = PathBuf::from(destination);
        // The extension stays last because ffmpeg picks the container from it.
        let name = destination
            .file_name()
            .unwrap_or_default()
            .to_string_lossy();
        Self {
            path: destination.with_file_name(format!(".partial-{name}")),
            destination,
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn commit(self) -> Result<()> {
        Ok(std::fs::rename(&self.path, &self.destination)?)
    }
}

impl Drop for PartialFile {
    fn drop(&mut self) {
        // Already gone after a commit.
        let _ = std::fs::remove_file(&self.path);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_operation_at_a_time() {
        let jobs = Jobs::default();
        let job = jobs.begin("trim").unwrap();
        let refused = jobs.begin("convert").err().unwrap();
        assert!(refused.to_string().contains("trim"), "{refused}");
        drop(job);
        assert!(jobs.begin("convert").is_ok());
    }

    #[test]
    fn cancelling_needs_something_to_cancel() {
        let jobs = Jobs::default();
        assert_eq!(jobs.cancel().unwrap_err().code(), "NO_MEDIA_LOADED");
    }

    #[test]
    fn a_cancelled_operation_does_not_start_its_next_run() {
        let jobs = Jobs::default();
        let job = jobs.begin("trim").unwrap();
        jobs.cancel().unwrap();
        let outcome = job.run(Command::new("surely-not-a-real-tool"), 0, |_, _| {});
        assert_eq!(outcome.unwrap_err().code(), "CANCELLED");
    }

    #[test]
    fn progress_reports_each_percentage_once_and_always_fills_up() {
        let mut progress = Progress::new(20_000);
        assert_eq!(progress.read("out_time_us=10000000"), None);
        assert_eq!(progress.read("speed=2.0x"), None);
        assert_eq!(progress.read("progress=continue"), Some((50, Some(5_000))));
        assert_eq!(progress.read("progress=continue"), None);
        progress.read("out_time_us=9000000");
        assert_eq!(progress.read("progress=continue"), None);
        // A real 20 s file ends at 19.93 s.
        progress.read("out_time_us=19933333");
        assert_eq!(progress.read("progress=end").unwrap().0, 100);
    }

    #[test]
    fn progress_makes_no_estimate_it_cannot_support() {
        let mut progress = Progress::new(20_000);
        progress.read("out_time_us=N/A");
        progress.read("speed=N/A");
        assert_eq!(progress.read("progress=continue"), Some((0, None)));

        let mut unknown_length = Progress::new(0);
        unknown_length.read("out_time_us=5000000");
        assert_eq!(unknown_length.read("progress=continue"), None);
        assert_eq!(unknown_length.read("progress=end"), Some((100, None)));
    }

    #[test]
    fn a_partial_file_replaces_the_destination_only_when_committed() {
        let dir =
            std::env::temp_dir().join(format!("media-toolkit-partial-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let destination = dir.join("song.mp3");
        std::fs::write(&destination, "original").unwrap();
        let target = destination.to_str().unwrap();

        let abandoned = PartialFile::for_destination(target);
        std::fs::write(abandoned.path(), "half").unwrap();
        assert_eq!(abandoned.path().extension().unwrap(), "mp3");
        drop(abandoned);
        assert_eq!(std::fs::read_to_string(&destination).unwrap(), "original");

        let finished = PartialFile::for_destination(target);
        std::fs::write(finished.path(), "done").unwrap();
        finished.commit().unwrap();
        assert_eq!(std::fs::read_to_string(&destination).unwrap(), "done");
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);

        std::fs::remove_dir_all(dir).unwrap();
    }
}
