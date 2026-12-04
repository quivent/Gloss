import AppKit

extension NSAppearance {
    var isDark: Bool { bestMatch(from: [.aqua, .darkAqua]) == .darkAqua }
}

private func dynamic(_ light: NSColor, _ dark: NSColor) -> NSColor {
    NSColor(name: nil) { $0.isDark ? dark : light }
}

private func rgb(_ hex: UInt32, _ a: CGFloat = 1) -> NSColor {
    NSColor(srgbRed: CGFloat((hex >> 16) & 0xff) / 255, green: CGFloat((hex >> 8) & 0xff) / 255,
            blue: CGFloat(hex & 0xff) / 255, alpha: a)
}

/// Lectern's own look: warm paper, ink, one accent (change marks and progress only).
enum Theme {
    static let background = dynamic(rgb(0xFAF8F4), rgb(0x1D1D1F))
    static let text = dynamic(rgb(0x24221F), rgb(0xE4E1DA))
    static let secondary = dynamic(rgb(0x24221F, 0.58), rgb(0xE4E1DA, 0.58))
    static let tertiary = dynamic(rgb(0x24221F, 0.30), rgb(0xE4E1DA, 0.30))
    static let quoteText = dynamic(rgb(0x24221F, 0.78), rgb(0xE4E1DA, 0.78))
    static let accent = dynamic(rgb(0xC0672A), rgb(0xE59A57))
    static let codeFill = dynamic(rgb(0x000000, 0.040), rgb(0xFFFFFF, 0.055))
    static let rule = dynamic(rgb(0x000000, 0.13), rgb(0xFFFFFF, 0.15))
    static let hit = dynamic(rgb(0xC0672A, 0.22), rgb(0xE59A57, 0.30))
    static let currentHit = dynamic(rgb(0xC0672A, 0.45), rgb(0xE59A57, 0.55))

    static let bodySize: CGFloat = 17
    static let codeSize: CGFloat = 14
    static let tableSize: CGFloat = 15
    static let measureChars: CGFloat = 68
    static let lineHeightRatio: CGFloat = 1.5
    static let minMargin: CGFloat = 56
    static let wideColumn: CGFloat = 880

    /// Width of ~68 characters of body text.
    static let measureWidth: CGFloat = {
        let sample = "The quick brown fox jumps over the lazy dog; a reader rests a while." as NSString
        let w = sample.size(withAttributes: [.font: Fonts.serif(bodySize)]).width
        return (w / CGFloat(sample.length) * measureChars).rounded()
    }()
}

/// New York (serif system design) and SF Mono, cached by style.
enum Fonts {
    private static var cache: [String: NSFont] = [:]

    static func serif(_ size: CGFloat, weight: NSFont.Weight = .regular, italic: Bool = false) -> NSFont {
        let key = "s\(size)|\(weight.rawValue)|\(italic)"
        if let f = cache[key] { return f }
        let base = NSFont.systemFont(ofSize: size, weight: weight)
        var d = base.fontDescriptor.withDesign(.serif) ?? base.fontDescriptor
        if italic { d = d.withSymbolicTraits(.italic) }
        let f = NSFont(descriptor: d, size: size) ?? base
        cache[key] = f
        return f
    }

    static func mono(_ size: CGFloat, weight: NSFont.Weight = .regular, italic: Bool = false) -> NSFont {
        let key = "m\(size)|\(weight.rawValue)|\(italic)"
        if let f = cache[key] { return f }
        var f = NSFont.monospacedSystemFont(ofSize: size, weight: weight)
        if italic, let i = NSFont(descriptor: f.fontDescriptor.withSymbolicTraits(.italic), size: size) { f = i }
        cache[key] = f
        return f
    }

    static func ui(_ size: CGFloat, weight: NSFont.Weight = .regular) -> NSFont {
        NSFont.systemFont(ofSize: size, weight: weight)
    }

    /// Extra line spacing that brings `font` to `ratio` × its point size.
    static func lineSpacing(_ font: NSFont, ratio: CGFloat) -> CGFloat {
        let natural = NSLayoutManager().defaultLineHeight(for: font)
        return max(0, (font.pointSize * ratio - natural).rounded())
    }
}

/// View › Column Width. Persisted in UserDefaults; ⌘0 cycles.
enum ColumnMode: String, CaseIterable {
    case wide, narrow, full

    static var current: ColumnMode {
        get { ColumnMode(rawValue: UserDefaults.standard.string(forKey: "LecternColumnWidth") ?? "") ?? .wide }
        set { UserDefaults.standard.set(newValue.rawValue, forKey: "LecternColumnWidth") }
    }

    var title: String {
        switch self {
        case .wide: return "Wide"
        case .narrow: return "Narrow (68 characters)"
        case .full: return "Full Width"
        }
    }

    var next: ColumnMode {
        let all = ColumnMode.allCases
        return all[(all.firstIndex(of: self)! + 1) % all.count]
    }
}
