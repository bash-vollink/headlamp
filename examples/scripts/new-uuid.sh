#!/bin/bash

# Required parameters:
# @raycast.schemaVersion 1
# @raycast.title Copy New UUID
# @raycast.mode compact

# Optional parameters:
# @raycast.icon 🆔
# @raycast.packageName Examples

# Documentation:
# @raycast.description Compact mode: the last line shows at the bottom of Headlamp.

id=$(uuidgen | tr '[:upper:]' '[:lower:]')
printf '%s' "$id" | pbcopy
echo "Copied $id"
