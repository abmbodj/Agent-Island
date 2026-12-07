<p align="center">
  <img src="docs/images/mote.svg" alt="Mote, the Agent Island mascot" width="128" height="128">
</p>

<h1 align="center">Agent Island</h1>

<p align="center">
  A calm status light for your AI coding agents, in the MacBook notch.<br>
  Claude Code and Codex. Fully local. No accounts, no telemetry.<br>
  Windows preview in the system tray.
</p>

<p align="center">
  <a href="https://github.com/abmbodj/AgentIsland/releases/latest/download/AgentIsland.dmg"><b>Download for macOS</b></a>
  &nbsp;·&nbsp;
  <a href="https://github.com/abmbodj/AgentIsland/releases/latest">Release notes</a>
  &nbsp;·&nbsp;
  <a href="PRODUCT.md">Product</a>
</p>

---

You keep several agents running while you work somewhere else. Agent Island answers the only two questions that matter, without making you look away for more than half a second: **does an agent need me**, and **which one finished**.

Each session is a quiet dot in the notch. When an agent needs you, the island opens a card. Answer it right there, or click a session to read its conversation and jump to its exact terminal tab.

## Install

1. [Download `AgentIsland.dmg`](https://github.com/abmbodj/AgentIsland/releases/latest/download/AgentIsland.dmg), open it, and drag **Agent Island** to Applications.
2. Open it. The first launch offers to move itself to Applications if you forgot.
3. Press **Set Up**. One button connects Claude Code and Codex, turns on open-at-login and turns on automatic updates. You see the exact config changes as a diff first.

That is the whole setup. The app is signed and notarized, and updates arrive from GitHub Releases on their own. Requires macOS 14 or later; the notch is optional (other Macs get a slim pill at top center).

### Windows (preview)

Agent Island also runs on Windows 10 and 11 as a tray icon. The tray dot is the status light, and the panel opens beside the taskbar from the icon or **Ctrl+Alt+I**. It shares the Rust core with the Mac app, so sessions, approval cards, conversations, chats and usage work the same way.

It is a preview. CI builds and tests it, but nobody has clicked through it on a real Windows PC yet. There is no signed release and no auto-update yet. To try it:

1. Get a build: the **agent-island-windows-unsigned** artifact from a CI run, or from source with `.\scripts\install.ps1` (needs Rust from rustup.rs). Add `-EditorExtension` to also install the VS Code / Cursor companion.
2. Start `agent-island.exe` and press **Set Up**. SmartScreen may ask first, because the build is unsigned.

[`docs/windows-testing.md`](docs/windows-testing.md) walks through it step by step. [`docs/windows-parity.md`](docs/windows-parity.md) tracks what matches the Mac app and what doesn't yet. Mote, the updater and Codex TUI identity are not on Windows, and a jump reaches the terminal window but not its tab.

## What it does

- **Status at a glance.** Five busy agents look like five quiet dots. Amber means an agent needs you, green means one finished. Nothing else competes for your attention.
- **Answer inline.** Approvals show **Allow / Deny / Allow for session**; questions show numbered answers. Every response has a 2-second undo.
- **Read and jump.** Click a session to read its conversation from the agent's own transcript, then jump to the terminal tab, pane or app it runs in.
- **Start a chat from the island.** Pick model, effort and mode, paste images, answer questions, review and revise a plan, then have it implement. Chats resume in the native CLI or desktop app.
- **Know your limits.** Claude and Codex usage sits behind a small eye in the panel, read live and only while the panel is open.
- **Keyboard when you want it.** **⌥⌘I** gives the island the keyboard: ⌘Y allow, ⌘N deny, ⌘1–9 answer, J/K move, Esc undo or close. Rebind it in Settings.
- **Mote.** A small soot sprite lives in the island's left wing and shows what the core reported: asking, concerned, working, resting. It never replaces the signal, and Settings turns it off.

## Light and private

It runs all day beside your agents, so it costs less than any of them: **0% CPU when idle**, no polling while collapsed, **under 60 MB** of memory, a **10 MB** bundle, and a short-lived hook process that fails open the instant the island isn't running. Everything stays on your machine. The only network request is the optional update check. Uninstall restores your agents' config byte for byte. The full budgets are in [`PRODUCT.md`](PRODUCT.md).

## Build from source

Requires Xcode 26+, Rust (`brew install rustup && rustup default stable`) and XcodeGen.

```sh
cd core && cargo test      # state machine, installer, end-to-end hook → socket → core
scripts/install.sh         # Release build → /Applications
```

On Windows, from PowerShell: `cd core; cargo test`, then `.\scripts\install.ps1` (release build → `%LOCALAPPDATA%\Programs\AgentIsland`, `-Uninstall` removes it).

Debug aids: `~/Library/Application Support/AgentIsland/bin/island-hook status` prints the live session snapshot. Debug builds honour `AGENT_ISLAND_HOME` (a scratch home for integrations) and `AGENT_ISLAND_RENDER=/tmp/pill.png`.

### Layout

- `core/` Rust: session store, state machine, agent adapters, local socket server, installer, `island-hook`.
- `macos/` Swift/AppKit shell.
- `core/island-windows/` native Win32 tray shell for Windows.
- `vscode-ext/` companion extension for precise VS Code and Cursor terminal jump.
- `fixtures/` real hook payloads used by tests.
- `docs/` plans, specs and manual checks. See [`DESIGN.md`](DESIGN.md) for the visual system.

### Releasing

One-time: `xcrun notarytool store-credentials AgentIsland` (Apple ID, team `ZC5949HH2P`, app-specific password). Then:

```sh
scripts/release.sh 0.9.0              # build, sign, notarize, DMG + appcast, publish the GitHub release
scripts/release.sh 0.9.0 --dry-run    # everything except publishing
```

`AgentIsland.dmg` is also published without a version in its name, so the download link above always points at the latest release.

---

<p align="center"><sub>Made by Abdoulaye Mbodj · <a href="LICENSE">MIT License</a> · <a href="CONTRIBUTING.md">Contributing</a> · <a href="SECURITY.md">Security</a></sub></p>
