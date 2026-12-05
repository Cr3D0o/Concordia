import ElvoraCore
import Foundation

/// Settings → Performance lab. It is deliberately a status and protocol screen, not a dashboard of
/// invented numbers: there is no claim until a comparable real GTA VI run is recorded.
extension AppModel {
    func performanceRows(store: PerformanceStore = PerformanceStore()) -> [PanelRow] {
        let runs = ((try? store.load()) ?? []).sorted { $0.startedAt > $1.startedAt }
        let real = runs.filter { $0.source == .realGTAVI }
        let hostCaptures = runs.filter { $0.provenance?.method == "vx-process-tree-ps" }
        let measuredDetail: String
        if let latest = real.first {
            measuredDetail = "\(real.count) real GTA VI run(s) recorded; latest profile \(latest.profile), \(latest.effectiveSamples.count) samples after warm-up. A verdict still needs three same-scene runs per profile."
        } else if let latest = hostCaptures.first {
            measuredDetail = "\(hostCaptures.count) partial VX host capture(s); latest profile \(latest.profile), \(latest.effectiveSamples.count) samples after warm-up, no frame metrics. Host CPU/memory is evidence, not an FPS claim."
        } else {
            measuredDetail = "None recorded in this build. No FPS, frame-time, memory or CPU claim is made until three same-scene runs exist per profile."
        }
        var rows: [PanelRow] = [
            PanelRow(id: "performance-section", title: "Measurement-first optimisation",
                     detail: "Every technique is catalogued and gated by ARCANE or VX and needs a real GTA VI A/B run before it can be called an improvement.",
                     kind: .info(""), section: true),
            PanelRow(id: "performance-real", title: "Measured GTA VI runs",
                     detail: measuredDetail,
                     symbol: "chart.xyaxis.line", kind: .info("\(runs.count) runs")),
            PanelRow(id: "performance-arcane", title: "ARCANE · PlayStation",
                     detail: "The native diagnostic path has no command-list or presenter frame yet. Renderer, JIT, culling, LOD and streaming changes stay gated until a frame path exists.",
                     symbol: "gearshape.2", kind: .info("diagnostic only"), wraps: true),
            PanelRow(id: "performance-vx", title: "VX · Xbox",
                     detail: "VX drives the separate GPL VIctory process. It starts on the untouched checkout by default; VX_PERFORMANCE_MODE=optimised opts into the candidate profile. Its effect is unmeasured until a real A/B run is compared.",
                     symbol: "xbox.logo", kind: .info("external runtime"), wraps: true),
            PanelRow(id: "performance-models", title: "Mathematical models",
                     detail: "Amdahl, cost/break-even, complexity, workload, dependency graph, frame pacing, memory budget, cache and visibility models are in place.",
                     symbol: "function", kind: .info("\(PerformanceLab.techniques.count) techniques")),
            PanelRow(id: "performance-gates", title: "Evidence gates",
                     detail: "\(PerformanceLab.techniques.count) techniques are catalogued and gated. Models are modelled; engine changes are blocked until real frame data exists; comparisons reject synthetic, mismatched, unproven or under-sampled runs.",
                     symbol: "checkmark.shield", kind: .info("\(real.count) claimable sources"), wraps: true),
        ]
        if let comparison = latestComparison(in: real) {
            let verdict = comparison.isClaimable ? comparison.verdict.rawValue : "inconclusive"
            let reasons = comparison.reasons.isEmpty ? "three-run protocol met" : comparison.reasons.joined(separator: "; ")
            rows.append(PanelRow(id: "performance-comparison", title: "Latest recorded comparison",
                                 detail: "\(comparison.beforeRuns) baseline run(s) vs \(comparison.afterRuns) candidate run(s): \(reasons).",
                                 symbol: "arrow.left.arrow.right", kind: .info(verdict), wraps: true))
        }
        rows.append(PanelRow(id: "performance-protocol", title: "Real-run protocol",
                             detail: "Same title build, stage and scene; three runs per profile; warm-up excluded. ARCANE and VX samples are never mixed.",
                             symbol: "list.number", kind: .info("3-run minimum"), wraps: true))
        return rows
    }

    private func latestComparison(in runs: [PerformanceRun]) -> PerformanceComparison? {
        let groups = Dictionary(grouping: runs, by: \.profile)
        guard let baseline = groups.first(where: { $0.key.contains("checkout") })?.value else { return nil }
        for (profile, candidate) in groups where profile != baseline.first?.profile {
            if let comparison = PerformanceLab.compare(before: baseline, after: candidate) {
                return comparison
            }
        }
        return nil
    }
}
