import SwiftUI

/// Provider limits at the bottom of every expanded screen, folded into one quiet "Usage" line until asked for.
/// Shown, Codex's are read live when they appear and every minute after, only while the panel is open;
/// Claude's arrive through its status line while Claude Code runs. Each provider gets its own row, and
/// numbers that aren't fresh say how old they are.
struct UsageFooter: View {
    @ObservedObject var model: PanelModel
    let now: Date
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @State private var hover = false
    /// Set when usage is revealed here, so its meters fill in. A footer that mounts with usage already
    /// showing (a screen change) draws them settled: the fill marks a reveal, not navigation.
    @State private var revealed = false

    private func usage(_ agent: String) -> AgentUsage? {
        agent == "claude" ? model.snapshot.usage.claude : model.snapshot.usage.codex
    }

    /// An agent that isn't installed or signed in, with no numbers from anywhere, stays out of the way.
    private var agents: [String] {
        PanelModel.usageAgents.filter { model.usageNotes[$0] != .absent || usage($0) != nil }
    }

    var body: some View {
        VStack(alignment: .leading, spacing: Space.s) {
            toggle
            if model.usageShown {
                VStack(spacing: Space.s) {
                    ForEach(Array(agents.enumerated()), id: \.element) { index, agent in
                        UsageRow(
                            agent: agent,
                            usage: usage(agent),
                            note: model.usageNotes[agent],
                            checking: model.usageChecking.contains(agent),
                            now: now,
                            order: index,
                            revealed: revealed
                        )
                        .transition(.opacity)
                    }
                }
                .transition(.lid(reduceMotion: reduceMotion))
            }
        }
        .padding(.horizontal, Space.gutter)
        .padding(.top, Space.s)
        .overlay(alignment: .top) { Hairline().padding(.horizontal, Space.gutter) }
        .animation(Motion.detail(reduceMotion: reduceMotion) ?? Motion.feedback(reduceMotion: true), value: model.usageShown)
        .animation(Motion.feedback(reduceMotion: reduceMotion), value: agents)
        .onChange(of: model.usageShown) { _, shown in revealed = shown }
        // One reading on reveal, then a minute apart; nothing while folded away or collapsed.
        .task(id: model.usageShown && model.isOpen) {
            guard model.usageShown && model.isOpen else { return }
            while !Task.isCancelled {
                model.refreshUsage()
                try? await Task.sleep(nanoseconds: 60_000_000_000)
            }
        }
    }

    private var toggle: some View {
        Button { model.usageShown.toggle() } label: {
            HStack(spacing: Space.xs) {
                // The eye blinks shut (or open) as the meters fold away (or open).
                Image(systemName: model.usageShown ? "eye.slash" : "eye")
                    .font(.system(size: 10, weight: .medium))
                    .frame(width: 14)
                    .contentTransition(reduceMotion ? .identity : .symbolEffect(.replace.downUp))
                Text("Usage").font(TextStyle.meta)
                if model.usageShown && !model.usageChecking.isEmpty {
                    ProgressView().controlSize(.mini).scaleEffect(0.7).frame(width: 12, height: 12)
                        .transition(.opacity)
                }
                Spacer(minLength: Space.s)
                if hover { KeyHint("⌘U") }
            }
            .foregroundStyle(hover ? ink : secondary)
            .animation(Motion.feedback(reduceMotion: reduceMotion), value: hover)
            .animation(Motion.feedback(reduceMotion: reduceMotion), value: model.usageChecking.isEmpty)
            .frame(height: 20)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .onHover { hover = $0 }
        .help(model.usageShown ? "Hide usage (⌘U)" : "Show usage (⌘U)")
        .accessibilityLabel(model.usageShown ? "Hide usage" : "Show usage")
        .accessibilityHint("Command U")
    }
}

private struct UsageRow: View {
    let agent: String
    let usage: AgentUsage?
    /// Why the last read gave nothing, shown only when there are no numbers to show instead.
    let note: UsageNote?
    let checking: Bool
    let now: Date
    /// Position in the list; later rows' meters fill a beat after earlier ones.
    let order: Int
    /// Usage was just revealed, so the meters fill in.
    let revealed: Bool
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    /// The row first showed a message; numbers that replace it fill in too.
    @State private var waited = false

    private var message: String {
        if case .problem(let text) = note { return text }
        if checking { return "Checking…" }
        return agent == "claude" ? "Shows once Claude Code runs" : "No limits yet"
    }

    /// How long ago numbers older than 15 minutes were read; they show this instead of when they reset.
    private var elapsed: String? {
        guard let usage, now.timeIntervalSince1970 * 1000 - Double(usage.observedAt) > 15 * 60 * 1000 else { return nil }
        return Fmt.elapsed(usage.observedAt, now: now)
    }

    var body: some View {
        HStack(alignment: .center, spacing: 12) {
            HStack(spacing: 6) {
                AgentMark(agent: agent, size: 12).accessibilityHidden(true)
                Text(Fmt.agentName(agent)).font(.system(size: 12, weight: .medium)).foregroundStyle(ink)
            }
            .frame(width: 100, alignment: .leading)
            .help(elapsed.map { "Last read \($0) ago" } ?? "Usage left in each limit window")
            if let windows = usage?.windows, !windows.isEmpty {
                ForEach(Array(windows.enumerated()), id: \.element.label) { index, w in
                    Meter(window: w, now: now, age: elapsed.map { "as of \($0) ago" }, fillIn: revealed || waited, delay: Double(order * 2 + index) * 0.04)
                }
                .transition(.opacity)
            } else {
                Text(message)
                    .font(TextStyle.meta).foregroundStyle(secondary)
                    .lineLimit(1)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .contentTransition(.opacity)
                    .transition(.opacity)
            }
        }
        .frame(minHeight: 24)
        // "Checking…" gives way to the numbers with a crossfade, not a jump.
        .animation(Motion.feedback(reduceMotion: reduceMotion), value: usage?.windows.isEmpty ?? true)
        .animation(Motion.feedback(reduceMotion: reduceMotion), value: message)
        .onAppear { waited = usage?.windows.isEmpty ?? true }
        .accessibilityElement(children: .contain)
        .accessibilityLabel("\(Fmt.agentName(agent)) usage")
    }
}

private struct Meter: View {
    let window: LimitWindow
    let now: Date
    /// Set when the numbers aren't fresh: shown in place of the reset time.
    let age: String?
    /// Grow the fill from empty on appearing; otherwise it's drawn settled.
    let fillIn: Bool
    /// How long after appearing the fill starts, so a row's meters fill left to right.
    let delay: Double
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    /// The fill grows from empty when the meter appears, then follows the value.
    @State private var filled: Bool

    init(window: LimitWindow, now: Date, age: String?, fillIn: Bool, delay: Double) {
        (self.window, self.now, self.age, self.fillIn, self.delay) = (window, now, age, fillIn, delay)
        // A settled meter starts full, so it never draws a frame at empty.
        _filled = State(initialValue: !fillIn)
    }

    private var left: Double { min(100, max(0, 100 - window.usedPercent)) }
    private var shownLeft: Double { filled ? left : 0 }
    private var low: Bool { left <= 10 }

    static func name(_ label: String) -> String {
        switch label {
        case "5h": return "5-hour"
        case "7d", "wk": return "Weekly"
        default: return label
        }
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 3) {
            HStack(spacing: 4) {
                Text(Self.name(window.label)).foregroundStyle(secondary)
                Spacer(minLength: 4)
                Text(age ?? "resets \(Fmt.until(window.resetsAt, now: now))").foregroundStyle(muted).lineLimit(1)
            }
            .font(.system(size: 10).monospacedDigit())
            HStack(spacing: 6) {
                Capsule()
                    .fill(Color.white.opacity(Lift.raised))
                    .frame(height: 4)
                    .overlay(alignment: .leading) {
                        GeometryReader { g in
                            Capsule()
                                .fill(ink.opacity(low ? 1 : 0.85))
                                .frame(width: g.size.width * shownLeft / 100)
                        }
                    }
                Text("\(Int(shownLeft.rounded()))%")
                    .font(.system(size: 11, weight: low ? .bold : .medium).monospacedDigit())
                    .foregroundStyle(ink)
                    .contentTransition(.numericText(value: shownLeft))
                    .frame(minWidth: 30, alignment: .trailing)
            }
        }
        .frame(maxWidth: .infinity)
        // Only a changed value moves the fill; the once-a-second clock re-render does not.
        .animation(Motion.detail(reduceMotion: reduceMotion), value: left)
        .onAppear {
            guard !filled else { return }
            guard fillIn, let fill = Motion.fill(reduceMotion: reduceMotion) else { filled = true; return }
            withAnimation(fill.delay(delay)) { filled = true }
        }
        .accessibilityElement(children: .ignore)
        .accessibilityLabel("\(Self.name(window.label)) limit")
        .accessibilityValue("\(Int(left.rounded())) percent left, resets in \(Fmt.until(window.resetsAt, now: now))" + (age.map { ", \($0)" } ?? ""))
    }
}

extension PanelModel {
    func usageFooter(now: Date) -> UsageFooter {
        UsageFooter(model: self, now: now)
    }
}

/// The footer for screens without their own clock; reset times only need minute precision.
struct LiveUsageFooter: View {
    @ObservedObject var model: PanelModel

    var body: some View {
        // The new-session screen stays mounted while collapsed when nothing is running: no ticks then.
        TimelineView(.periodic(from: model.isOpen ? .now : .distantFuture, by: 30)) { ctx in model.usageFooter(now: ctx.date) }
    }
}

/// The usage meters open like an eyelid, from their middle line outward, and close back to it.
private struct Lid: ViewModifier {
    let open: CGFloat

    func body(content: Content) -> some View {
        content
            .mask(Rectangle().scaleEffect(x: 1, y: open, anchor: .center))
            .opacity(open < 0.1 ? 0 : 1)
    }
}

extension AnyTransition {
    /// Under Reduce Motion the lid is a plain fade.
    static func lid(reduceMotion: Bool) -> AnyTransition {
        reduceMotion ? .opacity : .modifier(active: Lid(open: 0.02), identity: Lid(open: 1))
    }
}
