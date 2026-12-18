# iOS implementation

- `Sources/` is the Tauri plugin: commands, playback, and the document picker.
- `Core/` holds what needs neither UIKit nor Tauri (export plans, the exporter, media info), so it can be tested on macOS without a simulator:

```bash
cd ios/Core && swift test
```

The tests export the clips in `android/src/androidTest/assets`.
