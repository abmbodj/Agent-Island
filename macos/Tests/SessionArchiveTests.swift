// Run: swiftc -parse-as-library macos/AgentIsland/SessionArchive.swift macos/AgentIsland/SessionList.swift macos/Tests/SessionArchiveTests.swift -o /tmp/agent-island-archive-tests && /tmp/agent-island-archive-tests
import Foundation

@main
struct SessionArchiveTests {
    static func main() {
        let suite = "AgentIsland.SessionArchiveTests.\(UUID().uuidString)"
        let defaults = UserDefaults(suiteName: suite)!
        defer { defaults.removePersistentDomain(forName: suite) }
        let store = SessionArchive(defaults: defaults)
        let claude = SessionKey(agent: "claude", id: "a:b")
        let codex = SessionKey(agent: "codex", id: "one")
        var keys = store.load()
        assert(keys.isEmpty)
        keys = store.set(claude, archived: true, in: keys)
        keys = store.set(codex, archived: true, in: keys)
        assert(SessionArchive(defaults: defaults).load() == [claude, codex], "ids containing a colon must round-trip")
        keys = store.set(codex, archived: false, in: keys)
        assert(SessionArchive(defaults: defaults).load() == [claude])

        func live(_ key: SessionKey, _ state: SessionState) -> SessionList.Live {
            .init(key: key, title: key.id, cwd: "/p", state: state, since: 1)
        }
        let list = SessionList(live: [live(claude, .idle), live(codex, .idle)], archived: [claude])
        assert(list.archived.map(\.session) == [claude])
        assert(list.entries.map(\.session) == [codex])
        assert(list.search("a").allSatisfy { $0.session != claude }, "archived rows stay out of search")
        let waiting = SessionList(live: [live(claude, .needsInput)], archived: [claude])
        assert(waiting.archived.isEmpty && waiting.waiting.count == 1, "a request is never buried")
        print("ok")
    }
}
