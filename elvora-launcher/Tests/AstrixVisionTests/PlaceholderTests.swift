import XCTest
@testable import AstrixVision

final class AstrixVisionPlaceholderTests: XCTestCase {
    func testQualityBounds() {
        XCTAssertEqual(VisionQuality.performance.maxWidth, 1280)
        XCTAssertEqual(VisionQuality.balanced.maxHeight, 1080)
    }
}
