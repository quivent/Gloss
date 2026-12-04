import AppKit

/// Vertical padding of a block row by kind (text sits between them).
enum RowMetrics {
    static func pads(kind: UInt8, level: UInt8) -> (top: CGFloat, bottom: CGFloat) {
        switch kind {
        case Kind.heading:
            switch level {
            case 1: return (30, 12)
            case 2: return (26, 8)
            case 3: return (20, 6)
            default: return (14, 4)
            }
        case Kind.fence, Kind.indentedCode: return (14, 28)
        case Kind.table: return (4, 18)
        case Kind.quote: return (2, 16)
        case Kind.footnote: return (0, 8)
        default: return (0, 16)
        }
    }

    static let ruleHeight: CGFloat = 44
    static let emptyHeight: CGFloat = 1

    static func height(kind: UInt8, level: UInt8, textHeight: CGFloat, isEmpty: Bool) -> CGFloat {
        if kind == Kind.rule { return ruleHeight }
        if kind == Kind.frontMatter || isEmpty { return emptyHeight }
        let p = pads(kind: kind, level: level)
        return (p.top + textHeight + p.bottom).rounded(.up)
    }

    /// Guess used until a block has been laid out once.
    static func estimate(_ b: BlockInfo, textWidth: CGFloat) -> CGFloat {
        let len = CGFloat(b.len)
        switch b.kind {
        case Kind.frontMatter, Kind.refDef: return emptyHeight
        case Kind.rule: return ruleHeight
        case Kind.heading:
            let p = pads(kind: b.kind, level: b.level)
            let line: CGFloat = b.level <= 1 ? 38 : (b.level == 2 ? 29 : 24)
            let perLine: CGFloat = b.level <= 1 ? 34 : 48
            return p.top + p.bottom + line * max(1, (len / perLine).rounded(.up))
        case Kind.fence, Kind.indentedCode:
            let lines = max(1, (len / 38).rounded(.up))
            return 42 + lines * 20
        case Kind.table:
            return 22 + max(2, (len / 55).rounded(.up)) * 28
        default:
            let charsPerLine = max(20, textWidth / 8.4)
            let lines = max(1, (len * 0.93 / charsPerLine).rounded(.up))
            return 16 + lines * 25.5
        }
    }
}

/// Non-editable, selectable text of one block. TextKit 1, so attachment
/// cells draw and layout matches the shared measurer exactly.
final class BlockTextView: NSTextView {
    var blockId: UInt32 = 0
    weak var reader: ReaderController?

    /// The task under a click, if the click is on a checkbox.
    private func taskToken(at event: NSEvent) -> String? {
        let p = convert(event.locationInWindow, from: nil)
        guard let lm = layoutManager, let tc = textContainer, let ts = textStorage, ts.length > 0 else { return nil }
        var frac: CGFloat = 0
        let g = lm.glyphIndex(for: p, in: tc, fractionOfDistanceThroughGlyph: &frac)
        let r = lm.boundingRect(forGlyphRange: NSRange(location: g, length: 1), in: tc)
        guard r.insetBy(dx: -3, dy: -3).contains(p) else { return nil }
        let ci = lm.characterIndexForGlyph(at: g)
        return ci < ts.length ? ts.attribute(.lecternTask, at: ci, effectiveRange: nil) as? String : nil
    }

    /// A checkbox takes the first click even in a background window: ticking
    /// a task should not first need a click to bring the window forward.
    override func acceptsFirstMouse(for event: NSEvent?) -> Bool {
        if let e = event, taskToken(at: e) != nil { return true }
        return super.acceptsFirstMouse(for: event)
    }

    override func mouseDown(with event: NSEvent) {
        if event.modifierFlags.contains(.option), let r = reader, r.isHeading(blockId) {
            r.toggleFold(block: blockId)
            return
        }
        if let t = taskToken(at: event) {
            reader?.toggleTask(block: blockId, token: t)
            return
        }
        super.mouseDown(with: event)
    }

    override func menu(for event: NSEvent) -> NSMenu? {
        let m = super.menu(for: event) ?? NSMenu()
        let keep = m.items.filter { $0.action == #selector(copy(_:)) || $0.action == #selector(selectAll(_:)) }
        m.removeAllItems()
        keep.forEach { m.addItem($0) }
        if !keep.isEmpty { m.addItem(.separator()) }
        let a = NSMenuItem(title: "Copy Block", action: #selector(ReaderController.copyBlock(_:)), keyEquivalent: "")
        a.target = reader
        a.tag = Int(blockId)
        let b = NSMenuItem(title: "Copy Link to Block", action: #selector(ReaderController.copyBlockLink(_:)), keyEquivalent: "")
        b.target = reader
        b.tag = Int(blockId)
        m.addItem(a)
        m.addItem(b)
        return m
    }
}

/// A plain filled (rounded) rectangle composited by Core Animation: no CPU path
/// fill and no backing store, so a recycled row costs nothing to draw.
final class LayerBox: NSView {
    var color: NSColor = .clear { didSet { needsDisplay = true } }
    var radius: CGFloat = 0 { didSet { needsDisplay = true } }
    var corners: CACornerMask = [.layerMinXMinYCorner, .layerMaxXMinYCorner, .layerMinXMaxYCorner, .layerMaxXMaxYCorner] { didSet { needsDisplay = true } }

    override init(frame: NSRect) {
        super.init(frame: frame)
        wantsLayer = true
        layerContentsRedrawPolicy = .onSetNeedsDisplay
    }

    required init?(coder: NSCoder) { fatalError("not coded") }

    override var wantsUpdateLayer: Bool { true }

    override func updateLayer() {
        layer?.backgroundColor = color.cgColor
        layer?.cornerRadius = radius
        layer?.maskedCorners = corners
    }

    override func hitTest(_ point: NSPoint) -> NSView? { nil }
}

/// Horizontal-only scroller for blocks wider than the column (code, wide tables).
/// Vertical and mostly-vertical gestures go up to the reader's scroll view.
final class HScrollView: NSScrollView {
    var canScrollH = false
    private var routeUp = true

    override func scrollWheel(with e: NSEvent) {
        if e.phase == .began || (e.phase == [] && e.momentumPhase == []) {
            routeUp = !canScrollH || abs(e.scrollingDeltaY) >= abs(e.scrollingDeltaX)
        }
        if routeUp { nextResponder?.scrollWheel(with: e) } else { super.scrollWheel(with: e) }
    }
}

/// One table row: a centered text column, plus change bar, code box, quote bar or rule.
final class BlockView: NSView {
    static let identifier = NSUserInterfaceItemIdentifier("block")

    let textView: BlockTextView
    private let hscroll = HScrollView()
    private let box = LayerBox()        // code block background
    private let mark = LayerBox()       // change bar
    private let line = LayerBox()       // quote bar or rule
    private var contentWidth: CGFloat = 600
    var kind: UInt8 = 0
    var level: UInt8 = 0
    var changed = false { didSet { if changed != oldValue { needsLayout = true } } }
    /// Chunks of one oversized code block draw as one box (decision 0008).
    var joinsAbove = false { didSet { if joinsAbove != oldValue { needsLayout = true } } }
    var joinsBelow = false { didSet { if joinsBelow != oldValue { needsLayout = true } } }
    var textWidth: CGFloat = 600

    override var isFlipped: Bool { true }

    override init(frame: NSRect) {
        let storage = NSTextStorage()
        let lm = NSLayoutManager()
        let tc = NSTextContainer(size: NSSize(width: 600, height: CGFloat.greatestFiniteMagnitude))
        tc.lineFragmentPadding = 0
        tc.widthTracksTextView = true
        lm.addTextContainer(tc)
        storage.addLayoutManager(lm)
        textView = BlockTextView(frame: .zero, textContainer: tc)
        super.init(frame: frame)
        identifier = Self.identifier
        textView.isEditable = false
        textView.isSelectable = true
        textView.drawsBackground = false
        textView.textContainerInset = .zero
        textView.isVerticallyResizable = false
        textView.isHorizontallyResizable = false
        textView.isRichText = true
        textView.importsGraphics = false
        textView.usesFindBar = false
        textView.isAutomaticLinkDetectionEnabled = false
        textView.linkTextAttributes = [.cursor: NSCursor.pointingHand]
        textView.selectedTextAttributes = [.backgroundColor: NSColor.selectedTextBackgroundColor]
        textView.focusRingType = .none
        hscroll.drawsBackground = false
        hscroll.contentView.drawsBackground = false
        hscroll.hasVerticalScroller = false
        hscroll.hasHorizontalScroller = false
        hscroll.autohidesScrollers = true
        hscroll.scrollerStyle = .overlay
        hscroll.verticalScrollElasticity = .none
        hscroll.horizontalScrollElasticity = .none
        hscroll.documentView = textView
        box.color = Theme.codeFill
        box.radius = 7
        mark.color = Theme.accent
        mark.radius = 1.5
        line.color = Theme.rule
        addSubview(box)
        addSubview(line)
        addSubview(mark)
        addSubview(hscroll)
    }

    required init?(coder: NSCoder) { fatalError("not coded") }

    /// `containerWidth`: the width the text was measured at; `contentWidth`: how wide it draws.
    func configure(id: UInt32, info: BlockInfo, text: NSAttributedString, textWidth: CGFloat,
                   containerWidth: CGFloat, contentWidth: CGFloat,
                   reader: ReaderController, highlight: String?, current: Bool) {
        kind = info.kind
        level = info.level
        changed = info.changed != 0
        self.textWidth = textWidth
        self.contentWidth = max(contentWidth, textWidth)
        let scrolls = self.contentWidth > textWidth + 0.5
        hscroll.canScrollH = scrolls
        hscroll.hasHorizontalScroller = scrolls
        hscroll.horizontalScrollElasticity = scrolls ? .automatic : .none
        if let tc = textView.textContainer {
            tc.widthTracksTextView = false
            tc.size = NSSize(width: containerWidth, height: CGFloat.greatestFiniteMagnitude)
        }
        hscroll.contentView.scroll(to: .zero)
        textView.blockId = id
        textView.reader = reader
        textView.delegate = reader
        textView.textStorage?.setAttributedString(text)
        textView.setSelectedRange(NSRange(location: 0, length: 0))
        applyHighlight(highlight, current: current)
        needsLayout = true
    }

    /// Search hits are drawn as temporary attributes: the cached string is untouched.
    func applyHighlight(_ q: String?, current: Bool) {
        guard let lm = textView.layoutManager, let ts = textView.textStorage else { return }
        let all = NSRange(location: 0, length: ts.length)
        lm.removeTemporaryAttribute(.backgroundColor, forCharacterRange: all)
        guard let q, !q.isEmpty else { return }
        let s = ts.string as NSString
        var r = s.range(of: q, options: [.caseInsensitive], range: all)
        var first = true
        while r.location != NSNotFound {
            lm.addTemporaryAttribute(.backgroundColor, value: (current && first) ? Theme.currentHit : Theme.hit, forCharacterRange: r)
            first = false
            let next = r.location + max(r.length, 1)
            if next >= s.length { break }
            r = s.range(of: q, options: [.caseInsensitive], range: NSRange(location: next, length: s.length - next))
        }
    }

    private var columnX: CGFloat { ((bounds.width - textWidth) / 2).rounded() }

    override func layout() {
        super.layout()
        let x0 = columnX
        let p = RowMetrics.pads(kind: kind, level: level)
        // Joined chunks meet without the padding that separates blocks.
        let top = joinsAbove ? 0 : p.top
        let bottom = joinsBelow ? 0 : p.bottom
        let h = max(bounds.height - top - bottom, 1)
        let textRect = NSRect(x: x0, y: top, width: textWidth, height: h)
        hscroll.frame = textRect
        textView.frame = NSRect(x: 0, y: 0, width: contentWidth, height: h)
        hscroll.reflectScrolledClipView(hscroll.contentView)

        let code = kind == Kind.fence || kind == Kind.indentedCode
        box.isHidden = !code
        if code {
            var r = textRect.insetBy(dx: 0, dy: -11)
            if joinsAbove { r.size.height += r.minY; r.origin.y = 0 }
            if joinsBelow { r.size.height = bounds.height - r.minY }
            box.frame = r
            // Flipped view: "min Y" corners are the top ones on screen.
            var c: CACornerMask = []
            if !joinsAbove { c.formUnion([.layerMinXMinYCorner, .layerMaxXMinYCorner]) }
            if !joinsBelow { c.formUnion([.layerMinXMaxYCorner, .layerMaxXMaxYCorner]) }
            box.corners = c
        }

        switch kind {
        case Kind.quote:
            line.isHidden = false
            line.radius = 1.25
            line.frame = NSRect(x: x0 + 2, y: textRect.minY + 3, width: 2.5, height: max(textRect.height - 8, 2))
        case Kind.rule:
            line.isHidden = false
            line.radius = 0
            let w = min(120, textWidth / 3)
            line.frame = NSRect(x: x0 + (textWidth - w) / 2, y: (bounds.height / 2).rounded(), width: w, height: 1)
        default:
            line.isHidden = true
        }

        let showMark = changed && kind != Kind.frontMatter && kind != Kind.refDef
        mark.isHidden = !showMark
        if showMark {
            let top = kind == Kind.rule ? 8 : textRect.minY + 2
            let bottom = kind == Kind.rule ? bounds.height - 8 : textRect.maxY - 2
            mark.frame = NSRect(x: max(4, x0 - 20), y: top, width: 3, height: max(bottom - top, 6))
        }
    }
}
