import AppKit
import CoreMedia
import Metal
import MetalKit
import QuartzCore

/// A real Metal window for ASTRIX Vision output. It presents the exact textures the pipeline
/// hands it: source frames and generated frames are both enqueued, never synthesized here.
/// The queue is deliberately tiny because latency matters more than buffering on an 8 GB Mac.
@MainActor
public final class VisionPreviewWindow: NSObject, NSWindowDelegate {
    private let window: NSWindow
    private let view: VisionPreviewView
    private let statusLabel: NSTextField
    private let onClose: @MainActor () -> Void
    private var closed = false
    private var lastStatusUpdate: CFTimeInterval = 0

    public var displayedFrames: UInt64 { view.presentedFrames }
    public var droppedFrames: UInt64 { view.droppedFrames }
    public var displayFPS: Double { view.displayFPS }
    public var latencyMS: Double { view.latencyMS }

    public init(title: String, onClose: @escaping @MainActor () -> Void) {
        self.onClose = onClose
        let device = MTLCreateSystemDefaultDevice()
        let view = VisionPreviewView(frame: .zero, device: device)
        self.view = view

        let container = NSView(frame: NSRect(x: 0, y: 0, width: 960, height: 540))
        container.wantsLayer = true
        container.layer?.backgroundColor = NSColor.black.cgColor
        view.translatesAutoresizingMaskIntoConstraints = false
        container.addSubview(view)
        NSLayoutConstraint.activate([
            view.leadingAnchor.constraint(equalTo: container.leadingAnchor),
            view.trailingAnchor.constraint(equalTo: container.trailingAnchor),
            view.topAnchor.constraint(equalTo: container.topAnchor),
            view.bottomAnchor.constraint(equalTo: container.bottomAnchor),
        ])

        let label = NSTextField(labelWithString: "ASTRIX Vision · waiting for frames")
        label.translatesAutoresizingMaskIntoConstraints = false
        label.textColor = .white
        label.font = .monospacedSystemFont(ofSize: 11, weight: .medium)
        label.maximumNumberOfLines = 3
        label.lineBreakMode = .byWordWrapping
        label.wantsLayer = true
        label.layer?.backgroundColor = NSColor.black.withAlphaComponent(0.68).cgColor
        label.layer?.cornerRadius = 5
        label.layer?.masksToBounds = true
        container.addSubview(label)
        NSLayoutConstraint.activate([
            label.leadingAnchor.constraint(equalTo: container.leadingAnchor, constant: 12),
            label.topAnchor.constraint(equalTo: container.topAnchor, constant: 12),
            label.widthAnchor.constraint(lessThanOrEqualTo: container.widthAnchor, constant: -24),
        ])
        self.statusLabel = label

        let window = NSWindow(
            contentRect: NSRect(x: 0, y: 0, width: 960, height: 540),
            styleMask: [.titled, .closable, .miniaturizable, .resizable],
            backing: .buffered,
            defer: false
        )
        window.title = title
        window.contentView = container
        window.minSize = NSSize(width: 480, height: 270)
        window.backgroundColor = .black
        window.isReleasedWhenClosed = false
        window.isMovableByWindowBackground = true
        window.collectionBehavior = [.canJoinAllSpaces, .fullScreenAuxiliary]
        window.center()
        self.window = window
        super.init()
        window.delegate = self

        view.onPresented = { [weak self] in
            guard let self else { return }
            // Rebuilding the label on every presented frame competes with the draw loop and
            // causes needless CPU work. Four updates a second is enough to read live counters.
            let now = CACurrentMediaTime()
            guard now - self.lastStatusUpdate >= 0.25 else { return }
            self.lastStatusUpdate = now
            self.updateStatus(self.statusLabel.stringValue)
        }

        if device == nil {
            statusLabel.stringValue = "ASTRIX Vision · Metal is unavailable on this Mac"
        } else if let error = view.pipelineError {
            statusLabel.stringValue = "ASTRIX Vision · Metal pipeline error: \(error)"
        }
    }

    /// Called by the pipeline on its own queue. The hop to the main actor is intentional: the
    /// MTKView, its drawable and the bounded frame queue are main-thread owned.
    public func enqueue(_ frame: VisionPresentedFrame) {
        view.enqueue(frame)
    }

    public func updateStatus(_ text: String) {
        guard !closed else { return }
        let fps = String(format: "%.1f", view.displayFPS)
        statusLabel.stringValue = "ASTRIX Vision · display \(fps) fps · latency \(String(format: "%.2f", view.latencyMS)) ms · source \(view.sourceCount) · generated \(view.generatedCount) · dropped \(view.droppedFrames)\n\(text)"
    }

    public func show() {
        guard !closed else { return }
        window.orderFront(nil)
    }

    /// Turn the real Metal preview into a click-through overlay over the captured game area.
    /// Input still reaches the game underneath; the game's own swapchain is not modified. The
    /// overlay is only created after ScreenCaptureKit has selected a real game window, so it
    /// cannot appear over an unrelated app.
    public func overlayGameWindow(area: CGRect, displayFrame: CGRect, displayID: CGDirectDisplayID? = nil) {
        guard !closed, area.width >= 160, area.height >= 90 else { return }
        let screen = NSScreen.screens.first { screen in
            if let displayID,
               let number = screen.deviceDescription[NSDeviceDescriptionKey("NSScreenNumber")] as? NSNumber,
               number.uint32Value == displayID {
                return true
            }
            return abs(screen.frame.width - displayFrame.width) < 1 &&
                abs(screen.frame.height - displayFrame.height) < 1 &&
                abs(screen.frame.minX - displayFrame.minX) < 1
        }
        // Do not fall back to the main display: an overlay on the wrong screen is worse than no
        // overlay, and the display ID is available for every normal ScreenCaptureKit source.
        guard let screen else { return }
        let top = area.minY - displayFrame.minY
        let frame = NSRect(x: area.minX,
                           y: screen.frame.maxY - top - area.height,
                           width: area.width, height: area.height)
        window.styleMask = [.borderless]
        window.level = .floating
        window.ignoresMouseEvents = true
        window.hasShadow = false
        window.isMovableByWindowBackground = false
        window.collectionBehavior = [.canJoinAllSpaces, .fullScreenAuxiliary, .ignoresCycle]
        // The original titled window had a 480×270 minimum; without clearing it a small game
        // content area would be clamped and the overlay would not align with the capture crop.
        window.minSize = NSSize(width: 160, height: 90)
        window.setFrame(frame, display: true)
        window.orderFrontRegardless()
    }

    public func close() {
        guard !closed else { return }
        window.close()
    }

    public func windowWillClose(_ notification: Notification) {
        guard !closed else { return }
        closed = true
        view.stop()
        onClose()
    }
}

/// The actual Metal presenter. It uses one full-screen triangle and a BGRA drawable, and keeps
/// only a three-frame queue. A full queue drops the oldest frame, returning its pool lease.
@MainActor
private final class VisionPreviewView: MTKView, MTKViewDelegate {
    private let queueLock = NSLock()
    private var pending: [VisionPresentedFrame] = []
    private var lastFrame: VisionPresentedFrame?
    private var commandQueue: MTLCommandQueue?
    private var pipeline: MTLRenderPipelineState?
        private var displayTimes: [CFTimeInterval] = []
    private var pendingReleases: [@Sendable () -> Void] = []
    private(set) var presentedFrames: UInt64 = 0
    private(set) var droppedFrames: UInt64 = 0
    private(set) var sourceCount: UInt64 = 0
    private(set) var generatedCount: UInt64 = 0
    private(set) var displayFPS: Double = 0
    private(set) var latencyMS: Double = 0
    private(set) var pipelineError: String?
    var onPresented: (() -> Void)?

    override init(frame frameRect: CGRect, device: MTLDevice?) {
        super.init(frame: frameRect, device: device)
        delegate = self
        framebufferOnly = true
        autoResizeDrawable = true
        preferredFramesPerSecond = 60
        colorPixelFormat = .bgra8Unorm
        clearColor = MTLClearColorMake(0, 0, 0, 1)
        isPaused = false
        enableSetNeedsDisplay = false
        layer?.isOpaque = true
        layer?.backgroundColor = NSColor.black.cgColor

        guard let device else {
            pipelineError = "MTLCreateSystemDefaultDevice returned nil"
            return
        }
        commandQueue = device.makeCommandQueue()
        do {
            let library = try device.makeLibrary(source: VisionShaders.source, options: nil)
            let descriptor = MTLRenderPipelineDescriptor()
            descriptor.vertexFunction = library.makeFunction(name: "vision_present_vertex")
            descriptor.fragmentFunction = library.makeFunction(name: "vision_present_fragment")
            descriptor.colorAttachments[0].pixelFormat = colorPixelFormat
            pipeline = try device.makeRenderPipelineState(descriptor: descriptor)
        } catch {
            pipelineError = String(describing: error)
        }
    }

    required init(coder: NSCoder) { fatalError("init(coder:) is not used") }

    func enqueue(_ frame: VisionPresentedFrame) {
        var dropped: VisionPresentedFrame?
        queueLock.lock()
        if pending.count >= 3 {
            dropped = pending.removeFirst()
            droppedFrames += 1
        }
        pending.append(frame)
        queueLock.unlock()
        dropped?.release()
    }

    func stop() {
        queueLock.lock()
        let remaining = pending
        pending.removeAll()
        queueLock.unlock()
        for frame in remaining { frame.release() }
        lastFrame?.release()
        lastFrame = nil
        for release in pendingReleases { release() }
        pendingReleases.removeAll()
        isPaused = true
        delegate = nil
    }

    func mtkView(_ view: MTKView, drawableSizeWillChange size: CGSize) {}

    func draw(in view: MTKView) {
        var next: VisionPresentedFrame?
        queueLock.lock()
        if !pending.isEmpty { next = pending.removeFirst() }
        queueLock.unlock()

        if next != nil, let old = lastFrame {
            // The old texture may still be read by a submitted draw. Keep its pool lease until a
            // later draw's command buffer completes; command buffers on one queue are ordered.
            pendingReleases.append(old.release)
        }
        if let next { lastFrame = next }

        guard let frame = lastFrame else { return }
        guard let pipeline, let commandQueue,
              let pass = currentRenderPassDescriptor,
              let drawable = currentDrawable,
              let commands = commandQueue.makeCommandBuffer(),
              let encoder = commands.makeRenderCommandEncoder(descriptor: pass) else { return }

        encoder.setRenderPipelineState(pipeline)
        encoder.setFragmentTexture(frame.texture, index: 0)
        encoder.drawPrimitives(type: .triangle, vertexStart: 0, vertexCount: 3)
        encoder.endEncoding()
        // Only leases that predate this command buffer are released by its completion. New
        // releases arriving while it runs wait for the next draw, so no slot is recycled early.
        let releases = pendingReleases
        pendingReleases.removeAll(keepingCapacity: true)
        commands.addCompletedHandler { _ in
            for release in releases { release() }
        }
        if next != nil {
            let presented = frame
            commands.addCompletedHandler { [weak self] buffer in
                guard buffer.error == nil else { return }
                Task { @MainActor [weak self] in
                    self?.recordPresented(presented)
                }
            }
        }
        commands.present(drawable)
        commands.commit()
    }

    /// Count only a frame whose draw command buffer completed without error. A minimized or
    /// occluded window must not inflate the displayed/generated numbers.
    private func recordPresented(_ frame: VisionPresentedFrame) {
        guard !isPaused else { return }
        if frame.generated { generatedCount += 1 } else { sourceCount += 1 }
        presentedFrames += 1
        let now = CACurrentMediaTime()
        let seconds = CMTimeGetSeconds(frame.timestamp)
        if seconds.isFinite, seconds > 0, now >= seconds {
            latencyMS = (now - seconds) * 1000
        }
        displayTimes.append(now)
        displayTimes.removeAll { now - $0 > 1 }
        displayFPS = Double(displayTimes.count)
        onPresented?()
    }
}
