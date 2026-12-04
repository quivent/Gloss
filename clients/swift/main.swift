// swiftc clients/swift/LecternClient.swift clients/swift/main.swift -o lectern-example
// ./lectern-example <file.md>: prints the top window, then reprints it on change.
import Foundation

setvbuf(stdout, nil, _IOLBF, 0) // live output, line by line
let args = CommandLine.arguments
guard args.count > 1 else { FileHandle.standardError.write("usage: lectern-example <file.md>\n".data(using: .utf8)!); exit(64) }
let lx = try LecternClient()
let hello = try lx.hello()
let doc = try lx.open(URL(fileURLWithPath: args[1]).standardizedFileURL.path)
let n = doc["doc"] as! Int
print("lectern \(hello["version"] ?? "?") · \(doc["title"] ?? args[1]) · \(doc["blocks"] ?? 0) blocks")
func show() throws { print((try lx.window(n, anchor: "top", ["after": 20, "front_matter": false])["markdown"] as? String ?? "") + "\n---") }
try show()
if ProcessInfo.processInfo.environment["LECTERN_EXAMPLE_ONCE"] != nil { lx.end(); exit(0) }
try lx.subscribe(n) { cs in
    let p = cs["progress"] as? [String: Any] ?? [:]
    print("changed: v\(cs["version"] ?? 0) · \(p["done"] ?? 0)/\(p["total"] ?? 0)")
    DispatchQueue.main.async { try? show() }
}
dispatchMain()
