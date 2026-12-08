#!/usr/bin/env python3
"""Present Agent Island live: fake sessions with transcripts, and cards that wait for a real click.

No agent, account or network is used. Enter moves to the next scene (or skips a card), Ctrl-C ends.
The sessions are invented; nothing is run, edited or sent. Usage is left alone, so it is your real usage.
Each session gets its own Terminal window, so "jump" has a real place to land.
"""
import json, os, select, shlex, shutil, signal, socket, subprocess, sys, tempfile, termios, time, uuid

APP = "/Applications/Agent Island.app"
SOCKET = os.path.expanduser("~/Library/Application Support/AgentIsland/island.sock")
RUN = uuid.uuid4().hex[:6]
BOLD, DIM, OFF = "\033[1m", "\033[2m", "\033[0m"
sessions = []


def connect(agent, payload, env=None, tty=None):
    """Speak to the island the way its hook does, so each session can name its own terminal tab."""
    link = socket.socket(socket.AF_UNIX)
    link.settimeout(3)
    link.connect(SOCKET)
    message = {"v": 1, "agent": agent, "payload": json.dumps(payload), "env": env or {}, "tty": tty, "pids": []}
    link.sendall((json.dumps(message) + "\n").encode())
    return link


def reply(link):
    """What the island answered, or "" when it had nothing to say."""
    data = b""
    try:
        while not data.endswith(b"\n"):
            chunk = link.recv(65536)
            if not chunk:
                break
            data += chunk
        return json.loads(data).get("stdout") or ""
    except (OSError, ValueError):
        return ""
    finally:
        link.close()


def open_terminal(folder, session_id, log, agent, project):
    """A Terminal window showing this session, opened behind whatever is in front. Returns its tty, or None."""
    tty_file = os.path.join(folder, session_id + ".tty")
    launcher = os.path.join(folder, session_id + ".command")
    view = [sys.executable, os.path.abspath(__file__), "--view", log, agent, project, tty_file]
    with open(launcher, "w") as f:
        f.write("#!/bin/sh\nexec " + " ".join(map(shlex.quote, view)) + "\n")
    os.chmod(launcher, 0o700)
    subprocess.run(["open", "-g", "-a", "Terminal", launcher], check=False)
    for _ in range(100):
        if os.path.exists(tty_file) and os.path.getsize(tty_file):
            with open(tty_file) as f:
                return f.read()
        time.sleep(0.1)
    return None


def render(line, agent):
    """One transcript line, drawn roughly the way the agent's own terminal would."""
    if agent == "codex":
        p = line["payload"]
        if p["type"] == "user_message":
            return f"{BOLD}› {p['message']}{OFF}"
        if p["type"] == "agent_message":
            return f"• {p['message']}"
        item = p["item"]
        return f"• Ran {item['command']}\n{DIM}  └ {item['aggregated_output']}{OFF}"
    content = line["message"]["content"]
    if isinstance(content, str):
        return f"{BOLD}> {content}{OFF}"
    block = content[0]
    if block["type"] == "text":
        return f"⏺ {block['text']}"
    if block["type"] == "tool_result":
        return f"{DIM}  ⎿  {block['content']}{OFF}"
    args = block["input"]
    detail = args.get("command") or args.get("pattern") or args.get("description")
    detail = detail or os.path.basename(args.get("file_path", ""))
    return f"⏺ {BOLD}{block['name']}{OFF}({detail})"


def view(log, agent, project, tty_file):
    """What runs inside a session's Terminal window: its conversation, as it happens."""
    name = "Claude Code" if agent == "claude" else "Codex"
    # Same size and place for every window, so only the one you jumped to shows.
    print(f"\033]0;{project} · {name}\007\033[8;28;96t\033[3;180;140t\033[2J\033[3J\033[H", end="")
    print(f"{BOLD}{project}{OFF} {DIM}· {name}{OFF}\n", flush=True)
    with open(tty_file, "w") as f:
        f.write(os.path.basename(os.ttyname(1)))
    seen = 0
    while os.path.exists(log):
        try:
            with open(log) as f:
                lines = [line for line in f.readlines() if line.endswith("\n")]
        except OSError:
            break
        for line in lines[seen:]:
            print(render(json.loads(line), agent) + "\n", flush=True)
        seen = len(lines)
        time.sleep(0.3)


class Session:
    def __init__(self, agent, project, folder):
        self.agent, self.id = agent, f"stage-{RUN}-{project}"
        self.cwd = os.path.expanduser(f"~/code/{project}")
        self.log = os.path.join(folder, f"{self.id}.jsonl")
        open(self.log, "w").close()
        self.alive = subprocess.Popen(["sleep", "7200"], start_new_session=True)
        # The island only treats you as "already looking" while this exact tab is in front.
        self.env = {"CLAUDE_PID": str(self.alive.pid)}
        self.tty = open_terminal(folder, self.id, self.log, agent, project)
        if self.tty:
            self.env.update(TERM_PROGRAM="Apple_Terminal", __CFBundleIdentifier="com.apple.Terminal")
        sessions.append(self)
        self.event("SessionStart", source="startup")

    def payload(self, event, **more):
        return dict(session_id=self.id, cwd=self.cwd, transcript_path=self.log, hook_event_name=event, **more)

    def send(self, event, **more):
        return connect(self.agent, self.payload(event, **more), self.env, self.tty)

    def event(self, event, **more):
        reply(self.send(event, **more))

    def write(self, line):
        with open(self.log, "a") as f:
            f.write(json.dumps(line) + "\n")

    def you(self, text):
        if self.agent == "claude":
            self.write({"type": "user", "uuid": uuid.uuid4().hex, "message": {"content": text}})
        else:
            self.write({"type": "event_msg", "payload": {"type": "user_message", "message": text}})
        self.event("UserPromptSubmit", prompt=text)

    def says(self, text):
        if self.agent == "claude":
            self.write({"type": "assistant", "uuid": uuid.uuid4().hex,
                        "message": {"content": [{"type": "text", "text": text}]}})
        else:
            self.write({"type": "event_msg", "payload": {"type": "agent_message", "message": text}})

    def starts(self, tool, args):
        call = "toolu_" + uuid.uuid4().hex[:12]
        if self.agent == "claude":
            self.write({"type": "assistant", "uuid": uuid.uuid4().hex, "message": {"content": [
                {"type": "tool_use", "id": call, "name": tool, "input": args}]}})
        self.event("PreToolUse", tool_name=tool, tool_input=args, tool_use_id=call)
        return call

    def ends(self, call, tool, args, output, failed=False):
        if self.agent == "claude":
            self.write({"type": "user", "uuid": uuid.uuid4().hex, "message": {"content": [
                {"type": "tool_result", "tool_use_id": call, "content": output, "is_error": failed}]}})
        else:
            self.write({"type": "event_msg", "payload": {"type": "item_completed", "item": {
                "type": "CommandExecution", "id": call, "command": args.get("command", tool),
                "aggregated_output": output, "exit_code": int(failed)}}})
        self.event("PostToolUse", tool_name=tool, tool_input=args, tool_use_id=call)

    def did(self, tool, args, output):
        self.ends(self.starts(tool, args), tool, args, output)

    def ask(self, tool, args):
        """Raise a card and wait for the click. Returns (call, decision); decision is None if skipped."""
        call = self.starts(tool, args)
        forget_typing()
        waiting = self.send("PermissionRequest", tool_name=tool, tool_input=args, tool_use_id=call)
        waiting.settimeout(None)  # it answers when you click
        print(f"{DIM}  waiting for your click in the island (Enter skips){OFF}")
        while True:
            ready = select.select([0, waiting], [], [])[0]
            if waiting in ready:
                break
            enter()
            waiting.close()
            return call, None
        try:
            return call, json.loads(reply(waiting))["hookSpecificOutput"]["decision"]
        except (ValueError, KeyError):
            return call, None

    def approve(self, tool, args, output, then):
        call, decision = self.ask(tool, args)
        if decision and decision["behavior"] == "deny":
            self.ends(call, tool, args, "Denied from Agent Island", failed=True)
            self.says("Understood, I won't do that.")
            print("  → denied")
        else:
            self.ends(call, tool, args, output)
            self.says(then)
            print("  → allowed" if decision else "  → skipped")

    def done(self, text):
        self.says(text)
        self.event("Stop", last_assistant_message=text, background_tasks=[])


def forget_typing():
    """A key pressed earlier must not skip the next card or scene."""
    if os.isatty(0):
        termios.tcflush(0, termios.TCIFLUSH)


def enter():
    if not os.read(0, 1024):
        raise KeyboardInterrupt


def scene(title, say, do):
    print(f"\n{BOLD}{title}{OFF}\n  Say: {say}\n  Do:  {do}")


def pause():
    forget_typing()
    print(f"{DIM}  Enter for the next scene{OFF}")
    enter()


def real_sessions():
    try:
        rows = json.loads(reply(connect("query", {})))["sessions"]
        return [s["project"] for s in rows if not s["id"].startswith("stage-") and s["state"] != "ended"]
    except (OSError, ValueError, KeyError):
        return []


def close_terminals():
    """Best effort: a window that stays only says the process ended."""
    ttys = ", ".join(f'"/dev/{s.tty}"' for s in sessions if s.tty)
    if not ttys:
        return
    script = f'''tell application "Terminal"
            repeat with w in (every window)
                try
                    if {{{ttys}}} contains (tty of selected tab of w) and not busy of selected tab of w then close w
                end try
            end repeat
        end tell'''
    try:
        subprocess.run(["osascript", "-e", script], check=False, capture_output=True, timeout=10)
    except subprocess.TimeoutExpired:
        pass


def show(folder):
    web = Session("claude", "website", folder)
    web.you("The pricing page jumps around while it loads. Fix it.")
    web.did("Read", {"file_path": web.cwd + "/src/Pricing.tsx"}, "export function Pricing() { ... }")
    web.did("Edit", {"file_path": web.cwd + "/src/Pricing.tsx", "old_string": "<img src={hero} />",
                     "new_string": "<img src={hero} width={1200} height={630} />"}, "Updated")
    web.done("The hero image had no size, so the page moved when it arrived. I set its width and height.\n\n"
             "- Layout shift: **0.31 → 0.00**\n- One line changed in `Pricing.tsx`")

    api = Session("claude", "payments-api", folder)
    api.you("Customers were charged twice when they retried checkout. Make it impossible.")
    api.says("I'll find where the charge is created, then make retries reuse the same request.")
    api.did("Read", {"file_path": api.cwd + "/src/charge.ts"}, "export async function charge(order) { ... }")

    app = Session("claude", "mobile-app", folder)
    app.you("Add offline support to the order history screen.")
    app.starts("Grep", {"pattern": "useOrders"})

    infra = Session("codex", "infra", folder)
    infra.you("Move the staging database to a smaller instance.")
    infra.did("Bash", {"command": "grep -n instance_class staging.tf"}, 'instance_class = "db.r6g.large"')

    scene("1. The glance", "Four agents are working while I do something else. One already finished.",
          "Point at the notch. Don't click yet.")
    pause()

    scene("2. Read and jump", "I can read any conversation without hunting for its window.",
          "Open the panel, click any session, then use jump. Its terminal opens over the picture. Click the picture to return.")
    pause()

    scene("3. It finds you", "I'm in another app, maybe on another screen. When an agent needs me, the card comes to me.",
          "Press Enter, then switch to your browser or slides. In 5 seconds the card opens. Click Allow.")
    pause()
    time.sleep(5)
    api.approve("Bash", {"command": "npm test -- charge", "description": "Run the checkout tests"},
                "Tests: 12 passed, 1 failed (retry creates a second charge)",
                "Reproduced: a retry creates a second charge. Adding an idempotency key.")

    scene("4. Review a change", "I see the exact diff before it happens.", "Read the red and green lines, then Allow.")
    api.approve("Edit", {"file_path": api.cwd + "/src/charge.ts",
                         "old_string": "return stripe.charges.create(order)",
                         "new_string": "return stripe.charges.create(order, {\n  idempotencyKey: order.id,\n})"},
                "Updated", "Retries now reuse the order's key, so Stripe charges once.")

    scene("5. Answer a question", "When it needs a decision, I answer right here.", "Pick an answer in the island.")
    question = {"questions": [{"question": "How long should orders stay available offline?", "header": "Offline",
                               "multiSelect": False, "options": [
                                   {"label": "7 days", "description": "Smallest footprint"},
                                   {"label": "30 days", "description": "Covers most returns"},
                                   {"label": "Forever", "description": "Until sign out"}]}]}
    call, decision = app.ask("AskUserQuestion", question)
    answers = (decision or {}).get("updatedInput", {}).get("answers") or {"How long": "30 days"}
    chosen = ", ".join(str(v) for v in answers.values())
    app.ends(call, "AskUserQuestion", dict(question, answers=answers), f"The user chose {chosen}")
    app.says(f"Keeping orders for {chosen}.")
    print(f"  → {chosen}")

    scene("6. Codex too", "It's not only Claude Code. Codex shows up the same way.", "Click Allow or Deny.")
    infra.approve("Bash", {"command": "terraform plan -target=aws_db_instance.staging",
                           "description": "Preview the resize without applying it"},
                  "Plan: 0 to add, 1 to change, 0 to destroy.", "Preview is clean: one instance changes size.")

    scene("7. Subagents", "Agents delegate, and I can still see what each helper is doing.",
          "Open the panel and look under payments-api.")
    api.starts("Agent", {"description": "Check other payment paths", "subagent_type": "Explore",
                         "prompt": "Find every place a charge is created."})
    api.event("SubagentStart", agent_id="helper", agent_type="Explore")
    api.event("PreToolUse", agent_id="helper", tool_name="Grep", tool_input={"pattern": "charges.create"})
    pause()

    scene("8. Review a plan", "Before a big change I get the plan, readable, in the same place.",
          "Expand the plan and read it. Don't press its buttons, then press Enter here.")
    plan = ("# Offline order history\n\n1. Cache orders on device\n2. Show cached orders first, then refresh\n"
            f"3. Expire entries after **{chosen}**\n4. Add an offline banner\n\n"
            "| Risk | Answer |\n| --- | --- |\n| Stale status | Show last updated time |")
    args = {"plan": plan}
    call = app.starts("ExitPlanMode", args)
    app.event("PermissionRequest", tool_name="ExitPlanMode", tool_input=args, tool_use_id=call)
    pause()
    app.ends(call, "ExitPlanMode", args, "Plan accepted")

    scene("9. Done", "Green means finished. Nothing else competes for my attention.",
          "Watch the dots turn green. Open usage with the eye in the panel.")
    api.event("SubagentStop", agent_id="helper")
    api.done("Double charges are fixed and every payment path uses the key. 13 of 13 tests pass.")
    app.done("Order history now works offline.")
    infra.done("The change is ready to apply when you are.")

    print(f"\n{BOLD}Close:{OFF} Local only, no account, 0% CPU when idle.\n{DIM}  Enter to clear the demo{OFF}")
    enter()


def main():
    subprocess.run(["open", APP], check=False)
    time.sleep(1.5)
    if not os.path.exists(SOCKET):
        sys.exit("Open Agent Island and press Set Up first.")
    os.system("clear")
    print(f"{BOLD}Agent Island demo{OFF}  (all sessions are invented; nothing real runs)")
    others = real_sessions()
    if others:
        print("\nThese REAL sessions will also be visible. Close any you don't want an audience to read:")
        for name in others:
            print(f"  - {name}")
    print(f"{DIM}\n  Enter to start{OFF}")
    folder = tempfile.mkdtemp(prefix="island-stage-")
    try:
        enter()
        show(folder)
    except KeyboardInterrupt:
        pass
    finally:
        for s in sessions:
            s.alive.kill()
            try:
                s.event("SessionEnd", reason="other")
            except OSError:
                pass
        shutil.rmtree(folder, ignore_errors=True)  # each terminal view ends when its transcript goes
        time.sleep(1)
        close_terminals()
        print("\nDemo cleared.")


def stop(*_):
    raise KeyboardInterrupt


if __name__ == "__main__":
    if sys.argv[1:2] == ["--view"]:
        view(*sys.argv[2:])
        sys.exit()
    signal.signal(signal.SIGHUP, stop)  # closing the window still clears the demo
    signal.signal(signal.SIGTERM, stop)
    main()
