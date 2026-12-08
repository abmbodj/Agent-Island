#!/bin/sh
# Double-click to present Agent Island with invented sessions. See scripts/dev/stage.py.
# With a picture at ~/Pictures/agent-island-backdrop.jpg it runs full screen on top of it, blurred.
dev="$(cd "$(dirname "$0")" && pwd)/scripts/dev"
picture="$HOME/Pictures/agent-island-backdrop.jpg"
if [ -f "$picture" ]; then
    app="${TMPDIR:-/tmp}/agent-island-backdrop"
    # "Jump" lands on this window, so make it look like the website agent's terminal.
    clear
    printf '%s\n' 'website · Claude Code' '' '> The pricing page jumps around while it loads. Fix it.' '' \
        '  The hero image had no size. I set its width and height.' ''
    xcrun swiftc "$dev/backdrop.swift" -o "$app" && exec "$app" "$picture" "$dev/stage.py"
    echo "Backdrop unavailable, running here instead."
fi
exec python3 "$dev/stage.py"
