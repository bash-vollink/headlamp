#!/bin/bash

# Required parameters:
# @raycast.schemaVersion 1
# @raycast.title Search the Web
# @raycast.mode silent

# Optional parameters:
# @raycast.icon 🌐
# @raycast.packageName Examples
# @raycast.argument1 { "type": "text", "placeholder": "query", "percentEncoded": true }
# @raycast.argument2 { "type": "dropdown", "placeholder": "engine", "optional": true, "data": [{ "title": "DuckDuckGo", "value": "https://duckduckgo.com/?q=" }, { "title": "Wikipedia", "value": "https://en.wikipedia.org/w/index.php?search=" }] }

# Documentation:
# @raycast.description Two arguments, one of them optional. Silent mode closes Headlamp first.

open "${2:-https://duckduckgo.com/?q=}$1"
