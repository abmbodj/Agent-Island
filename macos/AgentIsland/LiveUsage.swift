import Foundation
import Security

/// What a usage row says instead of numbers. It doubles as the error of a failed read.
enum UsageNote: Error, Equatable {
    /// Not installed or not signed in. The row stays hidden unless numbers arrive some other way.
    case absent
    case problem(String)
}

extension PanelModel {
    static let usageAgents = ["claude", "codex"]

    /// Read each provider's limits, at most once a minute. The core's snapshot carries the numbers back, and a
    /// provider that can't be read keeps its last numbers. Each provider waits only on itself, so a Keychain
    /// prompt left open never holds up Codex.
    func refreshUsage() {
        for agent in Self.usageAgents where !usageChecking.contains(agent)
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

/// Runs blocking work (a Keychain prompt, a child process, a core call) on a GCD thread, so it never parks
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

/// Claude's limits, read the way Claude's own apps read them: Claude Code's sign-in from the Keychain, then the
/// account's usage endpoint. The sign-in is only read, never refreshed: refreshing rotates it and would sign
/// Claude Code out. An expired one waits for Claude Code to renew it on its next run.
enum ClaudeUsage {
    private static let service = "Claude Code-credentials"
    private static let endpoint = URL(string: "https://api.anthropic.com/api/oauth/usage")!
    /// macOS doesn't remember a Deny, so without this every read would ask again. Setup clears it and asks once more.
    private static let deniedKey = "claudeKeychainDenied"

    private static let denied = UsageNote.problem("Allow Keychain access in Setup to see limits")
    private static let expired = UsageNote.problem("Open Claude Code to refresh its sign-in")
    private static let unreachable = UsageNote.problem("Couldn't reach Claude")

    /// Setup asks here, so the one prompt appears beside the choice it belongs to. Blocks while macOS asks.
    static func askForAccess() {
        UserDefaults.standard.removeObject(forKey: deniedKey)
        _ = token()
    }

    static func read() async -> UsageNote? {
        let token: String
        switch await blocking(Self.token) {
        case .success(let t): token = t
        case .failure(let note): return note
        }
        var request = URLRequest(url: endpoint, timeoutInterval: 10)
        request.setValue("Bearer \(token)", forHTTPHeaderField: "Authorization")
        request.setValue("oauth-2025-04-20", forHTTPHeaderField: "anthropic-beta")
        guard let (data, response) = try? await URLSession.shared.data(for: request) else { return unreachable }
        switch (response as? HTTPURLResponse)?.statusCode {
        case 200: break
        case 401, 403: return expired
        default: return unreachable
        }
        guard let body = try? JSONSerialization.jsonObject(with: data) as? [String: Any] else { return unreachable }
        let windows = Self.windows(body).map(\.request)
        return await blocking {
            (try? CoreBridge.shared.call(["op": "setUsage", "agent": "claude", "windows": windows])) == nil ? unreachable : nil
        }
    }

    /// Claude Code's access token. Reading it may show macOS's Keychain prompt, so this blocks; never on main.
    private static func token() -> Result<String, UsageNote> {
        if UserDefaults.standard.bool(forKey: deniedKey) { return .failure(denied) }
        let query: [CFString: Any] = [
            kSecClass: kSecClassGenericPassword,
            kSecAttrService: service,
            kSecReturnData: true,
            kSecMatchLimit: kSecMatchLimitOne,
        ]
        var item: CFTypeRef?
        switch SecItemCopyMatching(query as CFDictionary, &item) {
        case errSecSuccess: break
        case errSecItemNotFound: return .failure(.absent)
        case errSecUserCanceled, errSecAuthFailed:
            UserDefaults.standard.set(true, forKey: deniedKey)
            return .failure(denied)
        default: return .failure(unreachable)
        }
        guard let data = item as? Data,
              let json = try? JSONSerialization.jsonObject(with: data) as? [String: Any],
              let oauth = json["claudeAiOauth"] as? [String: Any],
              let token = oauth["accessToken"] as? String, !token.isEmpty
        else { return .failure(.absent) }
        if let expiresAt = (oauth["expiresAt"] as? NSNumber)?.doubleValue, expiresAt / 1000 < Date().timeIntervalSince1970 {
            return .failure(expired)
        }
        return .success(token)
    }

    /// `{"five_hour": {"utilization": 23.0, "resets_at": "2026-11-30T23:00:00.4+00:00"}, "seven_day": …}`.
    /// A window that hasn't started has no reset time yet.
    static func windows(_ body: [String: Any]) -> [LimitWindow] {
        [("five_hour", "5h"), ("seven_day", "7d")].compactMap { key, label in
            guard let w = body[key] as? [String: Any], let used = (w["utilization"] as? NSNumber)?.doubleValue else { return nil }
            let resets = (w["resets_at"] as? String).flatMap(date).map { Int64($0.timeIntervalSince1970 * 1000) } ?? 0
            return LimitWindow(label: label, usedPercent: used, resetsAt: resets)
        }
    }

    private static let fractional: ISO8601DateFormatter = {
        let f = ISO8601DateFormatter()
        f.formatOptions = [.withInternetDateTime, .withFractionalSeconds]
        return f
    }()
    private static let whole = ISO8601DateFormatter()

    private static func date(_ s: String) -> Date? {
        fractional.date(from: s) ?? whole.date(from: s)
    }
}
