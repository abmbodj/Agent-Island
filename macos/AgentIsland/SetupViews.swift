import SwiftUI

struct PlanItem: Decodable, Identifiable {
    var id: String
    var title: String
    var path: String
    var diff: String
    var note: String?
}

struct UninstallItem: Decodable, Identifiable {
    var path: String
    var drifted: Bool
    var diff: String
    var exactDiff: String
    var backupDate: Int64
    var id: String { path }
}

/// Unified diff with tinted added/removed lines. Monospaced, scrolls when long.
struct DiffView: View {
    let diff: String

    var body: some View {
        ScrollView([.vertical, .horizontal]) {
            VStack(alignment: .leading, spacing: 0) {
                ForEach(Array(diff.split(separator: "\n", omittingEmptySubsequences: false).enumerated()), id: \.offset) { _, line in
                    Text(line.isEmpty ? " " : String(line))
                        .font(.system(size: 11, design: .monospaced))
                        .foregroundStyle(color(line))
                        .padding(.horizontal, 6)
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .background(background(line))
                }
            }
            .textSelection(.enabled)
        }
        .frame(maxHeight: 220)
        .background(Color(nsColor: .textBackgroundColor).opacity(0.6))
        .clipShape(RoundedRectangle(cornerRadius: Radius.chip))
    }

    private func color(_ l: Substring) -> Color {
        l.hasPrefix("@@") ? .secondary : .primary
    }

    private func background(_ l: Substring) -> Color {
        if l.hasPrefix("+++") || l.hasPrefix("---") { return .clear }
        if l.hasPrefix("+") { return Color.green.opacity(0.14) }
        if l.hasPrefix("-") { return Color.red.opacity(0.14) }
        return .clear
    }
}

private struct ChangeRow: View {
    let title: String
    let detail: String
    let diff: String?
    @Binding var isOn: Bool
    @State private var expanded = false

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            Toggle(isOn: $isOn) {
                VStack(alignment: .leading, spacing: 2) {
                    Text(title).font(.body.weight(.medium))
                    Text(detail).font(.caption).foregroundStyle(.secondary)
                }
            }
            if let diff {
                DisclosureGroup(isExpanded: $expanded) {
                    DiffView(diff: diff)
                } label: {
                    Text("Show changes").font(.caption)
                }
                .padding(.leading, 20)
            }
        }
    }
}

/// First-run consent: every change listed, each with its own diff, applied with one button.
struct SetupView: View {
    var onFinish: () -> Void
    @State private var items: [PlanItem] = []
    @State private var loaded = false
    @State private var working = false
    @State private var selected: Set<String> = []
    @State private var openAtLogin = true
    @State private var autoUpdate = true
    @State private var editorJump = true
    @State private var error: String?
    private let editors = EditorExtension.available

    var body: some View {
        VStack(alignment: .leading, spacing: 18) {
            VStack(alignment: .leading, spacing: 6) {
                Text("Set up Agent Island").font(.title2.weight(.semibold))
                Text("Connects Claude Code and Codex through their own hooks, opens at login and keeps itself updated. You can undo all of it from the menu bar, and nothing leaves this Mac.")
                    .foregroundStyle(.secondary)
                    .fixedSize(horizontal: false, vertical: true)
            }

            DisclosureGroup("Review changes") {
                VStack(alignment: .leading, spacing: 18) {
                    if !loaded {
                        ProgressView().controlSize(.small)
                    } else if items.isEmpty {
                        Text("Your agents are already connected.").foregroundStyle(.secondary)
                    }
                    ForEach(items) { item in
                        ChangeRow(
                            title: item.title,
                            detail: (item.path as NSString).abbreviatingWithTildeInPath + (item.note.map { "\n" + $0 } ?? ""),
                            diff: item.diff,
                            isOn: Binding(get: { selected.contains(item.id) }, set: { on in
                                if on { selected.insert(item.id) } else { selected.remove(item.id) }
                            })
                        )
                    }

                    if !editors.isEmpty && !EditorExtension.anyInstalled {
                        ChangeRow(
                            title: "Exact terminal jump in \(editors.map(\.name).joined(separator: " and "))",
                            detail: "Installs the small Agent Island Jump extension (\(EditorExtension.id)) so a click can show the right integrated terminal.",
                            diff: nil,
                            isOn: $editorJump
                        )
                    }
                }
                .padding(.top, 10)
            }

            Divider()
            ChangeRow(title: "Open at login", detail: "Starts quietly in the menu bar.", diff: nil, isOn: $openAtLogin)
            ChangeRow(
                title: "Check for updates automatically",
                detail: "The only network request Agent Island makes: a version check against GitHub Releases.",
                diff: nil,
                isOn: $autoUpdate
            )

            if let error {
                Text(error).foregroundStyle(.red).font(.callout)
            }

            HStack {
                if working { ProgressView().controlSize(.small) }
                Spacer()
                Button("Not Now") { onFinish() }
                    .keyboardShortcut(.cancelAction)
                    .disabled(working)
                Button(working ? "Setting Up…" : "Set Up") { apply() }
                    .keyboardShortcut(.defaultAction)
                    .disabled(working || !loaded)
            }
        }
        .padding(24)
        .frame(width: 560)
        .onAppear(perform: load)
    }

    private func load() {
        DispatchQueue.global(qos: .userInitiated).async {
            let planned = (try? CoreBridge.shared.call(["op": "planInstall"], as: [PlanItem].self)) ?? []
            DispatchQueue.main.async {
                items = planned
                selected = Set(planned.map(\.id))
                loaded = true
            }
        }
    }

    /// Config edits, the editors' own CLIs and the login item each take a while, so the window stays responsive meanwhile.
    private func apply() {
        working = true
        error = nil
        let (ids, extensionToo, login) = (Array(selected), editorJump && !editors.isEmpty && !EditorExtension.anyInstalled, openAtLogin)
        DispatchQueue.global(qos: .userInitiated).async {
            let result = Result {
                _ = try CoreBridge.shared.call(["op": "applyInstall", "ids": ids])
                if extensionToo { try EditorExtension.install() }
                Preferences.openAtLogin = login
                // Live Claude usage reads Claude Code's sign-in; macOS asks once, here, beside the choice.
                if ids.contains("claude-statusline") { ClaudeUsage.askForAccess() }
            }
            DispatchQueue.main.async {
                working = false
                switch result {
                case .success:
                    Updater.shared.automaticChecks = autoUpdate
                    onFinish()
                case .failure(let e): error = e.localizedDescription
                }
            }
        }
    }
}

/// Removes everything Agent Island added. Exact restore when files are untouched; otherwise
/// keeps your later edits and offers the install-time backup as an alternative.
struct UninstallView: View {
    var onFinish: () -> Void
    @State private var items: [UninstallItem] = []
    @State private var loaded = false
    @State private var working = false
    @State private var error: String?
    private let hasExtension = EditorExtension.anyInstalled

    var body: some View {
        VStack(alignment: .leading, spacing: 16) {
            Text("Remove Agent Island's integrations").font(.title2.weight(.semibold))
            if !loaded {
                ProgressView().controlSize(.small)
            } else if items.isEmpty && !hasExtension {
                Text("Nothing is installed.").foregroundStyle(.secondary)
            }
            if hasExtension {
                VStack(alignment: .leading, spacing: 2) {
                    Text("Agent Island Jump extension").font(.body.weight(.medium))
                    Text("Uninstalled from \(EditorExtension.available.filter { EditorExtension.installed(in: $0.app) }.map(\.name).joined(separator: " and ")).")
                        .font(.caption).foregroundStyle(.secondary)
                }
            }
            ForEach(items) { item in
                VStack(alignment: .leading, spacing: 6) {
                    Text((item.path as NSString).abbreviatingWithTildeInPath).font(.body.weight(.medium))
                    Text(item.drifted
                        ? "This file changed after Agent Island edited it. Only Agent Island's entries are removed; your other edits stay."
                        : "Restored exactly as it was before Agent Island edited it.")
                        .font(.caption)
                        .foregroundStyle(.secondary)
                        .fixedSize(horizontal: false, vertical: true)
                    DiffView(diff: item.diff)
                }
            }
            if let error {
                Text(error).foregroundStyle(.red).font(.callout)
            }
            HStack {
                if let drifted = items.first(where: \.drifted) {
                    Button("Restore Backup from \(Self.date(drifted.backupDate))") { apply("exactBackup") }.disabled(working)
                }
                if working { ProgressView().controlSize(.small) }
                Spacer()
                Button("Cancel") { onFinish() }
                    .keyboardShortcut(.cancelAction)
                    .disabled(working)
                Button(working ? "Removing…" : "Remove") { apply("surgical") }
                    .disabled(working || !loaded || (items.isEmpty && !hasExtension))
            }
        }
        .padding(24)
        .frame(width: 560)
        .onAppear {
            DispatchQueue.global(qos: .userInitiated).async {
                let planned = (try? CoreBridge.shared.call(["op": "planUninstall"], as: [UninstallItem].self)) ?? []
                DispatchQueue.main.async {
                    items = planned
                    loaded = true
                }
            }
        }
    }

    private func apply(_ mode: String) {
        working = true
        error = nil
        DispatchQueue.global(qos: .userInitiated).async {
            let result = Result {
                _ = try CoreBridge.shared.call(["op": "applyUninstall", "mode": mode])
                EditorExtension.uninstall()
            }
            DispatchQueue.main.async {
                working = false
                switch result {
                case .success: onFinish()
                case .failure(let e): error = e.localizedDescription
                }
            }
        }
    }

    static func date(_ secs: Int64) -> String {
        Date(timeIntervalSince1970: TimeInterval(secs)).formatted(date: .abbreviated, time: .shortened)
    }
}

struct SettingsView: View {
    var openSetup: () -> Void
    var openUninstall: () -> Void
    /// The login item's status is an XPC round trip (about 80 ms), so it is read off the main thread; nil until then.
    @State private var openAtLogin: Bool?
    @State private var autoUpdate = Updater.shared.automaticChecks
    /// Read off the main thread when the window opens; nil until then.
    @State private var connected: Bool?
    @State private var codexConnected: Bool?
    @AppStorage("autoExpand") private var autoExpand = true
    @AppStorage("display") private var display = "active"
    @AppStorage("chimeNeedsInput") private var chimeNeedsInput = true
    @AppStorage("chimeFinished") private var chimeFinished = true
    @AppStorage("soundNeedsInput") private var soundNeedsInput = "Glass"
    @AppStorage("soundFinished") private var soundFinished = "Tink"
    @AppStorage("soundVolume") private var soundVolume = 0.6
    @AppStorage("openPRAfterCreate") private var openPRAfterCreate = false
    @State private var hotKey = HotKey.shared.display
    @State private var recording = false
    @State private var recorder: Any?

    var body: some View {
        Form {
            Section("General") {
                Toggle("Open at login", isOn: Binding(get: { openAtLogin ?? false }, set: { on in
                    openAtLogin = on
                    DispatchQueue.global(qos: .userInitiated).async { Preferences.openAtLogin = on }
                }))
                .disabled(openAtLogin == nil)
                Toggle("Check for updates automatically", isOn: $autoUpdate)
                    .onChange(of: autoUpdate) { _, v in Updater.shared.automaticChecks = v }
            }
            Section("Island") {
                Picker("Show on", selection: $display) {
                    Text("Active display").tag("active")
                    Text("Built-in display").tag("builtin")
                    ForEach(NSScreen.screens, id: \.localizedName) { s in
                        Text(s.localizedName).tag(DisplayChoice.id(s))
                    }
                    Text("All displays").tag("all")
                }
                Toggle("Expand when an agent needs you", isOn: $autoExpand)
                Toggle("Open pull requests in the browser after creating them", isOn: $openPRAfterCreate)
            }
            Section("Keyboard") {
                LabeledContent("Summon the island") {
                    Button(recording ? "Press a shortcut…" : hotKey) { record() }
                        .help("Opens the island with keyboard focus: ⌘Y allow, ⌘N deny, ⌘1–9 answer, J/K move, Esc undo or close")
                }
            }
            Section("Sounds") {
                soundRow("When an agent needs you", on: $chimeNeedsInput, name: $soundNeedsInput, kind: .needsInput)
                soundRow("When a turn finishes", on: $chimeFinished, name: $soundFinished, kind: .finished)
                LabeledContent("Volume") {
                    Slider(value: $soundVolume, in: 0...1).frame(width: 160)
                }
                Text("Never more than once every 10 seconds.")
                    .font(.caption).foregroundStyle(.secondary)
            }
            Section("Agents") {
                LabeledContent("Claude Code") {
                    HStack {
                        Text(Self.status(connected)).foregroundStyle(.secondary)
                        Button(connected == true ? "Review…" : "Connect…", action: openSetup)
                    }
                }
                LabeledContent("Codex") {
                    HStack {
                        Text(Self.status(codexConnected)).foregroundStyle(.secondary)
                        Button(codexConnected == true ? "Review…" : "Connect…", action: openSetup)
                    }
                }
            }
            Section {
                Button("Remove Integrations…", action: openUninstall)
            }
        }
        .formStyle(.grouped)
        .frame(width: 460)
        .onAppear {
            DispatchQueue.global(qos: .userInitiated).async {
                let c = Preferences.connections()
                let login = Preferences.openAtLogin
                DispatchQueue.main.async {
                    connected = c.claude
                    codexConnected = c.codex
                    openAtLogin = login
                }
            }
        }
    }

    private static func status(_ connected: Bool?) -> String {
        connected.map { $0 ? "Connected" : "Not connected" } ?? "Checking…"
    }

    private func soundRow(_ title: String, on: Binding<Bool>, name: Binding<String>, kind: Sounds.Kind) -> some View {
        HStack {
            Toggle(title, isOn: on)
            Spacer()
            Picker("", selection: name) {
                ForEach(Sounds.choices, id: \.self) { Text($0).tag($0) }
            }
            .labelsHidden()
            .frame(width: 120)
            .disabled(!on.wrappedValue)
            Button { Sounds.play(kind, preview: true) } label: { Image(systemName: "speaker.wave.2") }
                .buttonStyle(.borderless)
                .accessibilityLabel("Preview sound")
        }
    }

    /// Capture the next key chord (must include ⌘, ⌥ or ⌃) as the summon shortcut.
    private func record() {
        recording = true
        recorder = NSEvent.addLocalMonitorForEvents(matching: .keyDown) { e in
            let mods = HotKey.carbonModifiers(e.modifierFlags)
            if e.keyCode == 53 { stop(); return nil } // Esc cancels
            guard e.modifierFlags.intersection([.command, .option, .control]).isEmpty == false else { return nil }
            HotKey.shared.set(keyCode: UInt32(e.keyCode), modifiers: mods)
            hotKey = HotKey.shared.display
            stop()
            return nil
        }
    }

    private func stop() {
        recording = false
        if let r = recorder { NSEvent.removeMonitor(r) }
        recorder = nil
    }
}
