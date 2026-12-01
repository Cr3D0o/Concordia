import Darwin
import Foundation

/// The small, versioned local protocol between a running Elvora and the CLI.
///
/// It is a Unix-domain socket in the current user's Application Support folder, mode 0600. There
/// is no network listener, no shell, and no arbitrary command execution: requests are a closed enum
/// of actions handled by `AppModel`.
public enum AppControlProtocol {
    public static let version = 1
    /// Bounded, but large enough for a snapshot of a full library: the GUI can own hundreds of
    /// games and the CLI reads one whole reply rather than streaming a partial one.
    public static let maximumMessage = 4 * 1024 * 1024
    public static let socket = FileManager.default.homeDirectoryForCurrentUser
        .appendingPathComponent("Library/Application Support/Elvora/control.sock")

    /// A bounded read, not a loop that can outlive its caller. `poll` waits for the socket and the
    /// deadline is checked after every partial read, so a GUI that accepts a connection and then
    /// stops answering cannot hang a CLI command forever.
    static func readExactly(_ fd: Int32, _ count: Int, timeout: TimeInterval) -> Data? {
        guard count >= 0 else { return nil }
        let deadline = Date().addingTimeInterval(max(0, timeout))
        var data = Data()
        var buffer = [UInt8](repeating: 0, count: count)
        while data.count < count {
            let remaining = deadline.timeIntervalSinceNow
            guard remaining > 0 else { return nil }
            var descriptor = pollfd(fd: fd, events: Int16(POLLIN), revents: 0)
            let milliseconds = max(1, Int32(min(remaining * 1000, Double(Int32.max))))
            let ready = poll(&descriptor, 1, milliseconds)
            if ready == 0 { return nil }
            if ready < 0 {
                if errno == EINTR { continue }
                return nil
            }
            // POLLHUP can arrive together with the final readable bytes when the peer closes right
            // after writing (the GUI does). Only POLLERR is fatal; a read of 0 then reports EOF.
            if descriptor.revents & Int16(POLLERR) != 0 { return nil }
            let readCount = buffer.withUnsafeMutableBytes { read(fd, $0.baseAddress, count - data.count) }
            if readCount < 0, errno == EINTR || errno == EAGAIN || errno == EWOULDBLOCK { continue }
            guard readCount > 0 else { return nil }
            data.append(contentsOf: buffer.prefix(readCount))
        }
        return data
    }

    static func writeAll(_ fd: Int32, _ data: Data, timeout: TimeInterval) -> Bool {
        let deadline = Date().addingTimeInterval(max(0, timeout))
        return data.withUnsafeBytes { buffer in
            var sent = 0
            while sent < buffer.count {
                let remaining = deadline.timeIntervalSinceNow
                guard remaining > 0 else { return false }
                var descriptor = pollfd(fd: fd, events: Int16(POLLOUT), revents: 0)
                let milliseconds = max(1, Int32(min(remaining * 1000, Double(Int32.max))))
                let ready = poll(&descriptor, 1, milliseconds)
                if ready == 0 { return false }
                if ready < 0 {
                    if errno == EINTR { continue }
                    return false
                }
                let count = write(fd, buffer.baseAddress!.advanced(by: sent), buffer.count - sent)
                if count < 0, errno == EINTR || errno == EAGAIN || errno == EWOULDBLOCK { continue }
                guard count > 0 else { return false }
                sent += count
            }
            return true
        }
    }

    static func readFrame(_ fd: Int32, timeout: TimeInterval) -> Data? {
        guard let lengthData = readExactly(fd, 4, timeout: timeout) else { return nil }
        let length = Int(UInt32(bigEndian: lengthData.withUnsafeBytes { $0.load(as: UInt32.self) }))
        guard length > 0, length <= maximumMessage else { return nil }
        return readExactly(fd, length, timeout: timeout)
    }

    static func writeFrame(_ fd: Int32, _ message: Data, timeout: TimeInterval) -> Bool {
        guard message.count <= maximumMessage else { return false }
        var frameLength = UInt32(message.count).bigEndian
        var frame = Data(bytes: &frameLength, count: MemoryLayout<UInt32>.size)
        frame.append(message)
        return writeAll(fd, frame, timeout: timeout)
    }
}

public struct AppControlGame: Codable, Sendable, Equatable {
    public var id: String
    public var titleID: String
    public var name: String
    public var version: String
    public var folder: String
    public var executable: String
    public var state: String
    public var installed: Bool
    public var outdated: Bool
    public var decoy: Bool
    public var update: String?
    public var addons: Int
    public var xbox: Bool

    public init(id: String, titleID: String, name: String, version: String, folder: String, executable: String, state: String,
                installed: Bool, outdated: Bool, decoy: Bool, update: String?, addons: Int, xbox: Bool) {
        self.id = id
        self.titleID = titleID
        self.name = name
        self.version = version
        self.folder = folder
        self.executable = executable
        self.state = state
        self.installed = installed
        self.outdated = outdated
        self.decoy = decoy
        self.update = update
        self.addons = addons
        self.xbox = xbox
    }
}

public struct AppControlRunning: Codable, Sendable, Equatable {
    public var gameID: String
    public var titleID: String
    public var name: String
    public var pid: Int32
    public var stopping: Bool

    public init(gameID: String, titleID: String, name: String, pid: Int32, stopping: Bool) {
        self.gameID = gameID
        self.titleID = titleID
        self.name = name
        self.pid = pid
        self.stopping = stopping
    }
}

public struct AppControlProgress: Codable, Sendable, Equatable {
    public var gameID: String
    public var step: String
    public var fraction: Double
    public var queued: Bool

    public init(gameID: String, step: String, fraction: Double, queued: Bool) {
        self.gameID = gameID
        self.step = step
        self.fraction = fraction
        self.queued = queued
    }
}

public struct AppControlController: Codable, Sendable, Equatable {
    public var id: String
    public var name: String
    public var kind: String
    public var connection: String
    public var batteryPercent: Int?
    public var charging: Bool?
    public var driver: String
    public var playerOne: Bool

    public init(id: String, name: String, kind: String, connection: String, batteryPercent: Int?, charging: Bool?, driver: String, playerOne: Bool) {
        self.id = id
        self.name = name
        self.kind = kind
        self.connection = connection
        self.batteryPercent = batteryPercent
        self.charging = charging
        self.driver = driver
        self.playerOne = playerOne
    }
}

public struct AppControlSnapshot: Codable, Sendable, Equatable {
    public var appVersion: String
    public var pid: Int32
    public var active: Bool
    public var onboarded: Bool
    public var scanning: Bool
    public var selectedGameID: String?
    public var libraryFolders: [String]
    public var games: [AppControlGame]
    public var running: AppControlRunning?
    public var startingGameID: String?
    /// The process the GUI found for the game that is starting, before AppKit reports its app.
    /// Owned by the GUI's launch request and safe to stop as part of it.
    public var startingPID: Int32?
    public var stopping: Bool
    public var progress: [AppControlProgress]
    public var controllers: [AppControlController]
    public var engineVersion: String?
    public var toolkitVersion: String?

    public init(appVersion: String, pid: Int32, active: Bool, onboarded: Bool, scanning: Bool, selectedGameID: String?, libraryFolders: [String],
                games: [AppControlGame], running: AppControlRunning?, startingGameID: String?, stopping: Bool, progress: [AppControlProgress],
                controllers: [AppControlController], engineVersion: String?, toolkitVersion: String?, startingPID: Int32? = nil) {
        self.appVersion = appVersion
        self.pid = pid
        self.active = active
        self.onboarded = onboarded
        self.scanning = scanning
        self.selectedGameID = selectedGameID
        self.libraryFolders = libraryFolders
        self.games = games
        self.running = running
        self.startingGameID = startingGameID
        self.startingPID = startingPID
        self.stopping = stopping
        self.progress = progress
        self.controllers = controllers
        self.engineVersion = engineVersion
        self.toolkitVersion = toolkitVersion
    }
}

public enum AppControlAction: String, Codable, Sendable, CaseIterable {
    case status
    case games
    case rescan
    case select
    case launch
    case stop
}

public struct AppControlRequest: Codable, Sendable, Equatable {
    public var protocolVersion: Int
    public var action: AppControlAction
    public var gameID: String?

    public init(action: AppControlAction, gameID: String? = nil, protocolVersion: Int = AppControlProtocol.version) {
        self.protocolVersion = protocolVersion
        self.action = action
        self.gameID = gameID
    }
}

public struct AppControlReply: Codable, Sendable, Equatable {
    public var protocolVersion: Int
    public var success: Bool
    public var snapshot: AppControlSnapshot?
    public var error: String?

    public init(success: Bool, snapshot: AppControlSnapshot? = nil, error: String? = nil, protocolVersion: Int = AppControlProtocol.version) {
        self.protocolVersion = protocolVersion
        self.success = success
        self.snapshot = snapshot
        self.error = error
    }
}

public enum AppControlError: LocalizedError {
    case unavailable
    case refused(String)
    case protocolMismatch
    case malformed

    public var errorDescription: String? {
        switch self {
        case .unavailable: return "Elvora is not running or its local control channel is unavailable."
        case .refused(let reason): return reason
        case .protocolMismatch: return "The running Elvora speaks another control protocol version."
        case .malformed: return "The local control channel returned a malformed message."
        }
    }
}

public final class AppControlClient {
    public init() {}

    /// A cheap liveness probe for the stale-socket decision. It never waits for a reply, so a
    /// busy live server is not mistaken for a dead one.
    public func isReachable() -> Bool {
        let fd = socket(AF_UNIX, SOCK_STREAM, 0)
        guard fd >= 0 else { return false }
        defer { close(fd) }
        return connect(fd, AppControlProtocol.socket.path)
    }

    public func snapshot(timeout: TimeInterval = 3) throws -> AppControlSnapshot {
        try send(AppControlRequest(action: .status), timeout: timeout).snapshot ?? { throw AppControlError.malformed }()
    }

    public func send(_ request: AppControlRequest, timeout: TimeInterval = 3) throws -> AppControlReply {
        let debug = ProcessInfo.processInfo.environment["ELVORA_CONTROL_DEBUG"] != nil
        let fd = socket(AF_UNIX, SOCK_STREAM, 0)
        if debug { FileHandle.standardError.write(Data("client socket \(fd) errno \(errno)\n".utf8)) }
        guard fd >= 0 else { throw AppControlError.unavailable }
        defer { close(fd) }
        var noSigPipe: Int32 = 1
        setsockopt(fd, SOL_SOCKET, SO_NOSIGPIPE, &noSigPipe, socklen_t(MemoryLayout<Int32>.size))
        guard connect(fd, AppControlProtocol.socket.path) else {
            if debug { FileHandle.standardError.write(Data("client connect failed errno \(errno)\n".utf8)) }
            throw AppControlError.unavailable
        }
        let body = try JSONEncoder().encode(request)
        guard body.count <= AppControlProtocol.maximumMessage else { throw AppControlError.malformed }
        var frameLength = UInt32(body.count).bigEndian
        var frame = Data(bytes: &frameLength, count: MemoryLayout<UInt32>.size)
        frame.append(body)
        if debug { FileHandle.standardError.write(Data("client frame \(frame.prefix(12).map { String(format: "%02x", $0) }.joined(separator: " "))\n".utf8)) }
        guard AppControlProtocol.writeAll(fd, frame, timeout: timeout) else {
            if debug { FileHandle.standardError.write(Data("client write failed errno \(errno)\n".utf8)) }
            throw AppControlError.unavailable
        }
        guard let data = AppControlProtocol.readFrame(fd, timeout: timeout) else { throw AppControlError.unavailable }
        let reply = try JSONDecoder().decode(AppControlReply.self, from: data)
        guard reply.protocolVersion == AppControlProtocol.version else { throw AppControlError.protocolMismatch }
        guard reply.success else { throw AppControlError.refused(reply.error ?? "The request was refused.") }
        return reply
    }

    private func connect(_ fd: Int32, _ path: String) -> Bool {
        var address = sockaddr_un()
        address.sun_len = UInt8(MemoryLayout<sockaddr_un>.size)
        address.sun_family = sa_family_t(AF_UNIX)
        let bytes = Array(path.utf8)
        guard bytes.count < MemoryLayout.size(ofValue: address.sun_path) else { return false }
        withUnsafeMutableBytes(of: &address.sun_path) { $0.copyBytes(from: bytes) }
        return withUnsafePointer(to: &address) { pointer in
            pointer.withMemoryRebound(to: sockaddr.self, capacity: 1) {
                Darwin.connect(fd, $0, socklen_t(MemoryLayout<sockaddr_un>.size)) == 0
            }
        }
    }

}

/// Owns the listening socket. The GUI starts one; the CLI only connects.
public final class AppControlServer: @unchecked Sendable {
    public typealias Handler = @Sendable (AppControlRequest) -> AppControlReply

    private let queue = DispatchQueue(label: "org.elvora.app-control", qos: .userInitiated)
    private let lock = NSLock()
    private var descriptor: Int32 = -1
    private let handler: Handler

    public init(handler: @escaping Handler) {
        self.handler = handler
    }

    deinit {
        if ProcessInfo.processInfo.environment["ELVORA_CONTROL_DEBUG"] != nil {
            FileHandle.standardError.write(Data("control server deinit\n".utf8))
        }
    }

    public func start() throws {
        lock.lock(); let alreadyStarted = descriptor >= 0; lock.unlock()
        guard !alreadyStarted else { return }
        let folder = AppControlProtocol.socket.deletingLastPathComponent()
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true, attributes: [.posixPermissions: 0o700])
        chmod(folder.path, 0o700)
        // A stale socket from a crash is replaced; a live one refuses the start.
        if FileManager.default.fileExists(atPath: AppControlProtocol.socket.path) {
            if AppControlClient().isReachable() { throw AppControlError.refused("another Elvora is already listening") }
            unlink(AppControlProtocol.socket.path)
        }
        let fd = socket(AF_UNIX, SOCK_STREAM, 0)
        guard fd >= 0 else { throw AppControlError.unavailable }
        var address = sockaddr_un()
        address.sun_len = UInt8(MemoryLayout<sockaddr_un>.size)
        address.sun_family = sa_family_t(AF_UNIX)
        let bytes = Array(AppControlProtocol.socket.path.utf8)
        guard bytes.count < MemoryLayout.size(ofValue: address.sun_path) else { close(fd); throw AppControlError.malformed }
        withUnsafeMutableBytes(of: &address.sun_path) { $0.copyBytes(from: bytes) }
        let bound = withUnsafePointer(to: &address) { pointer in
            pointer.withMemoryRebound(to: sockaddr.self, capacity: 1) {
                Darwin.bind(fd, $0, socklen_t(MemoryLayout<sockaddr_un>.size))
            }
        }
        guard bound == 0 else { close(fd); throw AppControlError.unavailable }
        chmod(AppControlProtocol.socket.path, 0o600)
        guard listen(fd, 8) == 0 else { close(fd); unlink(AppControlProtocol.socket.path); throw AppControlError.unavailable }
        // A blocking accept loop on its own queue. A dispatch read source can coalesce or stop
        // delivering on a listening socket after a client disconnects; the loop always accepts
        // the next connection, and closing the descriptor in stop() wakes it.
        lock.lock(); descriptor = fd; lock.unlock()
        // Keep the server alive until stop() closes the listener: a caller that drops its last
        // reference must not leave a listening socket without a loop behind it.
        queue.async { [self] in acceptLoop(fd) }
    }

    public func stop() {
        lock.lock(); let fd = descriptor; descriptor = -1; lock.unlock()
        guard fd >= 0 else { return }
        close(fd)
        unlink(AppControlProtocol.socket.path)
    }

    private func acceptLoop(_ listener: Int32) {
        if ProcessInfo.processInfo.environment["ELVORA_CONTROL_DEBUG"] != nil {
            FileHandle.standardError.write(Data("control accept loop start fd \(listener)\n".utf8))
        }
        while true {
            let client = Darwin.accept(listener, nil, nil)
            guard client >= 0 else {
                let code = errno
                if code == EBADF || code == EINVAL {
                    if ProcessInfo.processInfo.environment["ELVORA_CONTROL_DEBUG"] != nil {
                        FileHandle.standardError.write(Data("control accept loop exit errno \(code)\n".utf8))
                    }
                    return
                }
                if code == EINTR { continue }
                if ProcessInfo.processInfo.environment["ELVORA_CONTROL_DEBUG"] != nil {
                    FileHandle.standardError.write(Data("control accept errno \(code)\n".utf8))
                }
                usleep(10_000)
                continue
            }
            var noSigPipe: Int32 = 1
            setsockopt(client, SOL_SOCKET, SO_NOSIGPIPE, &noSigPipe, socklen_t(MemoryLayout<Int32>.size))
            if ProcessInfo.processInfo.environment["ELVORA_CONTROL_DEBUG"] != nil {
                FileHandle.standardError.write(Data("control accepted fd \(client)\n".utf8))
            }
            // One slow or malformed client must not stop the accept loop. The request handler
            // still does only its own bounded work.
            DispatchQueue.global(qos: .userInitiated).async { [weak self] in
                self?.serve(client)
                close(client)
            }
        }
    }

    private func serve(_ client: Int32) {
        let debug = ProcessInfo.processInfo.environment["ELVORA_CONTROL_DEBUG"] != nil
        if debug { FileHandle.standardError.write(Data("control serve fd \(client)\n".utf8)) }
        guard let data = AppControlProtocol.readFrame(client, timeout: 5) else {
            if debug { FileHandle.standardError.write(Data("control read timeout\n".utf8)) }
            return
        }
        if debug { FileHandle.standardError.write(Data("control body \(data.count)\n".utf8)) }
        guard let request = try? JSONDecoder().decode(AppControlRequest.self, from: data), request.protocolVersion == AppControlProtocol.version else {
            if debug { FileHandle.standardError.write(Data("control decode failed\n".utf8)) }
            self.write(client, AppControlReply(success: false, error: "unsupported control protocol"))
            return
        }
        if debug { FileHandle.standardError.write(Data("control handling \(request.action.rawValue)\n".utf8)) }
        let reply = handler(request)
        if debug { FileHandle.standardError.write(Data("control handled success=\(reply.success)\n".utf8)) }
        self.write(client, reply)
    }

    private func write(_ fd: Int32, _ reply: AppControlReply) {
        guard let data = try? JSONEncoder().encode(reply) else { return }
        _ = AppControlProtocol.writeFrame(fd, data, timeout: 5)
    }
}