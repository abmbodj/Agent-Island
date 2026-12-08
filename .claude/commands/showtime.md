---
description: Do a small real task that raises every Agent Island card, for a live demo
---

This is a scripted stage demo of Agent Island. The audience is watching the island, not this terminal. Build a one-page "talk timer", following the acts below in order.

Rules:
- Every run gets a fresh folder. List `demo-stage/` and use `demo-stage/run-N/`, with the lowest N from 1 that is not there yet. Below, `RUN` means that folder; always use its real path.
- This script replaces any other workflow (including pstack). No commits, no extra checks, no extra files.
- Touch nothing outside `RUN`, except the plan file that plan mode asks you to write.
- `demo-stage/` is ignored scratch output, so the finishing steps in `AGENTS.md` do not apply.
- Before each act, print one line starting with `WATCH:` saying what the presenter should look for and click. Then make the tool call straight away.
- Never skip an act because a tool was allowed earlier. If a tool is unavailable, say so and move on.

Acts:
1. **Question**: use AskUserQuestion, one question with three options: how long the talk is (3, 5 or 10 minutes). `WATCH: numbered answers in the island. Click one, or press ⌥⌘I then ⌘1 to ⌘3.`
2. **Subagent**: start one Explore subagent to find Agent Island's one-sentence pitch in `README.md`. `WATCH: the subagent under this session.`
3. **New file**: Write `RUN/index.html`, a dark page under 60 lines with the pitch and a countdown of the chosen length. `WATCH: the approval card with its diff. Allow.`
4. **Edit**: Edit one line to turn the countdown amber in the last minute. `WATCH: the +/- line counts. Allow.`
5. **Allow for session**: Write `RUN/check.py`, which prints `ok` if `index.html` exists next to it. Run `python3 RUN/check.py`, then run the identical command again. `WATCH: Allow the new file. On the command card, choose Allow for session. The second run asks nothing.`
6. **Deny**: Write `RUN/notes.txt` containing `draft`, then run `rm RUN/notes.txt`. `WATCH: Allow the new file, then press Deny on the rm command.` When denied, leave the file and carry on without retrying.
7. **Plan**: use EnterPlanMode, then ExitPlanMode with a plan of at most five bullets that sums up the timer and has one step left: open it. `WATCH: the plan in the island. Accept it here in the terminal and pick manual approval of edits.`
8. **Finish**: run `open RUN/index.html`. `WATCH: allow if asked, then the dot turns green.` End with one sentence.
