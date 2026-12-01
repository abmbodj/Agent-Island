import SwiftUI
import QuartzCore

/// The one card that needs the user, above the session rows. Never stacked: "1 of 3" + ‹ ›.
struct CardArea: View {
    @ObservedObject var model: PanelModel

    var body: some View {
        if let r = model.receipt, model.current == nil {
            Receipt(text: r)
        }
        if let (session, item) = model.current {
            VStack(alignment: .leading, spacing: 0) {
                if let r = model.receipt { Receipt(text: r).padding(.bottom, Space.xs) }
                CardView(model: model, session: session, item: item, index: min(model.cardIndex, model.cards.count - 1), count: model.cards.count)
                    .id(item.id)
                    .transition(.opacity)
            }
            .padding(.bottom, Space.s)
            Hairline().padding(.horizontal, Space.gutter).padding(.bottom, Space.xs)
        }
    }
}

private struct Receipt: View {
    let text: String
    var body: some View {
        Label(text, systemImage: "checkmark")
            .font(TextStyle.labelMedium)
            .foregroundStyle(ink)
            .padding(.horizontal, Space.gutter)
            .padding(.vertical, Space.m)
            .accessibilityLabel(text)
    }
}

/// A response button. While its response is staged it becomes "Undo" with a depleting ring (D9).
private struct ResponseButton: View {
    @ObservedObject var model: PanelModel
    let id: String
    let item: Attention
    let title: String
    var shortcut: String? = nil
    var primary = false
    let action: () -> Void
    @State private var hover = false

    var body: some View {
        let staged = model.staged
        let mine = staged?.id == item.id && staged?.button == id
        Button {
            if mine { model.undo() } else { action() }
        } label: {
            HStack(spacing: Space.s) {
                if mine, let s = staged {
                    UndoRing(started: s.started)
                    Text("Undo")
                } else {
                    Text(title)
                    if let shortcut, model.summoned {
                        KeyHint(shortcut, onPrimary: primary)
                    }
                }
            }
            .actionSurface(primary ? .primary : .secondary, hover: hover, staged: mine)
        }
        .buttonStyle(IslandButtonStyle())
        .onHover { hover = $0 }
        .disabled(staged != nil && !mine)
        .opacity(staged != nil && !mine ? 0.35 : 1)
        .accessibilityLabel(mine ? "Undo" : title)
    }
}

/// Render-server countdown; no application timer or frame-by-frame SwiftUI invalidation.
struct UndoRing: NSViewRepresentable {
    let started: Date
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    final class RingView: NSView {
        let ring = CAShapeLayer()
        var started: Date?
        var reduced = false

        override init(frame: NSRect) {
            super.init(frame: frame)
            wantsLayer = true
            layer?.addSublayer(ring)
            ring.fillColor = nil
            ring.strokeColor = Theme.ink.cgColor
            ring.lineWidth = 1.6
            ring.lineCap = .round
        }
        required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }

        override func layout() {
            super.layout()
            CATransaction.begin()
            CATransaction.setDisableActions(true)
            ring.bounds = CGRect(origin: .zero, size: bounds.size)
            ring.position = CGPoint(x: bounds.midX, y: bounds.midY)
            ring.path = CountdownRingGeometry.path(in: ring.bounds, lineWidth: ring.lineWidth)
            CATransaction.commit()
        }

        func configure(started: Date, reduceMotion: Bool) {
            guard self.started != started || reduced != reduceMotion else { return }
            self.started = started
            reduced = reduceMotion
            let timing = CountdownTiming(started: started, duration: PanelModel.undoWindow, now: Date())
            CATransaction.begin()
            CATransaction.setDisableActions(true)
            ring.removeAnimation(forKey: "countdown")
            // Reduced Motion shows a static ring while Undo remains available.
            ring.strokeEnd = reduceMotion ? 1 : 0
            if !reduceMotion, timing.remaining > 0 {
                let animation = CABasicAnimation(keyPath: "strokeEnd")
                animation.fromValue = timing.fraction
                animation.toValue = 0
                animation.duration = timing.remaining
                animation.timingFunction = CAMediaTimingFunction(name: .linear)
                ring.add(animation, forKey: "countdown")
            }
            CATransaction.commit()
        }
    }

    func makeNSView(context: Context) -> RingView { RingView(frame: .zero) }
    func updateNSView(_ view: RingView, context: Context) { view.configure(started: started, reduceMotion: reduceMotion) }
    func sizeThatFits(_ proposal: ProposedViewSize, nsView: RingView, context: Context) -> CGSize? { CGSize(width: 11, height: 11) }
    static func dismantleNSView(_ view: RingView, coordinator: ()) { view.ring.removeAllAnimations() }
}

private struct CardView: View {
    @ObservedObject var model: PanelModel
    let session: SessionInfo
    let item: Attention
    let index: Int
    let count: Int
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @State private var showDiff = false
    @State private var showFull = false
    /// The command's height at the card's width with no line limit, and the height it is shown at.
    @State private var commandHeight: CGFloat = 0
    @State private var shownHeight: CGFloat = 0
    private var commandCut: Bool { commandHeight > shownHeight + 1 }

    var body: some View {
        VStack(alignment: .leading, spacing: Space.gutter) {
            header
            if item.kind == "plan" || item.tool == "ExitPlanMode" {
                Button("Read plan") { model.openSessionPlan(session) }.buttonStyle(.borderless)
                Text("Review the proposal, then continue in \(Fmt.agentName(session.agent)).").font(TextStyle.label).foregroundStyle(secondary)
            } else if !item.held {
                handoff
            } else if item.kind == "question" {
                question
            } else {
                approval
            }
        }
        .padding(.horizontal, Space.gutter)
        .padding(.top, Space.m)
        .staticDetailWhenReduced()
    }

    private var header: some View {
        let title = model.title(session)
        let project = model.sessionList.entries.first { $0.session == session.key }?.project
        return HStack(spacing: Space.s) {
            AgentBadge(agent: session.agent, state: .needsInput, size: 13)
                .frame(width: 15, height: 15)
                .accessibilityValue("Needs your input")
            Text(title)
                .font(TextStyle.labelStrong)
                .foregroundStyle(ink)
                .lineLimit(1)
            if let project, project.hint != nil || project.name != title {
                Text(project.hint ?? project.name)
                    .font(TextStyle.meta)
                    .foregroundStyle(secondary)
                    .lineLimit(1)
                    .truncationMode(.middle)
            }
            if let sub = item.subagent {
                Text("\(sub) subagent")
                    .font(TextStyle.label)
                    .foregroundStyle(secondary)
                    .lineLimit(1)
            }
            Spacer(minLength: Space.s)
            if count > 1 {
                Button { model.move(-1) } label: { Image(systemName: "chevron.left").frame(width: 18, height: 18).contentShape(Rectangle()) }
                    .buttonStyle(IslandButtonStyle(radius: Radius.chip)).foregroundStyle(secondary).accessibilityLabel("Previous request")
                Text("\(index + 1) of \(count)").font(TextStyle.meta.monospacedDigit()).foregroundStyle(secondary)
                Button { model.move(1) } label: { Image(systemName: "chevron.right").frame(width: 18, height: 18).contentShape(Rectangle()) }
                    .buttonStyle(IslandButtonStyle(radius: Radius.chip)).foregroundStyle(secondary).accessibilityLabel("Next request")
            }
        }
        .accessibilityElement(children: .combine)
    }

    // MARK: Approval

    /// Expanded, a command shows this many lines: enough for nearly every command, and still inside the panel.
    static let fullLines = 18

    private var approval: some View {
        VStack(alignment: .leading, spacing: Space.gutter) {
            Text(item.title).font(TextStyle.title).foregroundStyle(ink)
            if let note = item.note, !note.isEmpty {
                Text(note).font(TextStyle.label).foregroundStyle(secondary).lineLimit(4).fixedSize(horizontal: false, vertical: true)
            }
            if !item.detail.isEmpty {
                Text(item.detail)
                    .font(TextStyle.mono)
                    .foregroundStyle(ink)
                    .lineLimit(showFull ? Self.fullLines : 3)
                    .truncationMode(.tail)
                    .textSelection(.enabled)
                    .onGeometryChange(for: CGFloat.self) { $0.size.height } action: { shownHeight = $0 }
                    .background(alignment: .topLeading) {
                        Text(item.detail).font(TextStyle.mono).fixedSize(horizontal: false, vertical: true).hidden()
                            .onGeometryChange(for: CGFloat.self) { $0.size.height } action: { commandHeight = $0 }
                    }
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .padding(Space.m)
                    .background(RoundedRectangle(cornerRadius: Radius.control).fill(Color.white.opacity(Lift.inset)))
                    .onTapGesture { showFull.toggle() }
                    .accessibilityAction(named: showFull ? "Show less" : "Show full command") { showFull.toggle() }
                if showFull || commandCut {
                    Button(showFull ? "Show less" : "Show full command") { showFull.toggle() }
                        .buttonStyle(.plain)
                        .font(TextStyle.label)
                        .foregroundStyle(secondary)
                }
                // The panel never scrolls, so a very long command is cut; say so rather than hide it silently.
                if showFull && commandCut {
                    Text("Shortened here. The full command is in the agent's terminal.")
                        .font(TextStyle.meta).foregroundStyle(muted)
                }
            }
            if let d = item.diff {
                Button { withAnimation(Motion.detail(reduceMotion: reduceMotion)) { showDiff.toggle() } } label: {
                    HStack(spacing: Space.s) {
                        Text("+\(d.added)").fontWeight(.semibold)
                        Text("−\(d.removed)").foregroundStyle(secondary)
                        Text(showDiff ? "Hide changes" : "Show changes").foregroundStyle(secondary)
                        Image(systemName: showDiff ? "chevron.up" : "chevron.down").font(.system(size: 9, weight: .semibold)).foregroundStyle(secondary)
                    }
                    .font(TextStyle.label.monospacedDigit())
                    .foregroundStyle(ink)
                }
                .buttonStyle(.plain)
                .accessibilityLabel("\(d.added) lines added, \(d.removed) removed. \(showDiff ? "Hide" : "Show") changes")
                if showDiff { DiffLines(text: d.text) }
            }
            HStack(spacing: Space.m) {
                ResponseButton(model: model, id: "deny", item: item, title: "Deny", shortcut: "⌘N") { model.deny(item) }
                if item.releasable {
                    Button { model.onJump(session) } label: {
                        Text("Answer in \(Fmt.agentName(session.agent))").actionSurface(.quiet)
                    }
                    .buttonStyle(IslandButtonStyle())
                }
                if item.canAllowSession {
                    ResponseButton(model: model, id: "session", item: item, title: "Allow for session") { model.allowSession(item) }
                }
                Spacer()
                ResponseButton(model: model, id: "allow", item: item, title: "Allow", shortcut: "⌘Y", primary: true) { model.allow(item) }
            }
        }
    }

    // MARK: Question

    @ViewBuilder private var question: some View {
        if let q = model.question(of: item) {
            VStack(alignment: .leading, spacing: Space.m) {
                HStack(spacing: Space.s) {
                    if !q.header.isEmpty {
                        Text(q.header).font(TextStyle.metaStrong).foregroundStyle(secondary)
                    }
                    if item.questions.count > 1 {
                        Text("Question \(item.questions.firstIndex(of: q).map { $0 + 1 } ?? 1) of \(item.questions.count)")
                            .font(TextStyle.meta.monospacedDigit()).foregroundStyle(muted)
                    }
                }
                Text(q.question).font(TextStyle.title).foregroundStyle(ink).fixedSize(horizontal: false, vertical: true)
                VStack(spacing: Space.hair) {
                    ForEach(Array(q.options.enumerated()), id: \.offset) { i, o in
                        OptionRow(model: model, item: item, index: i, option: o, multi: q.multiSelect)
                    }
                }
                HStack(spacing: Space.m) {
                    if !q.allowsOther {
                        EmptyView()
                    } else if model.staged?.id == item.id && model.staged?.button == "other" {
                        // A typed answer waiting out its undo window: its button shows the ring and undoes it.
                        ResponseButton(model: model, id: "other", item: item, title: "Undo") {}
                    } else if model.summoned && q.secret {
                        SecureField("Type your answer", text: $model.freeText)
                            .fieldSurface()
                            .onSubmit { model.submitFreeText(item) }
                    } else if model.summoned {
                        TextField("Type another answer", text: $model.freeText)
                            .fieldSurface()
                            .onSubmit { model.submitFreeText(item) }
                    } else {
                        Button { model.onSummon() } label: {
                            Text("Type another answer…").actionSurface(.quiet)
                        }
                        .buttonStyle(IslandButtonStyle())
                    }
                    if q.multiSelect {
                        Spacer()
                        ResponseButton(model: model, id: "submit", item: item, title: "Submit", shortcut: "⌘↩", primary: true) { model.submitPicks(item) }
                            .disabled((model.picks[item.id] ?? []).isEmpty)
                    }
                }
            }
        }
    }

    // MARK: Handoff

    private var handoff: some View {
        VStack(alignment: .leading, spacing: Space.gutter) {
            Text(item.questions.first?.question ?? (item.kind == "question" ? "Asks a question in the session" : item.title))
                .font(TextStyle.title).foregroundStyle(ink)
                .fixedSize(horizontal: false, vertical: true)
            if let note = item.note, !note.isEmpty {
                Text(note).font(TextStyle.label).foregroundStyle(secondary).lineLimit(4).fixedSize(horizontal: false, vertical: true)
            }
            if !item.detail.isEmpty {
                Text(item.detail).font(TextStyle.mono).foregroundStyle(secondary).lineLimit(2)
            }
            Text("Answer it in \(Fmt.agentName(session.agent)).").font(TextStyle.label).foregroundStyle(secondary)
            HStack {
                PRButton(model: model, session: session, card: true)
                Spacer()
                Button { model.onJump(session) } label: {
                    Text(session.agent == "codex" && session.terminal.bundleId == "com.openai.codex" ? "Open in Codex" : "Open session")
                        .actionSurface(.primary)
                }
                .buttonStyle(IslandButtonStyle())
            }
        }
    }
}

private struct OptionRow: View {
    @ObservedObject var model: PanelModel
    let item: Attention
    let index: Int
    let option: QuestionOption
    let multi: Bool
    @State private var hover = false

    var body: some View {
        let staged = model.staged
        let mine = staged?.id == item.id && staged?.button == "option\(index)"
        let picked = model.picks[item.id]?.contains(option.label) ?? false
        Button {
            if mine { model.undo() } else { model.pick(item, option: index) }
        } label: {
            HStack(alignment: .firstTextBaseline, spacing: Space.gutter) {
                Group {
                    if mine, let s = staged { UndoRing(started: s.started) } else { Text(index < 9 ? "\(index + 1)" : "") }
                }
                .font(TextStyle.metaStrong.monospacedDigit())
                .foregroundStyle(secondary)
                .frame(width: 18, height: 18)
                .background(RoundedRectangle(cornerRadius: Radius.chip).fill(Color.white.opacity(Lift.block)))
                VStack(alignment: .leading, spacing: 1) {
                    Text(mine ? "\(option.label) · Undo" : option.label).font(TextStyle.bodyMedium).foregroundStyle(ink)
                    if !option.description.isEmpty && option.description != option.label {
                        Text(option.description).font(TextStyle.meta).foregroundStyle(secondary).fixedSize(horizontal: false, vertical: true)
                    }
                }
                Spacer(minLength: Space.s)
                if multi && picked { Image(systemName: "checkmark").font(.system(size: 11, weight: .bold)).foregroundStyle(ink) }
            }
            .padding(.horizontal, Space.s)
            .padding(.vertical, Space.s)
            .background(RoundedRectangle(cornerRadius: Radius.control).fill(Color.white.opacity(hover || picked || mine ? Lift.block : 0)))
            .contentShape(Rectangle())
        }
        .buttonStyle(IslandButtonStyle())
        .onHover { hover = $0 }
        .disabled(staged != nil && !mine)
        .opacity(staged != nil && !mine ? 0.35 : 1)
        .accessibilityLabel("Option \(index + 1): \(option.label)")
    }
}

/// Monospaced hunks; added lines bright, removed lines muted. (No red/green: color is reserved.)
private struct DiffLines: View {
    let text: String
    var body: some View {
        ScrollView([.vertical, .horizontal]) {
            VStack(alignment: .leading, spacing: 0) {
                ForEach(Array(text.split(separator: "\n", omittingEmptySubsequences: false).enumerated()), id: \.offset) { _, line in
                    Text(line.isEmpty ? " " : String(line))
                        .font(TextStyle.monoSmall)
                        .foregroundStyle(line.hasPrefix("+") ? ink : line.hasPrefix("-") ? muted : line.hasPrefix("@@") ? muted : secondary)
                        .strikethrough(line.hasPrefix("-"), color: muted.opacity(0.6))
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .padding(.horizontal, Space.m)
                        .background(line.hasPrefix("+") ? Color.white.opacity(Lift.inset) : .clear)
                }
            }
            .padding(.vertical, Space.s)
        }
        .frame(maxHeight: 180)
        .background(RoundedRectangle(cornerRadius: Radius.control).fill(Color.black.opacity(0.25)))
    }
}
