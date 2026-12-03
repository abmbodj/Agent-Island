// Run: swiftc -parse-as-library macos/AgentIsland/ChatGroups.swift macos/Tests/ChatGroupsTests.swift -o /tmp/agent-island-chat-groups-tests && /tmp/agent-island-chat-groups-tests
import Foundation

private struct Item: ChatRowSource {
    let rowIndex: Int
    let rowRole: ChatRowRole
}

private func items(_ roles: String) -> [Item] {
    roles.enumerated().map { Item(rowIndex: $0.offset, rowRole: $0.element == "c" ? .command : .other) }
}

private func shape(_ rows: [ChatLine<Item>]) -> [String] {
    rows.map {
        switch $0 {
        case .single(let e): return "s\(e.rowIndex)"
        case .commands(let run): return "c\(run.map { String($0.rowIndex) }.joined(separator: ","))"
        }
    }
}

@main
struct ChatGroupsTests {
    static func main() {
        assert(shape(ChatLine.fold(items("mccm"))) == ["s0", "c1,2", "s3"], "adjacent commands fold; messages stay")
        assert(shape(ChatLine.fold(items("ccxcc"))) == ["c0,1", "s2", "c3,4"], "a subagent or failure splits two groups")
        assert(shape(ChatLine.fold(items("c"))) == ["c0"], "one command is still a group")
        assert(shape(ChatLine.fold(items(""))) == [])
        assert(shape(ChatLine.fold(items("cc"))) == ["c0,1"])

        let before = ChatLine.fold(items("mcc")), after = ChatLine.fold(items("mccc"))
        assert(before[1].id == after[1].id, "a group's id holds while commands stream in")

        var open = Set<Int>()
        open.toggle([3, 4])
        assert(open.isOpen([3, 4, 5]) && open.isOpen([2, 3]), "growing at either end keeps a group open")
        assert(!open.isOpen([5, 6]))
        open.toggle([2, 3, 4])
        assert(open.isEmpty, "closing clears every member")
        open.insert(7)
        assert(open.isOpen([6, 7, 8]), "a running command opened alone stays open once folded into a group")
        print("chat group tests passed")
    }
}
