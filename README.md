# ISANC — Minecraft Bedrock AFK Client (Web)

Web app buat konek & kontrol bot Minecraft Bedrock (AFK client). Backend
Express + `bedrock-protocol`, frontend 1 file HTML (Tailwind CDN). Tema
merah-hitam ala Netflix, mobile-friendly.

## Instalasi

```bash
npm install
npm start
```

Buka `http://localhost:3000` (atau port lain lewat env `PORT`).

## Kenapa auth kadang "keliatan gagal" sebelumnya

`bedrock-protocol` punya ping tambahan buat auto-deteksi versi server
sebelum connect beneran — ping ini **selalu** pakai backend `raknet-native`
secara hardcoded di source-nya (`src/createClient.js`), terlepas dari
`raknetBackend` yang kita pilih. Ping ini yang sempat bikin crash
`cb is not a function` walau login Microsoft-nya sendiri sudah sukses.
Fix-nya: `skipPing: true` di opsi connect (`lib/botManager.js`), jadi
proses connect langsung pakai versi yang kamu isi di form (atau versi
default library kalau field-nya dikosongin), tanpa lewat ping itu.

## Kenapa gerak/pukul/taruh block sebelumnya tidak ngaruh

Semua versi Bedrock modern pakai **server-authoritative movement & block
breaking** — artinya packet client->server seperti `move_player` dan
`player_action` (start_break/stop_break) itu diabaikan server. Satu-satunya
packet yang beneran didengarkan server buat input pemain (jalan, lompat,
sneak, mecah block) adalah `player_auth_input`, dan itu **wajib dikirim
tiap tick** (termasuk saat diam). Field-nya sudah disesuaikan persis
dengan skema resmi di `lib/botManager.js` (ada link referensinya di
komentar file itu), sumbernya:
- https://github.com/PrismarineJS/minecraft-data/blob/master/data/bedrock/latest/proto.yml
- https://github.com/PrismarineJS/minecraft-data/blob/master/data/bedrock/latest/types.yml
- https://github.com/PrismarineJS/bedrock-protocol/discussions/566

## Fitur

- Custom host & port, versi manual/auto, mode offline.
- Login Microsoft kode 6 digit — modal muncul otomatis dari polling status.
- Simpan/load server (JSON di `data/servers.json`).
- Gerak (maju/mundur/kiri/kanan), sneak (hold), lompat, lihat arah.
- Pukul: entity di jangkauan -> diserang langsung; kalau tidak ada -> mulai
  mecah block di depan (nahan ± 1.5 detik tiap tekan, ulang tekan kalau
  belum pecah).
- Taruh block di depan.
- Mode AFK (jitter nolah + lompat berkala anti-kick).
- Chat in-game dua arah.

## Struktur

```
server.js          -> Express + REST API (polling based, tanpa WebSocket)
lib/botManager.js   -> Bot & wrapper bedrock-protocol (auth, gerak, chat, dll)
public/index.html   -> Frontend 1 file, polling GET /api/bot/:id tiap 1 detik
data/servers.json   -> "Database" JSON server tersimpan
data/auth/<username> -> Token cache Microsoft per username (auto-generate)
```

## Batasan yang perlu kamu tahu

- Field packet pukul/taruh block (`inventory_transaction`) & gerak
  (`player_auth_input`) mengikuti skema "latest" dari minecraft-data. Kalau
  server tujuan versinya jauh lebih lama, kemungkinan ada field yang beda —
  cek proto.yml/types.yml versi yang sesuai di link di atas.
- `raknet-native` (dependency `bedrock-protocol`) perlu compile native
  (C++) saat `npm install` — butuh `build-essential`/`python3` + akses
  internet normal. Runtime kita sendiri default pakai `jsp-raknet` (pure
  JS, di-set lewat `raknetBackend` opsional di `lib/botManager.js`).
