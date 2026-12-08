# Windows test checklist for an agent

This checklist is for an AI coding agent, such as Claude Code or Codex, running on a Windows PC beside the person testing Agent Island. It covers every row in [`windows-parity.md`](windows-parity.md). The shorter [`windows-testing.md`](windows-testing.md) is the version for a person on their own.

## How to work through it

- **Split the work.** Run the **Agent** steps yourself in PowerShell. A **Person** step needs eyes or a mouse: say exactly what to do and what to look for, then wait for their answer. Never guess what the screen shows.
- **Record every step** in a results table, one row per ID: `ID | pass / fail / blocked / skipped | evidence`. Evidence means command output, the file contents, or the person's words. For a fail, write down what happened next to what was expected.
- **Report as you go.** Don't stop at the first failure. Mark it, note which later steps depend on it, and continue.
- **Don't fix code during the pass.** File each failure as a finding, with its ID, the steps to reproduce it, and the files involved. Fixes come afterwards, on a branch, under `AGENTS.md`.
- **Stay safe.** The app edits `~/.claude/settings.json` and `~/.codex/` only after the person presses Set Up, and it backs up each file first. Copy those files to a scratch folder yourself before step S1 as well, so you can always put them back. Never paste secrets into a chat or test message.
- **Keep the person's work safe.** Use a scratch project folder for agent tasks, for example `$env:TEMP\island-test`, with `git init` and one commit.

## E. Environment (Agent)

Record these first. Later failures often trace back to them.

| ID | Do | Record |
|----|----|--------|
| E1 | `[Environment]::OSVersion.Version; (Get-ItemProperty 'HKLM:\SOFTWARE\Microsoft\Windows NT\CurrentVersion').DisplayVersion` | Windows version and build. Windows 10 1803 or later is required for AF_UNIX. |
| E2 | `$PSVersionTable.PSVersion; (Get-Command pwsh -ErrorAction SilentlyContinue).Source` | Windows PowerShell and PowerShell 7 versions. |
| E3 | `Get-Command claude, codex, git, gh, sh, code, cursor -ErrorAction SilentlyContinue \| Select Name, Source` | Which tools exist and where. `sh` tells you whether Git Bash is on PATH. |
| E4 | `claude --version; codex --version` | Agent CLI versions. |
| E5 | Ask the person for their default terminal app and their display scale (Settings › Display), and whether there's a second monitor. | Terminal app, DPI, monitors. |
| E6 | `Test-Path "$env:APPDATA\Claude"` | Whether Claude Desktop is installed. |
| E7 | Back up `~/.claude/settings.json`, `~/.codex/hooks.json` and `~/.codex/config.toml` to `$env:TEMP\island-backup`. | The copied paths. |

## B. Build and install (Agent)

| ID | Do | Expect |
|----|----|--------|
| B1 | From `core\`: `cargo test --workspace` | Every test passes. |
| B2 | `cargo clippy --workspace --all-targets -- -D warnings -A clippy::style -A clippy::complexity` | No warnings. |
| B3 | From the repository root: `.\scripts\install.ps1` | It builds, then copies to `%LOCALAPPDATA%\Programs\AgentIsland`, adds `Agent Island.lnk` to the Start menu, and starts the app. |
| B4 | `Get-ChildItem "$env:LOCALAPPDATA\Programs\AgentIsland" \| Select Name, Length` | `agent-island.exe` and `island-hook.exe` are side by side. Record the sizes. |
| B5 | `Get-Process agent-island \| Select Id, WorkingSet64, StartTime` | One process. |
| B6 | Person: is there a tray icon? Check the `^` overflow too. | One icon, a dot. |
| B7 | Run the CI artifact instead, if you have one: unzip it and start `agent-island.exe` (quit the installed one first with `agent-island --quit`). | Same as B5 and B6. SmartScreen may ask once, since the build is unsigned. |

## S. Setup and integrations

| ID | Who | Do | Expect |
|----|-----|----|--------|
| S1 | Person | On first run, read the panel. | **Set up Agent Island** lists each change with its file path and the lines it adds. |
| S2 | Person | Press **Set Up**. | The session list shows. |
| S3 | Agent | `Get-Content ~/.claude/settings.json` | Hooks call `"…\AgentIsland\bin\island-hook.exe" claude` as a double-quoted path, and your own keys are unchanged. Diff it against the E7 backup. |
| S4 | Agent | `Get-Content ~/.codex/hooks.json, ~/.codex/config.toml` | Codex hooks are added. If the file used CRLF line endings, it still does: check with `(Get-Content -Raw f) -match "`r`n"`. |
| S5 | Agent | `Get-ChildItem "$env:LOCALAPPDATA\AgentIsland\backups"` | One backup for each file that was edited. |
| S6 | Agent | `Test-Path "$env:LOCALAPPDATA\AgentIsland\island.sock"; (Get-Acl "$env:LOCALAPPDATA\AgentIsland").Access \| Select IdentityReference` | The socket exists. Only you, SYSTEM and Administrators have access. |
| S7 | Agent | `& "$env:LOCALAPPDATA\AgentIsland\bin\island-hook.exe" status` | Prints a JSON snapshot within 2 seconds. |
| S8 | Agent | Status line: if `settings.json` had a `statusLine`, check that it's wrapped as `island-hook.exe statusline -- <original>`. Then run `claude` once and confirm the original status line still shows. | Wrapped, and still shows. If the original contains `" $ % !`, a backquote, `\\` or a trailing `\`, it should be left unwrapped. |
| S9 | Agent | `Get-ItemProperty HKCU:\Software\AgentIsland` | `setupDone` is `1`. |

## H. Hooks reach the island

Find out which shell the CLIs run hooks through. This is the biggest unknown on Windows.

| ID | Who | Do | Expect |
|----|-----|----|--------|
| H1 | Person | In Windows Terminal (PowerShell), `cd` to the scratch folder, run `claude`, and give it a small task. | Within 2 seconds the session shows in the panel as **Working**, and the tray dot turns white. |
| H2 | Agent | `island-hook.exe status` | The session appears with its folder and terminal PIDs. Record `WT_SESSION` or `TERM_PROGRAM` if they're in it. |
| H3 | Agent | Check the CLI's own log, or ask the person whether Claude printed a hook error. | No hook errors. If there are any, record the shell named in the error (Git Bash, cmd or PowerShell). |
| H4 | Person | Repeat H1 with PowerShell 7 (`pwsh`) as the terminal shell, then with cmd. | Same as H1. |
| H5 | Person | Repeat H1 with `codex`. | A Codex session appears. |
| H6 | Person | Repeat H1 in the VS Code (or Cursor) integrated terminal. | The session appears, with `TERM_PROGRAM=vscode` in H2. |
| H7 | Person | Finish the task and let Claude go idle. | The row moves to finished, the tray dot turns green, and the finish sound plays (Asterisk). |
| H8 | Agent | Quit the island (`agent-island --quit`) and run a Claude prompt. | Claude doesn't hang. A non-blocking hook error is acceptable; record its wording. Start the island again afterwards. |

## A. Attention cards

| ID | Who | Do | Expect |
|----|-----|----|--------|
| A1 | Person | Ask Claude to run a command that needs approval, such as `git status` in a fresh profile. | A sound plays, the tray dot turns amber, and the panel opens by itself without taking focus from the terminal. The card shows **Deny**, **Answer in Claude** (only if releasable), **Allow** and **Allow for session**. |
| A2 | Person | Click **Allow**. | It shows **Undo (2s)** and counts down, then Claude goes on. |
| A3 | Person | Trigger another approval, click **Deny**, then **Undo** within 2 s. | The card comes back, and Claude is still waiting. |
| A4 | Person | **Allow for session**, then trigger the same tool again. | No second card. |
| A5 | Person | Ask "ask me which of red, green or blue to use". Click the panel, then press **2**. | Green is picked, after the undo window. |
| A6 | Person | Ask a multi-select question. | Options toggle. **Submit** sends all of them. |
| A7 | Person | Ask for a free-text ("other") answer, then ask for a secret-style answer. | Typed text goes through. A secret answer is masked and cleared once it's taken. |
| A8 | Person | Ask Claude to ask two questions at once. | It sends only after both are answered. |
| A9 | Person | Have Claude make a plan in plan mode. | A plan card. **Read plan** opens the conversation with the plan under it. |
| A10 | Person | While a card waits, click the agent's terminal window. | The releasable request is released (the card goes away) and the question is answered in the terminal. |
| A11 | Person | Tray menu › **Pause monitoring**, then trigger an approval. | Grey ring, the tooltip says paused, and no card. Unpause afterwards. |
| A12 | Person | Tray menu: turn off **Sound for new requests** and **Open for new requests**, then trigger an approval. | No sound, and the panel stays closed, but the tray dot turns amber. Turn both back on. |

## L. Panel and list

| ID | Who | Do | Expect |
|----|-----|----|--------|
| L1 | Person | Click the tray icon, run `agent-island.exe` a second time, and press **Ctrl+Alt+I** twice. | The tray click and second launch open the same panel, against the taskbar and centred on the icon. The hotkey toggles it. There's never a second icon. |
| L2 | Person | Click outside the panel, then open it and press **Esc**. | It closes both times. |
| L3 | Person | Start 4 or more sessions. | Sections, pills and elapsed times look right. The list pages instead of scrolling. |
| L4 | Person | Press **Ctrl+F** and type part of a session's title. **Enter** opens the top result. | It filters the sessions. |
| L5 | Person | Right-click a row › **Rename session…** and give it a new name. | The new title shows. `Get-ItemProperty HKCU:\Software\AgentIsland` has it under the macOS key. |
| L6 | Person | Right-click › **Archive session**. | The row leaves the list, and the archive keeps it. |
| L7 | Person | Open a finished session. | Its green state clears (`viewed`). |
| L8 | Person | Hover the tray icon. | The tooltip gives the summary in words. |
| L9 | Person | Restart Explorer from Task Manager. | The tray icon comes back. |
| L10 | Person | Move the taskbar to another edge, if possible, and put the panel on a second monitor with a different scale. | The panel sits against the taskbar on that monitor, with crisp text at the right size. |
| L11 | Person | Switch Windows between light and dark mode. | The panel and tray dot stay legible in both. |

## C. Conversations and chats

| ID | Who | Do | Expect |
|----|-----|----|--------|
| C1 | Person | Click a session row. | The wide panel shows the history: Markdown, code blocks, tool rows that open and close, folded shell runs, subagent cards, and **Show earlier messages** on long ones. |
| C2 | Person | Click **Copy** on a code block and paste it into Notepad. | Exactly that block. |
| C3 | Person | Find a turn that edited files. | The edit summary ("Edited N files +a −b") and each file's counts. |
| C4 | Person | Find a turn with an image. | It shows as a count. That's known partial, not a failure. |
| C5 | Person | **New chat** (`+`): pick Claude and the scratch folder, type a message, press **Enter**. | The reply streams in. **Shift+Enter** makes a new line. |
| C6 | Person | Click the mode, model and effort chips in turn. | Each click moves to the next value. The values come from the installed CLI, and the chips wrap when the panel is narrow. Pick an effort the model lacks: it snaps down. |
| C7 | Person | Toggle **Fast** and **Ultracode** where they're offered. | They appear only for models that offer them. |
| C8 | Person | Click **/**. | A menu of slash commands. Choosing one starts the message with it. |
| C9 | Person | **Image…**: attach a PNG and a JPEG. Then take a screenshot with Win+Shift+S and press **Ctrl+V** in the message box. | The chip counts 3 images. Clicking it removes them. Copying text from Excel must paste text, not an image. |
| C10 | Person | Send a message while a turn runs. | It's queued above the composer. **Send now** steers it into the turn, and **×** removes it. |
| C11 | Person | Click **Stop** during a turn. | The turn stops, and no console window flashes. |
| C12 | Agent | During C11, run `Get-Process claude, node -ErrorAction SilentlyContinue`. | No processes are left from that chat's tree. |
| C13 | Person | In a chat, trigger a permission request, then a single question, then a multi-question. | The inline cards work, and **Skip** declines. |
| C14 | Person | In a Claude chat, get a plan and use **Revise with message** (with feedback in the box; with an empty box it asks for some), then **Implement**. Try **Reject** on another plan. | Each decision is sent. |
| C15 | Person | Sign Claude out in its CLI (skip this if you don't want to sign in again), then send a chat message. | The **Sign in** banner. Clicking it runs login and resends the message. |
| C16 | Person | Kill the chat's process from Task Manager in the middle of a turn. | The "stopped unexpectedly" banner, and **Try again** resends. |
| C17 | Person | Click **Delete** on an island chat. | It changes to **Delete for good**. A second click deletes; anything else cancels. |

## N. Navigation and handoff

| ID | Who | Do | Expect |
|----|-----|----|--------|
| N1 | Person | Minimise Windows Terminal, then right-click a session › **Show terminal**. | The window is restored and brought forward. It reaches the window, not the tab: known partial. |
| N2 | Person | Same as N1 for a session in VS Code, without the extension. | VS Code comes forward. |
| N3 | Agent | `.\scripts\install.ps1 -EditorExtension`, then `code --list-extensions \| Select-String agent-island` | The extension is listed. |
| N4 | Person | Repeat N2 with two integrated terminals open. | It shows the exact terminal the agent runs in. |
| N5 | Person | In a finished chat, choose **Open in Terminal**. | A new console window resumes the chat with the agent's own command. The chat shows "Continued in Terminal" in place of the composer. |
| N6 | Person | **Continue in Terminal** again. | Another window opens and resumes the chat. |
| N7 | Person | Choose **Open in Terminal** during a running turn, then close the panel. | It waits, can be cancelled, and opens when the turn ends, even with the panel closed. |

## P. Footer and pull requests

| ID | Who | Do | Expect |
|----|-----|----|--------|
| P1 | Person | Click the eye (or press **Ctrl+U**). | Claude and Codex limits, resets and credits. Hiding the meters persists (`usageShown`). |
| P2 | Agent | With the meters hidden, or the panel closed, run `Get-CimInstance Win32_Process -Filter "Name like 'codex%'" \| Select ProcessId, CommandLine` every 30 s for 2 minutes. | No `codex app-server` starts. With the meters shown and the panel open, one starts about once a minute and exits within seconds. |
| P3 | Person | In the scratch repository (with a GitHub remote and `gh auth status` OK), have a session commit on a branch, then right-click its row. | **Open pull request into main**, plus one item for each other base. |
| P4 | Person | Choose it, then choose **Cancel pull request** while one is being written on a second branch. | The PR opens in the browser and the item becomes **View pull request**. The cancel stops the second one. |
| P5 | Person | Make one fail (for example with no remote). | The reason is shown, and **Retry pull request into** (the chosen base) goes into that same base. |

## Y. System integration

| ID | Who | Do | Expect |
|----|-----|----|--------|
| Y1 | Person | Tray › **Launch at login** on, then sign out and back in. | The app starts. `Get-ItemProperty HKCU:\Software\Microsoft\Windows\CurrentVersion\Run` has `Agent Island`. |
| Y2 | Person | Turn it off. | The value is gone. |
| Y3 | Agent | Start another app that registers Ctrl+Alt+I first, if one is handy, then start the island. | The tray icon still opens the panel. |
| Y4 | Person | With Narrator on, Tab through the panel. | A visible focus ring. Narrator reads each button by name and announces each state in words. |
| Y5 | Person | Tray › **Remove Integrations…** and confirm. | Agent Island's entries leave the files, and your own settings stay. Agent: diff each file against the E7 backup, and they should match apart from formatting the app didn't touch. |
| Y6 | Person | Tray › **Set Up Agent Island…**, then press **Set Up**. | The setup screen lists the changes again, and Set Up adds the hooks back. |
| Y7 | Agent | `agent-island --quit` | The icon goes away, the socket is removed, and chat processes stop. |

## W. Weight (Agent)

Check these against the budgets in `PRODUCT.md`.

| ID | Do | Expect |
|----|----|--------|
| W1 | With the panel closed and agents idle for 2 minutes: `Get-Process agent-island \| Select CPU, WorkingSet64`, taken 60 s apart. | CPU time doesn't grow, so idle is about 0%. Working set is under 60 MB. |
| W2 | Same, with the panel open on a conversation. | CPU while open is small, and it drops back to idle once closed. |
| W3 | Quit, start the app again, and right away run `Get-CimInstance Win32_Process \| ? ParentProcessId -eq (Get-Process agent-island).Id`. Ask the person whether the tray icon appeared at once. | Startup spawns nothing (no child processes, setup already done), and the icon is instant. |
| W4 | Size of the B4 folder. | Under the 15 MB bundle budget. |
| W5 | Run a hook with the island quit, and time it: `Measure-Command { '{}' \| island-hook.exe claude }`. | It fails open quickly, well under a second. |

## U. Open questions to answer

These come from the "unverified" notes in `windows-parity.md`. Answer each one in the report.

1. Which shell do Claude Code and Codex run hooks through on Windows (H3, H4)? If it's PowerShell, the hook command needs `& "path"`.
2. Does the Git Bash (`sh`) status-line path work (S8)?
3. Does Codex for Windows expose its app-server socket, so a running Codex session attaches instead of staying a handoff?
4. Does `%APPDATA%\Claude` hold Claude Desktop sessions, and do they show (E6)?
5. Are there Windows link schemes for Claude Desktop and Codex Desktop, so handoff could offer them?
6. Is CLI discovery right with real installs (`.cmd` from npm, `.exe` from `~/.local/bin`)?

## R. Report

Finish with:

- The environment block (E1–E6).
- The results table for every ID.
- The failures, each with steps to reproduce, the expected and actual result, and a guess at the file (`core/island-windows/src/win/…` or `island-core/src/platform/windows.rs`).
- The answers to section U.
- What you couldn't test, and why.

Then put back the E7 backups if the person wants their old config, and delete `$env:TEMP\island-test`.
