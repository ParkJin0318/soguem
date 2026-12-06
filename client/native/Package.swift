// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "meeting-audio",
    platforms: [.macOS(.v15)],
    products: [
        .executable(name: "meeting-audio", targets: ["MeetingAudio"]),
    ],
    targets: [
        .target(name: "MeetingCore"),
        .executableTarget(
            name: "MeetingAudio",
            dependencies: ["MeetingCore"]
        ),
        .testTarget(
            name: "MeetingCoreTests",
            dependencies: ["MeetingCore"]
        ),
    ]
)
