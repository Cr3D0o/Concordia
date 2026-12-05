import ElvoraCore
import Foundation

/// The performance store is a local evidence log, not a settings database. These commands can
/// inspect it, compare two already-recorded series and import a run produced by an external
/// sampler. They never invent frame samples or mark a run as GTA VI without its source field.
func performanceList(context: Context) -> CLIOutcome {
    let runs = (try? PerformanceStore().load()) ?? []
    let detailed = context.options.has("detailed")
    let objects = runs.map { run -> [String: Any] in
        var value: [String: Any] = [
            "id": run.id.uuidString,
            "profile": run.profile,
            "source": run.source.rawValue,
            "samples": run.effectiveSamples.count,
            "warmup_seconds": run.warmupSeconds,
            "started_at": ISO8601DateFormatter().string(from: run.startedAt),
            "fingerprint": ["engine": run.fingerprint.engine.rawValue, "title_id": run.fingerprint.titleID,
                            "build": run.fingerprint.gameBuild, "scene": run.fingerprint.scene,
                            "input": run.fingerprint.input, "machine": run.fingerprint.machine,
                            "os": run.fingerprint.os],
        ]
        if detailed { value["notes"] = run.notes }
        return value
    }
    let human = objects.isEmpty ? "No performance runs recorded." : objects.map {
        "\($0["id"]!) · \($0["profile"]!) · \($0["source"]!) · \($0["samples"]!) samples"
    }.joined(separator: "\n")
    return CLIOutcome(data: ["runs": objects, "count": objects.count, "detailed": detailed], human: human)
}

func performanceCompare(context: Context) throws -> CLIOutcome {
    try requireArguments(context, 2, "performance compare needs a before profile and an after profile")
    let beforeProfile = context.arguments[0]
    let afterProfile = context.arguments[1]
    let runs = (try? PerformanceStore().load()) ?? []
    let before = runs.filter { $0.profile == beforeProfile }
    let after = runs.filter { $0.profile == afterProfile }
    guard let comparison = PerformanceLab.compare(before: before, after: after) else {
        throw CLIError.compatibility("The recorded runs have no usable frame samples for a comparison.")
    }
    let reasons = comparison.reasons.joined(separator: "; ")
    let data: [String: Any] = [
        "before_profile": beforeProfile, "after_profile": afterProfile,
        "before_runs": comparison.beforeRuns, "after_runs": comparison.afterRuns,
        "verdict": comparison.verdict.rawValue, "claimable": comparison.isClaimable,
        "reasons": comparison.reasons,
        "frame_time_delta_percent": comparison.frameTimeDeltaPercent,
        "fps_delta_percent": comparison.fpsDeltaPercent,
    ]
    let human = "\(beforeProfile) → \(afterProfile): \(comparison.verdict.rawValue)" +
        (reasons.isEmpty ? "" : " (\(reasons))") +
        " · p50 frame time \(String(format: "%.2f", comparison.frameTimeDeltaPercent))%"
    return CLIOutcome(data: data, human: human, exit: comparison.isClaimable ? 0 : 1)
}

func performanceImport(context: Context) throws -> CLIOutcome {
    try requireArguments(context, 1, "performance import needs a JSON file")
    let path = (context.arguments[0] as NSString).expandingTildeInPath
    guard FileManager.default.fileExists(atPath: path) else {
        throw CLIError.notFound("Performance run not found: \(path)")
    }
    try requireConfirmation(context, "Import performance run \(path)")
    let run = try PerformanceStore().importRun(from: URL(fileURLWithPath: path))
    let data: [String: Any] = ["run_id": run.id.uuidString, "profile": run.profile,
                                "source": run.source.rawValue, "samples": run.effectiveSamples.count,
                                "schema_version": run.schemaVersion]
    return CLIOutcome(data: data, human: "Imported \(run.id.uuidString) · \(run.profile) · \(run.effectiveSamples.count) samples")
}

/// Reads the frame lines a finished VX log carries. It records nothing and refuses a log without
/// the runtime's own frame report instead of summarising frames that were never measured.
func performanceFrames(context: Context) throws -> CLIOutcome {
    try requireArguments(context, 1, "performance frames needs a finished VX log")
    let path = (context.arguments[0] as NSString).expandingTildeInPath
    let warmup = context.options.int("warmup") ?? VXFrameLog.defaultWarmupFrames
    let summary: VXFrameSummary
    do {
        summary = try VXFrameLog.read(path: path, warmupFrames: warmup)
    } catch let error as VXFrameLogError {
        throw error.isNotFound ? CLIError.notFound(error.message) : CLIError.compatibility(error.message)
    }
    let data = summary.fields.merging(["log": path, "recorded": false]) { _, new in new }
    return CLIOutcome(data: data, human: (path as NSString).lastPathComponent + ": " + summary.report)
}
