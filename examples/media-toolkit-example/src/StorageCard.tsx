import { useEffect, useState } from "react";
import {
  checkPermission,
  cleanupCache,
  requestPermission,
  type PermissionResponse,
} from "tauri-plugin-media-toolkit-api";
import { formatSize } from "./format";
import { Card } from "./ui";
import type { Media } from "./useMedia";

export function StorageCard({ attempt }: { attempt: Media["attempt"] }) {
  const [permission, setPermission] = useState<PermissionResponse | null>(null);
  const [cleaned, setCleaned] = useState<string | null>(null);

  useEffect(() => {
    // Again on return: the user may come back from the system settings.
    const check = () => {
      if (!document.hidden) attempt(async () => setPermission(await checkPermission()));
    };
    check();
    document.addEventListener("visibilitychange", check);
    return () => document.removeEventListener("visibilitychange", check);
  }, [attempt]);

  const cleanUp = () =>
    attempt(async () => {
      const { filesDeleted, bytesFreed } = await cleanupCache();
      setCleaned(`${filesDeleted} deleted, ${formatSize(bytesFreed)} freed`);
    });

  return (
    <Card
      title="Storage"
      aside={
        permission && (
          <span className={`badge ${permission.granted ? "badge--green" : "badge--gray"}`}>
            {permission.granted ? "Library access granted" : "No library access"}
          </span>
        )
      }
    >
      {permission && !permission.granted && (
        <p className="hint">
          Only needed for files outside the app that were not chosen through the picker.
          {!permission.canRequest && " It was refused; change it in the system settings."}
        </p>
      )}
      <div className="actions">
        {permission?.canRequest && (
          <button
            className="btn btn-primary"
            onClick={() => attempt(async () => setPermission(await requestPermission()))}
          >
            Allow access
          </button>
        )}
        <button className="btn btn-secondary" onClick={cleanUp}>
          Clean up old cache files
        </button>
        {cleaned && <span className="hint">{cleaned}</span>}
      </div>
    </Card>
  );
}
