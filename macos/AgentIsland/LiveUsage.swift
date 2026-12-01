import Foundation

/// What a usage row says instead of numbers.
enum UsageNote: Equatable {
    /// Not installed or not signed in. The row stays hidden unless numbers arrive some other way.
    case absent
    case problem(String)
}

extension PanelModel {
    static let usageAgents = ["claude", "codex"]
    /// Providers that can be asked for their limits on demand. Claude's arrive through its status line, which
    /// Claude Code updates while it runs; reading them on demand would need its Keychain sign-in.
    static let readableUsage = ["codex"]

    /// Ask each readable provider for its limits, at most once a minute. The core's snapshot carries the numbers
    /// back, and a provider that can't be read keeps its last numbers.
    func refreshUsage() {
        for agent in Self.readableUsage where !usageChecking.contains(agent)
            && Date().timeIntervalSince(usageReadAt[agent] ?? .distantPast) >= 55 {
            usageChecking.insert(agent)
            Task.detached(priority: .userInitiated) { [weak self] in
                let note = await CodexUsage.read()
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
