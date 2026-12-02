# Testing Agent Island on Windows

Windows support is still in development. The current native tray host is not connected to the core and does not provide the macOS features yet. Do not use it to handle agent approvals.

## Download a CI build

Once a Windows CI run succeeds, open the repository’s **Actions** tab in GitHub, select the **Windows** workflow and the successful run for the branch or pull request, and download **agent-island-windows-unsigned** under Artifacts. Extract the zip and run `island-windows.exe`. The build is unsigned. No artifact is available until that job succeeds.

## Build locally

Install a current Rust toolchain for Windows, open PowerShell in the repository, and run:

```powershell
cd core
cargo test --workspace
cargo build --release -p island-windows
.\target\release\island-windows.exe
```

The workspace test suite currently has Unix-only fixtures and does not yet pass on Windows. To build just the preliminary tray host, run the build and executable commands even if the workspace tests fail.

## What to check

Find the Agent Island icon in the notification area, including its overflow area. Activate it with the mouse and keyboard, open its context menu, and select **Quit**. Restarting Windows Explorer should restore the icon while the process is running. The tray host currently displays a development message rather than the panel.

## Unverified on Windows

- Tray interaction, accessibility, Explorer restart recovery, multi-monitor and taskbar placement.
- Secure local IPC, hook delivery, process cleanup, terminal identity and tool discovery with installed agents.
- All panel features, Mote, conversations, plans, usage, diffs, integrations, startup, updates, and installation or removal.
- Idle CPU, wakeups, memory, startup time and installed size against the budgets in `PRODUCT.md`.

See [windows-parity.md](windows-parity.md) for the detailed status and known security and path limitations.
