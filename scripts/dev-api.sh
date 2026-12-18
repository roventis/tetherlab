#!/usr/bin/env bash
# Local development only: explicit dev environment, seeded dev accounts and
# test-payment simulation are opt-in here and never production defaults.
set -euo pipefail
export PATH="$HOME/.cargo/bin:$PATH"
export CARGO_BUILD_JOBS="${CARGO_BUILD_JOBS:-2}"
export TETHERLAB_ENV="${TETHERLAB_ENV:-development}"
export TETHERLAB_SEED_DEV_ACCOUNTS="${TETHERLAB_SEED_DEV_ACCOUNTS:-1}"
export ALLOW_TEST_PAYMENTS="${ALLOW_TEST_PAYMENTS:-1}"
# Ephemeral per-run webhook secret unless the developer supplies one.
# There is no known fallback secret in source or builds.
if [ -z "${PAYMENT_WEBHOOK_SECRET:-}" ]; then
  PAYMENT_WEBHOOK_SECRET="$(head -c 32 /dev/urandom | od -An -tx1 | tr -d ' \n')"
  export PAYMENT_WEBHOOK_SECRET
fi
cd "$(dirname "$0")/../services/api"
exec cargo run
