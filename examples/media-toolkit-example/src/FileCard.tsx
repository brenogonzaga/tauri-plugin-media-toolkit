import { useState } from "react";
import { convertFileSrc } from "@tauri-apps/api/core";
import type { MediaInfo } from "tauri-plugin-media-toolkit-api";
import { fileName, formatBitrate, formatSize, formatTime } from "./format";
import { Card } from "./ui";

function details(info: MediaInfo): [string, string | undefined][] {
  const hz = info.sampleRate && `${info.sampleRate.toLocaleString()} Hz`;
  const channels = info.channels && `${info.channels} ch`;
  return [
    ["Format", info.format],
    ["Duration", formatTime(info.durationMs)],
    ["Size", formatSize(info.fileSize)],
    ["Video", info.videoCodec],
    ["Resolution", info.width && info.height ? `${info.width} × ${info.height}` : undefined],
    ["Frame rate", info.frameRate ? `${Number(info.frameRate.toFixed(2))} fps` : undefined],
    ["Video bitrate", info.videoBitrate ? formatBitrate(info.videoBitrate) : undefined],
    ["Audio", info.audioCodec],
    ["Sampling", [hz, channels].filter(Boolean).join(", ") || undefined],
    ["Audio bitrate", info.audioBitrate ? formatBitrate(info.audioBitrate) : undefined],
  ];
}

export function FileCard({ info, onPick }: { info: MediaInfo | null; onPick: () => void }) {
  return (
    <Card
      title={info ? fileName(info.path) : "No file open"}
      aside={
        <button className={`btn ${info ? "btn-secondary" : "btn-primary"}`} onClick={onPick}>
          {info ? "Open another" : "Open a file"}
        </button>
      }
    >
      {info ? (
        <>
          <dl className="details">
            {details(info).map(
              ([label, value]) =>
                value && (
                  <div key={label}>
                    <dt>{label}</dt>
                    <dd>{value}</dd>
                  </div>
                ),
            )}
          </dl>
          <Preview key={`${info.path}:${info.fileSize}`} info={info} />
        </>
      ) : (
        <p className="hint">Pick an audio or video file to inspect, play, trim or convert it.</p>
      )}
    </Card>
  );
}

/** Played by the web view, so independent of the plugin. */
function Preview({ info }: { info: MediaInfo }) {
  const [failed, setFailed] = useState(false);
  if (failed) return <p className="hint">The web view cannot preview this format.</p>;

  // The size tells apart a file that was replaced by its own export.
  const source = {
    src: `${convertFileSrc(info.path)}?size=${info.fileSize}`,
    controls: true,
    onError: () => setFailed(true),
  };
  return info.hasVideo ? (
    <video className="preview" playsInline {...source} />
  ) : (
    <audio className="preview" {...source} />
  );
}
