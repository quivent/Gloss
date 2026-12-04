// Lectern protocol client for Swift (Foundation only). Spawns
// `lectern serve --stdio` and speaks JSON-RPC 2.0, one message per line.
// Embedding the core in-process instead? Link liblectern_core.a and use
// core/include/lectern.h (see mac/ for an example).
import Foundation

public struct LecternError: Error, CustomStringConvertible {
    public let code: Int
    public let message: String
    public var description: String { "\(code) \(message)" }
}

public final class LecternClient: @unchecked Sendable {
    private let proc = Process()
    private let input = Pipe()
    private let output = Pipe()
    private var nextID = 1
    private var pending: [Int: (Result<Any, Error>) -> Void] = [:]
    private var listeners: [(String, [String: Any]) -> Void] = []
    private let lock = NSLock()
    private var buffer = Data()

    public init(bin: String = ProcessInfo.processInfo.environment["LECTERN_BIN"] ?? "lectern") throws {
        proc.executableURL = URL(fileURLWithPath: "/usr/bin/env")
        proc.arguments = [bin, "serve", "--stdio"]
        proc.standardInput = input
        proc.standardOutput = output
        output.fileHandleForReading.readabilityHandler = { [weak self] h in self?.receive(h.availableData) }
        try proc.run()
    }

    private func receive(_ data: Data) {
        lock.lock()
        buffer.append(data)
        var lines: [Data] = []
        while let nl = buffer.firstIndex(of: 0x0A) {
            lines.append(buffer[buffer.startIndex..<nl])
            buffer.removeSubrange(buffer.startIndex...nl)
        }
        lock.unlock()
        for line in lines where !line.isEmpty {
            guard let msg = try? JSONSerialization.jsonObject(with: line) as? [String: Any] else { continue }
            if let id = msg["id"] as? Int {
                lock.lock(); let cb = pending.removeValue(forKey: id); lock.unlock()
                if let e = msg["error"] as? [String: Any] {
                    cb?(.failure(LecternError(code: e["code"] as? Int ?? -1, message: e["message"] as? String ?? "")))
                } else {
                    cb?(.success(msg["result"] ?? NSNull()))
                }
            } else if let method = msg["method"] as? String {
                lock.lock(); let ls = listeners; lock.unlock()
                for l in ls { l(method, msg["params"] as? [String: Any] ?? [:]) }
            }
        }
    }

    /// Sends a request and waits for its result.
    @discardableResult
    public func call(_ method: String, _ params: [String: Any] = [:]) throws -> Any {
        let sem = DispatchSemaphore(value: 0)
        var result: Result<Any, Error> = .failure(LecternError(code: -1, message: "no reply"))
        lock.lock()
        let id = nextID; nextID += 1
        pending[id] = { result = $0; sem.signal() }
        lock.unlock()
        var line = try JSONSerialization.data(withJSONObject: ["jsonrpc": "2.0", "id": id, "method": method, "params": params])
        line.append(0x0A)
        input.fileHandleForWriting.write(line)
        sem.wait()
        return try result.get()
    }

    public func hello() throws -> [String: Any] { try call("hello", ["client": "swift"]) as? [String: Any] ?? [:] }
    public func open(_ path: String) throws -> [String: Any] { try call("open", ["path": path]) as? [String: Any] ?? [:] }
    public func window(_ doc: Int, anchor: String = "top", _ opts: [String: Any] = [:]) throws -> [String: Any] {
        try call("window", opts.merging(["doc": doc, "anchor": anchor]) { a, _ in a }) as? [String: Any] ?? [:]
    }
    public func close(_ doc: Int) throws { try call("close", ["doc": doc]) }

    /// Calls `fn` (on a background queue) with each ChangeSet of `doc`.
    public func subscribe(_ doc: Int, _ fn: @escaping ([String: Any]) -> Void) throws {
        lock.lock()
        listeners.append { m, p in if m == "changed", p["doc"] as? Int == doc { fn(p) } }
        lock.unlock()
        try call("subscribe", ["doc": doc])
    }

    public func end() {
        try? input.fileHandleForWriting.close()
        proc.waitUntilExit()
    }
}
