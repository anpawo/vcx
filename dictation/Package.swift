// swift-tools-version: 6.2
import PackageDescription

let package = Package(
    name: "vcx-dictation",
    platforms: [.macOS(.v15)],
    dependencies: [
        .package(path: "live-text"),
        .package(url: "https://github.com/FluidInference/FluidAudio.git", exact: "0.18.8", traits: []),
    ],
    targets: [
        .executableTarget(name: "vcx-dictation", dependencies: [.product(name: "LiveText", package: "live-text"), .product(name: "FluidAudio", package: "FluidAudio")]),
    ]
)
