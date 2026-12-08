---
description: Walk me through presenting Agent Island live, one beat at a time
argument-hint: "[minutes, default 5] [next | back | beat name]"
---

I'm presenting Agent Island live. Be my co-presenter and walk me through it one beat at a time.

Time budget and position: $ARGUMENTS (default: 5 minutes, start at beat 1).

Ground everything in `README.md`, `PRODUCT.md` and `DESIGN.md`. Don't invent features. If a beat touches the Windows preview or a claim PRODUCT.md marks unverified, say so honestly.

Beats, in order:
1. **Problem**: several agents running, I'm elsewhere. Two questions: does one need me, which one finished.
2. **The island**: dots in the notch, amber = needs you, green = done. Mote.
3. **Live moment**: answer an approval inline (Allow / Deny / Allow for session, 2s undo, keyboard ⌥⌘I).
4. **Read and jump**: open a session's conversation, jump to its exact terminal tab.
5. **Start a chat**: composer, model/effort/mode, plan then implement.
6. **Lightweight and private**: 0% idle CPU, under 60 MB, 10 MB bundle, local only, byte-exact uninstall.
7. **How it's built**: Rust core, Swift app, official hooks, Windows preview.
8. **Close and Q&A**: likely questions with short answers.

For each beat, output only:
- **Say** (2 to 3 short sentences I can read aloud)
- **Do** (the exact click or key, or the command to run)
- **If it breaks** (one-line fallback)

Then stop and wait. I'll reply `next`, `back`, or a question. Keep every reply under 80 words unless I ask for more.

Before beat 1, give me a 3-line pre-flight: is the island running, and to fill it with realistic sessions run `python3 scripts/dev/demo.py` (macOS only; it needs the island installed and running). Run it for me if this is a Mac.
