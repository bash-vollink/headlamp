#!/usr/bin/env bash
# Copy the SDK files into the extensions in this repo that vendor them.
set -euo pipefail
cd "$(dirname "$0")/.."
for d in extensions/examples/hello-ts extensions/bitwarden; do
  cp extensions/sdk/typescript/headlamp.ts extensions/sdk/typescript/protocol.ts "$d/lib/"
done
cp extensions/sdk/python/headlamp.py extensions/examples/hello-py-helper/
echo "SDK synced"
