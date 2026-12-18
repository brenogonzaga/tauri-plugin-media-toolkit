import { isMediaToolkitError } from "tauri-plugin-media-toolkit-api";

/** `1:02.3` */
export function formatTime(ms: number) {
  const minutes = Math.floor(ms / 60_000);
  const seconds = ((ms % 60_000) / 1000).toFixed(1).padStart(4, "0");
  return `${minutes}:${seconds}`;
}

export function formatSize(bytes: number) {
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 ** 2) return `${(bytes / 1024).toFixed(1)} KB`;
  return `${(bytes / 1024 ** 2).toFixed(1)} MB`;
}

export function formatBitrate(bitsPerSecond: number) {
  return `${Math.round(bitsPerSecond / 1000)} kbps`;
}

export function fileName(path: string) {
  return path.split(/[\\/]/).pop() ?? path;
}

export function withoutExtension(name: string) {
  return name.replace(/\.[^.]+$/, "");
}

/** Plugin rejections are `{ code, message }` objects, not `Error`s. */
export function describeError(error: unknown) {
  if (isMediaToolkitError(error)) return `${error.message} (${error.code})`;
  return error instanceof Error ? error.message : String(error);
}
