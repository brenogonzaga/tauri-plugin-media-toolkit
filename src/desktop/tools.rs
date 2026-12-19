//! Launching the ffmpeg command-line tools and making sense of their failures.

use std::io;
use std::process::{Child, Command, Stdio};

use crate::error::Error;

/// A command for one of the ffmpeg tools, with the environment they need.
pub(super) fn command(program: &str) -> Command {
    let mut command = Command::new(program);
    // ffmpeg takes keystrokes from an inherited terminal.
    command.stdin(Stdio::null());

    // An app started from the Finder or a desktop launcher gets a bare PATH,
    // without the directories package managers install ffmpeg into.
    #[cfg(unix)]
    command.env(
        "PATH",
        format!(
            "{}:/opt/homebrew/bin:/usr/local/bin:/opt/local/bin",
            std::env::var("PATH").unwrap_or_default()
        ),
    );

    // Without this every call flashes a console window over the app.
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }

    command
}

/// Ends a process started from a [`command`].
pub(super) fn kill(child: &mut Child) -> io::Result<()> {
    // Chocolatey and Scoop put a launcher on the PATH that runs the real tool,
    // which would go on playing or encoding without it.
    #[cfg(windows)]
    let _ = command("taskkill")
        .args(["/T", "/F", "/PID", &child.id().to_string()])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    child.kill()
}

/// Explains why a tool could not be started at all.
pub(super) fn launch_error(program: &str, error: io::Error) -> Error {
    if error.kind() == io::ErrorKind::NotFound {
        Error::FFmpegError(format!(
            "{program} was not found. Install FFmpeg to use media features on desktop."
        ))
    } else {
        Error::FFmpegError(format!("{program} could not be started: {error}"))
    }
}

/// Turns the stderr of a failed run (at `-v error`) into a typed error.
pub(super) fn classify_failure(stderr: &str) -> Error {
    let detail = first_complaint(stderr);
    let lower = stderr.to_ascii_lowercase();
    let mentions = |needles: &[&str]| needles.iter().any(|needle| lower.contains(needle));

    if mentions(&["no space left on device"]) {
        Error::InsufficientStorage(detail)
    } else if mentions(&["permission denied", "operation not permitted"]) {
        Error::PermissionDenied(detail)
    } else if mentions(&[
        "unknown encoder",
        "encoder not found",
        "unknown decoder",
        "decoder not found",
        "not currently supported in container",
        "are supported for",
    ]) {
        Error::UnsupportedCodec(detail)
    } else if mentions(&[
        "invalid data found",
        "could not find codec parameters",
        "does not contain any stream",
    ]) {
        Error::UnsupportedFormat(detail)
    } else if mentions(&["no such file or directory"]) {
        Error::InvalidPath(detail)
    } else {
        Error::ExportFailed(detail)
    }
}

/// The line naming the cause; everything after it is fallout from it.
fn first_complaint(stderr: &str) -> String {
    stderr
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        // "[webm @ 0x7b49013700] Only VP8…": the address means nothing to anyone.
        .map(|line| match line.split_once("] ") {
            Some((tag, rest)) if tag.starts_with('[') => rest,
            _ => line,
        })
        .unwrap_or("ffmpeg failed without saying why")
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn failures_map_to_the_documented_codes() {
        let cases = [
            (
                "av_interleaved_write_frame(): No space left on device",
                "INSUFFICIENT_STORAGE",
            ),
            ("out.mp4: Permission denied", "PERMISSION_DENIED"),
            ("Unknown encoder 'libfdk_aac'", "UNSUPPORTED_CODEC"),
            (
                "[webm @ 0x7b4] Only VP8 or VP9 or AV1 video and Vorbis or Opus audio and WebVTT subtitles are supported for WebM.",
                "UNSUPPORTED_CODEC",
            ),
            (
                "in.mp4: Invalid data found when processing input",
                "UNSUPPORTED_FORMAT",
            ),
            ("in.mp4: No such file or directory", "INVALID_PATH"),
            ("Conversion failed!", "EXPORT_FAILED"),
            ("", "EXPORT_FAILED"),
        ];
        for (stderr, code) in cases {
            assert_eq!(classify_failure(stderr).code(), code, "for {stderr:?}");
        }
    }

    #[test]
    fn the_cause_is_reported_without_its_fallout() {
        let stderr = "[webm @ 0x7b49013700] Only VP8 is supported for WebM.\n\
                      [out#0/webm @ 0x7b4] Could not write header\n\
                      Nothing was written into output file\n";
        assert_eq!(first_complaint(stderr), "Only VP8 is supported for WebM.");
    }

    #[test]
    fn a_missing_tool_says_what_to_install() {
        let error = command("surely-not-a-real-tool").spawn().unwrap_err();
        let message = launch_error("ffmpeg", error).to_string();
        assert!(message.contains("Install FFmpeg"), "{message}");
    }
}
