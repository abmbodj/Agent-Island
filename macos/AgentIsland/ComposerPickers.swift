import SwiftUI

/// Which of the composer's pickers is open. They open inline, as a tray inside the composer card, so the
/// island never grows a second window and nothing floats over the conversation.
enum ComposerPicker: Equatable { case mode, model }

private let ultracodeViolet = Color(nsColor: Theme.ultracode)

// MARK: - Toolbar chips

/// A toolbar chip that opens a tray: secondary ink at rest, a faint lift on hover, the selected lift while
/// its tray is open. Ultracode keeps its violet tint and sparkle (DESIGN.md), and nothing else is colored.
struct PickerChip: View {
    let icon: String?
    let text: String
    /// Trailing quieter text: the effort beside the model's name.
    var detail: String?
    var open = false
    var ultracode = false
    var chevron = true
    @State private var hover = false
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    var body: some View {
        HStack(spacing: 5) {
            if let icon { Image(systemName: icon).font(.system(size: 10)).frame(width: 12) }
            Text(text).font(.system(size: 12, weight: ultracode ? .medium : .regular)).lineLimit(1).truncationMode(.middle)
            if let detail { Text(detail).font(.system(size: 12)).foregroundStyle(ultracode ? ultracodeViolet.opacity(0.75) : secondary).lineLimit(1) }
            if chevron {
                Image(systemName: "chevron.down").font(.system(size: 8, weight: .semibold))
                    .foregroundStyle(ultracode ? ultracodeViolet.opacity(0.7) : secondary)
                    .rotationEffect(.degrees(open ? 180 : 0))
            }
        }
        .foregroundStyle(ultracode ? ultracodeViolet : (hover || open ? ink : secondary))
        .padding(.horizontal, 7)
        .frame(height: 24)
        .background(RoundedRectangle(cornerRadius: Radius.control).fill(Color.white.opacity(open ? Lift.selected : hover ? Lift.raised : 0)))
        .background(RoundedRectangle(cornerRadius: Radius.control).fill(ultracodeViolet.opacity(ultracode ? 0.16 : 0)))
        .overlay(RoundedRectangle(cornerRadius: Radius.control).strokeBorder(ultracodeViolet.opacity(ultracode ? 0.3 : 0), lineWidth: 1))
        .contentShape(Rectangle())
        .onHover { h in withAnimation(Motion.feedback(reduceMotion: reduceMotion)) { hover = h } }
    }
}

/// The Mode and Model chips of a composer's toolbar, and the state they share with the tray.
struct TurnControls {
    let agent: String
    let options: AgentOptions?
    let settings: TurnSettings
    let set: (TurnSettings) -> Void

    var models: [ModelOption] { options?.models ?? [] }
    var current: ModelOption? { settings.model.flatMap { id in models.first { $0.id == id } } }
    /// Codex runs workspace-write when no sandbox is chosen; Claude passes no flag.
    var modeID: String { settings.mode ?? (agent == "codex" ? "workspace-write" : "") }
    var modes: [ModeInfo] {
        TurnLabels.modes(agent, live: options?.modes).filter { $0.id != "auto" || current?.auto != false }
    }
    var mode: ModeInfo { TurnLabels.mode(modeID) }
    var modelName: String { settings.name ?? settings.model ?? "Default model" }
    var effortName: String? { settings.effort.map(TurnLabels.effort) }

    func update(_ change: (inout TurnSettings) -> Void) {
        var s = settings
        change(&s)
        set(s)
    }

    /// "Claude Code 2.1.306 · checked 4 min ago", or what's going on instead.
    func provenance(now: Date) -> String {
        let cli = [Fmt.agentName(agent), options?.version].compactMap { $0 }.joined(separator: " ")
        if options?.loading == true { return "Checking \(cli)…" }
        return [cli, TurnLabels.checked(options?.checkedAt, now: now)].compactMap { $0 }.joined(separator: " · ")
    }
}

// MARK: - Trays

/// The open picker, inside the composer card above the message field.
struct PickerTray: View {
    @ObservedObject var model: PanelModel
    let picker: ComposerPicker
    let controls: TurnControls

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            header
            switch picker {
            case .mode: ModeList(controls: controls) { model.picker = nil }
            case .model: ModelPanel(controls: controls)
            }
        }
        .padding(.horizontal, Space.xs)
        .padding(.top, Space.s)
        .padding(.bottom, Space.xs)
    }

    private var header: some View {
        HStack(spacing: Space.s) {
            SectionTitle(picker == .mode ? "Mode" : "Model")
            Spacer(minLength: Space.m)
            // Ticks once a minute, and only while a tray is open.
            TimelineView(.everyMinute) { t in
                Text(controls.provenance(now: t.date))
                    .font(TextStyle.meta).foregroundStyle(secondary).lineLimit(1).truncationMode(.middle)
            }
                .help(controls.options?.error ?? "Read from the installed \(Fmt.agentName(controls.agent))")
            Button { model.loadOptions(refresh: true, force: true) } label: {
                Group {
                    if controls.options?.loading == true {
                        ProgressView().controlSize(.mini)
                    } else {
                        Image(systemName: "arrow.clockwise").font(.system(size: 10, weight: .semibold))
                    }
                }
                .foregroundStyle(secondary)
                .frame(width: 22, height: 22)
                .contentShape(Rectangle())
            }
            .buttonStyle(IslandButtonStyle(radius: Radius.chip))
            .disabled(controls.options?.loading == true)
            .accessibilityLabel("Check for new models and modes")
            .help("Ask \(Fmt.agentName(controls.agent)) again for its models and modes")
        }
        .padding(.leading, Space.s)
        .padding(.bottom, Space.xs)
    }
}

/// One choosable line in a tray: glyph, name, a quieter description, and a check on the current one.
private struct TrayRow: View {
    /// Denser than a 28pt control: a tray is a list read top to bottom, and it must fit without scrolling.
    static let height: CGFloat = 26
    var icon: String?
    let name: String
    var detail: String?
    let selected: Bool
    let action: () -> Void
    @State private var hover = false
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    var body: some View {
        Button(action: action) {
            HStack(spacing: Space.m) {
                if let icon {
                    Image(systemName: icon).font(.system(size: 11)).foregroundStyle(selected ? ink : secondary).frame(width: 14)
                }
                Text(name).font(selected ? TextStyle.labelMedium : TextStyle.label).foregroundStyle(ink).lineLimit(1)
                    .layoutPriority(1)
                if let detail, !detail.isEmpty {
                    Text(detail).font(TextStyle.meta).foregroundStyle(secondary).lineLimit(1).truncationMode(.tail)
                }
                Spacer(minLength: Space.m)
                Image(systemName: "checkmark").font(.system(size: 10, weight: .bold)).foregroundStyle(ink)
                    .opacity(selected ? 1 : 0)
            }
            .padding(.horizontal, Space.s)
            .frame(height: TrayRow.height)
            .background(RoundedRectangle(cornerRadius: Radius.control).fill(Color.white.opacity(hover ? Lift.block : 0)))
            .contentShape(Rectangle())
        }
        .buttonStyle(IslandButtonStyle(radius: Radius.control))
        .help(detail ?? "")
        .onHover { h in withAnimation(Motion.feedback(reduceMotion: reduceMotion)) { hover = h } }
        .accessibilityLabel(detail.map { "\(name), \($0)" } ?? name)
        .accessibilityAddTraits(selected ? .isSelected : [])
    }
}

private struct ModeList: View {
    let controls: TurnControls
    let done: () -> Void

    var body: some View {
        VStack(spacing: 0) {
            ForEach(controls.modes) { m in
                TrayRow(icon: m.icon, name: m.name, detail: m.detail, selected: m.id == controls.modeID) {
                    controls.update { $0.mode = m.id.isEmpty ? nil : m.id }
                    done()
                }
            }
        }
    }
}

/// Models first, then the levers that belong to the chosen one: effort, Fast and Ultracode.
private struct ModelPanel: View {
    let controls: TurnControls
    @State private var showOlder = false
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    private var latest: [ModelOption] { controls.models.filter(\.latest) }
    private var older: [ModelOption] { controls.models.filter { !$0.latest } }

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            TrayRow(name: "Default", detail: "Your \(Fmt.agentName(controls.agent)) setting", selected: controls.settings.model == nil) {
                controls.update { $0.model = nil }
            }
            ForEach(latest) { row($0) }
            if !older.isEmpty {
                olderToggle
                // Folded, only a chosen older model stays in view, so the current pick is never hidden.
                ForEach(showOlder ? older : older.filter { $0.id == controls.settings.model }) { row($0) }
            }
            if controls.models.isEmpty {
                Text(controls.options?.loading == true ? "Asking \(Fmt.agentName(controls.agent)) for its models…"
                     : (controls.options?.error ?? "Models unavailable"))
                    .font(TextStyle.meta).foregroundStyle(secondary)
                    .padding(.horizontal, Space.s).frame(height: Metrics.control)
            }
            let levels = controls.settings.effortLevels(in: controls.options)
            if !levels.isEmpty {
                Hairline().padding(.vertical, Space.s).padding(.horizontal, Space.s)
                EffortSegments(levels: levels, selected: controls.settings.effort) { e in controls.update { $0.effort = e } }
                    .padding(.horizontal, Space.s)
            }
            if controls.agent == "claude", controls.current?.fast == true || controls.current?.ultracode == true {
                VStack(spacing: 0) {
                    if controls.current?.fast == true {
                        SwitchRow(icon: "bolt.fill", name: "Fast mode", detail: "Quicker output, billed higher",
                                  isOn: controls.settings.fast) { on in controls.update { $0.fast = on } }
                    }
                    if controls.current?.ultracode == true {
                        SwitchRow(icon: "sparkles", name: "Ultracode", detail: "Plans and runs long multi-step work",
                                  isOn: controls.settings.isUltracode) { on in controls.update { $0.ultracode = on ? true : nil } }
                    }
                }
                .padding(.top, Space.xs)
            }
        }
        .animation(Motion.detail(reduceMotion: reduceMotion), value: showOlder)
    }

    private func row(_ m: ModelOption) -> some View {
        TrayRow(name: m.name, detail: m.description, selected: controls.settings.model == m.id) {
            controls.update { $0.model = m.id; $0.name = m.name }
        }
    }

    private var olderToggle: some View {
        Button { showOlder.toggle() } label: {
            HStack(spacing: Space.xs) {
                Text(showOlder ? "Older models" : "Older models (\(older.count))").font(TextStyle.label)
                Image(systemName: "chevron.right").font(.system(size: 8, weight: .semibold))
                    .rotationEffect(.degrees(showOlder ? 90 : 0))
                Spacer(minLength: 0)
            }
            .foregroundStyle(secondary)
            .padding(.horizontal, Space.s)
            .frame(height: 24)
            .contentShape(Rectangle())
        }
        .buttonStyle(IslandButtonStyle(radius: Radius.control))
        .accessibilityLabel(showOlder ? "Hide older models" : "Show older models")
    }
}

/// Effort as a segmented row: Default plus each level the chosen model accepts, lowest first.
private struct EffortSegments: View {
    let levels: [String]
    let selected: String?
    let pick: (String?) -> Void
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    var body: some View {
        HStack(spacing: Space.m) {
            Text("Effort").font(TextStyle.label).foregroundStyle(secondary)
            HStack(spacing: Space.hair) {
                segment(nil, "Default")
                ForEach(levels, id: \.self) { segment($0, TurnLabels.effort($0)) }
            }
            .padding(Space.hair)
            .background(RoundedRectangle(cornerRadius: Radius.control).fill(Color.white.opacity(Lift.inset)))
        }
        .accessibilityElement(children: .contain)
        .accessibilityLabel("Effort")
    }

    private func segment(_ level: String?, _ name: String) -> some View {
        let on = selected == level
        return Button { withAnimation(Motion.feedback(reduceMotion: reduceMotion)) { pick(level) } } label: {
            Text(name).font(on ? TextStyle.labelMedium : TextStyle.label).foregroundStyle(on ? ink : secondary)
                .lineLimit(1).fixedSize()
                .padding(.horizontal, Space.s)
                .frame(maxWidth: .infinity)
                .frame(height: 22)
                .background(RoundedRectangle(cornerRadius: Radius.chip).fill(Color.white.opacity(on ? Lift.selected : 0)))
                .contentShape(Rectangle())
        }
        .buttonStyle(IslandButtonStyle(radius: Radius.chip))
        .accessibilityLabel(name)
        .accessibilityAddTraits(on ? .isSelected : [])
    }
}

private struct SwitchRow: View {
    let icon: String
    let name: String
    let detail: String
    let isOn: Bool
    let set: (Bool) -> Void

    var body: some View {
        HStack(spacing: Space.m) {
            Image(systemName: icon).font(.system(size: 11)).foregroundStyle(secondary).frame(width: 14)
            Text(name).font(TextStyle.label).foregroundStyle(ink)
            Text(detail).font(TextStyle.meta).foregroundStyle(secondary).lineLimit(1)
            Spacer(minLength: Space.m)
            Toggle(name, isOn: Binding(get: { isOn }, set: set))
                .toggleStyle(.switch).controlSize(.mini).labelsHidden()
        }
        .padding(.horizontal, Space.s)
        .frame(height: Metrics.control)
        .accessibilityElement(children: .combine)
    }
}

// MARK: - Command tray

/// The composer's `/` menu, in the picker slot. Claude runs its slash commands headless, so a row completes the
/// draft; Codex runs them only in its terminal, so its tray offers the handoff instead.
struct CommandTray: View {
    /// The shelf never scrolls: past this many rows, typing narrows the list.
    static let shown = 5
    @ObservedObject var model: PanelModel
    let agent: String
    let matches: [String]
    let selection: Int
    /// The chat has a native session a terminal can resume.
    let canHandoff: Bool
    let hover: (Int) -> Void
    let choose: (String) -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            SectionTitle("Commands").padding(.leading, Space.s).padding(.bottom, Space.xs)
            if agent == "codex" { codex } else { claude }
        }
        .padding(.horizontal, Space.xs)
        .padding(.top, Space.s)
        .padding(.bottom, Space.xs)
    }

    @ViewBuilder private var claude: some View {
        if model.slashCommands.isEmpty {
            note("Claude lists its commands after your first message here.")
        } else if matches.isEmpty {
            note("No matching command")
        }
        ForEach(Array(matches.prefix(Self.shown).enumerated()), id: \.element) { i, name in
            CommandRow(name: name, selected: i == selection) { if $0 { hover(i) } } action: { choose(name) }
        }
        if matches.count > Self.shown { note("\(matches.count - Self.shown) more, keep typing") }
    }

    @ViewBuilder private var codex: some View {
        if canHandoff {
            HStack(spacing: Space.m) {
                Text("Codex runs / commands in its terminal").font(TextStyle.label).foregroundStyle(ink).lineLimit(1)
                Spacer(minLength: Space.m)
                QuietTag(text: "Opens terminal")
            }
            .padding(.horizontal, Space.s)
            .frame(height: TrayRow.height)
            .accessibilityElement(children: .combine)
            HStack(spacing: Space.xs) {
                ForEach(HandoffDestination.choices(agent: agent).filter { $0.appURL != nil }) { d in
                    Button { model.requestHandoff(d) } label: { PickerChip(icon: "arrow.up.forward.app", text: d.name, chevron: false) }
                        .buttonStyle(IslandButtonStyle(radius: Radius.control))
                        .fixedSize()
                        .accessibilityLabel("Open in \(d.name)")
                }
            }
            .padding(.horizontal, Space.xs)
        } else {
            note("Start the chat, then open it in a terminal to use Codex commands.")
        }
    }

    private func note(_ text: String) -> some View {
        Text(text).font(TextStyle.meta).foregroundStyle(secondary).lineLimit(1)
            .padding(.horizontal, Space.s)
            .frame(height: TrayRow.height)
    }
}

/// One command: `/name`, with a plugin command's namespace as a quiet tag. Hover moves the keyboard selection,
/// so one highlight follows both.
private struct CommandRow: View {
    let name: String
    let selected: Bool
    let hover: (Bool) -> Void
    let action: () -> Void

    var body: some View {
        let parts = name.split(separator: ":", maxSplits: 1).map(String.init)
        let plugin = parts.count == 2 ? parts[0] : nil
        let command = "/" + (parts.last ?? name)
        Button(action: action) {
            HStack(spacing: Space.m) {
                Text(command).font(TextStyle.label).foregroundStyle(ink).lineLimit(1)
                Spacer(minLength: Space.m)
                if let plugin { QuietTag(text: plugin) }
            }
            .padding(.horizontal, Space.s)
            .frame(height: TrayRow.height)
            .background(RoundedRectangle(cornerRadius: Radius.control).fill(Color.white.opacity(selected ? Lift.block : 0)))
            .contentShape(Rectangle())
        }
        .buttonStyle(IslandButtonStyle(radius: Radius.control))
        .onHover(perform: hover)
        .accessibilityLabel(plugin.map { "\(command), from \($0)" } ?? command)
        .accessibilityAddTraits(selected ? .isSelected : [])
    }
}

private struct QuietTag: View {
    let text: String

    var body: some View {
        Text(text).font(TextStyle.meta).foregroundStyle(secondary).lineLimit(1)
            .padding(.horizontal, Space.xs)
            .frame(height: 16)
            .background(RoundedRectangle(cornerRadius: Radius.chip).fill(Color.white.opacity(Lift.inset)))
    }
}
