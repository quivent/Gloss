import AppKit

/// Test driver for launch tests (never active in normal reading): reads
/// commands appended to the file given with `--debug-commands` and runs them
/// through the app's own event path, synthesised NSEvents for keys and
/// clicks (no Accessibility permission: the events never leave the process).
/// Results go to the `--debug-file` log as `cmd <line> => <result>`.
final class DebugDriver {
    static var commandsPath: String?
    private var offset: UInt64 = 0
    private var lastRoute = ""
    private var timer: Timer?
    private weak var app: AppDelegate?

    init(app: AppDelegate) { self.app = app }

    func start() {
        guard let path = DebugDriver.commandsPath else { return }
        if !FileManager.default.fileExists(atPath: path) { FileManager.default.createFile(atPath: path, contents: nil) }
        timer = Timer.scheduledTimer(withTimeInterval: 0.1, repeats: true) { [weak self] _ in self?.poll(path) }
    }

    private func poll(_ path: String) {
        guard let h = FileHandle(forReadingAtPath: path) else { return }
        defer { try? h.close() }
        try? h.seek(toOffset: offset)
        let data = h.readDataToEndOfFile()
        guard !data.isEmpty, let text = String(data: data, encoding: .utf8), let nl = text.lastIndex(of: "\n") else { return }
        let complete = String(text[...nl])
        offset += UInt64(complete.utf8.count)
        for line in complete.split(separator: "\n") where !line.trimmingCharacters(in: .whitespaces).isEmpty {
            let result = run(String(line))
            Debug.log("cmd \(line) => \(result)")
        }
    }

    private var reader: ReaderController? {
        (NSApp.keyWindow?.windowController as? ReaderController)
            ?? (NSApp.keyWindow?.sheetParent?.windowController as? ReaderController)
            ?? NSApp.windows.compactMap { $0.windowController as? ReaderController }.first
    }

    func run(_ line: String) -> String {
        let parts = line.split(separator: " ", maxSplits: 1).map(String.init)
        let arg = parts.count > 1 ? parts[1] : ""
        switch parts[0] {
        case "key": return key(arg)
        case "type": return type(arg)
        case "click-task": return clickTask(Int(arg) ?? 0)
        case "state": return reader?.debugState ?? "no reader"
        case "link": reader?.openLink(arg); return "followed \(arg)"
        case "rightclick":
            // rightclick <row> <item title>: a real right mouse click on the block opens its
            // context menu in AppKit's own tracking loop. Inside that loop, ↓ is pressed until
            // the menu reports the wanted item highlighted, then Return picks it.
            let a = arg.split(separator: " ", maxSplits: 1).map(String.init)
            guard let r = reader, let w = r.window, a.count == 2, let row = Int(a[0]),
                  let tv = r.textView(atRow: row) else { return "no visible block at that row" }
            let want = a[1]
            let p = tv.convert(NSPoint(x: 6, y: 6), to: nil)
            // Menus act on key-down; a stray key-up left in the queue could close the next menu.
            func key(_ chars: String, _ code: UInt16) {
                if let e = NSEvent.keyEvent(with: .keyDown, location: .zero, modifierFlags: [], timestamp: ProcessInfo.processInfo.systemUptime,
                                            windowNumber: 0, context: nil, characters: chars, charactersIgnoringModifiers: chars,
                                            isARepeat: false, keyCode: code) { NSApp.postEvent(e, atStart: false) }
            }
            let general0 = NSPasteboard.general.changeCount
            var menu: NSMenu?
            var path: [String] = []
            let token = NotificationCenter.default.addObserver(forName: NSMenu.didBeginTrackingNotification, object: nil, queue: nil) { n in
                menu = n.object as? NSMenu
            }
            var presses = 0
            let picker = Timer(timeInterval: 0.15, repeats: true) { t in
                guard let m = menu else { return }
                let lit = m.highlightedItem?.title ?? "none"
                if path.last != lit { path.append(lit) }
                if lit == want || presses >= 8 {
                    key(lit == want ? "\r" : "\u{1b}", lit == want ? 36 : 53)
                    t.invalidate()
                } else {
                    key(String(UnicodeScalar(NSDownArrowFunctionKey)!), 125)
                    presses += 1
                }
            }
            RunLoop.main.add(picker, forMode: .common)
            for type in [NSEvent.EventType.rightMouseDown, .rightMouseUp] {
                if let e = NSEvent.mouseEvent(with: type, location: p, modifierFlags: [], timestamp: ProcessInfo.processInfo.systemUptime,
                                              windowNumber: w.windowNumber, context: nil, eventNumber: 0, clickCount: 1, pressure: 1) {
                    w.sendEvent(e)
                }
            }
            NotificationCenter.default.removeObserver(token)
            picker.invalidate()
            let items = menu?.items.map { "\($0.title)\($0.isEnabled ? "" : "(off)")" }.joined(separator: ",") ?? "no menu"
            return "menu=[\(items)] highlighted=\(path.joined(separator: ">")) picked=\(path.last == want ? want : "nothing") systemClipboardWrites=\(NSPasteboard.general.changeCount - general0)"
        case "context":
            // context <row> <item title>: builds the real right-click menu of the
            // block at <row> (BlockTextView.menu(for:)) and fires the named item.
            let a = arg.split(separator: " ", maxSplits: 1).map(String.init)
            guard let r = reader, let w = r.window, a.count == 2, let row = Int(a[0]),
                  let tv = r.textView(atRow: row) else { return "no visible block at that row" }
            let p = tv.convert(NSPoint(x: 4, y: 4), to: nil)
            guard let e = NSEvent.mouseEvent(with: .rightMouseDown, location: p, modifierFlags: [], timestamp: ProcessInfo.processInfo.systemUptime,
                                             windowNumber: w.windowNumber, context: nil, eventNumber: 0, clickCount: 1, pressure: 1),
                  let menu = tv.menu(for: e) else { return "no menu" }
            let titles = menu.items.map(\.title).filter { !$0.isEmpty }
            guard let item = menu.items.first(where: { $0.title == a[1] }), let action = item.action else { return "no item \(a[1]) in \(titles)" }
            let sent = NSApp.sendAction(action, to: item.target, from: item)
            return "menu \(titles) fired \(a[1]): \(sent)"
        case "copy-block", "copy-link":
            // The context menu's items, on the block at a row.
            guard let r = reader, let row = Int(arg), let id = r.blockId(atRow: row) else { return "no block" }
            let item = NSMenuItem()
            item.tag = Int(id)
            if parts[0] == "copy-block" { r.copyBlock(item) } else { r.copyBlockLink(item) }
            return "copied"
        case "close": reader?.window?.performClose(nil); return "closed"
        case "general-count": return "\(NSPasteboard.general.changeCount)"
        case "pasteboard":
            // What the copy actions wrote. Refuses the system clipboard: tests set GLOSS_PASTEBOARD.
            guard ReaderController.pasteboard != .general else { return "refused: GLOSS_PASTEBOARD is not set" }
            return "[" + (ReaderController.pasteboard.string(forType: .string) ?? "") + "]"
        case "select":
            // select <file name>: makes that document's tab the selected one.
            guard let w = NSApp.windows.first(where: { ($0.windowController as? ReaderController)?.url.lastPathComponent == arg }) else { return "no tab \(arg)" }
            w.tabGroup?.selectedWindow = w
            return "selected \(arg)"
        case "tabbar":
            // Where AppKit put the tab bar, and whether anything hides it.
            guard let w = reader?.window, let top = w.contentView?.superview else { return "no window" }
            var found: [String] = []
            func walk(_ v: NSView, _ depth: Int) {
                let name = String(describing: Swift.type(of: v))
                if (name.contains("Tab") && !name.contains("Table")) || name.contains("Titlebar") || name.contains("Button") {
                    found.append("\(String(repeating: ".", count: depth))\(name) frame=\(Int(v.frame.minY)),\(Int(v.frame.height)) alpha=\(v.alphaValue) hidden=\(v.isHidden)")
                }
                v.subviews.forEach { walk($0, depth + 1) }
            }
            for v in top.subviews where String(describing: Swift.type(of: v)).contains("Titlebar") { walk(v, 0) }
            return "window h=\(Int(w.frame.height)) layout h=\(Int(w.contentLayoutRect.height)) | " + found.prefix(12).joined(separator: " | ")
        case "windows":
            // Each reader window with its tab group: "a.md[tabs=3,key-tab=b.md]".
            let readers = NSApp.windows.filter { $0.windowController is ReaderController }
            let groups = Set(readers.map { w -> ObjectIdentifier in w.tabGroup.map { ObjectIdentifier($0) } ?? ObjectIdentifier(w) }).count
            let names = readers.map { w -> String in
                let n = (w.windowController as? ReaderController)?.url.lastPathComponent ?? "?"
                return "\(n)[tabs=\(w.tabbedWindows?.count ?? 1)\(w.tabGroup?.selectedWindow === w ? ",selected" : "")]"
            }.sorted()
            let key = reader?.window
            let bar = key?.standardWindowButton(.closeButton)?.superview
            return "groups=\(groups) tabBarVisible=\(key?.tabGroup?.isTabBarVisible ?? false) titlebarAlpha=\(bar?.alphaValue ?? -1) " + names.joined(separator: " ")
        case "scroll-row": reader?.scroll(toRow: Int(arg) ?? 0); return "ok"
        case "top": reader?.scrollToTop(); return "ok"
        // Visible without taking keyboard focus (for the seen-after-1 s check), then back.
        case "front": reader?.window?.orderFrontRegardless(); return "front"
        case "back": reader?.window?.orderBack(nil); return "back"
        case "bottom": reader?.scrollToBottom(); return "ok"
        case "smooth":
            // smooth <pt per frame> <frames> <start fraction>
            let a = arg.split(separator: " ").map(String.init)
            let pt = CGFloat(Double(a.first ?? "40") ?? 40)
            let n = a.count > 1 ? Int(a[1]) ?? 1200 : 1200
            let st = a.count > 2 ? Double(a[2]) ?? 0.5 : 0.5
            reader?.measureSmooth(pt: pt, count: n, start: st) { Debug.log("frames \($0)") }
            return "started"
        case "frames":
            reader?.measureFrames { Debug.log("frames \($0)") }
            return "started"
        default: return "unknown command"
        }
    }

    // MARK: keys

    private static let named: [String: (String, UInt16)] = [
        "return": ("\r", 36), "esc": ("\u{1b}", 53), "tab": ("\t", 48), "space": (" ", 49),
        "down": (String(UnicodeScalar(NSDownArrowFunctionKey)!), 125), "up": (String(UnicodeScalar(NSUpArrowFunctionKey)!), 126),
        "pagedown": (String(UnicodeScalar(NSPageDownFunctionKey)!), 121),
        "left": (String(UnicodeScalar(NSLeftArrowFunctionKey)!), 123), "right": (String(UnicodeScalar(NSRightArrowFunctionKey)!), 124), "pageup": (String(UnicodeScalar(NSPageUpFunctionKey)!), 116),
    ]
    private static let codes: [Character: UInt16] = [
        "a": 0, "s": 1, "d": 2, "f": 3, "h": 4, "g": 5, "z": 6, "x": 7, "c": 8, "v": 9, "b": 11, "q": 12, "w": 13, "e": 14,
        "r": 15, "y": 16, "t": 17, "1": 18, "2": 19, "3": 20, "4": 21, "6": 22, "5": 23, "=": 24, "9": 25, "7": 26, "-": 27,
        "8": 28, "0": 29, "]": 30, "o": 31, "u": 32, "[": 33, "i": 34, "p": 35, "l": 37, "j": 38, "k": 40, "n": 45, "m": 46,
    ]

    /// `key cmd+shift+o`, `key esc`, `key cmd+]`
    private func key(_ spec: String) -> String {
        var mods: NSEvent.ModifierFlags = []
        var name = ""
        for p in spec.lowercased().split(separator: "+") {
            switch p {
            case "cmd": mods.insert(.command)
            case "shift": mods.insert(.shift)
            case "opt", "alt": mods.insert(.option)
            case "ctrl": mods.insert(.control)
            default: name = String(p)
            }
        }
        let chars: String
        let code: UInt16
        if mods.isEmpty, let fe = fieldEditor, fe.isFieldEditor, let sel = ["return": #selector(NSResponder.insertNewline(_:)),
                                                                          "esc": #selector(NSResponder.cancelOperation(_:)),
                                                                          "down": #selector(NSResponder.moveDown(_:)),
                                                                          "up": #selector(NSResponder.moveUp(_:))][name] {
            fe.doCommand(by: sel)
            return "field command \(name)"
        }
        var raw = String(name.first ?? " ")
        if let n = DebugDriver.named[name] {
            (chars, code) = n
            raw = chars
        } else if let c = name.first, name.count == 1 {
            chars = mods.contains(.shift) && c.isLetter ? c.uppercased() : String(c)
            code = DebugDriver.codes[c] ?? 0
        } else {
            return "bad key \(spec)"
        }
        lastRoute = "sent"
        post(chars: chars, raw: raw, code: code, mods: mods)
        return lastRoute
    }

    /// The field editor of the focused text field (outline filter, find), if any.
    private var fieldEditor: NSTextView? {
        guard let base = reader?.window else { return nil }
        let w = base.attachedSheet ?? base
        return w.firstResponder as? NSTextView
    }

    private func type(_ text: String) -> String {
        // Text input goes through the input system, which ignores synthetic
        // key events: insert through the field editor as the keyboard would.
        if let fe = fieldEditor, fe.isFieldEditor {
            fe.insertText(text, replacementRange: NSRange(location: NSNotFound, length: 0))
            return "inserted \(text.count) into field"
        }
        for c in text {
            post(chars: String(c), raw: String(c), code: DebugDriver.codes[Character(c.lowercased())] ?? 0, mods: [])
        }
        return "typed \(text.count)"
    }

    private func post(chars: String, raw: String, code: UInt16, mods: NSEvent.ModifierFlags) {
        // Delivered as AppKit delivers to a key window: key equivalents to the
        // window (its sheet first), then the main menu; other keys to the
        // first responder. Works while the app is in the background.
        guard let base = reader?.window else { return }
        let w = base.attachedSheet ?? base
        for type in [NSEvent.EventType.keyDown, .keyUp] {
            guard let e = NSEvent.keyEvent(with: type, location: .zero, modifierFlags: mods, timestamp: ProcessInfo.processInfo.systemUptime,
                                           windowNumber: w.windowNumber, context: nil, characters: chars,
                                           charactersIgnoringModifiers: mods.contains(.shift) ? chars : raw, isARepeat: false, keyCode: code) else { continue }
            if type == .keyDown, !mods.intersection([.command, .control]).isEmpty {
                if w.performKeyEquivalent(with: e) { lastRoute = "window"; continue }
                // In the background there is no key window, so the menu has no
                // responder chain to the document: find the item bound to this
                // shortcut and send its action to the document's controller.
                if let item = DebugDriver.menuItem(for: e, in: NSApp.mainMenu), let action = item.action {
                    let target: Any? = item.target ?? ([reader as Any?, NSApp.delegate as Any?].first { ($0 as? NSObject)?.responds(to: action) == true } ?? nil)
                    lastRoute = NSApp.sendAction(action, to: target, from: item) ? "menu: \(item.title)" : "menu item \(item.title) refused"
                } else {
                    lastRoute = "no menu item"
                }
            } else {
                w.sendEvent(e)
            }
        }
    }

    static func menuItem(for e: NSEvent, in menu: NSMenu?) -> NSMenuItem? {
        guard let menu else { return nil }
        let want = e.modifierFlags.intersection([.command, .shift, .option, .control])
        let key = (e.charactersIgnoringModifiers ?? "").lowercased()
        for item in menu.items {
            if let sub = item.submenu, let hit = menuItem(for: e, in: sub) { return hit }
            guard !item.keyEquivalent.isEmpty else { continue }
            var mask = item.keyEquivalentModifierMask.intersection([.command, .shift, .option, .control])
            if item.keyEquivalent != item.keyEquivalent.lowercased() { mask.insert(.shift) }
            if item.keyEquivalent.lowercased() == key && mask == want { return item }
        }
        return nil
    }

    // MARK: clicks

    private func clickTask(_ n: Int) -> String {
        guard let r = reader, let w = r.window else { return "no reader" }
        let points = r.debugTaskPoints()
        guard n < points.count else { return "only \(points.count) visible tasks" }
        let p = points[n]
        for type in [NSEvent.EventType.leftMouseDown, .leftMouseUp] {
            if let e = NSEvent.mouseEvent(with: type, location: p, modifierFlags: [], timestamp: ProcessInfo.processInfo.systemUptime,
                                          windowNumber: w.windowNumber, context: nil, eventNumber: 0, clickCount: 1, pressure: 1) {
                w.sendEvent(e)
            }
        }
        let hit = w.contentView?.superview?.hitTest(p) ?? w.contentView?.hitTest(p)
        return "clicked task \(n) at \(Int(p.x)),\(Int(p.y)) hit=\(hit.map { String(describing: Swift.type(of: $0)) } ?? "nil")"
    }
}

extension NSView {
    func firstSubview<T: NSView>(of type: T.Type) -> T? {
        for s in subviews {
            if let t = s as? T { return t }
            if let t = s.firstSubview(of: type) { return t }
        }
        return nil
    }
}
