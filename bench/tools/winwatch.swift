// Prints the number of on-screen windows owned by each pid given, as
// "pid count" lines. Uses the window list, which needs no Accessibility or
// Screen Recording permission for owner pids and bounds.
import CoreGraphics
import Foundation

let pids = CommandLine.arguments.dropFirst().compactMap { Int32($0) }
let info = CGWindowListCopyWindowInfo([.optionOnScreenOnly, .excludeDesktopElements], kCGNullWindowID) as? [[String: Any]] ?? []
for pid in pids {
    let n = info.filter { ($0[kCGWindowOwnerPID as String] as? Int32) == pid && (($0[kCGWindowLayer as String] as? Int) ?? 1) == 0 }.count
    print("\(pid) \(n)")
}
