# Tauri Plugin Media Toolkit

[![Crates.io](https://img.shields.io/crates/v/tauri-plugin-media-toolkit?style=flat-square&color=blue&logo=rust)](https://crates.io/crates/tauri-plugin-media-toolkit)
[![npm](https://img.shields.io/npm/v/tauri-plugin-media-toolkit-api?style=flat-square&color=red&logo=npm)](https://www.npmjs.com/package/tauri-plugin-media-toolkit-api)
[![Documentation](https://img.shields.io/docsrs/tauri-plugin-media-toolkit?style=flat-square&logo=docs.rs)](https://docs.rs/tauri-plugin-media-toolkit)
[![Tauri 2.0](https://img.shields.io/badge/Tauri-2.x-24C8D8?style=flat-square&logo=tauri&logoColor=white)](https://tauri.app)
[![License: MIT](https://img.shields.io/badge/License-MIT-green.svg?style=flat-square)](./LICENSE)

Cross-platform media toolkit for Tauri 2.x to inspect metadata, trim media (with lossless stream copy), convert formats, extract audio tracks, and control native playback.

---

## 📑 Table of Contents

- [Features](#-features)
- [Platform Matrix](#-platform-matrix)
- [Installation](#-installation)
- [Setup](#-setup)
- [Usage](#-usage)
- [API Reference](#-api-reference)
- [Troubleshooting](#-troubleshooting)
- [Used By](#-used-by)
- [License](#-license)

---

## ✨ Features

- 🔍 **Media Info**: Retrieve duration, resolution, codecs, bitrates, sample rates, and stream counts.
- ✂️ **Lossless Trimming**: Fast video and audio cutting via stream copy (`preserveQuality: true`) without re-encoding.
- 🔄 **Format Conversion**: Convert between MP4, WebM, MP3, WAV, AAC, M4A, FLAC, and OGG.
- 🎵 **Audio Extraction**: Strip audio tracks directly from video files.
- 📊 **Progress Events**: Track operation progress percentages in real time.
- 🔊 **Native Playback**: Play, pause, resume, stop, seek, and volume control.
- 📂 **Android File Picker**: Native picker that safely caches media files into the application sandbox.

---

## 📊 Platform Matrix

| Feature | Windows | macOS | Linux | iOS | Android |
| :--- | :---: | :---: | :---: | :---: | :---: |
| **Engine** | FFmpeg / Native | FFmpeg / Native | FFmpeg | `AVFoundation` | `MediaCodec` / SAF |
| **Media Info** | ✅ | ✅ | ✅ | ✅ | ✅ |
| **Lossless Trim** | ✅ | ✅ | ✅ | ✅ | ✅ |
| **Format Conversion** | ✅ | ✅ | ✅ | ⚠️ *(No WebM/OGG)* | ✅ |
| **Extract Audio** | ✅ | ✅ | ✅ | ✅ | ✅ |
| **Playback & Seek** | ⚠️ *(No pause/resume)* | ✅ | ✅ | ✅ | ✅ |
| **Progress Events** | ✅ | ✅ | ✅ | ⚠️ *(Batch)* | ✅ |
| **Native SAF Picker**| — | — | — | — | ✅ |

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

### 3. iOS Setup (Info.plist)

Add media library description to `src-tauri/Info.plist` (or under `bundle.iOS.infoPlist` in `tauri.conf.json`):

```xml
<key>NSAppleMusicUsageDescription</key>
<string>This app requires access to process and play local media files.</string>
```

> [!NOTE]
> Android storage permissions are merged automatically by the plugin during build.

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
const unlisten = await onProgress((e) => console.log(`${e.progress}%`));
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
await play({ filePath: "/path/to/soundtrack.mp3", volume: 0.8 });
```

---

## 📚 API Reference

| Function | Parameters | Return Type | Description |
| :--- | :--- | :--- | :--- |
| `getMediaInfo(path)` | `string` | `Promise<MediaInfo>` | Parses media file and returns metadata. |
| `trim(config)` | `TrimConfig` | `Promise<OperationResult>` | Trims media between start and end timestamps. |
| `convert(config)` | `ConvertConfig` | `Promise<OperationResult>` | Transcodes media to target format. |
| `extractAudio(config)` | `ExtractAudioConfig`| `Promise<OperationResult>` | Extracts audio track from video container. |
| `play(config)` | `PlayConfig` | `Promise<void>` | Plays media file. |
| `pause()` / `resume()` / `stop()`| *none* | `Promise<void>` | Controls playback lifecycle. |
| `seek(config)` | `SeekConfig` | `Promise<void>` | Seeks to millisecond position. |
| `setVolume(volume)` | `number` | `Promise<void>` | Adjusts volume (`0.0` to `1.0`). |
| `getPlaybackStatus()` | *none* | `Promise<PlaybackStatus>` | Returns current position, volume, and playback state. |
| `selectMediaFile()` | *none* | `Promise<FileSelectionResult>`| Opens native file picker (*Android only*). |
| `onProgress(handler)` | `Function` | `Promise<UnlistenFn>` | Subscribes to realtime operation progress updates. |
| `cleanupCache()` | *none* | `Promise<CleanupResult>` | Deletes temporary media files from cache. |

---

## 🛠️ Troubleshooting

- **iOS Unsupported Format**: iOS `AVFoundation` does not decode WebM or OGG natively. Use MP4 for video and M4A/AAC for audio.
- **Slow Trimming**: Set `preserveQuality: true` to enable stream copy without re-encoding.
- **Linux Dependency**: Ensure FFmpeg is installed (`sudo apt install ffmpeg`).
- **Desktop playback backend**: desktop plays media via `ffplay` (bundled with FFmpeg), not a proper in-process player. `pause()`/`resume()` suspend/resume the process (`SIGSTOP`/`SIGCONT`) and only work on macOS/Linux — Windows has no equivalent primitive, so they return `NotImplemented` there. `seek()` and `setVolume()` restart `ffplay` at the new position/volume, which always resumes playback even if it was paused.

---

## 🌍 Used By

See [USED_BY.md](./USED_BY.md) for projects and organizations using this plugin in production.

---

## 📄 License

MIT © [Breno Gonzaga](https://github.com/brenogonzaga)
