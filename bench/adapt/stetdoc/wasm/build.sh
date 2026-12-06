#!/usr/bin/env bash
# build.sh builds ../stetdoc.wasm: stetdoc-core 0.9.6 with src/lib.rs and Cargo.lock, compiled for wasm32-wasip1 by
# the Rust toolchain on PATH (Rust 1.99.1 with the wasm32-wasip1 target, from https://static.rust-lang.org/dist/),
# crates from crates.io as Cargo.lock pins them by checksum.
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
work="$(mktemp -d "${TMPDIR:-/tmp}/stetwasm.XXXXXX")"
trap 'rm -rf "$work"' EXIT
cd "$here"
RUSTFLAGS="--remap-path-prefix=$here=/stetwasm --remap-path-prefix=${CARGO_HOME:-$HOME/.cargo}=/cargo" CARGO_INCREMENTAL=0 \
	cargo build --release --locked --target wasm32-wasip1 --target-dir "$work/target" >&2
cp "$work/target/wasm32-wasip1/release/stetdoc_glue.wasm" "$here/../stetdoc.wasm"
