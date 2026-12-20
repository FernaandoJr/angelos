#!/usr/bin/env bash
set -euo pipefail

cd "$(dirname "$0")/.."
tag=${1:-}
version=$(sed -n 's/^version = "\([^"]*\)"[[:space:]]*$/\1/p' Cargo.toml)
if [[ -z $version || ( -n $tag && $tag != "v$version" ) ]]; then
    echo "Expected release tag v$version, received '$tag'." >&2
    exit 1
fi

target=x86_64-unknown-linux-gnu
output="target/dist/v$version"
target_dir=${CARGO_TARGET_DIR:-target}
cargo test --locked --target "$target"
cargo build --release --locked --target "$target"
mkdir -p "$output"
tar -czf "$output/Angelos-$version-Linux-x64.tar.gz" \
    -C "$target_dir/$target/release" angelos
