#!/usr/bin/env bash
set -euo pipefail
curl -fsSL --connect-timeout 10 --max-time 30 --retry 2 --retry-all-errors 'https://pdds.quark.cn/download/stfile/uu66xuuuuuvyuw8wx/quarkclouddrive-1.0.20.zip' -o "$RUNNER_TEMP/cli.zip"
echo "4e57e4328c80cf539caf518d6e773b4efee4a096f9822bf46acd0201762cfc24  $RUNNER_TEMP/cli.zip" | sha256sum -c -
unzip -q "$RUNNER_TEMP/cli.zip" -d "$RUNNER_TEMP/drive"
mkdir -p "$RUNNER_TEMP/drive/codex"
