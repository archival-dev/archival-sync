// swift-tools-version: 5.9
import PackageDescription

let package = Package(
    name: "ArchivalSyncKit",
    platforms: [.macOS(.v14)],
    products: [.library(name: "ArchivalSyncKit", targets: ["ArchivalSyncKit"])],
    targets: [
        .binaryTarget(name: "ArchivalSyncFFI", path: "ArchivalSyncFFI.xcframework"),
        .target(
            name: "ArchivalSyncKit",
            dependencies: ["ArchivalSyncFFI"],
            linkerSettings: [
                .linkedFramework("Security"),
                .linkedFramework("CoreFoundation"),
                .linkedFramework("CoreServices"),
                .linkedFramework("SystemConfiguration"),
            ]
        ),
    ]
)
