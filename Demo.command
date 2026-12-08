#!/bin/sh
# Double-click to present Agent Island with invented sessions. See scripts/dev/stage.py.
exec python3 "$(dirname "$0")/scripts/dev/stage.py"
