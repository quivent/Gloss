import AppKit

/// A rendered block. `layoutWidth` nil: wrap at the column width. Otherwise the
/// text is laid out at that width (infinity: natural width, no wrapping) and the
/// block scrolls horizontally inside the column when it is wider.
struct Rendered {
    let text: NSAttributedString
    let layoutWidth: CGFloat?
}

/// Maps a block's render ops (core/src/render.rs) to an attributed string.
/// No Markdown is parsed here: the ops already carry the structure.
final class Renderer {
    let textWidth: CGFloat
    private var styleCache: [String: NSParagraphStyle] = [:]

    init(textWidth: CGFloat) { self.textWidth = textWidth }

    // MARK: per-block state

    private struct ListState { var ordered: Bool; var next: Int }

    private var out = NSMutableAttributedString()
    private var bold = 0, italic = 0, strike = 0, sup = 0, sub = 0
    private var heading = 0
    private var inCode = false
    private var quote = 0
    private var lists: [ListState] = []
    private var pendingMarker = false
    private var itemDone: [Bool] = []
    private var links: [String] = []
    private var imgSrc: String?
    private var imgAlt = ""
    private var images: [[String: Any]] = []
    private var usedImages = Set<Int>()
    private var tableCols = 0
    private var tableAlign: [String] = []
    private var inTable = false, inHead = false
    private var cell = 0
    private var table: NSTextTable?
    private var tableRow = -1
    private var tableCells = 0
    private var layoutWidth: CGFloat?
    private var inHTML = false, inDD = false, inDT = false, inFn = false, fnOpen = false
    private var para = NSParagraphStyle.default
    private var kind: UInt8 = 0

    func render(ops: [Any], kind: UInt8, images: [[String: Any]]) -> Rendered {
        out = NSMutableAttributedString()
        bold = 0; italic = 0; strike = 0; sup = 0; sub = 0; heading = 0
        inCode = false; quote = 0; lists = []; pendingMarker = false; itemDone = []; links = []
        imgSrc = nil; imgAlt = ""; self.images = images; usedImages = []
        tableCols = 0; tableAlign = []; inTable = false; inHead = false; cell = 0
        table = nil; tableRow = -1; tableCells = 0
        layoutWidth = (kind == Kind.fence || kind == Kind.indentedCode) ? CGFloat.infinity : nil
        inHTML = false; inDD = false; inDT = false; inFn = false; fnOpen = false
        self.kind = kind
        para = style(.body)

        for case let op as [Any] in ops {
            guard let k = op.first as? String else { continue }
            switch k {
            case "s": start(op.count > 1 ? op[1] as? String ?? "" : "", op.count > 2 ? op[2] as? [String: Any] : nil)
            case "e": end(op.count > 1 ? op[1] as? String ?? "" : "")
            case "t": text(op.count > 1 ? op[1] as? String ?? "" : "")
            case "c": inlineCode(op.count > 1 ? op[1] as? String ?? "" : "")
            case "sb": text(inCode ? "\n" : " ")
            case "hb": emit("\u{2028}", attrs())
            case "hr": break // drawn by the block view for rule blocks
            case "task": task(op.count > 1 ? op[1] as? Bool ?? false : false, op.count > 2 ? op[2] as? Int ?? 0 : 0)
            case "fn": footnoteRef(op.count > 1 ? op[1] as? String ?? "" : "")
            case "h": rawHTML(op.count > 1 ? op[1] as? String ?? "" : "")
            default: break
            }
        }
        // No trailing newline: it would add an empty line to the row.
        while out.length > 0, (out.string as NSString).character(at: out.length - 1) == 10 {
            out.deleteCharacters(in: NSRange(location: out.length - 1, length: 1))
        }
        return Rendered(text: out, layoutWidth: layoutWidth)
    }

    // MARK: structure

    private func start(_ tag: String, _ a: [String: Any]?) {
        switch tag {
        case "p":
            if pendingMarker { break } // first paragraph of a loose list item: marker line already begun
            if fnOpen { fnOpen = false; break } // first paragraph of a footnote: label already begun
            begin(lists.isEmpty ? (quote > 0 ? .quote : .body) : .itemContinued)
        case "h1", "h2", "h3", "h4", "h5", "h6":
            heading = Int(tag.dropFirst()) ?? 1
            begin(.heading)
        case "quote": quote += 1
        case "code":
            inCode = true
            begin(.code)
        case "html":
            inHTML = true
            begin(.html)
        case "list":
            if pendingMarker { emitMarker() }
            let start = a?["start"] as? Int
            lists.append(ListState(ordered: start != nil, next: start ?? 1))
        case "item":
            begin(.item)
            pendingMarker = true
            itemDone.append(false)
        case "fndef":
            inFn = true
            fnOpen = true
            begin(.footnote)
            let label = a?["label"] as? String ?? ""
            emit("\(label). ", attrs(color: Theme.secondary, size: Theme.tableSize))
        case "table":
            inTable = true
            tableAlign = (a?["align"] as? [Any])?.compactMap { $0 as? String } ?? []
            tableCols = max(tableAlign.count, 1)
            let t = NSTextTable()
            t.numberOfColumns = tableCols
            t.layoutAlgorithm = .automaticLayoutAlgorithm
            t.collapsesBorders = true
            t.hidesEmptyCells = false
            // Columns narrower than ~110 pt would wrap every word: lay the table out
            // wider and let the block scroll horizontally instead.
            let minWidth = CGFloat(tableCols) * 110
            if minWidth > textWidth {
                let w = CGFloat(tableCols) * 150
                t.setContentWidth(w, type: .absoluteValueType)
                layoutWidth = w
            } else {
                t.setContentWidth(100, type: .percentageValueType)
            }
            table = t
        case "thead":
            inHead = true
            tableRow += 1
            cell = 0
        case "tr":
            tableRow += 1
            cell = 0
        case "td":
            // Every cell is its own paragraph, even when empty.
            if tableCells > 0 || (out.length > 0 && (out.string as NSString).character(at: out.length - 1) != 10) {
                out.append(NSAttributedString(string: "\n", attributes: attrs()))
            }
            para = cellStyle(row: max(tableRow, 0), col: cell)
            cell += 1
            tableCells += 1
        case "em": italic += 1
        case "strong": bold += 1
        case "del": strike += 1
        case "sup": sup += 1
        case "sub": sub += 1
        case "link": links.append(a?["href"] as? String ?? "")
        case "img":
            imgSrc = (a?["src"] as? String ?? "").trimmingCharacters(in: .whitespaces)
            imgAlt = ""
        case "dt":
            inDT = true
            begin(.body)
        case "dd":
            inDD = true
            begin(.definition)
        default: break // meta, dl, thead/tr containers
        }
    }

    private func end(_ tag: String) {
        switch tag {
        case "h1", "h2", "h3", "h4", "h5", "h6": heading = 0
        case "quote": quote = max(0, quote - 1)
        case "code":
            inCode = false
            if out.length > 0, (out.string as NSString).character(at: out.length - 1) == 10 {
                out.deleteCharacters(in: NSRange(location: out.length - 1, length: 1))
            }
        case "html": inHTML = false
        case "list": if !lists.isEmpty { lists.removeLast() }
        case "item":
            if pendingMarker { emitMarker() }
            if !itemDone.isEmpty { itemDone.removeLast() }
        case "fndef": inFn = false
        case "table":
            inTable = false
            table = nil
        case "thead": inHead = false
        case "em": italic = max(0, italic - 1)
        case "strong": bold = max(0, bold - 1)
        case "del": strike = max(0, strike - 1)
        case "sup": sup = max(0, sup - 1)
        case "sub": sub = max(0, sub - 1)
        case "link": if !links.isEmpty { links.removeLast() }
        case "img": finishImage()
        case "dt": inDT = false
        case "dd": inDD = false
        default: break
        }
    }

    /// Starts a new paragraph (a newline unless at the start) with the given style.
    private func begin(_ s: ParaKind) {
        if out.length > 0, (out.string as NSString).character(at: out.length - 1) != 10 {
            out.append(NSAttributedString(string: "\n", attributes: attrs()))
        }
        para = style(s)
    }

    // MARK: inline content

    private func text(_ s: String) {
        if imgSrc != nil { imgAlt += s; return }
        if pendingMarker { emitMarker() }
        emit(s, attrs())
    }

    private func inlineCode(_ s: String) {
        if imgSrc != nil { imgAlt += s; return }
        if pendingMarker { emitMarker() }
        var a = attrs()
        let size = (heading > 0 ? headingSize : (inTable || inFn ? Theme.tableSize : Theme.bodySize)) * 0.84
        a[.font] = Fonts.mono(size.rounded(), weight: bold > 0 || heading > 0 ? .semibold : .regular)
        a[.backgroundColor] = Theme.codeFill
        emit(s, a)
    }

    private func rawHTML(_ s: String) {
        if pendingMarker { emitMarker() }
        var a = attrs(color: Theme.secondary)
        a[.font] = Fonts.mono(Theme.codeSize)
        emit(inHTML ? s : s, a)
    }

    private func footnoteRef(_ label: String) {
        if pendingMarker { emitMarker() }
        var a = attrs(color: Theme.secondary)
        a[.font] = Fonts.serif(11)
        a[.baselineOffset] = 6
        emit(label, a)
    }

    private func task(_ checked: Bool, _ item: Int) {
        if !itemDone.isEmpty { itemDone[itemDone.count - 1] = checked }
        let att = NSTextAttachment(data: nil, ofType: nil)
        att.attachmentCell = CheckCell(checked: checked)
        let s = NSMutableAttributedString(attachment: att)
        var a = attrs()
        a[.lecternTask] = "\(item):\(checked ? 1 : 0)"
        a[.cursor] = NSCursor.pointingHand
        s.addAttributes(a, range: NSRange(location: 0, length: s.length))
        if pendingMarker {
            pendingMarker = false
            out.append(s)
            emit("\t", attrs())
        } else {
            out.append(s)
            emit(" ", attrs())
        }
    }

    private func emitMarker() {
        pendingMarker = false
        guard !lists.isEmpty else { return }
        let depth = lists.count
        var marker: String
        if lists[depth - 1].ordered {
            marker = "\(lists[depth - 1].next)."
            lists[depth - 1].next += 1
        } else {
            marker = ["•", "◦", "▪"][(depth - 1) % 3]
        }
        marker += "\t"
        emit(marker, attrs(color: Theme.secondary))
    }

    private func finishImage() {
        guard let src = imgSrc else { return }
        imgSrc = nil
        let alt = imgAlt
        if pendingMarker { emitMarker() }
        var info: [String: Any]?
        for (i, im) in images.enumerated() where !usedImages.contains(i) && (im["src"] as? String) == src {
            usedImages.insert(i)
            info = im
            break
        }
        let remote = info?["remote"] as? Bool ?? src.lowercased().hasPrefix("http")
        if !remote, let path = info?["path"] as? String,
           let w = info?["width"] as? Int, let h = info?["height"] as? Int, w > 0, h > 0 {
            let maxW = textWidth - indentFor(lists.count)
            let dw = min(CGFloat(w), maxW)
            let size = NSSize(width: dw.rounded(), height: (dw * CGFloat(h) / CGFloat(w)).rounded())
            let att = NSTextAttachment(data: nil, ofType: nil)
            att.attachmentCell = ImageCell(path: path, size: size)
            let s = NSMutableAttributedString(attachment: att)
            var a = attrs()
            a[.toolTip] = alt
            s.addAttributes(a, range: NSRange(location: 0, length: s.length))
            out.append(s)
            return
        }
        var a = attrs(color: Theme.secondary)
        let label = alt.isEmpty ? src : alt
        if remote {
            a[.link] = src
            emit("[image: \(label) · remote]", a)
        } else {
            emit("[image: \(label)]", a)
        }
    }

    private func emit(_ s: String, _ a: [NSAttributedString.Key: Any]) {
        out.append(NSAttributedString(string: s, attributes: a))
    }

    // MARK: attributes

    private var headingSize: CGFloat {
        switch heading {
        case 1: return 30
        case 2: return 23
        case 3: return 19.5
        case 4: return 17
        default: return 15
        }
    }

    private func attrs(color: NSColor? = nil, size: CGFloat? = nil) -> [NSAttributedString.Key: Any] {
        var a: [NSAttributedString.Key: Any] = [.paragraphStyle: para]
        let font: NSFont
        if inCode {
            font = Fonts.mono(Theme.codeSize, weight: bold > 0 ? .semibold : .regular)
        } else if heading > 0 {
            font = Fonts.serif(headingSize, weight: heading <= 1 ? .bold : .semibold, italic: italic > 0)
        } else {
            var sz = size ?? ((inTable || inFn) ? Theme.tableSize : Theme.bodySize)
            if sup > 0 || sub > 0 { sz = (sz * 0.72).rounded() }
            let w: NSFont.Weight = (bold > 0 || inHead || inDT) ? .semibold : .regular
            font = Fonts.serif(sz, weight: w, italic: italic > 0)
        }
        a[.font] = font
        var c = color ?? Theme.text
        if color == nil {
            if heading >= 6 || inFn { c = Theme.secondary }
            else if quote > 0 { c = Theme.quoteText }
            else if itemDone.last == true { c = Theme.secondary }
        }
        a[.foregroundColor] = c
        if strike > 0 { a[.strikethroughStyle] = NSUnderlineStyle.single.rawValue }
        if sup > 0 { a[.baselineOffset] = 6 } else if sub > 0 { a[.baselineOffset] = -3 }
        if let href = links.last {
            a[.link] = href
            a[.underlineStyle] = NSUnderlineStyle.single.rawValue
            a[.underlineColor] = Theme.tertiary
            a[.toolTip] = href
        }
        return a
    }

    // MARK: paragraph styles

    private func cellStyle(row: Int, col: Int) -> NSParagraphStyle {
        let p = NSMutableParagraphStyle()
        p.lineSpacing = tableLineSpacing
        guard let t = table else { return p }
        let b = NSTextTableBlock(table: t, startingRow: row, rowSpan: 1, startingColumn: col, columnSpan: 1)
        b.setWidth(6, type: .absoluteValueType, for: .padding)
        b.setWidth(col == 0 ? 0 : 10, type: .absoluteValueType, for: .padding, edge: .minX)
        b.setWidth(14, type: .absoluteValueType, for: .padding, edge: .maxX)
        b.setWidth(inHead ? 1 : 0.5, type: .absoluteValueType, for: .border, edge: .maxY)
        b.setBorderColor(inHead ? Theme.tertiary : Theme.rule, for: .maxY)
        b.verticalAlignment = .topAlignment
        p.textBlocks = [b]
        switch col < tableAlign.count ? tableAlign[col] : "" {
        case "right": p.alignment = .right
        case "center": p.alignment = .center
        default: p.alignment = .natural
        }
        return p
    }

    private lazy var tableLineSpacing: CGFloat = Fonts.lineSpacing(Fonts.serif(Theme.tableSize), ratio: 1.35)

    private enum ParaKind: String { case body, heading, code, html, item, itemContinued, table, quote, footnote, definition }

    private func indentFor(_ depth: Int) -> CGFloat { CGFloat(depth) * 26 }

    private func style(_ k: ParaKind) -> NSParagraphStyle {
        let depth = lists.count
        let q = CGFloat(quote) * 20
        let key = "\(k.rawValue)|\(depth)|\(quote)|\(heading)|\(tableAlign.joined(separator: ","))"
        if let s = styleCache[key] { return s }
        let p = NSMutableParagraphStyle()
        let body = Fonts.serif(Theme.bodySize)
        p.lineSpacing = Fonts.lineSpacing(body, ratio: Theme.lineHeightRatio)
        p.paragraphSpacing = 10
        p.firstLineHeadIndent = q
        p.headIndent = q
        switch k {
        case .body, .quote:
            break
        case .heading:
            let f = Fonts.serif(headingSize, weight: .semibold)
            p.lineSpacing = Fonts.lineSpacing(f, ratio: 1.25)
        case .code, .html:
            let f = Fonts.mono(Theme.codeSize)
            p.lineSpacing = Fonts.lineSpacing(f, ratio: 1.45)
            p.paragraphSpacing = 0
            p.firstLineHeadIndent = q + 16
            p.headIndent = q + 16
            p.tailIndent = 0
            if kind != Kind.fence && kind != Kind.indentedCode && k == .html {
                p.firstLineHeadIndent = q
                p.headIndent = q
                p.tailIndent = 0
            }
        case .item, .itemContinued:
            let indent = q + indentFor(depth)
            p.headIndent = indent
            p.firstLineHeadIndent = k == .item ? indent - 22 : indent
            p.tabStops = [NSTextTab(textAlignment: .left, location: indent)]
            p.defaultTabInterval = 26
            p.paragraphSpacing = 5
        case .table:
            let f = Fonts.serif(Theme.tableSize)
            p.lineSpacing = Fonts.lineSpacing(f, ratio: 1.35)
            p.paragraphSpacing = 7
            let colW = (textWidth - q) / CGFloat(max(tableCols, 1))
            p.tabStops = (1..<max(tableCols, 2)).map { i -> NSTextTab in
                switch i < tableAlign.count ? tableAlign[i] : "" {
                case "right": return NSTextTab(textAlignment: .right, location: q + CGFloat(i + 1) * colW - 12)
                case "center": return NSTextTab(textAlignment: .center, location: q + (CGFloat(i) + 0.5) * colW)
                default: return NSTextTab(textAlignment: .left, location: q + CGFloat(i) * colW)
                }
            }
            p.defaultTabInterval = colW
        case .footnote:
            let f = Fonts.serif(Theme.tableSize)
            p.lineSpacing = Fonts.lineSpacing(f, ratio: 1.4)
            p.paragraphSpacing = 4
        case .definition:
            p.headIndent = q + 26
            p.firstLineHeadIndent = q + 26
        }
        styleCache[key] = p
        return p
    }
}
