import XCTest
@testable import ElvoraCore

final class DeepLinkTests: XCTestCase {
    func link(_ text: String) -> DeepLink? { URL(string: text).flatMap(DeepLink.init) }

    func testAGameLinkSelectsItAndAPlayLinkPlaysIt() {
        XCTAssertEqual(link("elvora://game/PPSA15065"), .game("PPSA15065"))
        XCTAssertEqual(link("elvora://play/PPSA12544"), .play("PPSA12544"))
        XCTAssertEqual(link("ELVORA://GAME/ppsa15065/"), .game("PPSA15065"), "case and a trailing slash do not matter")
    }

    func testTheLibraryAndSettingsOpen() {
        XCTAssertEqual(link("elvora://library"), .library)
        XCTAssertEqual(link("elvora://settings"), .settings)
    }

    func testOtherLinksAreNotOurs() {
        XCTAssertNil(link("https://example.com/game/PPSA15065"))
        XCTAssertNil(link("elvora://game/"))
        XCTAssertNil(link("elvora://game/../../etc"))
        XCTAssertNil(link("elvora://delete/PPSA15065"))
    }

    func testALinkIsWrittenTheWayItIsRead() {
        XCTAssertEqual(DeepLink.game("PPSA15065").url.absoluteString, "elvora://game/PPSA15065")
        XCTAssertEqual(DeepLink(url: DeepLink.play("CUSA00001").url), .play("CUSA00001"))
    }
}
