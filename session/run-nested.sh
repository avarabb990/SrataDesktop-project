#!/usr/bin/env bash
# Development launcher: build and run Strata in a window on the current desktop.
# (The real login-session script arrives with the DRM/KMS phase.)
#   ./session/run-nested.sh                 start empty, press Super+Enter
#   ./session/run-nested.sh -c foot         start with a client
#   STRATA_MOD=alt ./session/run-nested.sh  if the host grabs Super
set -euo pipefail
cd "$(dirname "$0")/.."
export RUST_LOG="${RUST_LOG:-warn,strata=info}"
export RUST_BACKTRACE="${RUST_BACKTRACE:-1}"
exec cargo run -p strata-compositor -- "$@"
