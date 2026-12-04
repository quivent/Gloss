import AppKit

/// A view that fills itself with a (dynamic) colour at draw time.
class FillView: NSView {
    var fill: NSColor = Theme.background { didSet { needsDisplay = true } }
    var radius: CGFloat = 0
    var hairline = false

    override func draw(_ dirtyRect: NSRect) {
        fill.setFill()
        if radius > 0 {
            NSBezierPath(roundedRect: bounds, xRadius: radius, yRadius: radius).fill()
        } else {
            bounds.fill()
        }
        if hairline {
            Theme.rule.setFill()
            NSRect(x: 0, y: 0, width: bounds.width, height: 1).fill()
        }
    }
}

/// The quiet header: title · status · done/total · changed · follow.
/// Hidden until the pointer nears the top edge or the document changes.
final class HeaderView: FillView {
    let label = NSTextField(labelWithString: "")
    let progress = ProgressLine()

    override init(frame: NSRect) {
        super.init(frame: frame)
        fill = Theme.background.withAlphaComponent(0.94)
        hairline = true
        label.font = Fonts.ui(12, weight: .medium)
        label.textColor = Theme.secondary
        label.alignment = .center
        label.lineBreakMode = .byTruncatingMiddle
        label.translatesAutoresizingMaskIntoConstraints = false
        progress.translatesAutoresizingMaskIntoConstraints = false
        addSubview(label)
        addSubview(progress)
        NSLayoutConstraint.activate([
            label.centerXAnchor.constraint(equalTo: centerXAnchor),
            label.centerYAnchor.constraint(equalTo: centerYAnchor, constant: 0),
            label.leadingAnchor.constraint(greaterThanOrEqualTo: leadingAnchor, constant: 84),
            label.trailingAnchor.constraint(lessThanOrEqualTo: trailingAnchor, constant: -84),
            progress.leadingAnchor.constraint(equalTo: leadingAnchor),
            progress.trailingAnchor.constraint(equalTo: trailingAnchor),
            progress.bottomAnchor.constraint(equalTo: bottomAnchor),
            progress.heightAnchor.constraint(equalToConstant: 2),
        ])
        alphaValue = 0
    }

    required init?(coder: NSCoder) { fatalError("not coded") }
}

/// A 2 pt progress line along the header's bottom edge (accent: progress).
final class ProgressLine: NSView {
    var fraction: CGFloat = 0 { didSet { needsDisplay = true } }
    override func draw(_ dirtyRect: NSRect) {
        guard fraction > 0 else { return }
        Theme.accent.withAlphaComponent(0.8).setFill()
        NSRect(x: 0, y: 0, width: bounds.width * min(fraction, 1), height: bounds.height).fill()
    }
}

/// Brief message at the bottom centre.
final class ToastView: FillView {
    let label = NSTextField(labelWithString: "")
    private var hideWork: DispatchWorkItem?

    override init(frame: NSRect) {
        super.init(frame: frame)
        fill = Theme.text.withAlphaComponent(0.86)
        radius = 9
        label.font = Fonts.ui(12.5, weight: .medium)
        label.textColor = Theme.background
        label.alignment = .center
        label.translatesAutoresizingMaskIntoConstraints = false
        addSubview(label)
        NSLayoutConstraint.activate([
            label.leadingAnchor.constraint(equalTo: leadingAnchor, constant: 14),
            label.trailingAnchor.constraint(equalTo: trailingAnchor, constant: -14),
            label.centerYAnchor.constraint(equalTo: centerYAnchor),
        ])
        alphaValue = 0
    }

    required init?(coder: NSCoder) { fatalError("not coded") }

    func show(_ text: String, seconds: Double = 2.2) {
        label.stringValue = text
        animator().alphaValue = 1
        hideWork?.cancel()
        let w = DispatchWorkItem { [weak self] in self?.animator().alphaValue = 0 }
        hideWork = w
        DispatchQueue.main.asyncAfter(deadline: .now() + seconds, execute: w)
    }
}

/// ⌘F find bar driven by the core's search.
final class FindBar: FillView {
    let field = NSSearchField()
    let count = NSTextField(labelWithString: "")

    override init(frame: NSRect) {
        super.init(frame: frame)
        fill = Theme.background.withAlphaComponent(0.97)
        radius = 9
        wantsLayer = true
        layer?.borderWidth = 0
        field.placeholderString = "Find"
        field.font = Fonts.ui(13)
        field.sendsSearchStringImmediately = false
        field.sendsWholeSearchString = false
        field.focusRingType = .none
        count.font = Fonts.ui(11.5)
        count.textColor = Theme.secondary
        count.alignment = .right
        for v in [field, count] as [NSView] {
            v.translatesAutoresizingMaskIntoConstraints = false
            addSubview(v)
        }
        NSLayoutConstraint.activate([
            field.leadingAnchor.constraint(equalTo: leadingAnchor, constant: 8),
            field.centerYAnchor.constraint(equalTo: centerYAnchor),
            field.widthAnchor.constraint(equalToConstant: 210),
            count.leadingAnchor.constraint(equalTo: field.trailingAnchor, constant: 8),
            count.trailingAnchor.constraint(equalTo: trailingAnchor, constant: -10),
            count.centerYAnchor.constraint(equalTo: centerYAnchor),
        ])
        isHidden = true
    }

    required init?(coder: NSCoder) { fatalError("not coded") }

    override func draw(_ dirtyRect: NSRect) {
        super.draw(dirtyRect)
        Theme.rule.setStroke()
        let p = NSBezierPath(roundedRect: bounds.insetBy(dx: 0.5, dy: 0.5), xRadius: radius, yRadius: radius)
        p.lineWidth = 1
        p.stroke()
    }
}

/// Root content view: tracks the pointer to reveal the header near the top edge.
final class RootView: NSView {
    var onPointer: ((NSPoint) -> Void)?
    var onExit: (() -> Void)?
    private var area: NSTrackingArea?

    override func updateTrackingAreas() {
        super.updateTrackingAreas()
        if let area { removeTrackingArea(area) }
        let a = NSTrackingArea(rect: bounds, options: [.mouseMoved, .mouseEnteredAndExited, .activeInKeyWindow, .inVisibleRect],
                               owner: self, userInfo: nil)
        addTrackingArea(a)
        area = a
    }

    override func mouseMoved(with event: NSEvent) {
        onPointer?(convert(event.locationInWindow, from: nil))
    }

    override func mouseExited(with event: NSEvent) { onExit?() }
}

/// Keyboard scrolling for the reader (the table has no selection).
final class ReaderTable: NSTableView {
    weak var reader: ReaderController?

    override var acceptsFirstResponder: Bool { true }

    override func keyDown(with event: NSEvent) {
        guard let r = reader else { return super.keyDown(with: event) }
        let shift = event.modifierFlags.contains(.shift)
        switch event.keyCode {
        case 49: r.page(shift ? -1 : 1)          // space
        case 121: r.page(1)                      // page down
        case 116: r.page(-1)                     // page up
        case 125: r.line(1)                      // down
        case 126: r.line(-1)                     // up
        case 115: r.scrollToTop()                // home
        case 119: r.scrollToBottom()             // end
        case 53: r.closeFind()                   // escape
        default: super.keyDown(with: event)
        }
    }
}
