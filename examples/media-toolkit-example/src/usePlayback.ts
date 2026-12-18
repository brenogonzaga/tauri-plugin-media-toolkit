import { useCallback, useEffect, useState } from "react";
import {
  getPlaybackStatus,
  onPlaybackEnded,
  type PlaybackStatus,
} from "tauri-plugin-media-toolkit-api";

const REFRESH_MS = 250;

/** What the native player is doing. The position only moves by asking for it. */
export function usePlayback() {
  const [status, setStatus] = useState<PlaybackStatus | null>(null);

  const refresh = useCallback(async () => setStatus(await getPlaybackStatus()), []);

  useEffect(() => {
    refresh();
    const listening = onPlaybackEnded(refresh);
    return () => {
      listening.then((stop) => stop());
    };
  }, [refresh]);

  const isPlaying = status?.isPlaying ?? false;
  useEffect(() => {
    if (!isPlaying) return;
    const timer = setInterval(refresh, REFRESH_MS);
    return () => clearInterval(timer);
  }, [isPlaying, refresh]);

  return { status, refresh };
}
