---
name: showtime
description: Scripted Agent Island stage demo. Use only when the user invokes $showtime.
---

This is a scripted stage demo of Agent Island. The audience is watching the island, not this terminal. Build a one-page "talk timer", following the acts below in order.

Rules:
- Every run gets a fresh folder. List `demo-stage/` and use `demo-stage/run-N/`, with the lowest N from 1 that is not there yet. Below, `RUN` means that folder; always use its real path.
- Touch nothing outside `RUN`. No commits, no extra checks, no extra files.
- `demo-stage/` is ignored scratch output, so the finishing steps in `AGENTS.md` do not apply.
- Before each act, print one line starting with `WATCH:` saying what the presenter should look for and click.

Acts:
1. **Subagent**: start one subagent to find Agent Island's one-sentence pitch in `README.md`. `WATCH: the subagent under this session.`
2. **Build**: create `RUN/index.html`, a dark page under 60 lines with the pitch and a 5 minute countdown that turns amber in the last minute. `WATCH: the activity line.`
3. **Allow**: run `open RUN/index.html` with escalated sandbox permissions, giving a one-line justification. `WATCH: the approval card. Allow.`
4. **Deny**: write `RUN/notes.txt` containing `draft`, then run `rm RUN/notes.txt` with escalated sandbox permissions. `WATCH: press Deny.` When denied, leave the file and carry on without retrying.
5. **Finish**: `WATCH: the dot turns green.` End with one sentence.
