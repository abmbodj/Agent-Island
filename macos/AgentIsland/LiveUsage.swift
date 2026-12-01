import AppKit

/// What a usage row says instead of numbers.
enum UsageNote: Equatable {
    /// Not installed or not signed in. The row stays hidden unless numbers arrive some other way.
    case absent
    /// Claude Code's CLI isn't signed in, so it can't read the plan's limits. `bin` signs it in.
    case signIn(bin: String)
    case problem(String)
}

extension PanelModel {
    static let usageAgents = ["claude", "codex"]
    /// Providers asked for their limits on demand. Claude's also arrive through its status line while the CLI runs.
    static let readableUsage = ["claude", "codex"]

    /// Ask each readable provider for its limits, at most once a minute. The core's snapshot carries the numbers
    /// back, and a provider that can't be read keeps its last numbers.
    func refreshUsage() {
        for agent in Self.readableUsage where !usageChecking.contains(agent)
            && Date().timeIntervalSince(usageReadAt[agent] ?? .distantPast) >= 55 {
            usageChecking.insert(agent)
            Task.detached(priority: .userInitiated) { [weak self] in
                let note = agent == "claude" ? await ClaudeUsage.read() : await CodexUsage.read()
                await MainActor.run {
                    guard let self else { return }
                    self.usageReadAt[agent] = Date()
                    self.usageChecking.remove(agent)
                    self.usageNotes[agent] = note
                }
            }
        }
    }
}

/// Runs blocking work (a child process behind a core call) on a GCD thread, so it never parks
/// one of Swift concurrency's few cooperative threads.
private func blocking<T>(_ work: @escaping () -> T) async -> T {
    await withCheckedContinuation { done in
        DispatchQueue.global(qos: .userInitiated).async { done.resume(returning: work()) }
    }
}

/// Claude's limits from a throwaway headless `claude`, which reads its own sign-in and asks claude.ai (about a
/// second, no model call). Claude Code sessions in the desktop app never run the status line, so this is the
/// only live source for them.
enum ClaudeUsage {
    static func read() async -> UsageNote? {
        await blocking {
            do {
                let r = try CoreBridge.shared.call(["op": "claudeUsage"]) as? [String: Any]
                if r?["installed"] as? Bool == false { return .absent }
                if r?["signedIn"] as? Bool == false { return .signIn(bin: r?["bin"] as? String ?? "claude") }
                // Signed in with an API key or another provider: there are no plan limits to show.
                if r?["available"] as? Bool == false { return .absent }
                return r?["limits"] as? Bool == false ? .problem("Couldn't read Claude's limits") : nil
            } catch {
                return .problem("Couldn't reach Claude Code")
            }
        }
    }

    /// Terminal runs `claude auth login`, which opens the browser sign-in. Usage is read again once it's done.
    /// Returns false when Terminal couldn't be asked to.
    @discardableResult
    static func signIn(bin: String) -> Bool {
        let folder = FileManager.default.temporaryDirectory.appendingPathComponent("island-signin-\(UUID().uuidString)")
        let file = folder.appendingPathComponent("Sign in to Claude Code.command")
        let script = "#!/bin/sh\n/bin/rm -rf -- \(HandoffLauncher.shellQuote(folder.path))\nexec \(HandoffLauncher.shellQuote(bin)) auth login\n"
        do {
            try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: false, attributes: [.posixPermissions: 0o700])
            try script.write(to: file, atomically: true, encoding: .utf8)
            try FileManager.default.setAttributes([.posixPermissions: 0o700], ofItemAtPath: file.path)
        } catch { return false }
        guard let terminal = NSWorkspace.shared.urlForApplication(withBundleIdentifier: "com.apple.Terminal") else {
            try? FileManager.default.removeItem(at: folder)
            return false
        }
        NSWorkspace.shared.open([file], withApplicationAt: terminal, configuration: NSWorkspace.OpenConfiguration())
        return true
    }
}

/// Codex's limits from a throwaway `codex app-server`, which asks Codex's servers (about a second).
enum CodexUsage {
    static func read() async -> UsageNote? {
        await blocking {
            do {
                let r = try CoreBridge.shared.call(["op": "codexUsage"]) as? [String: Any]
                return r?["installed"] as? Bool == false ? .absent : nil
            } catch {
                return .problem("Couldn't reach Codex")
            }
        }
    }
}
