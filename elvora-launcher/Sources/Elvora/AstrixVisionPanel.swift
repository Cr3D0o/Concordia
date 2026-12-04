import AstrixVision
import AppKit

/// Settings → ASTRIX Vision. The controls are deliberately limited to the things this build
/// actually does: a real ScreenCaptureKit source, the two bounded quality presets, and a Metal
/// preview. The numbers are measured; generated frames are never counted as source frames.
extension AppModel {
    func astrixVisionRows() -> [PanelRow] {
        let controller = astrixVision
        let settings = controller.settings
        let metrics = controller.metrics
        var rows: [PanelRow] = [
            PanelRow(id: "astrix-section", title: "Apple Silicon frame generation",
                     detail: "Separate from ARCANE. Captures a real game window, estimates motion and presents interpolated frames through Metal over that window.",
                     kind: .info(""), section: true),
            PanelRow(id: "astrix-toggle", title: "ASTRIX Vision",
                     detail: settings.enabled
                         ? (settings.generationEnabled ? "Capturing and generating frames." : "Capturing; frame generation is off.")
                         : "Off — no generated frames are produced.",
                     symbol: "sparkles", kind: .toggle(settings.enabled) { [weak self] value in
                         self?.astrixVision.setEnabled(value)
                     }),
            PanelRow(id: "astrix-quality", title: "Quality",
                     detail: "The source is capped at this size. Optical flow runs at one quarter resolution.",
                     symbol: "dial.medium",
                     kind: .choice(options: VisionQuality.allCases.map(\.title),
                                   selected: VisionQuality.allCases.firstIndex(of: settings.quality) ?? 0) { [weak self] index in
                         guard let quality = VisionQuality.allCases[safe: index] else { return }
                         self?.astrixVision.setQuality(quality)
                     }),
            PanelRow(id: "astrix-generation", title: "Frame generation",
                     detail: settings.generationEnabled
                         ? "Real source frames plus motion-compensated intermediates."
                         : "Off — real source frames only; capture and display stay live for A/B comparison.",
                     symbol: "square.stack.3d.up", kind: .toggle(settings.generationEnabled) { [weak self] value in
                         self?.astrixVision.setGenerationEnabled(value)
                     }),
            PanelRow(id: "astrix-preview", title: settings.enabled ? "Show game overlay" : "Start and show overlay",
                     detail: "A click-through MTKView sits over the captured game window and presents source and generated textures. Input still reaches the game; the game's own swapchain is unchanged.",
                     symbol: "rectangle.on.rectangle", kind: .action(destructive: false) { [weak self] in
                         self?.astrixVision.openPreview()
                     }),
        ]

        if settings.enabled {
            rows.append(PanelRow(id: "astrix-stop", title: "Stop ASTRIX Vision",
                                 detail: "Stops capture and releases the frame buffers.",
                                 symbol: "stop.circle", kind: .action(destructive: false) { [weak self] in
                                     self?.astrixVision.stop()
                                 }))
        }

        let state = metrics.state.text
        let source = metrics.sourceName.isEmpty ? "No window" : metrics.sourceName
        rows += [
            PanelRow(id: "astrix-state", title: "Status", detail: "\(state) · \(source)",
                     symbol: "waveform.path.ecg", kind: .info("")),
            PanelRow(id: "astrix-fps", title: "Source / generated / display",
                     detail: String(format: "%.1f / %.1f / %.1f fps", metrics.sourceFPS, metrics.generatedFPS, metrics.displayFPS),
                     symbol: "speedometer", kind: .info("")),
            PanelRow(id: "astrix-latency", title: "Latency / GPU / CPU",
                     detail: String(format: "%.2f ms · %.2f ms · %.1f%%", metrics.latencyMS, metrics.gpuMS, metrics.cpuPercent),
                     symbol: "timer", kind: .info("")),
            PanelRow(id: "astrix-memory", title: "Memory / dropped",
                     detail: String(format: "%.0f MB resident · %llu dropped", metrics.memoryMB, metrics.droppedFrames),
                     symbol: "memorychip", kind: .info("")),
            PanelRow(id: "astrix-frames", title: "Frame counts",
                     detail: "\(metrics.sourceFrames) unique source · \(metrics.generatedFrames) generated · \(metrics.duplicateFrames) duplicate · \(metrics.presentedFrames) displayed · \(metrics.sceneCuts) scene cuts",
                     symbol: "square.stack.3d.up", kind: .info("")),
        ]
        return rows
    }
}

private extension Array {
    subscript(safe index: Int) -> Element? {
        indices.contains(index) ? self[index] : nil
    }
}
