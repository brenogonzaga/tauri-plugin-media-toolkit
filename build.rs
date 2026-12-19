const COMMANDS: &[&str] = &[
    "select_media_file",
    "get_media_info",
    "trim",
    "convert",
    "extract_audio",
    "cancel",
    "play",
    "pause",
    "resume",
    "stop",
    "seek",
    "get_playback_status",
    "set_volume",
    "check_permission",
    "request_permission",
    "cleanup_cache",
];

fn main() {
    // Tauri uses version 6 of the Windows common controls, which an app asks for in
    // the manifest that tauri-build gives it. Without one, the tests do not start.
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
        println!("cargo:rustc-link-arg=/MANIFEST:EMBED");
        println!("cargo:rustc-link-arg=/MANIFESTDEPENDENCY:type='win32' name='Microsoft.Windows.Common-Controls' version='6.0.0.0' processorArchitecture='*' publicKeyToken='6595b64144ccf1df' language='*'");
    }

    tauri_plugin::Builder::new(COMMANDS)
        .android_path("android")
        .ios_path("ios")
        .build();
}
