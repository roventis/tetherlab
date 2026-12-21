#!/usr/bin/env bash
# Local development: API :8787, desktop UI :5173, admin :5174.
set -euo pipefail
cd "$(dirname "$0")/.."
bash scripts/dev-api.sh &
API_PID=$!
trap 'kill $API_PID' EXIT
npm run dev:desktop &
npm run dev:admin &
wait
