---
name: Agent Island
description: A calm notch-style status light for local AI coding agents.
---
<!-- SEED — re-run /impeccable document once there's code to capture the actual tokens and components. -->

# Design

## 1. Overview: The Night Instrument

A single dark object that grows out of the notch. Restrained color, system typography, quick un-bouncy motion. It should feel like part of the Mac's hardware, the way the Dynamic Island feels like part of the iPhone. References: Apple Dynamic Island, macOS Control Center glass, a car's instrument cluster at night (indicators that stay dark until they matter). Anti-reference: observability dashboards and notification centers.

Physical scene: a developer at a MacBook, eyes on an editor in whatever light the room has, catching the notch in peripheral vision for under a second. The pill must be invisible against the notch when nothing is happening; the expanded panel is the same solid notch black, so the island reads as one physical object (D32, chosen over Liquid Glass after an on-screen review).

## 2. Colors: The Indicator Rule

**The Indicator Rule.** Tinted near-black surfaces and warm off-white text carry everything. Exactly two signal hues exist and each has one meaning: amber = needs input (the only urgent state), green = finished. Working is neutral and signalled by motion only. Values `[to be resolved during implementation]` in OKLCH; neutrals tinted slightly warm, never pure #000/#fff except the pill body, which must match the physical notch.

## 3. Typography

Single sans: the system font (SF Pro / Segoe UI Variable on Windows), SF Mono for commands and file names. Small, dense sizes; hierarchy by weight and opacity rather than size jumps, because the panel is compact.

The scale is `TextStyle` in `Theme.swift`, steps about 1.125 apart, nothing under 11pt: meta 11 (times, counts, footnotes; semibold for section titles and keycaps), label 12 (rows, buttons, card text), body 13 (chat prose, answer options), title 15 semibold (a card's request or question), mono 12 and 11 (commands, diffs). No uppercase tracked eyebrows.

Spacing is `Space`, on a 2pt base: hair 2, xs 4, s 6, m 8, gutter 10 (the panel's inner margin), l 12, xl 16, xxl 24. Controls are 28pt high (`Metrics.control`).

**Text on lifts.** `muted` passes 4.5:1 only on notch black and the 8% block lift. On raised (11%) and selected (15%) lifts, text uses `secondary` or `ink`. Shortcut hints (`KeyHint`) follow the same rule, and use black 60% on the primary button's ink fill.

**Buttons.** One vocabulary (`actionSurface` in `Components.swift`): primary (ink fill, one per card), secondary (raised lift, selected on hover) and quiet (text only). Single-line fields use `fieldSurface`.

## 4. Elevation

Flat. The whole island is opaque notch black (no glass, no blur, no shadow); hierarchy inside the panel comes from text weight and faint white lifts. The lifts form one ladder (`Lift` in `Theme.swift`): inset 6% for rows in the flow, block 8% for contained blocks, hover and hairlines, raised 11% for resting secondary buttons and meter tracks, selected 15% for the chosen segment. Radii are one per role (`Radius`): chip 6, control 8, row 10, card 12, field 14.

## 5. Components

### Usage footer

Pinned under every expanded screen (list, new session, conversation), below a hairline. One row per provider, Claude Code then Codex, each named with its mark so neither reads as the other's consumption. Each limit window is a column of two lines: its name (5-hour, Weekly) with "resets …" on the first, a 4pt capsule meter (raised track, off-white fill) and the percentage left on the second. Values are the last reported ones, never extrapolated; older than 15 minutes, the reset time is replaced by "stale" and the provider name's tooltip says "As of … ago"; a provider with no report says "Not reported yet". Left ≤10% is bold, not amber. The fill moves only when the value changes.

### Chat (composer and conversation)

**Entry.** The session list is status-only; a New chat button (chat bubble and label) at the trailing end of its header opens the new-chat screen: composer, Claude/Codex toggle and working folder, with Back to the list. With no sessions and no chats the panel opens on that screen by itself and keeps the "No agent sessions" prompt above the composer. Sending slides into the conversation; Back slides out.

**Composer.** One card on the block lift (field radius): the message field on top, then a toolbar row with attach (+), the Mode chip, the Model chip (name, then effort in `secondary`) and the round send button. On the new-chat screen a quieter tab on the inset lift tucks behind the card's top edge, holding the Claude/Codex toggle and the working folder; above it, centered, the chosen agent's mark, "Hand Claude Code a task" (or "No agent sessions") and the folder it starts in. In a conversation the composer is centered on the 560pt message column.

**Pickers.** Mode and Model open inline as a tray at the top of the composer card, never a menu or a second window; Esc, sending or leaving the screen closes it, and the new-chat header folds away while it's open so the panel keeps its size. Rows are 26pt: glyph, name, a one-line description in `secondary`, a check on the current one. The Model tray adds an Effort segmented row and Fast/Ultracode switches when the model supports them; older generations sit behind Older models. Both trays come from the installed CLIs (`chatOptions`), and their header says which: "Claude Code 2.1.306 · checked 4 min ago", with a Check now button. Modes the island can't serve (manual, dontAsk) never appear; a mode it hasn't labelled yet still shows, with its own name.

**Motion.** Screens slide 28pt with a fade, forward from the trailing side and back from the leading side, on ease-out-quint (250ms, no bounce); the island's own shape springs to the new size underneath. Small changes (a message settling in, a tool row opening, the send/stop glyph swapping) use the same curve at 220ms; press feedback uses 120ms. Reduce Motion replaces slides with short cross-fades and applies disclosure geometry immediately. The silhouette carries position and velocity across reversals using a critically damped trajectory submitted to Core Animation; unchanged targets do not restart it. Window fitting follows the current transition’s completion. Incremental stream-follow is immediate; explicit Latest navigation uses a short transition. Undo’s countdown runs in Core Animation from the original decision deadline.

The panel grows from 440 to 640 wide while a conversation is open and returns to the list on Back (⌘[, or Esc with an empty draft). The message column is 560 max and centered; the composer is pinned at the bottom. Your messages sit in a faint lifted block (white 8%); the agent's reply is plain text with no container. Tool calls are one compact collapsible row each. Code is a monospaced block with a Copy button. Errors and failed sessions use a triangle glyph and neutral text: amber stays "needs you" (a tool row waiting on approval) and green stays "finished", so neither appears in chat otherwise. Auto-scroll follows the stream until you scroll up; a "Latest" pill brings it back.

### Plan review

Plans appear as rendered Markdown in the conversation. Long plans use a bounded inline preview with **Expand plan**, which opens a focused reader inside the same Island. The reader keeps its header and decision footer visible while the document scrolls; Back returns to the conversation at its previous position. Both views show the same version and decision state.

**Writing plan…** is neutral. **Ready for review** is an input-needed state. Implement plan is the primary action, Revise plan opens feedback, and Reject plan leaves the conversation open. Historical versions remain readable without decision buttons. Implementation exits Plan mode and preserves the existing execution permissions. Connected plans use **Continue in Claude/Codex** when the source session must handle the decision. Merely opening that app does not accept a plan.

The renderer uses system text, selectable source, and native controls. Headings, lists, task lists, tables, quotes and code convey document structure; wide code and tables scroll within the reader. No separate plan window or editable task dashboard.

### Mote

A soot sprite that lives in the island. Drawn in code as Core Animation layers (`Sprite.swift`): an egg of charcoal ringed with 21 uneven, slightly curling hairs and one long cowlick at the top left; two mismatched off-white eyes (the left one larger) with dark pupils and charcoal upper lids; a wire arm in `muted`, raised only to ask. Charcoal is oklch(0.31 0.008 70), so on notch black the body is a soft shape and the eyes carry it. At 1x it still reads as a fuzzy dot with two eyes.

**Home.** Collapsed with sessions, it sits in a 28pt pocket on the left wing, left of the amber count. With no sessions it waits inside the hardware notch, which has no pixels, so it is truly gone. Open, it rides the panel's top-left shoulder beside the notch, where no content sits. It is clipped by the island's own silhouette, so edges hide and reveal it.

**Mood** (from reported state only, strongest first). Asking: eyes wide on the amber count (or the card when open), right hand raised. Concerned (a session errored): lids tilted with the inner corners up, a slight sink. Composing: eyes on the composer. Working: eyes on the session dots, lids barely lowered. Resting: half lids. Every pose change ends in a blink.

**Motion.** Its seat follows the island with the island's own critically damped motion (same ω), so it rides the edge it sits on. Its body hangs behind on an underdamped spring: that lag gives the stretch along velocity (area kept), the lean against travel, the landing squash and the settle. The eyes look where it's going a few frames ahead. While it moves its outline boils on twos (three hand-drawn variants at 12 fps), then holds. Everything is sampled once per change and played by Core Animation; reversals keep position and velocity.

**Restraint.** Nothing moves between events. No reactions to keystrokes. Settings has "Show Mote"; off, the pocket goes away.

`macos/Tests/SpriteFrames.swift` renders these layers offscreen with `CARenderer` at chosen times into contact sheets: the review tool for any change to Mote's motion.

## 6. Do's and Don'ts

- Do keep the collapsed island quiet when nothing needs the user: the only addition is Mote's 28pt pocket on the left wing, there whenever sessions exist, and its posture. No new color, count or badge.
- Do pair every state color with a glyph (dot, check, ring, exclamation).
- Do use spring motion ~200–300 ms, critically damped for routine changes; cross-fade under Reduce Motion.
- Don't use amber or green for anything except their one meaning; usage ≥90% is bold, not amber. Diff line counts (+N −N) are the exception: `diffAdded` oklch(0.76 0.12 150) and `diffRemoved` oklch(0.70 0.15 25), quieter than the status green and always beside their + and − signs.
- Do identify agents by their official marks: the Claude spark in brand clay (#D97757, the only non-signal hue, used nowhere else) and the Codex knot in off-white. In rows the state glyph sits on the mark as a corner badge.
- Do use Claude Code's own Ultracode violet (#d0b4ff) only on the composer's model chip while Ultracode is on: a static tinted fill and hairline with its sparkle icon. It marks a mode the user chose, never a status, so it appears nowhere else.
- Don't add cards inside cards, metric tiles, gradients, or glow.
- Don't use em dashes in UI copy.
