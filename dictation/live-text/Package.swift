// swift-tools-version: 6.2
import PackageDescription

// On its own, so its tests build without the speech engine.
let package = Package(
    name: "live-text",
    platforms: [.macOS(.v15)],
    products: [.library(name: "LiveText", targets: ["LiveText"])],
    targets: [.target(name: "LiveText"), .testTarget(name: "LiveTextTests", dependencies: ["LiveText"])]
)
