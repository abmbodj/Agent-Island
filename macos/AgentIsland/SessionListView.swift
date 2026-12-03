import SwiftUI

struct SessionListView: View {
    @ObservedObject var model: PanelModel
    @FocusState private var searchFocused: Bool
    /// Measured so the rows get whatever height the card, header and usage footer leave, and scroll past that.
    @State private var cardHeight: CGFloat = 0
    @State private var headerHeight: CGFloat = 0
    @State private var footerHeight: CGFloat = 0
    private static let activityPreview = 4
    private static let projectPreview = 3
    fileprivate static let listViewport = "session list viewport"

    var body: some View {
        TimelineView(.periodic(from: model.isOpen ? .now : .distantFuture, by: 1)) { ctx in
            // Panel padding is 4 top + 10 bottom. The card keeps its natural height (it bounds its own previews);
            // the rows get the rest, a page at a time, and always room for at least one row.
            let available = max(0, model.listHeightLimit - 14 - headerHeight - footerHeight)
            // A card that leaves less than one row hides the rows until it closes; the header still counts them.
            let room = available - cardHeight
            VStack(alignment: .leading, spacing: 0) {
                VStack(alignment: .leading, spacing: 0) {
                    CardArea(model: model)
                    DiskAccessBanner(model: model)
                }
                .onGeometryChange(for: CGFloat.self) { $0.size.height } action: { cardHeight = $0 }
                listHeader
                    .onGeometryChange(for: CGFloat.self) { $0.size.height } action: { headerHeight = $0 }
                if room >= ListLine.titleHeight + ListLine.rowHeight + 32 {
                    PagedRows(model: model, lines: lines(), room: room, now: ctx.date) { line in
                        render(line, now: ctx.date, viewport: room)
                    }
                }
                model.usageFooter(now: ctx.date)
                    .padding(.top, 6)
                    .onGeometryChange(for: CGFloat.self) { $0.size.height } action: { footerHeight = $0 }
            }
        }
        .staticDetailWhenReduced()
    }

    private var listHeader: some View {
        HStack(spacing: 4) {
            if model.listRoute != .activity {
                Button { model.leaveListRoute() } label: {
                    Image(systemName: "chevron.left")
                        .frame(width: 26, height: 26)
                }
                .buttonStyle(IslandButtonStyle(radius: Radius.chip))
                .accessibilityLabel("Back")
            }
            switch model.listRoute {
            case .activity:
                Text("Sessions").font(.system(size: 13, weight: .semibold))
                Text(activitySummary).foregroundStyle(secondary).monospacedDigit()
                    .padding(.leading, 4)
                    .contentTransition(.numericText())
            case .waiting:
                Text("Needs input (\(model.sessionList.waiting.count))").fontWeight(.semibold)
            case .running:
                Text("Running (\(model.sessionList.running.count))").fontWeight(.semibold)
            case .project(let id):
                let project = model.sessionList.groups.first { $0.id == id }?.project
                Text(project?.name ?? SessionList.Project(path: id).name).fontWeight(.semibold)
            case .archived:
                Text("Archived (\(model.sessionList.archived.count))").fontWeight(.semibold)
            case .search:
                TextField("Search chats and projects", text: $model.searchQuery)
                    .textFieldStyle(.plain)
                    .focused($searchFocused)
                    .onAppear { focusSearch() }
                    .onChange(of: model.summoned) { _, _ in focusSearch() }
                    .onChange(of: searchFocused) { _, focused in model.searchFieldFocused = focused }
                    .onDisappear { model.searchFieldFocused = false }
                    .accessibilityLabel("Search chats and projects")
            }
            if model.listRoute != .search {
                Spacer()
                Button { model.startSearch() } label: {
                    Image(systemName: "magnifyingglass").frame(width: 26, height: 26)
                }
                .buttonStyle(IslandButtonStyle(radius: Radius.chip))
                .accessibilityLabel("Search chats")
                .help("Search chats (⌘F)")
                if model.listRoute == .activity { NewChatButton(model: model) }
            }
        }
        .font(.system(size: 12))
        .foregroundStyle(Color(nsColor: Theme.ink))
        .frame(minHeight: 30)
        .padding(.horizontal, 8)
    }

    /// What is running at a glance; counts come from the same lists the rows below show.
    private var activitySummary: String {
        let list = model.sessionList
        let active = list.waiting.count + list.running.count
        var parts = [active == 0 ? "Nothing running" : "\(active) active"]
        if !list.waiting.isEmpty { parts.append("\(list.waiting.count) need\(list.waiting.count == 1 ? "s" : "") you") }
        return parts.joined(separator: " · ")
    }

    private func focusSearch() {
        DispatchQueue.main.async {
            searchFocused = model.summoned && model.screen == .list && model.listRoute == .search
        }
    }

    /// The current route as fixed-height lines, in reading order; `PagedRows` decides which fit.
    private func lines() -> [ListLine] {
        let list = model.sessionList
        var out: [ListLine] = []
        func entries(_ items: some Sequence<SessionList.Entry>, showProvider: Bool = false, finished: Bool = false, indented: Bool = false) {
            for entry in items {
                out.append(.entry(entry, height: entryHeight(entry), showProvider: showProvider, finished: finished, indented: indented))
                if let key = entry.session, model.openGroups.contains(key),
                   let session = model.snapshot.sessions.first(where: { $0.key == key }) {
                    out += session.subagents.map { .subagent($0, agent: session.agent, parent: key) }
                }
            }
        }
        switch model.listRoute {
        case .activity:
            if list.entries.isEmpty { out.append(.title("No tracked chats")) }
            if !list.waiting.isEmpty {
                out.append(.title("Needs input (\(list.waiting.count))"))
                entries(list.waiting.prefix(Self.activityPreview))
                if list.waiting.count > Self.activityPreview { out.append(.browse("View all \(list.waiting.count) waiting", .waiting)) }
            }
            if !list.running.isEmpty {
                out.append(.title("Running (\(list.running.count))"))
                entries(list.running.prefix(Self.activityPreview))
                if list.running.count > Self.activityPreview { out.append(.browse("View all \(list.running.count) running", .running)) }
            }
            if !list.finished.isEmpty {
                out.append(.title("Recently finished"))
                entries(list.finished, finished: true)
            }
            if !list.groups.isEmpty {
                out.append(.title("By project"))
                for group in list.groups {
                    out.append(.project(group))
                    if model.expandedProject == group.id {
                        entries(group.entries.prefix(Self.projectPreview), indented: true)
                        if group.entries.count > Self.projectPreview { out.append(.browse("Browse all \(group.entries.count)", .project(group.id))) }
                    }
                }
            }
            if !list.archived.isEmpty { out.append(.browse("Archived (\(list.archived.count))", .archived)) }
        case .waiting:
            if list.waiting.isEmpty { out.append(.title("No chats need input")) }
            entries(list.waiting)
        case .running:
            if list.running.isEmpty { out.append(.title("No running chats")) }
            entries(list.running)
        case .project(let id):
            let items = list.groups.first { $0.id == id }?.entries ?? []
            if items.isEmpty { out.append(.title("No chats in this project")) }
            entries(items)
        case .archived:
            entries(list.archived)
        case .search:
            if model.searchResults.isEmpty { out.append(.title("No matching chats")) }
            entries(model.searchResults, showProvider: true)
        }
        return out
    }

    /// Rows without a second line (finished, idle, a chat) are shorter; the pager uses these exact heights.
    private func entryHeight(_ entry: SessionList.Entry) -> CGFloat {
        if let id = entry.savedID, model.confirmingDelete == id { return ListLine.rowHeight }
        guard let key = entry.session, let session = model.snapshot.sessions.first(where: { $0.key == key }) else {
            return ListLine.shortRowHeight
        }
        return model.hint[session.id] != nil || RowStatus.detail(session, state: entry.state) != nil ? ListLine.rowHeight : ListLine.shortRowHeight
    }

    @ViewBuilder
    private func render(_ line: ListLine, now: Date, viewport: CGFloat) -> some View {
        switch line {
        case .title(let title): sectionTitle(title)
        case .entry(let entry, _, let showProvider, let finished, let indented):
            row(entry, now: now, showProvider: showProvider, completionViewport: finished ? viewport : nil)
                .padding(.leading, indented ? 12 : 0)
        case .subagent(let sub, let agent, _): SubagentRow(sub: sub, agent: agent, now: now)
        case .browse(let title, let route): browseButton(title) { model.listRoute = route }
        case .project(let group): projectRow(group)
        }
    }

    private func sectionTitle(_ title: String) -> some View {
        Text(title)
            .font(.system(size: 11, weight: .semibold))
            .foregroundStyle(Color(nsColor: Theme.secondary))
            .padding(.horizontal, 10)
            .padding(.top, 5)
            .accessibilityAddTraits(.isHeader)
    }

    private func browseButton(_ title: String, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            HStack(spacing: 5) {
                Text(title)
                Image(systemName: "chevron.right").font(.system(size: 9, weight: .semibold))
            }
            .font(.system(size: 12))
            .foregroundStyle(Color(nsColor: Theme.ink))
            .padding(.horizontal, 10)
            .frame(minHeight: 25)
            .contentShape(Rectangle())
        }
        .buttonStyle(IslandButtonStyle(radius: Radius.chip))
    }

    @ViewBuilder
    private func projectRow(_ group: SessionList.Group) -> some View {
        let expanded = model.expandedProject == group.id
        Button { model.expandedProject = expanded ? nil : group.id } label: {
            HStack(spacing: 7) {
                Image(systemName: expanded ? "chevron.down" : "chevron.right")
                    .font(.system(size: 9, weight: .semibold))
                    .frame(width: 12)
                Text(group.project.name).font(.system(size: 12, weight: .medium)).lineLimit(1)
                if let hint = group.project.hint {
                    Text(hint).font(.system(size: 11)).foregroundStyle(Color(nsColor: Theme.secondary))
                        .lineLimit(1).truncationMode(.middle)
                }
                Spacer(minLength: 4)
                Text("\(group.entries.count)").font(.system(size: 11).monospacedDigit())
            }
            .foregroundStyle(Color(nsColor: Theme.ink))
            .padding(.horizontal, 10)
            .frame(minHeight: 28)
            .contentShape(Rectangle())
        }
        .buttonStyle(IslandButtonStyle(radius: Radius.chip))
        .accessibilityLabel("\(group.project.name), \(group.entries.count) \(group.entries.count == 1 ? "chat" : "chats")\(group.project.hint.map { ", " + $0 } ?? "")")
        .accessibilityValue(expanded ? "Expanded" : "Collapsed")
    }

    @ViewBuilder
    private func row(_ entry: SessionList.Entry, now: Date, showProvider: Bool = false, completionViewport: CGFloat? = nil) -> some View {
        let selected = model.listRoute == .search && model.searchSelection == entry.id
        let project = entry.project.hint ?? entry.project.name
        let context = showProvider ? "\(project) · \(Fmt.agentName(entry.agent))" : project == entry.title ? nil : project
        let saved = entry.savedID.flatMap { id in model.chats.first { $0.id == id } }
        if let saved, model.confirmingDelete == saved.id {
            DeleteConfirm(chat: saved, model: model).transition(.opacity)
        } else if let session = entry.session.flatMap({ key in model.snapshot.sessions.first { $0.key == key } }) {
            SessionRow(session: session, state: entry.state, context: context, selected: selected, now: now,
                       model: model, openRow: { model.openListEntry(entry) })
                .modifier(FinishedVisibility(model: model, entry: entry, viewport: completionViewport))
        } else if let saved {
            ChatRow(chat: saved, state: entry.state, context: context, selected: selected, model: model, openRow: { model.openListEntry(entry) })
        }
    }
}

private struct FinishedVisibility: ViewModifier {
    @ObservedObject var model: PanelModel
    let entry: SessionList.Entry
    let viewport: CGFloat?
    @State private var visible = false

    @ViewBuilder
    func body(content: Content) -> some View {
        let canAcknowledge = visible && model.isOpen && model.listRoute == .activity &&
            model.screen == .list && model.planReader == nil
        if let viewport {
            content
                .onGeometryChange(for: Bool.self) { proxy in
                    SessionList.isVisible(proxy.frame(in: .named(SessionListView.listViewport)), in: viewport)
                } action: { visible = $0 }
                .task(id: canAcknowledge ? entry.since : nil) { @MainActor in
                    guard canAcknowledge, let key = entry.session else { return }
                    do { try await Task.sleep(for: .seconds(1.5)) } catch { return }
                    guard !Task.isCancelled, model.isOpen, model.listRoute == .activity,
                          model.screen == .list, model.planReader == nil else { return }
                    model.acknowledgeCompletion(key, since: entry.since)
                }
        } else {
            content
        }
    }
}

private struct SessionRow: View {
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    let session: SessionInfo
    let state: SessionState
    let context: String?
    let selected: Bool
    let now: Date
    @ObservedObject var model: PanelModel
    let openRow: () -> Void
    @State private var hover = false

    // Split into small pieces: as one expression the row body timed out the CI compiler's type checker.
    private var openHint: String {
        if model.chatFor(session) != nil || session.transcriptPath != nil { return "Opens this conversation" }
        return session.hasPlan ? "Opens this session’s plan" : "Shows this session's terminal"
    }

    private var rowContent: some View {
        HStack(alignment: .top, spacing: 10) {
            AgentTile(agent: session.agent).padding(.top, 1)
            VStack(alignment: .leading, spacing: 3) {
                titleLine
                detailLine
                folderLine
            }
        }
    }

    private var titleLine: some View {
        HStack(spacing: 8) {
                    SessionTitle(model: model, keys: model.titleKeys(session), title: model.title(session), revealed: hover)
                        .layoutPriority(1)
                    Spacer(minLength: 4)
                    StatusPill(status: RowStatus(session, state: state), agent: session.agent)
                    Text(Fmt.elapsed(session.since, now: now))
                        .font(.system(size: 11).monospacedDigit())
                        .foregroundStyle(muted)
                        .frame(minWidth: 26, alignment: .trailing)
                        .fixedSize()
        }
        .frame(height: ListLine.titleLineHeight)
    }

    @ViewBuilder private var detailLine: some View {
        if let detail = model.hint[session.id] ?? RowStatus.detail(session, state: state) {
                    Text(detail)
                        .font(.system(size: 12))
                        .foregroundStyle(model.hint[session.id] == nil ? secondary : muted)
                        .lineLimit(1)
                        .truncationMode(.tail)
                        .contentTransition(.opacity)
                        .animation(Motion.feedback(reduceMotion: reduceMotion), value: detail)
                        .frame(height: ListLine.detailLineHeight)
        }
    }

    private var folderLine: some View {
        HStack(spacing: 6) {
                    Image(systemName: "folder").font(.system(size: 9)).accessibilityHidden(true)
                    Text(context ?? Fmt.path(session.cwd)).lineLimit(1).truncationMode(.middle)
                    Spacer(minLength: 6)
                    PRButton(model: model, session: session)
                    if !session.subagents.isEmpty { subagentToggle }
        }
        .frame(height: ListLine.folderLineHeight)
        .font(.system(size: 11))
        .foregroundStyle(muted)
    }

    private var subagentToggle: some View {
        let open = model.openGroups.contains(session.key)
        let running = session.subagents.filter { !$0.done }.count
        return Button {
                            withAnimation(Motion.detail(reduceMotion: reduceMotion)) {
                                if open { model.openGroups.remove(session.key) } else { model.openGroups.insert(session.key) }
                            }
                        } label: {
                            HStack(spacing: 4) {
                                Text(running > 0 ? "\(running) subagent\(running == 1 ? "" : "s") running"
                                     : "\(session.subagents.count) subagent\(session.subagents.count == 1 ? "" : "s")")
                                Image(systemName: "chevron.right")
                                    .font(.system(size: 8, weight: .semibold))
                                    .rotationEffect(.degrees(open ? 90 : 0))
                            }
                            .font(.system(size: 11, weight: .medium).monospacedDigit())
                            .foregroundStyle(open ? ink : secondary)
                            .padding(.horizontal, 7)
                            .frame(height: 20)
                            .background(Capsule().fill(Color.white.opacity(open ? Lift.selected : Lift.block)))
                            .contentShape(Capsule())
                        }
                        .buttonStyle(.plain)
                        .help(open ? "Hide subagents" : "Show subagents")
                        .accessibilityLabel("\(session.subagents.count) subagents, \(running) running")
    }

    var body: some View {
        rowContent
        .padding(.horizontal, 10)
        .padding(.vertical, 9)
        .background(RoundedRectangle(cornerRadius: Radius.row).fill(Color.white.opacity(selected || hover ? Lift.block : 0)))
        .overlay(RoundedRectangle(cornerRadius: Radius.row).strokeBorder(secondary.opacity(selected ? 0.6 : 0), lineWidth: 1).allowsHitTesting(false))
        .contentShape(Rectangle())
        .onHover { h in withAnimation(Motion.feedback(reduceMotion: reduceMotion)) { hover = h } }
        // A plain tap, nothing beside it: a simultaneous press-tint DragGesture swallowed the tap on the never-key panel.
        .onTapGesture { if model.editingTitle == nil { openRow() } }
        .accessibilityElement(children: model.isEditingTitle(model.titleKeys(session)) ? .contain : .combine)
        .accessibilityAddTraits(.isButton)
        .accessibilityAddTraits(selected ? .isSelected : [])
        .accessibilityAction { if model.editingTitle == nil { openRow() } }
        .accessibilityHint(openHint)
        .contextMenu {
            Button("Rename session") { model.editTitle(keys: model.titleKeys(session), title: model.title(session)) }
            archiveButton(for: session.key)
            if let c = model.chatFor(session) { Button("Delete chat") { model.confirmingDelete = c.id } }
        }
        // The row is one combined element, so its PR control is offered as actions.
        .accessibilityActions {
            Button("Rename session") { model.editTitle(keys: model.titleKeys(session), title: model.title(session)) }
            switch model.pr[session.id] {
            case .ready: Button("Open pull request") { model.startPR(session) }
            case .staged: Button("Undo pull request") { model.undoPR(session.id) }
            case .writing(false): Button("Cancel pull request") { model.cancelPR(session) }
            case .done(let c): Button("Open PR #\(c.number)") { if let url = URL(string: c.url) { NSWorkspace.shared.open(url) } }
            case .failed: Button("Retry pull request") { model.retryPR(session) }
            default: EmptyView()
            }
            archiveButton(for: session.key)
            if let c = model.chatFor(session) { Button("Delete chat") { model.confirmingDelete = c.id } }
        }
    }

    @ViewBuilder
    private func archiveButton(for key: SessionKey) -> some View {
        if model.archivedKeys.contains(key) { Button("Unarchive session") { model.setArchived(key, false) } }
        else if state != .needsInput { Button("Archive session") { model.setArchived(key, true) } }
    }
}

private struct SubagentRow: View {
    let sub: Subagent
    let agent: String
    let now: Date

    var body: some View {
        HStack(spacing: 8) {
            Group {
                if sub.done {
                    Image(systemName: "checkmark").font(.system(size: 8, weight: .bold)).foregroundStyle(green)
                } else {
                    GlyphView(agent: agent, state: .working, size: 5)
                }
            }
            .frame(width: 8, height: 8)
            Text(sub.kind.isEmpty ? "Subagent" : sub.kind)
                .font(.system(size: 11, weight: .medium))
                .foregroundStyle(ink)
            Text(sub.done ? "Done" : sub.activity)
                .font(.system(size: 11))
                .foregroundStyle(secondary)
                .lineLimit(1)
                .truncationMode(.middle)
            Spacer(minLength: 8)
            Text(Fmt.elapsed(sub.since, now: now))
                .font(.system(size: 11).monospacedDigit())
                .foregroundStyle(muted)
        }
        .padding(.leading, 50)
        .padding(.trailing, 10)
        .padding(.vertical, 4)
        .opacity(sub.done ? 0.6 : 1)
    }
}

/// One fixed-height line of the session list. Heights are exact so pages fit without measuring.
enum ListLine: Identifiable {
    static let titleHeight: CGFloat = 26
    // A row's lines are pinned to these heights (the title line holds the 22pt rename button, the folder line
    // a 20pt toggle or delete button), so a row is exactly 9 + lines + 3 between each + 9.
    static let titleLineHeight: CGFloat = 22
    static let detailLineHeight: CGFloat = 16
    static let folderLineHeight: CGFloat = 20
    static let rowHeight: CGFloat = 9 + titleLineHeight + 3 + detailLineHeight + 3 + folderLineHeight + 9
    static let shortRowHeight: CGFloat = 9 + titleLineHeight + 3 + folderLineHeight + 9
    static let subagentHeight: CGFloat = 24
    static let browseHeight: CGFloat = 28
    static let projectHeight: CGFloat = 30

    case title(String)
    case entry(SessionList.Entry, height: CGFloat, showProvider: Bool, finished: Bool, indented: Bool)
    case subagent(Subagent, agent: String, parent: SessionKey)
    case browse(String, SessionListRoute)
    case project(SessionList.Group)

    var id: String {
        switch self {
        case .title(let t): return "title:\(t)"
        case .entry(let e, _, _, _, _): return "entry:\(e.id)"
        case .subagent(let s, _, let parent): return "sub:\(parent):\(s.id)"
        case .browse(let t, _): return "browse:\(t)"
        case .project(let g): return "project:\(g.id)"
        }
    }

    var height: CGFloat {
        switch self {
        case .title: return Self.titleHeight
        case .entry(_, let h, _, _, _): return h
        case .subagent: return Self.subagentHeight
        case .browse: return Self.browseHeight
        case .project: return Self.projectHeight
        }
    }

    var entryID: SessionList.ID? {
        if case .entry(let e, _, _, _, _) = self { return e.id }
        return nil
    }

    var isTitle: Bool {
        if case .title = self { return true }
        return false
    }

    /// A subagent under its session, or a session under its open project.
    var isChild: Bool {
        switch self {
        case .subagent: return true
        case .entry(_, _, _, _, let indented): return indented
        default: return false
        }
    }

    /// A title, or a parent whose children follow, never ends a page: it moves to the page its first child starts.
    static func keepsWithNext(_ lines: [ListLine]) -> [Bool] {
        lines.indices.map { i in
            lines[i].isTitle || (!lines[i].isChild && i + 1 < lines.count && lines[i + 1].isChild)
        }
    }
}

/// The rows that fit, and a page control when they don't all fit. Never a scroll view.
private struct PagedRows<Row: View>: View {
    @ObservedObject var model: PanelModel
    let lines: [ListLine]
    let room: CGFloat
    let now: Date
    @ViewBuilder let render: (ListLine) -> Row
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @State private var forward = true
    /// The first row of the page last shown, so a reflow can turn to wherever it moved.
    @State private var anchor: String?

    private static var controlHeight: CGFloat { 32 }

    var body: some View {
        let pager = Pager(heights: lines.map(\.height), capacity: room, controlHeight: Self.controlHeight,
                          keepsWithNext: ListLine.keepsWithNext(lines))
        let page = min(model.listPage, pager.count - 1)
        VStack(alignment: .leading, spacing: 0) {
            VStack(alignment: .leading, spacing: 0) {
                ForEach(lines[pager.pages[page]]) { line in
                    render(line).frame(height: line.height, alignment: .top).clipped()
                }
            }
            .id(page)
            .transition(reduceMotion ? .opacity : .asymmetric(
                insertion: .opacity.combined(with: .offset(y: forward ? 10 : -10)),
                removal: .opacity.combined(with: .offset(y: forward ? -10 : 10))))
            if pager.count > 1 { control(page: page, count: pager.count) }
        }
        .coordinateSpace(name: SessionListView.listViewport)
        .animation(Motion.detail(reduceMotion: reduceMotion), value: page)
        .onChange(of: model.searchSelection) { _, selection in
            // Arrow keys move the selection; its page follows, as a scroll would have.
            guard let selection, let line = lines.firstIndex(where: { $0.entryID == selection }) else { return }
            turn(to: pager.page(containing: line), from: page)
        }
        .onChange(of: pager.count) { _, count in if model.listPage >= count { model.listPage = max(0, count - 1) } }
        // A new route starts at its first page with nothing to follow.
        .onChange(of: model.listRoute) { anchor = nil }
        .onChange(of: model.searchQuery) {
            // Typing can keep a selection that now sits on another page; keep it in view.
            guard model.listRoute == .search, let selection = model.searchSelection,
                  let line = lines.firstIndex(where: { $0.entryID == selection }) else { return }
            turn(to: pager.page(containing: line), from: page)
        }
        // Opening subagents or a project shows the page where its parent and children start.
        .onChange(of: model.openGroups) { old, new in
            guard let key = new.subtracting(old).first,
                  let line = lines.firstIndex(where: { if case .entry(let e, _, _, _, _) = $0 { return e.session == key }; return false })
            else { return }
            follow(line, from: page, pager: pager)
        }
        .onChange(of: model.expandedProject) { _, id in
            guard let id, let line = lines.firstIndex(where: { $0.id == "project:\(id)" }) else { return }
            follow(line, from: page, pager: pager)
        }
        // Anything else (a card closing, a session finishing) reflows the pages: keep the row you were reading.
        .onChange(of: lines.map(\.id)) { _, new in
            guard let anchor, let line = new.firstIndex(of: anchor) else { return }
            turn(to: pager.page(containing: line), from: page)
        }
    }

    /// Turns to a line's page and keeps following that line through reflows.
    private func follow(_ line: Int, from page: Int, pager: Pager) {
        anchor = lines[line].id
        turn(to: pager.page(containing: line), from: page)
    }

    /// A page the reader chose: follow its first row, and in search move the selection onto it so Return opens what's shown.
    private func userTurn(to target: Int, from page: Int) {
        let pager = Pager(heights: lines.map(\.height), capacity: room, controlHeight: Self.controlHeight,
                          keepsWithNext: ListLine.keepsWithNext(lines))
        guard pager.pages.indices.contains(target) else { return }
        let shown = lines[pager.pages[target]]
        anchor = shown.first { !$0.isTitle }?.id
        if model.listRoute == .search, let first = shown.lazy.compactMap(\.entryID).first { model.searchSelection = first }
        turn(to: target, from: page)
    }

    private func turn(to target: Int, from page: Int) {
        guard target != page else { return }
        forward = target > page
        model.listPage = target
    }

    private func control(page: Int, count: Int) -> some View {
        HStack(spacing: 4) {
            pageButton("chevron.left", label: "Previous page", enabled: page > 0) { userTurn(to: page - 1, from: page) }
            Spacer(minLength: 0)
            Text("\(page + 1) of \(count)")
                .font(.system(size: 11).monospacedDigit())
                .foregroundStyle(muted)
                .contentTransition(.numericText(value: Double(page)))
                .accessibilityLabel("Page \(page + 1) of \(count)")
            Spacer(minLength: 0)
            pageButton("chevron.right", label: "Next page", enabled: page < count - 1) { userTurn(to: page + 1, from: page) }
        }
        .padding(.horizontal, 6)
        .frame(height: Self.controlHeight)
    }

    private func pageButton(_ icon: String, label: String, enabled: Bool, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            Image(systemName: icon)
                .font(.system(size: 10, weight: .semibold))
                .foregroundStyle(enabled ? ink : muted.opacity(0.5))
                .frame(width: 44, height: 26)
                .background(RoundedRectangle(cornerRadius: Radius.control).fill(Color.white.opacity(enabled ? Lift.block : 0)))
                .contentShape(Rectangle())
        }
        .buttonStyle(IslandButtonStyle(radius: Radius.control))
        .disabled(!enabled)
        .accessibilityLabel(label)
        .help(label)
    }
}
