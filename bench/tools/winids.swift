// Prints "pid windowId width height" for the on-screen windows of each pid.
import CoreGraphics
import Foundation
let pids = Set(CommandLine.arguments.dropFirst().compactMap { Int32($0) })
let info = CGWindowListCopyWindowInfo([.optionOnScreenOnly, .excludeDesktopElements], kCGNullWindowID) as? [[String: Any]] ?? []
for w in info {
    guard let p = w[kCGWindowOwnerPID as String] as? Int32, pids.contains(p), (w[kCGWindowLayer as String] as? Int) == 0,
          let id = w[kCGWindowNumber as String] as? Int, let b = w[kCGWindowBounds as String] as? [String: Any] else { continue }
    print("\(p) \(id) \(b["Width"] ?? 0) \(b["Height"] ?? 0) \(b["X"] ?? 0) \(b["Y"] ?? 0)")
}
