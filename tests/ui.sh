#!/bin/bash
# Linux only. Walks through the page in one or more languages with the real program behind it. Pictures go to /tmp/shots.
# Needs xvfb, ELECTRON=<an Electron program, used only as a browser that a script can drive>, EGG_FX and EGG_JAVA.
cd "$(dirname "$0")/.." && node scripts/bundle.mjs && cargo build -q -p egg-n-play --features test-hooks,tauri/custom-protocol || exit 1
[ $# -gt 0 ] || set -- en es es-PE fr pt ja it zh-CN
fail=0
for l in "$@"; do LANGUAGE=$l timeout 460 env -u NODE_OPTIONS xvfb-run -a -s "-screen 0 2700x1800x24" node tests/ui.mjs || { echo "$l FAILED"; fail=1; }; done
exit $fail
