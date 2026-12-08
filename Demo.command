#!/bin/sh
# Double-click to present Agent Island with invented sessions. See scripts/dev/stage.py.
# With a picture at ~/Pictures/agent-island-backdrop.jpg it runs full screen on top of it, blurred.
dev="$(cd "$(dirname "$0")" && pwd)/scripts/dev"
picture="$HOME/Pictures/agent-island-backdrop.jpg"
if [ -f "$picture" ]; then
    app="${TMPDIR:-/tmp}/agent-island-backdrop"
    if xcrun swiftc "$dev/backdrop.swift" -o "$app"; then
        printf '\033[2t' # tuck this window away, so a jump shows only the session's own terminal
        exec "$app" "$picture" "$dev/stage.py"
    fi
    echo "Backdrop unavailable, running here instead."
fi
exec python3 "$dev/stage.py"
