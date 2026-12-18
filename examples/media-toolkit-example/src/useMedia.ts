import { useCallback, useEffect, useState } from "react";
import {
  getMediaInfo,
  isMediaToolkitError,
  onProgress,
  type MediaInfo,
  type OperationResult,
  type ProgressEvent,
} from "tauri-plugin-media-toolkit-api";
import { pickInput } from "./files";
import { describeError } from "./format";

/** The open file, the export in progress and its outcome. */
export function useMedia() {
  const [info, setInfo] = useState<MediaInfo | null>(null);
  const [isExporting, setIsExporting] = useState(false);
  const [progress, setProgress] = useState<ProgressEvent | null>(null);
  const [result, setResult] = useState<OperationResult | null>(null);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    const listening = onProgress(setProgress);
    return () => {
      listening.then((stop) => stop());
    };
  }, []);

  /** Runs an action, showing its failure unless the user is the cause. */
  const attempt = useCallback(async (action: () => Promise<unknown>) => {
    setError(null);
    try {
      await action();
    } catch (e) {
      if (!(isMediaToolkitError(e) && e.code === "CANCELLED")) setError(describeError(e));
    }
  }, []);

  const load = useCallback(
    (path: string) =>
      attempt(async () => {
        setInfo(await getMediaInfo(path));
        setResult(null);
      }),
    [attempt],
  );

  const pick = useCallback(
    () =>
      attempt(async () => {
        const path = await pickInput();
        if (path) await load(path);
      }),
    [attempt, load],
  );

  /** `operation` resolves to null when the user picked no destination. */
  const runExport = useCallback(
    (operation: () => Promise<OperationResult | null>) =>
      attempt(async () => {
        setIsExporting(true);
        setResult(null);
        try {
          setResult(await operation());
        } finally {
          setIsExporting(false);
          setProgress(null);
        }
      }),
    [attempt],
  );

  return {
    info,
    isExporting,
    progress,
    result,
    error,
    dismissError: () => setError(null),
    attempt,
    load,
    pick,
    runExport,
  };
}

export type Media = ReturnType<typeof useMedia>;
