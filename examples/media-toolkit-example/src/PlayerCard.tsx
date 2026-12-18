import { useState } from "react";
import {
  pause,
  play,
  resume,
  seek,
  setVolume,
  stop,
  type MediaInfo,
} from "tauri-plugin-media-toolkit-api";
import { formatTime } from "./format";
import { Card, Checkbox, Slider } from "./ui";
import type { Media } from "./useMedia";
import { usePlayback } from "./usePlayback";

export function PlayerCard({ info, attempt }: { info: MediaInfo; attempt: Media["attempt"] }) {
  const { status, refresh } = usePlayback();
  const [draggedMs, setDraggedMs] = useState<number | null>(null);
  const [volume, setVolumeState] = useState(1);
  const [isLooping, setIsLooping] = useState(false);

  const isPlaying = status?.isPlaying ?? false;
  const isPaused = status?.isPaused ?? false;
  const isLoaded = isPlaying || isPaused;
  const positionMs = draggedMs ?? status?.currentPositionMs ?? 0;
  const state = isPlaying ? "Playing" : isPaused ? "Paused" : "Stopped";

  const control = (action: () => Promise<void>) =>
    attempt(async () => {
      await action();
      await refresh();
    });

  const seekToDragged = () => {
    if (draggedMs === null) return;
    control(() => seek({ positionMs: draggedMs })).then(() => setDraggedMs(null));
  };

  const toggle = () => {
    if (isPlaying) return control(pause);
    if (isPaused) return control(resume);
    return control(() => play({ filePath: info.path, volume, loopPlayback: isLooping }));
  };

  return (
    <Card
      title="Native player"
      aside={<span className={`badge ${isPlaying ? "badge--green" : "badge--gray"}`}>{state}</span>}
    >
      <Slider
        label="Position"
        value={positionMs}
        text={`${formatTime(positionMs)} / ${formatTime(info.durationMs)}`}
        max={status?.durationMs || info.durationMs}
        step={100}
        disabled={!isLoaded}
        onChange={setDraggedMs}
        onCommit={seekToDragged}
      />
      <Slider
        label="Volume"
        value={volume}
        text={`${Math.round(volume * 100)}%`}
        max={1}
        step={0.05}
        onChange={setVolumeState}
        onCommit={() => control(() => setVolume(volume))}
      />
      <Checkbox
        label="Loop"
        hint="applies from the next play"
        checked={isLooping}
        onChange={setIsLooping}
      />
      <div className="actions">
        <button className="btn btn-primary" onClick={toggle}>
          {isPlaying ? "Pause" : isPaused ? "Resume" : "Play"}
        </button>
        <button className="btn btn-secondary" onClick={() => control(stop)} disabled={!isLoaded}>
          Stop
        </button>
      </div>
    </Card>
  );
}
