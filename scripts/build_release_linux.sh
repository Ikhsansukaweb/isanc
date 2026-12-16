#!/usr/bin/env bash
set -euo pipefail

export PATH="/home/ikhsan/.cargo/bin:$PATH"
ROOT_DIR="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT_DIR"

ISANC_OLLVM="${ISANC_OLLVM:-OFF}"
ISANC_OBF_ENGINE="${ISANC_OBF_ENGINE:-hikari}" # hikari | pluto | off
ISANC_NIGHTLY="${ISANC_NIGHTLY:-AUTO}"

HIKARI_SO="/home/ikhsan/.local/opt/hikari-ollvm-pass/hikari/build/Hikari.so"
PLUTO_SO="/home/ikhsan/.local/opt/hikari-ollvm-pass/pluto/build/Pluto.so"

CARGO_CMD=(cargo)
EXTRA_RUSTFLAGS=""
if [ "$ISANC_NIGHTLY" = "1" ] || { [ "$ISANC_NIGHTLY" = "AUTO" ] && rustup toolchain list 2>/dev/null | grep -q '^nightly'; }; then
  echo "=== [Info] Nightly toolchain detected — enabling -Z location-detail=none ==="
  CARGO_CMD=(cargo +nightly)
  EXTRA_RUSTFLAGS="-Z location-detail=none"
fi

echo "=== [1/4] Building hardened Rust core (Linux x86_64) & License CLI ==="
if [ -n "$EXTRA_RUSTFLAGS" ]; then
  RUSTFLAGS="${RUSTFLAGS:-} $EXTRA_RUSTFLAGS --remap-path-prefix=$ROOT_DIR=/isanc --remap-path-prefix=/home/ikhsan/.cargo=/cargo --remap-path-prefix=/home/ikhsan=/u" \
    "${CARGO_CMD[@]}" build --release -p isanc-core -p isanc-license-cli
else
  "${CARGO_CMD[@]}" build --release -p isanc-core -p isanc-license-cli
fi

BUILD_DIR="$ROOT_DIR/native-ui/build-linux-release"
rm -rf "$BUILD_DIR"
mkdir -p "$BUILD_DIR"

PREBUILT_GUARD=""
OBF_PLUGIN=""
OBF_POLICY=""
if [ "$ISANC_OBF_ENGINE" = "hikari" ] && [ -f "$HIKARI_SO" ]; then
  OBF_PLUGIN="$HIKARI_SO"
  OBF_POLICY="$ROOT_DIR/native-ui/hikari_policy.json"
elif [ "$ISANC_OBF_ENGINE" = "pluto" ] && [ -f "$PLUTO_SO" ]; then
  OBF_PLUGIN="$PLUTO_SO"
  OBF_POLICY="$ROOT_DIR/native-ui/pluto_policy.json"
fi

if [ -n "$OBF_PLUGIN" ] && [ -x /usr/bin/clang++ ]; then
  echo "=== [2/4] Compiling selective isanc_guard with LLVM-18 ${ISANC_OBF_ENGINE^^} pass plugin ==="
  OLLVM_POLICY="$OBF_POLICY" /usr/bin/clang++ \
    -std=c++17 -O3 -fvisibility=hidden -fno-rtti \
    -fdata-sections -ffunction-sections \
    -ffile-prefix-map="$ROOT_DIR=/isanc" -ffile-prefix-map="/home/ikhsan=/u" \
    -fpass-plugin="$OBF_PLUGIN" \
    -I"$ROOT_DIR/native-ui/src" \
    -c "$ROOT_DIR/native-ui/src/isanc_guard.cpp" \
    -o "$BUILD_DIR/isanc_guard.o"
  ar rcs "$BUILD_DIR/libisanc_guard.a" "$BUILD_DIR/isanc_guard.o"
  PREBUILT_GUARD="$BUILD_DIR/libisanc_guard.a"
fi

echo "=== [3/4] Building hardened C++17 Native Desktop UI (Linux x86_64) ==="
CMAKE_EXTRA=()
if [ -n "${ISANC_CXX_COMPILER:-}" ]; then
  CMAKE_EXTRA+=("-DCMAKE_CXX_COMPILER=${ISANC_CXX_COMPILER}")
fi
if [ -n "$PREBUILT_GUARD" ]; then
  CMAKE_EXTRA+=("-DISANC_PREBUILT_GUARD_LIB=${PREBUILT_GUARD}")
fi
cmake -S "$ROOT_DIR/native-ui" -B "$BUILD_DIR" \
  -DCMAKE_BUILD_TYPE=Release \
  -DISANC_HARDEN=ON \
  -DISANC_OLLVM="$ISANC_OLLVM" \
  -DISANC_CORE_LIB="$ROOT_DIR/target/release/libisanc_core.a" \
  -DISANC_KEYGEN_LIB="$ROOT_DIR/target/release/libisanc_keygen.a" \
  "${CMAKE_EXTRA[@]}"
cmake --build "$BUILD_DIR" -j"$(nproc)"

echo "=== [4/4] Staging standalone artifacts ==="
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
echo "=== Linux Release Build Complete (obf=${ISANC_OBF_ENGINE}) ==="
