#!/usr/bin/env bash
set -euo pipefail

export PATH="/home/ikhsan/.cargo/bin:/home/ikhsan/.local/opt/llvm-mingw/bin:$PATH"
ROOT_DIR="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT_DIR"

ISANC_OLLVM="${ISANC_OLLVM:-OFF}"
ISANC_OBF_ENGINE="${ISANC_OBF_ENGINE:-hikari}" # hikari | pluto | off
ISANC_NIGHTLY="${ISANC_NIGHTLY:-AUTO}"

HIKARI_SO="/home/ikhsan/.local/opt/hikari-ollvm-pass/hikari/build/Hikari.so"
PLUTO_SO="/home/ikhsan/.local/opt/hikari-ollvm-pass/pluto/build/Pluto.so"
MINGW_ROOT="/home/ikhsan/.local/opt/llvm-mingw"

CARGO_CMD=(cargo)
EXTRA_RUSTFLAGS=""
if [ "$ISANC_NIGHTLY" = "1" ] || { [ "$ISANC_NIGHTLY" = "AUTO" ] && rustup toolchain list 2>/dev/null | grep -q '^nightly' && rustup target list --toolchain nightly --installed 2>/dev/null | grep -q '^x86_64-pc-windows-gnullvm$'; }; then
  echo "=== [Info] Nightly + gnullvm target detected — enabling -Z location-detail=none ==="
  CARGO_CMD=(cargo +nightly)
  EXTRA_RUSTFLAGS="-Z location-detail=none"
fi

echo "=== [1/4] Cross-compiling hardened Rust core & keygen (Windows x86_64-pc-windows-gnullvm) ==="
if [ -n "$EXTRA_RUSTFLAGS" ]; then
  RUSTFLAGS="${RUSTFLAGS:-} $EXTRA_RUSTFLAGS --remap-path-prefix=$ROOT_DIR=/isanc --remap-path-prefix=/home/ikhsan/.cargo=/cargo --remap-path-prefix=/home/ikhsan=/u" \
    "${CARGO_CMD[@]}" build --release --target x86_64-pc-windows-gnullvm -p isanc-core -p isanc-license-cli
else
  "${CARGO_CMD[@]}" build --release --target x86_64-pc-windows-gnullvm -p isanc-core -p isanc-license-cli
fi

BUILD_DIR="$ROOT_DIR/native-ui/build-windows-release"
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
  echo "=== [2/4] Cross-compiling selective isanc_guard (PE32+ COFF) with LLVM-18 ${ISANC_OBF_ENGINE^^} pass plugin ==="
  OLLVM_POLICY="$OBF_POLICY" /usr/bin/clang++ \
    --target=x86_64-w64-windows-gnu \
    --sysroot="$MINGW_ROOT/x86_64-w64-mingw32" \
    -nostdinc++ \
    -isystem "$MINGW_ROOT/x86_64-w64-mingw32/include/c++/v1" \
    -isystem "$MINGW_ROOT/include/c++/v1" \
    -DWIN32_LEAN_AND_MEAN -DNOMINMAX \
    -std=c++17 -O3 -fvisibility=hidden -fno-rtti \
    -fdata-sections -ffunction-sections \
    -ffile-prefix-map="$ROOT_DIR=/isanc" -ffile-prefix-map="/home/ikhsan=/u" \
    -fpass-plugin="$OBF_PLUGIN" \
    -I"$ROOT_DIR/native-ui/src" \
    -c "$ROOT_DIR/native-ui/src/isanc_guard.cpp" \
    -o "$BUILD_DIR/isanc_guard.obj"
  "$MINGW_ROOT/bin/llvm-ar" rcs "$BUILD_DIR/libisanc_guard.a" "$BUILD_DIR/isanc_guard.obj"
  PREBUILT_GUARD="$BUILD_DIR/libisanc_guard.a"
fi

echo "=== [3/4] Cross-compiling hardened C++17 Native Desktop UI & Licenser GUI (Windows PE32+ .exe) ==="
CMAKE_EXTRA=()
if [ -n "$PREBUILT_GUARD" ]; then
  CMAKE_EXTRA+=("-DISANC_PREBUILT_GUARD_LIB=${PREBUILT_GUARD}")
fi
cmake -S "$ROOT_DIR/native-ui" -B "$BUILD_DIR" \
  -DCMAKE_BUILD_TYPE=Release \
  -DCMAKE_TOOLCHAIN_FILE="$ROOT_DIR/native-ui/cmake/toolchain-windows-llvm-mingw.cmake" \
  -DISANC_HARDEN=ON \
  -DISANC_OLLVM="$ISANC_OLLVM" \
  -DISANC_CORE_LIB="$ROOT_DIR/target/x86_64-pc-windows-gnullvm/release/libisanc_core.a" \
  -DISANC_KEYGEN_LIB="$ROOT_DIR/target/x86_64-pc-windows-gnullvm/release/libisanc_keygen.a" \
  -DSDL2_MINGW_DIR="/home/ikhsan/.local/opt/sdl2-mingw" \
  "${CMAKE_EXTRA[@]}"
cmake --build "$BUILD_DIR" -j"$(nproc)"

echo "=== [4/4] Staging standalone Windows .exe ==="
mkdir -p "$ROOT_DIR/dist/windows" "$ROOT_DIR/dist/tools"
install -m 755 "$BUILD_DIR/isanc-desktop.exe" "$ROOT_DIR/dist/windows/isanc-desktop.exe"
install -m 755 "$BUILD_DIR/isanc-licenser.exe" "$ROOT_DIR/dist/tools/isanc-licenser.exe"
"$MINGW_ROOT/bin/x86_64-w64-mingw32-strip" --strip-all "$ROOT_DIR/dist/windows/isanc-desktop.exe" "$ROOT_DIR/dist/tools/isanc-licenser.exe" || true

file "$ROOT_DIR/dist/windows/isanc-desktop.exe" "$ROOT_DIR/dist/tools/isanc-licenser.exe"
ls -lh "$ROOT_DIR/dist/windows/isanc-desktop.exe" "$ROOT_DIR/dist/tools/isanc-licenser.exe"
echo "=== Windows Release Build Complete (obf=${ISANC_OBF_ENGINE}) ==="
