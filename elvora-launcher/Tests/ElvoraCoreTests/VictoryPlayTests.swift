import Foundation
import XCTest
@testable import ElvoraCore

final class VictoryPlayTests: XCTestCase {
    private var root: URL!
    private var checkout: URL!
    private var script: URL!
    private var wine: URL!
    private var game: URL!
    private var log: URL!
    private var lock: URL!
    private var quit: URL!
    private let manager = FileManager.default

    override func setUpWithError() throws {
        root = manager.temporaryDirectory.appendingPathComponent("victory-play-\(UUID().uuidString)", isDirectory: true)
        checkout = root.appendingPathComponent("checkout", isDirectory: true)
        script = checkout.appendingPathComponent("tools/macos/victory.sh")
        wine = checkout.appendingPathComponent("target/wine-cx/bin/wine")
        game = root.appendingPathComponent("game/game_scarlett_master.exe")
        log = root.appendingPathComponent("logs/run.log")
        lock = root.appendingPathComponent("state/run.lock")
        quit = root.appendingPathComponent("state/quit")
        try manager.createDirectory(at: script.deletingLastPathComponent(), withIntermediateDirectories: true)
        try manager.createDirectory(at: wine.deletingLastPathComponent(), withIntermediateDirectories: true)
        try manager.createDirectory(at: checkout.appendingPathComponent("target/wine-cx/lib/external/D3DMetal.framework/Versions/A/Resources"), withIntermediateDirectories: true)
        try manager.createDirectory(at: checkout.appendingPathComponent("tools/macos/sets"), withIntermediateDirectories: true)
        for profile in VictoryPlay.supportedProfiles {
            try "VICTORY_OUTPUT=1280x720\n".write(to: checkout.appendingPathComponent("tools/macos/sets/\(profile).txt"),
                                                   atomically: true, encoding: .utf8)
        }
        try manager.createDirectory(at: game.deletingLastPathComponent(), withIntermediateDirectories: true)
        try "#!/bin/sh\nexit 0\n".write(to: script, atomically: true, encoding: .utf8)
        try manager.setAttributes([.posixPermissions: 0o755], ofItemAtPath: script.path)
        try "wine\n".write(to: wine, atomically: true, encoding: .utf8)
        try manager.setAttributes([.posixPermissions: 0o755], ofItemAtPath: wine.path)
        let wineserver = wine.deletingLastPathComponent().appendingPathComponent("wineserver")
        try "wineserver\n".write(to: wineserver, atomically: true, encoding: .utf8)
        try manager.setAttributes([.posixPermissions: 0o755], ofItemAtPath: wineserver.path)
        try Data("MZ".utf8).write(to: game)
        try Data("rpf".utf8).write(to: game.deletingLastPathComponent().appendingPathComponent("appdata0.rpf"))
        let framework = checkout.appendingPathComponent("target/wine-cx/lib/external/D3DMetal.framework")
        try Data("metal".utf8).write(to: framework.appendingPathComponent("Versions/A/D3DMetal"))
        try manager.setAttributes([.posixPermissions: 0o755], ofItemAtPath: framework.appendingPathComponent("Versions/A/D3DMetal").path)
        let plist = try PropertyListSerialization.data(fromPropertyList: ["CFBundleShortVersionString": "4.0b3"],
                                                       format: .xml, options: 0)
        try plist.write(to: framework.appendingPathComponent("Versions/A/Resources/Info.plist"))
        let victory = checkout.appendingPathComponent("target/x86_64-pc-windows-gnullvm/release/victory.exe")
        try manager.createDirectory(at: victory.deletingLastPathComponent(), withIntermediateDirectories: true)
        try Data("MZ".utf8).write(to: victory)
        try manager.setAttributes([.posixPermissions: 0o755], ofItemAtPath: victory.path)
    }

    override func tearDownWithError() throws {
        try? manager.removeItem(at: root)
    }

    private func plan(_ executable: URL? = nil,
                      environment: [String: String] = [:],
                      memory: UInt64 = 8 << 30,
                      profile: String? = nil,
                      console: String? = nil) throws -> VictoryPlay.Plan {
        try VictoryPlay.plan(executable: executable ?? game,
                             environment: environment,
                             script: script,
                             log: log,
                             lock: lock,
                             quit: quit,
                             profile: profile,
                             console: console,
                             physicalMemory: memory,
                             home: root,
                             fileManager: manager)
    }

    func testThePlanUsesTheScriptAndTheFlatWindowsPath() throws {
        let plan = try plan()
        XCTAssertEqual(plan.arguments, ["run", "Z:" + game.path.replacingOccurrences(of: "/", with: "\\"), "--console", "series-s", "--execute"])
        XCTAssertEqual(plan.script, script)
        XCTAssertEqual(plan.wine, wine)
        XCTAssertEqual(plan.workingDirectory, checkout)
        XCTAssertEqual(plan.game, game)
        XCTAssertEqual(plan.profile, "16gb")
        XCTAssertEqual(plan.console, "series-s")
        XCTAssertEqual(plan.environment["VICTORY_SET"], "16gb")
        XCTAssertEqual(plan.environment["VICTORY_GAME_DIR"], game.deletingLastPathComponent().path)
        XCTAssertEqual(plan.environment["VICTORY_QUIT_FILE"], quit.path)
        XCTAssertEqual(plan.environment["WINEPREFIX"], checkout.appendingPathComponent("target/wineprefix-play").path)
        XCTAssertTrue(plan.environment["PATH"]?.split(separator: ":").contains("/opt/homebrew/bin") ?? false)
    }

    func testTheProfileFollowsMemoryAndAnExplicitProfileWins() throws {
        let small = try plan(memory: 16 << 30)
        XCTAssertEqual(small.profile, "16gb")
        XCTAssertEqual(small.console, "series-s")
        let large = try plan(memory: 64 << 30)
        XCTAssertEqual(large.profile, "m1max")
        XCTAssertEqual(large.console, "series-x")
        let chosen = try plan(memory: 64 << 30, profile: "24gb", console: "series-s")
        XCTAssertEqual(chosen.profile, "24gb")
        XCTAssertEqual(chosen.console, "series-s")
    }

    func testAnUnknownProfileListsTheSets() throws {
        XCTAssertThrowsError(try plan(profile: "8gb")) { error in
            let failure = error as? VictoryPlay.Failure
            XCTAssertEqual(failure?.title, "No such VIctory profile")
            XCTAssertTrue(failure?.message.contains("16gb") ?? false)
        }
    }

    func testReadinessChecksEveryPrerequisiteAndListsWhatIsMissing() throws {
        let ready = VictoryPlay.readiness(executable: game, environment: [:], script: script,
                                          physicalMemory: 8 << 30, home: root, fileManager: manager)
        XCTAssertTrue(ready.isReady, ready.summary)
        XCTAssertEqual(ready.items.count, 9)

        try manager.removeItem(at: checkout.appendingPathComponent("target/x86_64-pc-windows-gnullvm/release/victory.exe"))
        try manager.removeItem(at: game.deletingLastPathComponent().appendingPathComponent("appdata0.rpf"))
        let missing = VictoryPlay.readiness(executable: game, environment: [:], script: script,
                                            physicalMemory: 8 << 30, home: root, fileManager: manager)
        XCTAssertFalse(missing.isReady)
        XCTAssertEqual(Set(missing.missing.map(\.requirement)), [.victory, .packages])
        XCTAssertTrue(missing.summary.contains("victory.exe"))
    }

    func testAMissingVictoryBinaryIsRefused() throws {
        try manager.removeItem(at: checkout.appendingPathComponent("target/x86_64-pc-windows-gnullvm/release/victory.exe"))
        XCTAssertThrowsError(try plan()) { error in
            let failure = error as? VictoryPlay.Failure
            XCTAssertEqual(failure?.title, "VIctory is not built")
            XCTAssertTrue(failure?.message.contains("setup.sh") ?? false)
        }
    }

    func testANestedLayoutNamesTheStagingNeed() throws {
        let flat = game.deletingLastPathComponent().appendingPathComponent("appdata0.rpf")
        let nested = game.deletingLastPathComponent().appendingPathComponent("Game")
        try manager.createDirectory(at: nested, withIntermediateDirectories: true)
        try manager.moveItem(at: flat, to: nested.appendingPathComponent("appdata0.rpf"))
        XCTAssertThrowsError(try plan()) { error in
            let failure = error as? VictoryPlay.Failure
            XCTAssertEqual(failure?.title, "The game packages are not flat")
            XCTAssertTrue(failure?.message.contains("staging") ?? false)
        }
    }

    func testANestedDumpIsStagedWithSymlinksAndBecomesReady() throws {
        let flat = game.deletingLastPathComponent().appendingPathComponent("appdata0.rpf")
        let nested = game.deletingLastPathComponent().appendingPathComponent("Game")
        try manager.createDirectory(at: nested, withIntermediateDirectories: true)
        try manager.moveItem(at: flat, to: nested.appendingPathComponent("appdata0.rpf"))
        let staged = try VictoryPlay.stageGameFiles(for: game, home: root, fileManager: manager)
        XCTAssertEqual(staged.resolvingSymlinksInPath(), game.resolvingSymlinksInPath())
        let stagedRPF = staged.deletingLastPathComponent().appendingPathComponent("appdata0.rpf")
        XCTAssertEqual(try stagedRPF.resourceValues(forKeys: [.isSymbolicLinkKey]).isSymbolicLink, true)
        XCTAssertEqual(stagedRPF.resolvingSymlinksInPath(), nested.appendingPathComponent("appdata0.rpf").resolvingSymlinksInPath())
        XCTAssertEqual(try Data(contentsOf: stagedRPF), Data("rpf".utf8))
        XCTAssertTrue(manager.fileExists(atPath: nested.appendingPathComponent("appdata0.rpf").path))
        let readiness = VictoryPlay.readiness(executable: game, environment: [:], script: script,
                                              physicalMemory: 8 << 30, home: root, fileManager: manager)
        XCTAssertTrue(readiness.isReady, readiness.summary)
    }

    func testALegacyStageIsUsedOnlyWhenItsLinksResolveToThisDump() throws {
        let flat = game.deletingLastPathComponent().appendingPathComponent("appdata0.rpf")
        let nested = game.deletingLastPathComponent().appendingPathComponent("Game")
        try manager.createDirectory(at: nested, withIntermediateDirectories: true)
        try manager.moveItem(at: flat, to: nested.appendingPathComponent("appdata0.rpf"))
        let legacy = root.appendingPathComponent("Library/Caches/Elvora/Victory/game-stage")
        try manager.createDirectory(at: legacy, withIntermediateDirectories: true)
        try manager.createSymbolicLink(at: legacy.appendingPathComponent(game.lastPathComponent),
                                       withDestinationURL: game)
        try manager.createSymbolicLink(at: legacy.appendingPathComponent("appdata0.rpf"),
                                       withDestinationURL: nested.appendingPathComponent("appdata0.rpf"))
        XCTAssertEqual(VictoryPlay.stagedExecutable(for: game, home: root, fileManager: manager)?.resolvingSymlinksInPath(),
                       game.resolvingSymlinksInPath())

        let other = root.appendingPathComponent("other/game/game_scarlett_master.exe")
        let otherNested = other.deletingLastPathComponent().appendingPathComponent("Game")
        try manager.createDirectory(at: otherNested, withIntermediateDirectories: true)
        try Data("MZ".utf8).write(to: other)
        try Data("other-rpf".utf8).write(to: otherNested.appendingPathComponent("appdata0.rpf"))
        XCTAssertNil(VictoryPlay.stagedExecutable(for: other, home: root, fileManager: manager))
        XCTAssertTrue(VictoryPlay.needsStaging(for: other, home: root, fileManager: manager))
    }

    func testAMixedLegacyStageIsRefused() throws {
        let flat = game.deletingLastPathComponent().appendingPathComponent("appdata0.rpf")
        let nested = game.deletingLastPathComponent().appendingPathComponent("Game")
        try manager.createDirectory(at: nested, withIntermediateDirectories: true)
        try manager.moveItem(at: flat, to: nested.appendingPathComponent("appdata0.rpf"))
        let legacy = root.appendingPathComponent("Library/Caches/Elvora/Victory/game-stage")
        try manager.createDirectory(at: legacy, withIntermediateDirectories: true)
        try manager.createSymbolicLink(at: legacy.appendingPathComponent(game.lastPathComponent),
                                       withDestinationURL: game)
        try manager.createSymbolicLink(at: legacy.appendingPathComponent("appdata0.rpf"),
                                       withDestinationURL: nested.appendingPathComponent("appdata0.rpf"))
        let outside = root.appendingPathComponent("outside-package.rpf")
        try Data("outside".utf8).write(to: outside)
        try manager.createSymbolicLink(at: legacy.appendingPathComponent("mixed.rpf"),
                                       withDestinationURL: outside)
        XCTAssertNil(VictoryPlay.stagedExecutable(for: game, home: root, fileManager: manager))
        XCTAssertTrue(VictoryPlay.needsStaging(for: game, home: root, fileManager: manager))
    }

    func testSameNamedDumpsGetSeparateVerifiedStages() throws {
        let flat = game.deletingLastPathComponent().appendingPathComponent("appdata0.rpf")
        let nested = game.deletingLastPathComponent().appendingPathComponent("Game")
        try manager.createDirectory(at: nested, withIntermediateDirectories: true)
        try manager.moveItem(at: flat, to: nested.appendingPathComponent("appdata0.rpf"))
        let first = try VictoryPlay.stageGameFiles(for: game, home: root, fileManager: manager)

        let other = root.appendingPathComponent("other/game/game_scarlett_master.exe")
        let otherNested = other.deletingLastPathComponent().appendingPathComponent("Game")
        try manager.createDirectory(at: otherNested, withIntermediateDirectories: true)
        try Data("MZ".utf8).write(to: other)
        try Data("other-rpf".utf8).write(to: otherNested.appendingPathComponent("appdata0.rpf"))
        let second = try VictoryPlay.stageGameFiles(for: other, home: root, fileManager: manager)

        XCTAssertNotEqual(first.deletingLastPathComponent(), second.deletingLastPathComponent())
        XCTAssertEqual(first.resolvingSymlinksInPath(), game.resolvingSymlinksInPath())
        XCTAssertEqual(second.resolvingSymlinksInPath(), other.resolvingSymlinksInPath())
        XCTAssertNil(VictoryPlay.stagedExecutable(for: root.appendingPathComponent("elsewhere/game/game_scarlett_master.exe"),
                                                  home: root, fileManager: manager))
    }

    func testAnOldD3DMetalIsRefused() throws {
        let plist = checkout.appendingPathComponent("target/wine-cx/lib/external/D3DMetal.framework/Versions/A/Resources/Info.plist")
        let old = try PropertyListSerialization.data(fromPropertyList: ["CFBundleShortVersionString": "4.0b2"],
                                                     format: .xml, options: 0)
        try old.write(to: plist)
        XCTAssertThrowsError(try plan()) { error in
            XCTAssertEqual((error as? VictoryPlay.Failure)?.title, "D3DMetal is incomplete")
        }
    }

    func testAMissingWineNamesSetup() throws {
        try manager.removeItem(at: wine)
        XCTAssertThrowsError(try plan()) { error in
            let failure = error as? VictoryPlay.Failure
            XCTAssertEqual(failure?.title, "VIctory's Wine is not built")
            XCTAssertTrue(failure?.message.contains("setup.sh") ?? false)
        }
    }

    func testAnExplicitWineThatIsNotThereIsNotSilentlySkipped() throws {
        let missing = root.appendingPathComponent("not-wine")
        XCTAssertThrowsError(try plan(environment: ["WINE": missing.path])) { error in
            XCTAssertEqual((error as? VictoryPlay.Failure)?.title, "The Wine executable was not found")
        }
    }

    func testD3DMetalIsRequired() throws {
        try manager.removeItem(at: checkout.appendingPathComponent("target/wine-cx/lib/external/D3DMetal.framework"))
        XCTAssertThrowsError(try plan()) { error in
            let failure = error as? VictoryPlay.Failure
            XCTAssertEqual(failure?.title, "D3DMetal is missing")
            XCTAssertTrue(failure?.message.contains("Game Porting Toolkit") ?? false)
        }
    }

    func testTheGameMustBeOutsideTheCheckout() throws {
        let inside = checkout.appendingPathComponent("game.exe")
        try Data("MZ".utf8).write(to: inside)
        XCTAssertThrowsError(try plan(inside)) { error in
            XCTAssertEqual((error as? VictoryPlay.Failure)?.title, "The game folder is inside the VIctory checkout")
        }
    }

    func testAnUnreadableTitleIsRefused() throws {
        try manager.removeItem(at: game)
        XCTAssertThrowsError(try plan()) { error in
            XCTAssertEqual((error as? VictoryPlay.Failure)?.title, "The Xbox title cannot be read")
        }
    }

    func testAMissingScriptNamesTheCheckout() throws {
        let other = root.appendingPathComponent("tools/macos/other.sh")
        XCTAssertThrowsError(try VictoryPlay.plan(executable: game, environment: [:], script: other, home: root,
                                                  fileManager: manager))
    }

    func testStatusReadsTheRuntimesMarkersAndFailures() throws {
        let text = """
        build          Series 1.0.2.1 (abc)
        console        series-s
        title dll      msvcp140.dll
        title dll      vcruntime140.dll
        missing dlls   audio.dll, media.dll
        title exited with 3
        """
        try manager.createDirectory(at: log.deletingLastPathComponent(), withIntermediateDirectories: true)
        try text.write(to: log, atomically: true, encoding: .utf8)
        let status = VictoryPlay.status(log: log)
        XCTAssertEqual(status.build, "Series 1.0.2.1 (abc)")
        XCTAssertEqual(status.console, "series-s")
        XCTAssertEqual(status.titleDLLs, ["msvcp140.dll", "vcruntime140.dll"])
        XCTAssertEqual(status.missingDLLs, ["audio.dll", "media.dll"])
        XCTAssertEqual(status.titleExit, "3")
        XCTAssertTrue(status.summary.contains("title exited"))
        XCTAssertTrue(status.tail.contains { $0.contains("build") })
    }

    func testTheCrashLogIsFoundUnderThePrefix() throws {
        let crash = root.appendingPathComponent("prefix/drive_c/users/me/AppData/Local/victory/data/00000000/crashes.log")
        try manager.createDirectory(at: crash.deletingLastPathComponent(), withIntermediateDirectories: true)
        try "boom".write(to: crash, atomically: true, encoding: .utf8)
        XCTAssertEqual(VictoryPlay.crashLog(prefix: root.appendingPathComponent("prefix"))?.resolvingSymlinksInPath(),
                       crash.resolvingSymlinksInPath())
    }

    func testALongLogKeepsTheEarlyBuildMarker() throws {
        try manager.createDirectory(at: log.deletingLastPathComponent(), withIntermediateDirectories: true)
        var text = "build          Series 1.0.2.1 (abc)\nconsole        series-s\n"
        text += String(repeating: "noise\n", count: 80_000)
        text += "title exited with 0\n"
        try text.write(to: log, atomically: true, encoding: .utf8)
        let status = VictoryPlay.status(log: log)
        XCTAssertEqual(status.build, "Series 1.0.2.1 (abc)")
        XCTAssertEqual(status.console, "series-s")
        XCTAssertEqual(status.titleExit, "0")
    }

    func testACorruptLockFromACrashedRunIsReclaimed() throws {
        try manager.createDirectory(at: lock.deletingLastPathComponent(), withIntermediateDirectories: true)
        try "not json".write(to: lock, atomically: true, encoding: .utf8)
        let plan = try plan()
        let session = try VictoryPlay.start(plan, fileManager: manager)
        session.process.waitUntilExit()
        XCTAssertEqual(session.process.terminationStatus, 0)
    }

    func testStopKillsAChildThatIgnoresTheQuitFileBeforeReleasingTheLock() throws {
        let childPID = root.appendingPathComponent("state/child.pid")
        try manager.createDirectory(at: childPID.deletingLastPathComponent(), withIntermediateDirectories: true)
        try """
        #!/bin/sh
        sleep 30 &
        echo $! > "$VICTORY_CHILD_PID"
        while true; do sleep 1; done
        """.write(to: script, atomically: true, encoding: .utf8)
        try manager.setAttributes([.posixPermissions: 0o755], ofItemAtPath: script.path)

        let plan = try plan(environment: ["VICTORY_CHILD_PID": childPID.path])
        let session = try VictoryPlay.start(plan, fileManager: manager)
        let deadline = Date().addingTimeInterval(2)
        while !manager.fileExists(atPath: childPID.path), Date() < deadline { Thread.sleep(forTimeInterval: 0.05) }
        let child = Int32((try String(contentsOf: childPID, encoding: .utf8)).trimmingCharacters(in: .whitespacesAndNewlines)) ?? 0
        XCTAssertGreaterThan(child, 0)

        let outcome = VictoryPlay.stop(session, timeout: 0.2, fileManager: manager)
        XCTAssertTrue(outcome.exited)
        XCTAssertFalse(manager.fileExists(atPath: lock.path))
        XCTAssertNotEqual(kill(child, 0), 0, "the build/runtime child is gone")
    }

    func testStartTakesTheLockAndStopUsesTheQuitFile() throws {
        try """
        #!/bin/sh
        while [ ! -f "$VICTORY_QUIT_FILE" ]; do sleep 0.05; done
        echo stopped cleanly
        exit 0
        """.write(to: script, atomically: true, encoding: .utf8)
        try manager.setAttributes([.posixPermissions: 0o755], ofItemAtPath: script.path)

        let plan = try plan()
        let session = try VictoryPlay.start(plan, fileManager: manager)
        XCTAssertTrue(manager.fileExists(atPath: lock.path))
        XCTAssertThrowsError(try VictoryPlay.start(plan, fileManager: manager)) { error in
            XCTAssertEqual((error as? VictoryPlay.Failure)?.title, "VIctory is already running")
        }

        let outcome = VictoryPlay.stop(session, timeout: 5, fileManager: manager)
        XCTAssertFalse(outcome.forced)
        XCTAssertTrue(outcome.exited)
        XCTAssertFalse(manager.fileExists(atPath: quit.path))
        XCTAssertFalse(manager.fileExists(atPath: lock.path))
        let text = try String(contentsOf: log, encoding: .utf8)
        XCTAssertTrue(text.contains("stopped cleanly"))
    }
}
