@testable import ElvoraCore
import XCTest

final class PerformanceLabTests: XCTestCase {
    private func sample(_ frame: Double, gpu: Double = 8, memory: Double = 2_000) -> PerformanceSample {
        PerformanceSample(frameTimeMS: frame, cpuMS: 5, gpuMS: gpu, cpuPercent: 40,
                          residentMB: memory, swapMB: 0, diskReadMB: 1, shaderCompileMS: 0,
                          framesDelivered: 1, cacheHits: 9, cacheMisses: 1)
    }

    private func run(frame: Double, profile: String = "vx", source: PerformanceSource = .realGTAVI,
                     scene: String = "same", samples: Int = 120, warmup: Double = 0,
                     atSeconds: Double = 0) -> PerformanceRun {
        PerformanceRun(fingerprint: PerformanceFingerprint(
            engine: .vx, titleID: "PPSA00001", gameBuild: "1.0", scene: scene,
            input: "menu", machine: "Mac14,2", os: "macOS 14"),
            profile: profile, source: source, warmupSeconds: warmup,
            samples: (0..<samples).map { _ in
                PerformanceSample(atSeconds: atSeconds, frameTimeMS: frame, cpuMS: 5, gpuMS: 8,
                                  cpuPercent: 40, residentMB: 2_000, diskReadMB: 1,
                                  framesDelivered: 1, cacheHits: 9, cacheMisses: 1)
            },
            provenance: PerformanceProvenance(captureID: "test-\(UUID().uuidString)", engine: .vx,
                                               method: "fixture", sampleIntervalSeconds: 1,
                                               frameMetricsAvailable: true))
    }

    private func runs(frame: Double, profile: String = "vx", source: PerformanceSource = .realGTAVI,
                      scene: String = "same", samples: Int = 120) -> [PerformanceRun] {
        (0..<PerformanceLab.minimumComparableRuns).map { _ in
            run(frame: frame, profile: profile, source: source, scene: scene, samples: samples)
        }
    }

    func testTheCatalogueNamesEveryTechniqueWithoutDuplicates() {
        XCTAssertEqual(PerformanceLab.techniques.count, 50)
        XCTAssertEqual(Set(PerformanceLab.techniques).count, 50)
        XCTAssertEqual(Set(PerformanceLab.techniques.map(\.category)), Set(PerformanceCategory.allCases))
        XCTAssertEqual(PerformanceTechnique.framePacing.gate, .modelled)
        XCTAssertEqual(PerformanceTechnique.cpuToGPU.gate, .blockedNoFramePath)
        XCTAssertEqual(PerformanceTechnique.beforeAfter.gate, .needsRealRun)
    }

    func testAmdahlClampsAndReachesTheExpectedBounds() {
        let model = AmdahlModel(serialFraction: 0.25)
        XCTAssertEqual(model.maximumSpeedup, 4, accuracy: 0.0001)
        XCTAssertEqual(model.speedup(parallelWidth: 4), 1 / (0.25 + 0.75 / 4), accuracy: 0.0001)
        XCTAssertEqual(AmdahlModel(serialFraction: 1).maximumSpeedup, 1)
        XCTAssertEqual(AmdahlModel(serialFraction: -1).serialFraction, 0)
        XCTAssertEqual(AmdahlModel(serialFraction: 2).serialFraction, 1)
    }

    func testComplexityAndWorkloadModelsExposeTheirAssumptions() {
        let quadratic = ComplexityModel(baseOperations: 2, growth: .quadratic)
        XCTAssertEqual(quadratic.operations(at: 3), 18, accuracy: 0.0001)
        XCTAssertEqual(quadratic.workRatio(from: 1, to: 2), 4, accuracy: 0.0001)
        let workload = WorkloadModel(cpuMS: 8, gpuMS: 12, memoryMB: 4_000)
        XCTAssertEqual(workload.serialMS, 20, accuracy: 0.0001)
        XCTAssertEqual(workload.overlapUpperBoundMS, 12, accuracy: 0.0001)
        XCTAssertEqual(workload.limiter, "GPU")
        XCTAssertTrue(workload.fits(availableMB: 5_000))
        XCTAssertFalse(workload.fits(availableMB: 3_999))
    }

    func testCostModelRefusesToCallAZeroSavingAWin() {
        let model = CostModel(baselineMS: 100, optimisedMS: 90, oneTimeCostMS: 50)
        XCTAssertEqual(model.perRunSavingMS, 10)
        XCTAssertEqual(try XCTUnwrap(model.breakEvenRuns), 5)
        XCTAssertEqual(model.netSavingMS(runs: 5), 0)
        XCTAssertEqual(model.netSavingMS(runs: 6), 10)
        XCTAssertNil(CostModel(baselineMS: 10, optimisedMS: 20, oneTimeCostMS: 1).breakEvenRuns)
    }

    func testDependencyGraphFindsTheCriticalPathAndWidth() throws {
        let graph = DependencyGraph(
            nodes: [.init(id: "load", cost: 3), .init(id: "decode", cost: 5),
                    .init(id: "upload", cost: 2), .init(id: "draw", cost: 4)],
            prerequisites: ["decode": ["load"], "upload": ["load"], "draw": ["decode", "upload"]])
        XCTAssertEqual(try graph.topologicalOrder(), ["load", "decode", "upload", "draw"])
        XCTAssertEqual(try graph.criticalPath(), .init(nodes: ["load", "decode", "draw"], cost: 12))
        XCTAssertEqual(try graph.maximumReadyWidth(), 2)
        let cycle = DependencyGraph(nodes: [.init(id: "a", cost: 1), .init(id: "b", cost: 1)],
                                    prerequisites: ["a": ["b"], "b": ["a"]])
        XCTAssertThrowsError(try cycle.criticalPath()) { error in
            XCTAssertEqual(error as? DependencyGraph.GraphError, .cycle("a"))
        }
    }

    func testFramePacingReportsJitterAndLatency() {
        let pacing = FramePacingModel(intervalsMS: [16, 16, 16, 32])
        XCTAssertEqual(pacing.meanMS, 20, accuracy: 0.0001)
        XCTAssertEqual(pacing.p99MS, 32, accuracy: 0.0001)
        XCTAssertGreaterThan(pacing.jitterMS, 0)
        XCTAssertEqual(pacing.estimatedLatencyMS, 40, accuracy: 0.0001)
        XCTAssertFalse(pacing.isStable)
        XCTAssertTrue(FramePacingModel(intervalsMS: Array(repeating: 16, count: 20)).isStable)
    }

    func testMemoryCacheAndVisibilityModelsAreBounded() {
        let memory = MemoryBudgetModel(physicalMB: 8_192, reservedMB: 2_048, gpuBudgetMB: 1_024)
        XCTAssertEqual(memory.availableForWorkingSetMB, 5_120)
        XCTAssertTrue(memory.fits(workingSetMB: 5_120))
        XCTAssertFalse(memory.fits(workingSetMB: 5_121))

        let cache = CacheModel(hits: 9, misses: 1)
        XCTAssertEqual(cache.hitRate, 0.9, accuracy: 0.0001)
        XCTAssertEqual(cache.effectiveLatencyMS(hitMS: 2, missMS: 20), 3.8, accuracy: 0.0001)

        XCTAssertEqual(VisibilityModel.priority(visible: false, distance: 1, screenArea: 10, maximumDistance: 100), 0)
        XCTAssertGreaterThan(VisibilityModel.priority(visible: true, distance: 10, screenArea: 10, maximumDistance: 100),
                             VisibilityModel.priority(visible: true, distance: 80, screenArea: 10, maximumDistance: 100))
        XCTAssertTrue(VisibilityModel.shouldStream(visible: true, distance: 10, screenArea: 10, maximumDistance: 100, budget: 1))
    }

    func testSummaryUsesPercentilesAndOnePercentLow() throws {
        let summary = try XCTUnwrap(PerformanceSummary(samples: [
            sample(10), sample(10), sample(10), sample(10), sample(100),
        ]))
        XCTAssertEqual(summary.sampleCount, 5)
        XCTAssertEqual(summary.p50FrameMS, 10)
        XCTAssertEqual(summary.p99FrameMS, 100)
        XCTAssertEqual(summary.meanFrameMS, 28)
        XCTAssertEqual(summary.onePercentLowFPS, 10, accuracy: 0.0001)
        XCTAssertEqual(summary.cacheHitRate, 0.9, accuracy: 0.0001)
    }

    func testComparisonNeedsRealComparableRuns() throws {
        let before = runs(frame: 20, profile: "checkout")
        let after = runs(frame: 18)
        let comparison = try XCTUnwrap(PerformanceLab.compare(before: before, after: after))
        XCTAssertEqual(comparison.verdict, .improvement)
        XCTAssertEqual(comparison.frameTimeDeltaPercent, -10, accuracy: 0.0001)
        XCTAssertTrue(comparison.isClaimable)
        XCTAssertEqual(comparison.beforeRuns, 3)
        XCTAssertEqual(comparison.afterRuns, 3)

        let synthetic = try XCTUnwrap(PerformanceLab.compare(
            before: runs(frame: 20, profile: "checkout", source: .synthetic), after: after))
        XCTAssertEqual(synthetic.verdict, .inconclusive)
        XCTAssertTrue(synthetic.reasons.contains("not a real GTA VI run"))

        let differentScene = try XCTUnwrap(PerformanceLab.compare(
            before: before, after: runs(frame: 18, scene: "other")))
        XCTAssertEqual(differentScene.verdict, .inconclusive)
        XCTAssertTrue(differentScene.reasons.contains("fingerprint differs"))

        let sameProfile = try XCTUnwrap(PerformanceLab.compare(
            before: runs(frame: 20), after: runs(frame: 18, profile: "vx")))
        XCTAssertEqual(sameProfile.verdict, .inconclusive)
        XCTAssertTrue(sameProfile.reasons.contains("same profile on both sides"))

        let single = try XCTUnwrap(PerformanceLab.compare(
            before: [run(frame: 20, profile: "checkout")], after: after))
        XCTAssertEqual(single.verdict, .inconclusive)
        XCTAssertTrue(single.reasons.contains("fewer than 3 runs per profile"))

        let unproven = PerformanceRun(fingerprint: try XCTUnwrap(before.first?.fingerprint),
                                      profile: "checkout", source: .realGTAVI,
                                      samples: Array(repeating: sample(20), count: 120))
        let missing = try XCTUnwrap(PerformanceLab.compare(
            before: [unproven, unproven, unproven], after: after))
        XCTAssertEqual(missing.verdict, .inconclusive)
        XCTAssertTrue(missing.reasons.contains("missing Elvora capture provenance"))
    }

    func testComparisonCanBeGivenASmallerMinimumForFixtures() throws {
        let before = runs(frame: 20, profile: "checkout", samples: 3)
        let after = runs(frame: 18, samples: 3)
        let comparison = try XCTUnwrap(PerformanceLab.compare(before: before, after: after, minimumSamples: 3))
        XCTAssertEqual(comparison.verdict, .improvement)
    }

    func testWarmupSamplesAreExcludedFromTheSummary() throws {
        let samples = [PerformanceSample(atSeconds: 0, frameTimeMS: 100),
                       PerformanceSample(atSeconds: 1, frameTimeMS: 20),
                       PerformanceSample(atSeconds: 2, frameTimeMS: 20)]
        let run = PerformanceRun(fingerprint: PerformanceFingerprint(
            engine: .vx, titleID: "PPSA00001", gameBuild: "1.0", scene: "same", input: "menu",
            machine: "Mac14,2", os: "macOS 14"), profile: "vx", source: .realGTAVI,
            warmupSeconds: 1, samples: samples)
        let summary = try XCTUnwrap(run.summary)
        XCTAssertEqual(summary.sampleCount, 2)
        XCTAssertEqual(summary.meanFrameMS, 20, accuracy: 0.0001)
    }

    func testStoreRoundTripsAndIgnoresCorruptFiles() throws {
        let folder = FileManager.default.temporaryDirectory.appendingPathComponent("elvora-perf-\(UUID().uuidString)")
        defer { try? FileManager.default.removeItem(at: folder) }
        let store = PerformanceStore(folder: folder)
        let original = run(frame: 20)
        try store.save(original)
        let loaded = try store.load()
        XCTAssertEqual(loaded.count, 1)
        XCTAssertEqual(loaded.first?.id, original.id)
        XCTAssertEqual(loaded.first?.fingerprint, original.fingerprint)
        XCTAssertEqual(loaded.first?.profile, original.profile)
        XCTAssertEqual(loaded.first?.source, original.source)
        XCTAssertEqual(loaded.first?.samples, original.samples)
        try Data("not json".utf8).write(to: folder.appendingPathComponent("broken.json"))
        XCTAssertEqual(try store.load().count, 1)
        XCTAssertEqual(try store.load().first?.id, original.id)
    }

    func testImportCopiesAGeneratedRunIntoTheStore() throws {
        let folder = FileManager.default.temporaryDirectory.appendingPathComponent("elvora-import-\(UUID().uuidString)")
        defer { try? FileManager.default.removeItem(at: folder) }
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        let exported = folder.appendingPathComponent("exported.json")
        let encoder = JSONEncoder()
        encoder.dateEncodingStrategy = .secondsSince1970
        try encoder.encode(run(frame: 20)).write(to: exported)
        let store = PerformanceStore(folder: folder.appendingPathComponent("store"))
        let imported = try store.importRun(from: exported)
        XCTAssertEqual(try store.load().map(\.id), [imported.id])
    }

    func testProcessTreeSumsOnlyTheLaunchDescendants() throws {
        let output = """
        10 1 1.0 1000
        11 10 20.0 2000
        12 11 30.0 3000
        13 1 99.0 9000
        """
        let sample = try XCTUnwrap(PerformanceProcessTree.parse(output, rootPID: 10))
        XCTAssertEqual(sample.cpuPercent, 51, accuracy: 0.0001)
        XCTAssertEqual(sample.residentMB, 6_000 / 1_024, accuracy: 0.0001)
        XCTAssertEqual(sample.processCount, 3)
        XCTAssertNil(PerformanceProcessTree.parse(output, rootPID: 99))
    }

    func testPartialCaptureIsRecordedButCannotBecomeAFrameClaim() throws {
        let provenance = PerformanceProvenance(captureID: "run-token", engine: .vx, method: "ps",
                                                sampleIntervalSeconds: 2,
                                                frameMetricsAvailable: false)
        var capture = PerformanceCapture(fingerprint: PerformanceFingerprint(
            engine: .vx, titleID: "XBOX", gameBuild: "1.0", scene: "live", input: "launcher",
            machine: "Mac14,2", os: "macOS 14"), profile: "checkout-default",
            source: .realGTAVI, provenance: provenance)
        capture.record(atSeconds: 2, cpuPercent: 50, residentMB: 2_000)
        let run = capture.makeRun(notes: "host only")
        XCTAssertEqual(run.samples.count, 1)
        XCTAssertNil(run.summary)
        XCTAssertNil(PerformanceLab.compare(before: [run], after: [run]),
                     "a capture with no frame time cannot produce a frame comparison")
        XCTAssertEqual(run.provenance?.frameMetricsAvailable, false)
    }

    func testLaunchLedgerMintsAndChecksTokens() throws {
        let folder = FileManager.default.temporaryDirectory.appendingPathComponent("elvora-ledger-\(UUID().uuidString)")
        defer { try? FileManager.default.removeItem(at: folder) }
        let ledger = PerformanceLaunchLedger(folder: folder)
        try ledger.record(captureID: "token-1", engine: .vx)
        XCTAssertTrue(ledger.contains("token-1"))
        XCTAssertFalse(ledger.contains("token-2"))
        XCTAssertEqual(ledger.entries().first?.engine, .vx)
    }

    func testARealCaptureWithoutALedgerTokenIsUnverified() throws {
        let before = runs(frame: 20, profile: "checkout")
        var after = runs(frame: 18)
        for index in after.indices {
            after[index].provenance?.method = "vx-process-tree-ps"
            after[index].provenance?.captureID = "not-minted-\(UUID().uuidString)"
        }
        let comparison = try XCTUnwrap(PerformanceLab.compare(before: before, after: after))
        XCTAssertEqual(comparison.verdict, .inconclusive)
        XCTAssertTrue(comparison.reasons.contains("unverified Elvora capture token"))
    }
}
