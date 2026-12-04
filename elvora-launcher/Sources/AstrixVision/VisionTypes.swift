import CoreMedia
import CoreVideo
import Foundation
import Metal

/// The two bounded capture/pipeline presets. They are deliberately small enough for an 8 GB
/// Apple Silicon Mac: the source is never captured or buffered at 4K.
public enum VisionQuality: String, CaseIterable, Sendable {
    case performance
    case balanced

    public var title: String {
        switch self {
        case .performance: return "Performance · 720p"
        case .balanced: return "Balanced · 1080p"
        }
    }

    public var maxWidth: Int {
        switch self {
        case .performance: return 1280
        case .balanced: return 1920
        }
    }

    public var maxHeight: Int {
        switch self {
        case .performance: return 720
        case .balanced: return 1080
        }
    }

    /// Optical flow runs at this fraction of the source size. A 4x reduction keeps the block
    /// search bounded while the interpolation still samples the full-resolution source.
    public var flowDivisor: Int { 4 }
}

public enum VisionState: Equatable, Sendable {
    case off
    case starting
    case running
    case failed(String)
    case noSource(String)

    public var text: String {
        switch self {
        case .off: return "Off"
        case .starting: return "Starting capture…"
        case .running: return "Running"
        case .failed(let reason): return "Blocked: \(reason)"
        case .noSource(let reason): return "No source: \(reason)"
        }
    }
}

public struct VisionSettings: Equatable, Sendable {
    public var enabled: Bool
    public var quality: VisionQuality
    /// When false, capture still runs and real source frames are presented; only the
    /// intermediate synthesis is skipped. This is the A/B control, not the capture switch.
    public var generationEnabled: Bool

    public init(enabled: Bool = false, quality: VisionQuality = .performance,
                generationEnabled: Bool = true) {
        self.enabled = enabled
        self.quality = quality
        self.generationEnabled = generationEnabled
    }
}

/// Every number here is measured. Source and generated counts are separate: a generated frame
/// is never counted as a source frame, and a displayed source frame is never counted as
/// generated.
public struct VisionMetrics: Equatable, Sendable {
    public var state: VisionState = .off
    public var sourceName = ""
    public var sourceFPS: Double = 0
    public var generatedFPS: Double = 0
    public var displayFPS: Double = 0
    public var latencyMS: Double = 0
    public var gpuMS: Double = 0
    public var cpuPercent: Double = 0
    public var memoryMB: Double = 0
    public var droppedFrames: UInt64 = 0
    public var duplicateFrames: UInt64 = 0
    public var sourceFrames: UInt64 = 0
    public var generatedFrames: UInt64 = 0
    public var presentedFrames: UInt64 = 0
    public var sceneCuts: UInt64 = 0

    public init() {}
}

/// One captured source frame. The pixel buffer is retained until the pipeline has copied it to
/// a Metal texture; no CPU RGB conversion is performed.
public struct VisionFrame: @unchecked Sendable {
    public let pixelBuffer: CVPixelBuffer
    public let timestamp: CMTime
    public let sequence: UInt64
    public let sceneCut: Bool
    /// True when a bounded luma sample says the picture is unchanged. A duplicate is not a
    /// source interval, and the pipeline must not generate an intermediate frame from it.
    public let isDuplicate: Bool

    public init(pixelBuffer: CVPixelBuffer, timestamp: CMTime, sequence: UInt64, sceneCut: Bool,
                isDuplicate: Bool = false) {
        self.pixelBuffer = pixelBuffer
        self.timestamp = timestamp
        self.sequence = sequence
        self.sceneCut = sceneCut
        self.isDuplicate = isDuplicate
    }
}

/// A texture ready for the Metal presenter. `release` returns its pool slot to the pipeline.
public struct VisionPresentedFrame: @unchecked Sendable {
    public let texture: MTLTexture
    public let timestamp: CMTime
    public let generated: Bool
    public let sourceSequence: UInt64
    public let release: @Sendable () -> Void

    public init(texture: MTLTexture, timestamp: CMTime, generated: Bool, sourceSequence: UInt64,
                release: @escaping @Sendable () -> Void) {
        self.texture = texture
        self.timestamp = timestamp
        self.generated = generated
        self.sourceSequence = sourceSequence
        self.release = release
    }
}

public protocol VisionFrameSource: AnyObject {
    var sourceDescription: String { get }
    func start() async throws
    func stop()
}

/// A source must provide complete, timestamped frames. It must not fabricate frames when the
/// game window is absent or capture permission is denied.
public enum VisionSourceError: LocalizedError, Equatable, Sendable {
    case permissionDenied
    case noWindow
    case metalUnavailable
    case capture(String)

    public var errorDescription: String? {
        switch self {
        case .permissionDenied: return "Screen Recording permission is required."
        case .noWindow: return "No capturable game window was found."
        case .metalUnavailable: return "Metal is unavailable on this Mac."
        case .capture(let reason): return reason
        }
    }
}
