import AppKit
import CoreGraphics
import CoreMedia
import CoreVideo
import ElvoraCore
import Foundation
import ScreenCaptureKit

/// A live ScreenCaptureKit source for ASTRIX Vision. It captures the largest on-screen window
/// belonging to a recognised game/runtime, never an arbitrary application, with a bounded
/// output size and a three-deep queue.
///
/// This type never creates a synthetic frame. If permission or a real window is missing, it
/// reports a failure and leaves the pipeline empty.
public final class VisionCapture: NSObject, VisionFrameSource, SCStreamOutput, SCStreamDelegate,
    @unchecked Sendable {
    public private(set) var sourceDescription = "No source"
    /// The captured game area and its display, in ScreenCaptureKit's global top-left points.
    /// The preview uses these to sit exactly over the real game window.
    public private(set) var sourceArea: CGRect?
    public private(set) var sourceDisplayFrame: CGRect?
    public private(set) var sourceDisplayID: CGDirectDisplayID?

    /// Set these before calling `start()`. They are read once when the stream is created, so a
    /// later change cannot race the capture queue.
    public var onFrame: (@Sendable (VisionFrame) -> Void)?
    public var onState: (@Sendable (VisionState, String) -> Void)?

    private let quality: VisionQuality
    private let queue = DispatchQueue(label: "org.elvora.astrix-vision.capture", qos: .userInitiated)
    private var stream: SCStream?
    private var output: Output?
    private var running = false
    private var stateHandler: (@Sendable (VisionState, String) -> Void)?

    public init(quality: VisionQuality) {
        self.quality = quality
        super.init()
    }

    public func start() async throws {
        guard !running else { return }

        let state = onState
        stateHandler = state
        state?(.starting, "Checking Screen Recording permission…")

        // Asking only when the permission is absent avoids a prompt on every toggle.
        let permitted = CGPreflightScreenCaptureAccess() || CGRequestScreenCaptureAccess()
        guard permitted else {
            let error = VisionSourceError.permissionDenied
            state?(.failed(error.localizedDescription), "")
            throw error
        }

        let content: SCShareableContent
        do {
            content = try await SCShareableContent.excludingDesktopWindows(false, onScreenWindowsOnly: true)
        } catch {
            let wrapped = VisionSourceError.capture(error.localizedDescription)
            state?(.failed(wrapped.localizedDescription), "")
            throw wrapped
        }

        guard let window = Self.pickWindow(in: content),
              let app = window.owningApplication else {
            let error = VisionSourceError.noWindow
            state?(.noSource(error.localizedDescription), "")
            throw error
        }
        guard let display = content.displays.first(where: { $0.frame.intersects(window.frame) }) ?? content.displays.first else {
            let error = VisionSourceError.noWindow
            state?(.noSource(error.localizedDescription), "")
            throw error
        }

        // Capture the game's application through the display filter, not a window-only filter:
        // window-only capture can be throttled when the Metal preview covers the game. The
        // sourceRect crops the game area and the filter excludes this process's preview.
        let area = GameWindowArea.capture(window: window.frame, display: display.frame, titleBar: Self.titleBar)
        let filter = SCContentFilter(display: display, including: [app], exceptingWindows: [])
        let size = GameWindowArea.outputSize(
            area: area.size,
            scale: CGFloat(filter.pointPixelScale),
            maxWidth: quality.maxWidth,
            maxHeight: quality.maxHeight
        )

        let configuration = SCStreamConfiguration()
        configuration.sourceRect = area
        configuration.width = size.width
        configuration.height = size.height
        configuration.minimumFrameInterval = CMTime(value: 1, timescale: 60)
        configuration.pixelFormat = kCVPixelFormatType_32BGRA
        configuration.colorSpaceName = CGColorSpace.sRGB
        configuration.queueDepth = 3
        configuration.showsCursor = false
        configuration.capturesAudio = false

        let output = Output(onFrame: onFrame, onState: state)
        let stream = SCStream(filter: filter, configuration: configuration, delegate: self)
        do {
            try stream.addStreamOutput(output, type: .screen, sampleHandlerQueue: queue)
            try await stream.startCapture()
        } catch {
            let wrapped = VisionSourceError.capture(error.localizedDescription)
            state?(.failed(wrapped.localizedDescription), "")
            throw wrapped
        }

        self.stream = stream
        self.output = output
        sourceArea = CGRect(x: display.frame.minX + area.minX,
                            y: display.frame.minY + area.minY,
                            width: area.width, height: area.height)
        sourceDisplayFrame = display.frame
        sourceDisplayID = display.displayID
        let owner = window.owningApplication?.applicationName ?? "unknown process"
        let title = window.title?.trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
        sourceDescription = title.isEmpty ? owner : "\(owner) — \(title)"
        running = true
        state?(.running, "\(sourceDescription) · \(size.width)×\(size.height) source")
    }

    public func stop() {
        let stream = self.stream
        self.stream = nil
        output?.cancel()
        self.output = nil
        running = false
        sourceDescription = "No source"
        sourceArea = nil
        sourceDisplayFrame = nil
        sourceDisplayID = nil
        // Drop the callbacks before the asynchronous stopCapture. A late sample or failure from
        // this stream must not reach a new run.
        stateHandler = nil
        onFrame = nil
        onState = nil
        guard let stream else { return }
        Task {
            try? await stream.stopCapture()
        }
    }

    deinit {
        // `deinit` cannot await; hand the stream to a detached cleanup task.
        if let stream { Task { try? await stream.stopCapture() } }
    }

    /// A titled window's title bar height in points, as the existing clip recorder computes it.
    private static var titleBar: CGFloat {
        NSWindow.frameRect(forContentRect: NSRect(x: 0, y: 0, width: 100, height: 100), styleMask: [.titled]).height - 100
    }

    /// The biggest normal window on screen, excluding this process. A title clearly belonging to
    /// the game or its runtime wins over a larger unrelated window.
    private static func pickWindow(in content: SCShareableContent) -> SCWindow? {
        let current = ProcessInfo.processInfo.processIdentifier
        let windows = content.windows.filter { window in
            guard window.isOnScreen, window.windowLayer == 0,
                  window.frame.width >= 480, window.frame.height >= 270,
                  window.owningApplication?.processID != current else { return false }
            return !(window.title?.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty ?? true)
        }
        guard !windows.isEmpty else { return nil }

        // Capturing the largest window regardless of what it is would let a browser or this
        // editor silently masquerade as a game feed. Only a recognised game/runtime window is a
        // valid ASTRIX source; with none, the honest result is “no source”.
        let preferredWords = ["gta", "grand theft", "victory", "scarlett", "wine", "americas"]
        let preferred = windows.filter { window in
            let title = (window.title ?? "").lowercased()
            let owner = (window.owningApplication?.applicationName ?? "").lowercased()
            return preferredWords.contains { title.contains($0) || owner.contains($0) }
        }
        return preferred.max { lhs, rhs in
            lhs.frame.width * lhs.frame.height < rhs.frame.width * rhs.frame.height
        }
    }

    // MARK: - SCStreamDelegate

    public func stream(_ stream: SCStream, didStopWithError error: Error) {
        guard self.stream === stream else { return }
        self.stream = nil
        output?.cancel()
        output = nil
        running = false
        sourceDescription = "No source"
        sourceArea = nil
        sourceDisplayFrame = nil
        sourceDisplayID = nil
        let handler = stateHandler
        stateHandler = nil
        handler?(.failed(error.localizedDescription), "")
    }

    /// A bounded 32×18 luma comparison. Internal rather than private so the transition
    /// thresholds can be checked without a display or ScreenCaptureKit permission.
    static func sceneFlags(previous: [Float], current: [Float]) -> (cut: Bool, duplicate: Bool) {
        guard previous.count == current.count, !previous.isEmpty else { return (false, false) }
        var total: Float = 0
        var changed = 0
        for (old, new) in zip(previous, current) {
            let difference = abs(old - new)
            total += difference
            if difference > 0.18 { changed += 1 }
        }
        let mean = total / Float(previous.count)
        let fraction = Float(changed) / Float(previous.count)
        // The 32×18 grid changes on fewer than half its cells across a slow UI transition even
        // when large text and buttons move: the Account Picker → Legal Notices cut measured mean
        // 0.175 and fraction 0.39. That is a real cut, not motion, and warping across it produced
        // a ghosted generated frame. Treat it as one and pass the real current frame through.
        // Fast camera pans also fail this check; that is deliberate, because a wrong warp is
        // worse than one fewer generated frame.
        let cut = mean > 0.20 || (mean > 0.12 && fraction > 0.35)
        // A ScreenCaptureKit stream can repeat the same composited picture. Those are not source
        // intervals; the pipeline must not call a duplicate an intermediate frame.
        let duplicate = mean < 0.0008
        return (cut, duplicate)
    }

    // MARK: - Frames

    /// Receives complete screen frames on the capture queue, keeps their PTS and sequence, and
    /// flags a genuine scene cut from a 32×18 luma sample.
    private final class Output: NSObject, SCStreamOutput, @unchecked Sendable {
        private let onFrame: (@Sendable (VisionFrame) -> Void)?
        private let onState: (@Sendable (VisionState, String) -> Void)?
        private var sequence: UInt64 = 0
        private var previousLuma: [Float]?
        private let activeLock = NSLock()
        private var active = true

        init(onFrame: (@Sendable (VisionFrame) -> Void)?,
             onState: (@Sendable (VisionState, String) -> Void)?) {
            self.onFrame = onFrame
            self.onState = onState
        }

        func cancel() {
            activeLock.lock()
            active = false
            activeLock.unlock()
        }

        func stream(_ stream: SCStream, didOutputSampleBuffer sample: CMSampleBuffer,
                    of type: SCStreamOutputType) {
            activeLock.lock()
            let stillActive = active
            activeLock.unlock()
            guard stillActive, type == .screen, sample.isValid else { return }
            guard let attachments = CMSampleBufferGetSampleAttachmentsArray(sample, createIfNecessary: false) as? [[SCStreamFrameInfo: Any]],
                  let raw = attachments.first?[.status] as? Int,
                  SCFrameStatus(rawValue: raw) == .complete,
                  let pixels = CMSampleBufferGetImageBuffer(sample) else { return }

            let luma = Self.lumaSample(of: pixels)
            let flags = previousLuma.map { VisionCapture.sceneFlags(previous: $0, current: luma) } ?? (cut: false, duplicate: false)
            if !luma.isEmpty { previousLuma = luma }

            let frame = VisionFrame(
                pixelBuffer: pixels,
                timestamp: CMSampleBufferGetPresentationTimeStamp(sample),
                sequence: sequence,
                sceneCut: flags.cut,
                isDuplicate: flags.duplicate
            )
            sequence &+= 1
            onFrame?(frame)
        }

        /// 32×18 samples of BT.709 luma from a BGRA buffer. This is a bounded heuristic for a
        /// scene cut, not a motion estimate and never a substitute for a frame.
        private static func lumaSample(of pixels: CVPixelBuffer) -> [Float] {
            guard CVPixelBufferGetPixelFormatType(pixels) == kCVPixelFormatType_32BGRA else { return [] }
            guard CVPixelBufferLockBaseAddress(pixels, .readOnly) == kCVReturnSuccess,
                  let base = CVPixelBufferGetBaseAddress(pixels) else { return [] }
            defer { CVPixelBufferUnlockBaseAddress(pixels, .readOnly) }

            let width = CVPixelBufferGetWidth(pixels)
            let height = CVPixelBufferGetHeight(pixels)
            let bytesPerRow = CVPixelBufferGetBytesPerRow(pixels)
            guard width > 0, height > 0, bytesPerRow >= width * 4 else { return [] }
            let columns = 32
            let rows = 18
            var result = [Float](repeating: 0, count: columns * rows)
            let bytes = base.assumingMemoryBound(to: UInt8.self)
            for row in 0..<rows {
                let y = min(height - 1, (row * height + height / (rows * 2)) / rows)
                let line = bytes.advanced(by: y * bytesPerRow)
                for column in 0..<columns {
                    let x = min(width - 1, (column * width + width / (columns * 2)) / columns)
                    let pixel = line.advanced(by: x * 4)
                    let b = Float(pixel[0]) / 255
                    let g = Float(pixel[1]) / 255
                    let r = Float(pixel[2]) / 255
                    result[row * columns + column] = 0.0722 * b + 0.7152 * g + 0.2126 * r
                }
            }
            return result
        }

    }
}
