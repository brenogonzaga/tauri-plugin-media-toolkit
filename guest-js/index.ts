import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";

// ============ Types ============

/**
 * Type of media file
 */
export type MediaType = "audio" | "video" | "unknown";

/**
 * Supported output formats
 */
export type OutputFormat =
  | "mp3"
  | "mp4"
  | "wav"
  | "aac"
  | "m4a"
  | "aiff"
  | "caf"
  | "webm"
  | "ogg"
  | "flac";

/**
 * Audio quality preset. The bitrates below are what the plugin actually passes
 * to the encoder.
 * - low: 96 kbps - smallest file size
 * - medium: 192 kbps - balanced quality/size (default)
 * - high: 320 kbps - high quality
 * - lossless: no bitrate is pinned; the encoder's own default is used
 *   (meaningful for WAV/FLAC, and for AAC/Opus targets that prefer VBR)
 */
export type AudioQuality = "low" | "medium" | "high" | "lossless";

/**
 * Video quality preset. On desktop these map to x264 CRF values (lower is
 * better quality); resolution is never changed.
 * - low: CRF 28, `fast` preset - smallest file size
 * - medium: CRF 23, `medium` preset - balanced quality/size (default)
 * - high: CRF 18, `slow` preset - high quality
 * - original: copy the video stream without re-encoding
 */
export type VideoQuality = "low" | "medium" | "high" | "original";

/**
 * Media file information
 */
export interface MediaInfo {
  /** Full path to the file */
  path: string;
  /** Type of media (audio, video, or unknown) */
  mediaType: MediaType;
  /** Duration in milliseconds */
  durationMs: number;
  /** File size in bytes */
  fileSize: number;
  /** File format/extension */
  format: string;
  /** Whether file contains audio stream */
  hasAudio: boolean;
  /** Whether file contains video stream */
  hasVideo: boolean;
  /** Audio codec name (e.g., "aac", "mp3") */
  audioCodec?: string;
  /** Video codec name (e.g., "h264", "vp9") */
  videoCodec?: string;
  /** Audio sample rate in Hz */
  sampleRate?: number;
  /** Number of audio channels */
  channels?: number;
  /** Audio bitrate in bits/second */
  audioBitrate?: number;
  /** Video width in pixels */
  width?: number;
  /** Video height in pixels */
  height?: number;
  /** Video frame rate in fps */
  frameRate?: number;
  /** Video bitrate in bits/second */
  videoBitrate?: number;
}

/**
 * Configuration for trim operation
 */
export interface TrimConfig {
  /** Path to input file */
  inputPath: string;
  /** Path for output file (without extension) */
  outputPath: string;
  /** Start time in milliseconds */
  startMs: number;
  /** End time in milliseconds */
  endMs: number;
  /** Output format (defaults to input format) */
  format?: OutputFormat;
  /** Audio quality preset */
  audioQuality?: AudioQuality;
  /** Video quality preset */
  videoQuality?: VideoQuality;
  /** Try to preserve original quality (stream copy) */
  preserveQuality?: boolean;
}

/**
 * Configuration for convert operation
 */
export interface ConvertConfig {
  /** Path to input file */
  inputPath: string;
  /** Path for output file (without extension) */
  outputPath: string;
  /** Target output format */
  format: OutputFormat;
  /** Audio quality preset */
  audioQuality?: AudioQuality;
  /** Video quality preset */
  videoQuality?: VideoQuality;
}

/**
 * Configuration for audio extraction
 */
export interface ExtractAudioConfig {
  /** Path to input video file */
  inputPath: string;
  /** Path for output audio file (without extension) */
  outputPath: string;
  /** Output audio format */
  format: OutputFormat;
  /** Audio quality preset */
  audioQuality?: AudioQuality;
}

/**
 * Configuration for media playback
 */
export interface PlayConfig {
  /** Path to media file */
  filePath: string;
  /** Position to start playing from, in milliseconds. Defaults to 0. */
  startMs?: number;
  /** Volume level (0.0 to 1.0) */
  volume?: number;
  /** Repeat the file until `stop()` is called. Defaults to false. */
  loopPlayback?: boolean;
}

/**
 * Configuration for seek operation
 */
export interface SeekConfig {
  /** Position in milliseconds */
  positionMs: number;
}

/**
 * Result of media operation (trim, convert, extract)
 */
export interface OperationResult {
  /** Whether operation succeeded */
  success: boolean;
  /** Full path to output file */
  outputPath: string;
  /** Duration of output in milliseconds */
  durationMs: number;
  /** Size of output file in bytes */
  fileSize: number;
  /** Warning message (e.g., iOS format conversion notice) */
  warning?: string;
}

/**
 * Current playback status
 */
export interface PlaybackStatus {
  /** Whether media is currently playing */
  isPlaying: boolean;
  /** Whether playback is paused */
  isPaused: boolean;
  /** Current playback position in milliseconds */
  currentPositionMs: number;
  /** Total duration in milliseconds */
  durationMs: number;
  /** Current volume level (0.0 to 1.0) */
  volume: number;
  /** Path of the file currently loaded, if any */
  filePath?: string;
}

/**
 * Result of file selection (Android only)
 */
export interface FileSelectionResult {
  /** Whether file selection succeeded */
  success: boolean;
  /** Path to the selected file (already copied to cache) */
  filePath: string;
}

/**
 * Permission status response
 */
export interface PermissionResponse {
  /** Whether permission is granted */
  granted: boolean;
  /** Whether permission can be requested (not permanently denied) */
  canRequest: boolean;
}

/**
 * Progress event for media operations
 */
export interface ProgressEvent {
  /** Operation type: "trim", "convert", "extractAudio" */
  operation: string;
  /** Progress percentage (0-100) */
  progress: number;
  /**
   * Estimated time remaining in milliseconds.
   *
   * Desktop derives this from ffmpeg's own throughput reading. The mobile
   * encoders expose no comparable figure, so it is `undefined` there.
   */
  estimatedTimeMs?: number;
}

/**
 * Emitted when playback finishes on its own (not when you call `stop()`).
 */
export interface PlaybackEndedEvent {
  /** The file that just finished playing, if it was still tracked. */
  filePath?: string;
}

/**
 * Cache cleanup result
 */
export interface CleanupResult {
  /** Whether cleanup succeeded */
  success: boolean;
  /** Number of files deleted */
  filesDeleted: number;
  /** Bytes freed */
  bytesFreed: number;
}

/**
 * Machine-readable error codes. Every rejection from this plugin carries one,
 * on every platform — match on `code`, never on `message`, which is free to
 * change wording or be translated.
 */
export type MediaToolkitErrorCode =
  | "FILE_NOT_FOUND"
  | "PERMISSION_DENIED"
  | "INSUFFICIENT_STORAGE"
  | "UNSUPPORTED_CODEC"
  | "INVALID_TIME_RANGE"
  | "UNSUPPORTED_FORMAT"
  | "FFMPEG_ERROR"
  | "PLAYBACK_ERROR"
  | "EXPORT_FAILED"
  | "NO_AUDIO_TRACK"
  | "NO_VIDEO_TRACK"
  | "NO_MEDIA_LOADED"
  | "CANCELLED"
  | "NOT_IMPLEMENTED"
  | "INVALID_PATH"
  | "IO_ERROR"
  | "PLUGIN_ERROR";

/**
 * The shape every rejected plugin call throws.
 */
export interface MediaToolkitError {
  code: MediaToolkitErrorCode;
  message: string;
}

/**
 * Type guard for errors thrown by this plugin.
 *
 * @example
 * ```typescript
 * try {
 *   await extractAudio({ inputPath, outputPath, format: "mp3" });
 * } catch (e) {
 *   if (isMediaToolkitError(e) && e.code === "NO_AUDIO_TRACK") {
 *     showMessage("This video has no soundtrack.");
 *   } else {
 *     throw e;
 *   }
 * }
 * ```
 */
export function isMediaToolkitError(error: unknown): error is MediaToolkitError {
  return (
    typeof error === "object" &&
    error !== null &&
    typeof (error as MediaToolkitError).code === "string" &&
    typeof (error as MediaToolkitError).message === "string"
  );
}

// ============ Functions ============

/**
 * Select a media file (Android only - better than Tauri dialog plugin)
 * Opens native file picker and returns file path directly (copied to cache)
 *
 * @returns Promise with file selection result
 *
 * @example
 * ```typescript
 * import { selectMediaFile } from "tauri-plugin-media-toolkit-api";
 *
 * const result = await selectMediaFile();
 * console.log(`Selected: ${result.filePath}`);
 * ```
 */
export async function selectMediaFile(): Promise<FileSelectionResult> {
  return await invoke<FileSelectionResult>(
    "plugin:media-toolkit|select_media_file"
  );
}

/**
 * Get detailed information about a media file
 *
 * @param filePath - Full path to the media file
 * @returns Promise with media information
 *
 * @example
 * ```typescript
 * import { getMediaInfo } from "tauri-plugin-media-toolkit-api";
 *
 * const info = await getMediaInfo("/path/to/video.mp4");
 * console.log(`Duration: ${info.durationMs}ms`);
 * console.log(`Resolution: ${info.width}x${info.height}`);
 * ```
 */
export async function getMediaInfo(path: string): Promise<MediaInfo> {
  return await invoke<MediaInfo>("plugin:media-toolkit|get_media_info", {
    path,
  });
}

/**
 * Trim a media file to a specific time range
 *
 * @param config - Trim configuration
 * @returns Promise with operation result
 *
 * @example
 * ```typescript
 * import { trim } from "tauri-plugin-media-toolkit-api";
 *
 * // Trim video from 10s to 30s
 * const result = await trim({
 *   inputPath: "/path/to/video.mp4",
 *   outputPath: "/path/to/trimmed",
 *   startMs: 10000,
 *   endMs: 30000,
 * });
 * console.log(`Output: ${result.outputPath}`);
 * ```
 */
export async function trim(config: TrimConfig): Promise<OperationResult> {
  return await invoke<OperationResult>("plugin:media-toolkit|trim", {
    config,
  });
}

/**
 * Convert a media file to a different format
 *
 * @param config - Convert configuration
 * @returns Promise with operation result
 *
 * @example
 * ```typescript
 * import { convert } from "tauri-plugin-media-toolkit-api";
 *
 * // Convert video to MP4
 * const result = await convert({
 *   inputPath: "/path/to/video.webm",
 *   outputPath: "/path/to/converted",
 *   format: "mp4",
 *   videoQuality: "high",
 * });
 * ```
 */
export async function convert(config: ConvertConfig): Promise<OperationResult> {
  return await invoke<OperationResult>("plugin:media-toolkit|convert", {
    config,
  });
}

/**
 * Extract audio track from a video file
 *
 * @param config - Extract configuration
 * @returns Promise with operation result
 *
 * @example
 * ```typescript
 * import { extractAudio } from "tauri-plugin-media-toolkit-api";
 *
 * // Extract audio as MP3
 * const result = await extractAudio({
 *   inputPath: "/path/to/video.mp4",
 *   outputPath: "/path/to/audio",
 *   format: "mp3",
 *   audioQuality: "high",
 * });
 * ```
 */
export async function extractAudio(
  config: ExtractAudioConfig
): Promise<OperationResult> {
  return await invoke<OperationResult>("plugin:media-toolkit|extract_audio", {
    config,
  });
}

/**
 * Start playing a media file
 *
 * @param config - Play configuration
 *
 * @example
 * ```typescript
 * import { play } from "tauri-plugin-media-toolkit-api";
 *
 * await play({
 *   filePath: "/path/to/audio.mp3",
 *   volume: 0.8,
 * });
 * ```
 */
export async function play(config: PlayConfig): Promise<void> {
  return await invoke<void>("plugin:media-toolkit|play", {
    config,
  });
}

/**
 * Pause the current playback
 *
 * @example
 * ```typescript
 * import { pause } from "tauri-plugin-media-toolkit-api";
 *
 * await pause();
 * ```
 */
export async function pause(): Promise<void> {
  return await invoke<void>("plugin:media-toolkit|pause", {});
}

/**
 * Resume paused playback
 *
 * @example
 * ```typescript
 * import { resume } from "tauri-plugin-media-toolkit-api";
 *
 * await resume();
 * ```
 */
export async function resume(): Promise<void> {
  return await invoke<void>("plugin:media-toolkit|resume", {});
}

/**
 * Stop playback and release resources
 *
 * @example
 * ```typescript
 * import { stop } from "tauri-plugin-media-toolkit-api";
 *
 * await stop();
 * ```
 */
export async function stop(): Promise<void> {
  return await invoke<void>("plugin:media-toolkit|stop", {});
}

/**
 * Seek to a specific position in the media
 *
 * @param config - Seek configuration
 *
 * @example
 * ```typescript
 * import { seek } from "tauri-plugin-media-toolkit-api";
 *
 * // Seek to 30 seconds
 * await seek({ positionMs: 30000 });
 * ```
 */
export async function seek(config: SeekConfig): Promise<void> {
  return await invoke<void>("plugin:media-toolkit|seek", {
    config,
  });
}

/**
 * Get current playback status
 *
 * @returns Promise with playback status
 *
 * @example
 * ```typescript
 * import { getPlaybackStatus } from "tauri-plugin-media-toolkit-api";
 *
 * const status = await getPlaybackStatus();
 * if (status.isPlaying) {
 *   console.log(`Position: ${status.currentPositionMs}/${status.durationMs}`);
 * }
 * ```
 */
export async function getPlaybackStatus(): Promise<PlaybackStatus> {
  return await invoke<PlaybackStatus>(
    "plugin:media-toolkit|get_playback_status",
    {}
  );
}

/**
 * Set playback volume
 *
 * @param volume - Volume level (0.0 = silent, 1.0 = max)
 *
 * @example
 * ```typescript
 * import { setVolume } from "tauri-plugin-media-toolkit-api";
 *
 * await setVolume(0.5); // 50% volume
 * ```
 */
export async function setVolume(volume: number): Promise<void> {
  return await invoke<void>("plugin:media-toolkit|set_volume", {
    volume,
  });
}

/**
 * Check if media permission is granted
 *
 * @returns Promise with permission status
 *
 * @example
 * ```typescript
 * import { checkPermission } from "tauri-plugin-media-toolkit-api";
 *
 * const permission = await checkPermission();
 * if (!permission.granted) {
 *   if (permission.canRequest) {
 *     await requestPermission();
 *   } else {
 *     // User permanently denied - show settings dialog
 *   }
 * }
 * ```
 */
export async function checkPermission(): Promise<PermissionResponse> {
  return await invoke<PermissionResponse>(
    "plugin:media-toolkit|check_permission",
    {}
  );
}

/**
 * Request media permission
 *
 * @returns Promise with permission status after request
 *
 * @example
 * ```typescript
 * import { requestPermission } from "tauri-plugin-media-toolkit-api";
 *
 * const permission = await requestPermission();
 * if (permission.granted) {
 *   console.log("Permission granted!");
 * }
 * ```
 */
export async function requestPermission(): Promise<PermissionResponse> {
  return await invoke<PermissionResponse>(
    "plugin:media-toolkit|request_permission",
    {}
  );
}

/**
 * Clean up cached media files to free storage space
 *
 * @returns Promise with cleanup result
 *
 * @example
 * ```typescript
 * import { cleanupCache } from "tauri-plugin-media-toolkit-api";
 *
 * const result = await cleanupCache();
 * console.log(`Freed ${result.bytesFreed} bytes from ${result.filesDeleted} files`);
 * ```
 */
export async function cleanupCache(): Promise<CleanupResult> {
  return await invoke<CleanupResult>("plugin:media-toolkit|cleanup_cache", {});
}

/**
 * Abort the trim, convert or extractAudio currently running.
 *
 * Desktop only: the iOS and Android encoders complete the export they were
 * given, so this rejects with `NOT_IMPLEMENTED` there. The cancelled
 * operation's own promise rejects with code `CANCELLED`, and its partial
 * output file is deleted.
 *
 * @example
 * ```typescript
 * import { cancel, convert, isMediaToolkitError } from "tauri-plugin-media-toolkit-api";
 *
 * const running = convert({ inputPath, outputPath, format: "mp4" });
 * abortButton.onclick = () => cancel();
 *
 * try {
 *   await running;
 * } catch (e) {
 *   if (isMediaToolkitError(e) && e.code === "CANCELLED") return;
 *   throw e;
 * }
 * ```
 */
export async function cancel(): Promise<void> {
  return await invoke<void>("plugin:media-toolkit|cancel", {});
}

// Singleton promise: ensures register_listener is only invoked once per page load.
// On mobile this sets up the native -> Rust -> JS event relay channel.
// On desktop it is a no-op (desktop emits the event directly).
let _relayRegistered: Promise<void> | null = null;
function ensureRelayRegistered(): Promise<void> {
  if (!_relayRegistered) {
    _relayRegistered = invoke<void>("plugin:media-toolkit|register_listener").catch((e) => {
      _relayRegistered = null; // allow retry on next call
      throw e;
    });
  }
  return _relayRegistered;
}

/**
 * Listen for progress updates during media operations.
 * Progress events are emitted during trim, convert, and extractAudio operations.
 *
 * @param handler - Function called with progress updates
 * @returns Promise that resolves to an unlisten function
 *
 * @example
 * ```typescript
 * import { onProgress, trim } from "tauri-plugin-media-toolkit-api";
 *
 * const unlisten = await onProgress((event) => {
 *   console.log(`${event.operation}: ${event.progress}%`);
 *   if (event.estimatedTimeMs !== undefined) {
 *     console.log(`~${Math.round(event.estimatedTimeMs / 1000)}s remaining`);
 *   }
 * });
 *
 * await trim({ ... });
 *
 * unlisten();
 * ```
 */
export async function onProgress(
  handler: (event: ProgressEvent) => void
): Promise<UnlistenFn> {
  await ensureRelayRegistered();
  return listen<ProgressEvent>("media-toolkit://progress", (e) => handler(e.payload));
}

/**
 * Listen for playback finishing on its own.
 *
 * Fires when the file plays through to the end — not when you call `stop()`.
 * Without this you have to poll `getPlaybackStatus()` on a timer to notice.
 *
 * @param handler - Function called when playback ends
 * @returns Promise that resolves to an unlisten function
 *
 * @example
 * ```typescript
 * import { onPlaybackEnded } from "tauri-plugin-media-toolkit-api";
 *
 * const unlisten = await onPlaybackEnded(({ filePath }) => {
 *   console.log(`${filePath ?? "playback"} finished`);
 * });
 * ```
 */
export async function onPlaybackEnded(
  handler: (event: PlaybackEndedEvent) => void
): Promise<UnlistenFn> {
  await ensureRelayRegistered();
  return listen<PlaybackEndedEvent>(
    "media-toolkit://playback-ended",
    (e) => handler(e.payload)
  );
}
