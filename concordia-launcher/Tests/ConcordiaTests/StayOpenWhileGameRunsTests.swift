@testable import Concordia
import AppKit
import XCTest

/// Closing the launcher's last window quits it, except while a game is starting, playing or in
/// an emulator: hiding the launcher then must not end the game with it.
@MainActor
final class StayOpenWhileGameRunsTests: XCTestCase {
    func testTheLauncherStaysOpenWhileAGameRuns() {
        let delegate = AppDelegate()
        defer { AppModel.gameActive = nil }

        AppModel.gameActive = nil
        XCTAssertTrue(delegate.applicationShouldTerminateAfterLastWindowClosed(NSApplication.shared),
                      "nothing says a game runs: the last window closing quits")

        AppModel.gameActive = { false }
        XCTAssertTrue(delegate.applicationShouldTerminateAfterLastWindowClosed(NSApplication.shared))

        AppModel.gameActive = { true }
        XCTAssertFalse(delegate.applicationShouldTerminateAfterLastWindowClosed(NSApplication.shared),
                       "a game runs: the launcher stays open")
    }
}
