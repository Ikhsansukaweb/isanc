# ISANC — Minecraft Bedrock AFK Client

Aplikasi desktop untuk Linux dan Windows. UI C++17 (Dear ImGui, SDL2, OpenGL)
memanggil core Rust melalui antarmuka C dalam satu proses. Aplikasi tidak
membuka port untuk server kontrol lokal. Port di profil dipakai untuk
koneksi ke server Bedrock atau proxy.

## Build dan jalankan di Linux

Siapkan Rust dan Cargo, compiler C++17, CMake 3.16+, serta header pengembangan
SDL2 dan OpenGL. Jalankan dari direktori utama repo.

```bash
cargo build --locked --release --workspace
cmake -S native-ui -B native-ui/build -DCMAKE_BUILD_TYPE=Release
cmake --build native-ui/build --parallel
./native-ui/build/isanc-desktop --root "$PWD" --check
./native-ui/build/isanc-desktop --root "$PWD"
```

Opsi `--check` memeriksa inisialisasi core tanpa membuka jendela.
Dengan `--root "$PWD"`, aplikasi membaca ikon dari `native-ui/assets/mc-items/`
dan menyimpan profil, cache login, schematic, serta skrip Rhai di `data/`.
Jangan bagikan cache login atau konfigurasi pribadi.

Jalankan tes Rust dengan `cargo test --locked --workspace`.

## Rilis

- `scripts/build_release_linux.sh` menaruh aplikasi di `dist/linux/` dan
  alat lisensi di `dist/tools/`. Jika `~/.local/bin/` tersedia, skrip juga
  memasang aplikasi dan GUI lisensi ke direktori tersebut.
- `scripts/build_release_windows.sh` melakukan cross-compile untuk
  `x86_64-pc-windows-gnullvm` dengan LLVM-MinGW dan SDL2 MinGW.
  Hasilnya ada di `dist/windows/` dan `dist/tools/`.

Sesuaikan lokasi toolchain di skrip rilis, `.cargo/config.toml`, dan
`native-ui/cmake/` jika membangun di mesin lain.

## Palet blok Bedrock 1.26.60

Core menyertakan `rust-core/isanc-core/assets/palette_1_26_60.bin` saat
kompilasi. Palet ini berisi 1.480 nama dan 23.960 state blok. Data diambil
dari palet yang identik pada rilis native Linux dan Windows ISANC.

Untuk membuat ulang palet, gunakan `blockStates.json` Bedrock 1.26.60 dari
PrismarineJS/minecraft-data. Langkah ini hanya diperlukan saat memperbarui data.

```bash
cargo run --locked -p isanc-core --example build_palette -- \
  /path/to/blockStates.json rust-core/isanc-core/assets/palette_1_26_60.bin
cargo test --locked -p isanc-core world::palette
```
