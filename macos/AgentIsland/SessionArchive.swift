import Foundation

/// Local "hide from the list" flags, keyed by the agent's durable session ID.
/// Never touches the agent's transcript, project or working directory; unarchiving just brings the row back.
struct SessionArchive {
    private let defaults: UserDefaults
    private let storageKey = "archivedSessions"

    init(defaults: UserDefaults = .standard) { self.defaults = defaults }

    func load() -> Set<SessionKey> {
        Set((defaults.stringArray(forKey: storageKey) ?? []).compactMap(Self.key))
    }

    /// Returns the new archived set so the caller can publish it.
    func set(_ key: SessionKey, archived: Bool, in current: Set<SessionKey>) -> Set<SessionKey> {
        var next = current
        if archived { next.insert(key) } else { next.remove(key) }
        defaults.set(next.map(Self.raw).sorted(), forKey: storageKey)
        return next
    }

    private static func raw(_ key: SessionKey) -> String { "\(key.agent):\(key.id)" }

    private static func key(_ raw: String) -> SessionKey? {
        guard let colon = raw.firstIndex(of: ":") else { return nil }
        let id = raw[raw.index(after: colon)...]
        return id.isEmpty ? nil : SessionKey(agent: String(raw[..<colon]), id: String(id))
    }
}
