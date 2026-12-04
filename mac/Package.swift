// swift-tools-version:5.9
// Gloss for Mac: an AppKit shell over gloss-core (linked in-process, D2).
import PackageDescription

let coreLib = Context.packageDirectory + "/../target/release"

let package = Package(
    name: "Gloss",
    platforms: [.macOS(.v14)],
    targets: [
        // The C ABI of gloss-core (core/include/gloss.h), exposed as a Clang module.
        .systemLibrary(name: "CGloss", path: "Sources/CGloss"),
        .executableTarget(
            name: "Gloss",
            dependencies: ["CGloss"],
            path: "Sources/Gloss",
            linkerSettings: [
                .unsafeFlags(["-L", coreLib, "-Xlinker", "-dead_strip"]),
                .linkedLibrary("gloss_core"),
                .linkedFramework("AppKit"),
                .linkedFramework("ImageIO"),
            ]
        ),
    ]
)
