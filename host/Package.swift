// swift-tools-version:5.9
import PackageDescription
let package = Package(
    name: "NotVNCHost",
    platforms: [.macOS(.v14)],
    targets: [
        .executableTarget(name: "NotVNCHost"),
        .testTarget(name: "NotVNCHostTests", dependencies: ["NotVNCHost"]),
    ]
)
