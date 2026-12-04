import AppKit

/// Opening a folder lists its Markdown files, most recently changed first
/// (INTENT §4). Return or a double click opens one; the filter narrows by name.
final class FolderWindow: NSWindowController, NSTableViewDataSource, NSTableViewDelegate, NSSearchFieldDelegate {
    struct Entry { let url: URL; let modified: Date; let relative: String }

    private let folder: URL
    private var all: [Entry] = []
    private var shown: [Entry] = []
    private let table = NSTableView()
    private let field = NSSearchField()
    private let onOpen: (URL) -> Void

    init(folder: URL, onOpen: @escaping (URL) -> Void) {
        self.folder = folder
        self.onOpen = onOpen
        let w = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 460, height: 520),
                         styleMask: [.titled, .closable, .resizable], backing: .buffered, defer: false)
        w.title = folder.lastPathComponent
        w.isReleasedWhenClosed = false
        super.init(window: w)
        all = FolderWindow.scan(folder)
        shown = all
        build()
        w.center()
    }

    required init?(coder: NSCoder) { fatalError("not coded") }

    /// Markdown files under `folder` (two levels deep, hidden folders skipped), newest first; at most 2,000.
    static func scan(_ folder: URL) -> [Entry] {
        let fm = FileManager.default
        var out: [Entry] = []
        guard let e = fm.enumerator(at: folder, includingPropertiesForKeys: [.contentModificationDateKey, .isDirectoryKey],
                                    options: [.skipsHiddenFiles, .skipsPackageDescendants]) else { return [] }
        for case let u as URL in e {
            if e.level > 2 { e.skipDescendants(); continue }
            guard ["md", "markdown", "mdown"].contains(u.pathExtension.lowercased()) else { continue }
            let d = (try? u.resourceValues(forKeys: [.contentModificationDateKey]).contentModificationDate) ?? .distantPast
            let rel = String(u.path.dropFirst(folder.path.count).drop(while: { $0 == "/" }))
            out.append(Entry(url: u, modified: d, relative: rel))
            if out.count >= 2000 { break }
        }
        return out.sorted { $0.modified > $1.modified }
    }

    private func build() {
        guard let content = window?.contentView else { return }
        field.placeholderString = "Filter \(all.count) Markdown files"
        field.delegate = self
        field.translatesAutoresizingMaskIntoConstraints = false
        let col = NSTableColumn(identifier: .init("f"))
        table.addTableColumn(col)
        table.headerView = nil
        table.rowHeight = 34
        table.dataSource = self
        table.delegate = self
        table.target = self
        table.doubleAction = #selector(openSelected)
        let scroll = NSScrollView()
        scroll.documentView = table
        scroll.hasVerticalScroller = true
        scroll.translatesAutoresizingMaskIntoConstraints = false
        content.addSubview(field)
        content.addSubview(scroll)
        NSLayoutConstraint.activate([
            field.topAnchor.constraint(equalTo: content.topAnchor, constant: 12),
            field.leadingAnchor.constraint(equalTo: content.leadingAnchor, constant: 12),
            field.trailingAnchor.constraint(equalTo: content.trailingAnchor, constant: -12),
            scroll.topAnchor.constraint(equalTo: field.bottomAnchor, constant: 8),
            scroll.leadingAnchor.constraint(equalTo: content.leadingAnchor),
            scroll.trailingAnchor.constraint(equalTo: content.trailingAnchor),
            scroll.bottomAnchor.constraint(equalTo: content.bottomAnchor),
        ])
        if !shown.isEmpty { table.selectRowIndexes(IndexSet(integer: 0), byExtendingSelection: false) }
        window?.makeFirstResponder(field)
    }

    var fileCount: Int { all.count }
    var firstShown: String? { shown.first?.relative }

    func numberOfRows(in tableView: NSTableView) -> Int { shown.count }

    func tableView(_ tableView: NSTableView, viewFor tableColumn: NSTableColumn?, row: Int) -> NSView? {
        let e = shown[row]
        let name = NSTextField(labelWithString: e.relative)
        name.lineBreakMode = .byTruncatingMiddle
        let age = NSTextField(labelWithString: RelativeDateTimeFormatter().localizedString(for: e.modified, relativeTo: Date()))
        age.textColor = .secondaryLabelColor
        age.font = .systemFont(ofSize: 11)
        let stack = NSStackView(views: [name, age])
        stack.orientation = .horizontal
        stack.distribution = .fill
        stack.edgeInsets = NSEdgeInsets(top: 0, left: 12, bottom: 0, right: 12)
        name.setContentHuggingPriority(.defaultLow, for: .horizontal)
        return stack
    }

    func controlTextDidChange(_ obj: Notification) {
        let q = field.stringValue.lowercased()
        shown = q.isEmpty ? all : all.filter { $0.relative.lowercased().contains(q) }
        table.reloadData()
        if !shown.isEmpty { table.selectRowIndexes(IndexSet(integer: 0), byExtendingSelection: false) }
    }

    func control(_ control: NSControl, textView: NSTextView, doCommandBy sel: Selector) -> Bool {
        switch sel {
        case #selector(NSResponder.insertNewline(_:)): openSelected(); return true
        case #selector(NSResponder.moveDown(_:)): move(1); return true
        case #selector(NSResponder.moveUp(_:)): move(-1); return true
        case #selector(NSResponder.cancelOperation(_:)): window?.close(); return true
        default: return false
        }
    }

    private func move(_ d: Int) {
        guard !shown.isEmpty else { return }
        let r = max(0, min(shown.count - 1, table.selectedRow + d))
        table.selectRowIndexes(IndexSet(integer: r), byExtendingSelection: false)
        table.scrollRowToVisible(r)
    }

    @objc func openSelected() {
        let r = table.selectedRow >= 0 ? table.selectedRow : 0
        guard r < shown.count else { return }
        onOpen(shown[r].url)
    }
}
