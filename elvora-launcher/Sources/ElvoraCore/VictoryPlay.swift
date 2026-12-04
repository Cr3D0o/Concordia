import Foundation

/// The clearly labelled non-native play path for an Xbox title: the user's VIctory checkout,
/// started through its own `tools/macos/victory.sh` under CrossOver Wine and Apple's D3DMetal.
/// It never runs the title on the Elvora engine and it never links VIctory into this process.
///
/// The launcher owns the lifecycle around the script: one run at a time, a unique log and quit
/// file outside the checkout, the console/profile choice, graceful stop through
/// `VICTORY_QUIT_FILE`, and the user-facing reading of the runtime's own log lines.
public enum VictoryPlay {
    /// The checkout this user asked the launcher to drive. `VICTORY_ROOT` overrides it; the
    /// vendored tree is a fallback for a source checkout without the external one.
    public static let userCheckout = URL(fileURLWithPath: "/Users/kanishk/Documents/VIctory-macOS", isDirectory: true)

    public static let supportedProfiles = ["16gb", "24gb", "m1max", "m5pro", "m5air-16gb", "fps30", "zerocopy"]

    public struct Plan: Equatable, Sendable {
        public let root: URL
        public let script: URL
        public let wine: URL
        public let game: URL
        public let arguments: [String]
        public let environment: [String: String]
        public let workingDirectory: URL
        public let log: URL
        public let quitFile: URL
        public let lockFile: URL
        public let profile: String
        public let console: String
        /// Identifies this run in the lock, so a delayed handler cannot delete a newer run's lock.
        public let runToken: String
    }

    public struct Session: @unchecked Sendable {
        public let plan: Plan
        public let process: Process
    }

    /// What the runtime's own log says so far. `tail` is the last lines, for a failure.
    public struct Status: Equatable, Sendable {
        public var build: String?
        public var console: String?
        public var titleDLLs: [String] = []
        public var missingDLLs: [String] = []
        public var titleExit: String?
        public var tail: [String] = []

        public var summary: String {
            if let titleExit { return "The title exited (\(titleExit))." }
            if let build {
                let console = console.map { " · \($0)" } ?? ""
                let dlls = titleDLLs.isEmpty ? "" : " · \(titleDLLs.count) title DLL(s)"
                let missing = missingDLLs.isEmpty ? "" : " · missing: \(missingDLLs.joined(separator: ", "))"
                return "build \(build)\(console)\(dlls)\(missing)"
            }
            if !missingDLLs.isEmpty { return "Missing DLLs: \(missingDLLs.joined(separator: ", "))" }
            return "Starting VIctory… (a cold first run can take minutes)"
        }

    }

    public struct StopOutcome: Equatable, Sendable {
        public let forced: Bool
        public let exited: Bool
        public let quitWritten: Bool
        public init(forced: Bool, exited: Bool, quitWritten: Bool) {
            self.forced = forced
            self.exited = exited
            self.quitWritten = quitWritten
        }
    }

    public struct Failure: LocalizedError, Equatable, Sendable {
        public let title: String
        public let message: String
        public init(_ title: String, _ message: String) {
            self.title = title
            self.message = message
        }
        public var errorDescription: String? { "\(title). \(message)" }
    }

    /// The vendored checkout, used only when the external one is absent.
    public static var sourceRoot: URL {
        URL(fileURLWithPath: #filePath)
            .deletingLastPathComponent()
            .deletingLastPathComponent()
            .deletingLastPathComponent()
            .appendingPathComponent("third_party/victory-macos", isDirectory: true)
    }

    /// The checkout's setup.sh, when it is there, for the launcher's explicit setup button.
    public static func setupScript(environment: [String: String] = ProcessInfo.processInfo.environment,
                                   fileManager: FileManager = .default) -> URL? {
        var roots: [URL] = []
        if let path = environment["VICTORY_ROOT"] ?? environment["ELVORA_VICTORY_ROOT"], !path.isEmpty {
            roots.append(URL(fileURLWithPath: (path as NSString).expandingTildeInPath))
        }
        if let path = environment["ELVORA_VICTORY_SCRIPT"], !path.isEmpty {
            roots.append(URL(fileURLWithPath: (path as NSString).expandingTildeInPath)
                .deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent())
        }
        roots.append(userCheckout)
        roots.append(sourceRoot)
        return roots.map { $0.appendingPathComponent("setup.sh") }
            .first { fileManager.isExecutableFile(atPath: $0.path) }
    }

    /// Builds the plan without launching anything. `script`, `log`, `lock` and `quit` exist for
    /// tests and for a caller that keeps those paths elsewhere.
    public static func plan(executable: URL,
                            environment: [String: String] = ProcessInfo.processInfo.environment,
                            script: URL? = nil,
                            log: URL? = nil,
                            lock: URL? = nil,
                            quit: URL? = nil,
                            profile: String? = nil,
                            console: String? = nil,
                            physicalMemory: UInt64? = nil,
                            home: URL? = nil,
                            fileManager: FileManager = .default) throws -> Plan {
        let manager = fileManager
        let home = home ?? manager.homeDirectoryForCurrentUser
        let root = try resolveRoot(environment: environment, explicitScript: script, fileManager: manager)
        let script = script ?? root.appendingPathComponent("tools/macos/victory.sh")
        guard manager.isExecutableFile(atPath: script.path) else {
            throw Failure("VIctory is not set up",
                          "\(script.path) is missing or not executable. Run ./setup.sh in \(root.path).")
        }
        let wine = try resolveWine(root: root, environment: environment, home: home, fileManager: manager)
        try checkD3DMetal(wine: wine, root: root, fileManager: manager)

        guard manager.isReadableFile(atPath: executable.path) else {
            throw Failure("The Xbox title cannot be read",
                          "The executable at \(executable.path) is missing or not readable.")
        }
        let gameFolder = executable.deletingLastPathComponent()
        guard isOutside(executable, root) else {
            throw Failure("The game folder is inside the VIctory checkout",
                          "Move the dump outside \(root.path); VIctory refuses paths below its own repository.")
        }

        var environment = environment
        environment["WINE"] = wine.path
        environment["PATH"] = augmentedPath(environment["PATH"], home: home.path)
        if environment["WINEPREFIX"]?.isEmpty != false {
            environment["WINEPREFIX"] = root.appendingPathComponent("target/wineprefix-play").path
        }
        environment["VICTORY_GAME_DIR"] = gameFolder.path
        let profile = try resolveProfile(profile ?? environment["VICTORY_SET"], root: root, memory: physicalMemory,
                                         fileManager: manager)
        environment["VICTORY_SET"] = profile
        let memory = physicalMemory ?? ProcessInfo.processInfo.physicalMemory
        let console = console ?? (memory < UInt64(32) * 1024 * 1024 * 1024 ? "series-s" : "series-x")
        let quit = quit ?? URL(fileURLWithPath: "/tmp/victory-quit-\(UUID().uuidString)")
        environment["VICTORY_QUIT_FILE"] = quit.path

        let log = log ?? home
            .appendingPathComponent("Library/Logs/Elvora/Victory/run-\(UUID().uuidString).log")
        let lock = lock ?? home
            .appendingPathComponent("Library/Application Support/Elvora/victory-run.lock")

        return Plan(root: root,
                    script: script,
                    wine: wine,
                    game: executable,
                    arguments: ["run", windowsPath(executable), "--console", console, "--execute"],
                    environment: environment,
                    workingDirectory: root,
                    log: log,
                    quitFile: quit,
                    lockFile: lock,
                    profile: profile,
                    console: console,
                    runToken: UUID().uuidString)
    }

    /// Starts the plan's script with its output appended to the run log. The lock is taken here,
    /// before the script can run `wineserver -k` and kill a previous run.
    public static func start(_ plan: Plan, fileManager: FileManager = .default) throws -> Session {
        try acquireLock(plan.lockFile, token: plan.runToken, fileManager: fileManager)
        do {
            if fileManager.fileExists(atPath: plan.quitFile.path) {
                try fileManager.removeItem(at: plan.quitFile)
            }
            try fileManager.createDirectory(at: plan.log.deletingLastPathComponent(),
                                            withIntermediateDirectories: true)
            if !fileManager.fileExists(atPath: plan.log.path) {
                fileManager.createFile(atPath: plan.log.path, contents: nil)
            }
            let log = try FileHandle(forWritingTo: plan.log)
            try log.seekToEnd()

            let process = Process()
            process.executableURL = plan.script
            process.arguments = plan.arguments
            process.environment = plan.environment
            process.currentDirectoryURL = plan.workingDirectory
            process.standardOutput = log
            process.standardError = log
            process.terminationHandler = { _ in
                try? log.close()
                finish(plan, pid: process.processIdentifier)
            }
            do {
                try process.run()
            } catch {
                try? log.close()
                releaseLock(plan)
                throw Failure("VIctory could not start", "\(plan.script.path): \(error.localizedDescription)")
            }
            // From here the lock names the Wine process, so a launcher restart can tell a live
            // run from a stale lock. A process that already exited must not leave a lock behind.
            if process.isRunning {
                writeLock(plan.lockFile, pid: process.processIdentifier, token: plan.runToken)
            } else {
                // The script exited before the child PID could be recorded; this run still owns
                // the lock it just acquired, so remove it rather than leaving a launcher-PID lock.
                releaseLock(plan)
            }
            return Session(plan: plan, process: process)
        } catch {
            releaseLock(plan)
            throw error
        }
    }

    /// Creates `VICTORY_QUIT_FILE`, waits for the run to end, and only then falls back to
    /// `wineserver -k`. The quit file and lock are removed in every case.
    public static func stop(_ session: Session, timeout: TimeInterval = 15,
                            fileManager: FileManager = .default) -> StopOutcome {
        var quitWritten = false
        do {
            try Data().write(to: session.plan.quitFile)
            quitWritten = true
        } catch {
            // The clean path was not available; the caller still gets the forced fallback, but
            // the failure is reported rather than hidden.
        }
        let deadline = Date().addingTimeInterval(timeout)
        while session.process.isRunning, Date() < deadline {
            Thread.sleep(forTimeInterval: 0.1)
        }
        var forced = false
        var treeGone = true
        if session.process.isRunning {
            forced = killWineserver(session.plan)
            treeGone = stopProcessTree(session.process)
        }
        let exited = !session.process.isRunning && treeGone
        // Keep the lock while the old run, or any of its build children, is alive. Releasing it
        // would let the next Play start and run `wineserver -k` against this one.
        if exited {
            finish(session.plan, pid: session.process.processIdentifier)
        }
        return StopOutcome(forced: forced, exited: exited, quitWritten: quitWritten)
    }

    /// The last lines the runtime wrote, parsed into the few markers the launcher shows.
    public static func status(for session: Session, tailLines: Int = 40) -> Status {
        status(log: session.plan.log, tailLines: tailLines)
    }

    public static func status(log: URL, tailLines: Int = 40) -> Status {
        var status = Status()
        let text = readHeadAndTail(log)
        let lines = text.split(separator: "\n", omittingEmptySubsequences: false).map(String.init)
        status.tail = Array(lines.suffix(tailLines))
        for line in lines {
            let trimmed = line.trimmingCharacters(in: .whitespaces)
            if trimmed.hasPrefix("build          ") {
                status.build = String(trimmed.dropFirst("build          ".count))
            } else if trimmed.hasPrefix("console        ") {
                status.console = String(trimmed.dropFirst("console        ".count))
            } else if trimmed.hasPrefix("title dll      ") {
                let name = String(trimmed.dropFirst("title dll      ".count))
                if !name.isEmpty, !status.titleDLLs.contains(name) { status.titleDLLs.append(name) }
            } else if trimmed.hasPrefix("missing dlls   ") {
                let names = String(trimmed.dropFirst("missing dlls   ".count))
                    .split(separator: ",")
                    .map { $0.trimmingCharacters(in: .whitespaces) }
                    .filter { !$0.isEmpty }
                for name in names where !status.missingDLLs.contains(name) { status.missingDLLs.append(name) }
            } else if trimmed.hasPrefix("title exited with ") {
                status.titleExit = String(trimmed.dropFirst("title exited with ".count))
            }
        }
        return status
    }

    /// The runtime's own crash log under the Wine prefix, when one exists.
    public static func crashLog(prefix: URL, fileManager: FileManager = .default) -> URL? {
        let users = prefix.appendingPathComponent("drive_c/users")
        guard let accounts = try? fileManager.contentsOfDirectory(at: users, includingPropertiesForKeys: nil) else {
            return nil
        }
        var found: [(URL, Date)] = []
        for account in accounts {
            let data = account.appendingPathComponent("AppData/Local/victory/data")
            guard let titles = try? fileManager.contentsOfDirectory(at: data, includingPropertiesForKeys: nil) else { continue }
            for title in titles {
                let crash = title.appendingPathComponent("crashes.log")
                guard fileManager.fileExists(atPath: crash.path) else { continue }
                let date = (try? crash.resourceValues(forKeys: [.contentModificationDateKey]))?.contentModificationDate ?? .distantPast
                found.append((crash, date))
            }
        }
        return found.max { $0.1 < $1.1 }?.0
    }

    // MARK: Paths and prerequisites

    private static func resolveRoot(environment: [String: String],
                                    explicitScript: URL?,
                                    fileManager: FileManager) throws -> URL {
        if let explicitScript {
            let root = explicitScript.deletingLastPathComponent()
                .deletingLastPathComponent()
                .deletingLastPathComponent()
            guard fileManager.fileExists(atPath: root.path) else {
                throw Failure("VIctory is not set up", "The checkout at \(root.path) does not exist.")
            }
            return root
        }
        var roots: [URL] = []
        if let path = environment["VICTORY_ROOT"] ?? environment["ELVORA_VICTORY_ROOT"], !path.isEmpty {
            roots.append(URL(fileURLWithPath: (path as NSString).expandingTildeInPath))
        }
        if let path = environment["ELVORA_VICTORY_SCRIPT"], !path.isEmpty {
            roots.append(URL(fileURLWithPath: (path as NSString).expandingTildeInPath)
                .deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent())
        }
        roots.append(userCheckout)
        roots.append(sourceRoot)
        if let resources = Bundle.main.resourceURL {
            roots.append(resources.appendingPathComponent("victory", isDirectory: true))
        }
        for root in roots where fileManager.isExecutableFile(atPath: root.appendingPathComponent("tools/macos/victory.sh").path) {
            return root
        }
        if let first = roots.first {
            throw Failure("VIctory is not set up",
                          "No tools/macos/victory.sh was found under \(first.path). Run ./setup.sh there, or set VICTORY_ROOT.")
        }
        throw Failure("VIctory is not set up", "No VIctory checkout was found. Set VICTORY_ROOT.")
    }

    private static func resolveWine(root: URL,
                                    environment: [String: String],
                                    home: URL,
                                    fileManager: FileManager) throws -> URL {
        if let explicit = environment["WINE"], !explicit.isEmpty {
            let url = URL(fileURLWithPath: (explicit as NSString).expandingTildeInPath)
            guard fileManager.isExecutableFile(atPath: url.path) else {
                throw Failure("The Wine executable was not found",
                              "WINE names \(url.path), but it is not executable. Clear WINE to use VIctory's own Wine.")
            }
            return url
        }
        let cache = home.appendingPathComponent("Library/Caches/victory-macos/target/wine-cx/bin/wine")
        let candidates = [root.appendingPathComponent("target/wine-cx/bin/wine"), cache]
        guard let wine = candidates.first(where: { fileManager.isExecutableFile(atPath: $0.path) }) else {
            throw Failure("VIctory's Wine is not built",
                          "Run ./setup.sh in \(root.path).")
        }
        return wine
    }

    private static func checkD3DMetal(wine: URL, root: URL, fileManager: FileManager) throws {
        let wineRoot = wine.deletingLastPathComponent().deletingLastPathComponent()
        let metal = wineRoot.appendingPathComponent("lib/external/D3DMetal.framework")
        guard fileManager.fileExists(atPath: metal.path) else {
            throw Failure("D3DMetal is missing",
                          "Install Apple's Game Porting Toolkit 4.0 beta 3 or newer and re-run ./setup.sh in \(root.path). "
                          + "Expected \(metal.path).")
        }
    }

    private static func resolveProfile(_ requested: String?, root: URL, memory: UInt64?,
                                       fileManager: FileManager) throws -> String {
        let profile: String
        if let requested, !requested.isEmpty {
            profile = requested
        } else {
            let gb = (memory ?? ProcessInfo.processInfo.physicalMemory) / (1 << 30)
            switch gb {
            case 32...: profile = "m1max"
            case 24..<32: profile = "24gb"
            default: profile = "16gb"
            }
        }
        let file = root.appendingPathComponent("tools/macos/sets/\(profile).txt")
        guard fileManager.fileExists(atPath: file.path) else {
            throw Failure("No such VIctory profile",
                          "VICTORY_SET=\(profile) has no tools/macos/sets/\(profile).txt. The sets are: "
                          + supportedProfiles.joined(separator: ", ") + ".")
        }
        return profile
    }

    private static func isOutside(_ url: URL, _ root: URL) -> Bool {
        let path = url.standardizedFileURL.path
        let prefix = root.standardizedFileURL.path + "/"
        return !path.hasPrefix(prefix)
    }

    private static func windowsPath(_ url: URL) -> String {
        "Z:" + url.standardizedFileURL.path.replacingOccurrences(of: "/", with: "\\")
    }

    private static func augmentedPath(_ path: String?, home: String) -> String {
        let common = ["\(home)/.cargo/bin", "/opt/homebrew/opt/rustup/bin", "/opt/homebrew/bin", "/usr/local/bin"]
        var parts = (path ?? "").split(separator: ":").map(String.init)
        for entry in common where !parts.contains(entry) { parts.insert(entry, at: 0) }
        return parts.joined(separator: ":")
    }

    // MARK: Lock and log

    private static func acquireLock(_ url: URL, token: String, fileManager: FileManager) throws {
        try fileManager.createDirectory(at: url.deletingLastPathComponent(), withIntermediateDirectories: true)
        let data = Data("{\"pid\":\(getpid()),\"token\":\"\(token)\"}".utf8)
        for attempt in 0..<2 {
            do {
                try data.write(to: url, options: .withoutOverwriting)
                return
            } catch {
                let pid = lockPID(url)
                // A lock that cannot be read is a partial write from a crashed run, not a live
                // owner; a readable but dead PID is stale too.
                guard attempt == 0, pid == nil || !isAlive(pid!) else {
                    let text = pid.map { String($0) } ?? "another process"
                    throw Failure("VIctory is already running",
                                  "A run is already using this checkout (PID \(text)). Stop it before starting another; "
                                  + "victory.sh begins with wineserver -k, which would kill the first run.")
                }
                try? fileManager.removeItem(at: url)
            }
        }
        throw Failure("VIctory is already running", "The run lock at \(url.path) is held.")
    }

    private static func writeLock(_ url: URL, pid: Int32, token: String) {
        try? Data("{\"pid\":\(pid),\"token\":\"\(token)\"}".utf8).write(to: url, options: .atomic)
    }

    private static func releaseLock(_ plan: Plan) {
        try? FileManager.default.removeItem(at: plan.lockFile)
    }

    /// Removes the quit file and the lock only when the lock still names `pid`. An old process's
    /// delayed termination handler must not delete a newer run's lock.
    private static func finish(_ plan: Plan, pid: Int32) {
        try? FileManager.default.removeItem(at: plan.quitFile)
        if let lock = lockInfo(plan.lockFile), lock.pid == pid, lock.token == plan.runToken {
            releaseLock(plan)
        }
    }

    private static func lockInfo(_ url: URL) -> (pid: Int32, token: String?)? {
        guard let data = try? Data(contentsOf: url),
              let object = try? JSONSerialization.jsonObject(with: data) as? [String: Any],
              let number = object["pid"] as? NSNumber else { return nil }
        return (number.int32Value, object["token"] as? String)
    }

    private static func lockPID(_ url: URL) -> Int32? {
        lockInfo(url)?.pid
    }

    private static func isAlive(_ pid: Int32) -> Bool {
        guard pid > 0 else { return false }
        if kill(pid, 0) == 0 { return true }
        return errno == EPERM
    }

    /// The first 128 KiB keeps the build/console markers even after a long run has pushed the
    /// tail window past them; the last 256 KiB supplies the current failure lines. A short log is
    /// read once, not twice.
    private static func readHeadAndTail(_ url: URL) -> String {
        guard let handle = try? FileHandle(forReadingFrom: url) else { return "" }
        defer { try? handle.close() }
        guard let end = try? handle.seekToEnd() else { return "" }
        if end <= UInt64(128 << 10) {
            try? handle.seek(toOffset: 0)
            return String(decoding: (try? handle.readToEnd()) ?? Data(), as: UTF8.self)
        }
        try? handle.seek(toOffset: 0)
        let head = (try? handle.read(upToCount: 128 << 10)) ?? Data()
        let start = end > UInt64(256 << 10) ? end - UInt64(256 << 10) : 0
        try? handle.seek(toOffset: start)
        let tail = (try? handle.readToEnd()) ?? Data()
        return String(decoding: head, as: UTF8.self) + "\n" + String(decoding: tail, as: UTF8.self)
    }

    /// Ends the script and the build/runtime children it started. The descendants are collected
    /// before the script is signalled, while the parent links still exist, then waited for; false
    /// means something in the tree is still alive and the caller must keep the run lock.
    private static func stopProcessTree(_ process: Process) -> Bool {
        let root = process.processIdentifier
        var pids = descendantPIDs(of: root)
        pids.append(root)
        for pid in pids.reversed() { kill(pid, SIGTERM) }
        if waitForExit(pids, timeout: 3) { return true }
        for pid in pids.reversed() { kill(pid, SIGKILL) }
        return waitForExit(pids, timeout: 2)
    }

    private static func descendantPIDs(of root: Int32) -> [Int32] {
        let process = Process()
        process.executableURL = URL(fileURLWithPath: "/bin/ps")
        process.arguments = ["-axo", "pid=,ppid="]
        let output = Pipe()
        process.standardOutput = output
        process.standardError = FileHandle.nullDevice
        do { try process.run() } catch { return [] }
        let data = output.fileHandleForReading.readDataToEndOfFile()
        process.waitUntilExit()
        var children: [Int32: [Int32]] = [:]
        for line in String(decoding: data, as: UTF8.self).split(separator: "\n") {
            let fields = line.split(whereSeparator: { $0 == " " || $0 == "\t" })
            guard fields.count >= 2, let pid = Int32(fields[0]), let parent = Int32(fields[1]) else { continue }
            children[parent, default: []].append(pid)
        }
        var found: [Int32] = []
        var queue = children[root] ?? []
        while let pid = queue.popLast() {
            found.append(pid)
            queue.append(contentsOf: children[pid] ?? [])
        }
        return found
    }

    private static func waitForExit(_ pids: [Int32], timeout: TimeInterval) -> Bool {
        let deadline = Date().addingTimeInterval(timeout)
        while Date() < deadline {
            if pids.allSatisfy({ !isAlive($0) }) { return true }
            Thread.sleep(forTimeInterval: 0.1)
        }
        return pids.allSatisfy { !isAlive($0) }
    }

    private static func killWineserver(_ plan: Plan) -> Bool {
        let server = plan.wine.deletingLastPathComponent().appendingPathComponent("wineserver")
        guard FileManager.default.isExecutableFile(atPath: server.path) else { return false }
        let process = Process()
        process.executableURL = server
        process.arguments = ["-k"]
        process.environment = plan.environment
        do {
            try process.run()
        } catch {
            return false
        }
        let deadline = Date().addingTimeInterval(5)
        while process.isRunning, Date() < deadline { Thread.sleep(forTimeInterval: 0.1) }
        if process.isRunning { process.terminate() }
        return true
    }
}
