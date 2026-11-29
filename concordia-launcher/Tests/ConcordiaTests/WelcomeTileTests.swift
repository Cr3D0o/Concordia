@testable import Concordia
import ConcordiaCore
import XCTest

/// The Welcome tile at the start of the games row: selected at a normal launch, left for the
/// games with Right or Select, and returned to with Left from the first one.
@MainActor
final class WelcomeTileTests: XCTestCase {
    private func model() throws -> AppModel {
        let model = try LauncherFixture.model()
        model.hasWelcomeTile = true
        model.welcomeSelected = true
        return model
    }

    func testNoGameIsPreviewedWhileWelcomeIsSelected() throws {
        let model = try model()
        XCTAssertTrue(model.welcomeShowing)
        XCTAssertNil(model.homePreviewGame, "the welcome text stands where a game's details would")
    }

    func testRightAndSelectGoToTheFirstGameWithoutStartingIt() throws {
        for command in [Command.right, .select] {
            let model = try model()
            XCTAssertTrue(model.handle(command))
            XCTAssertFalse(model.welcomeShowing)
            XCTAssertEqual(model.selected, 0)
            XCTAssertNotNil(model.homePreviewGame)
            XCTAssertNil(model.starting)
        }
    }

    func testLeftFromTheFirstGameReturnsToWelcome() throws {
        let model = try model()
        XCTAssertTrue(model.handle(.right))
        XCTAssertTrue(model.handle(.right))
        XCTAssertEqual(model.selected, 1)
        XCTAssertTrue(model.handle(.left))
        XCTAssertFalse(model.welcomeShowing)
        XCTAssertTrue(model.handle(.left))
        XCTAssertTrue(model.welcomeShowing)
    }

    func testOptionsAndDownDoNothingOnWelcome() throws {
        let model = try model()
        for command in [Command.options, .down, .left, .back] {
            XCTAssertTrue(model.handle(command))
            XCTAssertTrue(model.welcomeShowing)
            XCTAssertNil(model.overlay)
        }
    }

    func testALauncherWithoutTheTileHasNoWelcome() throws {
        let model = try LauncherFixture.model()
        XCTAssertFalse(model.welcomeShowing)
        XCTAssertNotNil(model.homePreviewGame)
    }
}
