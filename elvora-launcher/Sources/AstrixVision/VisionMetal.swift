import CoreVideo
import Foundation
import Metal

/// Counters read by the controller once a second. The source and generated counts are separate.
public struct VisionPipelineSample: Sendable {
    public var sourceFrames: UInt64
    public var generatedFrames: UInt64
    public var droppedFrames: UInt64
    public var duplicateFrames: UInt64
    public var sceneCuts: UInt64
    public var gpuMS: Double

    public init(sourceFrames: UInt64 = 0, generatedFrames: UInt64 = 0, droppedFrames: UInt64 = 0,
                duplicateFrames: UInt64 = 0, sceneCuts: UInt64 = 0, gpuMS: Double = 0) {
        self.sourceFrames = sourceFrames
        self.generatedFrames = generatedFrames
        self.droppedFrames = droppedFrames
        self.duplicateFrames = duplicateFrames
        self.sceneCuts = sceneCuts
        self.gpuMS = gpuMS
    }
}

/// GPU frame generation for colour-only source frames. This class does not know about ARCANE,
/// VIctory, SwiftUI or the game process: it accepts timestamped BGRA pixel buffers and emits
/// source/generated Metal textures. All processing is serial and bounded; when the GPU is still
/// busy the new source frame is dropped instead of growing a queue.
public final class VisionMetalPipeline: @unchecked Sendable {
    public let device: MTLDevice
    /// Called on the pipeline's private queue after the command buffer completes. The receiver
    /// must return each frame's `release` closure after it has finished drawing the texture.
    public var onPresent: (@Sendable (VisionPresentedFrame) -> Void)?
    public var onState: (@Sendable (VisionState, String) -> Void)?

    private let commandQueue: MTLCommandQueue
    private let textureCache: CVMetalTextureCache
    private let flowPipeline: MTLComputePipelineState
    private let interpolatePipeline: MTLComputePipelineState
    private let workQueue = DispatchQueue(label: "org.elvora.astrix.vision.metal", qos: .userInitiated)
    private let lock = NSLock()

    private var busy = false
    private var stopped = false
    private var generationEnabled = true
    private var sourceFrames: UInt64 = 0
    private var generatedFrames: UInt64 = 0
    private var droppedFrames: UInt64 = 0
    private var duplicateFrames: UInt64 = 0
    private var sceneCuts: UInt64 = 0
    private var lastGPUMilliseconds: Double = 0

    private var pool: TexturePool?
    private var poolWidth = 0
    private var poolHeight = 0
    private var previousSlot: Int?
    private var inFlightBuffer: MTLCommandBuffer?
    private var flowForward: MTLTexture?
    private var flowBackward: MTLTexture?
    private var flowWidth = 0
    private var flowHeight = 0
    private var flowDivisor = 4

    public init?(device: MTLDevice) {
        guard let queue = device.makeCommandQueue() else { return nil }
        var cache: CVMetalTextureCache?
        guard CVMetalTextureCacheCreate(kCFAllocatorDefault, nil, device, nil, &cache) == kCVReturnSuccess,
              let cache else { return nil }
        do {
            let library = try device.makeLibrary(source: VisionShaders.source, options: nil)
            guard let flow = library.makeFunction(name: "vision_flow"),
                  let interpolate = library.makeFunction(name: "vision_interpolate") else { return nil }
            self.flowPipeline = try device.makeComputePipelineState(function: flow)
            self.interpolatePipeline = try device.makeComputePipelineState(function: interpolate)
        } catch {
            NSLog("ASTRIX Vision Metal library: \(error)")
            return nil
        }
        self.device = device
        self.commandQueue = queue
        self.commandQueue.label = "org.elvora.astrix.vision.commands"
        self.textureCache = cache
    }

    /// Queues one captured frame. This method is intentionally non-blocking and safe to call
    /// from ScreenCaptureKit's output queue.
    public func process(_ frame: VisionFrame) {
        lock.lock()
        if stopped {
            lock.unlock()
            return
        }
        if frame.isDuplicate {
            duplicateFrames += 1
            lock.unlock()
            return
        }
        if busy {
            droppedFrames += 1
            lock.unlock()
            return
        }
        busy = true
        lock.unlock()

        // `busy` stays true until the GPU command buffer completes, not merely until the encode
        // returns. That is the actual bound: at most one captured pixel buffer is in flight.
        workQueue.async { [weak self] in
            self?.render(frame)
        }
    }

    /// A/B control: source frames still present with generation off; only the intermediate
    /// synthesis is skipped. This never changes what the capture source supplies.
    public func setGenerationEnabled(_ enabled: Bool) {
        lock.lock()
        generationEnabled = enabled
        lock.unlock()
    }

    public func stop() {
        lock.lock()
        stopped = true
        let earlyBuffer = inFlightBuffer
        lock.unlock()
        // Wait for the encode and then for the GPU to finish before discarding pool textures.
        workQueue.sync {}
        lock.lock()
        let pendingBuffer = inFlightBuffer ?? earlyBuffer
        inFlightBuffer = nil
        lock.unlock()
        if let pendingBuffer {
            // `addCompletedHandler` is illegal after commit, and calling waitUntilCompleted on the
            // main actor can freeze the app. Wait on a worker with a bound; Metal retains the
            // textures while a timed-out buffer is still running.
            let finished = DispatchGroup()
            finished.enter()
            DispatchQueue.global(qos: .userInitiated).async {
                pendingBuffer.waitUntilCompleted()
                finished.leave()
            }
            _ = finished.wait(timeout: .now() + 2)
        }
        previousSlot = nil
        pool = nil
        poolWidth = 0
        poolHeight = 0
        flowForward = nil
        flowBackward = nil
        flowWidth = 0
        flowHeight = 0
        CVMetalTextureCacheFlush(textureCache, 0)
        onState?(.off, "ASTRIX Vision stopped")
    }

    public func sample() -> VisionPipelineSample {
        lock.lock()
        defer { lock.unlock() }
        return VisionPipelineSample(sourceFrames: sourceFrames, generatedFrames: generatedFrames,
                                    droppedFrames: droppedFrames, duplicateFrames: duplicateFrames,
                                    sceneCuts: sceneCuts, gpuMS: lastGPUMilliseconds)
    }

    private func render(_ frame: VisionFrame) {
        var handedOff = false
        defer {
            // Every early return releases the in-flight slot; a committed command buffer owns it
            // until its completion handler runs.
            if !handedOff { finishRender() }
        }

        lock.lock()
        let isStopped = stopped
        lock.unlock()
        if isStopped { return }

        let width = CVPixelBufferGetWidth(frame.pixelBuffer)
        let height = CVPixelBufferGetHeight(frame.pixelBuffer)
        guard width > 0, height > 0 else {
            fail("the captured frame had no dimensions")
            return
        }
        guard let sourceTexture = sourceTexture(from: frame.pixelBuffer),
              let commandBuffer = commandQueue.makeCommandBuffer() else {
            countDrop()
            fail("could not create a Metal texture from the captured frame")
            return
        }

        let pool = ensurePool(width: width, height: height)
        guard let currentIndex = pool.acquire() else {
            countDrop()
            return
        }
        let currentTexture = pool.texture(at: currentIndex)
        guard let blit = commandBuffer.makeBlitCommandEncoder() else {
            pool.release(currentIndex)
            countDrop()
            return
        }
        blit.copy(from: sourceTexture,
                  sourceSlice: 0, sourceLevel: 0,
                  sourceOrigin: MTLOrigin(x: 0, y: 0, z: 0),
                  sourceSize: MTLSize(width: width, height: height, depth: 1),
                  to: currentTexture,
                  destinationSlice: 0, destinationLevel: 0,
                  destinationOrigin: MTLOrigin(x: 0, y: 0, z: 0))
        blit.endEncoding()

        let previous = previousSlot
        var generatedIndex: Int?
        lock.lock()
        let generate = generationEnabled
        lock.unlock()
        if let previous, !frame.sceneCut, generate {
            let previousTexture = pool.texture(at: previous)
            ensureFlowTextures(width: width, height: height)
            if let forward = flowForward, let backward = flowBackward,
               let generated = pool.acquire() {
                generatedIndex = generated
                let encoded = encodeFlow(commandBuffer, previous: previousTexture, current: currentTexture, output: forward)
                    && encodeFlow(commandBuffer, previous: currentTexture, current: previousTexture, output: backward)
                    && encodeInterpolation(commandBuffer, previous: previousTexture, current: currentTexture,
                                          forward: forward, backward: backward, output: pool.texture(at: generated))
                if !encoded {
                    pool.release(generated)
                    generatedIndex = nil
                    countDrop()
                }
            } else {
                // The generated slot is optional under memory pressure; the real frame still
                // goes out. This is a dropped generated frame, never a synthetic one.
                countDrop()
            }
        }

        let started = CFAbsoluteTimeGetCurrent()
        // Keep the CVMetalTexture alive until the copy has actually run.
        let sourceHold = frame.pixelBuffer
        commandBuffer.addCompletedHandler { [weak self, weak pool] buffer in
            guard let self else { return }
            guard let pool else { self.finishRender(); return }
            self.lock.lock()
            if self.inFlightBuffer === buffer { self.inFlightBuffer = nil }
            self.lock.unlock()
            defer { self.finishRender() }

            // A failed blit/compute is a dropped frame, never a source or generated frame.
            if let error = buffer.error {
                NSLog("ASTRIX Vision command buffer: \(error.localizedDescription)")
                if let generatedIndex { pool.release(generatedIndex) }
                pool.release(currentIndex)
                self.countDrop()
                return
            }

            let gpu = buffer.gpuEndTime > buffer.gpuStartTime
                ? (buffer.gpuEndTime - buffer.gpuStartTime) * 1000
                : max(0, (CFAbsoluteTimeGetCurrent() - started) * 1000)
            self.record(gpuMS: gpu, generated: generatedIndex != nil, sceneCut: frame.sceneCut)

            self.lock.lock()
            let finished = self.stopped
            self.lock.unlock()
            if finished {
                if let generatedIndex { pool.release(generatedIndex) }
                pool.release(currentIndex)
                return
            }

            if let generatedIndex {
                let generatedFrame = VisionPresentedFrame(
                    texture: pool.texture(at: generatedIndex),
                    timestamp: frame.timestamp,
                    generated: true,
                    sourceSequence: frame.sequence,
                    release: { pool.release(generatedIndex) }
                )
                self.onPresent?(generatedFrame)
            }
            let sourceFrame = VisionPresentedFrame(
                texture: pool.texture(at: currentIndex),
                timestamp: frame.timestamp,
                generated: false,
                sourceSequence: frame.sequence,
                release: { pool.release(currentIndex) }
            )
            self.onPresent?(sourceFrame)
            _ = sourceHold
        }

        // The last real frame is retained as the next flow reference. The extra retain is
        // released when a newer reference replaces it; the presenter has its own release.
        pool.retain(currentIndex)
        if let previous { pool.release(previous) }
        previousSlot = currentIndex
        lock.lock()
        inFlightBuffer = commandBuffer
        lock.unlock()
        handedOff = true
        commandBuffer.commit()
    }

    private func sourceTexture(from pixelBuffer: CVPixelBuffer) -> MTLTexture? {
        let width = CVPixelBufferGetWidth(pixelBuffer)
        let height = CVPixelBufferGetHeight(pixelBuffer)
        var cvTexture: CVMetalTexture?
        let status = CVMetalTextureCacheCreateTextureFromImage(
            kCFAllocatorDefault, textureCache, pixelBuffer, nil, .bgra8Unorm,
            width, height, 0, &cvTexture
        )
        guard status == kCVReturnSuccess, let cvTexture else { return nil }
        return CVMetalTextureGetTexture(cvTexture)
    }

    private func ensurePool(width: Int, height: Int) -> TexturePool {
        if let pool, poolWidth == width, poolHeight == height { return pool }
        previousSlot = nil
        flowForward = nil
        flowBackward = nil
        flowWidth = 0
        flowHeight = 0
        let limit = width > 1280 ? 6 : 8
        let newPool = TexturePool(device: device, width: width, height: height,
                                  format: .bgra8Unorm, usage: [.shaderRead, .shaderWrite],
                                  limit: limit)
        pool = newPool
        poolWidth = width
        poolHeight = height
        return newPool
    }

    private func ensureFlowTextures(width: Int, height: Int) {
        let divisor = 4
        let wantedWidth = max(1, (width + divisor - 1) / divisor)
        let wantedHeight = max(1, (height + divisor - 1) / divisor)
        guard flowForward?.width != wantedWidth || flowForward?.height != wantedHeight ||
              flowBackward?.width != wantedWidth || flowBackward?.height != wantedHeight else { return }
        let descriptor = MTLTextureDescriptor.texture2DDescriptor(pixelFormat: .rg16Float,
                                                                  width: wantedWidth,
                                                                  height: wantedHeight,
                                                                  mipmapped: false)
        descriptor.usage = [.shaderRead, .shaderWrite]
        descriptor.storageMode = .private
        flowForward = device.makeTexture(descriptor: descriptor)
        flowBackward = device.makeTexture(descriptor: descriptor)
        flowWidth = wantedWidth
        flowHeight = wantedHeight
        flowDivisor = divisor
    }

    private func encodeFlow(_ commandBuffer: MTLCommandBuffer, previous: MTLTexture,
                            current: MTLTexture, output: MTLTexture) -> Bool {
        guard let encoder = commandBuffer.makeComputeCommandEncoder() else { return false }
        encoder.label = "ASTRIX Vision optical flow"
        encoder.setComputePipelineState(flowPipeline)
        encoder.setTexture(previous, index: 0)
        encoder.setTexture(current, index: 1)
        encoder.setTexture(output, index: 2)
        var params = FlowParams(width: UInt32(previous.width), height: UInt32(previous.height),
                                flowWidth: UInt32(flowWidth), flowHeight: UInt32(flowHeight),
                                radius: 3, step: Int32(flowDivisor))
        encoder.setBytes(&params, length: MemoryLayout<FlowParams>.stride, index: 0)
        let threads = MTLSize(width: 8, height: 8, depth: 1)
        encoder.dispatchThreads(MTLSize(width: flowWidth, height: flowHeight, depth: 1),
                                threadsPerThreadgroup: threads)
        encoder.endEncoding()
        return true
    }

    private func encodeInterpolation(_ commandBuffer: MTLCommandBuffer, previous: MTLTexture,
                                    current: MTLTexture, forward: MTLTexture,
                                    backward: MTLTexture, output: MTLTexture) -> Bool {
        guard let encoder = commandBuffer.makeComputeCommandEncoder() else { return false }
        encoder.label = "ASTRIX Vision interpolation"
        encoder.setComputePipelineState(interpolatePipeline)
        encoder.setTexture(previous, index: 0)
        encoder.setTexture(current, index: 1)
        encoder.setTexture(forward, index: 2)
        encoder.setTexture(backward, index: 3)
        encoder.setTexture(output, index: 4)
        var params = InterpolateParams(width: UInt32(current.width), height: UInt32(current.height),
                                       flowWidth: UInt32(flowWidth), flowHeight: UInt32(flowHeight),
                                       phase: 0.5, sceneCut: 0)
        encoder.setBytes(&params, length: MemoryLayout<InterpolateParams>.stride, index: 0)
        let threads = MTLSize(width: 16, height: 16, depth: 1)
        encoder.dispatchThreads(MTLSize(width: current.width, height: current.height, depth: 1),
                                threadsPerThreadgroup: threads)
        encoder.endEncoding()
        return true
    }

    private func finishRender() {
        lock.lock()
        busy = false
        lock.unlock()
    }

    private func countDrop() {
        lock.lock()
        droppedFrames += 1
        lock.unlock()
    }

    private func record(gpuMS: Double, generated: Bool, sceneCut: Bool) {
        lock.lock()
        sourceFrames += 1
        if generated { generatedFrames += 1 }
        if sceneCut { sceneCuts += 1 }
        lastGPUMilliseconds = gpuMS
        lock.unlock()
    }

    private func fail(_ reason: String) {
        onState?(.failed(reason), reason)
    }
}

private struct FlowParams {
    var width: UInt32
    var height: UInt32
    var flowWidth: UInt32
    var flowHeight: UInt32
    var radius: Int32
    var step: Int32
}

private struct InterpolateParams {
    var width: UInt32
    var height: UInt32
    var flowWidth: UInt32
    var flowHeight: UInt32
    var phase: Float
    var sceneCut: UInt32
}

/// A fixed set of BGRA textures. Reference counts let the previous flow reference and the
/// presenter share a texture without recycling it early. A full pool drops the new frame rather
/// than allocating without bound.
private final class TexturePool: @unchecked Sendable {
    private struct Slot {
        let texture: MTLTexture
        var references: Int
    }

    private let device: MTLDevice
    private let width: Int
    private let height: Int
    private let format: MTLPixelFormat
    private let usage: MTLTextureUsage
    private let limit: Int
    private let lock = NSLock()
    private var slots: [Slot] = []

    init(device: MTLDevice, width: Int, height: Int, format: MTLPixelFormat,
         usage: MTLTextureUsage, limit: Int) {
        self.device = device
        self.width = width
        self.height = height
        self.format = format
        self.usage = usage
        self.limit = limit
    }

    /// Returns a slot with one reference, or nil when the bounded pool is full.
    func acquire() -> Int? {
        lock.lock()
        defer { lock.unlock() }
        if let index = slots.firstIndex(where: { $0.references == 0 }) {
            slots[index].references = 1
            return index
        }
        guard slots.count < limit else { return nil }
        let descriptor = MTLTextureDescriptor.texture2DDescriptor(pixelFormat: format,
                                                                  width: width, height: height,
                                                                  mipmapped: false)
        descriptor.usage = usage
        descriptor.storageMode = .private
        guard let texture = device.makeTexture(descriptor: descriptor) else { return nil }
        slots.append(Slot(texture: texture, references: 1))
        return slots.count - 1
    }

    func retain(_ index: Int) {
        lock.lock()
        guard slots.indices.contains(index) else { lock.unlock(); return }
        slots[index].references += 1
        lock.unlock()
    }

    func release(_ index: Int) {
        lock.lock()
        guard slots.indices.contains(index), slots[index].references > 0 else { lock.unlock(); return }
        slots[index].references -= 1
        lock.unlock()
    }

    func texture(at index: Int) -> MTLTexture {
        lock.lock()
        let texture = slots[index].texture
        lock.unlock()
        return texture
    }
}
