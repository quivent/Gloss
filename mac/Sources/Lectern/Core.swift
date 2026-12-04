import CLectern
import Foundation

/// Block kinds as numbered in lectern.h (`LecternBlockInfo.kind`).
enum Kind {
    static let frontMatter: UInt8 = 0
    static let heading: UInt8 = 1
    static let paragraph: UInt8 = 2
    static let fence: UInt8 = 3
    static let indentedCode: UInt8 = 4
    static let list: UInt8 = 5
    static let quote: UInt8 = 6
    static let table: UInt8 = 7
    static let rule: UInt8 = 8
    static let html: UInt8 = 9
    static let refDef: UInt8 = 10
    static let footnote: UInt8 = 11
}

typealias BlockInfo = LecternBlockInfo

func blockIdString(_ id: UInt32) -> String { String(format: "b-%08x", id) }

func parseBlockId(_ any: Any?) -> UInt32? {
    guard let s = any as? String, s.hasPrefix("b-") else { return nil }
    return UInt32(s.dropFirst(2), radix: 16)
}

struct CoreError: Error, CustomStringConvertible {
    let code: Int32
    var description: String {
        guard let p = lectern_error_message(code) else { return "error \(code)" }
        return String(cString: p)
    }
    var isVersionConflict: Bool { code == LECTERN_E_VERSION }
}

/// One open document in lectern-core. All calls are made on the main thread
/// (a LecternDoc may be used by one thread at a time).
final class CoreDoc {
    private var handle: OpaquePointer?
    let path: String

    init(path: String) throws {
        self.path = path
        var h: OpaquePointer?
        let rc = path.withCString { lectern_open($0, &h) }
        guard rc == LECTERN_OK, let h else { throw CoreError(code: rc == 0 ? LECTERN_E_INTERNAL : rc) }
        handle = h
    }

    deinit { close() }

    func close() {
        if let h = handle { lectern_close(h) }
        handle = nil
    }

    var blockCount: Int { handle.map { lectern_block_count($0) } ?? 0 }
    var version: UInt64 { handle.map { lectern_version($0) } ?? 0 }

    /// Metadata of every block, in document order (16 bytes per block).
    func blocks() -> [BlockInfo] {
        guard let h = handle else { return [] }
        let n = lectern_block_count(h)
        if n == 0 { return [] }
        return [BlockInfo](unsafeUninitializedCapacity: n) { buf, count in
            count = lectern_blocks(h, 0, buf.baseAddress, n)
        }
    }

    func row(of id: UInt32) -> Int? {
        guard let h = handle else { return nil }
        let r = lectern_find(h, id)
        return r < 0 ? nil : Int(r)
    }

    /// Parses a borrowed LecternStr without copying it (it is valid until the next call).
    private func json(_ rc: Int32, _ s: LecternStr) throws -> [String: Any]? {
        guard rc == LECTERN_OK else { throw CoreError(code: rc) }
        guard s.len > 0, let p = s.ptr else { return nil }
        let data = Data(bytesNoCopy: UnsafeMutableRawPointer(mutating: p), count: s.len, deallocator: .none)
        return try JSONSerialization.jsonObject(with: data) as? [String: Any]
    }

    private func call(_ f: (OpaquePointer, UnsafeMutablePointer<LecternStr>) -> Int32) throws -> [String: Any]? {
        guard let h = handle else { throw CoreError(code: LECTERN_E_INTERNAL) }
        var s = LecternStr(ptr: nil, len: 0)
        let rc = f(h, &s)
        return try json(rc, s)
    }

    /// ChangeSet JSON, or nil when nothing changed.
    func refresh() throws -> [String: Any]? { try call { lectern_refresh($0, $1) } }

    /// Up to `count` blocks starting at `row`, with render ops.
    func window(row: Int, count: Int) throws -> [String: Any] {
        let anchor = "i:\(row)"
        let after = UInt32(max(count - 1, 0))
        return try anchor.withCString { a in
            // Ops and images only: the raw markdown would double the data on the scroll path.
            try call { lectern_window($0, a, 0, after, 0, LECTERN_OPS | LECTERN_NO_TEXT, $1) }
        } ?? [:]
    }

    /// The row an anchor names (`b-…`, `h:slug`, `#slug`), or nil.
    func row(forAnchor a: String) -> Int? {
        let r = a.withCString { lectern_resolve(handle, $0) }
        return r >= 0 ? Int(r) : nil
    }

    func summary() -> [String: Any] { (try? call { lectern_summary($0, $1) }) ?? [:] }
    func outline() -> [String: Any] { (try? call { lectern_outline($0, 6, $1) }) ?? [:] }

    func search(_ q: String, limit: UInt32) -> [String: Any] {
        (try? q.withCString { c in try call { lectern_search($0, c, limit, $1) } }) ?? [:]
    }

    func toggleTask(id: UInt32, item: UInt32, done: Bool) throws -> [String: Any]? {
        let v = version
        return try call { lectern_toggle_task($0, id, item, done, v, $1) }
    }

    /// Marks blocks seen; returns how many remain unseen.
    @discardableResult
    /// Marks another process (the Claude Code pane) recorded: the new unseen
    /// count when anything changed, nil when nothing did.
    func syncSeen() -> Int? {
        let n = lectern_sync_seen(handle)
        return n >= 0 ? Int(n) : nil
    }

    func seen(_ ids: [UInt32]?) -> Int {
        guard let h = handle else { return 0 }
        let r: Int64
        if let ids { r = ids.withUnsafeBufferPointer { lectern_seen(h, $0.baseAddress, $0.count) } }
        else { r = lectern_seen(h, nil, 0) }
        return Int(max(r, 0))
    }

    func blockSource(_ id: UInt32) -> String? {
        guard let h = handle else { return nil }
        var s = LecternStr(ptr: nil, len: 0)
        guard lectern_block_source(h, id, &s) == LECTERN_OK, let p = s.ptr else { return nil }
        return String(decoding: UnsafeBufferPointer(start: p, count: s.len), as: UTF8.self)
    }
}
