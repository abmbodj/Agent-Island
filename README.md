<p align="center">
  <img src="docs/images/mote.svg" alt="Mote, the Agent Island mascot" width="128" height="128">
</p>

<h1 align="center">Agent Island</h1>

<p align="center">
  A calm status light for your AI coding agents, in the MacBook notch.<br>
  Claude Code and Codex. Fully local. No accounts, no telemetry.<br>
  On macOS and Windows.
</p>

<p align="center">
  <a href="https://github.com/abmbodj/AgentIsland/releases/latest/download/AgentIsland.dmg"><b>Download for macOS</b></a>
  &nbsp;·&nbsp;
  <a href="https://github.com/abmbodj/AgentIsland/releases/latest/download/AgentIsland-windows.zip"><b>Download for Windows</b></a>
  &nbsp;·&nbsp;
  <a href="https://github.com/abmbodj/AgentIsland/releases/latest">Release notes</a>
  &nbsp;·&nbsp;
  <a href="PRODUCT.md">Product</a>
</p>

---

You keep several agents running while you work somewhere else. Agent Island answers the only two questions that matter, without making you look away for more than half a second: **does an agent need me**, and **which one finished**.

Each session is a quiet dot in the notch (on Windows, in an island drawn at the top centre of the screen). When an agent needs you, the island opens a card. Answer it right there, or click a session to read its conversation and jump to its exact terminal tab.

## Install

### macOS

1. [Download `AgentIsland.dmg`](https://github.com/abmbodj/AgentIsland/releases/latest/download/AgentIsland.dmg), open it, and drag **Agent Island** to Applications.
2. Open it. The first launch offers to move itself to Applications if you forgot.
3. Press **Set Up**. One button connects Claude Code and Codex, turns on open-at-login and turns on automatic updates. You see the exact config changes as a diff first.

That is the whole setup. The app is signed and notarized, and updates arrive from GitHub Releases on their own. Requires macOS 14 or later; the notch is optional (other Macs get a slim pill at top center).

### Windows

Agent Island runs on Windows 10 (1803 or later) and Windows 11, and looks the same as on the Mac. Windows has no notch, so it draws one: a small black island flush with the top centre of your main display, with the same dots, cards, panel, chats and Mote. A tray icon holds settings and doubles as a status light, and **Ctrl+Alt+I** opens the panel from anywhere.

1. [Download `AgentIsland-windows.zip`](https://github.com/abmbodj/AgentIsland/releases/latest/download/AgentIsland-windows.zip) and extract it to a folder you keep, such as `%LOCALAPPDATA%\Programs\AgentIsland`. Keep `agent-island.exe` and `island-hook.exe` together.
2. Start `agent-island.exe`. The build is not code-signed yet, so SmartScreen may ask first: choose **More info**, then **Run anyway**.
3. Press **Set Up**. As on the Mac, you see the exact config changes first. Turn on **Launch at login** from the tray menu.

What Windows doesn't have yet: automatic updates (download the new zip and replace the files), Codex TUI session names, and jumps reach the terminal window rather than its exact tab. [`docs/windows-parity.md`](docs/windows-parity.md) tracks every difference, and [`docs/windows-testing.md`](docs/windows-testing.md) walks through a full check.

## What it does

- **Status at a glance.** Five busy agents look like five quiet dots. Amber means an agent needs you, green means one finished. Nothing else competes for your attention.
- **Answer inline.** Approvals show **Allow / Deny / Allow for session**; questions show numbered answers. Every response has a 2-second undo.
- **Read and jump.** Click a session to read its conversation from the agent's own transcript, then jump to the terminal tab, pane or app it runs in.
- **Start a chat from the island.** Pick model, effort and mode, paste images, answer questions, review and revise a plan, then have it implement. Chats resume in the native CLI or desktop app.
- **Know your limits.** Claude and Codex usage sits behind a small eye in the panel, read live and only while the panel is open.
- **Keyboard when you want it.** **⌥⌘I** (**Ctrl+Alt+I** on Windows) gives the island the keyboard: ⌘Y allow, ⌘N deny, ⌘1–9 answer, J/K move, Esc undo or close. Rebind it in Settings.
- **Mote.** A small soot sprite lives in the island's left wing and shows what the core reported: asking, concerned, working, resting. It never replaces the signal, and Settings turns it off.

## Light and private

It runs all day beside your agents, so it costs less than any of them: **0% CPU when idle**, no polling while collapsed, **under 60 MB** of memory, a **10 MB** bundle, and a short-lived hook process that fails open the instant the island isn't running. Everything stays on your machine. The only network request is the optional update check. Uninstall restores your agents' config byte for byte. The full budgets are in [`PRODUCT.md`](PRODUCT.md).

## Build from source

Requires Xcode 26+, Rust (`brew install rustup && rustup default stable`) and XcodeGen.

```sh
cd core && cargo test      # state machine, installer, end-to-end hook → socket → core
scripts/install.sh         # Release build → /Applications
```

On Windows, from PowerShell (needs Rust from rustup.rs and the Visual Studio C++ Build Tools): `cd core; cargo test`, then `.\scripts\install.ps1` (release build → `%LOCALAPPDATA%\Programs\AgentIsland` with a Start menu shortcut; `-EditorExtension` also installs the VS Code / Cursor companion, `-Uninstall` removes it).

Debug aids: `~/Library/Application Support/AgentIsland/bin/island-hook status` prints the live session snapshot. Debug builds honour `AGENT_ISLAND_HOME` (a scratch home for integrations) and `AGENT_ISLAND_RENDER=/tmp/pill.png`.

### Layout

- `core/` Rust: session store, state machine, agent adapters, local socket server, installer, `island-hook`.
- `macos/` Swift/AppKit shell.
- `core/island-windows/` native Win32 shell for Windows: the island, panel and tray menu.
- `vscode-ext/` companion extension for precise VS Code and Cursor terminal jump.
- `fixtures/` real hook payloads used by tests.
- `docs/` plans, specs and manual checks. See [`DESIGN.md`](DESIGN.md) for the visual system.

### Releasing

One release carries both platforms. One-time on the Mac: `xcrun notarytool store-credentials AgentIsland` (Apple ID, team `ZC5949HH2P`, app-specific password).

1. On Windows, from a clean checkout of `main`, `.\scripts\release-windows.ps1 1.0.1` builds the Windows app, zips it and uploads it to a **draft** `v1.0.1` release pinned to that commit (`-DryRun` only builds the zip).
2. On the Mac, from a fresh clone at that same commit, `scripts/release.sh 1.0.1` builds, signs and notarizes the DMG, writes the appcast, adds them to that draft and publishes it as the latest release (`--dry-run` stops before publishing). Both scripts refuse a tree with local changes or a commit that isn't on `main`.

The Mac step publishes, so the release never goes out without the DMG and appcast the Mac updater reads. `AgentIsland.dmg` and `AgentIsland-windows.zip` are also published without a version in their names, so the download links above always point at the latest release.

---

<p align="center"><sub>Made by Abdoulaye Mbodj · <a href="LICENSE">MIT License</a> · <a href="CONTRIBUTING.md">Contributing</a> · <a href="SECURITY.md">Security</a></sub></p>
