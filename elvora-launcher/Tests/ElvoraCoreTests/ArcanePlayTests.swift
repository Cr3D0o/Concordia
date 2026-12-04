@testable import ElvoraCore
import XCTest

final class ArcanePlayTests: XCTestCase {
    private let blocked = """
    image: /tmp/game.exe
    A PARSE: READY — PE32+ accepted, 1 section(s)
    F ENTRY: BLOCKED — unresolved=507
    H GFX: BLOCKED — no device exists
    J RENDER: BLOCKED — depends on H
    verdict: execution has not reached game startup
    """

    private let ready = """
    image: /tmp/game.exe
    A PARSE: READY — PE32+ accepted, 1 section(s)
    F ENTRY: READY — entry 0x140001000, executable=true, imports_resolved=true
    H GFX: READY — device created
    J RENDER: READY — first frame presented
    verdict: all stages reached
    """

    func testParseBlockedStagesAndVerdict() {
        let report = ArcanePlay.parse(blocked)
        XCTAssertFalse(report.isPlayable)
        XCTAssertEqual(report.blockers.map(\.code), ["F", "H", "J"])
        XCTAssertEqual(report.stage("F")?.name, "ENTRY")
        XCTAssertEqual(report.stage("F")?.state, "BLOCKED")
        XCTAssertEqual(report.stage("F")?.detail, "unresolved=507")
        XCTAssertEqual(report.stage("H")?.name, "GFX")
        XCTAssertEqual(report.stage("J")?.name, "RENDER")
        XCTAssertEqual(report.stage("A")?.name, "PARSE")
        XCTAssertNil(report.stage("verdict"))
        XCTAssertTrue(report.summary.hasPrefix("ARCANE cannot start this title yet."))
        XCTAssertTrue(report.summary.contains("F ENTRY: BLOCKED — unresolved=507"))
        XCTAssertTrue(report.summary.contains("H GFX: BLOCKED — no device exists"))
        XCTAssertTrue(report.summary.contains("J RENDER: BLOCKED — depends on H"))
        XCTAssertTrue(report.summary.contains("verdict: execution has not reached game startup"))
    }

    func testParseAllReadyStagesIsPlayable() {
        let report = ArcanePlay.parse(ready)
        XCTAssertTrue(report.isPlayable)
        XCTAssertTrue(report.blockers.isEmpty)
        XCTAssertEqual(report.summary, "ARCANE passed its Xbox checks.")
        XCTAssertEqual(report.stage("F")?.state, "READY")
        XCTAssertEqual(report.stage("H")?.state, "READY")
        XCTAssertEqual(report.stage("J")?.state, "READY")
    }

    func testMissingStagesAreBlocked() {
        let report = ArcanePlay.parse("""
        image: /tmp/game.exe
        A PARSE: READY — PE32+ accepted, 1 section(s)
        """)
        XCTAssertFalse(report.isPlayable)
        XCTAssertEqual(report.blockers.map(\.code), ["F", "H", "J"])
        XCTAssertEqual(report.blockers.map(\.state), ["NOT RUN", "NOT RUN", "NOT RUN"])
        XCTAssertTrue(report.summary.contains("F ENTRY: NOT RUN"))
        XCTAssertTrue(report.summary.contains("H GFX: NOT RUN"))
        XCTAssertTrue(report.summary.contains("J RENDER: NOT RUN"))
    }

    func testPartialStageIsNotReady() {
        let report = ArcanePlay.parse("""
        F ENTRY: READY — executable=true
        H GFX: PARTIAL — a policy handler exists, no device
        J RENDER: READY — first frame presented
        """)
        XCTAssertFalse(report.isPlayable)
        XCTAssertEqual(report.blockers.map(\.code), ["H"])
        XCTAssertEqual(report.stage("H")?.state, "PARTIAL")
    }

    func testInspectRunsXboxStagesAgainstTheTitle() throws {
        let root = try temporaryFolder()
        defer { try? FileManager.default.removeItem(at: root) }
        let title = root.appendingPathComponent("game.exe")
        try Data("MZ".utf8).write(to: title)
        let engine = root.appendingPathComponent("arcane")
        let script = """
        #!/bin/sh
        if [ "$1" != "xbox-stages" ]; then
            echo "wrong command: $1" >&2
            exit 9
        fi
        if [ "$2" != "\(title.path)" ]; then
            echo "wrong title: $2" >&2
            exit 10
        fi
        cat <<'EOF'
        image: /tmp/game.exe
        F ENTRY: BLOCKED — unresolved=507
        H GFX: BLOCKED — no device exists
        J RENDER: BLOCKED — depends on H
        verdict: execution has not reached game startup
        EOF
        """
        try script.write(to: engine, atomically: true, encoding: .utf8)
        try FileManager.default.setAttributes([.posixPermissions: 0o755], ofItemAtPath: engine.path)

        let report = try ArcanePlay.inspect(title: title, engine: engine, timeout: 5)
        XCTAssertFalse(report.isPlayable)
        XCTAssertTrue(report.output.contains("F ENTRY: BLOCKED"))
        XCTAssertTrue(report.summary.contains("verdict: execution has not reached game startup"))
    }

    func testStartRunsXboxStartWithTheInstructionBudget() throws {
        let root = try temporaryFolder()
        defer { try? FileManager.default.removeItem(at: root) }
        let title = root.appendingPathComponent("game.exe")
        try Data("MZ".utf8).write(to: title)
        let engine = root.appendingPathComponent("arcane")
        let script = """
        #!/bin/sh
        if [ "$1" != "xbox-start" ]; then
            echo "wrong command: $1" >&2
            exit 9
        fi
        if [ "$2" != "\(title.path)" ] || [ "$3" != "--execute" ] || [ "$4" != "12345" ]; then
            echo "wrong arguments: $2 $3 $4" >&2
            exit 10
        fi
        cat <<'EOF'
        image: /tmp/game.exe
        F ENTRY: PARTIAL — executed 12345 instruction(s), imports_resolved=false, unresolved=507
        H GFX: BLOCKED — no D3D12.X device; 0 frame(s)
        J RENDER: BLOCKED — depends on H; 0 frame(s)
        K START: STOPPED — instruction budget 12345 reached; no sustained startup; 0 frame(s)
        verdict: native start attempted; instruction budget 12345 reached; no frame presented
        EOF
        """
        try script.write(to: engine, atomically: true, encoding: .utf8)
        try FileManager.default.setAttributes([.posixPermissions: 0o755], ofItemAtPath: engine.path)

        let report = try ArcanePlay.start(title: title, engine: engine, instructions: 12_345, timeout: 5)
        XCTAssertFalse(report.isPlayable)
        XCTAssertEqual(report.stage("F")?.state, "PARTIAL")
        XCTAssertEqual(report.stage("K")?.name, "START")
        XCTAssertEqual(report.stage("K")?.state, "STOPPED")
        XCTAssertTrue(report.summary.contains("K START: STOPPED"))
        XCTAssertTrue(report.summary.contains("no frame presented"))
    }

    func testStartNeedsAPositiveBudget() throws {
        let root = try temporaryFolder()
        defer { try? FileManager.default.removeItem(at: root) }
        let title = root.appendingPathComponent("game.exe")
        try Data("MZ".utf8).write(to: title)
        XCTAssertThrowsError(try ArcanePlay.start(title: title,
                                                  engine: root.appendingPathComponent("missing-arcane"),
                                                  instructions: 0, timeout: 1)) { error in
            XCTAssertEqual((error as? ArcanePlay.Failure)?.title, "ARCANE start needs an instruction budget")
        }
    }

    /// Opt-in integration test: the real Elvora `ArcanePlay` path, the release ARCANE engine and
    /// the user's GTA VI image. It is skipped unless the caller explicitly asks for it because it
    /// runs 290M guest instructions and reads a multi-gigabyte title.
    func testGTAVIDeviceCreationThroughElvora() throws {
        guard ProcessInfo.processInfo.environment["ELVORA_GTA_INTEGRATION"] == "1" else {
            throw XCTSkip("set ELVORA_GTA_INTEGRATION=1 to run against the real GTA VI image")
        }
        let title = URL(fileURLWithPath: "/Volumes/T7 Shield/PS5/GTA6/game_scarlett_master.exe")
        let engine = URL(fileURLWithPath: #filePath)
            .deletingLastPathComponent()
            .deletingLastPathComponent()
            .deletingLastPathComponent()
            .appendingPathComponent("rust/target/release/arcane")
        let report = try ArcanePlay.start(title: title, engine: engine,
                                          instructions: ArcanePlay.diagnosticStartInstructions,
                                          timeout: ArcanePlay.diagnosticStartTimeout)
        XCTAssertEqual(report.stage("H")?.state, "PARTIAL")
        XCTAssertTrue(report.stage("H")?.detail.contains("genuine Metal-backed D3D12.X device") == true)
        XCTAssertTrue(report.output.contains("D3D12.X"))
        XCTAssertEqual(report.stage("J")?.state, "BLOCKED")
    }

    func testMissingEngineThrows() throws {
        let root = try temporaryFolder()
        defer { try? FileManager.default.removeItem(at: root) }
        let title = root.appendingPathComponent("game.exe")
        try Data("MZ".utf8).write(to: title)
        XCTAssertThrowsError(try ArcanePlay.inspect(title: title,
                                                    engine: root.appendingPathComponent("missing-arcane"),
                                                    timeout: 1)) { error in
            XCTAssertEqual((error as? ArcanePlay.Failure)?.title, "ARCANE is missing")
        }
    }

    func testMissingTitleThrows() throws {
        let fixture = try makeFixture("""
        #!/bin/sh
        echo "should not run"
        """)
        let missing = fixture.root.appendingPathComponent("missing.exe")
        XCTAssertThrowsError(try ArcanePlay.inspect(title: missing, engine: fixture.engine, timeout: 1)) { error in
            XCTAssertEqual((error as? ArcanePlay.Failure)?.title, "The Xbox title cannot be read")
        }
    }

    func testNonzeroExitThrowsWithItsOutput() throws {
        let fixture = try makeFixture("""
        #!/bin/sh
        echo "load failed: bad image" >&2
        exit 1
        """)
        XCTAssertThrowsError(try ArcanePlay.inspect(title: fixture.title, engine: fixture.engine, timeout: 5)) { error in
            let failure = error as? ArcanePlay.Failure
            XCTAssertEqual(failure?.title, "ARCANE could not read this title")
            XCTAssertTrue(failure?.message.contains("load failed: bad image") == true)
        }
    }

    func testTimeoutStopsTheChild() throws {
        let fixture = try makeFixture("""
        #!/bin/sh
        exec sleep 5
        """)
        XCTAssertThrowsError(try ArcanePlay.inspect(title: fixture.title, engine: fixture.engine, timeout: 0.2)) { error in
            XCTAssertEqual((error as? ArcanePlay.Failure)?.title, "ARCANE took too long")
        }
    }

    func testCancelStopsTheChild() throws {
        let fixture = try makeFixture("""
        #!/bin/sh
        exec sleep 5
        """)
        defer { try? FileManager.default.removeItem(at: fixture.root) }
        let run = ArcanePlay.Run()
        DispatchQueue.global(qos: .utility).asyncAfter(deadline: .now() + 0.1) { run.cancel() }
        XCTAssertThrowsError(try ArcanePlay.inspect(title: fixture.title, engine: fixture.engine,
                                                    timeout: 30, run: run)) { error in
            XCTAssertEqual((error as? ArcanePlay.Failure)?.title, "ARCANE check was stopped")
        }
    }

    func testEmptyReportThrows() throws {
        let fixture = try makeFixture("""
        #!/bin/sh
        exit 0
        """)
        XCTAssertThrowsError(try ArcanePlay.inspect(title: fixture.title, engine: fixture.engine, timeout: 5)) { error in
            XCTAssertEqual((error as? ArcanePlay.Failure)?.title, "ARCANE said nothing")
        }
    }

    private struct Fixture {
        let root: URL
        let title: URL
        let engine: URL
    }

    private func temporaryFolder() throws -> URL {
        let root = FileManager.default.temporaryDirectory
            .appendingPathComponent("ArcanePlayTests-\(UUID().uuidString)", isDirectory: true)
        try FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)
        return root
    }

    private func makeFixture(_ script: String) throws -> Fixture {
        let root = try temporaryFolder()
        let title = root.appendingPathComponent("game.exe")
        try Data("MZ".utf8).write(to: title)
        let engine = root.appendingPathComponent("arcane")
        try script.write(to: engine, atomically: true, encoding: .utf8)
        try FileManager.default.setAttributes([.posixPermissions: 0o755], ofItemAtPath: engine.path)
        return Fixture(root: root, title: title, engine: engine)
    }
}
