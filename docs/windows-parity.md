# Windows parity

Agent Island on Windows reuses the Rust core unchanged in behavior and adds a native Windows shell. This page lists every macOS feature, what it depends on, and its Windows status.

Status: **done** means built and checked by Windows CI, **partial** means built with a gap named on the line, **blocked** means it can't be built yet for the reason given, and **planned** means not started. *Unverified on Windows* means no one has run it on a Windows desktop yet. CI compiles and tests it, but nobody has clicked through it. Everything in the Windows app is unverified on Windows in that sense; `docs/windows-testing.md` lists the manual pass.

## Architecture

- **Shared core.** `island-core` (store, hooks protocol, chats, plans, PRs, usage, installer) is the same code on both systems. Everything that differs lives behind `island-core/src/platform/`. It has one `macos.rs` and one `windows.rs` behind a single `cfg` switch, and feature code has no scattered `#[cfg]` blocks. The one exception is `procscan.rs`, which stays macOS-only until its Windows half lands (step 3).
- **Local IPC.** `island-ipc` gives the core and the hook one stream-socket type. It wraps `std` Unix sockets on macOS and AF_UNIX sockets through Winsock on Windows (Windows 10 1803 or later). The socket sits in `%LOCALAPPDATA%\AgentIsland`, whose ACL admits only the user, SYSTEM and administrators.
- **Windows shell.** `island-windows` is a Win32 app written in Rust on `windows-sys`. It uses a tray icon, a borderless panel placed against the taskbar, owner-drawn controls, a RichEdit transcript, and native menus and dialogs. It bundles no browser runtime and no UI framework.

## Checklist

### Core and platform

- [x] **Local socket between hook and core.** macOS uses a Unix socket with mode 0600 in Application Support. Windows uses AF_UNIX in `%LOCALAPPDATA%\AgentIsland\island.sock`, created overlapped so a reply never waits behind a pending read. Status: done; Windows CI round-trips a real socket and runs the hook→socket→core end-to-end tests, and the Windows app runs the core on that path.
- [x] **Process exit watching.** macOS uses kqueue `EVFILT_PROC`. Windows uses `RegisterWaitForSingleObject` on a `SYNCHRONIZE` handle. Both are event-driven with no polling. Status: done; Windows CI watches a real child exit and a wake.
- [x] **Managed agent processes (start, stop, stop all).** macOS uses a process group and `SIGTERM`. Windows uses a Job Object and `TerminateJobObject`, which stops the whole tree. Windows has no graceful stop for windowless processes, so Stop is forced there. Every child process starts with `CREATE_NO_WINDOW`, so no console windows flash. A child is added to its Job right after it starts, so a grandchild it spawns in that first instant could escape a Stop. Status: done; Windows CI kills a real group.
- [x] **Finding the agents' CLIs.** macOS searches Homebrew, `~/.local/bin` and the ChatGPT or Codex app bundles. Windows searches `~/.local/bin`, `%APPDATA%\npm`, `PATH`, and the Git and GitHub CLI folders under Program Files, accepting `.exe`, `.cmd`, `.bat` and `.com` in that order. `AGENT_ISLAND_TOOLS` uses the system's path separator. Status: done; unverified on Windows with real installs.
- [x] **Hook terminal identity.** macOS reads the ancestor chain and tty through `proc_pidinfo`. Windows walks the ancestor chain through a Toolhelp snapshot, stopping at a parent that started after its child (a reused PID); a Windows console has no tty. `WT_SESSION`, `TERM_PROGRAM` and `VSCODE_PID` come through the environment. Status: done; Windows CI runs the hook end to end. Unverified on Windows with a real terminal.
- [ ] **Codex TUI identity (procscan).** macOS reads cwd and environment through `proc_pidinfo` and `sysctl`. Status: blocked. On Windows another process's cwd and environment are readable only from its PEB (`NtQueryInformationProcess` plus `ReadProcessMemory`), whose layout is undocumented; it can't be checked without a Windows machine. Codex sessions still arrive through its hooks; only this fallback identity is missing.
- [x] **Hook install, CRLF-safe.** The core edits `~/.claude/settings.json`, `~/.codex/hooks.json` and `config.toml`, keeping CRLF in a file that uses it. On Windows the hook command is a double-quoted native path, which runs in Git Bash and cmd. There is no `|| true` fallback there, so a hook left behind after the app is deleted shows as a non-blocking hook error until you run Remove Integrations. A status line that can't pass through both shells unchanged (it contains `"`, `$`, `%`, `!`, a backquote, a line break, `\\` or a trailing `\`) is left unwrapped. Status: done; unit-tested on every system, and Windows CI installs and uninstalls real files. Unverified on Windows: whether Claude Code and Codex there run hooks through Git Bash, cmd or PowerShell. PowerShell would need `& "path"`.
- [x] **Claude status line (usage).** macOS wraps the user's status line with `sh -c`. Windows runs the original through `sh` when Git Bash provides it, and otherwise through `cmd /C`. A status line the installer can't wrap safely (see the line above) is left alone, and Claude usage then has no live source. Status: done; Windows CI runs the `cmd` path end to end. Unverified on Windows: the Git Bash (`sh`) path, which falls back to `cmd` when `sh` isn't on PATH.
- [x] **Claude desktop sessions folder.** macOS reads `~/Library/Application Support/Claude`. Windows reads `%APPDATA%\Claude`. Status: done; unverified on Windows with Claude Desktop installed.
- [ ] **Codex app-server attach.** The core speaks WebSocket over Codex's control socket. On Windows it connects only if Codex exposes the same AF_UNIX socket. If it doesn't, the session stays a handoff, which is the existing fallback. Status: partial; the shared code builds on Windows, but whether Codex for Windows exposes the socket is unverified.

### Island, panel and list

- [x] **Collapsed island (notch dots, counts, amber and green).** Windows has no notch, so a tray icon stands in: one dot whose color gives the strongest state (amber needs you, green done, white working, grey ring when off or paused), with the island's summary as its tooltip. It comes back after Explorer restarts. Status: done; unverified on Windows.
- [ ] **Expanded panel (hover, click, pin, outside click, auto-expand on attention).** The panel opens from the tray icon, Ctrl+Alt+I or a second launch, and sits against the taskbar on whichever edge it is, centered on the tray icon. It auto-shows without taking focus when an agent needs you, and closes on an outside click or Esc. Status: partial. Hover-to-open has no tray equivalent, so it is a click; there is no pin, so the panel always closes when it loses focus. Unverified on Windows.
- [x] **Session list (activity sections, routes, search, paging, rows, pills, elapsed time, subagents).** The same sections, routes and paging as macOS; the list never scrolls. Status: done; the list model is unit-tested on every system, and the drawing is unverified on Windows.
- [x] **Rename, archive and delete.** Rename and archive from a row's right-click menu, delete (with a confirming second click) from a chat's header. Titles and archives are stored in `HKCU\Software\AgentIsland` under the macOS UserDefaults keys. Status: done; unverified on Windows.
- [x] **Finished acknowledgement (`viewed`).** Opening a finished session, or jumping to it, sends `viewed`. Status: done.

### Attention

- [x] **Approval cards (Allow, Deny, Allow for session, Answer in agent, 2 s undo, receipt, diff).** Status: done; the undo and receipt flow is unit-tested on every system, and the card is unverified on Windows.
- [x] **Question cards (single, multi, other text, secret, multi-question).** Numbered options (keys 1–9), multi-select with Submit, typed answers (masked for a secret question, and cleared once taken), and multi-question cards that send once every answer is in, all with undo. Status: done; the answer flow is unit-tested on every system, and the card is unverified on Windows.
- [x] **Plan cards and plan reader.** The card offers Read plan, which opens the session's conversation with the latest plan under it, and Answer in the agent. Status: done; unverified on Windows.
- [x] **Releasing a held request when you're already looking at its terminal.** macOS checks the frontmost terminal tab. Windows listens for foreground changes (`SetWinEventHook`, no polling) and releases a session's `releasable` requests when its terminal or editor window comes to the front; jumping to a session releases them too. Answer in the agent shows only on a releasable request. Status: done; unverified on Windows. Windows Terminal is matched by window, not tab.
- [x] **Pause monitoring.** A checkable tray menu item; the tray dot becomes a grey ring while paused. Status: done.

### Conversations

- [ ] **Transcript (markdown, code blocks with Copy, tool rows, shell folding, subagent cards, images, edit summary, paging).** Rendered as RTF in a read-only RichEdit: Markdown, code blocks, tool rows that open and close, folded shell runs, subagent cards and "Show earlier messages". Each code block in a reply has a Copy link, and the conversation ends with the edit summary ("Edited 3 files +12 −4") and each file's counts. Status: partial. Images show as a count, not inline.
- [ ] **Composer (agent, folder, mode, model and effort, fast, Ultracode, slash commands, images by paste or file, queue and steer, stop).** Status: partial. Agent, folder, the permission mode (Claude) or sandbox (Codex) per turn, send and Stop work; model and effort, fast, Ultracode, slash commands, images, and queue and steer are not built.
- [ ] **Live permission and question cards in a chat, Sign in, retry and lost-connection banners.** Status: partial. Allow and Deny for a chat's permission request, and options for its first question, are built; multi-question answers, Sign in, retry and lost-connection banners are not.
- [x] **Plans in chat (Implement, Revise with feedback, Reject).** The latest plan is drawn under the conversation; while it waits for a decision, Implement, Revise with message (the message box holds the feedback) and Reject answer it. As on macOS, only Claude chats decide plans here. Status: done; unverified on Windows.
- [x] **Chat history for a session (`chatHistory`).** Clicking a session row opens its history. Status: done; unverified on Windows.

### Navigation

- [ ] **Jump to terminal.** macOS has exact targets for iTerm, Terminal, Ghostty, tmux and VS Code. Windows walks from the agent's process (or the terminal PIDs the hook recorded) to the first ancestor with a visible top-level window and brings that window forward. Status: partial. Windows Terminal has no API to select a tab from another process, so the jump raises the window but can't pick the tab. When that window is VS Code or Cursor and the companion extension is installed, the jump then opens its `vscode://` or `cursor://` link to show the exact integrated terminal, as on macOS. Unverified on Windows.
- [ ] **Handoff (open a chat in a terminal or desktop app).** macOS targets Terminal, iTerm, Ghostty, Claude Desktop and Codex Desktop. Windows offers Open in Terminal: the agent's own resume command opens in a new console window, which Windows 11 shows in the default terminal app (Windows Terminal). A handoff queued behind a running turn can be cancelled, and launches when the turn ends while the panel is open. Status: partial. Claude Desktop and Codex Desktop aren't offered, since their Windows link schemes are unverified, and a queued handoff waits while the panel is closed. Unverified on Windows.
- [ ] **Editor extension.** macOS installs it from Set Up. On Windows, `scripts\install.ps1 -EditorExtension` packages `vscode-ext` the way `build-vsix.sh` does and installs it with `code` or `cursor --install-extension`; the jump checks `%USERPROFILE%\.vscode\extensions` and `.cursor\extensions` for it. Status: partial; not offered from the app's Set Up yet. Unverified on Windows.

### Footer, PR and setup

- [ ] **Usage footer (Claude and Codex limits, credits, reset times, eye toggle, visible-only refresh).** Limits, reset times and credits from the snapshot, worded as on macOS. Codex usage is read live once a minute while the list is open, and never while it's closed. Status: partial. There is no eye toggle to hide the footer.
- [ ] **Open PR (ready, base menu, undo, cancel, retry, open in browser).** When the panel opens, the core checks each finished or idle session's branch (`prReady`, on a worker thread). A ready branch gets **Open pull request into main** (its default base) in the row's right-click menu; while it's written the item cancels it, then it opens the PR in the browser and becomes **View pull request**. A failure says why and offers Retry. Status: partial. There is no base-branch menu and no undo window, since a menu choice is already deliberate. Unverified on Windows.
- [x] **Setup and uninstall with diffs and backups.** First run opens the panel on Set Up, listing each change with its file and added lines; Set Up Agent Island… in the tray menu runs it again. Remove Integrations… lists the files and, once you confirm, takes out only Agent Island's entries. Every change is backed up by the core as on macOS. Status: done, with one gap: the "Restore backup" choice for a file edited after setup isn't offered (the surgical removal still runs). Unverified on Windows.

### System integration

- [x] **Launch at login.** macOS uses `SMAppService`. Windows uses the `HKCU\Software\Microsoft\Windows\CurrentVersion\Run` value, toggled from the tray menu. Status: done; unverified on Windows.
- [x] **Global shortcut (summon).** macOS uses a Carbon hotkey. Windows uses `RegisterHotKey` with Ctrl+Alt+I; if another app holds it, the tray still opens the panel. Status: done; unverified on Windows.
- [x] **Sounds.** macOS uses named system sounds with a volume setting and a 10 s throttle. Windows plays the system sound aliases (`PlaySound` with `SND_ALIAS`), so they follow the user's Sounds settings, and each can be turned off from the tray menu under the macOS setting names (`chimeNeedsInput`, `chimeFinished`). Windows has no per-call volume, so there is no volume slider. Status: done; unverified on Windows.
- [x] **Settings.** Checkable tray menu items (Launch at login, Open for new requests, the two sounds, Pause), stored in `HKCU\Software\AgentIsland` under the macOS names. Status: done. The macOS-only display choice has no Windows counterpart.
- [ ] **Mote.** Status: planned. The panel has no Mote yet.
- [x] **Reduced motion.** The Windows panel has no animation, so there is nothing to reduce. Status: done.
- [x] **Accessibility.** Owner-drawn controls are real child windows with names, so Narrator reads them and Tab moves between them; text fields are named by hidden labels, and RichEdit is natively accessible. State is always a word, never color alone. Status: done; unverified with Narrator.
- [x] **Single instance and quit.** A named mutex keeps one island per user; a second launch opens the first one's panel, and `agent-island --quit` closes it cleanly. Status: done; unverified on Windows.
- [x] **High DPI and multiple monitors.** Per-monitor DPI v2: fonts and layout follow the panel's monitor. Status: done; unverified on Windows.
- [x] **Full Disk Access banner and folder-permission prompt.** These are macOS TCC only and have no Windows equivalent, so they are not needed.
- [ ] **Updates.** macOS uses Sparkle with an EdDSA-signed appcast. Status: blocked. A Windows updater needs signed releases and a publishing channel, both left to the maintainer. Until then you update by downloading a new build and running `install.ps1` again.

### Shipping

- [x] **Installer.** `scripts/install.ps1` builds a release and installs it per user into `%LOCALAPPDATA%\Programs\AgentIsland`, with a Start menu shortcut, after asking a running island to quit. `-Uninstall` removes it. Status: done; unverified on Windows.
- [x] **CI.** Windows and macOS jobs run on pull requests only (never `main`), with a cached cargo. The Windows job tests and lints the whole workspace and uploads the unsigned app as the `agent-island-windows-unsigned` artifact. Status: done.
- [ ] **Code signing and release publishing.** Status: blocked. These are left to the maintainer, with no secrets in the repository.

## Lightweight budgets on Windows

Windows uses no browser runtime and no UI framework. It adds one dependency, `windows-sys`, which is compile-time bindings only. Idle is event-driven: with the panel closed the UI thread waits in `GetMessageW` with no timers, and the tray icon redraws only when a snapshot changes its state. The 1 s chat-list poll and the 700 ms transcript poll run only while the panel (or a conversation) is open. The budgets in `PRODUCT.md` (idle CPU, memory, startup, size) are unverified on Windows until measured there.
