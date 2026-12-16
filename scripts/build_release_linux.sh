#!/usr/bin/env bash
set -euo pipefail

export PATH="/home/ikhsan/.cargo/bin:$PATH"
ROOT_DIR="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT_DIR"

ISANC_OLLVM="${ISANC_OLLVM:-OFF}"
ISANC_OLLVM_PLUGIN="${ISANC_OLLVM_PLUGIN:-}"
ISANC_NIGHTLY="${ISANC_NIGHTLY:-AUTO}"

CARGO_CMD=(cargo)
EXTRA_RUSTFLAGS=""
if [ "$ISANC_NIGHTLY" = "1" ] || { [ "$ISANC_NIGHTLY" = "AUTO" ] && rustup toolchain list 2>/dev/null | grep -q '^nightly'; }; then
  echo "=== [Info] Nightly toolchain detected — enabling -Z location-detail=none ==="
  CARGO_CMD=(cargo +nightly)
  EXTRA_RUSTFLAGS="-Z location-detail=none"
fi

echo "=== [1/3] Building hardened Rust core (Linux x86_64) & License CLI ==="
if [ -n "$EXTRA_RUSTFLAGS" ]; then
  RUSTFLAGS="${RUSTFLAGS:-} $EXTRA_RUSTFLAGS --remap-path-prefix=$ROOT_DIR=/isanc --remap-path-prefix=/home/ikhsan/.cargo=/cargo --remap-path-prefix=/home/ikhsan=/u" \
    "${CARGO_CMD[@]}" build --release -p isanc-core -p isanc-license-cli
else
  "${CARGO_CMD[@]}" build --release -p isanc-core -p isanc-license-cli
fi

echo "=== [2/3] Building hardened C++17 Native Desktop UI + selective isanc_guard (Linux x86_64) ==="
BUILD_DIR="$ROOT_DIR/native-ui/build-linux-release"
rm -rf "$BUILD_DIR"
CMAKE_EXTRA=()
if [ -n "${ISANC_CXX_COMPILER:-}" ]; then
  CMAKE_EXTRA+=("-DCMAKE_CXX_COMPILER=${ISANC_CXX_COMPILER}")
fi
cmake -S "$ROOT_DIR/native-ui" -B "$BUILD_DIR" \
  -DCMAKE_BUILD_TYPE=Release \
  -DISANC_HARDEN=ON \
  -DISANC_OLLVM="$ISANC_OLLVM" \
  -DISANC_OLLVM_PLUGIN="$ISANC_OLLVM_PLUGIN" \
  -DISANC_CORE_LIB="$ROOT_DIR/target/release/libisanc_core.a" \
  -DISANC_KEYGEN_LIB="$ROOT_DIR/target/release/libisanc_keygen.a" \
  "${CMAKE_EXTRA[@]}"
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
