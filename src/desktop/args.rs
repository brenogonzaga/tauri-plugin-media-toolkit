//! ffmpeg arguments for each output format and quality.

use std::path::Path;

use crate::models::{AudioQuality, OutputFormat, VideoQuality};

/// Opus encoders refuse more than this for a single channel.
const OPUS_MAX_BITRATE: u32 = 256_000;

pub(super) fn is_audio_format(format: &OutputFormat) -> bool {
    !matches!(format, OutputFormat::Mp4 | OutputFormat::Webm)
}

/// Keeps the input's container, or the closest one the plugin can write.
pub(super) fn format_from_extension(input_path: &str, has_video: bool) -> OutputFormat {
    match extension(input_path).as_deref() {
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
        _ if has_video => OutputFormat::Mp4,
        _ => OutputFormat::M4a,
    }
}

/// Appends the format's extension unless the caller already wrote it.
pub(super) fn output_path(base: &str, format: &OutputFormat) -> String {
    let wanted = format.extension();
    if extension(base).as_deref() == Some(wanted) {
        base.to_string()
    } else {
        format!("{base}.{wanted}")
    }
}

fn extension(path: &str) -> Option<String> {
    Some(Path::new(path).extension()?.to_str()?.to_ascii_lowercase())
}

/// Copies the streams untouched.
///
/// `-vn` is not optional for an audio target: `-c copy` alone happily muxes an
/// h264 stream into an `.m4a`.
pub(super) fn stream_copy(format: &OutputFormat) -> Vec<String> {
    if is_audio_format(format) {
        owned(&["-vn", "-c", "copy"])
    } else {
        owned(&["-c", "copy"])
    }
}

/// Re-encodes into `format`. Without `with_video`, only the sound is written:
/// ffmpeg would otherwise encode an MP3's cover art as a video.
pub(super) fn encode(
    format: &OutputFormat,
    audio_quality: &AudioQuality,
    video_quality: &VideoQuality,
    with_video: bool,
) -> Vec<String> {
    let mut args = if with_video && !is_audio_format(format) {
        video(format, video_quality)
    } else {
        owned(&["-vn"])
    };
    args.extend(audio(format, audio_quality));
    args
}

fn audio(format: &OutputFormat, quality: &AudioQuality) -> Vec<String> {
    let bitrate = quality.bitrate();
    match format {
        OutputFormat::Mp3 => with_bitrate(
            "libmp3lame",
            // MP3 has no lossless mode to fall back to.
            if bitrate > 0 { bitrate } else { 320_000 },
        ),
        OutputFormat::Aac | OutputFormat::M4a | OutputFormat::Mp4 => with_bitrate("aac", bitrate),
        // Many ffmpeg builds, Homebrew's included, ship Opus but not Vorbis.
        OutputFormat::Ogg | OutputFormat::Webm => {
            with_bitrate("libopus", bitrate.min(OPUS_MAX_BITRATE))
        }
        OutputFormat::Wav | OutputFormat::Caf => owned(&["-c:a", "pcm_s16le"]),
        OutputFormat::Aiff => owned(&["-c:a", "pcm_s16be"]),
        OutputFormat::Flac => owned(&["-c:a", "flac"]),
    }
}

/// A bitrate of 0 leaves the choice to the encoder.
fn with_bitrate(encoder: &str, bitrate: u32) -> Vec<String> {
    let mut args = owned(&["-c:a", encoder]);
    if bitrate > 0 {
        args.extend(["-b:a".into(), format!("{}k", bitrate / 1000)]);
    }
    args
}

fn video(format: &OutputFormat, quality: &VideoQuality) -> Vec<String> {
    if matches!(quality, VideoQuality::Original) {
        return owned(&["-c:v", "copy"]);
    }

    if matches!(format, OutputFormat::Webm) {
        let (crf, speed) = match quality {
            VideoQuality::Low => ("40", "5"),
            VideoQuality::High => ("24", "2"),
            _ => ("32", "4"),
        };
        // A zero bitrate is what makes VP9 honour the CRF.
        return owned(&[
            "-c:v",
            "libvpx-vp9",
            "-crf",
            crf,
            "-b:v",
            "0",
            "-cpu-used",
            speed,
            "-row-mt",
            "1",
        ]);
    }

    let (crf, preset) = match quality {
        VideoQuality::Low => ("28", "fast"),
        VideoQuality::High => ("18", "slow"),
        _ => ("23", "medium"),
    };
    owned(&[
        "-c:v",
        "libx264",
        "-crf",
        crf,
        "-preset",
        preset,
        // Most players only decode 4:2:0, which in turn needs even dimensions;
        // screen recordings often have neither.
        "-pix_fmt",
        "yuv420p",
        "-vf",
        "pad=ceil(iw/2)*2:ceil(ih/2)*2",
    ])
}

fn owned(args: &[&str]) -> Vec<String> {
    args.iter().map(|arg| arg.to_string()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn has(args: &[String], pair: [&str; 2]) -> bool {
        args.windows(2).any(|window| window == pair)
    }

    #[test]
    fn a_stream_copy_into_an_audio_container_drops_the_video() {
        assert_eq!(stream_copy(&OutputFormat::M4a), ["-vn", "-c", "copy"]);
        assert_eq!(stream_copy(&OutputFormat::Mp4), ["-c", "copy"]);
        assert_eq!(stream_copy(&OutputFormat::Webm), ["-c", "copy"]);
    }

    #[test]
    fn the_output_gains_its_extension_once() {
        assert_eq!(output_path("/a/b", &OutputFormat::Mp3), "/a/b.mp3");
        assert_eq!(output_path("/a/b.MP3", &OutputFormat::Mp3), "/a/b.MP3");
        assert_eq!(
            output_path("/a/take.1", &OutputFormat::Mp4),
            "/a/take.1.mp4"
        );
        assert_eq!(output_path("/a.mp4/b", &OutputFormat::Mp4), "/a.mp4/b.mp4");
    }

    #[test]
    fn the_format_defaults_to_the_input_container() {
        let format = |path, has_video| format_from_extension(path, has_video).extension();
        assert_eq!(format("/x/clip.WEBM", true), "webm");
        assert_eq!(format("/x/clip.mov", true), "mp4");
        assert_eq!(format("/x/voice.opus", false), "m4a");
    }

    #[test]
    fn audio_targets_and_audio_sources_never_get_a_video_encoder() {
        for (format, with_video) in [(OutputFormat::Mp3, true), (OutputFormat::Mp4, false)] {
            let args = encode(
                &format,
                &AudioQuality::High,
                &VideoQuality::Medium,
                with_video,
            );
            assert!(args.contains(&"-vn".to_string()), "{args:?}");
            assert!(!args.contains(&"-c:v".to_string()), "{args:?}");
        }
    }

    #[test]
    fn each_video_container_gets_a_codec_it_can_hold() {
        let args = |format| encode(&format, &AudioQuality::Medium, &VideoQuality::High, true);
        let mp4 = args(OutputFormat::Mp4);
        assert!(has(&mp4, ["-c:v", "libx264"]) && has(&mp4, ["-crf", "18"]));
        assert!(has(&mp4, ["-c:a", "aac"]));

        let webm = args(OutputFormat::Webm);
        assert!(has(&webm, ["-c:v", "libvpx-vp9"]) && has(&webm, ["-b:v", "0"]));
        assert!(has(&webm, ["-c:a", "libopus"]));
    }

    #[test]
    fn opus_stays_within_what_one_channel_allows() {
        for format in [OutputFormat::Ogg, OutputFormat::Webm] {
            assert!(has(&audio(&format, &AudioQuality::High), ["-b:a", "256k"]));
        }
    }

    #[test]
    fn lossless_leaves_the_bitrate_to_the_encoder() {
        let m4a = audio(&OutputFormat::M4a, &AudioQuality::Lossless);
        assert_eq!(m4a, ["-c:a", "aac"]);
    }
}
