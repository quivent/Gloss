// swift-tools-version:5.9
// Lectern for Mac: an AppKit shell over lectern-core (linked in-process, D2).
import PackageDescription

let coreLib = Context.packageDirectory + "/../target/release"

let package = Package(
    name: "Lectern",
    platforms: [.macOS(.v14)],
    targets: [
        // The C ABI of lectern-core (core/include/lectern.h), exposed as a Clang module.
        .systemLibrary(name: "CLectern", path: "Sources/CLectern"),
        .executableTarget(
            name: "Lectern",
            dependencies: ["CLectern"],
            path: "Sources/Lectern",
            linkerSettings: [
                .unsafeFlags(["-L", coreLib, "-Xlinker", "-dead_strip"]),
                .linkedLibrary("lectern_core"),
                .linkedFramework("AppKit"),
                .linkedFramework("ImageIO"),
            ]
        ),
    ]
)
