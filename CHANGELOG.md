# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [0.2.1] - 2026-12-19

### Fixed

- **Desktop: the duration of raw `.aac` files was a guess** from the bitrate, far too short for recordings with silence in them. `trim()` refused valid ranges because of it.
- **Desktop: progress could step back** by a few percent while encoding video with sound.
- **Windows: pausing, stopping and cancelling did nothing** when ffmpeg came from Chocolatey or Scoop. They only ended the launcher these put on the `PATH`, not the tool itself.

## [0.2.0] - 2026-12-18

### Breaking Changes

- **Errors are now objects, not strings.** Every rejection is `{ code, message }` with a stable, cross-platform `code`. Replace `parseErrorType(e)` (removed) with the `isMediaToolkitError(e)` type guard and match on `e.code`. See the Error Handling table in the README.
- **Android rejects formats it cannot write** (`mp3`, `wav`, `flac`, `ogg`, `aiff`, `caf`) with `UNSUPPORTED_FORMAT`, and codecs that do not fit the container with `UNSUPPORTED_CODEC`. It used to write an MPEG-4 file under the requested extension and report success.
- `selectMediaFile()` rejects with `CANCELLED` when the user closes the picker.
- iOS 14 is the minimum, which is also Tauri's default.
- Rust API: `Error::InsufficientStorage` holds a `String`, `cleanup_old_cache()` returns a `CleanupResult`, and `init()` returns `TauriPlugin<R, Option<Config>>`.

### Added

- `cancel()` aborts the running `trim`, `convert` or `extractAudio` on every platform. The operation rejects with `CANCELLED` and its partial output is deleted.
- `onPlaybackEnded()` fires when playback finishes on its own or the user closes the video player.
- `ProgressEvent.estimatedTimeMs` on desktop.
- `PlayConfig.startMs` and `PlayConfig.loopPlayback` work on all platforms.
- `aiff` and `caf` output formats, and real VP9 encoding with quality presets for `webm`.
- Plugin configuration: `writeScope` confines outputs to a set of directories, and `cacheMaxAgeHours` sets how long cached files are kept.
- `isMediaToolkitError()` and the `MediaToolkitErrorCode` type.

### Changed

- One trim, conversion or extraction runs at a time, and an existing output file is replaced only once the operation has succeeded. A file can therefore be trimmed in place, and a failed or cancelled operation no longer destroys what was there.
- `preserveQuality: true` copies the streams for audio too, on every platform. When the format cannot hold them, desktop and iOS re-encode and say so in `warning`.
- An `outputPath` keeps dots that are not an extension: `take.1` becomes `take.1.mp4`.
- `getMediaInfo()` reports codecs by the same names on every platform, and leaves out the fields that do not apply instead of sending `null`.
- `durationMs` in results is the actual duration of the file written.
- Seeking and changing the volume keep paused media paused, and the volume carries over to the next file.
- Video plays full screen on Android, with the system's controls.
- On mobile, `outputPath` may be a `file://` URL, and a relative one ends up in the media cache.
- The Android manifest no longer asks for `READ_MEDIA_IMAGES`.

### Fixed

- **Desktop: pausing and resuming now work on Windows**, and no player is left running when the app quits.
- **Desktop: blocking work ran on the async runtime**, parking one of its threads for the length of an encode.
- **Desktop: ffmpeg failures were all `FFMPEG_ERROR`.** They now carry the code of their cause and only the meaningful line of ffmpeg's output.
- **Desktop: the output directory was not created**, unlike on mobile.
- **Desktop: ffmpeg had to be installed before the app started.**
- **Mobile: playback controls failed or did nothing.** On iOS, every one rejected even when it had worked; on both, they resolved with nothing playing, which is now `NO_MEDIA_LOADED`.
- **Android: the app froze during exports, copies and loading**, all of which ran on the UI thread.
- **Android: `requestPermission()` never settled**, and `cleanupCache()` always failed after deleting the files.
- **Android: trimmed video could start without a picture, or with sound and picture out of step.**
- **Android: rotated videos lost their orientation.**
- **Android: wrong metadata.** The frame rate was nearly always missing, and both bitrates were that of the whole file.
- **Android: `play()` left the previous file playing.**
- **iOS: progress events never fired.**
- **iOS: video played without a picture**, and the ring switch silenced playback.
- **iOS: extracting audio to `mp4` kept the video**, and exports to `wav`, `aiff` and `caf` always failed.
- **iOS: `cleanupCache()` cleaned a directory nothing was written to.** A file that was just picked now also survives a cleanup, whatever its own date.

## [0.1.1] - 2026-08

### Fixed

- `getPlaybackStatus()` returned a shape on desktop (`state`/`positionMs`) that didn't
  match what iOS/Android actually send (`isPlaying`/`currentPositionMs`) — the mobile
  bridge would fail to deserialize the native response entirely. Desktop now mirrors
  the mobile shape.
- `onProgress()` was wired to a plugin identifier (`media-editor`) that doesn't exist
  (the plugin is `media-toolkit`), so it never worked on any platform. Desktop now
  emits real progress during `trim`/`convert`/`extractAudio` by parsing ffmpeg's
  `-progress` stream; mobile relays its existing native progress callbacks through
  the same `media-toolkit://progress` event.
- `stop()` and `getPlaybackStatus()` on desktop used `pkill -f ffplay` / `pgrep -f
  ffplay`, which could kill or misreport *any* ffplay process on the system, not just
  this plugin's own. Desktop now tracks its own player process.
- `pause()`/`resume()`/`seek()`/`setVolume()` on desktop were all `NotImplemented`
  despite the Feature Support Matrix claiming full support. `pause`/`resume` now
  suspend/resume the ffplay process (macOS/Linux only — Windows has no equivalent
  primitive); `seek`/`setVolume` restart ffplay at the new position/volume.
- `validate_path()` and `cleanup_old_cache()` existed but were never called by any
  command — `trim`/`convert`/`extractAudio` now validate both paths, and
  `cleanupCache()` actually deletes stale cache files instead of being a no-op stub.
- Fixed an iOS build failure (`UTType` used without an availability guard) and a
  leftover `"Affex Media Player"` window title in the desktop ffplay window.

## [0.1.0] - 2025-12

### Added

- Initial release of Media Editor plugin for Tauri 2.x
- Cross-platform support (Windows, macOS, Linux, iOS, Android)
- Media information retrieval (`getMediaInfo()`)
  - Duration, file size, codecs, bitrates
  - Audio: sample rate, channels
  - Video: resolution, frame rate
- Media trimming (`trim()`)
  - Cut to specific time ranges
  - Optional quality preservation (stream copy)
  - Audio/video quality presets
- Format conversion (`convert()`)
  - Support for MP3, MP4, WAV, AAC, M4A, WebM, OGG, FLAC
  - Quality presets: low, medium, high, lossless/original
- Audio extraction from video (`extractAudio()`)
- Media playback controls
  - `play()` - Start playback with volume control
  - `pause()` - Pause current playback
  - `resume()` - Resume paused playback
  - `stop()` - Stop and release resources
  - `seek()` - Jump to specific position
  - `setVolume()` - Adjust playback volume
  - `getPlaybackStatus()` - Real-time status monitoring
- TypeScript API with full type definitions
- Comprehensive documentation and examples

### Platform Implementation

#### Desktop (Windows, macOS, Linux)

- Native media APIs for processing
- Hardware acceleration support
- System codecs integration

#### Android

- MediaPlayer for playback
- MediaMetadataRetriever for metadata
- Native format support (MP3, AAC, MP4)

#### iOS

- AVFoundation framework
- AVPlayer for playback
- Native support for Apple formats (M4A, MP4)

### Quality Presets

#### Audio Quality

- Low: 96 kbps - Voice/Podcasts
- Medium: 192 kbps - General purpose
- High: 320 kbps - Music/High quality
- Lossless: Original - No re-encoding

#### Video Quality

- Low: 480p - Small file size
- Medium: 720p - Balanced
- High: 1080p - High quality
- Original: Unchanged - No re-encoding

### Requirements

- Tauri: 2.9+
- Rust: 1.77+
- Android SDK: 24+ (Android 7.0+)
- iOS: 14.0+
