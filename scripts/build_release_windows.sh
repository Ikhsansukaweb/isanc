#!/usr/bin/env bash
set -euo pipefail

export PATH="/home/ikhsan/.cargo/bin:/home/ikhsan/.local/opt/llvm-mingw/bin:$PATH"
ROOT_DIR="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT_DIR"

ISANC_OLLVM="${ISANC_OLLVM:-OFF}"
ISANC_OLLVM_PLUGIN="${ISANC_OLLVM_PLUGIN:-}"
ISANC_NIGHTLY="${ISANC_NIGHTLY:-AUTO}"

CARGO_CMD=(cargo)
EXTRA_RUSTFLAGS=""
if [ "$ISANC_NIGHTLY" = "1" ] || { [ "$ISANC_NIGHTLY" = "AUTO" ] && rustup toolchain list 2>/dev/null | grep -q '^nightly' && rustup target list --toolchain nightly --installed 2>/dev/null | grep -q '^x86_64-pc-windows-gnullvm$'; }; then
  echo "=== [Info] Nightly + gnullvm target detected — enabling -Z location-detail=none ==="
  CARGO_CMD=(cargo +nightly)
  EXTRA_RUSTFLAGS="-Z location-detail=none"
fi

echo "=== [1/3] Cross-compiling hardened Rust core & keygen (Windows x86_64-pc-windows-gnullvm) ==="
if [ -n "$EXTRA_RUSTFLAGS" ]; then
  RUSTFLAGS="${RUSTFLAGS:-} $EXTRA_RUSTFLAGS --remap-path-prefix=$ROOT_DIR=/isanc --remap-path-prefix=/home/ikhsan/.cargo=/cargo --remap-path-prefix=/home/ikhsan=/u" \
    "${CARGO_CMD[@]}" build --release --target x86_64-pc-windows-gnullvm -p isanc-core -p isanc-license-cli
else
  "${CARGO_CMD[@]}" build --release --target x86_64-pc-windows-gnullvm -p isanc-core -p isanc-license-cli
fi

echo "=== [2/3] Cross-compiling hardened C++17 Native Desktop UI + selective isanc_guard (Windows PE32+ .exe) ==="
BUILD_DIR="$ROOT_DIR/native-ui/build-windows-release"
rm -rf "$BUILD_DIR"
cmake -S "$ROOT_DIR/native-ui" -B "$BUILD_DIR" \
  -DCMAKE_BUILD_TYPE=Release \
  -DCMAKE_TOOLCHAIN_FILE="$ROOT_DIR/native-ui/cmake/toolchain-windows-llvm-mingw.cmake" \
  -DISANC_HARDEN=ON \
  -DISANC_OLLVM="$ISANC_OLLVM" \
  -DISANC_OLLVM_PLUGIN="$ISANC_OLLVM_PLUGIN" \
  -DISANC_CORE_LIB="$ROOT_DIR/target/x86_64-pc-windows-gnullvm/release/libisanc_core.a" \
  -DISANC_KEYGEN_LIB="$ROOT_DIR/target/x86_64-pc-windows-gnullvm/release/libisanc_keygen.a" \
  -DSDL2_MINGW_DIR="/home/ikhsan/.local/opt/sdl2-mingw"
cmake --build "$BUILD_DIR" -j"$(nproc)"

echo "=== [3/3] Staging standalone Windows .exe ==="
mkdir -p "$ROOT_DIR/dist/windows" "$ROOT_DIR/dist/tools"
install -m 755 "$BUILD_DIR/isanc-desktop.exe" "$ROOT_DIR/dist/windows/isanc-desktop.exe"
install -m 755 "$BUILD_DIR/isanc-licenser.exe" "$ROOT_DIR/dist/tools/isanc-licenser.exe"
/home/ikhsan/.local/opt/llvm-mingw/bin/x86_64-w64-mingw32-strip --strip-all "$ROOT_DIR/dist/windows/isanc-desktop.exe" "$ROOT_DIR/dist/tools/isanc-licenser.exe" || true

file "$ROOT_DIR/dist/windows/isanc-desktop.exe" "$ROOT_DIR/dist/tools/isanc-licenser.exe"
ls -lh "$ROOT_DIR/dist/windows/isanc-desktop.exe" "$ROOT_DIR/dist/tools/isanc-licenser.exe"
echo "=== Windows Release Build Complete ==="
