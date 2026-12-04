import AppKit

/// LRU of attributed blocks keyed by block id (at most `capacity`, 512 by spec §9).
final class BlockCache {
    private var map: [UInt32: (text: NSAttributedString, tick: UInt64)] = [:]
    private var tick: UInt64 = 0
    let capacity: Int

    init(capacity: Int) { self.capacity = capacity }

    var count: Int { map.count }

    func get(_ id: UInt32) -> NSAttributedString? {
        guard let e = map[id] else { return nil }
        tick += 1
        map[id] = (e.text, tick)
        return e.text
    }

    func contains(_ id: UInt32) -> Bool { map[id] != nil }

    func set(_ id: UInt32, _ text: NSAttributedString) {
        tick += 1
        map[id] = (text, tick)
        if map.count > capacity {
            // Evict the oldest eighth in one pass to keep eviction amortised.
            let drop = map.count - capacity + capacity / 8
            let victims = map.sorted { $0.value.tick < $1.value.tick }.prefix(drop)
            for v in victims { map.removeValue(forKey: v.key) }
        }
    }

    func remove(_ id: UInt32) { map.removeValue(forKey: id) }
    func removeAll() { map.removeAll() }
}

/// Measures attributed blocks with TextKit 1 at a given width, exactly as the row's text view lays them out.
final class Measurer {
    private let storage = NSTextStorage()
    private let lm = NSLayoutManager()
    private let tc = NSTextContainer(size: .zero)

    init() {
        tc.lineFragmentPadding = 0
        lm.addTextContainer(tc)
        storage.addLayoutManager(lm)
    }

    /// Height and used width of `s` laid out in a container `width` wide.
    func measure(_ s: NSAttributedString, width: CGFloat) -> (height: CGFloat, width: CGFloat) {
        tc.size = NSSize(width: width, height: CGFloat.greatestFiniteMagnitude)
        storage.setAttributedString(s)
        lm.ensureLayout(for: tc)
        let r = lm.usedRect(for: tc)
        storage.setAttributedString(NSAttributedString())
        return (ceil(r.height), ceil(r.maxX))
    }
}

/// Watches the document and its folder; calls back (debounced ~30 ms) on change.
/// The file source catches appends and in-place writes; the folder source catches
/// atomic replace (write temp + rename), after which the file source is re-armed.
final class FileWatcher {
    private let path: String
    private let onChange: () -> Void
    private var fileSource: DispatchSourceFileSystemObject?
    private var dirSource: DispatchSourceFileSystemObject?
    private var pending: DispatchWorkItem?

    init(path: String, onChange: @escaping () -> Void) {
        self.path = path
        self.onChange = onChange
        watchDirectory()
        watchFile()
    }

    deinit { stop() }

    func stop() {
        fileSource?.cancel()
        dirSource?.cancel()
        fileSource = nil
        dirSource = nil
        pending?.cancel()
    }

    private func watchFile() {
        fileSource?.cancel()
        fileSource = nil
        let fd = open(path, O_EVTONLY)
        guard fd >= 0 else { return }
        let s = DispatchSource.makeFileSystemObjectSource(fileDescriptor: fd,
                                                          eventMask: [.write, .extend, .delete, .rename, .attrib],
                                                          queue: .main)
        s.setEventHandler { [weak self, weak s] in
            guard let self, let s else { return }
            if !s.data.intersection([.delete, .rename]).isEmpty { self.watchFile() }
            self.schedule()
        }
        s.setCancelHandler { close(fd) }
        s.resume()
        fileSource = s
    }

    private func watchDirectory() {
        let dir = (path as NSString).deletingLastPathComponent
        let fd = open(dir, O_EVTONLY)
        guard fd >= 0 else { return }
        let s = DispatchSource.makeFileSystemObjectSource(fileDescriptor: fd, eventMask: [.write], queue: .main)
        s.setEventHandler { [weak self] in
            guard let self else { return }
            self.watchFile()
            self.schedule()
        }
        s.setCancelHandler { close(fd) }
        s.resume()
        dirSource = s
    }

    private func schedule() {
        pending?.cancel()
        let w = DispatchWorkItem { [weak self] in self?.onChange() }
        pending = w
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.03, execute: w)
    }
}

/// Debug hooks for the launch test and benches (never used in normal reading).
enum Debug {
    static var file: String?
    static var autoscroll = false

    static func log(_ line: String) {
        guard let file else { return }
        let data = Data((line + "\n").utf8)
        if let h = FileHandle(forWritingAtPath: file) {
            h.seekToEndOfFile()
            h.write(data)
            try? h.close()
        } else {
            FileManager.default.createFile(atPath: file, contents: data)
        }
    }
}
