#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
command -v makensis >/dev/null || { echo 'Install NSIS (makensis) first.' >&2; exit 1; }
cargo test --locked
cargo xwin build --locked --release --target x86_64-pc-windows-msvc
mkdir -p dist
makensis -WX installer/windows.nsi
shasum -a 256 dist/*-Setup-x64.exe > dist/SHA256SUMS.txt
