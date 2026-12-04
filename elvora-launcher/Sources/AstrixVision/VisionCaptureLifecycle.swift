import Foundation
import ScreenCaptureKit

/// The narrow stream surface the lifecycle owns. `SCStream` conforms directly; tests use a
/// gated fake that suspends inside `startCapture()`.
protocol VisionCaptureStream: AnyObject {
    func startCapture() async throws
    func stopCapture() async throws
}

extension SCStream: VisionCaptureStream {}

/// Owns the ScreenCaptureKit stream independently of the controller's UI run ID.
///
/// The important ordering is deliberate: a stream is registered here *before*
/// `startCapture()` is awaited, so an immediate Off can always stop it. A stop invalidates the
/// generation; a start that resumes afterwards must stop its stream and return false rather than
/// publishing a running capture.
final class VisionCaptureLifecycle: @unchecked Sendable {
    private enum Phase {
        case idle
        case starting
        case running
    }

    private let lock = NSLock()
    private var generation: UInt64 = 0
    private var phase: Phase = .idle
    private var stream: (any VisionCaptureStream)?
    private var cancelOutput: (@Sendable () -> Void)?

    var isRunning: Bool {
        lock.lock()
        defer { lock.unlock() }
        return phase == .running
    }

    /// Claims a new run. Returns nil while a run is starting or already running, so two starts
    /// cannot create two streams.
    func begin() -> UInt64? {
        lock.lock()
        defer { lock.unlock() }
        guard phase == .idle else { return nil }
        generation &+= 1
        phase = .starting
        return generation
    }

    func isCurrent(_ token: UInt64) -> Bool {
        lock.lock()
        defer { lock.unlock() }
        return generation == token && phase != .idle
    }

    /// Registers the stream before the first await. A concurrent stop can now see and stop it.
    private func attach(_ stream: any VisionCaptureStream,
                        cancelOutput: @escaping @Sendable () -> Void,
                        token: UInt64) -> Bool {
        lock.lock()
        defer { lock.unlock() }
        guard generation == token, phase == .starting else { return false }
        self.stream = stream
        self.cancelOutput = cancelOutput
        return true
    }

    /// Starts a registered stream. Returns false when stop invalidated the run while
    /// `startCapture()` was suspended; in that case the stream is stopped again and never marked
    /// running. Errors are left for the caller to publish, but the caller must cancel the token.
    func start(_ stream: any VisionCaptureStream,
               token: UInt64,
               cancelOutput: @escaping @Sendable () -> Void) async throws -> Bool {
        guard attach(stream, cancelOutput: cancelOutput, token: token) else {
            cancelOutput()
            return false
        }

        try await stream.startCapture()

        guard markRunning(token) else {
            // stop() already detached the stream and started its own stop task. Stop again here
            // closes the window in which the start resumes before that task runs.
            try? await stream.stopCapture()
            return false
        }
        return true
    }

    private func markRunning(_ token: UInt64) -> Bool {
        lock.lock()
        defer { lock.unlock() }
        guard generation == token, phase == .starting else { return false }
        phase = .running
        return true
    }

    /// Runs a small state commit only if the run is still the current running one. This keeps a
    /// start that resumes after stop from overwriting the stopped state.
    func commitIfRunning(_ token: UInt64, _ body: () -> Void) -> Bool {
        lock.lock()
        defer { lock.unlock() }
        guard generation == token, phase == .running else { return false }
        body()
        return true
    }

    /// Invalidates a start or running capture. The stream is cancelled synchronously and its
    /// asynchronous stop is returned for the caller to retain or for a test to await.
    func stop() -> Task<Void, Never>? {
        lock.lock()
        let work = invalidateLocked()
        lock.unlock()
        return finish(work)
    }

    /// Invalidates only the run identified by `token`; a later start's stream is untouched.
    func cancel(_ token: UInt64) -> Task<Void, Never>? {
        lock.lock()
        guard generation == token else {
            lock.unlock()
            return nil
        }
        let work = invalidateLocked()
        lock.unlock()
        return finish(work)
    }

    /// Caller holds `lock`. Returns the detached stream and output cancel closure so teardown can
    /// run without holding the lifecycle lock across an await.
    private func invalidateLocked() -> (stream: (any VisionCaptureStream)?,
                                        cancel: (@Sendable () -> Void)?) {
        generation &+= 1
        phase = .idle
        let stream = self.stream
        let cancel = cancelOutput
        self.stream = nil
        cancelOutput = nil
        return (stream, cancel)
    }

    private func finish(_ work: (stream: (any VisionCaptureStream)?,
                                cancel: (@Sendable () -> Void)?)) -> Task<Void, Never>? {
        work.cancel?()
        guard let stream = work.stream else { return nil }
        return Task { try? await stream.stopCapture() }
    }

    /// A stream delegate callback is only authoritative while this exact stream is the running
    /// one. A late error from a stopped stream must not affect a new run.
    func isCurrentStream(_ stream: any VisionCaptureStream) -> Bool {
        lock.lock()
        defer { lock.unlock() }
        return phase == .running && self.stream === stream
    }
}
