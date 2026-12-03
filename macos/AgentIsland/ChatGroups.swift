import Foundation

/// How the transcript treats one entry when it folds quiet runs: only a finished shell call joins a group.
enum ChatRowRole { case command, other }

protocol ChatRowSource {
    var rowIndex: Int { get }
    var rowRole: ChatRowRole { get }
}

/// One line of the visible transcript: a single entry, or a run of adjacent finished shell calls.
enum ChatLine<Entry: ChatRowSource> {
    case single(Entry)
    case commands([Entry])

    /// Stable while the run grows at its end, which is how a live chat grows.
    var id: Int {
        switch self {
        case .single(let e): return e.rowIndex
        case .commands(let run): return run[0].rowIndex
        }
    }

    /// Folds `entries` (the visible page only, in order). Anything that is not a finished command ends the run,
    /// so messages, plans, subagent cards, running or failed calls and approvals keep their place.
    static func fold(_ entries: [Entry]) -> [ChatLine<Entry>] {
        var rows: [ChatLine<Entry>] = []
        rows.reserveCapacity(entries.count)
        var run: [Entry] = []
        func flush() {
            if !run.isEmpty { rows.append(.commands(run)); run.removeAll() }
        }
        for e in entries {
            if e.rowRole == .command { run.append(e) } else { flush(); rows.append(.single(e)) }
        }
        flush()
        return rows
    }
}

/// Which disclosures are open, by entry index. A row is open when any entry it holds was opened, so a
/// command opened while running stays open after it finishes and joins a group, and a group that gains
/// earlier or later commands keeps its state.
extension Set where Element == Int {
    func isOpen(_ members: [Int]) -> Bool { members.contains(where: contains) }

    mutating func toggle(_ members: [Int]) {
        if isOpen(members) { members.forEach { remove($0) } } else if let first = members.first { insert(first) }
    }
}
