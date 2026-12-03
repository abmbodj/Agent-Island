import SwiftUI

// MARK: - Composer

/// The keys an open command tray can take from the composer before it types or sends.
enum ComposerKey { case up, down, tab, send }

/// Multi-line input: Return sends, Shift+Return inserts a newline. Clicking it asks the controller for
/// keyboard mode, because the island panel is never key on its own.
final class ComposerTextView: NSTextView {
    var onSend: () -> Void = {}
    /// Returns true when it handled the key.
    var onKey: (ComposerKey) -> Bool = { _ in false }
    var onFocus: () -> Void = {}
    var onPasteImages: ([ChatImage]) -> Void = { _ in }
    var placeholder = ""

    /// Pasting an image (a screenshot, or image files copied in Finder) attaches it instead of typing.
    override func paste(_ sender: Any?) {
        guard isEditable else { return }
        let images = ChatImage.from(.general)
        if images.isEmpty { super.paste(sender) } else { onPasteImages(images) }
    }

    // The island has no Edit menu, so ⌘V never reaches `paste:` unless the field takes it itself.
    override func performKeyEquivalent(with e: NSEvent) -> Bool {
        if window?.firstResponder === self, e.modifierFlags.intersection(.deviceIndependentFlagsMask) == .command, e.charactersIgnoringModifiers == "v" {
            paste(nil)
            return true
        }
        return super.performKeyEquivalent(with: e)
    }

    private static let keys: [UInt16: ComposerKey] = [126: .up, 125: .down, 48: .tab, 36: .send, 76: .send]

    override func keyDown(with e: NSEvent) {
        guard isEditable else { super.keyDown(with: e); return }
        let plain = e.modifierFlags.intersection([.shift, .command, .option, .control]).isEmpty && !hasMarkedText()
        if plain, let key = Self.keys[e.keyCode], onKey(key) { return }
        if (e.keyCode == 36 || e.keyCode == 76), !e.modifierFlags.contains(.shift), !hasMarkedText() {
            onSend()
            return
        }
        super.keyDown(with: e)
    }

    override func mouseDown(with e: NSEvent) {
        onFocus()
        window?.makeFirstResponder(self)
        super.mouseDown(with: e)
    }

    override func draw(_ dirtyRect: NSRect) {
        super.draw(dirtyRect)
        guard string.isEmpty else { return }
        let origin = NSPoint(x: textContainerInset.width + (textContainer?.lineFragmentPadding ?? 0), y: textContainerInset.height)
        (placeholder as NSString).draw(at: origin, withAttributes: [.font: font ?? .systemFont(ofSize: 13), .foregroundColor: Theme.muted])
    }
}

struct ComposerField: NSViewRepresentable {
    @Binding var text: String
    var isEditable: Bool
    var placeholder: String
    var focusTick: Int
    var onSend: () -> Void
    var onKey: (ComposerKey) -> Bool
    var onFocus: () -> Void
    var onPasteImages: ([ChatImage]) -> Void
    static let maxHeight: CGFloat = 120

    final class Coordinator: NSObject, NSTextViewDelegate {
        var parent: ComposerField
        var lastTick = 0
        init(_ p: ComposerField) { parent = p }
        func textDidChange(_ n: Notification) {
            guard let tv = n.object as? NSTextView else { return }
            parent.text = tv.string
            tv.needsDisplay = true
        }
    }

    func makeCoordinator() -> Coordinator { Coordinator(self) }

    func makeNSView(context: Context) -> NSScrollView {
        let scroll = NSScrollView()
        scroll.drawsBackground = false
        scroll.hasVerticalScroller = false
        scroll.borderType = .noBorder
        let tv = ComposerTextView(frame: .zero)
        tv.minSize = .zero
        tv.maxSize = NSSize(width: CGFloat.greatestFiniteMagnitude, height: CGFloat.greatestFiniteMagnitude)
        tv.isVerticallyResizable = true
        tv.isHorizontallyResizable = false
        tv.autoresizingMask = [.width]
        tv.textContainer?.widthTracksTextView = true
        tv.drawsBackground = false
        tv.isRichText = false
        tv.isEditable = isEditable
        tv.allowsUndo = true
        tv.font = .systemFont(ofSize: 13)
        tv.textColor = Theme.ink
        tv.insertionPointColor = Theme.ink
        tv.textContainerInset = NSSize(width: 0, height: 5)
        tv.setAccessibilityLabel("Message")
        tv.delegate = context.coordinator
        scroll.documentView = tv
        return scroll
    }

    func updateNSView(_ scroll: NSScrollView, context: Context) {
        guard let tv = scroll.documentView as? ComposerTextView else { return }
        context.coordinator.parent = self
        tv.isEditable = isEditable
        tv.onSend = onSend
        tv.onKey = onKey
        tv.onFocus = onFocus
        tv.onPasteImages = onPasteImages
        if tv.placeholder != placeholder { tv.placeholder = placeholder; tv.needsDisplay = true }
        if tv.string != text { tv.string = text; tv.needsDisplay = true }
        if focusTick != context.coordinator.lastTick {
            context.coordinator.lastTick = focusTick
            DispatchQueue.main.async { tv.window?.makeFirstResponder(tv) }
        }
    }

    func sizeThatFits(_ proposal: ProposedViewSize, nsView: NSScrollView, context: Context) -> CGSize? {
        guard let tv = nsView.documentView as? NSTextView, let lm = tv.layoutManager, let tc = tv.textContainer else { return nil }
        let w = proposal.width ?? 300
        tc.containerSize = NSSize(width: w, height: CGFloat.greatestFiniteMagnitude)
        lm.ensureLayout(for: tc)
        let h = lm.usedRect(for: tc).height + tv.textContainerInset.height * 2
        return CGSize(width: w, height: min(max(h, 28), Self.maxHeight))
    }
}

struct Composer: View {
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    enum Mode { case new, reply }
    @ObservedObject var model: PanelModel
    let mode: Mode
    @State private var focusTick = 0
    @State private var slashSelection = 0

    private var running: Bool { mode == .reply && model.chatStatus == "running" }
    private var blank: Bool { model.draft.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty && model.images.isEmpty }

    private func submit() {
        if mode == .new { model.startChat() } else { model.sendChat() }
    }

    private var controls: TurnControls {
        TurnControls(agent: chipAgent, options: model.options[chipAgent], settings: model.settings(reply: mode == .reply),
                     set: { model.setSettings($0, reply: mode == .reply) })
    }

    var body: some View {
        VStack(alignment: .leading, spacing: Space.s) {
            if let e = model.composeError ?? (mode == .reply ? model.chatSteerError : nil) {
                Label(e, systemImage: "exclamationmark.triangle")
                    .font(TextStyle.meta)
                    .foregroundStyle(secondary)
                    .padding(.horizontal, Space.l)
                    .accessibilityLabel("Error: \(e)")
            }
            VStack(spacing: 0) {
                if mode == .new { context }
                if mode == .reply && !model.queuedMessages.isEmpty { messageQueue }
                card
            }
        }
        .onAppear {
            model.loadOptions(refresh: true)
            if model.summoned { focusTick += 1 }
        }
        .onDisappear { model.picker = nil }
        .onChange(of: chipAgent) { model.picker = nil }
        .task(id: slashFolder) {
            guard slashFolder != nil else { return }
            model.loadSlashCommands(agent: chipAgent, cwd: cwd)
        }
        .onChange(of: model.slashQuery != nil) { _, typing in if typing { model.picker = nil } } // typing `/` takes the tray slot
        .onChange(of: model.slashQuery) { slashSelection = 0 }
        .onChange(of: model.slashCommands) { slashSelection = 0 }
    }

    private var cwd: String { mode == .new ? model.composerDir : (model.chat?.cwd ?? model.composerDir) }
    /// Changes when the command tray opens, its agent or folder changes, or a turn starts or ends (Claude
    /// reports its commands as a turn starts), to fetch the list again.
    private var slashFolder: String? { model.slashQuery == nil ? nil : chipAgent + "\n" + cwd + "\n" + model.chatStatus }
    /// The commands the tray shows: an exact name first, so Return sends it, then names that start with the typed text.
    private var slashRows: [String] {
        guard chipAgent == "claude", let q = model.slashQuery?.lowercased() else { return [] }
        let hits = model.slashCommands.filter { q.isEmpty || $0.lowercased().contains(q) }
        let rank = { (name: String) in name.lowercased() == q ? 0 : name.lowercased().hasPrefix(q) ? 1 : 2 }
        return hits.enumerated().sorted { (rank($0.element), $0.offset) < (rank($1.element), $1.offset) }.map(\.element)
    }

    /// Up and Down move through the shown commands; Tab or Return completes the selected one,
    /// and Return sends once the draft already is that command.
    private func slashKey(_ key: ComposerKey) -> Bool {
        let shown = slashRows.prefix(CommandTray.shown)
        guard model.slashTrayOpen, !shown.isEmpty else { return false }
        let selected = shown[min(slashSelection, shown.count - 1)]
        switch key {
        case .up: slashSelection = max(slashSelection - 1, 0)
        case .down: slashSelection = min(slashSelection + 1, shown.count - 1)
        case .tab, .send:
            if key == .send && model.draft == "/" + selected { return false }
            model.draft = "/\(selected) "
        }
        return true
    }

    /// The message card: an open picker's tray, attachments, the field, then the toolbar, all on one surface.
    private var card: some View {
        let controls = controls
        return VStack(alignment: .leading, spacing: 0) {
            if let p = model.picker {
                PickerTray(model: model, picker: p, controls: controls)
                    .transition(reduceMotion ? .opacity : .opacity.combined(with: .offset(y: 6)))
                Hairline().padding(.horizontal, Space.l)
            } else if model.slashTrayOpen {
                CommandTray(model: model, agent: chipAgent, matches: slashRows, selection: slashSelection,
                            canHandoff: mode == .reply && model.chat?.sessionId != nil && model.historySession == nil && !model.disconnected,
                            hover: { slashSelection = $0 }, choose: { model.draft = "/\($0) "; focusTick += 1 })
                    .disabled(model.checkingAccess)
                    .transition(reduceMotion ? .opacity : .opacity.combined(with: .offset(y: 6)))
                Hairline().padding(.horizontal, Space.l)
            }
            if !model.images.isEmpty { attachments.padding(.top, Space.m).padding(.horizontal, Space.s) }
            ComposerField(
                text: $model.draft,
                isEditable: !model.checkingAccess,
                placeholder: mode == .new ? "Describe a task for \(Fmt.agentName(chipAgent))…" : (running ? "Queue a follow-up…" : "Reply…"),
                focusTick: focusTick,
                onSend: { model.picker = nil; submit() },
                onKey: slashKey,
                onFocus: {
                    if mode == .new { model.composing = true } // typing here: don't let the screen change underneath
                    model.onSummon()
                },
                onPasteImages: { model.attach($0) }
            )
            .frame(maxWidth: .infinity)
            .padding(.horizontal, Space.gutter)
            .padding(.top, Space.xs)
            toolbar(controls)
        }
        .background(RoundedRectangle(cornerRadius: Radius.field).fill(Color(white: Lift.block)))
        .animation(Motion.detail(reduceMotion: reduceMotion), value: model.picker)
        .animation(Motion.detail(reduceMotion: reduceMotion), value: model.slashTrayOpen)
        .staticDetailWhenReduced()
        .dropDestination(for: URL.self) { urls, _ in model.attachFiles(urls); return !urls.isEmpty }
    }

    private func toggle(_ p: ComposerPicker) {
        if model.picker != p { model.loadOptions(refresh: true) } // opening checks for a newer CLI or list
        model.picker = model.picker == p ? nil : p
    }

    private var messageQueue: some View {
        VStack(alignment: .leading, spacing: Space.xs) {
            Text(running && !model.chatQueuePaused ? "Queued messages" : "Queued messages paused")
                .font(TextStyle.meta)
                .foregroundStyle(secondary)
            ForEach(model.queuedMessages) { message in
                HStack(spacing: Space.s) {
                    if !message.preview.isEmpty {
                        Text(message.preview).lineLimit(1)
                    }
                    if message.imageCount > 0 {
                        Label("\(message.imageCount)", systemImage: "photo")
                            .accessibilityLabel("\(message.imageCount) attached images")
                    }
                    Spacer(minLength: 0)
                    Button(message.sending ? "Sending…" : "Send Now") { model.sendQueuedMessage(message) }
                        .buttonStyle(IslandButtonStyle(radius: Radius.control))
                        .fixedSize()
                        .disabled(message.sending || (running && !model.canSteerChat) || model.disconnected)
                        .help(running ? "Send to the agent without stopping its current work. Uses the active turn’s settings." : "Send this queued message")
                    Button { model.removeQueuedMessage(message) } label: {
                        Image(systemName: "xmark").padding(5)
                    }
                    .buttonStyle(IslandButtonStyle(radius: Radius.control))
                    .disabled(message.sending || model.disconnected)
                    .accessibilityLabel("Remove queued message")
                    .help("Remove queued message")
                }
                .font(TextStyle.meta)
                .foregroundStyle(ink)
            }
        }
        .padding(.horizontal, Space.gutter)
        .padding(.bottom, Space.s)
    }

    private func toolbar(_ c: TurnControls) -> some View {
        HStack(spacing: Space.xs) {
            Button { model.chooseImages() } label: {
                Image(systemName: "plus")
                    .font(.system(size: 12, weight: .medium))
                    .foregroundStyle(secondary)
                    .frame(width: 24, height: 24)
                    .contentShape(Rectangle())
            }
            .buttonStyle(IslandButtonStyle(radius: Radius.control))
            .accessibilityLabel("Attach images")
            .help("Attach images, or paste or drop them")
            Button { toggle(.mode) } label: {
                PickerChip(icon: c.mode.icon, text: c.mode.name, open: model.picker == .mode)
            }
            .buttonStyle(IslandButtonStyle(radius: Radius.control))
            .fixedSize()
            .help(c.mode.detail)
            .accessibilityLabel("Mode: \(c.mode.name)")
            .accessibilityHint("Shows the modes \(Fmt.agentName(c.agent)) offers")
            Spacer(minLength: Space.s)
            Button { toggle(.model) } label: {
                PickerChip(icon: c.settings.isUltracode ? "sparkles" : (c.settings.fast ? "bolt.fill" : nil),
                           text: c.modelName, detail: c.effortName, open: model.picker == .model, ultracode: c.settings.isUltracode)
            }
            .buttonStyle(IslandButtonStyle(radius: Radius.control))
            .help("Model and effort")
            .accessibilityLabel("Model: \(c.modelName)" + (c.effortName.map { ", effort \($0)" } ?? "")
                + (c.settings.fast ? ", fast mode" : "") + (c.settings.isUltracode ? ", Ultracode" : ""))
            if running {
                Button { model.stopChat() } label: {
                    Image(systemName: "stop.fill")
                        .font(.system(size: 11, weight: .bold))
                        .foregroundStyle(ink)
                        .frame(width: 24, height: 24)
                        .contentShape(Circle())
                }
                .buttonStyle(IslandButtonStyle(radius: Radius.control))
                .accessibilityLabel("Stop")
                .help("Stop this turn")
            }
            Button {
                model.picker = nil
                submit()
            } label: {
                Image(systemName: running ? "text.badge.plus" : "arrow.up")
                    .contentTransition(.symbolEffect(.replace))
                    .font(.system(size: 11, weight: .bold))
                    .foregroundStyle(blank ? muted : Color.black)
                    .frame(width: 24, height: 24)
                    .background(Circle().fill(blank ? Color.white.opacity(Lift.raised) : ink))
                    .contentShape(Circle())
            }
            .buttonStyle(.plain)
            .disabled(blank || model.checkingAccess)
            .animation(Motion.feedback(reduceMotion: reduceMotion), value: running)
            .animation(Motion.feedback(reduceMotion: reduceMotion), value: blank)
            .accessibilityLabel(running ? "Queue message" : (mode == .new ? "Start session" : "Send message"))
            .help(running ? "Queue for the next turn (Return)" : "Send (Return)")
        }
        .padding(.horizontal, Space.s)
        .padding(.bottom, Space.s)
    }

    /// Who runs the task and where: a quieter tab tucked behind the card's top edge.
    private var context: some View {
        HStack(spacing: Space.s) {
            ViewThatFits(in: .horizontal) {
                agentToggle(.both)
                agentToggle(.selected)
                agentToggle(.none)
            }
            .layoutPriority(1)
            Spacer(minLength: 0)
            Button { model.chooseComposerDir() } label: {
                PickerChip(icon: "folder", text: model.composerDirName, chevron: false)
            }
            .buttonStyle(IslandButtonStyle(radius: Radius.control))
            .fixedSize()
            .help(model.composerDir)
            .accessibilityLabel("Working folder: \(model.composerDirName)")
            .accessibilityHint("Choose another folder")
        }
        .padding(.horizontal, Space.xs)
        .padding(.top, Space.hair)
        .padding(.bottom, Space.hair + Radius.field)
        .background(UnevenRoundedRectangle(topLeadingRadius: Radius.card, topTrailingRadius: Radius.card).fill(Color(white: Lift.inset)))
        .padding(.horizontal, Space.l)
        .padding(.bottom, -Radius.field)
    }

    private var attachments: some View {
        ScrollView(.horizontal, showsIndicators: false) {
            HStack(spacing: 6) {
                ForEach(model.images) { img in
                    Image(nsImage: img.thumb)
                        .resizable()
                        .scaledToFill()
                        .frame(width: 44, height: 44)
                        .clipShape(RoundedRectangle(cornerRadius: Radius.control))
                        .overlay(alignment: .topTrailing) {
                            Button { model.images.removeAll { $0.id == img.id } } label: {
                                Image(systemName: "xmark.circle.fill")
                                    .font(.system(size: 14))
                                    .foregroundStyle(ink, Color(white: 0.2))
                            }
                            .buttonStyle(.plain)
                            .offset(x: 5, y: -5)
                            .accessibilityLabel("Remove image")
                        }
                        .padding(.top, 5).padding(.trailing, 5)
                        .accessibilityLabel("Attached image")
                }
            }
            .padding(.horizontal, 4)
        }
    }

    private var chipAgent: String { mode == .new ? model.composerAgent : (model.chat?.agent ?? model.composerAgent) }

    /// Which agent names the toggle shows; it gives up its labels before the folder name does.
    private enum ToggleLabels { case both, selected, none }

    private func agentToggle(_ labels: ToggleLabels) -> some View {
        HStack(spacing: 2) {
            ForEach(["claude", "codex"], id: \.self) { a in
                let on = model.composerAgent == a
                Button { model.composerAgent = a } label: {
                    HStack(spacing: 5) {
                        AgentMark(agent: a, size: 11)
                        if labels == .both || (labels == .selected && on) {
                            Text(a == "codex" ? "Codex" : "Claude").font(TextStyle.labelMedium)
                        }
                    }
                    .foregroundStyle(on ? ink : secondary)
                    .padding(.horizontal, 8)
                    .frame(height: 22)
                    .background(Capsule().fill(Color.white.opacity(on ? Lift.selected : 0)))
                    .contentShape(Capsule())
                }
                .buttonStyle(.plain)
                .help(Fmt.agentName(a))
                .accessibilityLabel(Fmt.agentName(a))
                .accessibilityAddTraits(on ? .isSelected : [])
            }
        }
    }
}

// MARK: - Conversation

private struct BottomKey: PreferenceKey {
    static var defaultValue: CGFloat = .infinity
    static func reduce(value: inout CGFloat, nextValue: () -> CGFloat) { value = nextValue() }
}

struct ChatView: View {
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @ObservedObject var model: PanelModel
    @State private var follow = true
    @State private var viewport: CGFloat = 0
    @State private var wheel: Any?
    /// Open disclosures by entry index, held here (not in rows the lazy stack recycles) so they survive streaming.
    @State private var expanded = Set<Int>()

    private var statusText: String {
        if model.disconnected { return "Disconnected" }
        if model.loadingChat { return "Loading" }
        if model.working { return "Working" }
        switch model.chatStatus {
        case "running": return "Working"
        case "failed": return "Failed"
        default: return "Idle"
        }
    }

    var body: some View {
        VStack(spacing: 0) {
            header
            CardArea(model: model)
            messages
            handoffFooter
                .padding(.horizontal, 6)
                .padding(.top, 4)
            LiveUsageFooter(model: model).padding(.top, 10)
        }
        .frame(height: PanelModel.chatHeight)
    }

    @ViewBuilder private var header: some View {
        if let c = model.chat, model.confirmingDelete == c.id {
            DeleteConfirm(chat: c, model: model).padding(.bottom, 4).transition(.opacity)
        } else {
            headerBar.transition(.opacity)
        }
    }

    private var headerBar: some View {
        HStack(spacing: 8) {
            BackButton { model.goBack() }
            Spacer(minLength: 0)
            if let c = model.chat {
                AgentMark(agent: c.agent, size: 12).accessibilityHidden(true)
                Text(model.title(c)).font(.system(size: 12, weight: .semibold)).foregroundStyle(ink).lineLimit(1).truncationMode(.tail)
            }
            Spacer(minLength: 0)
            Text(statusText).font(.system(size: 11)).foregroundStyle(secondary)
                .accessibilityLabel("Status: \(statusText)")
            if let s = model.historySession {
                Button { model.onJump(s) } label: {
                    Image(systemName: "arrow.up.forward.app").font(.system(size: 12)).foregroundStyle(secondary).frame(width: 28, height: 26).contentShape(Rectangle())
                }
                .buttonStyle(IslandButtonStyle(radius: Radius.chip))
                .accessibilityLabel("Jump to session")
                .help(s.isDesktop ? "Open this session in its app" : "Show this session's terminal")
            } else if let c = model.chat {
                Menu {
                    ForEach(HandoffDestination.choices(agent: c.agent)) { destination in
                        Button(destination.appURL == nil ? "\(destination.name) (not installed)" : destination.name) {
                            model.requestHandoff(destination)
                        }
                        .disabled(destination.appURL == nil)
                    }
                } label: {
                    Image(systemName: "arrow.up.forward.app").font(.system(size: 12)).foregroundStyle(secondary)
                        .frame(width: 28, height: 26)
                }
                .menuStyle(.borderlessButton)
                .fixedSize()
                .disabled(c.handoff != nil || model.disconnected || model.loadingChat)
                .accessibilityLabel("Open in…")
                .help("Continue this conversation in another app")
                Button { model.confirmingDelete = c.id } label: {
                    Image(systemName: "trash").font(.system(size: 12)).foregroundStyle(secondary).frame(width: 28, height: 26).contentShape(Rectangle())
                }
                .buttonStyle(IslandButtonStyle(radius: Radius.chip))
                .disabled(model.loadingChat)
                .accessibilityLabel("Delete chat")
                .help("Delete this chat")
            }
        }
        .padding(.horizontal, 2)
        .padding(.bottom, 4)
    }

    @ViewBuilder private var handoffFooter: some View {
        VStack(alignment: .leading, spacing: 6) {
            EditSummary(entries: model.entries)
            // Picking an app can fail before anything launches (for instance while another attempt is
            // still opening); the composer isn't on screen here to show it.
            if let error = model.composeError {
                Label(error, systemImage: "exclamationmark.triangle")
                    .font(.system(size: 11)).foregroundStyle(secondary)
                    .textSelection(.enabled)
                    .accessibilityLabel("Error: \(error)")
            }
            if let error = model.chat?.handoffError {
                Label(error, systemImage: "exclamationmark.triangle")
                    .font(.system(size: 11)).foregroundStyle(secondary)
                    .textSelection(.enabled)
                    .accessibilityLabel("Could not open session: \(error)")
            }
            if let h = model.chat?.handoff, let destination = h.destination {
                HStack(spacing: 8) {
                    if h.status == "opened" {
                        VStack(alignment: .leading, spacing: 3) {
                            Text("Continued in \(destination.name)").font(.system(size: 12, weight: .medium))
                            Text("History through handoff · replies continue in the other app")
                                .font(.system(size: 10)).foregroundStyle(secondary)
                        }
                        Spacer(minLength: 0)
                        Button("Continue in \(destination.name)") { model.requestHandoff(destination) }
                            .buttonStyle(.borderless)
                    } else {
                        ProgressView().controlSize(.mini)
                        Text(h.status == "queued" ? "Opening \(destination.name) when finished…" : "Opening \(destination.name)…")
                            .font(.system(size: 12))
                        Spacer(minLength: 0)
                        if h.status == "queued" {
                            Button("Cancel") { model.cancelHandoff() }.buttonStyle(.borderless)
                                .accessibilityLabel("Cancel handoff")
                        }
                    }
                }
                .foregroundStyle(ink)
                .padding(10)
                .background(RoundedRectangle(cornerRadius: Radius.card).fill(Color.white.opacity(Lift.block)))
            } else if model.loadingChat {
                EmptyView()
            } else if model.canReply {
                // Centered on the message column, so the reply lines up with what it answers.
                Composer(model: model, mode: .reply)
                    .frame(maxWidth: 560)
                    .frame(maxWidth: .infinity)
            } else if let s = model.historySession {
                HStack(spacing: 8) {
                    // A jump that couldn't reach the exact tab says why here; the session list isn't on screen.
                    Text(model.hint[s.id] ?? (s.isDesktop ? "Reply in the desktop app" : "Open in terminal to reply"))
                        .font(.system(size: 12)).foregroundStyle(secondary)
                    Spacer(minLength: 0)
                    Button("Jump") { model.onJump(s) }.buttonStyle(.borderless)
                }
                .foregroundStyle(ink)
                .padding(10)
                .background(RoundedRectangle(cornerRadius: Radius.card).fill(Color.white.opacity(Lift.block)))
            }
        }
    }

    private var messages: some View {
        ScrollViewReader { proxy in
            ScrollView {
                LazyVStack(alignment: .leading, spacing: 14) {
                    if model.loadingChat && !model.disconnected {
                        ProgressView("Loading conversation…")
                            .controlSize(.small)
                            .frame(maxWidth: .infinity)
                            .padding(.top, 60)
                    } else if model.entries.isEmpty && !model.disconnected {
                        empty
                    }
                    if model.hiddenEntries > 0 && !model.loadingChat {
                        Button { model.shownEntries += PanelModel.entryPage } label: {
                            Text("Show earlier messages (\(model.hiddenEntries) more)")
                                .actionSurface(.quiet)
                        }
                        .buttonStyle(IslandButtonStyle())
                        .frame(maxWidth: .infinity)
                    }
                    ForEach(ChatLine.fold(model.planVisibleEntries), id: \.id) { row in
                        switch row {
                        case .commands(let run):
                            CommandGroupRow(entries: run, expanded: $expanded).transition(.rise(reduceMotion: reduceMotion))
                        case .single(let e):
                            if e.kind == "plan", let plan = model.plans.first(where: { $0.entryIndex == e.index }) {
                                InlinePlan(model: model, plan: plan)
                            } else if e.kind == "tool", let task = e.task {
                                SubagentCard(entry: e, task: task, needsApproval: needsApproval, expanded: $expanded).transition(.rise(reduceMotion: reduceMotion))
                            } else {
                                EntryView(entry: e, needsApproval: needsApproval, expanded: $expanded, signIn: e.status == "signedOut" && e.index == model.entries.last?.index && model.chatStatus != "running" ? model.signIn : nil).transition(.rise(reduceMotion: reduceMotion))
                            }
                        }
                    }
                    if let approval = model.chatApproval {
                        ChatPermissionCard(model: model, approval: approval)
                    }
                    if let q = model.chatQuestion {
                        QuestionCard(model: model, questions: q).transition(.rise(reduceMotion: reduceMotion))
                    } else if model.working && !model.loadingChat && !model.disconnected {
                        HStack(spacing: 6) {
                            ProgressView().controlSize(.mini)
                            Text("Working").font(.system(size: 12)).foregroundStyle(secondary)
                        }
                        .accessibilityElement(children: .combine)
                    }
                    banner.transition(.rise(reduceMotion: reduceMotion))
                    Color.clear.frame(height: 1).id("bottom")
                        .background(GeometryReader { g in Color.clear.preference(key: BottomKey.self, value: g.frame(in: .named("chat")).minY) })
                }
                .frame(maxWidth: 560, alignment: .leading)
                .frame(maxWidth: .infinity)
                .padding(.horizontal, 12)
                .padding(.vertical, 12)
                // Only appends animate; text growing inside the last message is not a count change.
                .animation(Motion.detail(reduceMotion: reduceMotion), value: model.entries.count)
                .animation(Motion.detail(reduceMotion: reduceMotion), value: model.chatStatus)
                .staticDetailWhenReduced()
            }
            .coordinateSpace(name: "chat")
            .onGeometryChange(for: CGFloat.self) { $0.size.height } action: { viewport = $0 }
            .onPreferenceChange(BottomKey.self) { y in if y <= viewport + 40 { follow = true } }
            .onChange(of: model.entries) { scrollToEnd(proxy) }
            .onChange(of: model.chatStatus) { scrollToEnd(proxy) }
            .onChange(of: model.chat?.id) { expanded.removeAll() }
            .onChange(of: reduceMotion) { _, reduced in
                // Retarget an in-flight Latest scroll immediately when motion is disabled.
                if reduced { scrollToEnd(proxy) }
            }
            .onAppear {
                scrollToEnd(proxy)
                // Scrolling up means "let me read": stop following until the bottom is reached again.
                wheel = NSEvent.addLocalMonitorForEvents(matching: .scrollWheel) { e in
                    if e.scrollingDeltaY > 0 { follow = false }
                    return e
                }
            }
            .onDisappear { if let w = wheel { NSEvent.removeMonitor(w); wheel = nil } }
            .overlay(alignment: .bottom) {
                if !follow {
                    Button {
                        follow = true
                        scrollToEnd(proxy, animated: true)
                    } label: {
                        Label("Latest", systemImage: "arrow.down")
                            .font(.system(size: 11, weight: .medium))
                            .foregroundStyle(ink)
                            .padding(.horizontal, 10)
                            .frame(height: 24)
                            .background(Capsule().fill(Color(white: 0.2)))
                    }
                    .buttonStyle(.plain)
                    .padding(.bottom, 8)
                    .transition(reduceMotion ? .opacity : .opacity.combined(with: .scale(scale: 0.94)))
                    .accessibilityLabel("Scroll to latest message")
                }
            }
            .animation(Motion.feedback(reduceMotion: reduceMotion), value: follow)
            .onChange(of: follow) { _, following in model.followingLatest = following }
            .animation(nil, value: reduceMotion)
        }
    }

    private func scrollToEnd(_ proxy: ScrollViewProxy, animated: Bool = false) {
        guard follow else { return }
        // Stream updates follow immediately. Only an explicit Latest click animates the viewport.
        if animated && !reduceMotion {
            withAnimation(Motion.detail(reduceMotion: false)) { proxy.scrollTo("bottom", anchor: .bottom) }
        } else {
            var transaction = Transaction(animation: nil)
            transaction.disablesAnimations = true
            withTransaction(transaction) { proxy.scrollTo("bottom", anchor: .bottom) }
        }
    }

    /// A running tool is waiting on you when this chat's session has a held request.
    private var needsApproval: Bool {
        guard let sid = model.chat?.sessionId else { return false }
        return model.snapshot.sessions.contains { $0.id == sid && $0.pending.contains { $0.held } }
    }

    private var empty: some View {
        VStack(spacing: 4) {
            Text("No messages yet").font(.system(size: 13, weight: .semibold)).foregroundStyle(ink)
            Text(model.chat?.session == nil ? "Your first message is on its way." : "This session hasn't said anything yet.").font(.system(size: 11)).foregroundStyle(secondary)
        }
        .frame(maxWidth: .infinity)
        .padding(.top, 60)
        .accessibilityElement(children: .combine)
    }

    @ViewBuilder private var banner: some View {
        if model.disconnected {
            Banner(title: "Lost connection to this session", detail: "It may have ended when Agent Island restarted. Your earlier messages stay above.") {
                BannerButton(title: "Back to sessions") { model.goBack() }
            }
        } else if model.chatStatus == "failed" && model.chat?.handoff == nil {
            Banner(title: "This session stopped unexpectedly", detail: "Your last message may not have been received.") {
                BannerButton(title: "Try again") { model.retryChat() }
            }
        }
    }
}

/// The agent's AskUserQuestion: pick an option per question. One single-choice question answers on tap;
/// anything more asks for Submit. Skip declines, and the agent carries on without an answer.
private struct QuestionCard: View {
    @ObservedObject var model: PanelModel
    let questions: ChatQuestionSet

    private var immediate: Bool { questions.questions.count == 1 && questions.questions[0].multiSelect != true }
    private var ready: Bool { questions.questions.allSatisfy { !(model.questionPicks[$0.question] ?? []).isEmpty } }

    private func pick(_ q: ChatQuestionSet.Item, _ label: String) {
        if immediate { model.answerChat([q.question: label]); return }
        var s = model.questionPicks[q.question] ?? []
        if q.multiSelect == true {
            if !s.insert(label).inserted { s.remove(label) }
        } else {
            s = [label]
        }
        model.questionPicks[q.question] = s
    }

    private func submit() {
        // Keep the options' order, as a multi-select answer reads best in the order it was offered.
        model.answerChat(questions.questions.reduce(into: [:]) { out, q in
            out[q.question] = q.options.map(\.label).filter { (model.questionPicks[q.question] ?? []).contains($0) }.joined(separator: ", ")
        })
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            ForEach(Array(questions.questions.enumerated()), id: \.offset) { _, q in
                VStack(alignment: .leading, spacing: 6) {
                    if let h = q.header, !h.isEmpty {
                        Text(h.uppercased()).font(.system(size: 10, weight: .semibold)).foregroundStyle(muted)
                    }
                    Text(q.question).font(.system(size: 13, weight: .semibold)).foregroundStyle(ink).fixedSize(horizontal: false, vertical: true)
                    ForEach(q.options, id: \.label) { o in
                        let on = (model.questionPicks[q.question] ?? []).contains(o.label)
                        Button { pick(q, o.label) } label: {
                            HStack(alignment: .top, spacing: 8) {
                                if !immediate {
                                    Image(systemName: q.multiSelect == true ? (on ? "checkmark.square.fill" : "square") : (on ? "largecircle.fill.circle" : "circle"))
                                        .font(.system(size: 12)).foregroundStyle(on ? ink : muted)
                                }
                                VStack(alignment: .leading, spacing: 1) {
                                    Text(o.label).font(.system(size: 12, weight: .medium)).foregroundStyle(ink)
                                    if let d = o.description, !d.isEmpty {
                                        Text(d).font(.system(size: 11)).foregroundStyle(secondary).fixedSize(horizontal: false, vertical: true)
                                    }
                                }
                                Spacer(minLength: 0)
                            }
                            .padding(.horizontal, 10).padding(.vertical, 7)
                            .frame(maxWidth: .infinity, alignment: .leading)
                            .background(RoundedRectangle(cornerRadius: Radius.control).fill(Color.white.opacity(on ? Lift.selected : Lift.block)))
                            .contentShape(RoundedRectangle(cornerRadius: Radius.control))
                        }
                        .buttonStyle(.plain)
                        .accessibilityAddTraits(on ? .isSelected : [])
                    }
                }
            }
            HStack(spacing: 8) {
                if !immediate {
                    Button("Submit", action: submit)
                        .buttonStyle(.plain)
                        .font(.system(size: 12, weight: .medium))
                        .foregroundStyle(ready ? Color.black : muted)
                        .padding(.horizontal, 12).frame(height: 24)
                        .background(Capsule().fill(ready ? ink : Color.white.opacity(Lift.raised)))
                        .disabled(!ready)
                }
                Button("Skip") { model.answerChat(nil) }
                    .buttonStyle(.plain)
                    .font(.system(size: 12)).foregroundStyle(secondary)
            }
        }
        .padding(12)
        .background(RoundedRectangle(cornerRadius: Radius.card).fill(Color.white.opacity(Lift.inset)))
        .overlay(RoundedRectangle(cornerRadius: Radius.card).strokeBorder(Color.white.opacity(Lift.block)))
        .accessibilityElement(children: .contain)
    }
}

struct BannerButton: View {
    let title: String
    let action: () -> Void

    var body: some View {
        Button(action: action) {
            Text(title).font(.system(size: 12, weight: .medium)).foregroundStyle(ink)
                .padding(.horizontal, 10)
                .frame(height: 26)
                .background(RoundedRectangle(cornerRadius: Radius.chip).fill(Color.white.opacity(Lift.raised)))
                .contentShape(Rectangle())
        }
        .buttonStyle(IslandButtonStyle(radius: Radius.chip))
    }
}

struct Banner<Action: View>: View {
    let title: String
    let detail: String
    @ViewBuilder var action: Action

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            HStack(spacing: 6) {
                Image(systemName: "exclamationmark.triangle").font(.system(size: 11)).foregroundStyle(secondary)
                Text(title).font(.system(size: 12, weight: .semibold)).foregroundStyle(ink)
            }
            Text(detail).font(.system(size: 12)).foregroundStyle(secondary).fixedSize(horizontal: false, vertical: true)
            action
        }
        .padding(10)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(RoundedRectangle(cornerRadius: Radius.row).fill(Color.white.opacity(Lift.inset)))
        .accessibilityElement(children: .contain)
    }
}

/// Offers Full Disk Access so agents stop raising a macOS prompt per protected folder.
struct DiskAccessBanner: View {
    @ObservedObject var model: PanelModel

    /// Only where chats run (the new-chat screen, or a list that has some), and never over a waiting card.
    private var shown: Bool {
        model.needsDiskAccess && model.current == nil && (model.screen == .compose || !model.chats.isEmpty)
    }

    var body: some View {
        if shown {
            Banner(title: "Stop the folder prompts", detail: "Agents you run here ask macOS for each folder they open. Add Agent Island under Full Disk Access (with + if it isn't listed) to allow them all at once.") {
                HStack(spacing: 6) {
                    BannerButton(title: "Open Settings") { model.openDiskAccessSettings() }
                    BannerButton(title: "Not now") { model.dismissDiskAccess() }
                }
            }
            .padding(.bottom, 6)
        }
    }
}

// MARK: - Messages

private struct EntryView: View {
    let entry: ChatEntry
    let needsApproval: Bool
    @Binding var expanded: Set<Int>
    var signIn: (() -> Void)?

    var body: some View {
        switch entry.kind {
        case "user":
            HStack {
                Spacer(minLength: 56)
                VStack(alignment: .trailing, spacing: 3) {
                    if entry.images > 0 {
                        Label(entry.images == 1 ? "1 image" : "\(entry.images) images", systemImage: "photo")
                            .font(.system(size: 11)).foregroundStyle(secondary)
                            .padding(.horizontal, 12).padding(.vertical, 6)
                            .background(RoundedRectangle(cornerRadius: Radius.card).fill(Color.white.opacity(Lift.block)))
                    }
                    if !entry.text.isEmpty {
                        Text(entry.text)
                            .font(.system(size: 13))
                            .foregroundStyle(ink)
                            .textSelection(.enabled)
                            .padding(.horizontal, 12)
                            .padding(.vertical, 8)
                            .background(RoundedRectangle(cornerRadius: Radius.card).fill(Color.white.opacity(Lift.block)))
                    }
                    if !entry.caption.isEmpty {
                        Text(entry.caption).font(.system(size: 10)).foregroundStyle(muted).padding(.trailing, 4)
                    }
                }
            }
            .accessibilityElement(children: .combine)
            .accessibilityLabel(entry.caption.isEmpty ? "You: \(entry.text)" : "You: \(entry.text). \(entry.caption)")
        case "assistant":
            AssistantText(text: entry.text)
        case "tool":
            ToolRow(entry: entry, needsApproval: needsApproval, expanded: $expanded)
        case "error":
            HStack(alignment: .top, spacing: 6) {
                Image(systemName: "exclamationmark.triangle").font(.system(size: 11)).foregroundStyle(secondary)
                Text(entry.text).font(.system(size: 12)).foregroundStyle(secondary).textSelection(.enabled)
            }
            .accessibilityElement(children: .combine)
            .accessibilityLabel("Error: \(entry.text)")
            if let signIn {
                Button("Sign in", action: signIn)
                    .buttonStyle(.borderedProminent).tint(Color(nsColor: Theme.ink)).foregroundStyle(Color.black).controlSize(.small)
                    .accessibilityHint("Opens your browser to sign in to Claude, then resends your message")
            }
        default:
            Text(entry.text).font(.system(size: 11)).foregroundStyle(muted).frame(maxWidth: .infinity)
        }
    }
}

private struct AssistantText: View {
    let text: String

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            ForEach(Array(ChatBlock.parse(text).enumerated()), id: \.offset) { _, b in
                switch b {
                case .prose(let s):
                    Text(Self.inline(s))
                        .font(.system(size: 13))
                        .lineSpacing(3)
                        .foregroundStyle(ink)
                        .textSelection(.enabled)
                        .frame(maxWidth: .infinity, alignment: .leading)
                case .code(let lang, let body):
                    CodeBlock(lang: lang, code: body)
                }
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .accessibilityElement(children: .contain)
    }

    private static func inline(_ s: String) -> AttributedString {
        (try? AttributedString(markdown: s, options: .init(interpretedSyntax: .inlineOnlyPreservingWhitespace))) ?? AttributedString(s)
    }
}

private struct CodeBlock: View {
    let lang: String
    let code: String
    @State private var copied = false

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            HStack {
                Text(lang.isEmpty ? "code" : lang).font(.system(size: 11)).foregroundStyle(secondary)
                Spacer()
                Button {
                    NSPasteboard.general.clearContents()
                    NSPasteboard.general.setString(code, forType: .string)
                    copied = true
                    DispatchQueue.main.asyncAfter(deadline: .now() + 1.5) { copied = false }
                } label: {
                    HStack(spacing: 4) {
                        Image(systemName: copied ? "checkmark" : "doc.on.doc").font(.system(size: 10))
                        Text(copied ? "Copied" : "Copy").font(.system(size: 11))
                    }
                    .foregroundStyle(copied ? ink : secondary)
                    .padding(.horizontal, 6)
                    .frame(height: 20)
                    .contentShape(Rectangle())
                }
                .buttonStyle(IslandButtonStyle(radius: Radius.chip))
                .accessibilityLabel(copied ? "Copied" : "Copy code")
            }
            .padding(.horizontal, 10)
            .padding(.top, 5)
            ScrollView(.horizontal, showsIndicators: false) {
                Text(code)
                    .font(.system(size: 12, design: .monospaced))
                    .foregroundStyle(ink)
                    .textSelection(.enabled)
                    .fixedSize(horizontal: true, vertical: true)
                    .padding(.horizontal, 10)
                    .padding(.top, 4)
                    .padding(.bottom, 10)
            }
        }
        .background(RoundedRectangle(cornerRadius: Radius.control).fill(Color.white.opacity(Lift.inset)))
    }
}

/// "Edited 2 files +23 −1": every file the chat changed, totalled; opens to a per-file list.
private struct EditSummary: View {
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    let entries: [ChatEntry]
    @State private var open = false

    // ponytail: Claude's Edit/MultiEdit/Write only; Codex reports file changes without line counts.
    private var files: [(path: String, added: Int, removed: Int)] {
        var out: [(path: String, added: Int, removed: Int)] = []
        for e in entries where e.kind == "tool" && e.status == "done" && e.added + e.removed > 0 {
            if let i = out.firstIndex(where: { $0.path == e.input }) {
                out[i].added += e.added
                out[i].removed += e.removed
            } else {
                out.append((e.input, e.added, e.removed))
            }
        }
        return out
    }

    var body: some View {
        let files = files
        if !files.isEmpty {
            let added = files.reduce(0) { $0 + $1.added }, removed = files.reduce(0) { $0 + $1.removed }
            VStack(alignment: .leading, spacing: 4) {
                Button { withAnimation(Motion.detail(reduceMotion: reduceMotion)) { open.toggle() } } label: {
                    HStack(spacing: 6) {
                        Text("Edited \(files.count) \(files.count == 1 ? "file" : "files")").foregroundStyle(secondary)
                        counts(added, removed)
                        Image(systemName: reduceMotion && open ? "chevron.down" : "chevron.right")
                            .font(.system(size: 9, weight: .semibold))
                            .rotationEffect(.degrees(open && !reduceMotion ? 90 : 0))
                            .animation(nil, value: reduceMotion)
                            .foregroundStyle(muted)
                        Spacer(minLength: 0)
                    }
                    .font(.system(size: 12))
                    .padding(.horizontal, 8)
                    .frame(height: 22)
                    .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .accessibilityLabel("Edited \(files.count) \(files.count == 1 ? "file" : "files"), \(added) lines added, \(removed) removed")
                .accessibilityHint(open ? "Hides the file list" : "Shows the file list")
                if open {
                    ScrollView {
                        VStack(alignment: .leading, spacing: 2) {
                            ForEach(files, id: \.path) { f in
                                HStack(spacing: 8) {
                                    Text((f.path as NSString).lastPathComponent).foregroundStyle(ink)
                                    Text(f.path).font(.system(size: 10, design: .monospaced)).foregroundStyle(muted)
                                        .lineLimit(1).truncationMode(.head)
                                    Spacer(minLength: 6)
                                    counts(f.added, f.removed)
                                }
                                .font(.system(size: 11))
                                .help(f.path)
                            }
                        }
                        .padding(.horizontal, 8)
                    }
                    .frame(maxHeight: 120)
                    .fixedSize(horizontal: false, vertical: true)
                    .transition(.opacity)
                }
            }
        }
    }

    /// Green adds, red removes, as in any diff; the + and − carry it without color. A zero stays muted.
    private func counts(_ added: Int, _ removed: Int) -> some View {
        HStack(spacing: 4) {
            Text("+\(added)").fontWeight(.semibold).foregroundStyle(added > 0 ? diffAdded : muted)
            Text("−\(removed)").foregroundStyle(removed > 0 ? diffRemoved : muted)
        }
        .monospacedDigit()
    }
}

private struct ToolRow: View {
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    let entry: ChatEntry
    let needsApproval: Bool
    @Binding var expanded: Set<Int>

    private var open: Bool { expanded.isOpen([entry.index]) }
    private var waiting: Bool { entry.status == "running" && needsApproval }

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            Button {
                withAnimation(Motion.detail(reduceMotion: reduceMotion)) { expanded.toggle([entry.index]) }
            } label: {
                HStack(spacing: 7) {
                    DisclosureChevron(open: open)
                    Text(entry.name.isEmpty ? "Tool" : entry.name)
                        .font(.system(size: 12, weight: .medium))
                        .foregroundStyle(ink)
                    Text(entry.input)
                        .font(.system(size: 11, design: .monospaced))
                        .foregroundStyle(secondary)
                        .lineLimit(1)
                        .truncationMode(.middle)
                    Spacer(minLength: 6)
                    if waiting {
                        Text("Needs approval").font(.system(size: 11, weight: .medium)).foregroundStyle(amber)
                    } else if entry.status == "running" {
                        ProgressView().controlSize(.mini)
                    } else if entry.status == "error" {
                        Label("Failed", systemImage: "exclamationmark.triangle").font(.system(size: 11)).foregroundStyle(secondary)
                    }
                }
                .padding(.horizontal, 8)
                .frame(minHeight: 28)
                .background(RoundedRectangle(cornerRadius: Radius.control).fill(Color.white.opacity(Lift.inset)))
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .accessibilityLabel("\(entry.name) \(entry.input)")
            .accessibilityValue(waiting ? "Needs approval" : entry.status == "running" ? "Running" : entry.status == "error" ? "Failed" : "Done")
            .accessibilityHint(open ? "Hides details" : "Shows details")
            if open {
                VStack(alignment: .leading, spacing: 6) {
                    if !entry.input.isEmpty { DetailBlock(label: "Input", text: entry.input) }
                    if !entry.output.isEmpty { DetailBlock(label: "Output", text: entry.output) }
                    if entry.input.isEmpty && entry.output.isEmpty { Text("No details yet").font(.system(size: 11)).foregroundStyle(muted) }
                }
                .padding(.leading, 17)
                .transition(.opacity)
            }
        }
    }
}

// MARK: - New chat

struct BackButton: View {
    let action: () -> Void

    var body: some View {
        Button(action: action) {
            HStack(spacing: 4) {
                Image(systemName: "chevron.left").font(.system(size: 10, weight: .semibold))
                Text("Sessions").font(.system(size: 12))
            }
            .foregroundStyle(secondary)
            .padding(.horizontal, 8)
            .frame(height: 26)
            .contentShape(Rectangle())
        }
        .buttonStyle(IslandButtonStyle(radius: Radius.chip))
        .accessibilityLabel("Back to sessions")
        .help("Back to sessions (⌘[)")
    }
}

/// Starts a new Claude Code or Codex chat, from the session list's title row.
struct NewChatButton: View {
    @ObservedObject var model: PanelModel

    var body: some View {
        Button { model.openCompose() } label: {
            HStack(spacing: 5) {
                Image(systemName: "bubble.left").font(.system(size: 11, weight: .medium))
                Text("New chat").font(.system(size: 12, weight: .medium))
            }
            .foregroundStyle(ink)
            .padding(.horizontal, 10)
            .frame(height: 26)
            .background(RoundedRectangle(cornerRadius: Radius.control).fill(Color.white.opacity(Lift.raised)))
            .contentShape(Rectangle())
        }
        .buttonStyle(IslandButtonStyle(radius: Radius.control))
        .accessibilityLabel("New chat")
        .help("Start a Claude Code or Codex chat")
    }
}

/// Where a typed message starts a session. With nothing running it is the panel's home screen and keeps
/// the "no sessions" prompt; otherwise it is one step from the list.
struct NewChatView: View {
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @ObservedObject var model: PanelModel

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            if model.hasSessionList {
                HStack {
                    BackButton { model.goBack() }
                    Spacer(minLength: 0)
                }
                .padding(.horizontal, 2)
                .padding(.bottom, 4)
            }
            CardArea(model: model)
            DiskAccessBanner(model: model)
            // Centered, like the conversation it opens. It folds away while a tray is open,
            // so the tray has the room and the panel stays about the same height.
            if !model.trayOpen { hero }
            Composer(model: model, mode: .new)
                .padding(.top, model.trayOpen ? Space.m : 0)
            LiveUsageFooter(model: model).padding(.top, 14)
        }
        .animation(Motion.detail(reduceMotion: reduceMotion), value: model.trayOpen)
    }

    /// The agent that will run the task, and what to do.
    private var hero: some View {
        VStack(spacing: Space.s) {
            AgentMark(agent: model.composerAgent, size: 22)
                .id(model.composerAgent)
                .transition(.opacity)
                .padding(.bottom, Space.hair)
                .accessibilityHidden(true)
            Text(model.hasHistory ? "Hand \(Fmt.agentName(model.composerAgent)) a task" : "No agent sessions")
                .font(TextStyle.title)
                .foregroundStyle(ink)
            Text(model.hasHistory ? "It starts in \(model.composerDirName)." : "Type below to start one, or open Claude Code or Codex.")
                .font(TextStyle.meta)
                .foregroundStyle(secondary)
                .lineLimit(1)
                .truncationMode(.middle)
        }
        .frame(maxWidth: .infinity)
        .padding(.horizontal, Space.xl)
        .padding(.top, model.hasSessionList ? Space.m : Space.xl)
        .padding(.bottom, Space.xl)
        .animation(Motion.feedback(reduceMotion: reduceMotion), value: model.composerAgent)
        .accessibilityElement(children: .combine)
    }
}

// MARK: - Deleting a chat

/// Inline confirmation in place of the row or header: no modal, nothing destructive on a single click.
struct DeleteConfirm: View {
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    let chat: ChatInfo
    @ObservedObject var model: PanelModel

    var body: some View {
        HStack(spacing: 8) {
            VStack(alignment: .leading, spacing: 1) {
                Text("Delete this chat?").font(.system(size: 12, weight: .semibold)).foregroundStyle(ink)
                Text(chat.status == "running" ? "It stops the agent and removes the conversation." : "It removes the conversation.")
                    .font(.system(size: 11)).foregroundStyle(secondary).lineLimit(1)
            }
            Spacer(minLength: 8)
            Button { withAnimation(Motion.feedback(reduceMotion: reduceMotion)) { model.confirmingDelete = nil } } label: {
                Text("Cancel").font(.system(size: 12)).foregroundStyle(secondary).padding(.horizontal, 10).frame(height: 26).contentShape(Rectangle())
            }
            .buttonStyle(IslandButtonStyle(radius: Radius.chip))
            Button { model.deleteChat(chat) } label: {
                Text("Delete").font(.system(size: 12, weight: .semibold)).foregroundStyle(ink)
                    .padding(.horizontal, 10).frame(height: 26)
                    .background(RoundedRectangle(cornerRadius: Radius.chip).fill(Color.white.opacity(Lift.selected)))
                    .contentShape(Rectangle())
            }
            .buttonStyle(IslandButtonStyle(radius: Radius.chip))
        }
        .padding(.horizontal, 10)
        .padding(.vertical, 6)
        .background(RoundedRectangle(cornerRadius: Radius.row).fill(Color.white.opacity(Lift.inset)))
        .accessibilityElement(children: .contain)
        .accessibilityLabel("Delete \(model.title(chat))?")
    }
}

// MARK: - Session list rows for chats

/// A chat the agent's hooks haven't reported as a session (yet): same row, driven by the chat's own status.
struct ChatRow: View {
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    let chat: ChatInfo
    let state: SessionState
    let context: String?
    let selected: Bool
    @ObservedObject var model: PanelModel
    let openRow: () -> Void
    @State private var hover = false

    private var status: RowStatus {
        switch state {
        case .working: return RowStatus(label: "Working", tone: .active, glyph: .working)
        case .error: return RowStatus(label: "Failed", tone: .quiet, glyph: .error)
        case .needsInput: return RowStatus(label: "Needs you", tone: .attention, glyph: .needsInput)
        default: return RowStatus(label: "Idle", tone: .quiet, glyph: .idle)
        }
    }

    var body: some View {
        HStack(alignment: .top, spacing: 10) {
            AgentTile(agent: chat.agent).padding(.top, 1)
            VStack(alignment: .leading, spacing: 3) {
                HStack(spacing: 8) {
                    SessionTitle(model: model, keys: model.titleKeys(chat), title: model.title(chat), revealed: hover)
                        .layoutPriority(1)
                    Spacer(minLength: 4)
                    StatusPill(status: status, agent: chat.agent)
                }
                .frame(height: ListLine.titleLineHeight)
                HStack(spacing: 6) {
                    Image(systemName: "folder").font(.system(size: 9)).accessibilityHidden(true)
                    Text(context ?? Fmt.path(chat.cwd)).lineLimit(1).truncationMode(.middle)
                    Spacer(minLength: 6)
                    Button { model.confirmingDelete = chat.id } label: {
                        Image(systemName: "trash").font(.system(size: 11)).foregroundStyle(secondary).frame(width: 22, height: 20).contentShape(Rectangle())
                    }
                    .buttonStyle(IslandButtonStyle(radius: Radius.chip))
                    .opacity(hover ? 1 : 0)
                    .allowsHitTesting(hover)
                    .disabled(!hover) // not a keyboard stop while hidden
                    .accessibilityHidden(true) // offered as an action on the row instead
                    .help("Delete this chat")
                }
                .frame(height: ListLine.folderLineHeight)
                .font(.system(size: 11))
                .foregroundStyle(muted)
            }
        }
        .padding(.horizontal, 10)
        .padding(.vertical, 9)
        .background(RoundedRectangle(cornerRadius: Radius.row).fill(Color.white.opacity(selected || hover ? Lift.block : 0)))
        .overlay(RoundedRectangle(cornerRadius: Radius.row).strokeBorder(secondary.opacity(selected ? 0.6 : 0), lineWidth: 1).allowsHitTesting(false))
        .contentShape(Rectangle())
        .onHover { h in withAnimation(Motion.feedback(reduceMotion: reduceMotion)) { hover = h } }
        .onTapGesture { if model.editingTitle == nil { openRow() } }
        .contextMenu {
            Button("Rename session") { model.editTitle(keys: model.titleKeys(chat), title: model.title(chat)) }
            archiveButton
            Button("Delete chat") { model.confirmingDelete = chat.id }
        }
        .accessibilityElement(children: model.isEditingTitle(model.titleKeys(chat)) ? .contain : .combine)
        .accessibilityAddTraits(.isButton)
        .accessibilityAddTraits(selected ? .isSelected : [])
        .accessibilityAction { if model.editingTitle == nil { openRow() } }
        .accessibilityHint("Opens this conversation")
        .accessibilityActions {
            Button("Rename session") { model.editTitle(keys: model.titleKeys(chat), title: model.title(chat)) }
            archiveButton
            Button("Delete chat") { model.confirmingDelete = chat.id }
        }
    }

    /// Only a chat with an agent session ID can be archived: temporary chat numbers do not survive a restart.
    @ViewBuilder
    private var archiveButton: some View {
        if let id = chat.sessionId {
            let key = SessionKey(agent: chat.agent, id: id)
            if model.archivedKeys.contains(key) { Button("Unarchive session") { model.setArchived(key, false) } }
            else if state != .needsInput { Button("Archive session") { model.setArchived(key, true) } }
        }
    }
}

struct ChatPermissionCard: View {
    @ObservedObject var model: PanelModel
    let approval: ChatPermission
    func answer(_ allow: Bool) {
        guard let id = model.chat?.id else { return }
        do {
            _ = try CoreBridge.shared.call(["op": "chatPermission", "id": id, "requestId": approval.requestId, "allow": allow])
            model.pollChat()
        } catch { model.composeError = error.localizedDescription }
    }
    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            Label(approval.tool, systemImage: "exclamationmark.circle").font(.system(size: 13, weight: .semibold))
            ScrollView { Text(approval.detail).font(.system(size: 12, design: .monospaced)).textSelection(.enabled).frame(maxWidth: .infinity, alignment: .leading) }.frame(maxHeight: 100)
            HStack { Button("Deny") { answer(false) }; Spacer(); Button("Allow once") { answer(true) } }.buttonStyle(.borderless)
        }.padding(10).foregroundStyle(Color(nsColor: Theme.ink)).background(Color.white.opacity(Lift.block), in: RoundedRectangle(cornerRadius: Radius.control))
    }
}
