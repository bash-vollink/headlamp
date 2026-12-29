#!/bin/bash

# Required parameters:
# @raycast.schemaVersion 1
# @raycast.title Ping Host
# @raycast.mode fullOutput

# Optional parameters:
# @raycast.icon 📡
# @raycast.packageName Examples
# @raycast.argument1 { "type": "text", "placeholder": "host" }

# Documentation:
# @raycast.description Full output mode: output appears live in its own view.

ping -c 5 -- "$1"
