//! Media information from ffprobe.

use std::path::Path;

use serde_json::Value;

use super::tools::{command, launch_error};
use crate::error::{Error, Result};
use crate::models::{MediaInfo, MediaType};

pub(super) fn media_info(path: &str) -> Result<MediaInfo> {
    let file_size = std::fs::metadata(path)?.len();
    let output = command("ffprobe")
        .args(["-v", "quiet", "-print_format", "json"])
        .args(["-show_format", "-show_streams", "-i", path])
        .output()
        .map_err(|e| launch_error("ffprobe", e))?;

    if !output.status.success() {
        return Err(Error::UnsupportedFormat(format!(
            "ffprobe could not read {path}"
        )));
    }

    let report: Value = serde_json::from_slice(&output.stdout)
        .map_err(|e| Error::FFmpegError(format!("unreadable ffprobe report: {e}")))?;
    let mut info = parse(path, file_size, &report);
    if report["format"]["format_name"] == "aac" {
        info.duration_ms = raw_aac_duration_ms(path).unwrap_or(info.duration_ms);
    }
    Ok(info)
}

/// A raw AAC file does not say how long it is, so ffprobe guesses it from the
/// bitrate at the start: a minute that is mostly silent can come out as 20
/// seconds. The end of its last packet is exact.
fn raw_aac_duration_ms(path: &str) -> Option<u64> {
    let output = command("ffprobe")
        .args(["-v", "quiet", "-select_streams", "a:0"])
        .args(["-show_entries", "packet=pts_time,duration_time"])
        .args(["-of", "csv=p=0", "-i", path])
        .output()
        .ok()?;
    let packets = String::from_utf8(output.stdout).ok()?;
    let (start, duration) = packets.trim_end().lines().last()?.split_once(',')?;
    let seconds = start.parse::<f64>().ok()? + duration.trim().parse::<f64>().ok()?;
    Some((seconds * 1000.0).round() as u64)
}

fn parse(path: &str, file_size: u64, report: &Value) -> MediaInfo {
    let streams: &[Value] = report["streams"].as_array().map_or(&[], Vec::as_slice);
    let audio = streams.iter().find(|s| s["codec_type"] == "audio");
    // Cover art is stored as a video stream, which does not make a song a video.
    let video = streams
        .iter()
        .find(|s| s["codec_type"] == "video" && s["disposition"]["attached_pic"] != 1);

    let number = |stream: Option<&Value>, key: &str| -> Option<u32> {
        let value = &stream?[key];
        value
            .as_u64()
            .and_then(|n| n.try_into().ok())
            .or_else(|| value.as_str()?.parse().ok())
    };
    let codec = |stream: Option<&Value>| stream?["codec_name"].as_str().map(String::from);

    MediaInfo {
        path: path.to_string(),
        media_type: match (video, audio) {
            (Some(_), _) => MediaType::Video,
            (None, Some(_)) => MediaType::Audio,
            (None, None) => MediaType::Unknown,
        },
        duration_ms: report["format"]["duration"]
            .as_str()
            .and_then(|seconds| seconds.parse::<f64>().ok())
            .filter(|seconds| seconds.is_finite() && *seconds >= 0.0)
            .map_or(0, |seconds| (seconds * 1000.0).round() as u64),
        file_size,
        format: container(path, report["format"]["format_name"].as_str().unwrap_or("")),
        has_audio: audio.is_some(),
        has_video: video.is_some(),
        audio_codec: codec(audio),
        video_codec: codec(video),
        sample_rate: number(audio, "sample_rate"),
        channels: number(audio, "channels"),
        audio_bitrate: number(audio, "bit_rate"),
        width: number(video, "width"),
        height: number(video, "height"),
        frame_rate: video.and_then(|stream| {
            // The average survives variable frame rates; `r_frame_rate` is the
            // container's time base for those, e.g. 1000 fps.
            rate(&stream["avg_frame_rate"]).or_else(|| rate(&stream["r_frame_rate"]))
        }),
        video_bitrate: number(video, "bit_rate"),
    }
}

/// ffprobe names a demuxer ("mov,mp4,m4a,…", "matroska,webm"), so the file's
/// own extension decides which of the names applies.
fn container(path: &str, format_name: &str) -> String {
    let extension = Path::new(path)
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    let mut names = format_name.split(',').filter(|name| !name.is_empty());
    let first = names.clone().next().unwrap_or("unknown");
    names
        .find(|name| *name == extension)
        .unwrap_or(first)
        .to_string()
}

/// Parses a ratio such as "30000/1001".
fn rate(value: &Value) -> Option<f64> {
    let (numerator, denominator) = value.as_str()?.split_once('/')?;
    let rate = numerator.parse::<f64>().ok()? / denominator.parse::<f64>().ok()?;
    (rate.is_finite() && rate > 0.0).then_some(rate)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn reads_a_video_with_sound() {
        let report = json!({
            "format": { "format_name": "mov,mp4,m4a,3gp,3g2,mj2", "duration": "6.016000" },
            "streams": [
                { "codec_type": "video", "codec_name": "h264", "width": 320, "height": 240,
                  "avg_frame_rate": "30000/1001", "r_frame_rate": "30/1", "bit_rate": "394012" },
                { "codec_type": "audio", "codec_name": "aac", "sample_rate": "48000",
                  "channels": 2, "bit_rate": "69234" }
            ]
        });
        let info = parse("/x/clip.mp4", 42, &report);
        assert_eq!(info.media_type, MediaType::Video);
        assert_eq!(info.format, "mp4");
        assert_eq!(info.duration_ms, 6016);
        assert_eq!((info.width, info.height), (Some(320), Some(240)));
        assert_eq!((info.sample_rate, info.channels), (Some(48_000), Some(2)));
        assert!((info.frame_rate.unwrap() - 29.97).abs() < 0.01);
        assert_eq!(info.video_bitrate, Some(394_012));
    }

    #[test]
    fn cover_art_does_not_turn_a_song_into_a_video() {
        let report = json!({
            "format": { "format_name": "mp3", "duration": "4.0" },
            "streams": [
                { "codec_type": "audio", "codec_name": "mp3" },
                { "codec_type": "video", "codec_name": "mjpeg", "width": 64,
                  "disposition": { "attached_pic": 1 } }
            ]
        });
        let info = parse("/x/song.mp3", 1, &report);
        assert_eq!(info.media_type, MediaType::Audio);
        assert!(!info.has_video && info.width.is_none());
    }

    #[test]
    fn the_container_name_follows_the_extension_when_it_applies() {
        assert_eq!(container("/x/a.webm", "matroska,webm"), "webm");
        assert_eq!(container("/x/a.mkv", "matroska,webm"), "matroska");
        assert_eq!(container("/x/a", ""), "unknown");
    }

    #[test]
    fn missing_or_senseless_fields_stay_empty() {
        let report = json!({
            "format": { "duration": "N/A" },
            "streams": [{ "codec_type": "video", "avg_frame_rate": "0/0", "r_frame_rate": "0/0" }]
        });
        let info = parse("/x/a.bin", 1, &report);
        assert_eq!(info.duration_ms, 0);
        assert!(info.frame_rate.is_none() && info.video_codec.is_none());
    }
}
