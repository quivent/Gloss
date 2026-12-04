import AppKit
import ImageIO

extension NSAttributedString.Key {
    /// Task checkbox: "<item>:<0|1>" (item index within the block, checked).
    static let lecternTask = NSAttributedString.Key("LecternTask")
}

/// Clickable task checkbox, drawn at draw time so it follows light/dark.
final class CheckCell: NSTextAttachmentCell {
    let checked: Bool
    private let side: CGFloat = 14

    init(checked: Bool) {
        self.checked = checked
        super.init(textCell: "")
    }

    required init(coder: NSCoder) { fatalError("not coded") }

    override func cellSize() -> NSSize { NSSize(width: side, height: side) }
    override func cellBaselineOffset() -> NSPoint { NSPoint(x: 0, y: -2) }
    override func wantsToTrackMouse() -> Bool { false }

    override func draw(withFrame cellFrame: NSRect, in controlView: NSView?) {
        let r = cellFrame.insetBy(dx: 0.75, dy: 0.75)
        let box = NSBezierPath(roundedRect: r, xRadius: 3.5, yRadius: 3.5)
        if checked {
            Theme.accent.setFill()
            box.fill()
            let flipped = controlView?.isFlipped ?? true
            func p(_ x: CGFloat, _ y: CGFloat) -> NSPoint {
                NSPoint(x: r.minX + x * r.width, y: flipped ? r.minY + y * r.height : r.maxY - y * r.height)
            }
            let tick = NSBezierPath()
            tick.move(to: p(0.24, 0.52))
            tick.line(to: p(0.43, 0.70))
            tick.line(to: p(0.77, 0.30))
            tick.lineWidth = 1.8
            tick.lineCapStyle = .round
            tick.lineJoinStyle = .round
            Theme.background.setStroke()
            tick.stroke()
        } else {
            box.lineWidth = 1.2
            Theme.secondary.setStroke()
            box.stroke()
        }
    }

    override func draw(withFrame cellFrame: NSRect, in controlView: NSView?, characterIndex: Int) {
        draw(withFrame: cellFrame, in: controlView)
    }
}

/// A local image. The cell holds only the path and its laid-out size; pixels
/// live in ImageCache (bounded), decoded at display width × backing scale.
final class ImageCell: NSTextAttachmentCell {
    let path: String
    let size: NSSize

    init(path: String, size: NSSize) {
        self.path = path
        self.size = size
        super.init(textCell: "")
    }

    required init(coder: NSCoder) { fatalError("not coded") }

    override func cellSize() -> NSSize { size }
    override func cellBaselineOffset() -> NSPoint { NSPoint(x: 0, y: -4) }
    override func wantsToTrackMouse() -> Bool { false }

    override func draw(withFrame cellFrame: NSRect, in controlView: NSView?) {
        let scale = controlView?.window?.backingScaleFactor ?? 2
        let px = Int((size.width * scale).rounded())
        let py = Int((size.height * scale).rounded())
        if let img = ImageCache.shared.image(path: path, maxPixel: max(px, py)) {
            NSImage(cgImage: img, size: size).draw(in: cellFrame, from: .zero, operation: .sourceOver,
                                                   fraction: 1, respectFlipped: true, hints: nil)
        } else {
            Theme.codeFill.setFill()
            NSBezierPath(roundedRect: cellFrame, xRadius: 6, yRadius: 6).fill()
            ImageCache.shared.request(path: path, maxPixel: max(px, py)) { [weak controlView] in
                controlView?.needsDisplay = true
            }
        }
    }

    override func draw(withFrame cellFrame: NSRect, in controlView: NSView?, characterIndex: Int) {
        draw(withFrame: cellFrame, in: controlView)
    }
}

/// Decoded-image LRU, capped at 24 MB of pixels (SPECIFICATION §4.10, B13).
final class ImageCache {
    static let shared = ImageCache(limit: 24_000_000)

    private struct Entry { let image: CGImage; let bytes: Int; var tick: UInt64 }
    private let limit: Int
    private var entries: [String: Entry] = [:]
    private var inflight: [String: [() -> Void]] = [:]
    private var tick: UInt64 = 0
    private(set) var bytes = 0
    private let queue = DispatchQueue(label: "lectern.images", qos: .userInitiated)

    init(limit: Int) { self.limit = limit }

    private func key(_ path: String, _ maxPixel: Int) -> String { "\(maxPixel)|\(path)" }

    func image(path: String, maxPixel: Int) -> CGImage? {
        let k = key(path, maxPixel)
        guard var e = entries[k] else { return nil }
        tick += 1
        e.tick = tick
        entries[k] = e
        return e.image
    }

    func request(path: String, maxPixel: Int, done: @escaping () -> Void) {
        let k = key(path, maxPixel)
        if inflight[k] != nil { inflight[k]!.append(done); return }
        inflight[k] = [done]
        queue.async { [weak self] in
            let img = ImageCache.decode(path: path, maxPixel: maxPixel)
            DispatchQueue.main.async {
                guard let self else { return }
                let waiters = self.inflight.removeValue(forKey: k) ?? []
                if let img { self.insert(k, img) }
                waiters.forEach { $0() }
            }
        }
    }

    private func insert(_ k: String, _ img: CGImage) {
        let b = img.bytesPerRow * img.height
        guard b <= limit else { return }
        tick += 1
        if let old = entries[k] { bytes -= old.bytes }
        entries[k] = Entry(image: img, bytes: b, tick: tick)
        bytes += b
        while bytes > limit, let victim = entries.min(by: { $0.value.tick < $1.value.tick }) {
            bytes -= victim.value.bytes
            entries.removeValue(forKey: victim.key)
        }
    }

    func removeAll() {
        entries.removeAll()
        bytes = 0
    }

    private static func decode(path: String, maxPixel: Int) -> CGImage? {
        let url = URL(fileURLWithPath: path) as CFURL
        guard let src = CGImageSourceCreateWithURL(url, [kCGImageSourceShouldCache: false] as CFDictionary) else { return nil }
        let opts: [CFString: Any] = [
            kCGImageSourceCreateThumbnailFromImageAlways: true,
            kCGImageSourceCreateThumbnailWithTransform: true,
            kCGImageSourceShouldCacheImmediately: true,
            kCGImageSourceThumbnailMaxPixelSize: max(maxPixel, 1),
        ]
        return CGImageSourceCreateThumbnailAtIndex(src, 0, opts as CFDictionary)
    }
}
