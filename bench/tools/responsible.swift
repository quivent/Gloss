// Prints "pid responsible_pid" for each pid: the app macOS holds responsible
// for it (a WebKit helper's responsible pid is the app that uses WebKit).
// Uses responsibility_get_pid_responsible_for_pid from libsystem via dlsym.
import Foundation

typealias Fn = @convention(c) (pid_t) -> pid_t
guard let h = dlopen(nil, RTLD_NOW), let sym = dlsym(h, "responsibility_get_pid_responsible_for_pid") else {
    FileHandle.standardError.write("responsibility API not available\n".data(using: .utf8)!)
    exit(2)
}
let f = unsafeBitCast(sym, to: Fn.self)
for a in CommandLine.arguments.dropFirst() {
    if let p = pid_t(a) { print("\(p) \(f(p))") }
}
