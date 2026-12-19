# Tauri Plugin Media Toolkit

[![CI](https://img.shields.io/github/actions/workflow/status/brenogonzaga/tauri-plugin-media-toolkit/ci.yml?branch=main&style=flat-square&logo=github&label=CI)](https://github.com/brenogonzaga/tauri-plugin-media-toolkit/actions/workflows/ci.yml)
[![Crates.io](https://img.shields.io/crates/v/tauri-plugin-media-toolkit?style=flat-square&color=blue&logo=rust)](https://crates.io/crates/tauri-plugin-media-toolkit)
[![npm](https://img.shields.io/npm/v/tauri-plugin-media-toolkit-api?style=flat-square&color=red&logo=npm)](https://www.npmjs.com/package/tauri-plugin-media-toolkit-api)
[![Documentation](https://img.shields.io/docsrs/tauri-plugin-media-toolkit?style=flat-square&logo=docs.rs)](https://docs.rs/tauri-plugin-media-toolkit)
[![Tauri 2.0](https://img.shields.io/badge/Tauri-2.x-24C8D8?style=flat-square&logo=tauri&logoColor=white)](https://tauri.app)
[![License: MIT](https://img.shields.io/badge/License-MIT-green.svg?style=flat-square)](./LICENSE)

Cross-platform media toolkit for Tauri 2.x to inspect metadata, trim media (with lossless stream copy), convert formats, extract audio tracks, and control native playback.

---

## 📑 Table of Contents

- [Features](#-features)
- [Installation](#-installation)
- [Setup](#-setup)
- [Usage](#-usage)
- [API Reference](#-api-reference)
- [Events](#-events)
- [Error Handling](#-error-handling)
- [Feature Support Matrix](#-feature-support-matrix)
- [Troubleshooting](#-troubleshooting)
- [Used By](#-used-by)
- [License](#-license)

---

## ✨ Features

- 🔍 **Media Info**: Duration, resolution, codecs, bitrates, sample rate and channels, with the same codec names on every platform.
- ✂️ **Lossless Trimming**: Fast video and audio cutting via stream copy (`preserveQuality: true`) without re-encoding.
- 🔄 **Format Conversion**: Convert between MP4, WebM, MP3, WAV, AAC, M4A, FLAC, OGG, AIFF, and CAF.
- 🎵 **Audio Extraction**: Save the audio track of a video file.
- 📊 **Progress Events**: Track operation progress in real time, with an ETA on desktop.
- 🛑 **Cancellable**: Abort a long trim, conversion or extraction mid-flight.
- 🔊 **Native Playback**: Play, pause, resume, stop, seek, loop, and volume control, with an event when playback ends.
- 📂 **Native File Picker**: iOS/Android picker that copies media files into the application sandbox.
- 🔐 **Typed Errors**: Every rejection carries a stable `code`, identical on every platform.

---

## 📦 Installation

```bash
# Rust
cargo add tauri-plugin-media-toolkit

# JavaScript / TypeScript
npm install tauri-plugin-media-toolkit-api
# or: pnpm add / yarn add / bun add tauri-plugin-media-toolkit-api
```

---

## ⚙️ Setup

### 1. Register Plugin in Rust

```rust
fn main() {
    tauri::Builder::default()
        .plugin(tauri_plugin_media_toolkit::init())
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
```

### 2. Configure Capabilities

Add the plugin permission to `src-tauri/capabilities/default.json`:

```json
{
  "permissions": [
    "core:default",
    "media-toolkit:default"
  ]
}
```

### 3. Desktop: FFmpeg

Desktop runs the `ffmpeg`, `ffprobe` and `ffplay` programs, which have to be on
the `PATH`:

```bash
brew install ffmpeg      # macOS
winget install ffmpeg    # Windows
sudo apt install ffmpeg  # Debian/Ubuntu
```

Mobile needs nothing else: the Android storage permissions are merged into your
app's manifest, and the iOS document picker does not ask for any.

### 4. Optional Configuration

In `tauri.conf.json`:

```json
{
  "plugins": {
    "media-toolkit": {
      "writeScope": ["$APPDATA", "$VIDEO/My App"],
      "cacheMaxAgeHours": 6
    }
  }
}
```

| Key | Default | Description |
| :--- | :--- | :--- |
| `writeScope` | `[]` (unrestricted) | Directories that outputs may be written into, with the same path variables as Tauri's own scopes. Symlinks cannot escape it. |
| `cacheMaxAgeHours` | `24` | Age after which `cleanupCache()` deletes a cached file. |

> [!IMPORTANT]
> With no `writeScope` set, any frontend code holding `media-toolkit:default`
> can write a media file to **any path the app process can write to**,
> replacing what is there. Set `writeScope` if your frontend renders untrusted
> content.

---

## 💻 Usage

```typescript
import {
  getMediaInfo,
  trim,
  convert,
  extractAudio,
  play,
  onProgress,
} from "tauri-plugin-media-toolkit-api";

// 1. Get media information
const info = await getMediaInfo("/path/to/video.mp4");
console.log(`${info.durationMs}ms, ${info.width}x${info.height}`);

// 2. Fast lossless trim (stream copy)
const trimmed = await trim({
  inputPath: "/path/to/video.mp4",
  outputPath: "/path/to/trimmed_video",
  startMs: 10000,
  endMs: 30000,
  preserveQuality: true, // skips re-encoding for speed
});

// 3. Convert format with progress monitoring
const unlisten = await onProgress((e) => console.log(`${e.operation}: ${e.progress}%`));
await convert({
  inputPath: "/path/to/input.webm",
  outputPath: "/path/to/output",
  format: "mp4",
  videoQuality: "high",
});
unlisten();

// 4. Extract audio track
await extractAudio({
  inputPath: "/path/to/video.mp4",
  outputPath: "/path/to/soundtrack",
  format: "mp3",
  audioQuality: "high",
});

// 5. Play audio/video
await play({
  filePath: "/path/to/soundtrack.mp3",
  startMs: 15000,
  volume: 0.8,
  loopPlayback: false,
});
```

---

## 📚 API Reference

### Functions

| Function | Parameters | Return Type | Description |
| :--- | :--- | :--- | :--- |
| `getMediaInfo(path)` | `string` | `Promise<MediaInfo>` | Reads what a media file contains. |
| `trim(config)` | `TrimConfig` | `Promise<OperationResult>` | Cuts out the part between two timestamps. |
| `convert(config)` | `ConvertConfig` | `Promise<OperationResult>` | Converts media to another format. |
| `extractAudio(config)` | `ExtractAudioConfig`| `Promise<OperationResult>` | Saves the audio track of a video. |
| `cancel()` | *none* | `Promise<void>` | Aborts the running trim, conversion or extraction. |
| `play(config)` | `PlayConfig` | `Promise<void>` | Plays a file, replacing whatever was playing. Video opens in a window on desktop and full screen on mobile. |
| `pause()` / `resume()` / `stop()`| *none* | `Promise<void>` | Controls playback. |
| `seek(config)` | `SeekConfig` | `Promise<void>` | Moves to a position in milliseconds. Paused media stays paused. |
| `setVolume(volume)` | `number` | `Promise<void>` | Sets the volume (`0.0` to `1.0`) of the current file and of the ones played next. |
| `getPlaybackStatus()` | *none* | `Promise<PlaybackStatus>` | Returns the current file, position, volume, and playback state. |
| `selectMediaFile()` | *none* | `Promise<FileSelectionResult>`| Opens the native file picker (*iOS/Android only*). |
| `checkPermission()` / `requestPermission()` | *none* | `Promise<PermissionResponse>` | Access to the device's media library. Only Android asks for it; elsewhere it is always granted. |
| `cleanupCache()` | *none* | `Promise<CleanupResult>` | Deletes old files from the media cache. |
| `onProgress(handler)` | `Function` | `Promise<UnlistenFn>` | Subscribes to operation progress. |
| `onPlaybackEnded(handler)` | `Function` | `Promise<UnlistenFn>` | Fires when playback finishes on its own. |
| `isMediaToolkitError(e)` | `unknown` | `boolean` | Type guard for errors thrown by this plugin. |

One trim, conversion or extraction runs at a time; starting another one rejects
with `EXPORT_FAILED`. An existing output file, which may be the input itself, is
replaced only once the operation has succeeded.

### `TrimConfig`

| Field | Type | Default | Description |
| :--- | :--- | :--- | :--- |
| `inputPath` / `outputPath` | `string` | — | The format's extension is added to `outputPath` unless already there. On mobile, a relative `outputPath` ends up in the media cache. |
| `startMs` / `endMs` | `number` | — | `startMs` must be before `endMs`, and `endMs` within the file. |
| `format` | `OutputFormat?` | the input's | Output format. |
| `audioQuality` | `AudioQuality?` | `"medium"` | See below. |
| `videoQuality` | `VideoQuality?` | `"medium"` | See below. |
| `preserveQuality` | `boolean?` | `false` | Copy the streams instead of re-encoding them. |

`convert()` and `extractAudio()` take the same fields, except for the time range
and `preserveQuality`, and require `format`.

> [!TIP]
> `preserveQuality: true` is lossless and typically 20 to 30 times faster. A
> copied video can only start at a keyframe, so it begins slightly before
> `startMs`. When the format cannot hold the streams as they are, desktop and iOS
> re-encode them, and the result's `warning` says so.

### Quality Presets

| Preset | `audioQuality` | `videoQuality`, MP4 | `videoQuality`, WebM |
| :--- | :--- | :--- | :--- |
| `low` | 96 kbps | H.264, CRF 28 | VP9, CRF 40 |
| `medium` | 192 kbps | H.264, CRF 23 | VP9, CRF 32 |
| `high` | 320 kbps (Opus: 256 kbps) | H.264, CRF 18 | VP9, CRF 24 |
| `lossless` / `original` | the best the format offers | stream is copied | stream is copied |

The numbers are those of desktop. iOS uses the system's export presets, which
scale `low` and `medium` down and choose the audio bitrate themselves. Android
never re-encodes, so the presets have no effect there.

### `PlayConfig`

| Field | Type | Default | Description |
| :--- | :--- | :--- | :--- |
| `filePath` | `string` | — | File to play. |
| `startMs` | `number?` | `0` | Position to start from. |
| `volume` | `number?` | the last one used | `0.0` to `1.0`. |
| `loopPlayback` | `boolean?` | `false` | Repeat until `stop()`. |

---

## 📡 Events

Both are plain Tauri events, delivered identically on desktop and mobile.

```typescript
import { onProgress, onPlaybackEnded } from "tauri-plugin-media-toolkit-api";

const stopProgress = await onProgress(({ operation, progress, estimatedTimeMs }) => {
  console.log(`${operation}: ${progress}%`);
  if (estimatedTimeMs !== undefined) {
    console.log(`~${Math.round(estimatedTimeMs / 1000)}s left`);
  }
});

const stopEnded = await onPlaybackEnded(({ filePath }) => {
  console.log(`${filePath ?? "playback"} finished`);
});
```

| Event | Payload | Notes |
| :--- | :--- | :--- |
| `media-toolkit://progress` | `ProgressEvent` | Emitted during `trim`, `convert` and `extractAudio`. `estimatedTimeMs` is desktop-only. |
| `media-toolkit://playback-ended` | `PlaybackEndedEvent` | The file played to its end, or the user closed the video player. Neither `stop()` nor playing another file triggers it. |

---

## 🚨 Error Handling

Every rejection is an object with a stable `code` and a human-readable
`message`. Match on `code`; the message is free to change or be translated.

```typescript
import { extractAudio, isMediaToolkitError } from "tauri-plugin-media-toolkit-api";

try {
  await extractAudio({ inputPath, outputPath, format: "mp3" });
} catch (e) {
  if (isMediaToolkitError(e)) {
    switch (e.code) {
      case "NO_AUDIO_TRACK":       return toast("This video has no soundtrack.");
      case "UNSUPPORTED_FORMAT":   return toast("Not supported on this platform.");
      case "INSUFFICIENT_STORAGE": return toast("Free up some space and retry.");
      case "CANCELLED":            return; // the user asked for it
    }
  }
  throw e;
}
```

| Code | Raised when |
| :--- | :--- |
| `FILE_NOT_FOUND` | The input path does not exist. |
| `PERMISSION_DENIED` | The OS refused access, or the path is outside `writeScope`. |
| `INSUFFICIENT_STORAGE` | The device ran out of space. |
| `UNSUPPORTED_FORMAT` | The platform cannot write the requested format, or the input is not a media file it can read. |
| `UNSUPPORTED_CODEC` | The source's codecs cannot go into the requested format. |
| `INVALID_TIME_RANGE` | `startMs` is not before `endMs`, or one of them lies outside the file. |
| `INVALID_PATH` | The output path contains `..` or is not a file path. |
| `NO_AUDIO_TRACK` / `NO_VIDEO_TRACK` | The source lacks the track the operation needs. |
| `NO_MEDIA_LOADED` | `pause()`, `resume()` or `seek()` with nothing playing, or `cancel()` with nothing running. |
| `CANCELLED` | `cancel()` stopped the operation, or the user closed the file picker. |
| `EXPORT_FAILED` | Another operation is running, or this one failed for a reason with no more specific code. |
| `PLAYBACK_ERROR` | The player could not start or be controlled. |
| `FFMPEG_ERROR` | ffmpeg, ffprobe or ffplay is missing or did not start (*desktop*). |
| `NOT_IMPLEMENTED` | Not available on this platform. |
| `IO_ERROR` | A filesystem error that fits none of the above. |
| `PLUGIN_ERROR` | The native side failed without saying why (*mobile*). |

---

## 📊 Feature Support Matrix

| Feature | Windows | macOS | Linux | iOS | Android |
| :--- | :---: | :---: | :---: | :---: | :---: |
| **Engine** | FFmpeg | FFmpeg | FFmpeg | AVFoundation | MediaMuxer |
| **Media Info** | ✅ | ✅ | ✅ | ✅ | ✅ |
| **Lossless Trim** (audio + video) | ✅ | ✅ | ✅ | ✅ | ✅ |
| **Format Conversion** | ✅ | ✅ | ✅ | ⚠️ ¹ | ⚠️ ² |
| **Extract Audio** | ✅ | ✅ | ✅ | ⚠️ ¹ | ⚠️ ² |
| **Cancel** | ✅ | ✅ | ✅ | ✅ | ✅ |
| **Progress Events** | ✅ | ✅ | ✅ | ✅ | ✅ |
| **Progress ETA** | ✅ | ✅ | ✅ | ❌ | ❌ |
| **Playback** | ✅ | ✅ | ✅ | ✅ | ✅ |
| **Native File Picker** | ❌ | ❌ | ❌ | ✅ | ✅ |

¹ **iOS** writes `mp4`, `m4a`, `wav`, `aiff` and `caf`. It has no MP3 encoder
and does not write bare AAC files, so `mp3` and `aac` come out as **M4A** and the
result carries a `warning`. `webm`, `ogg` and `flac` are rejected with
`UNSUPPORTED_FORMAT`. `wav`, `aiff` and `caf` only take sound they can hold as it
is, which for `wav` and `aiff` means uncompressed.

² **Android** rewrites the container and does **not** re-encode. It writes `mp4`,
`m4a` and `webm`, and only when the source's codecs fit. Anything else is
rejected with `UNSUPPORTED_FORMAT` or `UNSUPPORTED_CODEC`.

---

## 🛠️ Troubleshooting

- **`FFMPEG_ERROR` on desktop**: `ffmpeg`, `ffprobe` and `ffplay` must all be on
  the `PATH`. Once installed they are found without restarting the app. Some Linux
  distributions package `ffplay` separately.
- **Slow trimming**: set `preserveQuality: true`.
- **The trimmed video starts too early**: a copied video can only start at a
  keyframe. Leave `preserveQuality` out for an exact cut, which Android cannot do.
- **`UNSUPPORTED_FORMAT` on mobile**: neither iOS nor Android can write MP3, FLAC
  or OGG. Use `m4a`, or `mp4` for video. See the notes under the matrix.
- **`UNSUPPORTED_CODEC` on Android**: H.264 and AAC go into `mp4`, VP9 and Opus
  into `webm`. `getMediaInfo()` tells which codecs a file has.
- **iOS video exports fail in the background**: the system stops them when the
  app is suspended. Keep the app in the foreground until the operation is done.
- **The media element in my page cannot play the file**: the web view only reads
  files through the asset protocol. Enable it in `tauri.conf.json` and use
  `convertFileSrc()`, as the [example](./examples/media-toolkit-example) does.

---

## 🌍 Used By

See [USED_BY.md](./USED_BY.md) for projects and organizations using this plugin in production.

---

## 📄 License

MIT © [Breno Gonzaga](https://github.com/brenogonzaga)
