import AppKit

/// One document window. Rows of the table are blocks; only visible rows (plus
/// about one screen of overscan) are rendered, from the core's render ops.
final class ReaderController: NSWindowController, NSWindowDelegate, NSTableViewDataSource, NSTableViewDelegate,
    NSTextViewDelegate, NSSearchFieldDelegate, NSMenuItemValidation {

    let url: URL
    let core: CoreDoc
    var onClose: ((ReaderController) -> Void)?

    private(set) var infos: [BlockInfo] = []
    private var heights: [UInt32: Float] = [:]          // exact row heights at the current width
    private var wideBlocks: [UInt32: (container: Float, content: Float)] = [:]   // unwrapped code, wide tables
    private let cache = BlockCache(capacity: 512)
    private var renderer: Renderer
    private let measurer = Measurer()
    private(set) var textWidth: CGFloat

    private let root = RootView()
    private let scrollView = NSScrollView()
    private let table = ReaderTable()
    private let header = HeaderView()
    private let toast = ToastView()
    private let findBar = FindBar()

    private(set) var follow = false
    private var adjusting = false
    private var watcher: FileWatcher?
    private var seenTimer: Timer?
    private var seenSince: [UInt32: CFTimeInterval] = [:]
    private var summary: [String: Any] = [:]
    private var unseen = 0
    /// Blocks removed since everything was last marked seen (a deletion leaves a trace).
    private var removedUnseen = 0
    /// Folded sections, by heading id: they survive live updates (re-applied after each reload).
    private var folded = Set<UInt32>()
    private var deleted = false
    private var pointerNearTop = false
    private var hideHeader: DispatchWorkItem?
    private var deferredRows = IndexSet()

    private var findQuery: String?
    private var findHits: [UInt32] = []
    private var findSet = Set<UInt32>()
    private var findIndex = -1
    private var findWork: DispatchWorkItem?
    private var outline: OutlineSheet?

    /// Top inset follows the window chrome: title bar, plus the tab bar when tabs show.
    private var insets = NSEdgeInsets(top: 44, left: 0, bottom: 96, right: 0)
    private var layoutObservation: NSKeyValueObservation?

    /// B6 timing of this window's open, by stage (ms).
    private(set) var openTimes: [(String, Double)] = []
    /// CPU time the background thread spent opening the document in the core.
    private(set) var coreCpuMs = 0.0

    convenience init(url: URL) throws {
        let t0 = CACurrentMediaTime()
        let core = try CoreDoc(path: url.path)
        try self.init(url: url, core: core, window: ReaderController.makeWindow(url: url))
        openTimes.insert(("core_open", (CACurrentMediaTime() - t0) * 1000), at: 0)
    }

    /// Opens the document in the core on a background thread while the window
    /// is created on the main thread (B6): the two no longer add up.
    static func open(url: URL) throws -> ReaderController {
        let t0 = CACurrentMediaTime()
        var result: Result<CoreDoc, Error>?
        var coreMs = 0.0
        let done = DispatchSemaphore(value: 0)
        var coreCpu = 0.0
        DispatchQueue.global(qos: .userInteractive).async {
            let s = CACurrentMediaTime()
            let c = clock_gettime_nsec_np(CLOCK_THREAD_CPUTIME_ID)
            result = Result { try CoreDoc(path: url.path) }
            coreMs = (CACurrentMediaTime() - s) * 1000
            coreCpu = Double(clock_gettime_nsec_np(CLOCK_THREAD_CPUTIME_ID) - c) / 1e6
            done.signal()
        }
        let window = makeWindow(url: url)
        let windowMs = (CACurrentMediaTime() - t0) * 1000
        done.wait()
        let r = try ReaderController(url: url, core: result!.get(), window: window)
        r.openTimes.insert(("core_open_bg", coreMs), at: 0)
        r.coreCpuMs = coreCpu
        r.openTimes.insert(("window_create", windowMs), at: 1)
        return r
    }

    static func makeWindow(url: URL) -> NSWindow {
        let screen = NSScreen.main?.visibleFrame ?? NSRect(x: 0, y: 0, width: 1440, height: 900)
        let w = min(1000, screen.width - 40)
        let h = min(760, screen.height - 40)
        let rect = NSRect(x: screen.midX - w / 2, y: screen.minY + (screen.height - h) / 2, width: w, height: h)
        let window = NSWindow(contentRect: rect, styleMask: [.titled, .closable, .miniaturizable, .resizable, .fullSizeContentView],
                              backing: .buffered, defer: false)
        window.titlebarAppearsTransparent = true
        window.titleVisibility = .hidden
        window.title = url.lastPathComponent
        window.representedURL = url
        window.backgroundColor = Theme.background
        // Documents open as tabs of one reader window, as in Typora (Jay, 2026-12-04).
        window.tabbingMode = .preferred
        window.tabbingIdentifier = "gloss.reader"
        window.isReleasedWhenClosed = false
        // A reader has no Tab order to keep. Recomputing the key view loop for
        // every new row view forced a layout pass per row: 11.5% of the main
        // thread while scrolling 10 MB (sample, 2026-12-04).
        window.autorecalculatesKeyViewLoop = false
        window.minSize = NSSize(width: 420, height: 300)
        window.acceptsMouseMovedEvents = true
        return window
    }

    init(url: URL, core: CoreDoc, window: NSWindow) throws {
        self.url = url
        self.core = core
        textWidth = 880
        renderer = Renderer(textWidth: 880)
        super.init(window: window)
        window.delegate = self
        layoutObservation = window.observe(\.contentLayoutRect, options: [.new]) { [weak self] _, _ in
            DispatchQueue.main.async { self?.adjustForChrome() }
        }
        // Size and position are remembered per document; the first open is centred at 1000 × 760.
        // Tabs share one frame: the reader window's size and place are remembered once.
        window.setFrameAutosaveName("Gloss Reader")
        buildViews()
        load()
    }

    required init?(coder: NSCoder) { fatalError("not coded") }

    // MARK: views

    private func buildViews() {
        guard let window else { return }
        root.frame = NSRect(origin: .zero, size: window.contentLayoutRect.size)
        window.contentView = root

        let col = NSTableColumn(identifier: NSUserInterfaceItemIdentifier("c"))
        col.resizingMask = .autoresizingMask
        table.addTableColumn(col)
        table.headerView = nil
        table.style = .plain
        table.intercellSpacing = .zero
        table.gridStyleMask = []
        table.selectionHighlightStyle = .none
        table.backgroundColor = .clear
        table.usesAutomaticRowHeights = false
        table.columnAutoresizingStyle = .uniformColumnAutoresizingStyle
        table.focusRingType = .none
        table.allowsColumnSelection = false
        table.allowsEmptySelection = true
        table.dataSource = self
        table.delegate = self
        table.reader = self

        scrollView.frame = root.bounds
        scrollView.autoresizingMask = [.width, .height]
        scrollView.documentView = table
        scrollView.hasVerticalScroller = true
        scrollView.autohidesScrollers = true
        scrollView.drawsBackground = false
        scrollView.automaticallyAdjustsContentInsets = false
        scrollView.contentInsets = insets
        scrollView.scrollerInsets = NSEdgeInsets(top: 0, left: 0, bottom: 0, right: 0)
        root.addSubview(scrollView)
        col.width = scrollView.contentSize.width

        let clip = scrollView.contentView
        clip.postsBoundsChangedNotifications = true
        clip.postsFrameChangedNotifications = true
        NotificationCenter.default.addObserver(self, selector: #selector(scrolled), name: NSView.boundsDidChangeNotification, object: clip)
        NotificationCenter.default.addObserver(self, selector: #selector(resized), name: NSView.frameDidChangeNotification, object: clip)

        header.frame = NSRect(x: 0, y: root.bounds.height - 34, width: root.bounds.width, height: 34)
        header.autoresizingMask = [.width, .minYMargin]
        root.addSubview(header)

        findBar.frame = NSRect(x: root.bounds.width - 330, y: root.bounds.height - 34 - 46, width: 314, height: 36)
        findBar.autoresizingMask = [.minXMargin, .minYMargin]
        findBar.field.delegate = self
        root.addSubview(findBar)

        toast.frame = NSRect(x: (root.bounds.width - 380) / 2, y: 22, width: 380, height: 30)
        toast.autoresizingMask = [.minXMargin, .maxXMargin, .maxYMargin]
        root.addSubview(toast)

        root.onPointer = { [weak self] p in self?.pointer(at: p) }
        root.onExit = { [weak self] in self?.pointer(at: .zero) }
        setTitlebarAlpha(0)
    }

    private func load() {
        var t = CACurrentMediaTime()
        func lap(_ name: String) {
            let n = CACurrentMediaTime()
            openTimes.append((name, (n - t) * 1000))
            t = n
        }
        infos = core.blocks()
        lap("block_meta")
        summary = core.summary()
        unseen = summary["unseen"] as? Int ?? 0
        removedUnseen = summary["removed_unseen"] as? Int ?? 0
        textWidth = computeTextWidth()
        renderer = Renderer(textWidth: textWidth)
        table.reloadData()
        lap("table_reload")
        setReadTop(-insets.top)
        // First paint needs only what is on screen; the overscan comes next turn.
        updateWindow(overscan: false)
        DispatchQueue.main.async { [weak self] in self?.updateWindow() }
        lap("first_screen_render")
        updateHeader()
        if unseen > 0 { flashHeader(3) }
        watcher = FileWatcher(path: url.path) { [weak self] in self?.reloadFromDisk() }
        seenTimer = Timer.scheduledTimer(withTimeInterval: 0.5, repeats: true) { [weak self] _ in self?.seenTick() }
        window?.makeFirstResponder(table)
    }

    // MARK: table data

    func numberOfRows(in tableView: NSTableView) -> Int { infos.count }

    func tableView(_ tableView: NSTableView, heightOfRow row: Int) -> CGFloat {
        guard row < infos.count else { return 1 }
        let b = infos[row]
        if let h = heights[b.id] { return CGFloat(h) }
        return RowMetrics.estimate(b, textWidth: textWidth)
    }

    func tableView(_ tableView: NSTableView, shouldSelectRow row: Int) -> Bool { false }

    func tableView(_ tableView: NSTableView, viewFor tableColumn: NSTableColumn?, row: Int) -> NSView? {
        guard row < infos.count else { return nil }
        let info = infos[row]
        var text = cache.get(info.id)
        if text == nil {
            let changed = ensureRendered(row..<min(row + 24, infos.count))
            if !changed.isEmpty { deferHeights(changed) }
            text = cache.get(info.id)
        }
        let v = (tableView.makeView(withIdentifier: BlockView.identifier, owner: nil) as? BlockView) ?? BlockView(frame: .zero)
        if folded.contains(info.id), let base = text {
            let t = NSMutableAttributedString(attributedString: base)
            let n = sectionRows(of: row).count
            t.append(NSAttributedString(string: "  ▸ \(n) block\(n == 1 ? "" : "s") folded",
                                        attributes: [.font: NSFont.systemFont(ofSize: 12), .foregroundColor: NSColor.secondaryLabelColor]))
            text = t
        }
        v.joinsAbove = info.cont != 0 && row > 0 && infos[row - 1].kind == info.kind
        v.joinsBelow = row + 1 < infos.count && infos[row + 1].cont != 0 && infos[row + 1].kind == info.kind
        let hit = findQuery != nil && findSet.contains(info.id)
        let current = findIndex >= 0 && findIndex < findHits.count && findHits[findIndex] == info.id
        let wide = wideBlocks[info.id]
        v.configure(id: info.id, info: info, text: text ?? NSAttributedString(), textWidth: textWidth,
                    containerWidth: wide.map { CGFloat($0.container) } ?? textWidth,
                    contentWidth: wide.map { CGFloat($0.content) } ?? textWidth,
                    reader: self, highlight: hit ? findQuery : nil, current: current)
        return v
    }

    // MARK: windowing

    private var clip: NSClipView { scrollView.contentView }
    private var readTop: CGFloat { clip.bounds.minY + insets.top }
    private var readHeight: CGFloat { max(clip.bounds.height - insets.top - insets.bottom, 100) }

    /// Column width for the current mode: the window minus side padding (40 pt,
    /// 24 pt when narrow), capped at 880 pt (Wide) or ~68 characters (Narrow).
    private func computeTextWidth() -> CGFloat {
        let w = clip.bounds.width
        let avail = w - 2 * (w < 640 ? 24 : 40)
        let cap: CGFloat
        switch ColumnMode.current {
        case .wide: cap = Theme.wideColumn
        case .narrow: cap = Theme.measureWidth
        case .full: cap = .greatestFiniteMagnitude
        }
        return min(cap, max(200, avail)).rounded()
    }

    private func visibleRows() -> Range<Int> {
        guard !infos.isEmpty else { return 0..<0 }
        let r = table.rows(in: clip.bounds)
        guard r.location != NSNotFound, r.length > 0 else { return 0..<0 }
        return r.location..<min(r.location + r.length, infos.count)
    }

    /// Renders and measures rows in `range` that are not cached; returns rows whose height changed.
    @discardableResult
    private func ensureRendered(_ range: Range<Int>) -> [Int] {
        var changed: [Int] = []
        var r = max(range.lowerBound, 0)
        let end = min(range.upperBound, infos.count)
        while r < end {
            let id = infos[r].id
            if heights[id] != nil && cache.contains(id) { r += 1; continue }
            var e = r + 1
            while e < end && !(heights[infos[e].id] != nil && cache.contains(infos[e].id)) { e += 1 }
            guard let w = try? core.window(row: r, count: e - r),
                  let blocks = w["blocks"] as? [[String: Any]], !blocks.isEmpty else { break }
            let start = w["index"] as? Int ?? r
            var images: [String: [[String: Any]]] = [:]
            for im in w["images"] as? [[String: Any]] ?? [] {
                if let b = im["block"] as? String { images[b, default: []].append(im) }
            }
            for (i, b) in blocks.enumerated() {
                let row = start + i
                guard row < infos.count, let bid = parseBlockId(b["id"]), bid == infos[row].id else { continue }
                let info = infos[row]
                let rendered = renderer.render(ops: b["ops"] as? [Any] ?? [], kind: info.kind,
                                               images: images[b["id"] as? String ?? ""] ?? [])
                let text = rendered.text
                cache.set(bid, text)
                var th: CGFloat = 0
                if text.length > 0 {
                    if let lw = rendered.layoutWidth {
                        let container = lw.isInfinite ? 10_000_000 : lw
                        let m = measurer.measure(text, width: container)
                        th = m.height
                        let content = lw.isInfinite ? m.width + 16 : lw
                        if content > textWidth + 0.5 {
                            wideBlocks[bid] = (Float(container), Float(content))
                            th += 10 // room for the overlay scroller
                        } else {
                            wideBlocks.removeValue(forKey: bid)
                        }
                    } else {
                        wideBlocks.removeValue(forKey: bid)
                        th = measurer.measure(text, width: textWidth).height
                    }
                }
                var h = RowMetrics.height(kind: info.kind, level: info.level, textHeight: th, isEmpty: text.length == 0)
                // Chunks of one block join without the padding between blocks (decision 0008).
                let pads = RowMetrics.pads(kind: info.kind, level: info.level)
                if info.cont != 0 && row > 0 && infos[row - 1].kind == info.kind { h -= pads.top }
                if row + 1 < infos.count && infos[row + 1].cont != 0 && infos[row + 1].kind == info.kind { h -= pads.bottom }
                let old = heights[bid].map { CGFloat($0) } ?? RowMetrics.estimate(info, textWidth: textWidth)
                heights[bid] = Float(h)
                if abs(old - h) > 0.25 { changed.append(row) }
            }
            r = max(start + blocks.count, r + 1)
        }
        return changed
    }

    private func noteHeights<S: Sequence>(_ rows: S) where S.Element == Int {
        let set = IndexSet(rows.filter { $0 < infos.count })
        guard !set.isEmpty else { return }
        NSAnimationContext.beginGrouping()
        NSAnimationContext.current.duration = 0
        table.noteHeightOfRows(withIndexesChanged: set)
        NSAnimationContext.endGrouping()
        table.tile()
    }

    private func deferHeights(_ rows: [Int]) {
        let wasEmpty = deferredRows.isEmpty
        rows.forEach { deferredRows.insert($0) }
        guard wasEmpty else { return }
        DispatchQueue.main.async { [weak self] in
            guard let self else { return }
            let rows = self.deferredRows
            self.deferredRows = IndexSet()
            let a = self.captureAnchor()
            self.noteHeights(rows)
            self.restore(a)
        }
    }

    /// Visible rows ± about one screen are rendered and measured; height corrections keep the anchor.
    /// Renders and measures the visible rows, plus a screen of overscan each
    /// side unless `overscan` is false (the first paint: overscan follows).
    private func updateWindow(overscan: Bool = true) {
        guard !adjusting, !infos.isEmpty else { return }
        for _ in 0..<4 {
            let vis = visibleRows()
            let span = overscan ? max(vis.count, 8) : 0
            let lo = max(0, vis.lowerBound - span)
            let hi = min(infos.count, vis.upperBound + span)
            let changed = ensureRendered(lo..<hi)
            if changed.isEmpty { break }
            let a = captureAnchor()
            noteHeights(changed)
            restore(a)
        }
    }

    @objc private func scrolled(_ n: Notification) {
        if adjusting { return }
        // During a scroll, a frame renders only what is on screen; the overscan
        // is filled a few rows per run-loop turn, so no frame pays for a whole
        // screen of new rows at once (B11).
        updateWindow(overscan: false)
        scheduleOverscan()
    }

    private var overscanPending = false

    private func scheduleOverscan() {
        guard !overscanPending else { return }
        overscanPending = true
        DispatchQueue.main.async { [weak self] in self?.fillOverscan() }
    }

    /// Renders up to 6 missing rows around the viewport (nearest first), then
    /// yields; reschedules itself until the overscan is complete.
    private func fillOverscan() {
        overscanPending = false
        guard !adjusting, !infos.isEmpty else { return }
        let vis = visibleRows()
        let span = max(vis.count, 8)
        var missing: [Int] = []
        for d in 0..<span {
            for r in [vis.upperBound + d, vis.lowerBound - 1 - d] where r >= 0 && r < infos.count {
                let id = infos[r].id
                if heights[id] == nil || !cache.contains(id) { missing.append(r) }
            }
            if missing.count >= 6 { break }
        }
        guard !missing.isEmpty else { return }
        var changed: [Int] = []
        for r in missing.prefix(6) { changed += ensureRendered(r..<(r + 1)) }
        if !changed.isEmpty { deferHeights(changed) }
        scheduleOverscan()
    }

    @objc private func resized(_ n: Notification) {
        if let col = table.tableColumns.first, abs(col.width - clip.bounds.width) > 0.5 { col.width = clip.bounds.width }
        relayoutColumn(force: false)
    }

    /// Reflows for a new column width (window resize or View › Column Width), keeping the anchor.
    func relayoutColumn(force: Bool) {
        let w = computeTextWidth()
        guard force || abs(w - textWidth) > 0.5 else { return }
        let a = captureAnchor()
        textWidth = w
        renderer = Renderer(textWidth: w)
        cache.removeAll()
        heights.removeAll()
        wideBlocks.removeAll()
        table.reloadData()
        applyFolds()
        restore(a)
        updateWindow()
    }

    /// Where Copy Block and Copy Link to Block write: the system clipboard, or a
    /// private pasteboard named by GLOSS_PASTEBOARD, so tests never touch Jay's.
    static let pasteboard: NSPasteboard = ProcessInfo.processInfo.environment["GLOSS_PASTEBOARD"]
        .map { NSPasteboard(name: NSPasteboard.Name($0)) } ?? .general

    // MARK: tab bar

    /// Keeps the first line clear of the title bar and, when shown, the tab bar.
    private func adjustForChrome() {
        guard let w = window, let cv = w.contentView else { return }
        let chrome = max(28, cv.bounds.height - w.contentLayoutRect.height)
        let top = chrome + 16
        guard abs(insets.top - top) > 0.5 else { return }
        let a = captureAnchor()
        insets.top = top
        scrollView.contentInsets = insets
        findBar.frame.origin.y = root.bounds.height - chrome - 6 - findBar.frame.height
        restore(a)
        updateWindow()
    }

    // MARK: folding

    func blockId(atRow row: Int) -> UInt32? { row >= 0 && row < infos.count ? infos[row].id : nil }

    /// The text view of a visible row (test driver).
    func textView(atRow row: Int) -> BlockTextView? {
        guard let cell = table.view(atColumn: 0, row: row, makeIfNecessary: false) else { return nil }
        return cell.firstSubview(of: BlockTextView.self)
    }

    func isHeading(_ id: UInt32) -> Bool {
        guard let r = core.row(of: id) else { return false }
        return infos[r].kind == Kind.heading
    }

    /// Rows a heading's section spans: after it, up to the next heading of the same or a higher level.
    private func sectionRows(of row: Int) -> Range<Int> {
        guard row < infos.count, infos[row].kind == Kind.heading else { return row..<row }
        let level = infos[row].level
        var end = row + 1
        while end < infos.count && !(infos[end].kind == Kind.heading && infos[end].level <= level) { end += 1 }
        return (row + 1)..<end
    }

    private func headingRow(atOrAbove row: Int) -> Int? {
        var r = min(row, infos.count - 1)
        while r >= 0 {
            if infos[r].kind == Kind.heading { return r }
            r -= 1
        }
        return nil
    }

    /// Hides exactly the sections of the folded headings that still exist.
    private func applyFolds() {
        let hidden = table.hiddenRowIndexes
        if !hidden.isEmpty { table.unhideRows(at: hidden, withAnimation: []) }
        guard !folded.isEmpty else { return }
        var hide = IndexSet()
        var present = Set<UInt32>()
        for (row, info) in infos.enumerated() where folded.contains(info.id) {
            present.insert(info.id)
            hide.insert(integersIn: sectionRows(of: row))
        }
        folded = present
        if !hide.isEmpty { table.hideRows(at: hide, withAnimation: []) }
    }

    func toggleFold(block id: UInt32) {
        guard let row = core.row(of: id), infos[row].kind == Kind.heading else { return }
        let a = captureAnchor()
        if folded.contains(id) { folded.remove(id) } else if !sectionRows(of: row).isEmpty { folded.insert(id) }
        applyFolds()
        table.reloadData(forRowIndexes: IndexSet(integer: row), columnIndexes: IndexSet(integer: 0))
        restore(a)
        updateWindow()
    }

    /// Unfolds every folded section that contains `row`.
    private func unfoldAround(_ row: Int) {
        var r = row
        var changed = false
        while let h = headingRow(atOrAbove: r - 1) {
            if folded.contains(infos[h].id) && sectionRows(of: h).contains(row) {
                folded.remove(infos[h].id)
                changed = true
            }
            r = h
            if r == 0 { break }
        }
        if changed {
            applyFolds()
            table.reloadData()
            applyFolds()
        }
    }

    @objc func foldSection(_ sender: Any?) {
        guard let h = headingRow(atOrAbove: firstReadRow()), !folded.contains(infos[h].id) else { return }
        toggleFold(block: infos[h].id)
    }

    @objc func unfoldSection(_ sender: Any?) {
        let top = firstReadRow()
        if let h = headingRow(atOrAbove: top), folded.contains(infos[h].id) { toggleFold(block: infos[h].id) }
    }

    @objc func unfoldAll(_ sender: Any?) {
        guard !folded.isEmpty else { return }
        let a = captureAnchor()
        folded.removeAll()
        applyFolds()
        table.reloadData()
        restore(a)
        updateWindow()
    }

    // MARK: anchoring

    private struct AnchorItem { let id: UInt32; let row: Int; let offset: CGFloat }

    private func captureAnchor() -> [AnchorItem] {
        let vis = visibleRows()
        guard !vis.isEmpty else { return [] }
        let top = readTop
        var first = vis.lowerBound
        while first < vis.upperBound - 1 && table.rect(ofRow: first).maxY <= top { first += 1 }
        return (first..<min(first + 6, vis.upperBound)).map {
            AnchorItem(id: infos[$0].id, row: $0, offset: table.rect(ofRow: $0).minY - top)
        }
    }

    private func restore(_ anchor: [AnchorItem]) {
        guard !anchor.isEmpty, !infos.isEmpty else { return }
        for a in anchor {
            let row: Int? = (a.row < infos.count && infos[a.row].id == a.id) ? a.row : core.row(of: a.id)
            if let row {
                setReadTop(table.rect(ofRow: row).minY - a.offset)
                return
            }
        }
        let f = anchor[0]
        setReadTop(table.rect(ofRow: min(f.row, infos.count - 1)).minY - f.offset)
    }

    private func setReadTop(_ y: CGFloat) {
        var origin = y - insets.top
        let maxOrigin = max(-insets.top, table.frame.height + insets.bottom - clip.bounds.height)
        origin = min(max(origin, -insets.top), maxOrigin)
        guard abs(origin - clip.bounds.minY) > 0.01 else { return }
        adjusting = true
        clip.setBoundsOrigin(NSPoint(x: clip.bounds.minX, y: origin))
        scrollView.reflectScrolledClipView(clip)
        adjusting = false
    }

    private func measureAround(_ row: Int) {
        let n = infos.count
        guard n > 0 else { return }
        let span = max(Int(readHeight / 22), 16)
        let changed = ensureRendered(max(0, row - 4)..<min(n, row + span))
        noteHeights(changed)
    }

    func scroll(toRow row: Int, fraction: CGFloat = 0) {
        guard row >= 0, row < infos.count else { return }
        if table.hiddenRowIndexes.contains(row) { unfoldAround(row) }
        measureAround(row)
        setReadTop(table.rect(ofRow: row).minY - 10 - readHeight * fraction)
        updateWindow()
    }

    func scrollToTop() {
        setReadTop(-insets.top)
        updateWindow()
    }

    func scrollToBottom() {
        let n = infos.count
        guard n > 0 else { return }
        noteHeights(ensureRendered(max(0, n - max(Int(readHeight / 20), 30))..<n))
        setReadTop(.greatestFiniteMagnitude)
        updateWindow()
        setReadTop(.greatestFiniteMagnitude)
    }

    func page(_ dir: Int) {
        setReadTop(readTop + CGFloat(dir) * (readHeight - 64))
        updateWindow()
    }

    func line(_ dir: Int) {
        setReadTop(readTop + CGFloat(dir) * 52)
        updateWindow()
    }

    // MARK: live updates

    private func reloadFromDisk() {
        do {
            if let cs = try core.refresh() {
                deleted = false
                apply(cs)
            } else if deleted {
                deleted = false
                updateHeader()
            }
        } catch {
            if !FileManager.default.fileExists(atPath: url.path) {
                deleted = true
                updateHeader()
                flashHeader(4)
            }
        }
    }

    /// Applies a ChangeSet: keep the reader's place, unless following.
    func apply(_ cs: [String: Any]) {
        let t0 = CACurrentMediaTime()
        let anchor = captureAnchor()
        var touched: [UInt32] = []
        for key in ["changed", "removed"] { touched += (cs[key] as? [Any] ?? []).compactMap(parseBlockId) }
        touched += (cs["inserted"] as? [[String: Any]] ?? []).compactMap { parseBlockId($0["id"]) }
        for id in touched {
            cache.remove(id)
            heights.removeValue(forKey: id)
            wideBlocks.removeValue(forKey: id)
            seenSince.removeValue(forKey: id)
        }
        infos = core.blocks()
        summary = core.summary()
        unseen = cs["unseen"] as? Int ?? summary["unseen"] as? Int ?? unseen
        removedUnseen = cs["removed_unseen"] as? Int ?? removedUnseen
        let t1 = CACurrentMediaTime()
        table.reloadData()
        applyFolds()
        let t2 = CACurrentMediaTime()
        if follow {
            if cs["tail"] as? Bool == true {
                scrollToBottom()
            } else if let f = parseBlockId(cs["focus"]), let row = core.row(of: f) {
                scroll(toRow: row, fraction: 0.25)
            } else {
                restore(anchor)
                updateWindow()
            }
        } else {
            restore(anchor)
            updateWindow()
        }
        let t3 = CACurrentMediaTime()
        if let q = findQuery { runSearch(q, jump: false) }
        updateHeader()
        let t4 = CACurrentMediaTime()
        table.displayIfNeeded()
        let t5 = CACurrentMediaTime()
        // A reload recycles row views; if focus was in one of them it falls
        // back to the window and keys stop scrolling. Give it to the table.
        if let w = window, w.attachedSheet == nil, findBar.isHidden {
            let r = w.firstResponder
            if r === w || (r as? NSView)?.window == nil { w.makeFirstResponder(table) }
        }
        // Text first; the header fades in on the next turn of the run loop.
        DispatchQueue.main.async { [weak self] in self?.flashHeader(2.5) }
        Debug.log(String(format: "change version=%@ apply_ms=%.2f (core %.2f, reload %.2f, window %.2f, header %.2f, draw %.2f) wall=%.3f",
                         "\(cs["version"] ?? "?")", (t5 - t0) * 1000, (t1 - t0) * 1000, (t2 - t1) * 1000, (t3 - t2) * 1000,
                         (t4 - t3) * 1000, (t5 - t4) * 1000, Date().timeIntervalSince1970))
    }

    // MARK: change marks and seen

    private func seenTick() {
        // Marks the pane (or another window) recorded reach this one live.
        if let n = core.syncSeen() {
            unseen = n
            let fresh = core.blocks()
            if fresh.count == infos.count {
                for i in infos.indices where infos[i].changed != 0 && fresh[i].changed == 0 { markSeen(row: i) }
            }
            updateHeader()
        }
        guard let window, window.isVisible, window.occlusionState.contains(.visible), !infos.isEmpty else { return }
        let top = readTop, bottom = clip.bounds.maxY - insets.bottom
        let now = CACurrentMediaTime()
        var visible = Set<UInt32>()
        var rowOf: [UInt32: Int] = [:]
        for row in visibleRows() where infos[row].changed != 0 {
            let r = table.rect(ofRow: row)
            let full = (r.minY >= top - 1 && r.maxY <= bottom + 1) || (r.minY <= top && r.maxY >= bottom)
            if full {
                visible.insert(infos[row].id)
                rowOf[infos[row].id] = row
            }
        }
        seenSince = seenSince.filter { visible.contains($0.key) }
        var ready: [UInt32] = []
        for id in visible {
            if let t = seenSince[id] {
                if now - t >= 1.0 { ready.append(id) }
            } else {
                seenSince[id] = now
            }
        }
        guard !ready.isEmpty else { return }
        unseen = core.seen(ready)
        for id in ready {
            seenSince.removeValue(forKey: id)
            if let row = rowOf[id] { markSeen(row: row) }
        }
        updateHeader()
    }

    private func markSeen(row: Int) {
        infos[row].changed = 0
        (table.view(atColumn: 0, row: row, makeIfNecessary: false) as? BlockView)?.changed = false
    }

    @objc func markAllSeen(_ sender: Any?) {
        unseen = core.seen(nil)
        removedUnseen = 0
        for i in infos.indices where infos[i].changed != 0 { infos[i].changed = 0 }
        for row in visibleRows() { (table.view(atColumn: 0, row: row, makeIfNecessary: false) as? BlockView)?.changed = false }
        updateHeader()
    }

    private func firstReadRow() -> Int {
        let vis = visibleRows()
        var r = vis.lowerBound
        while r < vis.upperBound - 1 && table.rect(ofRow: r).minY < readTop - 2 { r += 1 }
        return r
    }

    @objc func nextChange(_ sender: Any?) {
        let start = firstReadRow() + 1
        if let row = (start..<infos.count).first(where: { infos[$0].changed != 0 && infos[$0].kind != Kind.frontMatter }) {
            scroll(toRow: row, fraction: 0.2)
        } else {
            toast.show("No changes below")
        }
    }

    @objc func previousChange(_ sender: Any?) {
        let start = firstReadRow()
        if let row = (0..<start).reversed().first(where: { infos[$0].changed != 0 && infos[$0].kind != Kind.frontMatter }) {
            scroll(toRow: row, fraction: 0.2)
        } else {
            toast.show("No changes above")
        }
    }

    // MARK: tasks, links, copy

    func toggleTask(block id: UInt32, token: String) {
        let parts = token.split(separator: ":")
        guard parts.count == 2, let item = UInt32(parts[0]) else { return }
        let checked = parts[1] == "1"
        do {
            if let cs = try core.toggleTask(id: id, item: item, done: !checked) { apply(cs) }
        } catch let e as CoreError where e.isVersionConflict {
            reloadFromDisk()
            toast.show("The file changed on disk. Refreshed; try again.")
        } catch {
            toast.show("Could not update the task: \(error)")
        }
    }

    func textView(_ textView: NSTextView, clickedOnLink link: Any, at charIndex: Int) -> Bool {
        let href: String
        if let u = link as? URL { href = u.absoluteString } else if let s = link as? String { href = s } else { return true }
        openLink(href)
        return true
    }

    /// Goes to a fragment of this document: `#b-<id>` (a copied block link) or a heading slug.
    @discardableResult
    func goTo(fragment raw: String) -> Bool {
        let frag = (raw.hasPrefix("#") ? String(raw.dropFirst()) : raw).removingPercentEncoding ?? raw
        guard !frag.isEmpty else { return false }
        // Block ids and the core's own anchors pass as they are; anything else is a heading slug.
        let isAnchor = frag.range(of: #"^(b-[0-9a-f]{8}|top|tail|[iho]:.+)$"#, options: .regularExpression) != nil
        let anchor = isAnchor ? frag : "h:" + frag
        guard let row = core.row(forAnchor: anchor) else {
            toast.show("No such heading or block: #\(frag)")
            return false
        }
        scroll(toRow: row)
        return true
    }

    func openLink(_ raw: String) {
        let href = raw.trimmingCharacters(in: .whitespaces)
        if href.hasPrefix("#") {
            goTo(fragment: href)
            return
        }
        let lower = href.lowercased()
        if lower.hasPrefix("http://") || lower.hasPrefix("https://") {
            if let u = URL(string: href) { NSWorkspace.shared.open(u) }
            return
        }
        if lower.contains(":") && !lower.hasPrefix("file:") && !lower.hasPrefix("/") {
            // Allow `path:line`; refuse other schemes.
            let head = String(href.split(separator: ":").first ?? "")
            if head.contains("/") == false && head.contains(".") == false { return }
        }
        var path = href.hasPrefix("file://") ? (URL(string: href)?.path ?? href) : (href.removingPercentEncoding ?? href)
        var fragment: String?
        if href.hasPrefix("file://"), let f = URL(string: href)?.fragment { fragment = f }
        if let hash = path.firstIndex(of: "#") {
            fragment = String(path[path.index(after: hash)...])
            path = String(path[..<hash])
        }
        var line: Int?
        if let m = path.range(of: #":\d+(:\d+)?$"#, options: .regularExpression) {
            line = Int(path[m].dropFirst().split(separator: ":").first ?? "")
            path.removeSubrange(m)
        }
        if let f = fragment, line == nil, let m = f.range(of: #"^L\d+$"#, options: .regularExpression) {
            line = Int(f[m].dropFirst())   // GitHub style `file.rs#L42`
            fragment = nil
        }
        let base = url.deletingLastPathComponent()
        let target = path.hasPrefix("/") ? URL(fileURLWithPath: path) : base.appendingPathComponent(path).standardizedFileURL
        guard FileManager.default.fileExists(atPath: target.path) else {
            toast.show("Not found: \(path)")
            return
        }
        if ["md", "markdown", "mdown"].contains(target.pathExtension.lowercased()) {
            if target.resolvingSymlinksInPath() == url.resolvingSymlinksInPath() {
                if let f = fragment { goTo(fragment: f) }
            } else {
                (NSApp.delegate as? AppDelegate)?.open(target, fragment: fragment)
            }
        } else if let line, let code = Self.vsCode {
            // `path:42` opens at the line where an editor can be told so; else the default app.
            let p = Process()
            p.executableURL = URL(fileURLWithPath: code)
            p.arguments = ["-g", "\(target.path):\(line)"]
            try? p.run()
        } else {
            NSWorkspace.shared.open(target)
        }
    }

    /// VS Code's command-line launcher, when installed: it can open a file at a line.
    static let vsCode: String? = ["/usr/local/bin/code", "/opt/homebrew/bin/code",
                                  "/Applications/Visual Studio Code.app/Contents/Resources/app/bin/code"]
        .first { FileManager.default.isExecutableFile(atPath: $0) }

    @objc func copyBlock(_ sender: NSMenuItem) {
        guard let s = core.blockSource(UInt32(truncatingIfNeeded: sender.tag)) else { return }
        ReaderController.pasteboard.clearContents()
        ReaderController.pasteboard.setString(s, forType: .string)
    }

    @objc func copyBlockLink(_ sender: NSMenuItem) {
        ReaderController.pasteboard.clearContents()
        ReaderController.pasteboard.setString("\(url.path)#\(blockIdString(UInt32(truncatingIfNeeded: sender.tag)))", forType: .string)
    }

    // MARK: follow

    func say(_ text: String) { toast.show(text) }

    @objc func toggleFollow(_ sender: Any?) {
        follow.toggle()
        toast.show(follow ? "Following changes" : "Follow off")
        if follow { scrollToBottom() }
        updateHeader()
    }

    // MARK: header

    private func updateHeader() {
        var parts: [String] = []
        let title = (summary["title"] as? String).flatMap { $0.isEmpty ? nil : $0 } ?? url.lastPathComponent
        parts.append(title)
        if let s = summary["status"] as? String, !s.isEmpty { parts.append(s) }
        if let o = summary["owner"] as? String, !o.isEmpty { parts.append(o) }
        if let u = summary["updated"] as? String, !u.isEmpty { parts.append("updated \(u)") }
        var fraction: CGFloat = 0
        if let p = summary["progress"] as? [String: Any], let d = p["done"] as? Int, let t = p["total"] as? Int, t > 0 {
            parts.append("\(d)/\(t)")
            fraction = CGFloat(d) / CGFloat(t)
        }
        if unseen > 0 { parts.append("● \(unseen) changed") }
        if removedUnseen > 0 { parts.append("\(removedUnseen) removed") }
        if follow { parts.append("following") }
        if deleted { parts.append("deleted") }
        header.label.stringValue = parts.joined(separator: "  ·  ")
        header.progress.fraction = fraction
    }

    private var hasTabs: Bool { (window?.tabbedWindows?.count ?? 1) > 1 }

    private func setTitlebarAlpha(_ a: CGFloat) {
        guard let bar = window?.standardWindowButton(.closeButton)?.superview else { return }
        // With tabs, the tab bar (which lives in the title bar) stays visible.
        let target = hasTabs ? 1 : a
        if target == bar.alphaValue { return }
        bar.animator().alphaValue = target
    }

    /// Called when this window's tab group gains or loses a tab.
    func refreshChrome() {
        setTitlebarAlpha(hasTabs ? 1 : (pointerNearTop ? 1 : 0))
        adjustForChrome()
    }

    private func showHeader() {
        hideHeader?.cancel()
        NSAnimationContext.runAnimationGroup { ctx in
            ctx.duration = 0.18
            header.animator().alphaValue = 1
        }
        setTitlebarAlpha(1)
    }

    private func scheduleHideHeader(_ after: Double) {
        hideHeader?.cancel()
        let w = DispatchWorkItem { [weak self] in
            guard let self, !self.pointerNearTop else { return }
            NSAnimationContext.runAnimationGroup { ctx in
                ctx.duration = 0.35
                self.header.animator().alphaValue = 0
            }
            self.setTitlebarAlpha(0)
        }
        hideHeader = w
        DispatchQueue.main.asyncAfter(deadline: .now() + after, execute: w)
    }

    private func flashHeader(_ seconds: Double) {
        showHeader()
        scheduleHideHeader(seconds)
    }

    private func pointer(at p: NSPoint) {
        let near = p != .zero && p.y > root.bounds.height - 56
        if near && !pointerNearTop {
            pointerNearTop = true
            showHeader()
        } else if !near && pointerNearTop {
            pointerNearTop = false
            scheduleHideHeader(0.6)
        }
    }

    @objc func showHeaderAction(_ sender: Any?) { flashHeader(3) }

    // MARK: find

    @objc func showFind(_ sender: Any?) {
        findBar.isHidden = false
        window?.makeFirstResponder(findBar.field)
        findBar.field.selectText(nil)
    }

    func closeFind() {
        guard !findBar.isHidden || findQuery != nil else { return }
        findBar.isHidden = true
        findQuery = nil
        findHits = []
        findSet = []
        findIndex = -1
        findBar.count.stringValue = ""
        refreshHighlights()
        window?.makeFirstResponder(table)
    }

    func controlTextDidChange(_ obj: Notification) {
        guard (obj.object as? NSSearchField) === findBar.field else { return }
        findWork?.cancel()
        let q = findBar.field.stringValue
        let w = DispatchWorkItem { [weak self] in self?.runSearch(q, jump: true) }
        findWork = w
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.12, execute: w)
    }

    func control(_ control: NSControl, textView: NSTextView, doCommandBy sel: Selector) -> Bool {
        guard control === findBar.field else { return false }
        if sel == #selector(NSResponder.insertNewline(_:)) {
            if NSApp.currentEvent?.modifierFlags.contains(.shift) == true { findPrevious(nil) } else { findNext(nil) }
            return true
        }
        if sel == #selector(NSResponder.cancelOperation(_:)) {
            closeFind()
            return true
        }
        return false
    }

    private func runSearch(_ q: String, jump: Bool) {
        let query = q.trimmingCharacters(in: .newlines)
        guard !query.isEmpty else {
            findQuery = nil; findHits = []; findSet = []; findIndex = -1
            findBar.count.stringValue = ""
            refreshHighlights()
            return
        }
        let r = core.search(query, limit: 5000)
        var seen = Set<UInt32>()
        var hits: [UInt32] = []
        for h in r["hits"] as? [[String: Any]] ?? [] {
            if let id = parseBlockId(h["block"]), seen.insert(id).inserted { hits.append(id) }
        }
        findQuery = query
        findHits = hits
        findSet = seen
        findIndex = -1
        if jump, !hits.isEmpty {
            let from = firstReadRow()
            findIndex = hits.firstIndex { (core.row(of: $0) ?? -1) >= from } ?? 0
            if let row = core.row(of: hits[findIndex]) { scroll(toRow: row, fraction: 0.3) }
        }
        updateFindCount()
        refreshHighlights()
    }

    private func updateFindCount() {
        let more = findHits.count >= 5000 ? "+" : ""
        if findHits.isEmpty { findBar.count.stringValue = findQuery == nil ? "" : "No matches" }
        else if findIndex >= 0 { findBar.count.stringValue = "\(findIndex + 1) of \(findHits.count)\(more)" }
        else { findBar.count.stringValue = "\(findHits.count)\(more) blocks" }
    }

    @objc func findNext(_ sender: Any?) { stepFind(1) }
    @objc func findPrevious(_ sender: Any?) { stepFind(-1) }

    private func stepFind(_ d: Int) {
        if findQuery == nil {
            let q = findBar.field.stringValue
            if q.isEmpty { showFind(nil); return }
            runSearch(q, jump: true)
            return
        }
        guard !findHits.isEmpty else { return }
        findIndex = findIndex < 0 ? 0 : (findIndex + d + findHits.count) % findHits.count
        if let row = core.row(of: findHits[findIndex]) { scroll(toRow: row, fraction: 0.3) }
        updateFindCount()
        refreshHighlights()
    }

    private func refreshHighlights() {
        let cur = findIndex >= 0 && findIndex < findHits.count ? findHits[findIndex] : nil
        for row in visibleRows() {
            guard let v = table.view(atColumn: 0, row: row, makeIfNecessary: false) as? BlockView else { continue }
            let id = infos[row].id
            v.applyHighlight(findQuery != nil && findSet.contains(id) ? findQuery : nil, current: id == cur)
        }
    }

    // MARK: outline

    @objc func showOutline(_ sender: Any?) {
        guard let window, outline == nil else { return }
        let headings = (core.outline()["headings"] as? [[String: Any]] ?? []).compactMap { h -> OutlineSheet.Heading? in
            guard let id = parseBlockId(h["id"]) else { return nil }
            return OutlineSheet.Heading(id: id, level: h["level"] as? Int ?? 1, text: h["text"] as? String ?? "",
                                        done: h["done"] as? Int ?? 0, total: h["total"] as? Int ?? 0)
        }
        let here = firstReadRow()
        var current: UInt32?
        for h in headings { if let r = core.row(of: h.id), r <= here { current = h.id } else { break } }
        let sheet = OutlineSheet(headings: headings, current: current) { [weak self] id in
            guard let self else { return }
            if let id, let row = self.core.row(of: id) { self.scroll(toRow: row) }
            self.outline = nil
            self.window?.makeFirstResponder(self.table)
        }
        outline = sheet
        window.beginSheet(sheet.panel)
        sheet.focus()
    }

    // MARK: menu validation and window

    @objc func validateMenuItem(_ item: NSMenuItem) -> Bool {
        if item.action == #selector(toggleFollow(_:)) { item.state = follow ? .on : .off }
        return true
    }

    func windowWillClose(_ notification: Notification) {
        // The tabs left behind may now be a single window: let them hide the bar again.
        let others = window?.tabbedWindows?.filter { $0 !== window } ?? []
        DispatchQueue.main.async { others.forEach { ($0.windowController as? ReaderController)?.refreshChrome() } }
        watcher?.stop()
        watcher = nil
        seenTimer?.invalidate()
        seenTimer = nil
        NotificationCenter.default.removeObserver(self)
        core.close()
        onClose?(self)
    }

    // MARK: debug (launch tests)

    /// Scrolls the whole document one page at a time, then reports.
    func autoscroll(done: @escaping (Double, Int) -> Void) {
        // A run-loop timer (not a chain of main-queue blocks), so every step
        // returns to the run loop like real scrolling: display, autorelease, reuse.
        let t0 = CACurrentMediaTime()
        var pages = 0
        Timer.scheduledTimer(withTimeInterval: 1.0 / 120, repeats: true) { [weak self] timer in
            guard let self else { timer.invalidate(); return }
            let before = self.clip.bounds.minY
            self.page(1)
            pages += 1
            if self.clip.bounds.minY - before < 1 {
                timer.invalidate()
                done((CACurrentMediaTime() - t0) * 1000, pages)
            }
        }
    }

    func snapshot(to path: String) {
        guard let v = window?.contentView, let rep = v.bitmapImageRepForCachingDisplay(in: v.bounds) else { return }
        v.cacheDisplay(in: v.bounds, to: rep)
        try? rep.representation(using: .png, properties: [:])?.write(to: URL(fileURLWithPath: path))
    }

    /// Everything a launch test checks, on one line.
    var debugState: String {
        let rows = visibleRows()
        let first = rows.isEmpty ? -1 : rows.lowerBound
        let resp = (window?.attachedSheet?.firstResponder ?? window?.firstResponder).map { String(describing: type(of: $0)) } ?? "nil"
        let sheet = window?.attachedSheet != nil
        return "folded=\(folded.count) hidden_rows=\(table.hiddenRowIndexes.count) version=\(core.version) first_row=\(first) unseen=\(unseen) removed=\(removedUnseen) follow=\(follow) header=\"\(header.label.stringValue)\" "
            + "find_visible=\(!findBar.isHidden) find_count=\"\(findBar.count.stringValue)\" find_hits=\(findHits.count) find_index=\(findIndex) "
            + "sheet=\(sheet) responder=\(resp) column=\(ColumnMode.current.rawValue)/\(Int(textWidth)) "
            + "dark=\(NSApp.effectiveAppearance.isDark) window_number=\(window?.windowNumber ?? 0) \(debugStats)"
    }

    /// Window points of the task checkboxes in visible rows, top to bottom.
    func debugTaskPoints() -> [NSPoint] {
        var out: [NSPoint] = []
        for row in visibleRows() {
            guard let cell = table.view(atColumn: 0, row: row, makeIfNecessary: false),
                  let tv = cell.firstSubview(of: BlockTextView.self) ?? (cell as? BlockTextView),
                  let lm = tv.layoutManager, let tc = tv.textContainer, let ts = tv.textStorage else { continue }
            ts.enumerateAttribute(.glossTask, in: NSRange(location: 0, length: ts.length)) { v, r, _ in
                guard v != nil else { return }
                let g = lm.glyphIndexForCharacter(at: r.location)
                var rect = lm.boundingRect(forGlyphRange: NSRange(location: g, length: 1), in: tc)
                rect.origin.x += tv.textContainerOrigin.x
                rect.origin.y += tv.textContainerOrigin.y
                out.append(tv.convert(NSPoint(x: rect.midX, y: rect.midY), to: nil))
            }
        }
        return out
    }

    /// B11: pages through the whole document on a 120 Hz timer, forcing each
    /// step to draw, and reports per-frame main-thread time.
    /// B11 at a realistic speed: scrolls `pt` points per 120 Hz frame for
    /// `count` frames, from `start` (fraction of the document).
    func measureSmooth(pt: CGFloat, count: Int, start: Double, done: @escaping (String) -> Void) {
        let row = min(max(Int(Double(infos.count) * start), 0), max(infos.count - 1, 0))
        scroll(toRow: row)
        var work: [Double] = []
        var gaps: [Double] = []
        var last = CACurrentMediaTime()
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.5) { [weak self] in
            Timer.scheduledTimer(withTimeInterval: 1.0 / 120, repeats: true) { [weak self] timer in
                guard let self else { timer.invalidate(); return }
                let s = CACurrentMediaTime()
                gaps.append((s - last) * 1000)
                last = s
                // Clamped as user scrolling is: never past the end of the document.
                let want = NSRect(origin: NSPoint(x: self.clip.bounds.minX, y: self.clip.bounds.minY + pt), size: self.clip.bounds.size)
                self.clip.scroll(to: self.clip.constrainBoundsRect(want).origin)
                self.scrollView.reflectScrolledClipView(self.clip)
                self.window?.displayIfNeeded()
                work.append((CACurrentMediaTime() - s) * 1000)
                if work.count >= count {
                    timer.invalidate()
                    let w = work.sorted()
                    func pct(_ p: Double) -> Double { w[min(w.count - 1, Int(Double(w.count) * p))] }
                    let over = work.filter { $0 > 1000.0 / 120 }.count
                    let late = gaps.dropFirst().filter { $0 > 1.5 * 1000.0 / 120 }.count
                    done(String(format: "smooth pt=%.0f frames=%d work_p50=%.2f work_p95=%.2f work_p99=%.2f work_max=%.2f over_8.3ms=%d (%.2f%%) late_ticks=%d %@",
                                pt, w.count, pct(0.5), pct(0.95), pct(0.99), w.last ?? 0, over, 100.0 * Double(over) / Double(w.count), late, self.debugStats))
                }
            }
        }
    }

    func measureFrames(done: @escaping (String) -> Void) {
        var work: [Double] = []
        var gaps: [Double] = []
        var last = CACurrentMediaTime()
        let t0 = last
        Timer.scheduledTimer(withTimeInterval: 1.0 / 120, repeats: true) { [weak self] timer in
            guard let self else { timer.invalidate(); return }
            let s = CACurrentMediaTime()
            gaps.append((s - last) * 1000)
            last = s
            let before = self.clip.bounds.minY
            self.page(1)
            self.window?.displayIfNeeded()
            work.append((CACurrentMediaTime() - s) * 1000)
            if self.clip.bounds.minY - before < 1 {
                timer.invalidate()
                let w = work.sorted()
                func pct(_ p: Double) -> Double { w[min(w.count - 1, Int(Double(w.count) * p))] }
                let over = work.filter { $0 > 1000.0 / 120 }.count
                let late = gaps.dropFirst().filter { $0 > 1.5 * 1000.0 / 120 }.count
                done(String(format: "pages=%d total_ms=%.0f work_p50=%.2f work_p95=%.2f work_p99=%.2f work_max=%.2f over_8.3ms=%d late_ticks=%d %@",
                            w.count, (CACurrentMediaTime() - t0) * 1000, pct(0.5), pct(0.95), pct(0.99), w.last ?? 0, over, late, self.debugStats))
            }
        }
    }

    var debugStats: String {
        "column=\(textWidth) narrow68=\(Theme.measureWidth) window=\(Int(window?.frame.width ?? 0))x\(Int(window?.frame.height ?? 0)) blocks=\(infos.count) cached=\(cache.count) heights=\(heights.count) images_bytes=\(ImageCache.shared.bytes)"
    }
}
