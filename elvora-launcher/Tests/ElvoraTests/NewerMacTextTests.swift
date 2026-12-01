@testable import Elvora
import ElvoraCore
import XCTest

/// An engine built for a newer macOS than this Mac's says so before it unlocks or starts a game,
/// in English.
final class NewerMacTextTests: XCTestCase {
    override func setUp() {
        T.texts = T.load([T.sourceFolder])
    }

    func testTheEngineAndTheGameNameBothVersions() {
        XCTAssertEqual(AppModel.newerMacText(SystemMinimum.Version(26, 0), running: SystemMinimum.Version(15, 7, 1)),
                       "This engine needs macOS 26.0 or newer and this Mac has macOS 15.7.1. Choose another engine in Settings › Engine or update macOS.")
        XCTAssertEqual(AppModel.gameNewerMacText("Astro Bot", SystemMinimum.Version(26, 0), running: SystemMinimum.Version(14, 6)),
                       "Astro Bot was unlocked with an engine that needs macOS 26.0 or newer and this Mac has macOS 14.6. Choose another engine for it in Settings › Engine and unlock it again.")
        XCTAssertTrue(AppModel.gameNewerMacText("Astro Bot", SystemMinimum.Version(26, 0), running: SystemMinimum.Version(14, 6)).hasPrefix("Astro Bot was unlocked with an engine that needs macOS 26.0"))
    }
}
