// swift-tools-version:5.9
import PackageDescription

let package = Package(
    name: "ConcordiaLauncher",
    platforms: [.macOS(.v14)],
    dependencies: [
        // Google's WebRTC, prebuilt (BSD-3-Clause), for voice in parties: arm64 and x86_64.
        .package(url: "https://github.com/stasel/WebRTC.git", exact: "155.0.0"),
        // LiveKit's client (Apache-2.0), for the optional media server: share plays with more
        // viewers than the mesh holds and big party calls. It brings its own renamed WebRTC
        // (LiveKitWebRTC), which links beside stasel's.
        .package(url: "https://github.com/livekit/client-sdk-swift.git", exact: "2.18.0"),
    ],
    targets: [
        // The ATRAC9 decoder for games' theme songs (vendored LibAtrac9, see its README).
        .target(name: "CAtrac9", path: "Sources/CAtrac9", exclude: ["LICENSE", "README.md"],
                cSettings: [.unsafeFlags(["-w"])]),
        // macOS's own libarchive (/usr/lib), for games dumped as a zip (GameArchives.swift).
        .systemLibrary(name: "CArchive", path: "Sources/CArchive"),
        // What the emulator host's client (ConcordiaCore/RetroHost) needs from C: sequentially consistent
        // atomics on the frame ring's `latest` and `reading`, and the CMSG macros for a ring's descriptor.
        .target(name: "CRetroHost", path: "Sources/CRetroHost"),
        // Game folders, SELF unwrapping, patches and the conversion into a Mac bundle: no UI.
        .target(name: "ConcordiaCore", dependencies: ["CAtrac9", "CArchive", "CRetroHost"], path: "Sources/ConcordiaCore"),
        // Share play's audio device for WebRTC: the game's sound in, the received sound out.
        .target(name: "CShareAudio", dependencies: [.product(name: "WebRTC", package: "WebRTC")], path: "Sources/CShareAudio"),
        // Share play over WebRTC: the host's stream to each viewer and a viewer's side of it.
        .target(name: "ConcordiaSharePlay", dependencies: ["ConcordiaCore", "CShareAudio", .product(name: "WebRTC", package: "WebRTC")], path: "Sources/ConcordiaSharePlay"),
        // The optional media server (LiveKit): a big share play's picture and sound published once,
        // watched from it, and a big party's voice.
        .target(name: "ConcordiaMediaServer", dependencies: ["ConcordiaCore", .product(name: "LiveKit", package: "client-sdk-swift")], path: "Sources/ConcordiaMediaServer"),
        // Online play's game packets between players over WebRTC data channels.
        .target(name: "ConcordiaOnline", dependencies: ["ConcordiaCore", "CShareAudio", .product(name: "WebRTC", package: "WebRTC")], path: "Sources/ConcordiaOnline"),
        // The PS5-style launcher.
        .executableTarget(name: "Concordia", dependencies: ["ConcordiaCore", "ConcordiaSharePlay", "ConcordiaOnline", "ConcordiaMediaServer", .product(name: "WebRTC", package: "WebRTC")], path: "Sources/Concordia"),
        // The same pipeline from the command line, for scripted checks.
        .executableTarget(name: "concordia-tool", dependencies: ["ConcordiaCore"], path: "Sources/concordia-tool"),
        // The emulator host's side of the RetroHost tests, where Swift cannot reach: a ring's shared
        // memory object (shm_open is variadic) and sendmsg with descriptors (the CMSG macros).
        .target(name: "CRetroHostTesting", path: "Tests/CRetroHostTesting"),
        // Unit tests of the core, run with `swift test`.
        .testTarget(name: "ConcordiaCoreTests", dependencies: ["ConcordiaCore", "CRetroHostTesting"], path: "Tests/ConcordiaCoreTests", exclude: ["Fixtures"]),
        // Share play's WebRTC wiring end to end in one process, with a synthetic picture.
        .testTarget(name: "ConcordiaSharePlayTests", dependencies: ["ConcordiaSharePlay"], path: "Tests/ConcordiaSharePlayTests"),
        // The media server end to end against a LiveKit dev server, when CONCORDIA_LIVEKIT_URL names one.
        .testTarget(name: "ConcordiaMediaServerTests", dependencies: ["ConcordiaMediaServer"], path: "Tests/ConcordiaMediaServerTests"),
        // Online play end to end in one process: two launchers, two fake engines, real data channels.
        .testTarget(name: "ConcordiaOnlineTests", dependencies: ["ConcordiaOnline"], path: "Tests/ConcordiaOnlineTests"),
        // The launcher's texts against its language files in l10n (TRANSLATING.md there).
        .testTarget(name: "ConcordiaTests", dependencies: ["Concordia"], path: "Tests/ConcordiaTests"),
    ]
)
