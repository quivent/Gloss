import AppKit
import UniformTypeIdentifiers

final class AppDelegate: NSObject, NSApplicationDelegate, NSMenuItemValidation {
    private var readers: [String: ReaderController] = [:]
    private var openedAny = false
    private var signalSources: [DispatchSourceSignal] = []
    private var snapshots = 0
    private var driver: DebugDriver?

    func applicationWillFinishLaunching(_ notification: Notification) {
        if let mode = UserDefaults.standard.string(forKey: "LecternAppearance") {
            NSApp.appearance = NSAppearance(named: mode == "dark" ? .darkAqua : .aqua)
        }
        NSApp.mainMenu = buildMenu()
    }

    func applicationDidFinishLaunching(_ notification: Notification) {
        var args = Array(CommandLine.arguments.dropFirst())
        var files: [String] = []
        while !args.isEmpty {
            let a = args.removeFirst()
            if a == "--debug-file", !args.isEmpty { Debug.file = args.removeFirst(); continue }
            if a == "--autoscroll" { Debug.autoscroll = true; continue }
            if a == "--debug-commands", !args.isEmpty { DebugDriver.commandsPath = args.removeFirst(); continue }
            if a.hasPrefix("-") { if !args.isEmpty, !args[0].hasPrefix("-"), a.hasPrefix("-NS") || a.hasPrefix("-Apple") { args.removeFirst() }; continue }
            files.append(a)
        }
        if Debug.file != nil { installDebugSignal() }
        if DebugDriver.commandsPath != nil { driver = DebugDriver(app: self); driver?.start() }
        for f in files {
            let path = f.hasPrefix("/") ? f : FileManager.default.currentDirectoryPath + "/" + f
            open(URL(fileURLWithPath: path))
        }
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.5) { [weak self] in
            guard let self, !self.openedAny, self.readers.isEmpty else { return }
            self.openDocument(nil)
        }
    }

    func application(_ application: NSApplication, open urls: [URL]) {
        urls.forEach { open($0) }
    }

    private var folders: [FolderWindow] = []
    /// Set by "Open in New Window…": the next document gets its own window.
    private var openInNewWindow = false

    @objc func openDocumentInNewWindow(_ sender: Any?) {
        openInNewWindow = true
        openDocument(sender)
        openInNewWindow = false
    }

    /// `lectern://open?path=<file>&anchor=<b-…|h:slug|i:row>`: opens a document at
    /// a position (the pane's `/lectern app`, `lectern open --app --anchor`).
    private func openLecternURL(_ u: URL) {
        let items = URLComponents(url: u, resolvingAgainstBaseURL: false)?.queryItems ?? []
        guard let path = items.first(where: { $0.name == "path" })?.value else { return }
        let anchor = items.first(where: { $0.name == "anchor" })?.value
        open(URL(fileURLWithPath: path), fragment: anchor)
    }

    private func openFolder(_ u: URL) {
        let w = FolderWindow(folder: u) { [weak self] file in self?.open(file) }
        folders.append(w)
        w.showWindow(nil)
        if let n = w.window?.windowNumber { Debug.log("folder \(n) files=\(w.fileCount) first=\(w.firstShown ?? "-")") }
    }

    func applicationShouldTerminateAfterLastWindowClosed(_ sender: NSApplication) -> Bool { false }

    func applicationShouldHandleReopen(_ sender: NSApplication, hasVisibleWindows flag: Bool) -> Bool {
        if !flag { openDocument(nil) }
        return true
    }

    func applicationWillTerminate(_ notification: Notification) {
        for r in readers.values { r.window?.close() }
    }

    /// Single window per document (keyed by real path).
    func open(_ url: URL, fragment: String? = nil) {
        openedAny = true
        if url.scheme == "lectern" { openLecternURL(url); return }
        var isDir: ObjCBool = false
        if url.isFileURL, FileManager.default.fileExists(atPath: url.path, isDirectory: &isDir), isDir.boolValue {
            openFolder(url)
            return
        }
        let key = url.resolvingSymlinksInPath().standardizedFileURL.path
        if let r = readers[key] {
            r.window?.makeKeyAndOrderFront(nil)
            if let f = fragment { r.goTo(fragment: f) }
            return
        }
        do {
            let openStart = CACurrentMediaTime()
            let cpuStart = clock_gettime_nsec_np(CLOCK_THREAD_CPUTIME_ID)
            let r = try ReaderController.open(url: url)
            r.onClose = { [weak self] c in
                self?.readers = self?.readers.filter { $0.value !== c } ?? [:]
            }
            readers[key] = r
            // A new document becomes a tab of the front reader window, unless a
            // new window was asked for (⌥⌘O) or there is none yet.
            let host = (NSApp.keyWindow?.windowController as? ReaderController)?.window
                ?? NSApp.orderedWindows.first(where: { $0.windowController is ReaderController && $0 !== r.window && $0.isVisible })
            if !openInNewWindow, let host, let w = r.window, host !== w {
                host.addTabbedWindow(w, ordered: .above)
                w.makeKeyAndOrderFront(nil)
                w.tabbedWindows?.forEach { ($0.windowController as? ReaderController)?.refreshChrome() }
            } else {
                r.showWindow(nil)
            }
            openInNewWindow = false
            r.window?.displayIfNeeded()
            let stages = r.openTimes.map { String(format: "%@=%.1f", $0.0, $0.1) }.joined(separator: " ")
            Debug.log(String(format: "open_ms=%.1f (to first drawn screen) %@", (CACurrentMediaTime() - openStart) * 1000, stages))
            // CPU time is load-independent: on an idle machine the wall time of
            // the open is about the main thread's CPU time (the core runs beside it).
            let mainCpu = Double(clock_gettime_nsec_np(CLOCK_THREAD_CPUTIME_ID) - cpuStart) / 1e6
            Debug.log(String(format: "open_cpu_ms main=%.1f core_bg=%.1f", mainCpu, r.coreCpuMs))
            if let f = fragment { r.goTo(fragment: f) }
            NSApp.activate(ignoringOtherApps: true)
            NSDocumentController.shared.noteNewRecentDocumentURL(url)
            if let n = r.window?.windowNumber { Debug.log("window \(n) pid \(getpid()) \(key) \(r.debugStats)") }
            if Debug.autoscroll {
                DispatchQueue.main.asyncAfter(deadline: .now() + 0.5) {
                    r.autoscroll { ms, pages in Debug.log(String(format: "autoscroll ms=%.0f pages=%d %@", ms, pages, r.debugStats)) }
                }
            }
        } catch {
            let alert = NSAlert()
            alert.messageText = "Lectern could not open “\(url.lastPathComponent)”"
            alert.informativeText = "\(error)"
            alert.runModal()
        }
    }

    @objc func openDocument(_ sender: Any?) {
        let p = NSOpenPanel()
        p.allowsMultipleSelection = true
        p.canChooseDirectories = false
        var types: [UTType] = []
        if let md = UTType("net.daringfireball.markdown") { types.append(md) }
        for ext in ["md", "markdown", "mdown"] { if let t = UTType(filenameExtension: ext) { types.append(t) } }
        types.append(.plainText)
        p.allowedContentTypes = types
        if p.runModal() == .OK { p.urls.forEach { open($0) } }
    }

    @objc func toggleDarkMode(_ sender: Any?) {
        let dark = !(NSApp.effectiveAppearance.isDark)
        NSApp.appearance = NSAppearance(named: dark ? .darkAqua : .aqua)
        UserDefaults.standard.set(dark ? "dark" : "light", forKey: "LecternAppearance")
    }

    @objc func setColumnWidth(_ sender: NSMenuItem) {
        guard let mode = sender.representedObject as? String, let m = ColumnMode(rawValue: mode) else { return }
        applyColumn(m)
    }

    @objc func cycleColumnWidth(_ sender: Any?) {
        let m = ColumnMode.current.next
        applyColumn(m)
    }

    private func applyColumn(_ m: ColumnMode) {
        ColumnMode.current = m
        readers.values.forEach { $0.relayoutColumn(force: true) }
        (NSApp.keyWindow?.windowController as? ReaderController)?.say("Column: \(m.title)")
    }

    func validateMenuItem(_ item: NSMenuItem) -> Bool {
        if item.action == #selector(setColumnWidth(_:)) {
            item.state = (item.representedObject as? String) == ColumnMode.current.rawValue ? .on : .off
        }
        return true
    }

    @objc func useSystemAppearance(_ sender: Any?) {
        NSApp.appearance = nil
        UserDefaults.standard.removeObject(forKey: "LecternAppearance")
    }

    // MARK: debug hooks for launch tests: SIGUSR1 writes a PNG of each window beside the debug file.

    private func installDebugSignal() {
        signal(SIGUSR1, SIG_IGN)
        let s = DispatchSource.makeSignalSource(signal: SIGUSR1, queue: .main)
        s.setEventHandler { [weak self] in
            guard let self, let base = Debug.file else { return }
            self.snapshots += 1
            for (i, r) in self.readers.values.enumerated() {
                let path = "\(base).\(self.snapshots)-\(i).png"
                r.snapshot(to: path)
                Debug.log("snapshot \(path) \(r.debugStats)")
            }
        }
        s.resume()
        // SIGUSR2 pages every window down one screen (scripted scroll checks).
        signal(SIGUSR2, SIG_IGN)
        let p = DispatchSource.makeSignalSource(signal: SIGUSR2, queue: .main)
        p.setEventHandler { [weak self] in self?.readers.values.forEach { $0.page(1) } }
        p.resume()
        signalSources = [s, p]
    }

    // MARK: menu

    private func buildMenu() -> NSMenu {
        let main = NSMenu()
        func item(_ title: String, _ action: Selector?, _ key: String = "", _ mods: NSEvent.ModifierFlags = .command) -> NSMenuItem {
            let i = NSMenuItem(title: title, action: action, keyEquivalent: key)
            i.keyEquivalentModifierMask = mods
            return i
        }
        func columnMenu() -> NSMenuItem {
            let top = NSMenuItem(title: "Column Width", action: nil, keyEquivalent: "")
            let m = NSMenu(title: "Column Width")
            for mode in ColumnMode.allCases {
                let i = item(mode.title, #selector(setColumnWidth(_:)))
                i.representedObject = mode.rawValue
                m.addItem(i)
            }
            m.addItem(.separator())
            m.addItem(item("Next Column Width", #selector(cycleColumnWidth(_:)), "0"))
            top.submenu = m
            return top
        }
        func submenu(_ title: String, _ items: [NSMenuItem]) {
            let top = NSMenuItem(title: title, action: nil, keyEquivalent: "")
            let m = NSMenu(title: title)
            items.forEach { m.addItem($0) }
            top.submenu = m
            main.addItem(top)
        }
        submenu("Lectern", [
            item("About Lectern", #selector(NSApplication.orderFrontStandardAboutPanel(_:))),
            .separator(),
            item("Hide Lectern", #selector(NSApplication.hide(_:)), "h"),
            item("Hide Others", #selector(NSApplication.hideOtherApplications(_:)), "h", [.command, .option]),
            item("Show All", #selector(NSApplication.unhideAllApplications(_:))),
            .separator(),
            item("Quit Lectern", #selector(NSApplication.terminate(_:)), "q"),
        ])
        submenu("File", [
            item("Open…", #selector(openDocument(_:)), "o"),
            item("Open in New Window…", #selector(openDocumentInNewWindow(_:)), "o", [.command, .option]),
            .separator(),
            item("Close", #selector(NSWindow.performClose(_:)), "w"),
        ])
        submenu("Edit", [
            item("Copy", #selector(NSText.copy(_:)), "c"),
            item("Select All", #selector(NSText.selectAll(_:)), "a"),
            .separator(),
            item("Find…", #selector(ReaderController.showFind(_:)), "f"),
            item("Find Next", #selector(ReaderController.findNext(_:)), "g"),
            item("Find Previous", #selector(ReaderController.findPrevious(_:)), "g", [.command, .shift]),
        ])
        submenu("View", [
            item("Outline", #selector(ReaderController.showOutline(_:)), "o", [.command, .shift]),
            item("Fold Section", #selector(ReaderController.foldSection(_:)), String(UnicodeScalar(NSLeftArrowFunctionKey)!), [.command, .option]),
            item("Unfold Section", #selector(ReaderController.unfoldSection(_:)), String(UnicodeScalar(NSRightArrowFunctionKey)!), [.command, .option]),
            item("Unfold All", #selector(ReaderController.unfoldAll(_:)), "0", [.command, .option]),
            item("Follow Changes", #selector(ReaderController.toggleFollow(_:)), "l"),
            .separator(),
            item("Next Change", #selector(ReaderController.nextChange(_:)), "]"),
            item("Previous Change", #selector(ReaderController.previousChange(_:)), "["),
            item("Mark All Seen", #selector(ReaderController.markAllSeen(_:)), "k", [.command, .shift]),
            .separator(),
            columnMenu(),
            item("Show Header", #selector(ReaderController.showHeaderAction(_:)), "i", [.command, .shift]),
            item("Toggle Dark Mode", #selector(toggleDarkMode(_:)), "d"),
            item("Use System Appearance", #selector(useSystemAppearance(_:))),
            .separator(),
            item("Enter Full Screen", #selector(NSWindow.toggleFullScreen(_:)), "f", [.command, .control]),
        ])
        let windowItems = [
            item("Minimize", #selector(NSWindow.performMiniaturize(_:)), "m"),
            item("Zoom", #selector(NSWindow.performZoom(_:))),
        ]
        submenu("Window", windowItems)
        NSApp.windowsMenu = main.items.last?.submenu
        return main
    }
}
