import AppKit
import SwiftUI

// MARK: - Chat model (mirrors island-core's chat.rs JSON)

struct ChatInfo: Decodable, Equatable, Identifiable {
    var id: Int
    var agent: String
    var cwd: String
    var title: String
    /// "running" | "idle" | "failed"
    var status: String
    var needsInput: Bool?
    var sessionId: String?
    var error: String?
    var handoff: ChatHandoff?
    var handoffError: String?
    var settings: TurnSettings?
    /// A history view of a session the island didn't start (its row as first opened); nil for island chats.
    var session: SessionInfo?
}

struct ChatEntry: Decodable, Equatable, Identifiable {
    var index: Int
    /// "user" | "assistant" | "tool" | "error" | "notice"
    var kind: String
    var text: String
    var name: String
    var input: String
    var output: String
    /// Tool rows: "running" | "done" | "error"
    var status: String
    /// Shell rows: the whole command; `input` is only its one-line summary.
    var command: String
    /// What changed since the last turn, e.g. "Opus 5.5 · High"; empty when nothing did.
    var caption: String
    /// User rows: how many images went with the message.
    var images: Int
    /// Edit/MultiEdit/Write rows: lines the change adds and removes.
    var added: Int
    var removed: Int
    /// Delegation rows: the delegated task as the provider reported it. Nil for every other tool.
    var task: ChatTask?
    var id: Int { index }
}

/// Mirrors island-core's `Delegation`.
struct ChatTask: Decodable, Equatable {
    var title: String
    /// The subagent type or agent path the provider named; may be empty.
    var agent: String
    var prompt: String
    /// "running" | "launched" | "completed" | "failed" | "interrupted"
    var state: String
    var result: String
}

extension ChatEntry: ChatRowSource {
    var rowIndex: Int { index }
    /// Claude's Bash and Codex's shell. A running, failed or approval-pending call stays a row of its own.
    var rowRole: ChatRowRole {
        kind == "tool" && task == nil && status == "done" && (name == "Bash" || name == "shell") ? .command : .other
    }
}

/// An AskUserQuestion the agent is waiting on (the tool's own input shape).
struct ChatQuestionSet: Decodable, Equatable {
    struct Option: Decodable, Equatable { var label: String; var description: String? }
    struct Item: Decodable, Equatable {
        var question: String
        var header: String?
        var multiSelect: Bool?
        var options: [Option]
    }
    var questions: [Item]
}

/// A pasted or uploaded image, already shrunk and encoded for the agent.
struct ChatImage: Identifiable, Equatable {
    let id = UUID()
    let thumb: NSImage
    let mediaType = "image/png"
    let data: String

    static let limit = 5
    private static let maxSide: CGFloat = 1568

    /// Decode any image data, shrink its longest side to what the model reads, and re-encode as PNG.
    static func make(_ raw: Data) -> ChatImage? {
        guard let src = NSBitmapImageRep(data: raw) else { return nil }
        var w = CGFloat(src.pixelsWide), h = CGFloat(src.pixelsHigh)
        let k = min(1, maxSide / max(w, h))
        w = max(1, (w * k).rounded()); h = max(1, (h * k).rounded())
        guard let ctx = CGContext(data: nil, width: Int(w), height: Int(h), bitsPerComponent: 8, bytesPerRow: 0,
                                  space: CGColorSpaceCreateDeviceRGB(), bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue),
              let cg = src.cgImage else { return nil }
        ctx.interpolationQuality = .high
        ctx.draw(cg, in: CGRect(x: 0, y: 0, width: w, height: h))
        guard let out = ctx.makeImage(),
              let png = NSBitmapImageRep(cgImage: out).representation(using: .png, properties: [:]) else { return nil }
        return ChatImage(thumb: NSImage(cgImage: out, size: NSSize(width: w, height: h)), data: png.base64EncodedString())
    }

    /// Images on a pasteboard: image files copied in Finder, else raw image data (a screenshot).
    static func from(_ pb: NSPasteboard) -> [ChatImage] {
        let urls = (pb.readObjects(forClasses: [NSURL.self], options: [.urlReadingFileURLsOnly: true]) as? [URL]) ?? []
        let files = urls.compactMap { try? Data(contentsOf: $0) }.compactMap(make)
        if !files.isEmpty { return files }
        // A text copy from a word processor can carry a TIFF preview; only an image-only pasteboard is an image.
        guard pb.string(forType: .string) == nil else { return [] }
        let raw = pb.data(forType: .png) ?? pb.data(forType: .tiff)
        return raw.flatMap(make).map { [$0] } ?? []
    }
}

struct ChatPermission: Decodable, Equatable { var requestId: String; var tool: String; var detail: String }

struct ChatPlan: Decodable, Equatable, Identifiable {
    var version: Int
    var markdown: String
    var status: String
    var entryIndex: Int?
    var error: String?
    var id: Int { version }
}

struct QueuedChatMessage: Decodable, Equatable, Identifiable {
    let id: Int
    let preview: String
    let imageCount: Int
    let sending: Bool
}

struct ChatTranscript: Decodable {
    var plans: [ChatPlan]?
    var approval: ChatPermission?
    var settings: TurnSettings?
    var status: String
    var error: String?
    var sessionId: String?
    var rev: Int
    var entries: [ChatEntry]
    var handoff: ChatHandoff?
    var handoffError: String?
    var question: ChatQuestionSet?
    var queuedMessages: [QueuedChatMessage]?
    var queuePaused: Bool?
    var canSteer: Bool?
    var steerError: String?
    /// Plans, question, approval and the queue are left out when they match the requested revision.
    var metaRevision: String?
}

private struct ChatListReply: Decodable {
    var revision: String
    var chats: [ChatInfo]
}

/// One turn's choices; nil is Default (no flag, the CLI's own config). Mirrors chat.rs `Settings`.
struct TurnSettings: Codable, Equatable {
    var model: String?
    var effort: String?
    /// Claude permission mode or Codex sandbox; Codex treats nil as workspace-write.
    var mode: String?
    var fast = false
    /// The model's display name, for chips and captions.
    var name: String?
    /// Claude Ultracode; optional so choices saved before it existed still decode (nil is off).
    var ultracode: Bool?

    var isUltracode: Bool { ultracode == true }

    var dict: [String: Any] {
        (try? JSONSerialization.jsonObject(with: JSONEncoder().encode(self))) as? [String: Any] ?? [:]
    }
}

struct ModelOption: Decodable, Equatable, Identifiable {
    var id: String
    var name: String
    var efforts: [String]
    var auto: Bool
    var fast: Bool
    /// The newest of its family; older pinned versions sit in a submenu.
    var latest = true
    /// Claude: Ultracode can take effect with this model (the CLI's own `ultracodeAvailable`).
    var ultracode = false
    /// What the CLI says the model is for; nil or empty when it says nothing.
    var description: String?
}

struct AgentOptions: Decodable, Equatable {
    var models: [ModelOption]
    /// The modes the installed CLI accepts and an island chat can run, in the CLI's order. Empty when
    /// its help didn't list them (or before the first fetch): the island's own list stands in.
    var modes: [String]?
    /// The installed CLI's version, as of the last fetch.
    var version: String?
    var error: String?
    var loading: Bool
    /// Seconds since the core last read these lists; nil before the first successful read.
    var checked: Int?
    /// When the lists were read, worked out from `checked` as the reply lands, so an open picker's
    /// "checked … ago" keeps counting.
    var checkedAt: Date?

    private enum CodingKeys: String, CodingKey { case models, modes, version, error, loading, checked }
}

struct ModeInfo: Equatable, Identifiable {
    let id: String
    let name: String
    let icon: String
    /// One line on what the mode lets the agent do.
    let detail: String
}

enum TurnLabels {
    // ponytail: names mirror Settings::caption in chat.rs; keep both in step.
    private static let known: [String: ModeInfo] = Dictionary(uniqueKeysWithValues: [
        ModeInfo(id: "plan", name: "Plan", icon: "list.bullet.clipboard", detail: "Writes a plan to review; changes nothing"),
        ModeInfo(id: "acceptEdits", name: "Accept edits", icon: "pencil", detail: "Edits files without asking"),
        ModeInfo(id: "auto", name: "Auto", icon: "wand.and.stars", detail: "Runs what a safety check approves"),
        ModeInfo(id: "bypassPermissions", name: "Bypass permissions", icon: "exclamationmark.triangle", detail: "Runs every tool without asking"),
        ModeInfo(id: "read-only", name: "Read-only", icon: "eye", detail: "Reads files; changes nothing"),
        ModeInfo(id: "workspace-write", name: "Workspace write", icon: "folder", detail: "Edits inside the working folder"),
        ModeInfo(id: "danger-full-access", name: "Full access", icon: "exclamationmark.triangle", detail: "No sandbox: any file, any network"),
    ].map { ($0.id, $0) })

    /// What the island offers when the CLI's help didn't list its modes.
    private static let fallback = [
        "claude": ["plan", "acceptEdits", "auto", "bypassPermissions"],
        "codex": ["read-only", "workspace-write", "danger-full-access"],
    ]

    /// Claude's "no flag": whatever the user's own Claude Code settings choose.
    static let claudeDefault = ModeInfo(id: "", name: "Default", icon: "gearshape", detail: "Your Claude Code setting")

    /// A mode by id. One the island hasn't met yet (a CLI release added it) still gets a readable name:
    /// "dontAsk" reads "Dont ask", "full-auto" "Full auto", "autoQA" "Auto QA".
    static func mode(_ id: String) -> ModeInfo {
        if id.isEmpty { return claudeDefault }
        if let m = known[id] { return m }
        var words = ""
        var previous: Character?
        for c in id {
            if c == "-" || c == "_" {
                words += " "
            } else if c.isUppercase, previous?.isLowercase == true {
                words += " " + String(c)
            } else {
                words.append(c)
            }
            previous = c
        }
        // A lone capital starting a word reads lowercase ("Dont ask"); an acronym keeps its capitals.
        words = words.split(separator: " ").map { w in
            w.count > 1 && w.dropFirst().allSatisfy(\.isLowercase) ? w.lowercased() : String(w)
        }.joined(separator: " ")
        let name = words.prefix(1).uppercased() + words.dropFirst()
        return ModeInfo(id: id, name: name, icon: "circle.dashed", detail: "New in this version")
    }

    /// The modes to offer, in the installed CLI's order; Claude's list starts with Default.
    static func modes(_ agent: String, live: [String]?) -> [ModeInfo] {
        let ids = (live?.isEmpty == false ? live : nil) ?? fallback[agent == "codex" ? "codex" : "claude"] ?? []
        return (agent == "codex" ? [] : [claudeDefault]) + ids.map(mode)
    }

    /// "checked just now", "checked 4 min ago": how fresh the lists are.
    static func checked(_ at: Date?, now: Date) -> String? {
        guard let at else { return nil }
        let s = max(0, Int(now.timeIntervalSince(at)))
        switch s {
        case ..<60: return "checked just now"
        case ..<3600: return "checked \(s / 60) min ago"
        default: return "checked \(s / 3600) h ago"
        }
    }

    // ponytail: mirrors Settings::caption in chat.rs; keep both in step.
    static func effort(_ e: String) -> String { e == "xhigh" ? "Extra high" : e.prefix(1).uppercased() + e.dropFirst() }

    /// Effort levels, lowest first, so snapping can step down.
    static let order = ["minimal", "low", "medium", "high", "xhigh", "max", "ultra"]
    static func rank(_ e: String) -> Int { order.firstIndex(of: e) ?? order.count }
}

extension TurnSettings {
    /// Levels the chosen model accepts. With Default model the island can't know which model the
    /// config picks, so it offers every level the CLI's models know.
    // ponytail: a Default model with a level its configured model lacks fails that turn with the CLI's own error.
    func effortLevels(in options: AgentOptions?) -> [String] {
        let models = options?.models ?? []
        if let id = model, let m = models.first(where: { $0.id == id }) { return m.efforts }
        return Array(Set(models.flatMap(\.efforts))).sorted { TurnLabels.rank($0) < TurnLabels.rank($1) }
    }

    /// Fit these choices to what the CLI lists: an unlisted model goes back to Default, effort snaps
    /// down to the highest supported level, and Auto or Fast drop when the model lacks them.
    /// An empty list (still loading, or the CLI failed) keeps the choices as they are.
    func fitted(to options: AgentOptions?, agent: String) -> TurnSettings {
        guard let options, !options.models.isEmpty else { return self }
        var s = self
        let m = s.model.flatMap { id in options.models.first { $0.id == id } }
        if m == nil { s.model = nil }
        s.name = m?.name
        let levels = s.effortLevels(in: options)
        if let e = s.effort, !levels.contains(e) {
            s.effort = levels.last { TurnLabels.rank($0) < TurnLabels.rank(e) }
        }
        // A mode the installed CLI no longer offers goes back to the default.
        if let mode = s.mode, let live = options.modes, !live.isEmpty, !live.contains(mode) { s.mode = nil }
        if agent == "claude" {
            if s.mode == "auto", let m, !m.auto { s.mode = nil }
            if s.fast, !(m?.fast ?? false) { s.fast = false }
            if s.isUltracode, !(m?.ultracode ?? false) { s.ultracode = nil }
        } else {
            s.fast = false
            s.ultracode = nil
            if s.mode == "workspace-write" { s.mode = nil } // Codex's default
        }
        return s
    }

    #if DEBUG
    /// Assert-based check of the fitting rules; runs once at launch in Debug builds.
    static func selfCheck() {
        let opts = AgentOptions(models: [
            ModelOption(id: "opus", name: "Opus 5.5", efforts: ["low", "medium", "high", "xhigh", "max"], auto: true, fast: true, ultracode: true),
            ModelOption(id: "old", name: "Opus 4.6", efforts: ["low", "medium", "high", "max"], auto: false, fast: false),
        ], error: nil, loading: false)
        var s = TurnSettings(model: "old", effort: "xhigh", mode: "auto", fast: true)
        s = s.fitted(to: opts, agent: "claude")
        assert(s.effort == "high" && s.mode == nil && !s.fast && s.name == "Opus 4.6", "snap down, drop auto and fast")
        assert(TurnSettings(model: "gone").fitted(to: opts, agent: "claude").model == nil, "unlisted model goes to Default")
        let loading = AgentOptions(models: [], error: nil, loading: true)
        assert(TurnSettings(model: "gone").fitted(to: loading, agent: "claude").model == "gone", "an empty list keeps choices")
        assert(TurnSettings(fast: true).fitted(to: opts, agent: "codex").fast == false, "fast never reaches Codex")
        assert(TurnSettings(model: "opus", ultracode: true).fitted(to: opts, agent: "claude").isUltracode, "Ultracode stays where available")
        assert(!TurnSettings(model: "old", ultracode: true).fitted(to: opts, agent: "claude").isUltracode, "and drops where it isn't")
        var live = opts
        live.modes = ["plan", "acceptEdits"]
        assert(TurnSettings(mode: "bypassPermissions").fitted(to: live, agent: "claude").mode == nil, "a mode the CLI dropped resets")
        assert(TurnSettings(mode: "plan").fitted(to: live, agent: "claude").mode == "plan", "a listed mode stays")
        assert(TurnLabels.mode("dontAsk").name == "Dont ask" && TurnLabels.mode("full-auto").name == "Full auto", "unknown modes read")
        assert(TurnLabels.mode("autoQA").name == "Auto QA", "acronyms keep their capitals")
        assert(TurnLabels.modes("claude", live: nil).first?.id == "", "Claude starts with Default")
    }
    #endif
}

/// A reply split into prose and fenced code, so code gets a monospaced block with a Copy button.
enum ChatBlock: Equatable {
    case prose(String)
    case code(lang: String, body: String)

    /// An unclosed fence (the reply is still streaming) renders as code already.
    static func parse(_ text: String) -> [ChatBlock] {
        var blocks: [ChatBlock] = []
        var prose: [Substring] = []
        var code: [Substring] = []
        var lang: String?
        func flushProse() {
            let s = prose.joined(separator: "\n").trimmingCharacters(in: .whitespacesAndNewlines)
            if !s.isEmpty { blocks.append(.prose(s)) }
            prose = []
        }
        for line in text.split(separator: "\n", omittingEmptySubsequences: false) {
            let t = line.trimmingCharacters(in: .whitespaces)
            if t.hasPrefix("```") {
                if let l = lang {
                    blocks.append(.code(lang: l, body: code.joined(separator: "\n")))
                    code = []
                    lang = nil
                } else {
                    flushProse()
                    lang = String(t.dropFirst(3)).trimmingCharacters(in: .whitespaces)
                }
            } else if lang != nil {
                code.append(line)
            } else {
                prose.append(line)
            }
        }
        if let l = lang { blocks.append(.code(lang: l, body: code.joined(separator: "\n"))) }
        flushProse()
        return blocks
    }
}

// MARK: - Model

enum Screen: Equatable { case list, compose, chat }

extension PanelModel {
    static let listWidth: CGFloat = 440
    static let chatWidth: CGFloat = 640
    static let chatHeight: CGFloat = 560

    /// Panel width: the list and new-chat screen, or the wider conversation.
    var width: CGFloat { chat != nil || planReader != nil ? Self.chatWidth : Self.listWidth }

    /// With no sessions and no chats there is nothing to list, so the new-chat screen is the home screen.
    var hasHistory: Bool { !snapshot.sessions.isEmpty || !chats.isEmpty }
    var hasSessionList: Bool { hasHistory || keepsSessionList }

    var screen: Screen {
        if chat != nil { return .chat }
        return composing || !hasSessionList ? .compose : .list
    }

    var canGoBack: Bool {
        planReader != nil || chat != nil || (composing && hasSessionList) ||
            (screen == .list && listRoute != .activity)
    }

    /// Slide to another screen: the direction is set first, then the change lands on the next turn
    /// of the run loop, so the outgoing screen's removal transition already knows which way to leave.
    func navigate(forward: Bool, _ change: @escaping () -> Void) {
        navForward = forward
        // An error belongs to the screen it came from; none carries over to the next.
        DispatchQueue.main.async { [self] in composeError = nil; change() }
    }

    func openCompose() {
        navigate(forward: true) { [self] in
            loadOptions(refresh: true)
            composeError = nil
            composing = true
        }
    }

    func goBack() {
        if planReader != nil { planReader = nil; return }
        if chat != nil {
            closeChat()
        } else if composing {
            navigate(forward: false) { [self] in composing = false }
        } else if listRoute != .activity {
            leaveListRoute()
        }
    }

    /// Claude Code or Codex, remembered.
    var composerAgent: String {
        get { UserDefaults.standard.string(forKey: "composerAgent") ?? "claude" }
        set { UserDefaults.standard.set(newValue, forKey: "composerAgent"); objectWillChange.send() }
    }

    /// The folder a new chat starts in: the one you picked, else the most recent session's, else home.
    var composerDir: String {
        let fm = FileManager.default
        if let d = UserDefaults.standard.string(forKey: "composerDir"), fm.fileExists(atPath: d) { return d }
        if let s = snapshot.sessions.max(by: { $0.since < $1.since }), fm.fileExists(atPath: s.cwd) { return s.cwd }
        return NSHomeDirectory()
    }

    var composerDirName: String {
        let d = composerDir
        return d == NSHomeDirectory() ? "~" : (d as NSString).lastPathComponent
    }

    private func remembered(_ agent: String) -> TurnSettings {
        guard let d = UserDefaults.standard.data(forKey: "composerSettings.\(agent)"),
              let s = try? JSONDecoder().decode(TurnSettings.self, from: d) else { return TurnSettings() }
        return s
    }

    /// The choices for the new-chat composer, or for the open chat's next turn.
    func settings(reply: Bool) -> TurnSettings {
        let agent = reply ? (chat?.agent ?? composerAgent) : composerAgent
        let s = reply ? (replySettings ?? chat?.settings ?? remembered(agent)) : remembered(agent)
        return s.fitted(to: options[agent], agent: agent)
    }

    /// A change in either composer is also remembered as that agent's choice for new chats.
    func setSettings(_ s: TurnSettings, reply: Bool) {
        let agent = reply ? (chat?.agent ?? composerAgent) : composerAgent
        let f = s.fitted(to: options[agent], agent: agent)
        if let d = try? JSONEncoder().encode(f) { UserDefaults.standard.set(d, forKey: "composerSettings.\(agent)") }
        if reply { replySettings = f }
        objectWillChange.send()
    }

    private static let optionsQueue = DispatchQueue(label: "island.options", qos: .userInitiated)

    /// Pull the model menus; the core refetches in the background when asked and an hour has passed.
    /// The model menus come from the core off the main thread, so opening a chat or the composer never waits on them.
    func loadOptions(refresh: Bool, force: Bool = false) {
        // One serial queue, so replies land in the order they were asked for.
        Self.optionsQueue.async { [weak self] in
            var o = try? CoreBridge.shared.call(["op": "chatOptions", "refresh": refresh, "force": force], as: [String: AgentOptions].self)
            for (agent, opts) in o ?? [:] {
                // Whole seconds, so a reply that changed nothing compares equal and doesn't redraw.
                o?[agent]?.checkedAt = opts.checked.map { Date(timeIntervalSince1970: (Date().timeIntervalSince1970 - Double($0)).rounded()) }
            }
            DispatchQueue.main.async {
                guard let self, let o else { return }
                if o != self.options { self.options = o }
                if o.values.contains(where: \.loading) {
                    DispatchQueue.main.asyncAfter(deadline: .now() + 1) { [weak self] in self?.loadOptions(refresh: false) }
                }
            }
        }
    }

    func loadSlashCommands(agent: String, cwd: String) {
        struct Reply: Decodable { var commands: [String] }
        let commands = (try? CoreBridge.shared.call(["op": "chatCommands", "agent": agent, "cwd": cwd], as: Reply.self))?.commands ?? []
        if commands != slashCommands { slashCommands = commands }
    }

    func chooseComposerDir() {
        let p = NSOpenPanel()
        p.canChooseDirectories = true
        p.canChooseFiles = false
        p.directoryURL = URL(fileURLWithPath: composerDir)
        p.prompt = "Choose"
        if runChooser(p), let u = p.url {
            UserDefaults.standard.set(u.path, forKey: "composerDir")
            objectWillChange.send()
        }
    }

    func chatFor(_ s: SessionInfo) -> ChatInfo? { chats.first { $0.agent == s.agent && $0.sessionId == s.id } }

    func openListEntry(_ entry: SessionList.Entry) {
        if listRoute == .search { searchSelection = entry.id }
        openChat { [self] in
            if let key = entry.session, let session = snapshot.sessions.first(where: { $0.key == key }) {
                return resolveSessionTap(session)
            }
            // A saved chat may have acquired a session ID since the last list poll.
            refreshChats()
            return chats.first { chat in
                if let id = entry.savedID, chat.id == id { return true }
                guard let key = entry.session else { return false }
                return chat.agent == key.agent && chat.sessionId == key.id
            }
        }
    }

    /// A session row opens its chat, else its history from the agent's transcript; with neither it opens
    /// the plan or jumps to the terminal.
    func tap(_ s: SessionInfo) {
        openChat { [self] in
            if let session = snapshot.sessions.first(where: { $0.key == s.key }) { return resolveSessionTap(session) }
            refreshChats()
            return chatFor(s)
        }
    }

    private func resolveSessionTap(_ session: SessionInfo) -> ChatInfo? {
        // The chat list is only polled while open, so a just-started chat may not be linked to its row yet.
        if chatFor(session) == nil { refreshChats() }
        if let chat = chatFor(session) {
            acknowledgeCompletion(session)
            return chat
        }
        guard let path = session.transcriptPath,
              let history = try? CoreBridge.shared.call(["op": "chatHistory", "agent": session.agent, "cwd": session.cwd,
                                                         "sessionId": session.id, "path": path], as: ChatStarted.self) else {
            if session.hasPlan {
                acknowledgeCompletion(session)
                openSessionPlan(session)
            } else {
                onJump(session)
            }
            return nil
        }
        acknowledgeCompletion(session)
        return ChatInfo(id: history.id, agent: session.agent, cwd: session.cwd, title: session.project, status: "idle",
                        sessionId: session.id, session: session)
    }

    /// The agent is working: this chat's own turn, or the history's session in its terminal or app.
    var working: Bool {
        chatStatus == "running" || [.working, .needsInput].contains(historySession?.state)
    }

    /// The open history's session as the hooks report it now (as first opened once it has left the list).
    var historySession: SessionInfo? {
        chat?.session.map { s in snapshot.sessions.first { $0.id == s.id && $0.agent == s.agent } ?? s }
    }

    /// A session the island didn't start takes replies only once its own process is gone, so a terminal
    /// still open on it never forks; desktop apps keep theirs, so never there.
    var canReply: Bool {
        guard !loadingChat else { return false }
        guard let s = historySession, chatStatus != "running" else { return true }
        if s.isDesktop { return false }
        if [.ended, .stale].contains(s.state) { return true }
        guard let pid = s.pid else { return false }
        return kill(pid, 0) != 0 && errno == ESRCH
    }

    func openChat(_ c: ChatInfo) {
        openChat { c }
    }

    private func openChat(resolving resolve: @escaping () -> ChatInfo?) {
        navigate(forward: true) { [self] in
            // Resolve the history ID in the same turn that displays it. An earlier load may be cleaning up.
            guard isOpen, chat == nil, let c = Perf.measure("resolve-chat", resolve) else { return }
            entries = []
            shownEntries = Self.entryPage
            followingLatest = true
            plans = []
            planReader = nil
            planFeedback = ""
            planError = nil
            rev = 0
            transcriptMeta = ""
            chatStatus = c.status
            queuedMessages = []
            chatQueuePaused = false
            canSteerChat = false
            chatSteerError = nil
            chatError = nil
            disconnected = false
            composeError = nil
            replySettings = nil
            chatQuestion = nil
            chatApproval = nil
            questionPicks = [:]
            images = []
            loadingChat = true
            chat = c
            loadInitialTranscript(c)
            startPolling()
        }
    }

    /// Back to the session list; not animated when the panel is collapsing.
    func closeChat(animated: Bool = true) {
        let change = { [self] in
            // The initial read owns the history until it finishes.
            if let c = chat, c.session != nil, !initialChatLoads.contains(c.id) { discardHistory(c.id) }
            loadingChat = false
            chat = nil
            queuedMessages = []
            chatQueuePaused = false
            canSteerChat = false
            chatSteerError = nil
            replySettings = nil
            chatQuestion = nil
            images = []
            entries = []
            composeError = nil
            composing = false
            disconnected = false
            confirmingDelete = nil
            refreshChats()
        }
        if animated { navigate(forward: false, change) } else { change() }
    }

    /// Touch the folder from this app first: macOS asks "allow access to this folder?" on the first read, and the
    /// agent we spawn would otherwise stall silently behind that prompt. If the read blocks, the island steps
    /// down below the prompt (`accessPrompt`) so it can be answered.
    private func withFolderAccess(_ dir: String, _ proceed: @escaping () -> Void) {
        guard !checkingAccess else { return }
        checkingAccess = true
        var done = false
        let (screen0, chat0) = (screen, chat?.id)
        DispatchQueue.global().async {
            _ = try? FileManager.default.contentsOfDirectory(atPath: dir)
            DispatchQueue.main.async { [self] in
                done = true
                checkingAccess = false
                accessPrompt = nil
                composeError = nil
                // Skip if you went back or opened another chat while the prompt was up.
                if screen == screen0 && chat?.id == chat0 { proceed() }
            }
        }
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.4) { [self] in
            guard !done else { return }
            accessPrompt = dir
            composeError = "Waiting for you to allow access to \((dir as NSString).lastPathComponent) in the macOS prompt. Full Disk Access in System Settings stops these for good."
        }
    }

    /// Agents run as this app's children, so every protected folder they touch (Desktop, Downloads, …) asks
    /// macOS for Agent Island. Full Disk Access answers all of those once; it can't be requested, only granted
    /// in System Settings, so the list offers it until it's on or you say not now.
    func checkDiskAccess() {
        // The user's TCC database opens only with Full Disk Access, and trying never shows a prompt.
        let db = NSHomeDirectory() + "/Library/Application Support/com.apple.TCC/TCC.db"
        let has = FileHandle(forReadingAtPath: db) != nil
        let show = !has && !UserDefaults.standard.bool(forKey: "diskAccessDismissed")
        if needsDiskAccess != show { needsDiskAccess = show }
    }

    func openDiskAccessSettings() {
        NSWorkspace.shared.open(URL(string: "x-apple.systempreferences:com.apple.preference.security?Privacy_AllFiles")!)
    }

    func dismissDiskAccess() {
        UserDefaults.standard.set(true, forKey: "diskAccessDismissed")
        needsDiskAccess = false
    }

    /// Start a new chat from the composer.
    func startChat() {
        let text = draft.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !text.isEmpty || !images.isEmpty else { return }
        withFolderAccess(composerDir) { [self] in beginChat(text) }
    }

    private func beginChat(_ text: String) {
        do {
            let r = try CoreBridge.shared.call(["op": "chatStart", "agent": composerAgent, "cwd": composerDir, "text": text, "images": imagePayload, "settings": settings(reply: false).dict], as: ChatStarted.self)
            draft = ""
            images = []
            composeError = nil
            refreshChats()
            if let c = chats.first(where: { $0.id == r.id }) { openChat(c) }
        } catch {
            composeError = error.localizedDescription
        }
    }

    /// Send the draft, or queue it if the core is still running a turn.
    func sendChat() {
        let text = draft.trimmingCharacters(in: .whitespacesAndNewlines)
        guard let c = chat, c.handoff == nil, canReply, !checkingAccess, !text.isEmpty || !images.isEmpty else { return }
        let submittedImages = images
        let payload = imagePayload
        let turnSettings = settings(reply: true).dict
        let send = { [self] in
            do {
                _ = try CoreBridge.shared.call(["op": "chatSubmit", "id": c.id, "text": text, "images": payload, "settings": turnSettings])
                draft = ""
                images.removeAll { submittedImages.contains($0) }
                composeError = nil
                pollChat()
            } catch {
                composeError = error.localizedDescription
            }
        }
        // A running turn already passed the folder check. Queue its follow-up immediately.
        if chatStatus == "running" { send() } else { withFolderAccess(c.cwd, send) }
    }

    func removeQueuedMessage(_ message: QueuedChatMessage) {
        updateQueuedMessage(message, op: "chatQueueRemove")
    }

    func sendQueuedMessage(_ message: QueuedChatMessage) {
        updateQueuedMessage(message, op: "chatQueueSend")
    }

    private func updateQueuedMessage(_ message: QueuedChatMessage, op: String) {
        guard let c = chat else { return }
        do {
            _ = try CoreBridge.shared.call(["op": op, "id": c.id, "messageId": message.id])
            composeError = nil
        } catch {
            composeError = error.localizedDescription
        }
        pollChat()
    }

    var imagePayload: [[String: String]] { images.map { ["mediaType": $0.mediaType, "data": $0.data] } }

    func attach(_ new: [ChatImage]) {
        images = Array((images + new).prefix(ChatImage.limit))
    }

    func attachFiles(_ urls: [URL]) {
        attach(urls.compactMap { try? Data(contentsOf: $0) }.compactMap(ChatImage.make))
    }

    func chooseImages() {
        let p = NSOpenPanel()
        p.allowedContentTypes = [.image]
        p.allowsMultipleSelection = true
        p.prompt = "Attach"
        if runChooser(p) { attachFiles(p.urls) }
    }

    /// Run a file chooser in front of the island. While it's open the island steps down below it and
    /// stays open, so you come back to the composer (and your draft) when the chooser closes.
    func runChooser(_ p: NSOpenPanel) -> Bool {
        choosingFile = true
        defer { choosingFile = false }
        // The panel never activates the app; borrow focus for the dialog only.
        NSApp.activate(ignoringOtherApps: true)
        return p.runModal() == .OK
    }

    /// Answer the agent's open question (`nil` declines it).
    func answerChat(_ answers: [String: String]?) {
        guard let c = chat else { return }
        var req: [String: Any] = ["op": "chatAnswer", "id": c.id]
        if let answers { req["answers"] = answers }
        do {
            _ = try CoreBridge.shared.call(req)
            chatQuestion = nil
            chatApproval = nil
            questionPicks = [:]
        } catch {
            composeError = error.localizedDescription
        }
    }

    /// After a failed turn: send the last message again.
    func retryChat() {
        guard let c = chat, c.handoff == nil, canReply, let last = entries.last(where: { $0.kind == "user" }) else { return }
        // ponytail: retry resends the text only; images aren't kept.
        guard !last.text.isEmpty else { composeError = "Attach the image again and send it as a new message."; return }
        do {
            _ = try CoreBridge.shared.call(["op": "chatSend", "id": c.id, "text": last.text, "settings": settings(reply: true).dict])
            chatStatus = "running"
            pollChat()
        } catch {
            composeError = error.localizedDescription
        }
    }

    /// Sign the CLI back in through the browser; core then resends the turn that failed.
    func signIn() {
        guard let c = chat, chatStatus != "running" else { return }
        do {
            _ = try CoreBridge.shared.call(["op": "chatLogin", "id": c.id])
            chatStatus = "running"
            pollChat()
        } catch {
            composeError = error.localizedDescription
        }
    }

    /// Remove a chat made here (stopping it if it is running).
    func deleteChat(_ c: ChatInfo) {
        _ = try? CoreBridge.shared.call(["op": "chatDelete", "id": c.id])
        withAnimation(Motion.quick) {
            confirmingDelete = nil
            if chat?.id == c.id {
                // Not through navigate(): the poll must never see this chat open after it is gone.
                navForward = false
                chat = nil
                entries = []
                composing = false
                disconnected = false
            }
            chats.removeAll { $0.id == c.id }
        }
        refreshChats()
    }

    func stopChat() {
        guard let c = chat else { return }
        _ = try? CoreBridge.shared.call(["op": "chatStop", "id": c.id])
    }

    func refreshChats() {
        // The core answers null when the list is the one we already hold.
        if let reply = try? CoreBridge.shared.call(["op": "chatList", "revision": chatListRevision], as: ChatListReply?.self) {
            chatListRevision = reply.revision
            let list = reply.chats
            for c in list {
                if let session = c.sessionId { SessionTitles.shared.link(temporary: "chat:\(c.id)", session: "\(c.agent):\(session)") }
            }
            if list != chats { chats = list }
            if let c = chat, let updated = list.first(where: { $0.id == c.id }) {
                if chat?.handoff != updated.handoff { chat?.handoff = updated.handoff }
                if chat?.handoffError != updated.handoffError { chat?.handoffError = updated.handoffError }
                if chat?.settings != updated.settings { chat?.settings = updated.settings }
            }
        }
    }

    private func discardHistory(_ id: Int) {
        _ = try? CoreBridge.shared.call(["op": "chatDiscardHistory", "id": id])
    }

    private func loadInitialTranscript(_ c: ChatInfo) {
        guard initialChatLoads.insert(c.id).inserted else { return }
        DispatchQueue.global(qos: .userInitiated).async { [self] in
            let transcript = try? CoreBridge.shared.call(["op": "transcript", "id": c.id, "since": 0], as: ChatTranscript.self)
            DispatchQueue.main.async { [self] in
                initialChatLoads.remove(c.id)
                guard chat?.id == c.id else {
                    if c.session != nil { discardHistory(c.id) }
                    return
                }
                guard let transcript else {
                    if !disconnected { disconnected = true }
                    return
                }
                Perf.measure("apply-initial") { applyTranscript(transcript, to: c) }
                loadingChat = false
                Perf.measure("load-options") { loadOptions(refresh: true) }
            }
        }
    }

    func pollChat() {
        guard let c = chat else { return }
        if loadingChat {
            loadInitialTranscript(c)
            return
        }
        do {
            let t = try CoreBridge.shared.call(["op": "transcript", "id": c.id, "since": rev, "metaRevision": transcriptMeta], as: ChatTranscript.self)
            applyTranscript(t, to: c)
        } catch {
            disconnected = true
        }
    }

    private func applyTranscript(_ t: ChatTranscript, to c: ChatInfo) {
        if disconnected { disconnected = false }
        // Transcript metadata comes together, and only when it changes.
        if let incoming = t.plans {
            if chatApproval != t.approval { chatApproval = t.approval }
            if let next = incoming.last, next.status == "ready", (next.version > (plans.last?.version ?? 0) || plans.last?.status == "writing") { planFeedback = "" }
            if plans != incoming { plans = incoming }
            if chatQuestion != t.question { chatQuestion = t.question; questionPicks = [:] }
        }
        if let messages = t.queuedMessages, messages != queuedMessages { queuedMessages = messages }
        if let paused = t.queuePaused, paused != chatQueuePaused { chatQueuePaused = paused }
        if let canSteer = t.canSteer {
            if canSteerChat != canSteer { canSteerChat = canSteer }
            if chatSteerError != t.steerError { chatSteerError = t.steerError }
        }
        transcriptMeta = t.metaRevision ?? ""
        if chat?.settings != t.settings { chat?.settings = t.settings }
        if rev == 0 && entries.isEmpty {
            if !t.entries.isEmpty { entries = t.entries }
        } else {
            let before = entries.count
            for e in t.entries {
                if e.index < entries.count { entries[e.index] = e } else { entries.append(e) }
            }
            if !followingLatest && entries.count > shownEntries { shownEntries += entries.count - before }
        }
        rev = t.rev
        if chatStatus != t.status { chatStatus = t.status }
        if chatError != t.error { chatError = t.error }
        if let session = t.sessionId { SessionTitles.shared.link(temporary: "chat:\(c.id)", session: "\(c.agent):\(session)") }
        if chat?.sessionId != t.sessionId { chat?.sessionId = t.sessionId }
        if chat?.handoff != t.handoff { chat?.handoff = t.handoff }
        if chat?.handoffError != t.handoffError { chat?.handoffError = t.handoffError }
    }

    /// The core is pulled, never pushed: fast while a chat is on screen, slow for the row statuses.
    func startPolling() {
        guard pollTimer == nil else { return }
        // ponytail: fixed 80 ms pull while open; a core push channel if idle chats ever need to wake the UI.
        var tick = 0
        pollTimer = Timer.scheduledTimer(withTimeInterval: 0.08, repeats: true) { [weak self] _ in
            guard let self else { return }
            guard self.isOpen || self.chats.contains(where: { $0.handoff?.status == "queued" || $0.handoff?.status == "launching" }) else { self.stopPolling(); return }
            tick += 1
            if self.chat != nil {
                self.pollChat()
            }
            if tick % 12 == 0 {
                self.refreshChats()
                self.refreshCodexTitles()
                self.processHandoffs()
            }
        }
    }

    func requestHandoff(_ destination: HandoffDestination) {
        guard let c = chat else { return }
        if c.handoff?.status == "opened", c.handoffError == nil, let session = snapshot.sessions.first(where: {
            $0.id == c.sessionId && [.working, .idle, .needsInput].contains($0.state) && $0.terminal.bundleId == destination.bundleID
        }) {
            onJump(session)
            return
        }
        do {
            _ = try CoreBridge.shared.call(["op": "chatHandoff", "id": c.id, "target": destination.rawValue])
            composeError = nil
            refreshChats()
            startPolling()
            processHandoffs()
        } catch { composeError = error.localizedDescription }
    }

    func cancelHandoff() {
        guard let c = chat else { return }
        do {
            _ = try CoreBridge.shared.call(["op": "chatHandoffCancel", "id": c.id])
            refreshChats()
        } catch { composeError = error.localizedDescription }
    }

    /// A core claim is atomic across controllers; continue polling queued launches when collapsed.
    func processHandoffs() {
        guard let launches = try? CoreBridge.shared.call(["op": "chatHandoffClaim"], as: [HandoffLaunch].self) else { return }
        if !launches.isEmpty { refreshChats() }
        for launch in launches {
            HandoffLauncher.open(launch) { [weak self] error in
                var request: [String: Any] = ["op": "chatHandoffFinish", "id": launch.id, "token": launch.token]
                if let error { request["error"] = error }
                _ = try? CoreBridge.shared.call(request)
                self?.refreshChats()
                self?.pollChat()
            }
        }
    }

    func stopPolling() {
        pollTimer?.invalidate()
        pollTimer = nil
    }
}

private struct ChatStarted: Decodable { var id: Int }
