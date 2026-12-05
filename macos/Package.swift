// swift-tools-version: 5.10
import PackageDescription

let package = Package(
    name: "LiteBoxApp",
    platforms: [
        .macOS(.v14)
    ],
    products: [
        .executable(name: "LiteBoxApp", targets: ["LiteBoxApp"])
    ],
    targets: [
        .executableTarget(
            name: "LiteBoxApp",
            path: "Sources/LiteBoxApp"
        ),
        .testTarget(
            name: "LiteBoxAppTests",
            dependencies: ["LiteBoxApp"],
            path: "Tests/LiteBoxAppTests"
        )
    ]
)
