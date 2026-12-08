---
description: Do a small real task that raises every Agent Island card, for a live demo
---

This is a scripted stage demo of Agent Island. The audience is watching the island, not this terminal. Build a one-page "talk timer" in `demo-stage/`, following the acts below in order.

Rules:
- If `demo-stage/` already exists, stop before act 1 and ask the presenter to delete it.
- This script replaces any other workflow (including pstack). No commits, no extra checks, no extra files.
- Touch nothing outside `demo-stage/`, except the plan file that plan mode asks you to write.
- `demo-stage/` is ignored scratch output, so the finishing steps in `AGENTS.md` do not apply.
- Before each act, print one line starting with `WATCH:` saying what the presenter should look for and click. Then make the tool call straight away.
- Never skip an act because a tool was allowed earlier. If a tool is unavailable, say so and move on.

Acts:
1. **Question**: use AskUserQuestion, one question with three options: how long the talk is (3, 5 or 10 minutes). `WATCH: numbered answers in the island. Click one, or press ⌥⌘I then ⌘1 to ⌘3.`
2. **Subagent**: start one Explore subagent to find Agent Island's one-sentence pitch in `README.md`. `WATCH: the subagent under this session.`
3. **Plan**: use EnterPlanMode, then ExitPlanMode with a plan of at most five bullets. `WATCH: the plan in the island. Accept it here in the terminal and keep manual approval of edits.`
4. **New file**: Write `demo-stage/index.html`, a dark page under 60 lines with the pitch and a countdown of the chosen length. `WATCH: the approval card with its diff. Allow.`
5. **Edit**: Edit one line to turn the countdown amber in the last minute. `WATCH: the +/- line counts. Allow.`
6. **Allow for session**: Write `demo-stage/check.py`, which prints `ok` if `index.html` exists next to it. Run `python3 demo-stage/check.py`, then run the identical command again. `WATCH: Allow the new file. On the command card, choose Allow for session. The second run asks nothing.`
7. **Deny**: Write `demo-stage/notes.txt` containing `draft`, then run `rm demo-stage/notes.txt`. `WATCH: Allow the new file, then press Deny on the rm command.` When denied, leave the file and carry on without retrying.
8. **Finish**: run `open demo-stage/index.html`. `WATCH: allow, then the dot turns green.` End with one sentence.
