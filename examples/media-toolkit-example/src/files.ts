import { appDataDir, join } from "@tauri-apps/api/path";
import { open, save } from "@tauri-apps/plugin-dialog";
import { selectMediaFile, type OutputFormat } from "tauri-plugin-media-toolkit-api";

const isMobile = ["android", "ios"].includes(import.meta.env.TAURI_ENV_PLATFORM);

const EXTENSIONS = [
  "mp4", "m4v", "mov", "webm", "mkv", "avi",
  "mp3", "m4a", "aac", "wav", "aiff", "caf", "ogg", "opus", "flac",
];

/** Mobile has the plugin's own picker; desktop uses the dialog plugin. */
export async function pickInput(): Promise<string | null> {
  if (isMobile) return (await selectMediaFile()).filePath;
  return open({ filters: [{ name: "Audio and video", extensions: EXTENSIONS }] });
}

/** Desktop asks where to save; a mobile app writes to its own storage. */
export async function pickOutput(name: string, format: OutputFormat): Promise<string | null> {
  if (isMobile) return join(await appDataDir(), name);
  return save({
    defaultPath: `${name}.${format}`,
    filters: [{ name: format.toUpperCase(), extensions: [format] }],
  });
}
