import CoreGraphics

/// Splits fixed-height lines into pages that fit the panel, so the session list never scrolls.
/// Pages after the first reserve room for the page control; a section title never ends a page.
struct Pager: Equatable {
    let pages: [Range<Int>]

    init(heights: [CGFloat], capacity: CGFloat, controlHeight: CGFloat, keepsWithNext: [Bool] = []) {
        let n = heights.count
        guard heights.reduce(0, +) > capacity else {
            pages = [0..<n]
            return
        }
        let room = capacity - controlHeight
        var out: [Range<Int>] = [], start = 0
        while start < n {
            var end = start, used: CGFloat = 0
            while end < n && used + heights[end] <= room {
                used += heights[end]
                end += 1
            }
            if end == start { end = start + 1 } // a line taller than the page still gets one
            while end - 1 > start && end < n && keepsWithNext.indices.contains(end - 1) && keepsWithNext[end - 1] {
                end -= 1
            }
            out.append(start..<end)
            start = end
        }
        pages = out
    }

    var count: Int { pages.count }

    func page(containing line: Int) -> Int {
        pages.firstIndex { $0.contains(line) } ?? 0
    }
}
