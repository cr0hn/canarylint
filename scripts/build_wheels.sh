#!/usr/bin/env bash
# Build agentcanary wheels (maturin, `bin` bindings: the wheel ships the binary
# as a script, like ruff). Local only: this script never uploads anything.
#
# Usage: scripts/build_wheels.sh [target ...]     (default: the host target)
#   targets: host | macos-arm64 | macos-x86_64 | macos-universal2 |
#            linux-x86_64 | linux-aarch64 | windows-x86_64
# Output: dist/wheels/
#
# Needs maturin (`uvx maturin` is used when it is not installed).
# - macOS targets: run on a Mac with the Rust targets installed
#   (`rustup target add x86_64-apple-darwin aarch64-apple-darwin`).
# - Linux targets: cross-compiled with zig (`brew install zig`) through
#   `maturin build --zig`, tagged manylinux2014. Needs `rustup target add`.
#   Alternative without zig: docker run --rm -v "$PWD":/io \
#   ghcr.io/pyo3/maturin build --release -o /io/dist/wheels
#   (manylinux image, host architecture only).
# - Windows x86_64: not built here. On a Windows machine with Rust installed:
#   maturin build --release --target x86_64-pc-windows-msvc -o dist\wheels
#   (or from Linux/macOS with cargo-xwin: maturin build --release --target
#   x86_64-pc-windows-msvc --xwin).
set -euo pipefail

cd "$(dirname "$0")/.."
out=dist/wheels
mkdir -p "$out"

if command -v maturin >/dev/null; then maturin=(maturin); else maturin=(uvx maturin); fi

build() { # build <label> <maturin args...>
  local label=$1
  shift
  echo "==> $label"
  if "${maturin[@]}" build --release -o "$out" "$@"; then
    echo "OK   $label" >>"$out/.summary"
  else
    echo "FAIL $label" >>"$out/.summary"
  fi
}

rm -f "$out/.summary"
targets=("$@")
[ ${#targets[@]} -eq 0 ] && targets=(host)

for t in "${targets[@]}"; do
  case $t in
    host) build host ;;
    macos-arm64) rustup target add aarch64-apple-darwin && build macos-arm64 --target aarch64-apple-darwin ;;
    macos-x86_64) rustup target add x86_64-apple-darwin && build macos-x86_64 --target x86_64-apple-darwin ;;
    macos-universal2)
      rustup target add aarch64-apple-darwin x86_64-apple-darwin
      build macos-universal2 --target universal2-apple-darwin ;;
    linux-x86_64)
      rustup target add x86_64-unknown-linux-gnu
      build linux-x86_64 --target x86_64-unknown-linux-gnu --zig --compatibility manylinux2014 ;;
    linux-aarch64)
      rustup target add aarch64-unknown-linux-gnu
      build linux-aarch64 --target aarch64-unknown-linux-gnu --zig --compatibility manylinux2014 ;;
    windows-x86_64) build windows-x86_64 --target x86_64-pc-windows-msvc ;;
    *) echo "unknown target: $t" >&2; exit 2 ;;
  esac
done

echo
cat "$out/.summary"
ls -1 "$out"/*.whl
