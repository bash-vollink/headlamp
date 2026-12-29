#!/usr/bin/env python3

# Required parameters:
# @raycast.schemaVersion 1
# @raycast.title Folder Sizes
# @raycast.mode fullOutput

# Optional parameters:
# @raycast.icon 📊
# @raycast.packageName Examples
# @raycast.currentDirectoryPath ~
# @raycast.argument1 { "type": "text", "placeholder": "folder (~/Code)" }

# Documentation:
# @raycast.description Python, a working directory and colors.

import os
import sys

root = os.path.expanduser(sys.argv[1])
if not os.path.isdir(root):
    print(f"{root} isn't a folder")
    sys.exit(1)


def size(path):
    total = 0
    for folder, _, files in os.walk(path):
        for name in files:
            try:
                total += os.lstat(os.path.join(folder, name)).st_blocks * 512
            except OSError:
                pass
    return total


sizes = [(size(e.path), e.name) for e in os.scandir(root) if e.is_dir(follow_symlinks=False)]
biggest = max((s for s, _ in sizes), default=1) or 1
for s, name in sorted(sizes, reverse=True)[:25]:
    bar = "█" * round(24 * s / biggest)
    print(f"{s / 1e9:8.2f} GB  \033[36m{bar:<24}\033[0m  {name}")
