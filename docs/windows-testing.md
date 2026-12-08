# Testing Agent Island on Windows

Agent Island for Windows hasn't been run on a real PC yet. CI builds and tests it on `windows-latest`, but nobody has clicked through the app. This guide covers getting a build, running it, and what to check. Report anything that differs from the "Expect" lines. For a full pass with a coding agent helping, use [`windows-agent-checklist.md`](windows-agent-checklist.md).

## 1. Get a build

**From CI (no toolchain needed).**

1. Open the pull request on GitHub and go to **Checks**, then the **CI** workflow run.
2. At the bottom of the run's **Summary** page, under **Artifacts**, download **agent-island-windows-unsigned**.
3. Unzip it anywhere, for example `%LOCALAPPDATA%\Programs\AgentIsland`. It holds `agent-island.exe` and `island-hook.exe`, and the two must stay in the same folder.

The build is unsigned, so SmartScreen may say "Windows protected your PC". Choose **More info**, then **Run anyway**. Artifacts expire after 14 days.

**From source.** You need the Rust toolchain from rustup.rs, with the MSVC build tools it asks for. In PowerShell, from the repository root:

```powershell
.\scripts\install.ps1
```

This builds a release, copies it to `%LOCALAPPDATA%\Programs\AgentIsland`, adds a Start menu shortcut, and starts it. To remove it, run `.\scripts\install.ps1 -Uninstall`.

## 2. Before you start

- Install Claude Code and/or Codex as usual, so `claude` or `codex` runs from a new terminal.
- Windows 11 is the main target. Windows 10 should work, but the panel there has square corners.
- If a test goes wrong, the app's data is in `%LOCALAPPDATA%\AgentIsland` and its settings in `HKCU\Software\AgentIsland`.

## 3. Click through

| # | Do | Expect |
|---|----|--------|
| 1 | Start `agent-island.exe`. | A tray icon appears (look in the overflow `^` if hidden). On first run, the panel opens on **Set up Agent Island** and lists the hooks it will add, with file paths. |
| 2 | Click **Set Up**. | The list screen shows. `%USERPROFILE%\.claude\settings.json` now has hooks calling `%LOCALAPPDATA%\AgentIsland\bin\island-hook.exe`, and a backup is in `%LOCALAPPDATA%\AgentIsland\backups`. |
| 3 | Start the app a second time. | No second icon appears. The first instance's panel opens. |
| 4 | In Windows Terminal, run `claude` in a project and give it a task. | Within a second or two the session appears in the panel as **Working**, and the tray icon changes. |
| 5 | Ask Claude to run a command that needs approval. | A sound plays and the panel opens by itself with an approval card: **Deny**, **Answer in Claude Code**, **Allow** and **Allow for session**. |
| 6 | Click **Allow**. | The button turns into **Undo (2s)** and counts down. After that, Claude goes on in the terminal. |
| 7 | Ask Claude a question with options (for example, "ask me which color to use"). | A question card shows numbered options. Pressing **1** picks the first option. A panel that opened by itself doesn't take the keyboard from your terminal, so click it first. |
| 8 | Click a session row. | Its conversation opens in the wide panel, with Markdown, code blocks and tool rows. Clicking a tool row's arrow opens and closes it. |
| 9 | Right-click a session row. | A menu offers **Show terminal**, **Rename session…** and **Archive session**. **Show terminal** brings Windows Terminal (or VS Code) to the front. |
| 10 | Click **New chat** (`+`), pick the agent and folder, type a message and press **Enter**. | A chat starts and its reply streams into the transcript. **Stop** ends it. |
| 11 | Press **Ctrl+Alt+I**. | The panel toggles. Clicking elsewhere hides it. |
| 12 | With the panel open, press **Tab**, **Shift+Tab**, **Enter** and **Esc**. | Focus moves through the controls with a visible focus ring. Enter presses the focused control or sends the focused field (Shift+Enter is a new line in the composer). Esc goes back, then closes. Narrator reads each button's name. |
| 13 | Move the taskbar to the left, top or right edge (on Windows 10, or with a tool on Windows 11). | The panel opens next to the taskbar, on the same monitor. |
| 14 | Right-click the tray icon and turn on **Launch at login**, then sign out and back in. | The app starts after sign-in. The value is in `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`. |
| 15 | Right-click the tray icon and choose **Pause monitoring**. | The tray dot becomes a grey ring and its tooltip says monitoring is paused. Choose it again to resume. |
| 16 | Restart Explorer from Task Manager. | The tray icon comes back. |
| 17 | In the tray menu, turn off **Sound for new requests**, then trigger another approval. | No sound plays; the card still appears. The other switches (**Open for new requests**, **Sound when a session finishes**) work the same way. |
| 18 | In an island chat's conversation, click **Delete**. | It changes to **Delete for good**. A second click deletes the chat; anything else cancels. |
| 19 | Choose **Remove Integrations…** from the tray menu and confirm. | Agent Island's hooks leave `settings.json` and the other edited files; your own settings stay. **Set Up Agent Island…** adds them again. |
| 20 | Choose **Quit Agent Island** from the tray menu. | The icon goes away, and any chat started from the panel stops. `install.ps1` quits the app the same way before it replaces it. |

## 4. Unverified on Windows

Nobody has seen these run yet. Each is reasoned from the code and covered by CI only where noted.

- The whole UI: tray icon drawing, panel placement, DPI scaling across monitors, dark colors, Narrator names, and keyboard focus.
- Hooks under PowerShell 7 as the default shell, and the Claude status line through Git Bash's `sh`. CI runs the hooks and the status line through `cmd` only.
- **Show terminal**: it finds the window that owns the agent's process tree. It reaches the window but not the tab, because Windows Terminal has no tab API.
- The Codex app-server attach, and Codex's own Windows paths.
- Sounds: Windows' default notification sound plays for a new request, and the Asterisk sound when a session finishes.
- Launch at login after a real sign-out.

See `docs/windows-parity.md` for every feature's status, including what's still missing compared with the Mac app.
