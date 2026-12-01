import Foundation
import Security

/// Claude's limits, read the way Claude's own apps read them: Claude Code's sign-in from the Keychain, then the
/// account's usage endpoint. The sign-in is only read, never refreshed: refreshing rotates it and would sign
/// Claude Code out. An expired one waits for Claude Code to renew it on its next run.
enum ClaudeUsage {
    enum Problem: Error {
        case notSignedIn, keychainDenied, expired, unavailable

        /// One short line for the usage row.
        var text: String {
            switch self {
            case .notSignedIn: return "Sign in to Claude Code to see limits"
            case .keychainDenied: return "Allow Keychain access in Setup to see limits"
            case .expired: return "Open Claude Code to refresh its sign-in"
            case .unavailable: return "Couldn't reach Claude"
            }
        }
    }

    private static let service = "Claude Code-credentials"
    /// macOS doesn't remember a Deny, so without this every read would ask again. Setup clears it and asks once more.
    private static let deniedKey = "claudeKeychainDenied"

    /// Setup asks here, so the one prompt appears beside the choice it belongs to. Blocks while macOS asks.
    static func askForAccess() {
        UserDefaults.standard.removeObject(forKey: deniedKey)
        _ = token()
    }

    /// Reading the item may show macOS's Keychain prompt the first time, so call this off the main thread.
    static func token() -> Result<String, Problem> {
        if UserDefaults.standard.bool(forKey: deniedKey) { return .failure(.keychainDenied) }
        let query: [CFString: Any] = [
            kSecClass: kSecClassGenericPassword,
            kSecAttrService: service,
            kSecReturnData: true,
            kSecMatchLimit: kSecMatchLimitOne,
        ]
        var item: CFTypeRef?
        switch SecItemCopyMatching(query as CFDictionary, &item) {
        case errSecSuccess: break
        case errSecItemNotFound: return .failure(.notSignedIn)
        case errSecUserCanceled, errSecAuthFailed:
            UserDefaults.standard.set(true, forKey: deniedKey)
            return .failure(.keychainDenied)
        case errSecInteractionNotAllowed: return .failure(.unavailable)
        default: return .failure(.unavailable)
        }
        guard let data = item as? Data,
              let json = try? JSONSerialization.jsonObject(with: data) as? [String: Any],
              let oauth = json["claudeAiOauth"] as? [String: Any],
              let token = oauth["accessToken"] as? String, !token.isEmpty
        else { return .failure(.notSignedIn) }
        if let expires = (oauth["expiresAt"] as? NSNumber)?.doubleValue, expires / 1000 < Date().timeIntervalSince1970 {
            return .failure(.expired)
        }
        return .success(token)
    }

    /// The 5-hour and weekly windows, as `setUsage` takes them. Blocks; call off the main thread.
    static func read() -> Result<[[String: Any]], Problem> {
        let token: String
        switch Self.token() {
        case .success(let t): token = t
        case .failure(let p): return .failure(p)
        }
        var request = URLRequest(url: URL(string: "https://api.anthropic.com/api/oauth/usage")!, timeoutInterval: 10)
        request.setValue("Bearer \(token)", forHTTPHeaderField: "Authorization")
        request.setValue("oauth-2025-04-20", forHTTPHeaderField: "anthropic-beta")
        var result: Result<[[String: Any]], Problem> = .failure(.unavailable)
        let done = DispatchSemaphore(value: 0)
        URLSession.shared.dataTask(with: request) { data, response, _ in
            defer { done.signal() }
            let status = (response as? HTTPURLResponse)?.statusCode ?? 0
            if status == 401 || status == 403 { result = .failure(.expired); return }
            guard status == 200, let data, let body = try? JSONSerialization.jsonObject(with: data) as? [String: Any] else { return }
            result = .success(windows(body))
        }.resume()
        done.wait()
        return result
    }

    /// `{"five_hour": {"utilization": 23.0, "resets_at": "2026-11-30T23:00:00.4+00:00"}, "seven_day": …}`.
    /// A window that hasn't started has no reset time; it goes to the core with `resetsAt` 0.
    static func windows(_ body: [String: Any]) -> [[String: Any]] {
        [("five_hour", "5h"), ("seven_day", "7d")].compactMap { key, label in
            guard let w = body[key] as? [String: Any], let used = (w["utilization"] as? NSNumber)?.doubleValue else { return nil }
            let resets = (w["resets_at"] as? String).flatMap(date).map { Int64($0.timeIntervalSince1970 * 1000) } ?? 0
            return ["label": label, "usedPercent": used, "resetsAt": resets]
        }
    }

    private static func date(_ s: String) -> Date? {
        let f = ISO8601DateFormatter()
        f.formatOptions = [.withInternetDateTime, .withFractionalSeconds]
        if let d = f.date(from: s) { return d }
        f.formatOptions = [.withInternetDateTime]
        return f.date(from: s)
    }
}
