#!/bin/bash

# Required parameters:
# @raycast.schemaVersion 1
# @raycast.title Load and Uptime
# @raycast.mode inline
# @raycast.refreshTime 1m

# Optional parameters:
# @raycast.icon images/gauge.svg
# @raycast.packageName Examples

# Documentation:
# @raycast.description Inline mode: the first line shows in the search row, in color, and refreshes itself.

load=$(sysctl -n vm.loadavg | awk '{ print $2 }')
cores=$(sysctl -n hw.ncpu)
color=32 # green
if awk -v l="$load" -v c="$cores" 'BEGIN { exit !(l > c) }'; then color=31; fi # red
since=$(uptime | sed -E 's/.*up +([^,]*(, +[0-9]+:[0-9]+)?),.*/\1/')
printf '\033[%sm%s\033[0m load on %s cores, up %s\n' "$color" "$load" "$cores" "$since"
