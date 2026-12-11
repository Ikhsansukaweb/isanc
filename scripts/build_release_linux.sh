#!/usr/bin/env bash
set -euo pipefail

export PATH="/home/ikhsan/.cargo/bin:$PATH"
ROOT_DIR="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT_DIR"

echo "=== [1/3] Building hardened Rust core (Linux x86_64) & License CLI ==="
cargo build --release -p isanc-core -p isanc-license-cli

echo "=== [2/3] Building hardened C++17 Native Desktop UI (Linux x86_64) ==="
BUILD_DIR="$ROOT_DIR/native-ui/build-linux-release"
rm -rf "$BUILD_DIR"
cmake -S "$ROOT_DIR/native-ui" -B "$BUILD_DIR" \
  -DCMAKE_BUILD_TYPE=Release \
  -DISANC_HARDEN=ON \
  -DISANC_CORE_LIB="$ROOT_DIR/target/release/libisanc_core.a" \
  -DISANC_KEYGEN_LIB="$ROOT_DIR/target/release/libisanc_keygen.a"
cmake --build "$BUILD_DIR" -j"$(nproc)"

echo "=== [3/3] Staging standalone artifacts ==="
mkdir -p "$ROOT_DIR/dist/linux" "$ROOT_DIR/dist/tools"
install -m 755 "$BUILD_DIR/isanc-desktop" "$ROOT_DIR/dist/linux/isanc-desktop"
install -m 755 "$BUILD_DIR/isanc-licenser" "$ROOT_DIR/dist/tools/isanc-licenser"
install -m 755 "$ROOT_DIR/target/release/isanc-license-cli" "$ROOT_DIR/dist/tools/isanc-license-cli"
strip --strip-all "$ROOT_DIR/dist/linux/isanc-desktop" "$ROOT_DIR/dist/tools/isanc-licenser" || true

# Atomic install to user PATH if ~/.local/bin exists
if [ -d "$HOME/.local/bin" ]; then
  install -m 755 "$ROOT_DIR/dist/linux/isanc-desktop" "$HOME/.local/bin/isanc-desktop.new"
  mv -f "$HOME/.local/bin/isanc-desktop.new" "$HOME/.local/bin/isanc-desktop"
  install -m 755 "$ROOT_DIR/dist/tools/isanc-licenser" "$HOME/.local/bin/isanc-licenser.new"
  mv -f "$HOME/.local/bin/isanc-licenser.new" "$HOME/.local/bin/isanc-licenser"
fi

ls -lh "$ROOT_DIR/dist/linux/isanc-desktop" "$ROOT_DIR/dist/tools/isanc-licenser" "$ROOT_DIR/dist/tools/isanc-license-cli"
echo "=== Linux Release Build Complete ==="
