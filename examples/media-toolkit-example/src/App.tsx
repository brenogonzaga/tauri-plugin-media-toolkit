import { cancel } from "tauri-plugin-media-toolkit-api";
import "./App.css";
import { ExportCards } from "./ExportCards";
import { FileCard } from "./FileCard";
import { formatSize, formatTime } from "./format";
import { PlayerCard } from "./PlayerCard";
import { StorageCard } from "./StorageCard";
import { useMedia, type Media } from "./useMedia";

export default function App() {
  const media = useMedia();
  const { info, attempt } = media;

  return (
    <div className="page">
      <header className="header">
        <div className="header-inner">
          <h1 className="header-title">Media Toolkit</h1>
          <p className="header-subtitle">Inspect, play, trim and convert audio and video</p>
        </div>
      </header>

      <main className="main">
        <Outcome media={media} />
        <FileCard info={info} onPick={media.pick} />
        {info && (
          <>
            <PlayerCard info={info} attempt={attempt} />
            <ExportCards
              info={info}
              isExporting={media.isExporting}
              runExport={media.runExport}
            />
          </>
        )}
        <StorageCard attempt={attempt} />
      </main>
    </div>
  );
}

/** Stays in view: exports are started from further down the page. */
function Outcome({ media }: { media: Media }) {
  const { error, isExporting, progress, result } = media;
  const percent = progress?.progress ?? 0;
  const secondsLeft = progress?.estimatedTimeMs && Math.ceil(progress.estimatedTimeMs / 1000);

  return (
    <div className="outcome" aria-live="polite">
      {error && (
        <div className="alert alert-error">
          <span>{error}</span>
          <button className="alert-close" aria-label="Dismiss" onClick={media.dismissError}>
            ×
          </button>
        </div>
      )}
      {isExporting && (
        <div className="alert alert-info">
          <div className="export">
            <span>
              Exporting, {percent}%{secondsLeft ? `, about ${secondsLeft} s left` : ""}
            </span>
            <div className="meter">
              <div className="meter-fill" style={{ width: `${percent}%` }} />
            </div>
          </div>
          <button className="btn btn-secondary btn-sm" onClick={() => media.attempt(cancel)}>
            Cancel
          </button>
        </div>
      )}
      {result && (
        <div className="alert alert-success">
          <div className="export">
            <strong>
              Saved {formatTime(result.durationMs)}, {formatSize(result.fileSize)}
            </strong>
            <span className="path">{result.outputPath}</span>
            {result.warning && <span>{result.warning}</span>}
          </div>
          <button
            className="btn btn-secondary btn-sm"
            onClick={() => media.load(result.outputPath)}
          >
            Open
          </button>
        </div>
      )}
    </div>
  );
}
