import AppKit
import Combine
import CoreMedia
import Darwin
import Foundation
import Metal
import QuartzCore

/// Owns the independent ASTRIX Vision stack. It never talks to ARCANE's guest CPU, and it never
/// manufactures a frame: when capture has no real window, the state is empty and the preview
/// stays empty.
@MainActor
public final class AstrixVisionController: ObservableObject {
    @Published public private(set) var settings = VisionSettings()
    @Published public private(set) var metrics = VisionMetrics()
    @Published public private(set) var state: VisionState = .off

    private let device: MTLDevice?
    private var source: VisionCapture?
    private var pipeline: VisionMetalPipeline?
    private var preview: VisionPreviewWindow?
    private var timer: Timer?
    private var stopping = false
    private var starting = false
    /// Invalidates callbacks from a previous source/pipeline after stop or failure.
    private var runID: UInt64 = 0

    private var lastSample = VisionPipelineSample()
    private var lastSampleAt = CACurrentMediaTime()
    private var lastCPU = AstrixVisionController.cpuSeconds()
    private var lastSourceFrames: UInt64 = 0
    private var lastGeneratedFrames: UInt64 = 0
    private var lastPresentedFrames: UInt64 = 0
    private var lastDroppedFrames: UInt64 = 0

    public init() {
        device = MTLCreateSystemDefaultDevice()
        if device == nil {
            metrics.state = .failed(VisionSourceError.metalUnavailable.localizedDescription)
            state = metrics.state
        }
    }

    deinit {
        timer?.invalidate()
    }

    /// Turns the capture on. If a previous run was stopped, the source and preview are rebuilt so
    /// no stale window or texture survives a display change.
    public func setEnabled(_ enabled: Bool) {
        settings.enabled = enabled
        if enabled {
            start()
        } else {
            stop()
        }
    }

    /// A/B control that leaves capture and presentation running.
    public func setGenerationEnabled(_ enabled: Bool) {
        settings.generationEnabled = enabled
        pipeline?.setGenerationEnabled(enabled)
    }

    public func setQuality(_ quality: VisionQuality) {
        guard settings.quality != quality else { return }
        let wasEnabled = settings.enabled
        settings.quality = quality
        if wasEnabled {
            stop()
            settings.enabled = true
            start()
        }
    }

    public func start() {
        guard !starting, !stopping else { return }
        guard source == nil, pipeline == nil else {
            preview?.show()
            return
        }
        guard let device else {
            publish(.failed(VisionSourceError.metalUnavailable.localizedDescription))
            settings.enabled = false
            return
        }
        guard let pipeline = VisionMetalPipeline(device: device) else {
            publish(.failed("the Metal compute pipeline could not be created"))
            settings.enabled = false
            return
        }

        starting = true
        runID &+= 1
        let run = runID
        settings.enabled = true
        let preview = VisionPreviewWindow(title: "ASTRIX Vision — \(settings.quality.title)") { [weak self] in
            self?.stop()
        }
        self.preview = preview
        self.pipeline = pipeline
        pipeline.setGenerationEnabled(settings.generationEnabled)
        pipeline.onState = { [weak self, run] state, detail in
            Task { @MainActor [weak self] in
                guard let self, self.runID == run else { return }
                if case .failed = state {
                    self.handleFailure(detail.isEmpty ? state.text : detail)
                } else {
                    self.publish(state, detail: detail)
                }
            }
        }
        pipeline.onPresent = { [weak self, run] frame in
            Task { @MainActor [weak self] in
                guard let self, self.runID == run, let preview = self.preview else {
                    frame.release()
                    return
                }
                preview.enqueue(frame)
            }
        }

        let source = VisionCapture(quality: settings.quality)
        self.source = source
        source.onFrame = { [weak pipeline] frame in
            pipeline?.process(frame)
        }
        source.onState = { [weak self, run] state, detail in
            Task { @MainActor [weak self] in
                guard let self, self.runID == run else { return }
                // A capture being torn down emits its own `.off` asynchronously. The controller
                // publishes `.off` itself; letting this late callback through could overwrite a
                // real failure that was just reported.
                guard state != .off else { return }
                if case .failed = state {
                    self.handleFailure(detail.isEmpty ? state.text : detail)
                } else {
                    self.publish(state, detail: detail)
                }
            }
        }

        preview.show()
        resetWindow()
        if !startTimer() {
            // A run loop-less test or command-line host cannot observe metrics; the pipeline can
            // still work, but this controller is app-only.
            NSLog("ASTRIX Vision: metrics timer could not be scheduled")
        }

        Task { [weak self, weak source] in
            do {
                try await source?.start()
                await MainActor.run { [weak self] in
                    guard let self, self.runID == run else { return }
                    self.starting = false
                    if let area = source?.sourceArea, let display = source?.sourceDisplayFrame {
                        self.preview?.overlayGameWindow(area: area, displayFrame: display,
                                                       displayID: source?.sourceDisplayID)
                    }
                    self.refreshMetrics()
                }
            } catch {
                await MainActor.run { [weak self] in
                    guard let self, self.runID == run else { return }
                    self.starting = false
                    self.handleFailure(error.localizedDescription)
                }
            }
        }
    }

    public func stop() {
        guard !stopping else { return }
        stopping = true
        starting = false
        releaseResources()
        settings.enabled = false
        publish(.off)
        stopping = false
    }

    /// Releases every object a start created. A failed start must call this too; otherwise
    /// `source`/`pipeline` stay non-nil and the next Start only re-shows a dead preview.
    private func releaseResources() {
        runID &+= 1
        timer?.invalidate()
        timer = nil
        source?.stop()
        source = nil
        pipeline?.onPresent = nil
        pipeline?.onState = nil
        pipeline?.stop()
        pipeline = nil
        let preview = self.preview
        self.preview = nil
        preview?.close()
    }

    private func handleFailure(_ reason: String) {
        releaseResources()
        settings.enabled = false
        publish(.failed(reason))
    }

    /// Starts capture if it was off, then brings the existing Metal preview forward.
    public func openPreview() {
        if source == nil {
            start()
        } else {
            preview?.show()
        }
    }

    public func closePreview() {
        stop()
    }

    private func resetWindow() {
        lastSample = VisionPipelineSample()
        lastSampleAt = CACurrentMediaTime()
        lastCPU = AstrixVisionController.cpuSeconds()
        lastSourceFrames = 0
        lastGeneratedFrames = 0
        lastPresentedFrames = 0
        lastDroppedFrames = 0
    }

    private func startTimer() -> Bool {
        timer?.invalidate()
        let timer = Timer(timeInterval: 1, repeats: true) { [weak self] _ in
            MainActor.assumeIsolated { self?.refreshMetrics() }
        }
        RunLoop.main.add(timer, forMode: .common)
        self.timer = timer
        return true
    }

    private func refreshMetrics() {
        guard let pipeline, let preview else { return }
        let now = CACurrentMediaTime()
        let elapsed = max(0.001, now - lastSampleAt)
        let sample = pipeline.sample()
        let sourceDelta = sample.sourceFrames >= lastSourceFrames ? sample.sourceFrames - lastSourceFrames : 0
        let generatedDelta = sample.generatedFrames >= lastGeneratedFrames ? sample.generatedFrames - lastGeneratedFrames : 0
        let presented = preview.displayedFrames
        let presentedDelta = presented >= lastPresentedFrames ? presented - lastPresentedFrames : 0
        let dropped = sample.droppedFrames + preview.droppedFrames
        let droppedDelta = dropped >= lastDroppedFrames ? dropped - lastDroppedFrames : 0

        let cpu = AstrixVisionController.cpuSeconds()
        let cpuDelta = max(0, cpu - lastCPU)

        metrics.sourceFPS = Double(sourceDelta) / elapsed
        metrics.generatedFPS = Double(generatedDelta) / elapsed
        metrics.displayFPS = Double(presentedDelta) / elapsed
        metrics.latencyMS = preview.latencyMS
        metrics.gpuMS = sample.gpuMS
        metrics.cpuPercent = min(100, cpuDelta / elapsed * 100)
        metrics.memoryMB = AstrixVisionController.residentMB()
        metrics.droppedFrames = dropped
        metrics.duplicateFrames = sample.duplicateFrames
        metrics.sourceFrames = sample.sourceFrames
        metrics.generatedFrames = sample.generatedFrames
        metrics.presentedFrames = presented
        metrics.sceneCuts = sample.sceneCuts
        metrics.sourceName = source?.sourceDescription ?? ""
        metrics.state = state

        if state == .running || state == .starting {
            preview.updateStatus(statusLine(sourceDelta: sourceDelta, generatedDelta: generatedDelta,
                                           presentedDelta: presentedDelta, droppedDelta: droppedDelta))
        }

        lastSample = sample
        lastSampleAt = now
        lastCPU = cpu
        lastSourceFrames = sample.sourceFrames
        lastGeneratedFrames = sample.generatedFrames
        lastPresentedFrames = presented
        lastDroppedFrames = dropped
    }

    private func statusLine(sourceDelta: UInt64, generatedDelta: UInt64,
                            presentedDelta: UInt64, droppedDelta: UInt64) -> String {
        let source = String(format: "%.1f", Double(sourceDelta))
        let generated = String(format: "%.1f", Double(generatedDelta))
        let display = String(format: "%.1f", Double(presentedDelta))
        let latency = String(format: "%.2f", metrics.latencyMS)
        let gpu = String(format: "%.2f", metrics.gpuMS)
        return "source \(source) fps · generated \(generated) fps · displayed \(display) fps · " +
            "latency \(latency) ms · GPU \(gpu) ms · dropped \(droppedDelta) · " +
            String(format: "%.0f MB", metrics.memoryMB)
    }

    private func publish(_ state: VisionState, detail: String = "") {
        self.state = state
        metrics.state = state
        if !detail.isEmpty, state != .running {
            metrics.sourceName = detail
        }
    }

    private static func cpuSeconds() -> Double {
        var usage = rusage()
        guard getrusage(RUSAGE_SELF, &usage) == 0 else { return 0 }
        return Double(usage.ru_utime.tv_sec + usage.ru_stime.tv_sec) +
            Double(usage.ru_utime.tv_usec + usage.ru_stime.tv_usec) / 1_000_000
    }

    private static func residentMB() -> Double {
        var info = mach_task_basic_info()
        var count = mach_msg_type_number_t(MemoryLayout<mach_task_basic_info>.size) / 4
        let result = withUnsafeMutablePointer(to: &info) { pointer in
            pointer.withMemoryRebound(to: integer_t.self, capacity: Int(count)) { rebound in
                task_info(mach_task_self_, task_flavor_t(MACH_TASK_BASIC_INFO), rebound, &count)
            }
        }
        guard result == KERN_SUCCESS else { return 0 }
        return Double(info.resident_size) / 1_048_576
    }
}
