# Windows parity checklist

Status: **done** means implemented and verified as described; **partial** means work remains; **blocked** means a specific external obstacle prevents completion. An unchecked item is not shipped. Windows runtime behavior is unverified unless explicitly stated otherwise.

## Inventory and dependencies

- [ ] **Partial — Island and panel:** notch/top-center overlay, state dots and counts, auto-expand, display selection, list grouping, search, pagination and keyboard navigation. Depends on `IslandWindow.swift`, `IslandView.swift`, `SessionListView.swift`, `PanelView.swift`, core snapshots and display APIs. Windows replacement: taskbar-aware native overlay and tray icon, with monitor selection and no focus stealing except when summoned.
- [ ] **Partial — Mote and motion:** state-driven poses, input/transition animation, opt-out and reduced motion. Depends on `Sprite.swift`, `IslandMotion.swift` and system accessibility settings. Windows replacement: native rendering, static when reduced motion is requested.
- [ ] **Partial — Attention:** approval allow/deny, undo window, questions, multiple selections and free text. Depends on hook delivery, held replies, `Cards.swift` and `store.rs`.
- [ ] **Partial — Pause monitoring:** tray/menu control and paused state; while paused, approvals fail open to the agent's own prompt. Depends on the core pause command and app menu.
- [ ] **Partial — Sessions:** Claude Code and Codex hook events, terminal identity, lifecycle, stale state, titles, diff counts and session search. Depends on `island-hook`, `server.rs`, `store.rs`, process monitoring, transcript files and Git. Windows needs secure local IPC, process-exit notification and Windows Terminal identification.
- [ ] **Partial — Conversation:** transcript history, Markdown, images, streaming, start/reply/stop/delete, agent login, model/mode/effort choices and folder picker. Depends on `chat.rs`, `options.rs`, agent executables and the chat/composer Swift views.
- [ ] **Partial — Plans:** display, approve, reject and give feedback. Depends on `plan.rs`, chat and `PlanView.swift`.
- [ ] **Partial — Handoff and terminal jump:** open a conversation and jump to its terminal or hand off a chat to an agent or terminal. Depends on `ChatHandoff.swift`, `Jumper.swift`, process ancestry and terminal-specific integrations. Windows must document any fallback where selecting an exact pane is unavailable.
- [ ] **Partial — Usage limits:** Claude status-line/live usage and Codex app-server limits, cached values and visible-only refresh. Depends on `LiveUsage.swift`, `UsageFooter.swift`, `options.rs`, `install.rs` and `store.rs`.
- [ ] **Partial — Pull requests:** readiness, create, cancel, undo/retry and optional browser opening. Depends on `pr.rs`, Git, GitHub CLI, agent executable and `PullRequest.swift`.
- [ ] **Partial — Integration setup and removal:** preview diffs, consent, install Claude/Codex hooks, preserve existing configuration and restore on uninstall. Depends on `install.rs`, `installer.rs`, `jsonedit.rs`, hook paths and `SetupViews.swift`; Windows requires command quoting and CRLF-safe changes.
- [ ] **Partial — Preferences and system integration:** login startup, global shortcut, sound choices/volume, settings, tray menu, quit and accessibility. Depends on `SetupViews.swift`, `HotKey.swift`, `Sounds.swift` and native APIs. Windows uses a per-user Run key or Startup folder and native accessibility.
- [ ] **Partial — Editor extension:** detect/install/remove the existing editor integration and support its session identity. Depends on `EditorExtension.swift` and the extension package.
- [ ] **Partial — Updates:** macOS uses Sparkle. Windows needs an honest native equivalent without signing secrets or release publishing; document the manual update path until available.
- [ ] **Partial — Installation:** build, install, replace and uninstall per user using `%LOCALAPPDATA%` and `%APPDATA%`, with a PowerShell script equivalent to `scripts/install.sh`; preserve user integration data.
- [ ] **Partial — CI and artifact:** branch/PR-only Windows core tests and lint with Cargo cache are configured. The core cross-checks locally, but its full test suite still contains Unix-only fixtures and does not compile on Windows CI. Recent branch pushes have not produced new GitHub Actions runs, so their Windows tests remain unverified. The preliminary app build, workspace lint and unsigned artifact upload steps are configured, but the job and app runtime remain unverified. Complete the Windows app and its tests, preserve macOS CI and prevent main push runs.
- [ ] **Partial — Verification:** macOS tests and build, Windows cross-check and Windows CI; manual runtime, accessibility, idle CPU, wakeups, resident memory, startup, and package size remain unverified on Windows until measured there.

The Windows shell has a preliminary native tray host with a Quit menu and a development-status message. It is not connected to the core or the panel. Windows CI is configured to upload its unsigned executable after all jobs pass; no artifact is available until a run succeeds. Tray behavior, Explorer restart recovery and placement are **unverified on Windows**.

The shared Windows local-IPC transport uses native AF_UNIX sockets with no added third-party dependency. The hook defaults to `%LOCALAPPDATA%\AgentIsland\island.sock` and fails open if the directory variable is unavailable. A Windows CI round-trip and handle-inheritance test passed; other Windows versions and providers remain unverified, including the interval between accepting a socket and clearing its inheritance flag. **Unverified on Windows:** inherited socket ACLs and user isolation. The core deliberately refuses to start a Windows listener until access control is implemented. Windows socket paths currently have a 107-byte UTF-8 limit, so long or non-Unicode profile paths need a native solution before this transport is complete.

Windows process handling is in progress and **unverified on Windows**: managed commands start suspended without a console window, join a Job Object, then resume. The job can terminate its members without launching another process. Unlike macOS's graceful stop signal, termination is forced. Each managed launch takes a system-wide thread snapshot to locate its initial thread; its latency and resource cost are unmeasured. Launch fails safely if the snapshot shows multiple threads, but the primary thread is inferred rather than obtained directly from process creation; replace this with a creation API that retains the primary-thread handle or atomically assigns the job. Descendant cleanup and failure handling still require Windows testing.

Process exit monitoring uses `kqueue` on macOS and Windows registered waits on Windows, without polling. Windows CI passed basic exit and idle-shutdown tests. Concurrent cases, access-denied behavior and resource use remain **unverified on Windows**.

Windows tool discovery searches the user-local bin directory, `%APPDATA%\npm`, and the inherited `PATH`, including `.exe`, `.cmd`, `.bat`, and `.com` candidates. Child processes inherit the Windows `PATH` with the selected tool's directory first. On Windows, Codex receives prompts on standard input to avoid passing arbitrary text through batch shims. Windows CI passed a test of selected complex shim arguments, but the large multiline prompt and resumed-turn tests have not yet run. Batch shims have shell-specific argument limitations; arbitrary path round-tripping is not yet established. Installer-specific Codex discovery, real CLI execution, terminal handoff, and behavior with installed Windows agents remain **unverified on Windows**.

## Ordered implementation plan

Keep each independently reviewable PR around 400 changed lines or less; split a stage further when needed. For each PR run core tests and macOS build before every commit, review and fix until a clean review, verify branch CI, squash merge, and reinstall merged main. Preserve existing macOS behavior. No PR merges until a real Windows job builds, tests and lints the core and Windows app, and the macOS build passes. Since neither the Windows app nor a compiling Windows core exists at baseline, prepare incremental changes without merging until this gate can run honestly; do not replace it with a no-op or mark a skipped job as a pass.

1. Inventory and establish a baseline, including a Windows cross-check and branch-only CI trigger. Add the Windows job as soon as the core and app can genuinely run its required checks; hold earlier PRs until that job passes on each PR.
2. Introduce a narrow platform boundary for paths, IPC, process lifecycle and executable discovery; port core and hook incrementally, with regression tests and no macOS behavior change.
3. Add the Windows native shell and event-driven tray/taskbar placement, then port sessions, attention, navigation and Mote in small slices.
4. Port conversations, plans, handoff, usage, PRs, settings and integrations in independently testable slices.
5. Add per-user installer and removal and an unsigned CI artifact; provide a manual testing guide and report all runtime gaps honestly.

## Lightweight assessment

Use native Win32 controls and rendering with the shared Rust core, rather than bundling a browser. Keep collapsed work event-driven, defer agent subprocesses and scans until needed, and poll usage only while visible. This adds platform-specific code and native system API bindings but no browser runtime; actual Windows binary size, memory, startup cost, CPU and wakeups are unmeasured. The tradeoff is a small native resident application in exchange for maintaining a second platform UI and platform integration layer.

## Baseline (1 December 2026)

On macOS, core tests and the unsigned Debug app build passed. The `x86_64-pc-windows-gnu` Rust standard-library target was installed; the baseline cross-check fails because the hook and core use Unix-only socket, process, permissions and kqueue APIs. No Windows app or Windows CI artifact exists yet. No Windows runtime behavior has been verified.
