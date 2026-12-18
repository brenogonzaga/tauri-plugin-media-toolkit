import { useState } from "react";
import {
  convert,
  extractAudio,
  trim,
  type AudioQuality,
  type MediaInfo,
  type OperationResult,
  type OutputFormat,
  type VideoQuality,
} from "tauri-plugin-media-toolkit-api";
import { pickOutput } from "./files";
import { fileName, formatTime, withoutExtension } from "./format";
import { Card, Checkbox, Select, Slider } from "./ui";
import type { Media } from "./useMedia";

const AUDIO_FORMATS = ["m4a", "mp3", "aac", "ogg", "flac", "wav", "aiff", "caf"] as const;
const FORMATS = ["mp4", "webm", ...AUDIO_FORMATS] as const;

const AUDIO_QUALITIES: Record<AudioQuality, string> = {
  low: "Low (96 kbps)",
  medium: "Medium (192 kbps)",
  high: "High (320 kbps)",
  lossless: "Best the format offers",
};
const VIDEO_QUALITIES: Record<VideoQuality, string> = {
  low: "Low, smallest file",
  medium: "Medium",
  high: "High, largest file",
  original: "Original, without re-encoding",
};

type Props = { info: MediaInfo; isExporting: boolean; runExport: Media["runExport"] };

export function ExportCards({ info, isExporting, runExport }: Props) {
  const [audioQuality, setAudioQuality] = useState<AudioQuality>("medium");
  const [videoQuality, setVideoQuality] = useState<VideoQuality>("medium");

  const exportAs = (
    suffix: string,
    format: OutputFormat,
    operation: (outputPath: string) => Promise<OperationResult>,
  ) =>
    runExport(async () => {
      const name = `${withoutExtension(fileName(info.path))}-${suffix}`;
      const outputPath = await pickOutput(name, format);
      return outputPath ? operation(outputPath) : null;
    });

  const shared = { info, isExporting, exportAs, quality: { audioQuality, videoQuality } };
  return (
    <>
      <Card title="Quality">
        <p className="hint">Used whenever an export below re-encodes.</p>
        <Select
          label="Audio"
          value={audioQuality}
          options={Object.keys(AUDIO_QUALITIES) as AudioQuality[]}
          describe={(quality) => AUDIO_QUALITIES[quality]}
          onChange={setAudioQuality}
        />
        {info.hasVideo && (
          <Select
            label="Video"
            value={videoQuality}
            options={Object.keys(VIDEO_QUALITIES) as VideoQuality[]}
            describe={(quality) => VIDEO_QUALITIES[quality]}
            onChange={setVideoQuality}
          />
        )}
      </Card>
      <TrimCard key={info.path} {...shared} />
      <ConvertCard {...shared} />
      {info.hasVideo && info.hasAudio && <ExtractCard {...shared} />}
    </>
  );
}

type CardProps = {
  info: MediaInfo;
  isExporting: boolean;
  exportAs: (
    suffix: string,
    format: OutputFormat,
    operation: (outputPath: string) => Promise<OperationResult>,
  ) => void;
  quality: { audioQuality: AudioQuality; videoQuality: VideoQuality };
};

function TrimCard({ info, isExporting, exportAs, quality }: CardProps) {
  const [startMs, setStartMs] = useState(0);
  const [endMs, setEndMs] = useState(info.durationMs);
  const [preserveQuality, setPreserveQuality] = useState(true);

  // Keeps the container whenever it is one the plugin writes.
  const format =
    FORMATS.find((candidate) => candidate === info.format) ?? (info.hasVideo ? "mp4" : "m4a");

  return (
    <Card title="Trim">
      <Slider
        label="Start"
        value={startMs}
        text={formatTime(startMs)}
        max={info.durationMs}
        step={1}
        onChange={setStartMs}
      />
      <Slider
        label="End"
        value={endMs}
        text={formatTime(endMs)}
        max={info.durationMs}
        step={1}
        onChange={setEndMs}
      />
      <Checkbox
        label="Copy without re-encoding"
        hint="fast and lossless"
        checked={preserveQuality}
        onChange={setPreserveQuality}
      />
      <button
        className="btn btn-primary"
        disabled={isExporting || startMs >= endMs}
        onClick={() =>
          exportAs("trimmed", format, (outputPath) =>
            trim({
              inputPath: info.path,
              outputPath,
              startMs,
              endMs,
              format,
              preserveQuality,
              ...quality,
            }),
          )
        }
      >
        Trim to {formatTime(Math.max(0, endMs - startMs))}
      </button>
    </Card>
  );
}

function ConvertCard({ info, isExporting, exportAs, quality }: CardProps) {
  const [format, setFormat] = useState<OutputFormat>(info.hasVideo ? "mp4" : "m4a");
  return (
    <Card title="Convert">
      <Select label="Format" value={format} options={FORMATS} onChange={setFormat} />
      <button
        className="btn btn-primary"
        disabled={isExporting}
        onClick={() =>
          exportAs("converted", format, (outputPath) =>
            convert({ inputPath: info.path, outputPath, format, ...quality }),
          )
        }
      >
        Convert to {format.toUpperCase()}
      </button>
    </Card>
  );
}

function ExtractCard({ info, isExporting, exportAs, quality }: CardProps) {
  const [format, setFormat] = useState<(typeof AUDIO_FORMATS)[number]>("m4a");
  return (
    <Card title="Extract audio">
      <Select label="Format" value={format} options={AUDIO_FORMATS} onChange={setFormat} />
      <button
        className="btn btn-primary"
        disabled={isExporting}
        onClick={() =>
          exportAs("audio", format, (outputPath) =>
            extractAudio({
              inputPath: info.path,
              outputPath,
              format,
              audioQuality: quality.audioQuality,
            }),
          )
        }
      >
        Extract as {format.toUpperCase()}
      </button>
    </Card>
  );
}
