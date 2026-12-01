#!/bin/sh
set -eu
cd "$(dirname "$0")/.."
cargo vendor --locked vendor-crates > /dev/null
echo "Vendored into vendor-crates/. Build offline with: cargo --config .cargo/offline.toml build --release"
