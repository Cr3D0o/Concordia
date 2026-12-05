import XCTest
@testable import ElvoraCore

final class VXPlayIntegrationTests: XCTestCase {
    /// Opt-in: the real `preparePlay` → `start` → `stop` path with the user's GTA VI image and
    /// VIctory checkout. It opens a window and reads the multi-gigabyte dump, so it is skipped
    /// unless the caller asks for it.
    func testTheRealTitleStartsOnTheGPUBackendAndExitsCleanly() throws {
        guard ProcessInfo.processInfo.environment["ELVORA_VX_INTEGRATION"] == "1" else {
            throw XCTSkip("set ELVORA_VX_INTEGRATION=1 to run against the real GTA VI image")
        }
        let title = URL(fileURLWithPath: "/Volumes/T7 Shield/PS5/GTA6/game_scarlett_master.exe")
        let scratch = URL(fileURLWithPath: NSTemporaryDirectory())
            .appendingPathComponent("elvora-vx-\(UUID().uuidString)", isDirectory: true)
        try FileManager.default.createDirectory(at: scratch, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: scratch) }
        let log = scratch.appendingPathComponent("run.log")
        let plan = try VXPlay.preparePlay(executable: title,
                                          log: log,
                                          lock: scratch.appendingPathComponent("run.lock"),
                                          quit: scratch.appendingPathComponent("quit"))
        let session = try VXPlay.start(plan)
        var stopped = false
        defer { if !stopped { _ = VXPlay.stop(session, timeout: 15) } }

        // The script can spend minutes in its own prelude (killing a previous wineserver,
        // updating the prefix) before the runtime's first log line, so the window is generous.
        let deadline = Date().addingTimeInterval(300)
        var text = ""
        while Date() < deadline {
            text = (try? String(contentsOf: log, encoding: .utf8)) ?? ""
            if text.contains("frame presented") { break }
            Thread.sleep(forTimeInterval: 1)
        }
        let running = VXPlay.status(log: log)
        let outcome = VXPlay.stop(session, timeout: 30)
        stopped = true
        let finished = VXPlay.status(log: log)
        text = (try? String(contentsOf: log, encoding: .utf8)) ?? text

        XCTAssertEqual(running.host, "d3d12", "the runtime must draw through D3DMetal")
        XCTAssertTrue(text.contains("selected host GPU backend"), "the runtime never named its backend")
        XCTAssertTrue(text.contains("frame presented"), "no frame was presented")
        XCTAssertTrue(text.contains("exiting with 0"), "the runtime did not report a clean exit")
        XCTAssertTrue(finished.summary.contains("GPU d3d12"), finished.summary)
        XCTAssertTrue(outcome.quitWritten)
        XCTAssertTrue(outcome.exited, "Wine did not exit after the quit file")
        XCTAssertFalse(outcome.forced, "the runtime had to be killed instead of quitting")
    }
}
