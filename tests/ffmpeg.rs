//! Exercises the desktop backend against the real ffmpeg tools.
//!
//! Ignored by default because it needs ffmpeg, ffprobe and ffplay installed:
//! `cargo test --test ffmpeg -- --ignored`
#![cfg(desktop)]

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use tauri::test::{mock_builder, mock_context, noop_assets, MockRuntime};
use tauri::{App, Listener};
use tauri_plugin_media_toolkit::*;

struct Bench {
    app: App<MockRuntime>,
    dir: PathBuf,
}

impl Bench {
    fn new(name: &str) -> Self {
        Self::with_config(name, serde_json::json!({}))
    }

    fn with_config(name: &str, config: serde_json::Value) -> Self {
        let dir = std::env::temp_dir().join(format!("media-toolkit-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut context = mock_context(noop_assets());
        context
            .config_mut()
            .plugins
            .0
            .insert("media-toolkit".into(), config);
        let app = mock_builder().plugin(init()).build(context).unwrap();
        Self { app, dir }
    }

    fn media(&self) -> &MediaEditor<MockRuntime> {
        self.app.media_toolkit()
    }

    fn path(&self, name: &str) -> String {
        self.dir.join(name).to_str().unwrap().to_string()
    }

    /// Generates a file with ffmpeg's synthetic sources.
    fn make(&self, name: &str, args: &str) -> String {
        let path = self.path(name);
        let output = Command::new("ffmpeg")
            .args(["-nostdin", "-v", "error", "-y"])
            .args(args.split_whitespace())
            .arg(&path)
            .output()
            .expect("ffmpeg is installed");
        assert!(output.status.success(), "{name}: {output:?}");
        path
    }

    fn tone(&self, name: &str, seconds: u32, rate: u32, channels: u32) -> String {
        self.make(
            name,
            &format!("-f lavfi -i sine=440:sample_rate={rate}:duration={seconds} -ac {channels}"),
        )
    }

    fn clip(&self, name: &str, seconds: u32, size: &str) -> String {
        self.make(
            name,
            &format!(
                "-f lavfi -i testsrc2=size={size}:rate=30:duration={seconds} \
                 -f lavfi -i sine=440:sample_rate=48000:duration={seconds} -ac 2"
            ),
        )
    }

    fn files(&self) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(&self.dir)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }

    fn events(&self, name: &str) -> Arc<Mutex<Vec<serde_json::Value>>> {
        let events = Arc::new(Mutex::new(Vec::new()));
        let sink = events.clone();
        self.app.listen_any(name, move |event| {
            let payload = serde_json::from_str(event.payload()).unwrap();
            sink.lock().unwrap().push(payload);
        });
        events
    }
}

impl Drop for Bench {
    fn drop(&mut self) {
        let _ = self.media().stop();
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn convert(input: &str, output: &str, format: OutputFormat) -> ConvertConfig {
    ConvertConfig {
        input_path: input.into(),
        output_path: output.into(),
        format,
        audio_quality: None,
        video_quality: Some(VideoQuality::Low),
    }
}

fn trim(input: &str, output: &str, start_ms: u64, end_ms: u64, preserve: bool) -> TrimConfig {
    TrimConfig {
        input_path: input.into(),
        output_path: output.into(),
        start_ms,
        end_ms,
        format: None,
        audio_quality: None,
        video_quality: None,
        preserve_quality: preserve,
    }
}

fn play(path: &str, start_ms: u64, looping: bool) -> PlayConfig {
    PlayConfig {
        file_path: path.into(),
        start_ms: Some(start_ms),
        volume: Some(0.0),
        loop_playback: looping,
    }
}

fn near(actual: u64, expected: u64, tolerance: u64) -> bool {
    actual.abs_diff(expected) <= tolerance
}

fn wait_until(what: &str, test: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(30);
    while !test() {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
#[ignore = "needs ffmpeg"]
fn every_audio_format_is_written_at_every_quality() {
    let bench = Bench::new("audio");
    let sources = [
        bench.tone("voice.wav", 2, 16_000, 1),
        bench.tone("mono.wav", 2, 44_100, 1),
        bench.tone("stereo.wav", 2, 48_000, 2),
    ];
    let formats = [
        (OutputFormat::Mp3, "mp3"),
        (OutputFormat::Aac, "aac"),
        (OutputFormat::M4a, "aac"),
        (OutputFormat::Ogg, "opus"),
        (OutputFormat::Flac, "flac"),
        (OutputFormat::Wav, "pcm_s16le"),
        (OutputFormat::Caf, "pcm_s16le"),
        (OutputFormat::Aiff, "pcm_s16be"),
    ];
    let qualities = [
        AudioQuality::Low,
        AudioQuality::Medium,
        AudioQuality::High,
        AudioQuality::Lossless,
    ];

    for source in &sources {
        for (format, codec) in &formats {
            for quality in &qualities {
                let case = format!("{source} -> {format:?} {quality:?}");
                let result = bench
                    .media()
                    .convert(ConvertConfig {
                        audio_quality: Some(quality.clone()),
                        ..convert(source, &bench.path("out"), format.clone())
                    })
                    .unwrap_or_else(|e| panic!("{case}: {e}"));
                assert!(near(result.duration_ms, 2_000, 250), "{case}: {result:?}");

                let info = bench.media().get_media_info(&result.output_path).unwrap();
                assert_eq!(info.audio_codec.as_deref(), Some(*codec), "{case}");
                assert_eq!(info.media_type, MediaType::Audio, "{case}");
                assert_eq!(info.format, format.extension(), "{case}");
            }
        }
    }
}

#[test]
#[ignore = "needs ffmpeg"]
fn raw_aac_is_as_long_as_its_sound() {
    let bench = Bench::new("raw-aac");
    // Silence takes next to no space, which misleads a guess from the bitrate.
    let source = bench.make(
        "quiet.aac",
        "-f lavfi -i sine=440:duration=2,apad=whole_dur=8 -b:a 192k",
    );
    let info = bench.media().get_media_info(&source).unwrap();
    assert!(near(info.duration_ms, 8_000, 100), "{info:?}");

    let end = trim(&source, &bench.path("end"), 6_000, 7_500, true);
    let result = bench.media().trim(end).unwrap();
    assert!(near(result.duration_ms, 1_500, 100), "{result:?}");
}

#[test]
#[ignore = "needs ffmpeg"]
fn videos_convert_between_containers() {
    let bench = Bench::new("video");
    let mp4 = bench.clip("clip.mp4", 2, "320x240");

    let webm = bench
        .media()
        .convert(convert(&mp4, &bench.path("out"), OutputFormat::Webm))
        .unwrap();
    let info = bench.media().get_media_info(&webm.output_path).unwrap();
    assert_eq!(info.video_codec.as_deref(), Some("vp9"));
    assert_eq!(info.audio_codec.as_deref(), Some("opus"));
    assert_eq!(info.format, "webm");

    // A browser screen recording: odd dimensions, full chroma.
    let odd = bench.make(
        "odd.webm",
        "-f lavfi -i testsrc=size=321x241:rate=30:duration=1 -pix_fmt yuv444p -c:v libvpx-vp9",
    );
    let info = bench.media().get_media_info(&odd).unwrap();
    assert_eq!((info.width, info.height), (Some(321), Some(241)));
    let result = bench
        .media()
        .convert(convert(&odd, &bench.path("even"), OutputFormat::Mp4))
        .unwrap();
    let info = bench.media().get_media_info(&result.output_path).unwrap();
    assert_eq!((info.width, info.height), (Some(322), Some(242)));
    assert!(!info.has_audio);

    let untouched = bench.media().convert(ConvertConfig {
        video_quality: Some(VideoQuality::Original),
        ..convert(&mp4, &bench.path("copy"), OutputFormat::Webm)
    });
    assert_eq!(untouched.unwrap_err().code(), "UNSUPPORTED_CODEC");
}

#[test]
#[ignore = "needs ffmpeg"]
fn sound_is_extracted_from_video() {
    let bench = Bench::new("extract");
    let clip = bench.clip("clip.mp4", 2, "320x240");
    let silent = bench.make(
        "silent.mp4",
        "-f lavfi -i testsrc2=size=320x240:rate=30:duration=1",
    );
    let extract = |input: &str, format| {
        bench.media().extract_audio(ExtractAudioConfig {
            input_path: input.into(),
            output_path: bench.path("sound"),
            format,
            audio_quality: None,
        })
    };

    for format in [OutputFormat::Mp3, OutputFormat::Wav, OutputFormat::Mp4] {
        let result = extract(&clip, format).unwrap();
        let info = bench.media().get_media_info(&result.output_path).unwrap();
        assert!(info.has_audio && !info.has_video, "{info:?}");
    }
    let refused = extract(&silent, OutputFormat::Mp3).unwrap_err();
    assert_eq!(refused.code(), "NO_AUDIO_TRACK");
}

#[test]
#[ignore = "needs ffmpeg"]
fn trims_by_copying_or_encoding() {
    let bench = Bench::new("trim");
    let song = bench.make(
        "song.mp3",
        "-f lavfi -i sine=440:sample_rate=44100:duration=6 -b:a 320k",
    );
    let clip = bench.clip("clip.mp4", 6, "320x240");

    let copied = bench
        .media()
        .trim(trim(&song, &bench.path("copied"), 1_000, 3_000, true))
        .unwrap();
    assert!(copied.output_path.ends_with("copied.mp3") && copied.warning.is_none());
    assert!(near(copied.duration_ms, 2_000, 100), "{copied:?}");
    let info = bench.media().get_media_info(&copied.output_path).unwrap();
    assert!(info.audio_bitrate.unwrap() > 300_000, "{info:?}");

    let encoded = bench
        .media()
        .trim(trim(&clip, &bench.path("encoded"), 1_000, 3_000, false))
        .unwrap();
    assert!(near(encoded.duration_ms, 2_000, 100), "{encoded:?}");

    // PCM does not fit an MP3, so the copy gives way to an encode.
    let pcm = bench.tone("pcm.wav", 3, 44_100, 1);
    let fallback = bench
        .media()
        .trim(TrimConfig {
            format: Some(OutputFormat::Mp3),
            ..trim(&pcm, &bench.path("fallback"), 0, 1_000, true)
        })
        .unwrap();
    assert!(fallback.warning.unwrap().contains("re-encoded"));

    for (start, end) in [(3_000, 1_000), (0, 60_000), (1_000, 1_000)] {
        let refused = bench
            .media()
            .trim(trim(&song, &bench.path("x"), start, end, true));
        assert_eq!(refused.unwrap_err().code(), "INVALID_TIME_RANGE");
    }
}

#[test]
#[ignore = "needs ffmpeg"]
fn files_already_there_survive_a_failure() {
    let bench = Bench::new("survive");
    let song = bench.tone("song.wav", 4, 44_100, 1);

    // Same input and output: replaced by the result, never lost.
    let result = bench
        .media()
        .trim(trim(&song, &bench.path("song"), 0, 1_000, true))
        .unwrap();
    assert_eq!(result.output_path, song);
    assert!(near(result.duration_ms, 1_000, 50), "{result:?}");

    let broken = bench.path("broken.mp4");
    std::fs::write(&broken, "not a video").unwrap();
    std::fs::write(bench.path("kept.webm"), "precious").unwrap();
    let clip = bench.clip("clip.mp4", 1, "320x240");
    for input in [&broken, &clip] {
        let failed = bench.media().convert(ConvertConfig {
            video_quality: Some(VideoQuality::Original),
            ..convert(input, &bench.path("kept"), OutputFormat::Webm)
        });
        assert!(failed.is_err());
    }
    assert_eq!(
        std::fs::read_to_string(bench.path("kept.webm")).unwrap(),
        "precious"
    );
    assert_eq!(
        bench.files(),
        ["broken.mp4", "clip.mp4", "kept.webm", "song.wav"],
        "no partial file is left behind"
    );
}

#[test]
#[ignore = "needs ffmpeg"]
fn a_cancelled_operation_leaves_nothing_behind() {
    let bench = Bench::new("cancel");
    let clip = bench.clip("long.mp4", 20, "1280x720");
    let progress = bench.events("media-toolkit://progress");

    let media = bench.media();
    let long = ConvertConfig {
        video_quality: Some(VideoQuality::High),
        ..convert(&clip, &bench.path("out"), OutputFormat::Webm)
    };
    std::thread::scope(|scope| {
        let running = scope.spawn(|| media.convert(long));
        wait_until("the first progress event", || {
            !progress.lock().unwrap().is_empty()
        });
        let second = media.convert(convert(&clip, &bench.path("other"), OutputFormat::Mp4));
        assert_eq!(second.unwrap_err().code(), "EXPORT_FAILED");

        media.cancel().unwrap();
        assert_eq!(running.join().unwrap().unwrap_err().code(), "CANCELLED");
    });
    assert_eq!(bench.files(), ["long.mp4"]);

    // The slot is free again.
    let sound = bench.tone("tone.wav", 1, 44_100, 1);
    let after = bench
        .media()
        .convert(convert(&sound, &bench.path("after"), OutputFormat::Flac));
    assert!(after.is_ok(), "{after:?}");
}

#[test]
#[ignore = "needs ffmpeg"]
fn progress_only_moves_forward_and_fills_up() {
    let bench = Bench::new("progress");
    let clip = bench.clip("clip.mp4", 8, "1280x720");
    let events = bench.events("media-toolkit://progress");
    bench
        .media()
        .convert(convert(&clip, &bench.path("out"), OutputFormat::Mp4))
        .unwrap();

    let events = events.lock().unwrap();
    let percents: Vec<u64> = events
        .iter()
        .map(|event| event["progress"].as_u64().unwrap())
        .collect();
    assert!(
        percents.windows(2).all(|pair| pair[0] < pair[1]),
        "{percents:?}"
    );
    assert_eq!(percents.last(), Some(&100));
    assert!(events.iter().all(|event| event["operation"] == "convert"));
}

#[test]
#[ignore = "needs ffmpeg"]
fn cover_art_does_not_make_a_song_a_video() {
    let bench = Bench::new("cover");
    let cover = bench.make("cover.png", "-f lavfi -i color=red:size=64x64 -frames:v 1");
    let tone = bench.tone("tone.wav", 2, 44_100, 1);
    let song = bench.make(
        "song.mp3",
        &format!("-i {tone} -i {cover} -map 0 -map 1 -c:v mjpeg -disposition:v attached_pic"),
    );
    let info = bench.media().get_media_info(&song).unwrap();
    assert_eq!(info.media_type, MediaType::Audio);

    let result = bench
        .media()
        .convert(convert(&song, &bench.path("out"), OutputFormat::Mp4))
        .unwrap();
    let info = bench.media().get_media_info(&result.output_path).unwrap();
    assert!(info.has_audio && !info.has_video, "{info:?}");
}

#[test]
#[ignore = "needs ffmpeg"]
fn unusable_paths_are_refused() {
    let bench = Bench::new("paths");
    let code = |path: &str| {
        bench
            .media()
            .get_media_info(path)
            .unwrap_err()
            .code()
            .to_string()
    };
    assert_eq!(code(&bench.path("missing.mp3")), "FILE_NOT_FOUND");
    assert_eq!(code("/tmp/../etc/hosts"), "INVALID_PATH");
    std::fs::write(bench.path("text.mp3"), "hello").unwrap();
    assert_eq!(code(&bench.path("text.mp3")), "UNSUPPORTED_FORMAT");
}

#[test]
#[ignore = "needs ffmpeg"]
fn the_write_scope_understands_path_variables() {
    let bench = Bench::with_config("scope", serde_json::json!({ "writeScope": ["$TEMP"] }));
    let tone = bench.tone("tone.wav", 1, 44_100, 1);
    let inside = convert(&tone, &bench.path("new/dir/out"), OutputFormat::Flac);
    assert!(bench.media().convert(inside).is_ok());

    let home = std::env::var("HOME").unwrap();
    let outside = Path::new(&home).join("media-toolkit-must-not-exist");
    let outside = convert(&tone, outside.to_str().unwrap(), OutputFormat::Flac);
    let refused = bench.media().convert(outside).unwrap_err();
    assert_eq!(refused.code(), "PERMISSION_DENIED");
}

#[test]
#[ignore = "needs ffmpeg"]
fn playback_pauses_seeks_and_resumes_in_place() {
    let bench = Bench::new("playback");
    let tone = bench.tone("tone.wav", 20, 44_100, 1);
    let media = bench.media();
    let status = || media.get_playback_status().unwrap();

    media.play(play(&tone, 5_000, false)).unwrap();
    wait_until("the clock", || status().current_position_ms > 5_500);
    assert!(status().is_playing && !status().is_paused);
    assert_eq!(status().duration_ms, 20_000);
    assert_eq!(status().file_path.as_deref(), Some(tone.as_str()));

    media.pause().unwrap();
    media.pause().unwrap();
    let paused = status();
    assert!(!paused.is_playing && paused.is_paused);
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(status().current_position_ms, paused.current_position_ms);

    media.resume().unwrap();
    wait_until("the clock to go on", || {
        status().current_position_ms > paused.current_position_ms + 200
    });
    assert!(status().current_position_ms < paused.current_position_ms + 2_000);

    media
        .seek(SeekConfig {
            position_ms: 12_000,
        })
        .unwrap();
    wait_until("the seek", || status().current_position_ms > 12_200);
    media.set_volume(0.1).unwrap();
    assert!(status().is_playing && status().current_position_ms > 12_000);

    media.pause().unwrap();
    media.seek(SeekConfig { position_ms: 3_000 }).unwrap();
    media.set_volume(0.0).unwrap();
    assert!(status().is_paused && status().current_position_ms == 3_000);

    media.stop().unwrap();
    let stopped = status();
    assert!(!stopped.is_playing && !stopped.is_paused && stopped.file_path.is_none());
    assert_eq!(media.resume().unwrap_err().code(), "NO_MEDIA_LOADED");
}

#[test]
#[ignore = "needs ffmpeg"]
fn the_end_of_playback_is_announced_once() {
    let bench = Bench::new("ended");
    let tone = bench.tone("tone.wav", 2, 44_100, 1);
    let ended = bench.events("media-toolkit://playback-ended");

    // Neither a stop nor a replacement counts as the end.
    bench.media().play(play(&tone, 0, false)).unwrap();
    bench.media().play(play(&tone, 0, false)).unwrap();
    bench.media().stop().unwrap();
    bench.media().play(play(&tone, 1_000, false)).unwrap();
    wait_until("the end", || !ended.lock().unwrap().is_empty());
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(
        *ended.lock().unwrap(),
        [serde_json::json!({ "filePath": tone })]
    );
    assert!(!bench.media().get_playback_status().unwrap().is_playing);
}

#[test]
#[ignore = "needs ffmpeg"]
fn a_loop_started_mid_file_repeats_from_the_beginning() {
    let bench = Bench::new("loop");
    let tone = bench.tone("tone.wav", 3, 44_100, 1);
    let ended = bench.events("media-toolkit://playback-ended");
    let position = || {
        bench
            .media()
            .get_playback_status()
            .unwrap()
            .current_position_ms
    };

    bench.media().play(play(&tone, 2_000, true)).unwrap();
    for _ in 0..2 {
        wait_until("the late part", || position() > 2_000);
        wait_until("the beginning", || position() < 1_000);
    }
    assert!(bench.media().get_playback_status().unwrap().is_playing);
    assert!(ended.lock().unwrap().is_empty());
}
