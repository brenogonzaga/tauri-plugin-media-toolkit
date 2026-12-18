# Media Toolkit Example

A React + TypeScript app that exercises every function of
[`tauri-plugin-media-toolkit`](../../README.md).

| Feature | Where |
| :--- | :--- |
| Opening a file: the dialog plugin on desktop, `selectMediaFile()` on mobile | `files.ts` |
| Media information | `FileCard.tsx` |
| Trim, convert and extract audio, with quality presets | `ExportCards.tsx` |
| Progress, remaining time, cancelling and error codes | `useMedia.ts` |
| Play, pause, resume, stop, seek, volume and loop | `PlayerCard.tsx`, `usePlayback.ts` |
| Library permission and cache cleanup | `StorageCard.tsx` |

## Running

Desktop needs `ffmpeg`, `ffprobe` and `ffplay` on the `PATH`. The example links
the plugin's JavaScript bindings from the repository root, so build them first:

```bash
# at the repository root
npm install && npm run build

# here
npm install
npm run tauri dev
```

On mobile, initialize the native project once and then run it:

```bash
npm run tauri ios init      # or: android init
npm run tauri ios dev       # or: android dev
```

## Required setup

- `src-tauri/capabilities/default.json` grants `media-toolkit:default`, and
  `dialog:default` for the file dialogs on desktop.
- `src-tauri/tauri.conf.json` enables the asset protocol, which is only needed to
  preview files inside the web view.
