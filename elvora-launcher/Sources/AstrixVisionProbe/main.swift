import AppKit
import AstrixVision
import CoreMedia
import ImageIO
import Metal
import UniformTypeIdentifiers

/// A deliberately small command-line host for the same capture -> Metal -> presenter stack the
/// app uses. It never creates a source frame. It waits for a real ScreenCaptureKit window, dumps
/// the first source and first generated texture, and prints measured counters for the run.
@MainActor
final class Probe: NSObject, NSApplicationDelegate {
    private var source: VisionCapture?
    private var pipeline: VisionMetalPipeline?
    private var preview: VisionPreviewWindow?
    private var timer: Timer?
    private var dump: FrameDump?
    private var exportGate: ExportGate?
    private var startedAt = Date()
    private var seconds = 15.0
    private var quality = VisionQuality.performance
    private var generation = true
    private var requireGenerated = false
    private var outputFolder = URL(fileURLWithPath: FileManager.default.currentDirectoryPath)
    private var finished = false
    private var cpuStart = 0.0

    func applicationDidFinishLaunching(_ notification: Notification) {
        NSApp.setActivationPolicy(.accessory)
        NSApp.activate(ignoringOtherApps: true)
        cpuStart = cpuSeconds()
        parseArguments()
        start()
    }

    private func parseArguments() {
        let args = CommandLine.arguments
        if let index = args.firstIndex(of: "--seconds"), args.indices.contains(index + 1),
           let value = Double(args[index + 1]) {
            seconds = max(2, min(120, value))
        }
        if let index = args.firstIndex(of: "--out"), args.indices.contains(index + 1) {
            outputFolder = URL(fileURLWithPath: args[index + 1], isDirectory: true)
        }
        if let index = args.firstIndex(of: "--quality"), args.indices.contains(index + 1),
           let parsed = VisionQuality(rawValue: args[index + 1]) {
            quality = parsed
        }
        generation = !args.contains("--no-generation")
        requireGenerated = args.contains("--require-generated")
        try? FileManager.default.createDirectory(at: outputFolder, withIntermediateDirectories: true)
    }

    private func start() {
        guard let device = MTLCreateSystemDefaultDevice() else {
            fail("Metal is unavailable")
            return
        }
        guard let pipeline = VisionMetalPipeline(device: device) else {
            fail("the Metal compute pipeline could not be created")
            return
        }
        let preview = VisionPreviewWindow(title: "ASTRIX Vision — real-window probe · \(quality.title)") { [weak self] in
            self?.stop(exitCode: 0)
        }
        let dump = FrameDump(device: device, folder: outputFolder)
        let gate = ExportGate()
        self.pipeline = pipeline
        self.preview = preview
        self.dump = dump
        self.exportGate = gate
        preview.show()

        pipeline.onState = { state, detail in
            print("ASTRIX_VISION_STATE \(state.text) \(detail)")
            fflush(stdout)
        }
        let folder = outputFolder
        pipeline.onPresent = { [weak preview] frame in
            if let name = gate.claim(generated: frame.generated, sequence: frame.sourceSequence) {
                if dump.save(frame.texture, name: name) {
                    print("ASTRIX_VISION_EXPORTED \(folder.appendingPathComponent(name).path)")
                    fflush(stdout)
                }
            }
            Task { @MainActor [weak preview] in preview?.enqueue(frame) }
        }

        pipeline.setGenerationEnabled(generation)
        let source = VisionCapture(quality: quality)
        source.onFrame = { [weak pipeline] frame in pipeline?.process(frame) }
        source.onState = { state, detail in
            print("ASTRIX_VISION_CAPTURE \(state.text) \(detail)")
            fflush(stdout)
        }
        self.source = source
        startedAt = Date()

        Task { [weak self] in
            do {
                try await source.start()
                await MainActor.run { [weak self] in
                    guard let self else { return }
                    if let area = source.sourceArea, let display = source.sourceDisplayFrame {
                        preview.overlayGameWindow(area: area, displayFrame: display,
                                                  displayID: source.sourceDisplayID)
                    }
                    self.timer = Timer(timeInterval: 1, repeats: true) { [weak self] _ in
                        MainActor.assumeIsolated { self?.report() }
                    }
                    RunLoop.main.add(self.timer!, forMode: .common)
                    self.report()
                }
            } catch {
                await MainActor.run { [weak self] in
                    self?.fail(error.localizedDescription)
                }
            }
        }
    }

    private func report() {
        guard let pipeline, let preview else { return }
        let sample = pipeline.sample()
        let elapsed = Date().timeIntervalSince(startedAt)
        let dropped = sample.droppedFrames + preview.droppedFrames
        print(String(format: "ASTRIX_VISION_TICK %.1fs source=%llu generated=%llu duplicate=%llu dropped=%llu gpu=%.2fms display=%.1ffps latency=%.2fms",
                     elapsed, sample.sourceFrames, sample.generatedFrames, sample.duplicateFrames,
                     dropped, sample.gpuMS, preview.displayFPS, preview.latencyMS))
        fflush(stdout)
        if elapsed >= seconds {
            finish()
        }
    }

    private func finish() {
        guard let pipeline, let preview else { return }
        let sample = pipeline.sample()
        let elapsed = Date().timeIntervalSince(startedAt)
        let memory = currentResidentMB()
        let cpuPercent = max(0, (cpuSeconds() - cpuStart) / max(elapsed, 0.001) * 100)
        let dropped = sample.droppedFrames + preview.droppedFrames
        print(String(format: "ASTRIX_VISION_RESULT seconds=%.1f source=%llu generated=%llu duplicate=%llu displayed=%llu dropped=%llu scene_cuts=%llu gpu_ms=%.2f display_fps=%.1f latency_ms=%.2f resident_mb=%.0f cpu_pct=%.1f source_exported=%@ generated_exported=%@",
                     elapsed, sample.sourceFrames, sample.generatedFrames, sample.duplicateFrames,
                     preview.displayedFrames, dropped, sample.sceneCuts, sample.gpuMS,
                     preview.displayFPS, preview.latencyMS, memory, cpuPercent,
                     exportGate?.sourceExported == true ? "yes" : "no",
                     exportGate?.generatedExported == true ? "yes" : "no"))
        fflush(stdout)
        let succeeded = sample.sourceFrames > 0 && (!requireGenerated || sample.generatedFrames > 0)
        stop(exitCode: succeeded ? 0 : 2)
    }

    private func stop(exitCode: Int32) {
        guard !finished else { return }
        finished = true
        timer?.invalidate()
        timer = nil
        source?.stop()
        pipeline?.stop()
        preview?.close()
        fflush(stdout)
        // `NSApp.terminate` can exit with its own status before this call; the probe's status is
        // part of its evidence, so exit directly after the resources are closed.
        exit(exitCode)
    }

    private func fail(_ reason: String) {
        print("ASTRIX_VISION_ERROR \(reason)")
        fflush(stdout)
        stop(exitCode: 1)
    }

    private func cpuSeconds() -> Double {
        var usage = rusage()
        getrusage(RUSAGE_SELF, &usage)
        return Double(usage.ru_utime.tv_sec + usage.ru_stime.tv_sec)
            + Double(usage.ru_utime.tv_usec + usage.ru_stime.tv_usec) / 1_000_000
    }

    private func currentResidentMB() -> Double {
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

/// The background presenter closure claims each kind of evidence frame once. This keeps the
/// probe's mutable state out of the pipeline's Sendable callback.
final class ExportGate: @unchecked Sendable {
    private let lock = NSLock()
    private var sourceCount = 0
    private var generatedCount = 0
    private let evidenceLimit = 3

    func claim(generated isGenerated: Bool, sequence: UInt64) -> String? {
        lock.lock()
        defer { lock.unlock() }
        if isGenerated {
            guard generatedCount < evidenceLimit else { return nil }
            generatedCount += 1
            return generatedCount == 1 ? "astrix-generated.png" : "astrix-generated-\(sequence).png"
        }
        guard sourceCount < evidenceLimit else { return nil }
        sourceCount += 1
        return sourceCount == 1 ? "astrix-source.png" : "astrix-source-\(sequence).png"
    }

    var sourceExported: Bool {
        lock.lock()
        defer { lock.unlock() }
        return sourceCount > 0
    }

    var generatedExported: Bool {
        lock.lock()
        defer { lock.unlock() }
        return generatedCount > 0
    }
}

/// Copies a private pipeline texture into a shared texture and writes a PNG. This is for evidence
/// and debugging only; the live path never reads pixels back to the CPU.
final class FrameDump: @unchecked Sendable {
    private let device: MTLDevice
    private let queue: MTLCommandQueue
    private let folder: URL

    init(device: MTLDevice, folder: URL) {
        self.device = device
        self.queue = device.makeCommandQueue()!
        self.folder = folder
    }

    func save(_ texture: MTLTexture, name: String) -> Bool {
        let descriptor = MTLTextureDescriptor.texture2DDescriptor(pixelFormat: .bgra8Unorm,
                                                                  width: texture.width,
                                                                  height: texture.height,
                                                                  mipmapped: false)
        descriptor.usage = [.shaderRead]
        descriptor.storageMode = .shared
        guard let shared = device.makeTexture(descriptor: descriptor),
              let commands = queue.makeCommandBuffer(),
              let blit = commands.makeBlitCommandEncoder() else { return false }
        blit.copy(from: texture, sourceSlice: 0, sourceLevel: 0,
                  sourceOrigin: MTLOrigin(x: 0, y: 0, z: 0),
                  sourceSize: MTLSize(width: texture.width, height: texture.height, depth: 1),
                  to: shared, destinationSlice: 0, destinationLevel: 0,
                  destinationOrigin: MTLOrigin(x: 0, y: 0, z: 0))
        blit.endEncoding()
        commands.commit()
        commands.waitUntilCompleted()
        guard commands.error == nil else { return false }

        let bytesPerRow = texture.width * 4
        var bytes = [UInt8](repeating: 0, count: bytesPerRow * texture.height)
        bytes.withUnsafeMutableBytes { buffer in
            shared.getBytes(buffer.baseAddress!, bytesPerRow: bytesPerRow,
                            from: MTLRegionMake2D(0, 0, texture.width, texture.height), mipmapLevel: 0)
        }
        guard let provider = CGDataProvider(data: Data(bytes) as CFData),
              let image = CGImage(width: texture.width, height: texture.height,
                                  bitsPerComponent: 8, bitsPerPixel: 32, bytesPerRow: bytesPerRow,
                                  space: CGColorSpaceCreateDeviceRGB(),
                                  bitmapInfo: CGBitmapInfo(rawValue: CGImageAlphaInfo.premultipliedFirst.rawValue | CGBitmapInfo.byteOrder32Little.rawValue),
                                  provider: provider, decode: nil, shouldInterpolate: false,
                                  intent: .defaultIntent) else { return false }
        let url = folder.appendingPathComponent(name)
        guard let destination = CGImageDestinationCreateWithURL(url as CFURL, UTType.png.identifier as CFString, 1, nil) else { return false }
        CGImageDestinationAddImage(destination, image, nil)
        return CGImageDestinationFinalize(destination)
    }
}

MainActor.assumeIsolated {
    let app = NSApplication.shared
    let probe = Probe()
    app.delegate = probe
    app.run()
}
