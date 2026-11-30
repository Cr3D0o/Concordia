// swift-tools-version:5.9
import PackageDescription

let package = Package(
    name: "ElvoraLauncher",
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
        // What the emulator host's client (ElvoraCore/RetroHost) needs from C: sequentially consistent
        // atomics on the frame ring's `latest` and `reading`, and the CMSG macros for a ring's descriptor.
        .target(name: "CRetroHost", path: "Sources/CRetroHost"),
        // Game folders, SELF unwrapping, patches and the conversion into a Mac bundle: no UI.
        .target(name: "ElvoraCore", dependencies: ["CAtrac9", "CArchive", "CRetroHost"], path: "Sources/ElvoraCore"),
        // Share play's audio device for WebRTC: the game's sound in, the received sound out.
        .target(name: "CShareAudio", dependencies: [.product(name: "WebRTC", package: "WebRTC")], path: "Sources/CShareAudio"),
        // Share play over WebRTC: the host's stream to each viewer and a viewer's side of it.
        .target(name: "ElvoraSharePlay", dependencies: ["ElvoraCore", "CShareAudio", .product(name: "WebRTC", package: "WebRTC")], path: "Sources/ElvoraSharePlay"),
        // The optional media server (LiveKit): a big share play's picture and sound published once,
        // watched from it, and a big party's voice.
        .target(name: "ElvoraMediaServer", dependencies: ["ElvoraCore", .product(name: "LiveKit", package: "client-sdk-swift")], path: "Sources/ElvoraMediaServer"),
        // Online play's game packets between players over WebRTC data channels.
        .target(name: "ElvoraOnline", dependencies: ["ElvoraCore", "CShareAudio", .product(name: "WebRTC", package: "WebRTC")], path: "Sources/ElvoraOnline"),
        // The PS5-style launcher.
        .executableTarget(name: "Elvora", dependencies: ["ElvoraCore", "ElvoraSharePlay", "ElvoraOnline", "ElvoraMediaServer", .product(name: "WebRTC", package: "WebRTC")], path: "Sources/Elvora"),
        // The same pipeline from the command line, for scripted checks.
        .executableTarget(name: "elvora-tool", dependencies: ["ElvoraCore"], path: "Sources/elvora-tool"),
        // The emulator host's side of the RetroHost tests, where Swift cannot reach: a ring's shared
        // memory object (shm_open is variadic) and sendmsg with descriptors (the CMSG macros).
        .target(name: "CRetroHostTesting", path: "Tests/CRetroHostTesting"),
        // Unit tests of the core, run with `swift test`.
        .testTarget(name: "ElvoraCoreTests", dependencies: ["ElvoraCore", "CRetroHostTesting"], path: "Tests/ElvoraCoreTests", exclude: ["Fixtures"]),
        // Share play's WebRTC wiring end to end in one process, with a synthetic picture.
        .testTarget(name: "ElvoraSharePlayTests", dependencies: ["ElvoraSharePlay"], path: "Tests/ElvoraSharePlayTests"),
        // The media server end to end against a LiveKit dev server, when CONCORDIA_LIVEKIT_URL names one.
        .testTarget(name: "ElvoraMediaServerTests", dependencies: ["ElvoraMediaServer"], path: "Tests/ElvoraMediaServerTests"),
        // Online play end to end in one process: two launchers, two fake engines, real data channels.
        .testTarget(name: "ElvoraOnlineTests", dependencies: ["ElvoraOnline"], path: "Tests/ElvoraOnlineTests"),
        // The launcher's texts against its language files in l10n (TRANSLATING.md there).
        .testTarget(name: "ElvoraTests", dependencies: ["Elvora"], path: "Tests/ElvoraTests"),
    ]
)
