import SwiftUI

/// Provider limits at the bottom of every expanded screen, folded into one quiet "Usage" line until asked for.
/// Shown, each provider's are read live when they appear and every minute after, only while the panel is open;
/// Claude's also arrive through its status line while the CLI runs. Each provider gets its own row, numbers
/// that aren't fresh say how old they are, and credits show under the meters only while they're being spent.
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
                            revealed: revealed,
                            signIn: signIn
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

    /// Terminal signs Claude Code in; the next minute's read (or the next opening) picks the sign-in up.
    private func signIn(_ bin: String) {
        guard ClaudeUsage.signIn(bin: bin) else {
            model.usageNotes["claude"] = .problem("Couldn't open Terminal. Run claude auth login")
            return
        }
        model.usageReadAt["claude"] = nil
    }

    private var toggle: some View {
        Button { model.usageShown.toggle() } label: {
            HStack(spacing: Space.xs) {
                BlinkingEye(shut: model.usageShown, visible: model.isOpen)
                    .font(.system(size: 10, weight: .medium))
                    .frame(width: 14)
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
    let signIn: (String) -> Void
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    /// The row first showed a message; numbers that replace it fill in too.
    @State private var waited = false

    private var message: String {
        if case .problem(let text) = note { return text }
        if case .signIn = note { return "Sign in to Claude Code for live usage" }
        if checking { return "Checking…" }
        return agent == "claude" ? "Shows once Claude Code runs" : "No limits yet"
    }

    /// How long ago numbers older than 15 minutes were read; they show this instead of when they reset.
    private var elapsed: String? {
        guard let usage, now.timeIntervalSince1970 * 1000 - Double(usage.observedAt) > 15 * 60 * 1000 else { return nil }
        return Fmt.elapsed(usage.observedAt, now: now)
    }

    /// Credits from a live read in the last 15 minutes; older ones may be from before a reset or a new month.
    private var credits: Credits? {
        guard let c = usage?.credits, now.timeIntervalSince1970 * 1000 - Double(c.observedAt) <= 15 * 60 * 1000 else { return nil }
        return c
    }

    /// The CLI to sign in, while the row has nothing current to show without it.
    private var signInBin: String? {
        guard case .signIn(let bin) = note, usage?.windows.isEmpty ?? true || elapsed != nil else { return nil }
        return bin
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            limits
            if let credits {
                HStack(spacing: 4) {
                    Text("Credits").foregroundStyle(secondary)
                    Spacer(minLength: 4)
                    Text(Fmt.credits(credits)).foregroundStyle(muted).lineLimit(1)
                }
                .font(.system(size: 10).monospacedDigit())
                .padding(.leading, 112)
                .transition(.opacity)
                .accessibilityElement(children: .ignore)
                .accessibilityLabel("Usage credits")
                .accessibilityValue(Fmt.credits(credits))
            }
        }
        .animation(Motion.feedback(reduceMotion: reduceMotion), value: credits)
    }

    private var limits: some View {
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
            if let bin = signInBin {
                BannerButton(title: "Sign in") { signIn(bin) }
                    .help("Opens Terminal to sign Claude Code in")
                    .accessibilityHint("Opens Terminal to sign Claude Code in")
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

/// The usage toggle's eye. It blinks like an eye: the upper lid sweeps down, rests on the lower lid for an
/// instant, then lifts a little slower than it fell. It blinks once each time the panel opens, and on every
/// toggle, where it changes between open and slashed while shut. Nothing runs between blinks.
private struct BlinkingEye: View {
    /// Usage is showing, so the eye offers to hide it.
    let shut: Bool
    /// The panel is open. Some screens stay mounted while it's collapsed, so appearing isn't opening.
    let visible: Bool
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @State private var drawnShut: Bool
    /// 0 is open, 1 is closed.
    @State private var lid: CGFloat = 0

    init(shut: Bool, visible: Bool) {
        (self.shut, self.visible) = (shut, visible)
        _drawnShut = State(initialValue: shut)
    }

    var body: some View {
        Image(systemName: drawnShut ? "eye.slash" : "eye")
            .mask(Eyelid(closed: lid))
            // The lid's edge, drawn while it's down, so the sweep reads as a lid rather than a wipe.
            .overlay(EyelidEdge(closed: lid).stroke(lineWidth: 1.1).clipShape(Ellipse()).opacity(lid > 0.05 ? 1 : 0))
            // After the panel's own opening motion, so the blink is seen rather than lost in it.
            .task(id: visible) {
                guard visible else { return }
                try? await Task.sleep(nanoseconds: 250_000_000)
                if !Task.isCancelled { blink() }
            }
            .onChange(of: shut) { _, _ in blink() }
    }

    private func blink() {
        guard !reduceMotion else { drawnShut = shut; return }
        withAnimation(.easeIn(duration: 0.09)) { lid = 1 } completion: {
            // Each toggle runs its own blink with its own `shut`, so the last toggle decides the eye.
            drawnShut = shut
            withAnimation(.easeOut(duration: 0.17).delay(0.03)) { lid = 0 }
        }
    }
}

/// The upper lid's edge: a curve that starts just above the eye and sags as it falls, coming to rest on the
/// eye's lower outline, which is then all that shows (a closed eye).
private struct EyelidEdge: Shape {
    var closed: CGFloat
    var animatableData: CGFloat {
        get { closed }
        set { closed = newValue }
    }

    func path(in r: CGRect) -> Path {
        let y = r.minY - 1 + closed * (r.midY - r.minY + 1)
        // A quadratic's middle sits half its control offset below the ends: at rest, just above the bottom.
        let sag = closed * (r.height - 3)
        var p = Path()
        p.move(to: CGPoint(x: r.minX - 1, y: y))
        p.addQuadCurve(to: CGPoint(x: r.maxX + 1, y: y), control: CGPoint(x: r.midX, y: y + sag))
        return p
    }
}

/// What the lid leaves showing: everything below its edge.
private struct Eyelid: Shape {
    var closed: CGFloat
    var animatableData: CGFloat {
        get { closed }
        set { closed = newValue }
    }

    func path(in r: CGRect) -> Path {
        var p = EyelidEdge(closed: closed).path(in: r)
        p.addLine(to: CGPoint(x: r.maxX + 1, y: r.maxY + 1))
        p.addLine(to: CGPoint(x: r.minX - 1, y: r.maxY + 1))
        p.closeSubpath()
        return p
    }
}
