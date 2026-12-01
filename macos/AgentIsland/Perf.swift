import Foundation

#if DEBUG
/// Debug builds only: AGENT_ISLAND_PERF=/path.log records main-thread stalls, so "instant" is measured, not felt.
/// A stall is one run-loop pass that kept the main thread busy past a frame (16 ms); slow main-thread core
/// calls are logged by name. Nothing runs in release builds or without the variable.
enum Perf {
    private static let path = ProcessInfo.processInfo.environment["AGENT_ISLAND_PERF"]
    private static var passStart: CFAbsoluteTime = 0
    /// What the current run-loop pass was doing, if anything named it.
    static var label = ""

    static func start() {
        guard path != nil else { return }
        let observer = CFRunLoopObserverCreateWithHandler(nil, CFRunLoopActivity.afterWaiting.rawValue | CFRunLoopActivity.beforeWaiting.rawValue, true, 0) { _, activity in
            let now = CFAbsoluteTimeGetCurrent()
            if activity == .afterWaiting {
                passStart = now
                label = ""
            } else if passStart > 0 {
                let ms = (now - passStart) * 1000
                if ms > 16 { log(String(format: "stall %.1fms %@", ms, label)) }
                passStart = 0
            }
        }
        CFRunLoopAddObserver(CFRunLoopGetMain(), observer, .commonModes)
    }

    /// Times `body` when it runs on the main thread and names the current pass after it.
    static func measure<T>(_ name: String, _ body: () throws -> T) rethrows -> T {
        guard path != nil else { return try body() }
        let main = Thread.isMainThread
        let t = CFAbsoluteTimeGetCurrent()
        defer {
            let ms = (CFAbsoluteTimeGetCurrent() - t) * 1000
            if main {
                label += label.isEmpty ? name : " " + name
                if ms > 2 { log(String(format: "main %@ %.1fms", name, ms)) }
            } else if ms > 50 {
                // Off the main thread nothing freezes, but a long wait is still a wait.
                DispatchQueue.main.async { log(String(format: "background %@ %.1fms", name, ms)) }
            }
        }
        return try body()
    }

    static func log(_ line: String) {
        guard let path, let data = (line + "\n").data(using: .utf8) else { return }
        if let h = FileHandle(forWritingAtPath: path) ?? {
            FileManager.default.createFile(atPath: path, contents: nil)
            return FileHandle(forWritingAtPath: path)
        }() {
            h.seekToEndOfFile()
            h.write(data)
            try? h.close()
        }
    }
}
#else
enum Perf {
    static func start() {}
    @inline(__always) static func measure<T>(_ name: String, _ body: () throws -> T) rethrows -> T { try body() }
}
#endif
