#!/bin/sh
# Minimal image-bridge adapter for macOS and Linux. Copy it and replace the marked part.
# The protocol is described in docs/adapters.md.
#
#   image-bridge provider add my-tool --kind command -- /bin/sh /absolute/path/template.sh
set -u

reply() { printf '{"protocol":"image-bridge.adapter/1",%s}\n' "$1"; }

# The whole request arrives as one JSON object on standard input.
# With jq installed: prompt=$(printf '%s' "$request" | jq -r .prompt)
request=$(cat)
if [ -z "$request" ] || [ ! -d "${IMAGE_BRIDGE_OUTPUT_DIR:-}" ]; then
    # "unavailable" promises that nothing was submitted, so the next provider may run.
    reply '"status":"error","code":"unavailable","message":"no request"'
    exit 0
fi

# --- Replace from here: call your image tool once and write its file. --------------------
# After the tool was called, report failures as "refused" or "uncertain", not "unavailable".
png='iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg=='
if ! printf '%s' "$png" | base64 -d >"$IMAGE_BRIDGE_OUTPUT_DIR/result.png" 2>/dev/null; then
    reply '"status":"error","code":"uncertain","message":"cannot write the image"'
    exit 0
fi
# --- Replace up to here. -----------------------------------------------------------------

reply '"status":"ok","images":["result.png"],"model":"template"'
