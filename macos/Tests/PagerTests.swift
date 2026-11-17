// Run: swiftc -parse-as-library macos/AgentIsland/Pager.swift macos/Tests/PagerTests.swift -o /tmp/agent-island-pager-tests && /tmp/agent-island-pager-tests
import CoreGraphics

@main
struct PagerTests {
    static func main() {
        let fits = Pager(heights: [60, 60, 60], capacity: 200, controlHeight: 30)
        assert(fits.pages == [0..<3], "everything that fits is one page with no control")

        let split = Pager(heights: Array(repeating: 60, count: 7), capacity: 200, controlHeight: 30)
        assert(split.pages == [0..<2, 2..<4, 4..<6, 6..<7], "\(split.pages)")
        assert(split.pages.allSatisfy { $0.count * 60 <= 170 }, "each page leaves room for its control")
        assert(split.page(containing: 5) == 2)

        let titled = Pager(heights: [24, 60, 60, 24, 60], capacity: 200, controlHeight: 30,
                           keepsWithNext: [true, false, false, true, false])
        assert(titled.pages == [0..<3, 3..<5], "a section title moves to the page its rows start: \(titled.pages)")

        let tall = Pager(heights: [400, 20], capacity: 200, controlHeight: 30)
        assert(tall.pages == [0..<1, 1..<2], "an oversized line still advances")

        let empty = Pager(heights: [], capacity: 200, controlHeight: 30)
        assert(empty.pages == [0..<0] && empty.count == 1)
        print("pager tests passed")
    }
}
