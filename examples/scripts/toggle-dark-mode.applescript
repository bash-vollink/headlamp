#!/usr/bin/osascript

# Required parameters:
# @raycast.schemaVersion 1
# @raycast.title Toggle Dark Mode
# @raycast.mode silent

# Optional parameters:
# @raycast.icon 🌗
# @raycast.packageName Examples
# @raycast.needsConfirmation true

# Documentation:
# @raycast.description AppleScript with a confirmation. macOS asks once to let Headlamp control System Events.

tell application "System Events" to tell appearance preferences
	set dark mode to not dark mode
	if dark mode then return "Dark mode on"
	return "Dark mode off"
end tell
