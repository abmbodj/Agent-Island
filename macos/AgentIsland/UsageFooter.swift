import SwiftUI

/// Provider limits at the bottom of every expanded screen, folded into one quiet "Usage" line until asked for.
/// Shown, they're read live from each provider (Claude's usage endpoint, Codex's app-server) when they
/// appear and every minute after, only while the panel is open. Claude Code and Codex each get their own row.
struct UsageFooter: View {
    @ObservedObject var model: PanelModel
    let now: Date
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @State private var hover = false

    private func usage(_ agent: String) -> AgentUsage? {
        agent == "claude" ? model.snapshot.usage.claude : model.snapshot.usage.codex
    }

    /// An agent that isn't installed or signed in, with no numbers from anywhere, stays out of the way.
    private var agents: [String] {
        ["claude", "codex"].filter { model.usageProblems[$0] != "" || usage($0) != nil }
    }

    var body: some View {
        VStack(alignment: .leading, spacing: Space.s) {
            toggle
            if model.usageShown {
                VStack(spacing: Space.s) {
                    ForEach(agents, id: \.self) { agent in
                        UsageRow(
                            agent: agent,
                            usage: usage(agent),
                            problem: model.usageProblems[agent],
                            checking: model.usageChecking.contains(agent),
                            now: now
                        )
                    }
                }
                .transition(.opacity)
            }
        }
        .padding(.horizontal, Space.gutter)
        .padding(.top, Space.s)
        .overlay(alignment: .top) { Hairline().padding(.horizontal, Space.gutter) }
        .animation(Motion.feedback(reduceMotion: reduceMotion), value: model.usageShown)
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
                Image(systemName: model.usageShown ? "eye.slash" : "eye")
                    .font(.system(size: 10, weight: .medium))
                    .frame(width: 14)
                Text("Usage").font(TextStyle.meta)
                if model.usageShown && !model.usageChecking.isEmpty {
                    ProgressView().controlSize(.mini).scaleEffect(0.7).frame(width: 12, height: 12)
                }
                Spacer(minLength: Space.s)
                if hover { KeyHint("⌘U") }
            }
            .foregroundStyle(hover ? ink : secondary)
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
    let problem: String?
    let checking: Bool
    let now: Date

    /// Older than 15 minutes is labelled stale rather than presented as current.
    private var stale: String? {
        guard let usage, now.timeIntervalSince1970 * 1000 - Double(usage.observedAt) > 15 * 60 * 1000 else { return nil }
        return "As of \(Fmt.elapsed(usage.observedAt, now: now)) ago"
    }

    var body: some View {
        HStack(alignment: .center, spacing: 12) {
            HStack(spacing: 6) {
                AgentMark(agent: agent, size: 12).accessibilityHidden(true)
                Text(Fmt.agentName(agent)).font(.system(size: 12, weight: .medium)).foregroundStyle(ink)
            }
            .frame(width: 100, alignment: .leading)
            .help(stale ?? "Usage left in each limit window")
            if let windows = usage?.windows, !windows.isEmpty {
                ForEach(windows, id: \.label) { w in
                    Meter(window: w, now: now, stale: stale != nil)
                }
            } else {
                Text(problem ?? (checking ? "Checking…" : "No limits yet"))
                    .font(TextStyle.meta).foregroundStyle(secondary)
                    .lineLimit(1)
                    .frame(maxWidth: .infinity, alignment: .leading)
            }
        }
        .frame(minHeight: 24)
        .accessibilityElement(children: .contain)
        .accessibilityLabel("\(Fmt.agentName(agent)) usage")
    }
}

private struct Meter: View {
    let window: LimitWindow
    let now: Date
    /// Older than 15 minutes: the reset time is replaced by "stale" rather than presented as current.
    let stale: Bool
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    private var left: Double { min(100, max(0, 100 - window.usedPercent)) }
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
                Text(stale ? "stale" : window.resetsAt == 0 ? "not started" : "resets \(Fmt.until(window.resetsAt, now: now))").foregroundStyle(muted).lineLimit(1)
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
                                .frame(width: g.size.width * left / 100)
                        }
                    }
                Text("\(Int(left.rounded()))%")
                    .font(.system(size: 11, weight: low ? .bold : .medium).monospacedDigit())
                    .foregroundStyle(ink)
                    .contentTransition(.numericText(value: left))
                    .frame(minWidth: 30, alignment: .trailing)
            }
        }
        .frame(maxWidth: .infinity)
        // Only a changed value moves the fill; the once-a-second clock re-render does not.
        .animation(Motion.detail(reduceMotion: reduceMotion), value: left)
        .accessibilityElement(children: .ignore)
        .accessibilityLabel("\(Self.name(window.label)) limit")
        .accessibilityValue("\(Int(left.rounded())) percent left" + (window.resetsAt == 0 ? ", not started" : ", resets in \(Fmt.until(window.resetsAt, now: now))") + (stale ? ", last read over 15 minutes ago" : ""))
    }
}

extension PanelModel {
    func usageFooter(now: Date) -> UsageFooter {
        UsageFooter(model: self, now: now)
    }

    /// Read each provider's limits now, at most once a minute, off the main thread. The core's snapshot carries
    /// the numbers back; a provider that can't be read keeps its last numbers. Each provider waits only on
    /// itself, so a Keychain prompt left open never holds up Codex.
    func refreshUsage() {
        for agent in ["claude", "codex"] where !usageChecking.contains(agent)
            && Date().timeIntervalSince(usageReadAt[agent] ?? .distantPast) >= 55 {
            usageChecking.insert(agent)
            DispatchQueue.global(qos: .userInitiated).async {
                let problem = agent == "claude" ? Self.readClaude() : Self.readCodex()
                DispatchQueue.main.async { [weak self] in
                    guard let self else { return }
                    usageReadAt[agent] = Date()
                    usageChecking.remove(agent)
                    usageProblems[agent] = problem
                }
            }
        }
    }

    /// nil when read; "" when Claude Code isn't signed in; otherwise the reason, for the row.
    private static func readClaude() -> String? {
        switch ClaudeUsage.read() {
        case .success(let windows):
            _ = try? CoreBridge.shared.call(["op": "setUsage", "agent": "claude", "windows": windows])
            return nil
        case .failure(.notSignedIn): return ""
        case .failure(let p): return p.text
        }
    }

    private static func readCodex() -> String? {
        do {
            _ = try CoreBridge.shared.call(["op": "codexUsage"])
            return nil
        } catch {
            return error.localizedDescription == "Codex isn't installed" ? "" : "Couldn't reach Codex"
        }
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
