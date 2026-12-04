import AppKit

/// ⌘⇧O: headings with task roll-ups, a filter field, Return jumps.
final class OutlineSheet: NSObject, NSTableViewDataSource, NSTableViewDelegate, NSSearchFieldDelegate {
    struct Heading { let id: UInt32; let level: Int; let text: String; let done: Int; let total: Int }

    let panel: NSPanel
    private let all: [Heading]
    private var shown: [Heading]
    private let field = NSSearchField()
    private let table = NSTableView()
    private let finish: (UInt32?) -> Void
    private let minLevel: Int

    init(headings: [Heading], current: UInt32?, finish: @escaping (UInt32?) -> Void) {
        all = headings
        shown = headings
        self.finish = finish
        minLevel = headings.map(\.level).min() ?? 1
        panel = NSPanel(contentRect: NSRect(x: 0, y: 0, width: 480, height: 540), styleMask: [.titled, .resizable],
                        backing: .buffered, defer: false)
        super.init()
        panel.backgroundColor = Theme.background
        panel.minSize = NSSize(width: 360, height: 260)

        let content = NSView(frame: panel.contentLayoutRect)
        panel.contentView = content

        field.placeholderString = "Filter headings"
        field.font = Fonts.ui(13)
        field.delegate = self
        field.focusRingType = .none
        field.translatesAutoresizingMaskIntoConstraints = false

        let col = NSTableColumn(identifier: NSUserInterfaceItemIdentifier("h"))
        col.resizingMask = .autoresizingMask
        table.addTableColumn(col)
        table.headerView = nil
        table.style = .plain
        table.rowHeight = 28
        table.intercellSpacing = NSSize(width: 0, height: 0)
        table.backgroundColor = .clear
        table.dataSource = self
        table.delegate = self
        table.target = self
        table.doubleAction = #selector(jumpSelected)
        table.columnAutoresizingStyle = .uniformColumnAutoresizingStyle

        let scroll = NSScrollView()
        scroll.documentView = table
        scroll.hasVerticalScroller = true
        scroll.autohidesScrollers = true
        scroll.drawsBackground = false
        scroll.translatesAutoresizingMaskIntoConstraints = false

        let hint = NSTextField(labelWithString: "Return jumps · Esc closes")
        hint.font = Fonts.ui(11)
        hint.textColor = Theme.secondary
        hint.translatesAutoresizingMaskIntoConstraints = false

        content.addSubview(field)
        content.addSubview(scroll)
        content.addSubview(hint)
        NSLayoutConstraint.activate([
            field.topAnchor.constraint(equalTo: content.topAnchor, constant: 14),
            field.leadingAnchor.constraint(equalTo: content.leadingAnchor, constant: 14),
            field.trailingAnchor.constraint(equalTo: content.trailingAnchor, constant: -14),
            scroll.topAnchor.constraint(equalTo: field.bottomAnchor, constant: 10),
            scroll.leadingAnchor.constraint(equalTo: content.leadingAnchor, constant: 6),
            scroll.trailingAnchor.constraint(equalTo: content.trailingAnchor, constant: -6),
            scroll.bottomAnchor.constraint(equalTo: hint.topAnchor, constant: -8),
            hint.leadingAnchor.constraint(equalTo: content.leadingAnchor, constant: 16),
            hint.bottomAnchor.constraint(equalTo: content.bottomAnchor, constant: -10),
        ])
        table.reloadData()
        if let current, let i = shown.firstIndex(where: { $0.id == current }) {
            table.selectRowIndexes(IndexSet(integer: i), byExtendingSelection: false)
            table.scrollRowToVisible(i)
        } else if !shown.isEmpty {
            table.selectRowIndexes(IndexSet(integer: 0), byExtendingSelection: false)
        }
    }

    func focus() { panel.makeFirstResponder(field) }

    func numberOfRows(in tableView: NSTableView) -> Int { shown.count }

    func tableView(_ tableView: NSTableView, viewFor tableColumn: NSTableColumn?, row: Int) -> NSView? {
        let h = shown[row]
        let v = (tableView.makeView(withIdentifier: NSUserInterfaceItemIdentifier("row"), owner: nil) as? OutlineRow) ?? OutlineRow()
        v.identifier = NSUserInterfaceItemIdentifier("row")
        v.set(h, indent: CGFloat(max(0, h.level - minLevel)) * 16)
        return v
    }

    func controlTextDidChange(_ obj: Notification) {
        let q = field.stringValue.trimmingCharacters(in: .whitespaces)
        shown = q.isEmpty ? all : all.filter { $0.text.range(of: q, options: [.caseInsensitive, .diacriticInsensitive]) != nil }
        table.reloadData()
        if !shown.isEmpty { table.selectRowIndexes(IndexSet(integer: 0), byExtendingSelection: false) }
    }

    func control(_ control: NSControl, textView: NSTextView, doCommandBy sel: Selector) -> Bool {
        switch sel {
        case #selector(NSResponder.moveDown(_:)): move(1); return true
        case #selector(NSResponder.moveUp(_:)): move(-1); return true
        case #selector(NSResponder.insertNewline(_:)): jumpSelected(); return true
        case #selector(NSResponder.cancelOperation(_:)): close(nil); return true
        default: return false
        }
    }

    private func move(_ d: Int) {
        guard !shown.isEmpty else { return }
        let r = min(max((table.selectedRow < 0 ? -1 : table.selectedRow) + d, 0), shown.count - 1)
        table.selectRowIndexes(IndexSet(integer: r), byExtendingSelection: false)
        table.scrollRowToVisible(r)
    }

    @objc private func jumpSelected() {
        let r = table.selectedRow >= 0 ? table.selectedRow : table.clickedRow
        close(r >= 0 && r < shown.count ? shown[r].id : nil)
    }

    private func close(_ id: UInt32?) {
        panel.sheetParent?.endSheet(panel)
        panel.orderOut(nil)
        finish(id)
    }
}

private final class OutlineRow: NSTableCellView {
    private let title = NSTextField(labelWithString: "")
    private let rollup = NSTextField(labelWithString: "")
    private var lead: NSLayoutConstraint!

    init() {
        super.init(frame: .zero)
        title.lineBreakMode = .byTruncatingTail
        rollup.font = Fonts.ui(11.5).withMonospacedDigits()
        rollup.textColor = Theme.secondary
        rollup.alignment = .right
        for v in [title, rollup] {
            v.translatesAutoresizingMaskIntoConstraints = false
            addSubview(v)
        }
        lead = title.leadingAnchor.constraint(equalTo: leadingAnchor, constant: 10)
        NSLayoutConstraint.activate([
            lead,
            title.centerYAnchor.constraint(equalTo: centerYAnchor),
            title.trailingAnchor.constraint(lessThanOrEqualTo: rollup.leadingAnchor, constant: -10),
            rollup.trailingAnchor.constraint(equalTo: trailingAnchor, constant: -12),
            rollup.centerYAnchor.constraint(equalTo: centerYAnchor),
        ])
        rollup.setContentCompressionResistancePriority(.required, for: .horizontal)
    }

    required init?(coder: NSCoder) { fatalError("not coded") }

    func set(_ h: OutlineSheet.Heading, indent: CGFloat) {
        lead.constant = 10 + indent
        title.stringValue = h.text
        title.font = Fonts.serif(h.level <= 2 ? 15 : 14, weight: h.level <= 1 ? .semibold : .regular)
        title.textColor = h.level >= 4 ? Theme.secondary : Theme.text
        rollup.stringValue = h.total > 0 ? "\(h.done)/\(h.total)" : ""
        rollup.textColor = h.total > 0 && h.done == h.total ? Theme.accent : Theme.secondary
    }
}

private extension NSFont {
    func withMonospacedDigits() -> NSFont {
        let d = fontDescriptor.addingAttributes([.featureSettings: [[
            NSFontDescriptor.FeatureKey.typeIdentifier: kNumberSpacingType,
            NSFontDescriptor.FeatureKey.selectorIdentifier: kMonospacedNumbersSelector,
        ]]])
        return NSFont(descriptor: d, size: pointSize) ?? self
    }
}
