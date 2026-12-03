import SwiftUI

// The quiet rows of a conversation: finished shell calls folded into one disclosure, and delegated work
// as a card. Both draw their details only while open, so a long history costs a header per row.

/// Right when closed, down when open; under Reduce Motion it swaps glyphs instead of turning.
struct DisclosureChevron: View {
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    let open: Bool

    var body: some View {
        Image(systemName: reduceMotion && open ? "chevron.down" : "chevron.right")
            .font(.system(size: 9, weight: .semibold))
            .rotationEffect(.degrees(open && !reduceMotion ? 90 : 0))
            .animation(nil, value: reduceMotion)
            .foregroundStyle(muted)
            .frame(width: 10)
            .accessibilityHidden(true)
    }
}

/// A labelled, selectable monospaced block that scrolls past a fixed height.
struct DetailBlock: View {
    let label: String
    let text: String
    var mono = true

    var body: some View {
        VStack(alignment: .leading, spacing: 2) {
            Text(label).font(.system(size: 10, weight: .medium)).foregroundStyle(muted)
            ScrollView {
                Text(text)
                    .font(.system(size: 11, design: mono ? .monospaced : .default))
                    .foregroundStyle(ink)
                    .textSelection(.enabled)
                    .frame(maxWidth: .infinity, alignment: .leading)
            }
            .frame(maxHeight: 140)
            .fixedSize(horizontal: false, vertical: true)
        }
    }
}

/// "8 commands": adjacent finished shell calls, in order. Open, each shows its command and output.
struct CommandGroupRow: View {
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    let entries: [ChatEntry]
    @Binding var expanded: Set<Int>

    private var members: [Int] { entries.map(\.index) }
    private var title: String { entries.count == 1 ? "1 command" : "\(entries.count) commands" }

    var body: some View {
        let open = expanded.isOpen(members)
        VStack(alignment: .leading, spacing: 6) {
            Button {
                withAnimation(Motion.detail(reduceMotion: reduceMotion)) { expanded.toggle(members) }
            } label: {
                HStack(spacing: 8) {
                    DisclosureChevron(open: open)
                    Image(systemName: "terminal")
                        .font(.system(size: 11, weight: .medium))
                        .foregroundStyle(secondary)
                        .frame(width: 24, height: 24)
                        .background(RoundedRectangle(cornerRadius: Radius.control).fill(Color.white.opacity(Lift.inset)))
                        .accessibilityHidden(true)
                    Text(title).font(.system(size: 12)).foregroundStyle(secondary)
                    Spacer(minLength: 0)
                }
                .frame(minHeight: 28)
                .contentShape(Rectangle())
            }
            .buttonStyle(IslandButtonStyle(radius: Radius.control))
            .accessibilityLabel(title)
            .accessibilityValue(open ? "Expanded" : "Collapsed")
            .accessibilityHint(open ? "Hides the commands" : "Shows the commands and their output")
            if open {
                VStack(alignment: .leading, spacing: 10) {
                    ForEach(entries) { e in
                        VStack(alignment: .leading, spacing: 4) {
                            Text(e.command.isEmpty ? (e.input.isEmpty ? "(no command)" : e.input) : e.command)
                                .font(.system(size: 11, weight: .medium, design: .monospaced))
                                .foregroundStyle(ink)
                                .textSelection(.enabled)
                                .frame(maxWidth: .infinity, alignment: .leading)
                            if !e.output.isEmpty {
                                DetailBlock(label: "Output", text: e.output)
                            } else {
                                Text("No output").font(.system(size: 10)).foregroundStyle(muted)
                            }
                        }
                        .accessibilityElement(children: .contain)
                    }
                }
                .padding(.leading, 18)
                .transition(.opacity)
            }
        }
    }
}

/// A small robot head for delegated work; SF Symbols has none. Fill it with even-odd so the eyes and mouth cut through.
struct RobotGlyph: Shape {
    func path(in r: CGRect) -> Path {
        let w = r.width, h = r.height
        func box(_ x: CGFloat, _ y: CGFloat, _ bw: CGFloat, _ bh: CGFloat) -> CGRect { CGRect(x: r.minX + x * w, y: r.minY + y * h, width: bw * w, height: bh * h) }
        var p = Path()
        p.addEllipse(in: box(0.42, 0.0, 0.16, 0.16))
        p.addRect(box(0.47, 0.14, 0.06, 0.14))
        p.addRoundedRect(in: box(0.12, 0.26, 0.76, 0.6), cornerSize: CGSize(width: 0.16 * w, height: 0.16 * h))
        p.addRoundedRect(in: box(0.0, 0.44, 0.1, 0.24), cornerSize: CGSize(width: 0.04 * w, height: 0.04 * h))
        p.addRoundedRect(in: box(0.9, 0.44, 0.1, 0.24), cornerSize: CGSize(width: 0.04 * w, height: 0.04 * h))
        p.addEllipse(in: box(0.27, 0.43, 0.15, 0.15))
        p.addEllipse(in: box(0.58, 0.43, 0.15, 0.15))
        p.addRoundedRect(in: box(0.32, 0.67, 0.36, 0.07), cornerSize: CGSize(width: 0.03 * w, height: 0.03 * h))
        return p
    }
}

/// Delegated work: a distinct icon, "Subagent", the task's title and the status the provider reported.
struct SubagentCard: View {
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    let entry: ChatEntry
    let task: ChatTask
    var needsApproval = false
    @Binding var expanded: Set<Int>

    private var members: [Int] { [entry.index] }
    private var title: String { task.title.isEmpty ? "Delegated task" : task.title }
    private var status: String {
        if needsApproval && entry.status == "running" { return "Needs approval" }
        switch task.state {
        case "running": return "Running"
        case "launched": return "Launched"
        case "completed": return "Completed"
        case "failed": return "Failed"
        case "interrupted": return "Interrupted"
        default: return task.state.prefix(1).uppercased() + task.state.dropFirst()
        }
    }

    var body: some View {
        let open = expanded.isOpen(members)
        VStack(alignment: .leading, spacing: 8) {
            Button {
                withAnimation(Motion.detail(reduceMotion: reduceMotion)) { expanded.toggle(members) }
            } label: {
                HStack(spacing: 10) {
                    DisclosureChevron(open: open)
                    RobotGlyph()
                        .fill(ink, style: FillStyle(eoFill: true))
                        .frame(width: 14, height: 14)
                        .frame(width: 30, height: 30)
                        .background(RoundedRectangle(cornerRadius: Radius.control).fill(Color.white.opacity(Lift.selected)))
                        .accessibilityHidden(true)
                    VStack(alignment: .leading, spacing: 1) {
                        Text("Subagent").font(.system(size: 11)).foregroundStyle(secondary)
                        Text(title).font(.system(size: 13, weight: .semibold)).foregroundStyle(ink)
                            .lineLimit(2).multilineTextAlignment(.leading)
                    }
                    .layoutPriority(1)
                    Spacer(minLength: 6)
                    HStack(spacing: 5) {
                        Text(status).font(.system(size: 11)).foregroundStyle(secondary)
                        if task.state == "running" { ProgressView().controlSize(.mini) }
                        else if task.state == "completed" { Image(systemName: "checkmark").font(.system(size: 9, weight: .semibold)).foregroundStyle(secondary) }
                        else if task.state == "failed" || task.state == "interrupted" { Image(systemName: "exclamationmark.triangle").font(.system(size: 10)).foregroundStyle(secondary) }
                    }
                    .fixedSize()
                    .accessibilityHidden(true)
                }
                .padding(.horizontal, 10).padding(.vertical, 8)
                .frame(maxWidth: .infinity, alignment: .leading)
                .background(RoundedRectangle(cornerRadius: Radius.card).fill(Color.white.opacity(Lift.inset)))
                .overlay(RoundedRectangle(cornerRadius: Radius.card).strokeBorder(Color.white.opacity(Lift.block)))
                .contentShape(RoundedRectangle(cornerRadius: Radius.card))
            }
            .buttonStyle(IslandButtonStyle(radius: Radius.card))
            .accessibilityLabel("Subagent, \(title)")
            .accessibilityValue(status)
            .accessibilityHint(open ? "Hides the task details" : "Shows the task details")
            if open {
                VStack(alignment: .leading, spacing: 8) {
                    if !task.agent.isEmpty { DetailBlock(label: "Agent", text: task.agent) }
                    if !task.prompt.isEmpty { DetailBlock(label: "Task", text: task.prompt, mono: false) }
                    if !task.result.isEmpty {
                        DetailBlock(label: "Result", text: task.result, mono: false)
                    } else {
                        Text(task.state == "running" || task.state == "launched" ? "No result yet" : "No result reported")
                            .font(.system(size: 10)).foregroundStyle(muted)
                    }
                }
                .padding(.leading, 18)
                .transition(.opacity)
            }
        }
    }
}
