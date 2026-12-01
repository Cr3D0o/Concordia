import Darwin
import ElvoraCore
import Foundation

// MARK: - Backend and archives

func backendUnwrap(context: Context) throws -> CLIOutcome {
    try requireArguments(context, 2, "backend unwrap-self needs an input SELF and an output file")
    let input = URL(fileURLWithPath: (context.arguments[0] as NSString).expandingTildeInPath)
    let output = URL(fileURLWithPath: (context.arguments[1] as NSString).expandingTildeInPath)
    try requireReadableFile(input)
    guard !FileManager.default.fileExists(atPath: output.path) else { throw CLIError.invalidArguments("The output already exists: \(output.path)") }
    try requireConfirmation(context, "Unwrap \(input.lastPathComponent) to \(output.path)")
    do {
        let size = try RustBackend.unwrapSelf(input, to: output)
        return CLIOutcome(data: ["input": input.path, "output": output.path, "bytes": size], human: "Wrote \(output.path), \(size) bytes")
    } catch {
        throw CLIError("BACKEND_FAILED", (error as? LocalizedError)?.errorDescription ?? String(describing: error), exit: 1)
    }
}

func backendCheck(context: Context) throws -> CLIOutcome {
    try requireArguments(context, 1, "backend check-self needs a file")
    let input = URL(fileURLWithPath: (context.arguments[0] as NSString).expandingTildeInPath)
    try requireReadableFile(input)
    let size = (try? input.resourceValues(forKeys: [.fileSizeKey]))?.fileSize ?? 0
    let handle = try FileHandle(forReadingFrom: input)
    defer { try? handle.close() }
    let head = handle.readData(ofLength: 4)
    let magic = head.count == 4 ? head.withUnsafeBytes { $0.loadUnaligned(as: UInt32.self) } : 0
    let elf = head == Data([0x7F, 0x45, 0x4C, 0x46])
    let selfContainer = SelfUnwrap.isContainer(input)
    let data: [String: Any] = ["file": input.path, "bytes": size, "magic": String(format: "0x%08x", magic), "elf": elf, "self_container": selfContainer,
                               "type": elf ? "elf" : selfContainer ? "self" : "unknown"]
    return CLIOutcome(data: data, human: "\(input.path): \(elf ? "ELF" : selfContainer ? "SELF" : "unrecognised"), \(size) bytes")
}

func backendPlan(context: Context) throws -> CLIOutcome {
    try requireArguments(context, 1, "backend plan needs an archive")
    let input = URL(fileURLWithPath: (context.arguments[0] as NSString).expandingTildeInPath)
    try requireReadableFile(input)
    do {
        let plan = try RustBackend.plan(input)
        let data: [String: Any] = ["archive": input.path, "files": plan.files, "size": plan.size, "strip": plan.strip,
                                   "looks_like_game": plan.looksLikeGame, "refused": plan.refused, "title_id": plan.titleID ?? NSNull(),
                                   "version": plan.version ?? NSNull(), "problem": plan.problem?.rawValue ?? NSNull(), "title": plan.titleName ?? NSNull(),
                                   "icon_bytes": plan.icon?.count ?? 0]
        return CLIOutcome(data: data, human: "\(input.lastPathComponent): \(plan.files) file(s), \(byteText(plan.size)), \(plan.looksLikeGame ? "game dump" : "archive")")
    } catch {
        throw CLIError("BACKEND_FAILED", (error as? LocalizedError)?.errorDescription ?? String(describing: error), exit: 1)
    }
}

func backendUnpack(context: Context) throws -> CLIOutcome {
    try requireArguments(context, 2, "backend unpack needs an archive and a destination folder")
    let input = URL(fileURLWithPath: (context.arguments[0] as NSString).expandingTildeInPath)
    let output = URL(fileURLWithPath: (context.arguments[1] as NSString).expandingTildeInPath)
    try requireReadableFile(input)
    guard !FileManager.default.fileExists(atPath: output.path) else { throw CLIError.invalidArguments("The destination already exists: \(output.path)") }
    try requireConfirmation(context, "Unpack \(input.lastPathComponent) into \(output.path)")
    let operation = OperationsStore.shared.begin(type: "unpack", output: output.path)
    let flag = LockedFlag()
    let timeout = context.options.timeout ?? 0
    if timeout > 0 { DispatchQueue.global().asyncAfter(deadline: .now() + timeout) { flag.set() } }
    do {
        try RustBackend.unpack(input, into: output, progress: { done, total in
            _ = OperationsStore.shared.update(operation.id) { value in
                value.stage = "unpack"; value.fraction = total > 0 ? Double(done) / Double(total) : nil
            }
        }, cancelled: { flag.isSet })
        OperationsStore.shared.finish(operation.id, status: "completed", exit: 0, stage: "finish", message: "unpacked", output: output.path)
        return CLIOutcome(data: ["archive": input.path as String, "output": output.path as String, "operation": OperationsStore.shared.find(operation.id)?.object ?? NSNull()],
                          human: "Unpacked \(input.lastPathComponent) into \(output.path)")
    } catch {
        let message = (error as? LocalizedError)?.errorDescription ?? String(describing: error)
        OperationsStore.shared.finish(operation.id, status: "failed", exit: flag.isSet ? 7 : 1, stage: "failed", message: message, error: flag.isSet ? "TIMEOUT" : "UNPACK_FAILED")
        if error is RustBackend.Cancelled || flag.isSet { throw CLIError.timeout(message) }
        throw CLIError("UNPACK_FAILED", message, exit: 1, details: ["operation_id": operation.id])
    }
}

func backendPatches(context: Context, writeResolution: Bool) throws -> CLIOutcome {
    let count = writeResolution ? 3 : 2
    try requireArguments(context, count, writeResolution ? "backend write-resolution needs patches, eboot and a resolution" : "backend apply-patches needs patches and an eboot")
    let patches = URL(fileURLWithPath: (context.arguments[0] as NSString).expandingTildeInPath)
    let eboot = URL(fileURLWithPath: (context.arguments[1] as NSString).expandingTildeInPath)
    try requireReadableFile(patches); try requireReadableFile(eboot)
    try requireConfirmation(context, writeResolution ? "Write a resolution into \(eboot.path)" : "Apply patches to \(eboot.path)")
    do {
        if writeResolution {
            let resolution = context.arguments[2]
            guard resolution.range(of: #"^\\d{2,5}x\\d{2,5}$"#, options: .regularExpression) != nil else { throw CLIError.invalidArguments("resolution must look like 1920x1080") }
            try RustBackend.writeResolution(resolution, patches: patches, to: eboot)
            return CLIOutcome(data: ["eboot": eboot.path, "resolution": resolution, "written": true], human: "Wrote \(resolution) into \(eboot.path)")
        }
        let applied = try RustBackend.applyPatches(patches, to: eboot)
        return CLIOutcome(data: ["eboot": eboot.path, "patches": applied.map { ["name": $0.0, "state": $0.1] }],
                          human: applied.map { "\($0.0): \($0.1)" }.joined(separator: "\n"))
    } catch {
        throw CLIError("BACKEND_FAILED", (error as? LocalizedError)?.errorDescription ?? String(describing: error), exit: 1)
    }
}

func backendResolutionOffsets(context: Context) throws -> CLIOutcome {
    try requireArguments(context, 2, "backend resolution-offsets needs patches and an eboot")
    let patches = URL(fileURLWithPath: (context.arguments[0] as NSString).expandingTildeInPath)
    let eboot = URL(fileURLWithPath: (context.arguments[1] as NSString).expandingTildeInPath)
    try requireReadableFile(patches); try requireReadableFile(eboot)
    do {
        guard let offsets = try RustBackend.resolutionOffsets(patches, in: eboot) else {
            return CLIOutcome(data: ["matches": false], human: "The patches do not match this eboot.", exit: 6)
        }
        return CLIOutcome(data: ["matches": true, "width": offsets.width, "height": offsets.height], human: "width offset \(offsets.width), height offset \(offsets.height)")
    } catch {
        throw CLIError("BACKEND_FAILED", (error as? LocalizedError)?.errorDescription ?? String(describing: error), exit: 1)
    }
}

func backendPakList(context: Context) throws -> CLIOutcome {
    try requireArguments(context, 1, "backend pak-list needs a pak file")
    let input = URL(fileURLWithPath: (context.arguments[0] as NSString).expandingTildeInPath)
    try requireReadableFile(input)
    do {
        let data = try RustBackend.pakList(input)
        guard data.count <= 8 * 1024 * 1024 else { throw CLIError("OUTPUT_TOO_LARGE", "The pak listing is larger than 8 MiB; inspect the archive outside the CLI.", exit: 1) }
        let object = (try? JSONSerialization.jsonObject(with: data)) ?? ["raw": String(decoding: data.prefix(10000), as: UTF8.self)]
        return CLIOutcome(data: ["pak": input.path, "listing": object], human: String(decoding: data.prefix(100000), as: UTF8.self))
    } catch {
        throw CLIError("BACKEND_FAILED", (error as? LocalizedError)?.errorDescription ?? String(describing: error), exit: 1)
    }
}

func backendPakRead(context: Context) throws -> CLIOutcome {
    try requireArguments(context, 1, "backend pak-read needs a pak file")
    let input = URL(fileURLWithPath: (context.arguments[0] as NSString).expandingTildeInPath)
    try requireReadableFile(input)
    guard let path = context.options.value("path") else { throw CLIError.invalidArguments("backend pak-read needs --path <entry>") }
    guard context.options.value("output") == nil || context.options.value("file") == nil else { throw CLIError.invalidArguments("use either --output or --file, not both") }
    do {
        let data = try RustBackend.pakRead(input, path: path)
        guard data.count <= 256 * 1024 * 1024 else { throw CLIError("OUTPUT_TOO_LARGE", "The pak entry is larger than 256 MiB; use the backend directly with a reviewed path.", exit: 1) }
        if let output = context.options.value("output") ?? context.options.value("file") {
            let destination = URL(fileURLWithPath: (output as NSString).expandingTildeInPath)
            guard !FileManager.default.fileExists(atPath: destination.path) else { throw CLIError.invalidArguments("The output already exists: \(destination.path)") }
            try data.write(to: destination, options: .atomic)
            return CLIOutcome(data: ["pak": input.path, "entry": path, "output": destination.path, "bytes": data.count], human: "Wrote \(data.count) bytes to \(destination.path)")
        }
        guard data.count <= 64 * 1024 else { throw CLIError.invalidArguments("This entry is \(data.count) bytes; pass --output <file> for a bounded read") }
        return CLIOutcome(data: ["pak": input.path, "entry": path, "bytes": data.count, "base64": data.base64EncodedString()], human: "\(data.count) bytes: \(data.base64EncodedString())")
    } catch {
        if let error = error as? CLIError { throw error }
        throw CLIError("BACKEND_FAILED", (error as? LocalizedError)?.errorDescription ?? String(describing: error), exit: 1)
    }
}

func requireReadableFile(_ url: URL) throws {
    var isFolder: ObjCBool = false
    guard FileManager.default.fileExists(atPath: url.path, isDirectory: &isFolder), !isFolder.boolValue else {
        throw CLIError.notFound("File not found: \(url.path)")
    }
    guard FileManager.default.isReadableFile(atPath: url.path) else { throw CLIError.permission("The file cannot be read: \(url.path)") }
}

// MARK: - Controllers

func controllerStatus() throws -> CLIOutcome {
    guard let gui = controlSnapshot() else {
        return CLIOutcome(data: ["available": false, "devices": [], "reason": "Elvora is not running; controller discovery belongs to it."],
                          human: "Elvora is not running; controller state is unavailable.")
    }
    let data: [String: Any] = ["available": true, "devices": gui.controllers.map(jsonObject), "count": gui.controllers.count]
    return CLIOutcome(data: data, human: gui.controllers.isEmpty ? "No controllers connected." : gui.controllers.map { "\($0.name) · \($0.connection) · battery \($0.batteryPercent.map { "\($0)%" } ?? "unknown")" }.joined(separator: "\n"))
}

func controllerInspect(context: Context) throws -> CLIOutcome {
    try requireArguments(context, 1, "controller inspect needs a device ID or name")
    guard let gui = controlSnapshot() else { throw CLIError.appUnavailable("Elvora is not running.") }
    guard let pad = gui.controllers.first(where: { $0.id == context.arguments[0] || $0.name == context.arguments[0] }) else {
        throw CLIError.notFound("Controller not found: \(context.arguments[0])")
    }
    return CLIOutcome(data: jsonObject(pad) as? [String: Any] ?? [:], human: "\(pad.name) · \(pad.kind) · \(pad.connection) · driver \(pad.driver)")
}

func controllerSessions() throws -> CLIOutcome {
    return CLIOutcome(data: ["sessions": [], "available": false, "reason": "The launcher exposes connected controllers but not remote-controller session credentials. Pairing and session secrets stay in the GUI/RemoteServer."],
                      human: "No remote-controller sessions are exposed by the CLI.")
}

// MARK: - Archives

func archivesList(context: Context) throws -> CLIOutcome {
    let roots: [URL]
    if let directory = context.options.value("directory") {
        let folder = URL(fileURLWithPath: (directory as NSString).expandingTildeInPath).standardizedFileURL
        var isFolder: ObjCBool = false
        guard FileManager.default.fileExists(atPath: folder.path, isDirectory: &isFolder), isFolder.boolValue else {
            throw CLIError.notFound("Not a folder: \(folder.path)")
        }
        guard FileManager.default.isReadableFile(atPath: folder.path) else {
            throw CLIError.permission("The folder cannot be read: \(folder.path)")
        }
        roots = [folder]
    } else {
        roots = ElvoraPreferences.libraryFolders().map { URL(fileURLWithPath: $0) }
    }
    let archives = GameArchives.find(roots)
    let limit = min(500, max(1, context.options.int("limit") ?? 200))
    var rows: [[String: Any]] = []
    for archive in archives.prefix(limit) {
        var row: [String: Any] = ["path": archive.url.path, "name": archive.url.lastPathComponent, "bytes": archive.size]
        if let plan = try? GameArchives.plan(archive.url) {
            row["files"] = plan.files; row["looks_like_game"] = plan.looksLikeGame; row["title_id"] = plan.titleID ?? NSNull(); row["problem"] = plan.problem?.rawValue ?? NSNull()
        }
        rows.append(row)
    }
    return CLIOutcome(data: ["archives": rows, "total": archives.count, "returned": rows.count], human: rows.map { "\($0["name"]!) · \(byteText(Int64($0["bytes"] as? Int ?? 0))) · \($0["looks_like_game"] as? Bool == true ? "game" : "archive")" }.joined(separator: "\n"))
}

func archivesInspect(context: Context) throws -> CLIOutcome {
    try requireArguments(context, 1, "archives inspect needs an archive path")
    let url = URL(fileURLWithPath: (context.arguments[0] as NSString).expandingTildeInPath)
    try requireReadableFile(url)
    do {
        let plan = try GameArchives.plan(url)
        let data: [String: Any] = ["path": url.path, "files": plan.files, "size": plan.size, "strip": plan.strip, "looks_like_game": plan.looksLikeGame,
                                   "refused": plan.refused, "title_id": plan.titleID ?? NSNull(), "version": plan.version ?? NSNull(), "problem": plan.problem?.rawValue ?? NSNull()]
        return CLIOutcome(data: data, human: "\(url.lastPathComponent): \(plan.files) file(s), strip \(plan.strip.isEmpty ? "none" : plan.strip), refused \(plan.refused.count)")
    } catch {
        throw CLIError("ARCHIVE_FAILED", (error as? LocalizedError)?.errorDescription ?? String(describing: error), exit: 1)
    }
}

func archivesUnpack(context: Context) throws -> CLIOutcome {
    try requireArguments(context, 1, "archives unpack needs an archive")
    let url = URL(fileURLWithPath: (context.arguments[0] as NSString).expandingTildeInPath)
    try requireReadableFile(url)
    let plan: ArchivePlan
    do { plan = try GameArchives.plan(url) } catch { throw CLIError("ARCHIVE_FAILED", error.localizedDescription, exit: 1) }
    guard plan.refused.isEmpty else { throw CLIError.compatibility("The archive has unsafe paths: \(plan.refused.joined(separator: ", "))") }
    let targetPath = context.arguments.count > 1 ? context.arguments[1] : context.options.value("into")
    let target = targetPath.map { URL(fileURLWithPath: ($0 as NSString).expandingTildeInPath) } ?? url.deletingPathExtension()
    guard !FileManager.default.fileExists(atPath: target.path) else { throw CLIError.invalidArguments("The destination already exists: \(target.path)") }
    try requireConfirmation(context, "Unpack \(url.lastPathComponent) into \(target.path)")
    let operation = OperationsStore.shared.begin(type: "unpack", output: target.path)
    let flag = LockedFlag()
    let timeout = context.options.timeout ?? 0
    if timeout > 0 { DispatchQueue.global().asyncAfter(deadline: .now() + timeout) { flag.set() } }
    do {
        try GameArchives.unpackSync(url, into: target, progress: { done, total in
            _ = OperationsStore.shared.update(operation.id) { value in value.stage = "unpack"; value.fraction = total > 0 ? Double(done) / Double(total) : nil }
        }, cancelled: { flag.isSet })
        OperationsStore.shared.finish(operation.id, status: "completed", exit: 0, stage: "finish", message: "unpacked", output: target.path)
        return CLIOutcome(data: ["archive": url.path as String, "output": target.path as String, "operation": OperationsStore.shared.find(operation.id)?.object ?? NSNull()],
                          human: "Unpacked \(url.lastPathComponent) into \(target.path)")
    } catch {
        let message = (error as? LocalizedError)?.errorDescription ?? String(describing: error)
        OperationsStore.shared.finish(operation.id, status: "failed", exit: flag.isSet ? 7 : 1, stage: "failed", message: message, error: flag.isSet ? "TIMEOUT" : "UNPACK_FAILED")
        if flag.isSet { throw CLIError.timeout(message) }
        if error is UnpackCancelled { throw CLIError.cancelled(message) }
        throw CLIError("UNPACK_FAILED", message, exit: 1, details: ["operation_id": operation.id])
    }
}

// MARK: - Updates

func updatesCheck(context: Context) throws -> CLIOutcome {
    if context.options.has("download") { throw CLIError.unsupported("Downloading an update from the CLI is not exposed; use Elvora's update panel, which verifies the signed release.") }
    let channel = (context.options.value("channel") ?? "stable").lowercased()
    guard let channel = Updates.Channel(rawValue: channel) else { throw CLIError.invalidArguments("channel must be stable or nightly") }
    // Update checks describe an Elvora app bundle, not the standalone CLI. Never report a made-up
    // "not_installed is current" success when no app exists (or when the CLI is unbundled).
    guard let app = appBundle() else {
        throw CLIError.appUnavailable("No Elvora app bundle is installed; update checks apply to the app. This CLI is version \(ElvoraCLI.version).")
    }
    let current = appVersion(of: app)
    final class Box: @unchecked Sendable { var value: Updates.Lookup = .failed }
    let box = Box()
    let done = DispatchSemaphore(value: 0)
    Task { box.value = await Updates.lookup(current: current, channel: channel); done.signal() }
    guard done.wait(timeout: .now() + (context.options.timeout ?? 30)) == .success else { throw CLIError.timeout("the update check timed out") }
    switch box.value {
    case .failed:
        throw CLIError("UPDATE_CHECK_FAILED", "GitHub could not be reached or returned no usable release.", exit: 1, details: ["channel": channel.rawValue])
    case .current:
        return CLIOutcome(data: ["current": current, "channel": channel.rawValue, "update": NSNull(), "app_bundle": app.path],
                          human: "Elvora \(current) is current on \(channel.rawValue).")
    case .newer(let release):
        let data: [String: Any] = ["current": current, "channel": channel.rawValue, "tag": release.tag, "version": release.version,
                                   "page": release.page.absoluteString, "download": release.download?.absoluteString ?? NSNull(), "bytes": release.size ?? NSNull(),
                                   "prerelease": release.prerelease, "signed": release.signature != nil, "app_bundle": app.path]
        return CLIOutcome(data: data, human: "Elvora \(release.version) is available on \(channel.rawValue): \(release.page.absoluteString)")
    }
}

// MARK: - Self-test and tests

func selfTest(context: Context) throws -> CLIOutcome {
    var checks: [[String: Any]] = []
    func check(_ name: String, _ ok: Bool, _ detail: String, critical: Bool = false) {
        checks.append(["check": name, "ok": ok, "critical": critical, "detail": detail])
    }
    check("command_registry", CLICommandSpec.specs.count >= 30, "\(CLICommandSpec.specs.count) commands")
    check("preferences", ElvoraPreferences.dictionary() != nil || ElvoraPreferences.data() == nil, "\(ElvoraPreferences.key)")
    check("application_bundle", ownAppBundle() != nil, ownAppBundle()?.path ?? "standalone CLI (no app bundle)", critical: false)
    check("logs_folder", FileManager.default.fileExists(atPath: GameLog.folder.path) || FileManager.default.isWritableFile(atPath: GameLog.folder.deletingLastPathComponent().path), GameLog.folder.path)
    check("rust_backend", RustBackend.locate() != nil, RustBackend.locate()?.path ?? "not found", critical: true)
    check("toolkit", Toolkit.locate() != nil, Toolkit.locate()?.version ?? "not found")
    check("engine", ArcaneEngine.locate() != nil, ArcaneEngine.version ?? "not found", critical: true)
    if ArcaneEngine.locate() != nil {
        do {
            let hello = try engineHello()
            check("engine_hello", true, "\((hello["engine"] as? [String: Any])?["version"] as? String ?? "unknown")", critical: true)
        } catch { check("engine_hello", false, error.localizedDescription, critical: true) }
    }
    let gui = controlSnapshot()
    check("control_channel", gui != nil, gui == nil ? "GUI closed; headless commands still work" : "connected")
    let failed = checks.filter { $0["critical"] as? Bool == true && $0["ok"] as? Bool == false }
    let warnings = checks.filter { $0["critical"] as? Bool != true && $0["ok"] as? Bool == false }
    let data: [String: Any] = ["passed": failed.isEmpty, "checks": checks, "failed": failed.count, "warnings": warnings.count]
    let human = checks.map { "[\($0["ok"] as? Bool == true ? "ok" : ($0["critical"] as? Bool == true ? "fail" : "warn"))] \($0["check"]!): \($0["detail"]!)" }.joined(separator: "\n")
    return CLIOutcome(data: data, human: human, exit: failed.isEmpty ? 0 : 1)
}

func runTests(context: Context) throws -> CLIOutcome {
    guard let root = sourceRoot() else { throw CLIError("SOURCE_UNAVAILABLE", "Run this from the Elvora source checkout.", exit: 9) }
    let kind = context.command.replacingOccurrences(of: "test ", with: "")
    var commands: [(String, URL, [String], URL)] = []
    let swift = URL(fileURLWithPath: "/usr/bin/swift")
    let cargo = URL(fileURLWithPath: "/usr/bin/env")
    switch kind {
    case "core": commands.append(("swift core tests", swift, ["test", "--filter", "ElvoraCoreTests"], root))
    case "backend": commands.append(("cargo backend tests", cargo, ["cargo", "test", "--manifest-path", "rust/Cargo.toml"], root))
    case "engine": commands.append(("cargo engine tests", cargo, ["cargo", "test", "--manifest-path", "rust/Cargo.toml", "-p", "arcane"], root))
    case "game-library": commands.append(("swift game-library tests", swift, ["test", "--filter", "GameLibrary"], root))
    case "all":
        commands.append(("swift tests", swift, ["test"], root))
        commands.append(("cargo tests", cargo, ["cargo", "test", "--manifest-path", "rust/Cargo.toml"], root))
    default: throw CLIError.unsupported("Unknown test group: \(kind)")
    }
    var results: [[String: Any]] = []
    var anyFailed = false
    for (name, executable, arguments, cwd) in commands {
        let result = try runProcess(executable, arguments, cwd: cwd, timeout: context.options.timeout ?? 600)
        let out = String(decoding: result.stdout, as: UTF8.self)
        let err = result.stderr
        let passed = result.status == 0
        anyFailed = anyFailed || !passed
        results.append(["name": name, "command": ([executable.path] + arguments).joined(separator: " "), "exit_code": result.status, "passed": passed,
                        "stdout_tail": String(out.suffix(12000)), "stderr_tail": String(err.suffix(12000)), "timed_out": result.timedOut])
    }
    let data: [String: Any] = ["passed": !anyFailed, "groups": results]
    let human = results.map { "\($0["name"]!) \($0["passed"] as? Bool == true ? "passed" : "FAILED") (exit \($0["exit_code"]!))\n" + String(($0["stdout_tail"] as? String ?? "").suffix(3000)) }.joined(separator: "\n\n")
    return CLIOutcome(data: data, human: human, exit: anyFailed ? 1 : 0)
}

func simulation(context: Context) throws -> CLIOutcome {
    guard context.options.has("run") else {
        let data: [String: Any] = ["simulation_only": true, "real_game_launch": false,
                                   "description": "The legacy `elvora-tool remote` server can show a game library and pretend to launch games for interface testing. It does not execute a game.",
                                   "run": "elvora test simulation --run [--games <folder>] [--port <port>] [--hidden]"]
        return CLIOutcome(data: data, human: "SIMULATION ONLY — the remote server's launches are pretend and never execute a game. Pass --run to start it.")
    }
    let tool = Bundle.main.executableURL?.deletingLastPathComponent().appendingPathComponent("elvora-tool") ?? URL(fileURLWithPath: "elvora-tool")
    guard FileManager.default.isExecutableFile(atPath: tool.path) else {
        throw CLIError.notFound("elvora-tool was not found beside this command: \(tool.path)")
    }
    var arguments = ["remote"]
    if let games = context.options.value("games") { arguments += ["--games", games] }
    if let port = context.options.value("port") { arguments += ["--port", port] }
    if let devices = context.options.value("devices") { arguments += ["--devices", devices] }
    if context.options.has("hidden") { arguments.append("--hidden") }
    if context.options.has("allow-all") { arguments.append("--allow-all") }
    FileHandle.standardError.write(Data("SIMULATION ONLY: `elvora-tool remote` pretends to launch games; no game is executed.\n".utf8))
    let process = Process()
    process.executableURL = tool
    process.arguments = arguments
    process.standardOutput = FileHandle.standardOutput
    process.standardError = FileHandle.standardError
    try process.run()
    process.waitUntilExit()
    return CLIOutcome(data: ["simulation_only": true, "exit_code": process.terminationStatus], human: "Simulation server stopped (exit \(process.terminationStatus)).", exit: process.terminationStatus == 0 ? 0 : 1)
}