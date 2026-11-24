import XCTest
@testable import ConcordiaCore

final class DeepLinkTests: XCTestCase {
    func link(_ text: String) -> DeepLink? { URL(string: text).flatMap(DeepLink.init) }

    func testAGameLinkSelectsItAndAPlayLinkPlaysIt() {
        XCTAssertEqual(link("concordia://game/PPSA15065"), .game("PPSA15065"))
        XCTAssertEqual(link("concordia://play/PPSA12544"), .play("PPSA12544"))
        XCTAssertEqual(link("CONCORDIA://GAME/ppsa15065/"), .game("PPSA15065"), "case and a trailing slash do not matter")
    }

    func testTheLibraryAndSettingsOpen() {
        XCTAssertEqual(link("concordia://library"), .library)
        XCTAssertEqual(link("concordia://settings"), .settings)
    }

    func testOtherLinksAreNotOurs() {
        XCTAssertNil(link("https://example.com/game/PPSA15065"))
        XCTAssertNil(link("concordia://game/"))
        XCTAssertNil(link("concordia://game/../../etc"))
        XCTAssertNil(link("concordia://delete/PPSA15065"))
    }

    func testALinkIsWrittenTheWayItIsRead() {
        XCTAssertEqual(DeepLink.game("PPSA15065").url.absoluteString, "concordia://game/PPSA15065")
        XCTAssertEqual(DeepLink(url: DeepLink.play("CUSA00001").url), .play("CUSA00001"))
    }
}
