// swift-tools-version:5.7
import PackageDescription

/// Pure decision logic for the media-toolkit iOS plugin.
///
/// Kept out of the plugin target so it can be exercised with `swift test` on
/// macOS, without a simulator and without the Tauri runtime.
let package = Package(
    name: "MediaToolkitCore",
    platforms: [.macOS(.v10_13), .iOS(.v14)],
    products: [
        .library(name: "MediaToolkitCore", targets: ["MediaToolkitCore"])
    ],
    targets: [
        .target(name: "MediaToolkitCore"),
        .testTarget(name: "MediaToolkitCoreTests", dependencies: ["MediaToolkitCore"]),
    ]
)
