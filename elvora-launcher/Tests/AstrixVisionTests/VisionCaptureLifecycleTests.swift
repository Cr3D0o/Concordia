import CoreGraphics
import XCTest
@testable import AstrixVision

final class VisionCaptureLifecycleTests: XCTestCase {
    /// The exact failure this regression covers: Off arrives while ScreenCaptureKit is suspended
    /// inside startCapture(). The stream must already be registered, stopped, and never marked
    /// running when the start resumes.
    func testImmediateOffDuringStartStopsTheStreamAndNeverRuns() async throws {
        let lifecycle = VisionCaptureLifecycle()
        let stream = GatedCaptureStream()
        let token = try XCTUnwrap(lifecycle.begin())

        let start = Task {
            try await lifecycle.start(stream, token: token, cancelOutput: {})
        }
        await fulfillment(of: [stream.entered], timeout: 2)

        let stop = try XCTUnwrap(lifecycle.stop(), "the registered stream must be stoppable")
        await stop.value
        await fulfillment(of: [stream.stopped], timeout: 2)
        XCTAssertTrue(stream.stoppedWhileStarting,
                      "stopCapture must run while startCapture is still suspended")
        XCTAssertEqual(stream.stopCount, 1)

        // Let the suspended start resume. It must observe the invalidated token, stop the stream
        // again if needed, and return false without becoming the running stream.
        stream.release()
        let didStart = try await start.value
        XCTAssertFalse(didStart)
        XCTAssertFalse(lifecycle.isRunning)
        XCTAssertGreaterThanOrEqual(stream.stopCount, 1)
    }

    /// Production-level regression: the public capture object uses the same prepared-start path
    /// as the app, and its real Output must be cancelled while the stream start is suspended.
    func testCaptureStopDuringStartCancelsOutputAndNeverPublishesRunning() async throws {
        let capture = VisionCapture(quality: .performance)
        let seen = LockedStates()
        capture.onState = { state, _ in seen.append(state) }
        let output = VisionCapture.Output(onFrame: { _ in }, onState: { _, _ in })
        let stream = GatedCaptureStream()
        let token = try XCTUnwrap(capture.lifecycle.begin())

        let start = Task {
            try await capture.startPrepared(
                token: token, stream: stream, output: output, description: "GTA VI test window",
                area: CGRect(x: 0, y: 0, width: 1280, height: 720),
                displayFrame: CGRect(x: 0, y: 0, width: 1280, height: 720),
                displayID: 1, size: CGSize(width: 1280, height: 720)
            )
        }
        await fulfillment(of: [stream.entered], timeout: 2)

        capture.stop()
        await fulfillment(of: [stream.stopped], timeout: 2)
        XCTAssertTrue(stream.stoppedWhileStarting)

        stream.release()
        let didStart = try await start.value
        XCTAssertFalse(didStart)
        XCTAssertFalse(capture.lifecycle.isRunning)
        XCTAssertFalse(output.isActive, "the real Output must be cancelled by immediate Off")
        XCTAssertFalse(seen.contains(.running), "a stopped start must not publish running")
        XCTAssertEqual(capture.sourceDescription, "No source")
    }

    /// A failed startCapture must release the registered stream and its output, and must not be
    /// mistaken for a running capture.
    func testStartFailureReleasesStreamAndOutput() async throws {
        let capture = VisionCapture(quality: .performance)
        let seen = LockedStates()
        capture.onState = { state, _ in seen.append(state) }
        let output = VisionCapture.Output(onFrame: { _ in }, onState: { _, _ in })
        let stream = GatedCaptureStream(startError: NSError(
            domain: "test", code: 1,
            userInfo: [NSLocalizedDescriptionKey: "test start failed"]))
        let token = try XCTUnwrap(capture.lifecycle.begin())

        let start = Task {
            try await capture.startPrepared(
                token: token, stream: stream, output: output, description: "GTA VI test window",
                area: .zero, displayFrame: .zero, displayID: 1, size: CGSize(width: 640, height: 360)
            )
        }

        await fulfillment(of: [stream.stopped], timeout: 2)
        do {
            _ = try await start.value
            XCTFail("a failed startCapture must throw")
        } catch {
            XCTAssertEqual((error as? VisionSourceError)?.localizedDescription, "test start failed")
        }
        XCTAssertFalse(capture.lifecycle.isRunning)
        XCTAssertFalse(output.isActive)
        XCTAssertEqual(capture.sourceDescription, "No source")
        XCTAssertFalse(seen.contains(.running))
    }

    /// An Off before the stream is attached must invalidate the start; no stream may begin later.
    func testOffBeforeAttachPreventsAnyStreamStart() async throws {
        let lifecycle = VisionCaptureLifecycle()
        let token = try XCTUnwrap(lifecycle.begin())
        XCTAssertNil(lifecycle.stop(), "there is no stream to stop yet")

        let stream = GatedCaptureStream()
        let didStart = try await lifecycle.start(stream, token: token, cancelOutput: {})

        XCTAssertFalse(didStart)
        XCTAssertEqual(stream.stopCount, 0, "an unattached stream must not be started")
        XCTAssertFalse(lifecycle.isRunning)
        XCTAssertNotNil(lifecycle.begin(), "a later start must be allowed after the stop")
    }
}

private final class LockedStates: @unchecked Sendable {
    private let lock = NSLock()
    private var values: [VisionState] = []

    func append(_ state: VisionState) {
        lock.lock()
        values.append(state)
        lock.unlock()
    }

    func contains(_ state: VisionState) -> Bool {
        lock.lock()
        defer { lock.unlock() }
        return values.contains(state)
    }
}

/// A stream that models the only interesting part of ScreenCaptureKit for this test: startCapture
/// suspends until the test releases it. stopCapture records that it ran before that release.
private final class GatedCaptureStream: VisionCaptureStream, @unchecked Sendable {
    let entered = XCTestExpectation(description: "startCapture entered")
    let stopped = XCTestExpectation(description: "stopCapture called")

    private let startError: Error?
    private let lock = NSLock()
    private var continuation: CheckedContinuation<Void, Error>?
    private var released = false
    private var fulfilledStop = false
    private(set) var stopCount = 0
    private(set) var stoppedWhileStarting = false

    init(startError: Error? = nil) {
        self.startError = startError
    }

    func startCapture() async throws {
        if let startError { throw startError }
        try await withCheckedThrowingContinuation { continuation in
            lock.lock()
            self.continuation = continuation
            lock.unlock()
            entered.fulfill()
        }
    }

    func stopCapture() async throws {
        lock.lock()
        stopCount += 1
        if !released { stoppedWhileStarting = true }
        let shouldFulfill = !fulfilledStop
        fulfilledStop = true
        lock.unlock()
        if shouldFulfill { stopped.fulfill() }
    }

    func release() {
        lock.lock()
        released = true
        let continuation = self.continuation
        self.continuation = nil
        lock.unlock()
        continuation?.resume()
    }
}
