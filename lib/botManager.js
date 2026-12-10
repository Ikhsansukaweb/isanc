'use strict'

const path = require('path')
const dns = require('dns')
const net = require('net')
const crypto = require('crypto')
const EventEmitter = require('events')
const bedrock = require('bedrock-protocol')
const { sendPlayerAlert } = require('./discordNotifier')
const { WorldTracker } = require('./worldTracker')
const { SchematicBuilder } = require('./schematicBuilder')
const { QuarryMiner, getPickaxeDurability } = require('./quarryMiner')
const { AutoLava } = require('./autoLava')
const { Socks5UdpRelay } = require('./socks5Udp')
const {
  detectServerTransport,
  deriveNetherNetNetworkId,
  resolveNetherNetVersion,
  attachNethernetHttpSignaling
} = require('./nethernetHttp')
const { defaultBotPacing, defaultBotSafety, defaultBotAutomation } = require('./profileStore')
const { parseMoneyToken } = require('./economyLedger')
const { parseMcText, extractItemDisplay, normalizeBedrockItemName } = require('./mcText')
const {
  formatFetchError,
  resolveAuthFolder,
  computeReconnectPolicy,
  installJsRaknetSafetyPatch,
  installAuthNetworkResilience
} = require('./netResilience')
const { proxyPool, profileStore, economyLedger } = require('./services')

installAuthNetworkResilience()
installJsRaknetSafetyPatch()

const botEvents = new EventEmitter()

/**
 * ISANC BotManager
 * ------------------------------------------------------------------
 * Auth flow (Microsoft device code, event handling status/chat/entity) di file
 * ini dipertahankan dari versi yang sudah kamu tes & jalan.
 *
 * Yang DIPERBAIKI di versi ini: pergerakan, lompat, sneak, pukul (attack/break
 * block), dan taruh block. Sebelumnya semua itu pakai packet `move_player` /
 * `player_action` yang dikirim CLIENT -> SERVER — itu sebabnya tidak
 * berpengaruh: di semua versi Bedrock modern, server yang jadi otoritas
 * pergerakan & pemecahan block (server-authoritative movement & block
 * breaking, lihat catatan resmi di minecraft-data types.yml field
 * `TransactionUseItem.action_type.break_block`: "When using server auth
 * block breaking ... this is never sent. Instead, block actions are
 * supplied in Player Auth Input."). Jadi packet yang benar buat SEMUA
 * input pemain (jalan, lompat, sneak, mulai/lanjut mecah block) adalah
 * `player_auth_input`, dikirim SETIAP TICK (termasuk saat diam/AFK — kalau
 * tidak dikirim rutin bot bisa "freeze"/dianggap invalid oleh server, lihat
 * https://github.com/PrismarineJS/bedrock-protocol/discussions/566).
 *
 * Referensi field diambil langsung dari skema resmi (bukan tebakan):
 * https://github.com/PrismarineJS/minecraft-data/blob/master/data/bedrock/latest/proto.yml
 * https://github.com/PrismarineJS/minecraft-data/blob/master/data/bedrock/latest/types.yml
 * (packet_player_auth_input, InputFlag, packet_inventory_transaction, Transaction,
 * TransactionUseItem)
 *
 * Kalau server tujuan pakai versi Minecraft yang jauh lebih lama dan menolak
 * packet ini, kemungkinan besar field di sini yang perlu disesuaikan — cek
 * proto.yml/types.yml versi yang sesuai di link atas.
 * ------------------------------------------------------------------
 */

const bots = new Map()

const TICK_MS = 50 // 1 tick Minecraft = 50ms (20 tick/detik)
const MOVE_SPEED = 0.2 // block per tick, kira-kira kecepatan jalan normal
const AFK_INTERVAL_MS = 20000 // jitter anti-kick tiap 20 detik
const CHAT_LOG_LIMIT = 200
const ATTACK_RANGE = 3.5
const BREAK_BURST_MS = 8000 // lama "nahan klik kiri" tiap kali tombol pukul ditekan - sebelumnya
// 1500ms, kenaikan ke 8000ms karena mecah block di survival pake tangan kosong/tool lemah
// bisa makan waktu berdetik-detik (block keras kayak batu jauh lebih lama dari 1.5 detik)

// Simulasi gravitasi lokal SEKEDAR APROKSIMASI (bukan physics asli - kita nggak
// punya data chunk/block jadi nggak bisa deteksi tanah beneran). Nilainya niru
// physics vanilla Minecraft per-tick (gravity 0.08, drag/air resistance 0.98,
// kecepatan awal lompat 0.42). Tujuannya cuma biar posisi Y yang kita kirim ke
// server nggak diem konstan pas nggak nginjek tanah (itu bikin server/anti-cheat
// ngeliat kita kayak "melayang" dan nolak gerakan). Posisi asli tetap dari
// server lewat move_player/correct_player_move_prediction (lihat _tick()).
const GRAVITY = 0.08
const AIR_DRAG = 0.98
const JUMP_VELOCITY = 0.42
const EYE_HEIGHT = 1.6200103759765625 // exact Bedrock eye offset di atas kaki
const JUMP_AIR_MS = 700 // perkiraan lama lompat normal (naik+turun) buat fallback onGround, lihat jump()
const ACTION_CONFIRM_TIMEOUT_MS = 2500 // lama nunggu update_block sebagai bukti pukul/taruh kepakai server

// Dua hal ini nggak ada di versi sebelumnya, ditambahkan berdasarkan catatan
// debugging anti-cheat (kick dalam ~10 detik pertama setelah spawn):
const TICK_JITTER_MS = 4 // +/- ms acak di interval kirim player_auth_input
const SPAWN_GRACE_MS = 3000 // tunda AKSI AKTIF (lompat/pukul/taruh) sesaat setelah spawn

function nowId () {
  return 'bot_' + Date.now().toString(36) + Math.random().toString(36).slice(2, 7)
}

function clamp (v, min, max) {
  return Math.max(min, Math.min(max, v))
}

function deg2rad (d) {
  return (d * Math.PI) / 180
}

// Vektor hadap (dunia) dari yaw, konvensi Bedrock: yaw 0 menghadap +Z
function forwardVector (yawDeg) {
  const rad = deg2rad(yawDeg)
  return { x: -Math.sin(rad), z: Math.cos(rad) }
}

function dist3 (a, b) {
  const dx = a.x - b.x
  const dy = a.y - b.y
  const dz = a.z - b.z
  return Math.sqrt(dx * dx + dy * dy + dz * dz)
}

// item kosong ("tangan kosong") - network_id 0 valid buat held_item di transaksi
// TAPI CUMA buat tipe `Item` (dipakai TransactionUseItem/taruh block), yang
// field-nya conditional: kalau network_id 0, field lain SKIP (lihat types.yml
// `Item._: network_id? if 0: void`).
const EMPTY_ITEM = { network_id: 0 }

// BUG YANG DIPERBAIKI (penyebab "Attack gagal: SizeOf error for undefined"):
// held_item buat item_use_on_entity (nyerang entity) itu tipe `ItemV4`, yang
// SKEMANYA BEDA dari `Item` - field count/metadata/block_runtime_id/extra_data
// SELALU wajib ada apa pun nilai network_id-nya (nggak ada percabangan "kalau
// 0 skip" kayak di `Item`, lihat types.yml `ItemV4:` - flat, semua field
// wajib). EMPTY_ITEM di atas cuma punya network_id, jadi field `extra_data`
// (tipe ByteArray) yang hilang bikin serializer coba baca Buffer dari
// `undefined` -> persis pesan error yang muncul. Fix-nya: buat objek "tangan
// kosong" versi ItemV4 yang lengkap, khusus buat nyerang entity.
const EMPTY_ITEM_V4 = { network_id: 0, count: 0, metadata: 0, block_runtime_id: 0, extra_data: Buffer.alloc(0) }

function isEmptyItem (item) {
  return !item || !item.network_id
}

// StackNetworkID item ini kalau ada (dibawa item.net_id_variant, cuma keisi kalau tipenya
// 'item_stack_net_id' - lihat types.yml ItemV4NetIdVariant). Dipakai clickContainerSlot()
// buat ngisi field `stack_id` di ItemStackRequest, yang menurut skema dicek server buat
// mastiin kita nggak "salah sangka" isi slot itu (misal barusan berubah). Kalau nggak ada
// (item lama/server nggak kirim), fallback 0 - beberapa server toleran, beberapa nolak;
// itu sebabnya clickContainerSlot() tetap kasih feedback jujur lewat item_stack_response.
function stackIdOf (item) {
  if (!item) return 0
  if (typeof item.stack_id === 'number') return item.stack_id
  if (item.has_stack_id && typeof item.stack_id === 'number') return item.stack_id
  if (item.net_id_variant && typeof item.net_id_variant.id === 'number') return item.net_id_variant.id
  return 0
}

function toTransactionItem (item) {
  if (isEmptyItem(item)) {
    return {
      network_id: 0,
      count: 0,
      metadata: 0,
      has_stack_id: false,
      block_runtime_id: 0,
      extra: { has_nbt: 0, can_place_on: [], can_destroy: [] }
    }
  }
  return {
    network_id: item.network_id,
    count: item.count || 1,
    metadata: item.metadata || 0,
    has_stack_id: false,
    block_runtime_id: item.block_runtime_id || 0,
    extra: item.extra || { has_nbt: 0, can_place_on: [], can_destroy: [] }
  }
}

let _classicSteveEntry = null
function getClassicSteveSkinEntry () {
  if (_classicSteveEntry) return _classicSteveEntry
  const W = 64; const H = 64
  const buf = Buffer.alloc(W * H * 4, 0) // transparent by default (keeps 2nd layers clean)
  const setPx = (x, y, r, g, b, a = 255) => {
    if (x < 0 || x >= W || y < 0 || y >= H) return
    const o = (y * W + x) * 4
    buf[o] = r; buf[o + 1] = g; buf[o + 2] = b; buf[o + 3] = a
  }
  const fillRect = (x0, y0, rw, rh, r, g, b, jitter = 6) => {
    for (let y = y0; y < y0 + rh; y++) {
      for (let x = x0; x < x0 + rw; x++) {
        const n = (((x * 37 + y * 73) ^ (x * y)) & 15) - 7
        const d = Math.round((n / 7) * jitter)
        setPx(x, y,
          Math.max(0, Math.min(255, r + d)),
          Math.max(0, Math.min(255, g + d)),
          Math.max(0, Math.min(255, b + d)), 255)
      }
    }
  }

  // Head base (0..31, 0..15): hair top/back/sides + classic Steve face
  fillRect(8, 0, 8, 8, 52, 34, 20, 7)      // Top hair
  fillRect(16, 0, 8, 8, 168, 120, 92, 5)   // Bottom chin
  fillRect(0, 8, 8, 8, 188, 138, 108, 5)   // Right side skin
  fillRect(0, 8, 8, 3, 52, 34, 20, 6)      // Right side hair top
  fillRect(0, 11, 3, 2, 52, 34, 20, 5)     // Right side hair back
  fillRect(16, 8, 8, 8, 188, 138, 108, 5)  // Left side skin
  fillRect(16, 8, 8, 3, 52, 34, 20, 6)     // Left side hair top
  fillRect(21, 11, 3, 2, 52, 34, 20, 5)    // Left side hair back
  fillRect(24, 8, 8, 8, 52, 34, 20, 7)     // Back hair
  fillRect(24, 14, 8, 2, 174, 124, 96, 4)  // Back neck
  // Front face (8..15, 8..15)
  fillRect(8, 8, 8, 8, 194, 144, 114, 5)
  fillRect(8, 8, 8, 2, 50, 32, 18, 6)      // Forehead hair
  setPx(8, 10, 50, 32, 18); setPx(15, 10, 50, 32, 18) // Sideburns
  // Eyes (row y=12)
  setPx(9, 12, 248, 248, 248); setPx(10, 12, 74, 64, 152)
  setPx(13, 12, 74, 64, 152); setPx(14, 12, 248, 248, 248)
  // Nose & classic Steve beard/smile
  setPx(11, 13, 156, 104, 80); setPx(12, 13, 156, 104, 80)
  setPx(10, 14, 92, 56, 36); setPx(11, 14, 134, 82, 64); setPx(12, 14, 134, 82, 64); setPx(13, 14, 92, 56, 36)
  for (let x = 10; x <= 13; x++) setPx(x, 15, 88, 52, 34)

  // Torso (16..39, 16..31): iconic cyan/teal Steve shirt
  fillRect(20, 16, 8, 4, 0, 158, 164, 6)   // Top
  fillRect(28, 16, 8, 4, 0, 134, 140, 6)   // Bottom
  fillRect(16, 20, 24, 12, 0, 166, 172, 8) // Sides + Front + Back
  setPx(23, 20, 188, 138, 108); setPx(24, 20, 188, 138, 108) // V-neck collar
  setPx(23, 21, 178, 128, 100); setPx(24, 21, 178, 128, 100)

  // Arms: Right (40..55, 16..31) & Left (32..47, 48..63)
  const paintArm = (ax, ay) => {
    fillRect(ax + 4, ay, 4, 4, 0, 162, 168, 6)       // Top sleeve
    fillRect(ax + 8, ay, 4, 4, 178, 128, 100, 5)     // Bottom hand
    fillRect(ax, ay + 4, 16, 4, 0, 164, 170, 7)      // Short sleeve
    fillRect(ax, ay + 8, 16, 8, 188, 138, 108, 6)    // Forearm skin
  }
  paintArm(40, 16)
  paintArm(32, 48)

  // Legs: Right (0..15, 16..31) & Left (16..31, 48..63)
  const paintLeg = (lx, ly) => {
    fillRect(lx + 4, ly, 4, 4, 52, 52, 138, 5)       // Top waist
    fillRect(lx + 8, ly, 4, 4, 82, 82, 86, 5)        // Shoe sole
    fillRect(lx, ly + 4, 16, 10, 56, 58, 148, 8)     // Blue jeans
    fillRect(lx, ly + 14, 16, 2, 108, 108, 114, 6)   // Gray shoes
  }
  paintLeg(0, 16)
  paintLeg(16, 48)

  let hashNum = 0x811c9dc5
  for (let i = 0; i < buf.length; i += 4) {
    hashNum ^= buf[i] ^ (buf[i + 1] << 8) ^ (buf[i + 2] << 16)
    hashNum = Math.imul(hashNum, 0x01000193)
  }
  _classicSteveEntry = {
    width: W,
    height: H,
    rgbaB64: buf.toString('base64'),
    hash: 'steve_' + (hashNum >>> 0).toString(16),
    isFallback: true
  }
  return _classicSteveEntry
}

class Bot {
  constructor (id, config) {
    this.id = id
    this.config = config
    this.client = null
    this.status = 'connecting' // connecting | awaiting_auth | authenticated | joined | spawned | kicked | disconnected | error
    this.msaCode = null
    this.error = null
    this.kickReason = null

    this.autoReconnect = config.autoReconnect !== undefined ? !!config.autoReconnect : true
    this.reconnectDelay = Number(config.reconnectDelay) || 10000
    this.proxyId = config.proxyId || null
    this._socksRelay = null
    this._nethernetHttp = null
    this.pingMs = null
    this.renderDistance = null
    this.paused = false
    this._reconnectTimer = null
    this._wasDisconnected = false
    this._hasEmittedDc = false
    this._manualDisconnect = false
    this._lastInboundPacketAt = 0
    this._watchdogTimer = null
    this._moveWatchPos = null
    this._moveStuckSince = 0
    this._lastMoveIntentAt = 0
    this._setbackHistory = []
    this._lastForceReconnectAt = 0
    this._forceOneShotReconnect = false
    this._resumeAutoLavaAfterReconnect = false

    this.pacing = { ...defaultBotPacing(), ...(config.pacing || {}) }
    this.safety = {
      ...defaultBotSafety(),
      ...(config.safety || {}),
      whitelist: Array.isArray(config.safety?.whitelist) ? [...config.safety.whitelist] : [...defaultBotSafety().whitelist]
    }
    this.automation = {
      afkMiner: { ...defaultBotAutomation().afkMiner, ...(config.automation?.afkMiner || {}) },
      mobGrinder: { ...defaultBotAutomation().mobGrinder, ...(config.automation?.mobGrinder || {}) },
      commandScheduler: { ...defaultBotAutomation().commandScheduler, ...(config.automation?.commandScheduler || {}) },
      autoPlace: { ...defaultBotAutomation().autoPlace, ...(config.automation?.autoPlace || {}) },
      autoDrop: {
        ...defaultBotAutomation().autoDrop,
        ...(config.automation?.autoDrop || {}),
        blacklist: Array.isArray(config.automation?.autoDrop?.blacklist)
          ? [...config.automation.autoDrop.blacklist]
          : [...defaultBotAutomation().autoDrop.blacklist]
      },
      autoTotem: { ...defaultBotAutomation().autoTotem, ...(config.automation?.autoTotem || {}) },
      antiAfkPro: { ...defaultBotAutomation().antiAfkPro, ...(config.automation?.antiAfkPro || {}) }
    }
    this.stats = {
      soldMoney: 0,
      soldStacks: 0,
      sellRuns: 0,
      paidMoney: 0,
      payCount: 0
    }
    this._lastSellConfirmAt = 0
    this._lastSellConfirmStacks = 0
    this._packetLogs = []
    this._afkMinerTimer = null
    this._mobGrinderTimer = null
    this._cmdSchedTimer = null
    this._autoPlaceTimer = null
    this._autoDropTimer = null
    this._autoTotemTimer = null
    this._antiAfkTimer = null
    this._antiAfkStep = 0
    this.offhandItem = null
    this.armor = [null, null, null, null] // 0=helmet, 1=chestplate, 2=leggings, 3=boots
    this._lastPlayerAlertAt = new Map()
    this._lastDurabilityAlertAt = 0
    this._lastStrangerAlertAt = 0

    this.runtimeId = null
    this.position = { x: 0, y: 64, z: 0 }
    this._lastSentPos = { x: 0, y: 64, z: 0 }
    this.yaw = 0
    this.pitch = 0
    this.onGround = true
    this.health = 20
    this.food = 20
    this.saturation = 5
    this.autoEat = true
    this._eating = false
    this._lastEatAt = 0
    this._authTick = 0n
    this._pendingHandledTeleport = false
    this._nextTickAt = null

    this.chat = []
    this.entities = new Map() // runtime_id (BigInt) -> { uniqueId, position, name, kind }
    this._playerEntities = new Map() // ridKey -> ent (hanya player, menghindari scan ribuan mob/item farm)
    this._playerSkins = new Map() // lowercase username / uuid -> { width, height, rgbaB64, hash }
    this._uuidToName = new Map() // lowercase uuid -> lowercase username
    this._entitiesByUniqueId = new Map() // uniqueId -> ridKey (O(1) lookup di remove_entity)
    this.playersOnline = 0

    this.inventory = [] // ItemNew[] mentah dari inventory_content, index = slot (0-8 hotbar, 9-35 tas)
    this.selectedHotbarSlot = 0
    this._velX = 0 // kecepatan horizontal lokal (vanilla ground/air physics untuk GrimAC)
    this._velZ = 0
    this._velY = 0 // kecepatan vertikal lokal, buat aproksimasi gravitasi di _tick()

    // Nama item (runtime_id -> nama, mis. "minecraft:diamond_sword") dikirim server SEKALI
    // lewat packet item_registry pas awal join. Field `network_id` di tiap slot inventory/
    // container itu angka runtime yang cuma valid buat SESI INI (beda tiap dunia/server),
    // makanya harus dipetakan balik ke nama lewat tabel ini biar enak dibaca di UI.
    this._itemNames = new Map()

    // Chest/container yang lagi kebuka (hasil tombol "Buka Chest"). windowId dipakai buat
    // nyocokin inventory_content/inventory_slot mana yang punya isi container ini (bukan
    // tas utama kita), dan buat container_close pas ditutup.
    this.container = { open: false, windowId: null, windowType: null, position: null, slots: [] }
    this._containerContentCache = new Map() // window_id -> slots array
    this._pendingContainerOpen = null // { pos, at } - nunggu konfirmasi container_open dari server
    this._pendingContainerOpenTimeout = null
    this._pendingInteractBlock = null // { targetPos, hotbarSlot, heldItem } - ditempelkan di player_auth_input tick berikutnya

    // Sign editor & Modal Form state (mis. SignGUI search/amount di DonutSMP / GeyserMC)
    this.signEditor = { open: false, position: null, isFront: true, lines: ['', '', '', ''], inputLine: 0, openedAt: 0 }
    this._signNbtCache = new Map() // "x,y,z" -> { nbt, at }
    this._signRawNbt = null
    this.modalForm = { open: false, formId: null, type: null, title: '', content: '', buttons: [], elements: [], openedAt: 0 }

    // Counter buat request_id di packet item_stack_request (dipakai clickContainerSlot()) -
    // WAJIB unik per request biar balasan item_stack_response bisa dicocokin balik lewat
    // _pendingStackRequests. Server nggak peduli urutannya asal nggak dobel dalam 1 sesi.
    this._stackRequestId = 0
    this._pendingStackRequests = new Map() // request_id -> { desc, at, timeout }

    this.moveState = { forward: false, back: false, left: false, right: false, sneak: false }
    this.afk = false
    this.autoSell = false
    this._autoSellTimer = null
    this._selling = false
    this._sellLoopActive = false
    this._sellLoopGen = 0
    this._sellSessionOpen = false
    this.autoPay = false
    this.autoPayTarget = ''
    this._autoPayIntervalMs = 10 * 60 * 1000 // 10 menit sekali
    this._autoPayTimer = null
    this._autoPayInitTimer = null
    this._lastAutoPayCycleAt = 0
    this._payNowRequested = false
    this._checkingBal = false
    this._checkingBalSince = 0
    this._waitingBalForPay = null
    this._waitingPayResult = null
    this._lastCommandAt = 0
    this._autoSellDebounceTimer = null
    this._jumpTicks = 0
    this._airborneSince = 0 // timestamp waktu terakhir kali onGround jadi false, dari SUMBER MANAPUN (lihat _setOnGround)
    this._prevSneak = false // buat deteksi tepi start_sneaking/stop_sneaking, lihat _tick()

    // Konfirmasi pukul/taruh block dari server (lihat listener 'update_block'
    // di connect() dan penjelasan di attack()/placeBlock()).
    this._pendingBlockAction = null // { kind: 'pecah'|'taruh', pos: {x,y,z}, at: timestamp }
    this._pendingBlockTimeout = null

    // Otopilot jalan ke koordinat (fitur "goto")
    this.autoWalk = null // { x, y, z } - y boleh null (nggak dipakai, cuma jalan datar)
    this._autoWalkStuckPos = null
    this._autoWalkStuckTicks = 0

    // state buat "pukul/mecah block" (block_action di player_auth_input)
    this._breaking = false
    this._breakPos = null
    this._breakFace = 1
    this._breakFirstTick = false
    this._breakFinishAction = null // 'predict_break' | 'abort_break' (one-shot di tick berikutnya)
    this._breakTimeout = null
    this._breakWaiter = null

    // state buat "taruh block" - one-shot, ditempelin ke field `transaction` di
    // player_auth_input tick berikutnya (lihat _tick() dan placeBlock()). BUKAN
    // dikirim sebagai paket inventory_transaction berdiri sendiri lagi - itu
    // yang bikin server (anti-cheat ketat) ngabaikan diam-diam karena gak
    // nyambung ke tick dunia, beda dari block_action (pukul) yang emang dari
    // awal udah lewat player_auth_input dan kebukti dapet balesan server.
    this._pendingPlace = null
    this._pendingPlaceWaiter = null
    this._pendingItemStackRequest = null

    this._walkPath = []
    this._walkResolve = null
    this._walkTimeout = null

    this.worldTracker = new WorldTracker(config.version)
    this.schematicBuilder = new SchematicBuilder(this, botEvents)
    this.quarryMiner = new QuarryMiner(this, botEvents)
    this.autoLava = new AutoLava(this, botEvents)

    this._moveTimer = null
    this._afkTimer = null
    this._spawnedAt = 0 // dipakai _warmedUp(), diisi pas event 'spawn'

    if (config.autoEat !== undefined) this.autoEat = !!config.autoEat
    if (config.afk !== undefined) this.afk = !!config.afk
    if (config.autoSell !== undefined) this.autoSell = !!config.autoSell
    if (config.autoPayTarget) this.autoPayTarget = String(config.autoPayTarget)
    if (config.autoPay !== undefined) this.autoPay = !!config.autoPay
    if (config.autoPayIntervalMin) this._autoPayIntervalMs = Math.max(1, Number(config.autoPayIntervalMin)) * 60 * 1000
  }

  // Dipakai jump()/attack()/placeBlock() buat nolak aksi aktif dalam beberapa
  // detik pertama setelah spawn (SPAWN_GRACE_MS). player_auth_input "diam"
  // tetap jalan terus dari _tick() selama grace ini (WAJIB, biar nggak
  // dianggap freeze) - yang ditunda cuma aksi yang lebih berat kayak
  // start_jumping/inventory_transaction, yang menurut catatan debugging bisa
  // ditolak/di-flag kalau server belum selesai kirim full_chunk_data.
  _warmedUp () {
    return this._spawnedAt > 0 && (Date.now() - this._spawnedAt) >= SPAWN_GRACE_MS
  }

  _warmupChat (aksi) {
    const sisaMs = SPAWN_GRACE_MS - (Date.now() - this._spawnedAt)
    this.pushChat({
      system: true,
      message: 'Masih warm-up (~' + Math.max(1, Math.ceil(sisaMs / 1000)) + ' detik lagi) - ' +
        aksi + ' ditunda dulu biar nggak keanggep gerakan invalid sama server.'
    })
  }

  pushChat (entry) {
    let item = { ...entry, at: Date.now() }
    if (!Array.isArray(item.segments)) {
      const parsed = parseMcText(item.message || '', item.parameters || [])
      if (parsed.plain) item.message = parsed.plain
      item.segments = parsed.segments
    }
    delete item.parameters
    this.chat.push(item)
    if (this.chat.length > CHAT_LOG_LIMIT) this.chat.shift()
    botEvents.emit('bot_chat', { botId: this.id, username: this.config?.username, entry: item })
  }

  _ridKey (rid) {
    if (rid == null) return null
    try { return String(BigInt(rid)) } catch (_) { return String(rid) }
  }

  _trackEntity (ridKey, ent) {
    if (!ridKey || !ent) return
    if (this.entities.has(ridKey)) this._untrackEntity(ridKey)
    this.entities.set(ridKey, ent)
    if (ent.kind === 'player') this._playerEntities.set(ridKey, ent)
    if (ent.uniqueId) this._entitiesByUniqueId.set(ent.uniqueId, ridKey)
    if (this.entities.size > 4000) {
      let pruned = 0
      for (const [k, v] of this.entities) {
        if (v && v.kind !== 'player') {
          this._untrackEntity(k)
          if (++pruned >= 500) break
        }
      }
    }
  }

  _untrackEntity (ridKey) {
    if (!ridKey) return null
    const ent = this.entities.get(ridKey)
    if (!ent) return null
    this.entities.delete(ridKey)
    if (ent.kind === 'player') this._playerEntities.delete(ridKey)
    if (ent.uniqueId && this._entitiesByUniqueId.get(ent.uniqueId) === ridKey) {
      this._entitiesByUniqueId.delete(ent.uniqueId)
    }
    return ent
  }

  _pruneOutOfRangePlayers () {
    const rd = Number(this.renderDistance)
    const maxDist = Number.isFinite(rd) && rd > 0 ? Math.max(48, rd * 16 + 24) : 256
    const now = Date.now()
    for (const [k, ent] of this._playerEntities) {
      if (!ent || ent.kind !== 'player') {
        this._playerEntities.delete(k)
        continue
      }
      if (!ent.position || !this.position) {
        if (now - (ent.updatedAt || 0) > 10000) this._untrackEntity(k)
        continue
      }
      const horizDist = Math.hypot(ent.position.x - this.position.x, ent.position.z - this.position.z)
      if (horizDist > maxDist) {
        this._untrackEntity(k)
      }
    }
  }

  _recordPacket (direction, name, summary = '') {
    this._packetLogs.push({
      at: Date.now(),
      dir: direction,
      name: String(name || ''),
      summary: String(summary || '').slice(0, 140)
    })
    if (this._packetLogs.length > 150) {
      this._packetLogs.splice(0, this._packetLogs.length - 150)
    }
  }

  // BUG YANG DIPERBAIKI (penyebab regresi "lompat sekarang malah gabisa"):
  // versi sebelumnya cuma nyetel timer "anggap sudah mendarat" pas KITA
  // SENDIRI yang mulai lompat. Tapi onGround juga bisa jadi false dari SUMBER
  // LAIN (misal server ngirim koreksi on_ground:false karena kita kepental
  // dikit, atau jalan dari tepi). Kalau itu terjadi di server yang jarang
  // ngirim koreksi on_ground:true balik, bot kekunci nganggep diri "di udara
  // selamanya" dan jump() nolak terus. Sekarang SEMUA jalur yang bikin
  // onGround jadi false wajib lewat fungsi ini, jadi timer fallback-nya
  // konsisten nyala nggak peduli penyebabnya, dan bakal otomatis pulih abis
  // JUMP_AIR_MS walau server nggak pernah ngasih konfirmasi baliknya.
  _setOnGround (grounded) {
    if (grounded) {
      this.onGround = true
      this._airborneSince = 0
    } else if (this.onGround) {
      this.onGround = false
      this._airborneSince = Date.now()
    }
  }

  // Kasih tau jujur ke user kalau server baru aja "narik balik" posisi bot
  // secara signifikan - biasanya artinya gerakan/tindakan barusan DITOLAK
  // server (anti-cheat, nabrak sesuatu, atau di luar jangkauan yang
  // diperbolehkan), bukan cuma koreksi micro yang wajar tiap saat.
  //
  // BUG YANG DIPERBAIKI (false alarm abis pindah server/lobi, mis. `/server
  // ekonomi`): move_player.mode punya nilai 'teleport'/'reset' buat
  // reposisi YANG MEMANG DISENGAJA server (pindah dunia, portal, command
  // /tp, dll) - itu BUKAN penolakan gerakan, jadi jangan dilaporkan sebagai
  // "kemungkinan ditolak". Ditambah grace period sesaat sesudah teleport
  // (posisi masih suka "settle" beberapa kali dalam 1-2 detik pertama).
  _reportServerCorrection (newPos, mode) {
    if (mode === 'teleport' || mode === 'reset') {
      this._teleportGraceUntil = Date.now() + 2000
      return
    }
    if (this._teleportGraceUntil && Date.now() < this._teleportGraceUntil) return

    const moved = dist3(this.position, newPos)
    if (moved < 1.0) return
    console.log(`[rubberband] moved=${moved.toFixed(2)} mode=${mode || '-'} from=(${this.position.x.toFixed(2)},${this.position.y.toFixed(2)},${this.position.z.toFixed(2)}) to=(${newPos.x.toFixed(2)},${newPos.y.toFixed(2)},${newPos.z.toFixed(2)})`)
    const now = Date.now()
    if (this._lastCorrectionMsgAt && now - this._lastCorrectionMsgAt < 4000) return
    this._lastCorrectionMsgAt = now
    this.pushChat({
      system: true,
      message: 'Server barusan narik balik posisi bot sejauh ~' + moved.toFixed(1) + ' blok - kemungkinan gerakan/tindakan tadi ditolak (anti-cheat, nabrak, atau nggak valid).'
    })
  }

  // Ubah 1 slot mentah (ItemNew/ItemV4 dari protokol) jadi bentuk simpel buat dikirim ke
  // frontend: null kalau kosong, atau { name, count } kalau ada isinya. Nama diambil dari
  // tabel _itemNames (diisi dari packet item_registry) - kalau belum ketemu (server belum
  // kirim/item custom), fallback tampilin "item #<network_id>" daripada kosong tanpa info.
  _simplifySlot (item) {
    if (isEmptyItem(item)) return null
    const raw = this._itemNames.get(item.network_id)
    const name = raw ? normalizeBedrockItemName(raw, item.metadata) : ('item #' + item.network_id)
    const out = { name, count: item.count || 1 }
    const disp = extractItemDisplay(item)
    if (disp.displayName) out.displayName = disp.displayName
    if (disp.displayColor) out.displayColor = disp.displayColor
    if (disp.lore && disp.lore.length > 0) out.lore = disp.lore
    if (/(pickaxe|shovel|axe|sword|hoe|shears|fishing_rod|helmet|chestplate|leggings|boots|elytra|trident|mace|bow|crossbow)/i.test(name)) {
      const dur = getPickaxeDurability({ ...item, name })
      out.durability = dur.current
      out.maxDurability = dur.max
      out.durabilityPercent = dur.percent
    }
    return out
  }

  // Bentuk array 36 slot tetap (0-8 hotbar, 9-35 tas utama) biar frontend gampang render
  // grid tanpa perlu mikirin index yang bolong-bolong.
  _fullInventoryJSON () {
    return Array.from({ length: 36 }, (_, i) => this._simplifySlot(this.inventory[i]))
  }

  getNearbyPlayers () {
    this._pruneOutOfRangePlayers()
    const byName = new Map()
    const selfName = (this.config.username || '').toLowerCase()
    const selfRidKey = this._ridKey(this.runtimeId)

    for (const [k, ent] of this._playerEntities) {
      if (!ent || ent.kind !== 'player') continue
      if (selfRidKey != null && k === selfRidKey) continue
      const pname = String(ent.name || '').trim()
      if (!pname) continue
      const lowerName = pname.toLowerCase()
      if (lowerName === selfName) continue

      let distance = null
      if (ent.position && this.position) {
        distance = Math.hypot(
          ent.position.x - this.position.x,
          ent.position.y - this.position.y,
          ent.position.z - this.position.z
        )
      }
      const entry = {
        name: pname,
        uuid: ent.uuid || null,
        yaw: typeof ent.yaw === 'number' ? ent.yaw : 0,
        distance: distance != null ? Number(distance.toFixed(1)) : null,
        position: ent.position ? { ...ent.position } : null
      }
      const prev = byName.get(lowerName)
      if (!prev || (entry.distance != null && (prev.distance == null || entry.distance < prev.distance))) {
        byName.set(lowerName, entry)
      }
    }
    return Array.from(byName.values()).sort((a, b) => (a.distance ?? 9999) - (b.distance ?? 9999))
  }

  toStatusJSON () {
    const nearby = this.getNearbyPlayers()
    const px = this.proxyId ? proxyPool.get(this.proxyId) : null
    return {
      id: this.id,
      config: {
        host: this.config.host,
        port: this.config.port,
        version: this.config.version,
        username: this.config.username,
        offline: this.config.offline,
        proxyId: this.proxyId || null
      },
      status: this.status,
      paused: this.paused,
      msaCode: this.msaCode,
      error: this.error,
      kickReason: this.kickReason,
      proxyId: this.proxyId || null,
      proxyLabel: px ? `${px.host}:${px.port}` : 'Direct',
      pingMs: this.pingMs != null ? this.pingMs : (px && px.pingMs >= 0 ? px.pingMs : null),
      renderDistance: this.renderDistance,
      uptimeSec: this._spawnedAt > 0 && this.status === 'spawned' ? Math.floor((Date.now() - this._spawnedAt) / 1000) : 0,
      position: this.position,
      yaw: this.yaw,
      pitch: this.pitch,
      onGround: this.onGround,
      health: this.health,
      food: this.food,
      autoEat: this.autoEat,
      afk: this.afk,
      autoSell: this.autoSell,
      autoPay: this.autoPay,
      autoPayTarget: this.autoPayTarget,
      autoReconnect: this.autoReconnect,
      autoWalk: this.autoWalk,
      pacing: this.pacing,
      safety: {
        ...this.safety,
        whitelist: this.getMergedWhitelist()
      },
      automation: this.automation,
      stats: this.stats,
      playersOnline: nearby.length,
      nearbyPlayers: nearby,
      renderedPlayersCount: nearby.length,
      heldItemEmpty: isEmptyItem(this.inventory[this.selectedHotbarSlot]),
      selectedHotbarSlot: this.selectedHotbarSlot,
      inventory: this._fullInventoryJSON(),
      armor: [0, 1, 2, 3].map(i => this._simplifySlot(this.armor[i])),
      offhand: this._simplifySlot(this.offhandItem),
      container: {
        open: this.container.open,
        windowType: this.container.windowType,
        position: this.container.position,
        slots: this.container.open ? this.container.slots.map(s => this._simplifySlot(s)) : []
      },
      signEditor: {
        open: this.signEditor.open,
        position: this.signEditor.position,
        isFront: this.signEditor.isFront,
        lines: this.signEditor.open ? this.signEditor.lines : [],
        inputLine: this.signEditor.inputLine || 0,
        openedAt: this.signEditor.openedAt
      },
      modalForm: {
        open: this.modalForm.open,
        formId: this.modalForm.formId,
        type: this.modalForm.type,
        title: this.modalForm.title,
        content: this.modalForm.content,
        buttons: this.modalForm.open ? this.modalForm.buttons : [],
        elements: this.modalForm.open ? this.modalForm.elements : [],
        openedAt: this.modalForm.openedAt
      },
      schematic: this.schematicBuilder ? this.schematicBuilder.getSummary() : null,
      quarry: this.quarryMiner ? this.quarryMiner.getSummary() : null,
      autoLava: this.autoLava ? this.autoLava.getSummary() : null,
      chat: this.chat.slice(-80),
      packetLogs: this._packetLogs.slice(-60)
    }
  }

  getWorldSlice (halfSize = 0, yOffset = 0, fixedY = null) {
    this._pruneOutOfRangePlayers()
    const reqHs = Number(halfSize) || 0
    const autoHs = this.renderDistance && this.renderDistance > 0
      ? Math.min(160, Math.max(48, Math.round(this.renderDistance * 8)))
      : 64
    const hs = reqHs > 0 ? Math.max(8, Math.min(160, Math.round(reqHs))) : autoHs
    const px = Math.floor(this.position?.x || 0)

    let py
    if (fixedY !== null && fixedY !== undefined && Number.isFinite(Number(fixedY))) {
      py = Math.round(Number(fixedY))
    } else {
      const rawFeet = (this.position?.y ?? 65.62) - 1.62
      const cand = Math.floor(rawFeet + 0.15)
      const now = Date.now()
      if (this._stableMapBaseY == null || Math.abs(cand - this._stableMapBaseY) >= 2) {
        this._stableMapBaseY = cand
        this._stableMapBaseCand = cand
        this._stableMapBaseAt = now
      } else if (cand !== this._stableMapBaseY) {
        // Hysteresis anti-flicker (cegah bobbing air/slab atau jitter ±0.05 blok membalik layer)
        if (this.onGround && Math.abs(rawFeet - cand) < 0.12) {
          if (this._stableMapBaseCand !== cand) {
            this._stableMapBaseCand = cand
            this._stableMapBaseAt = now
          } else if (now - (this._stableMapBaseAt || 0) >= 850) {
            this._stableMapBaseY = cand
          }
        } else {
          this._stableMapBaseCand = cand
          this._stableMapBaseAt = now
        }
      } else {
        this._stableMapBaseCand = cand
        this._stableMapBaseAt = now
      }
      py = this._stableMapBaseY + Math.round(Number(yOffset) || 0)
    }
    const pz = Math.floor(this.position?.z || 0)
    const size = hs * 2 + 1
    const grid = []

    // Minta subchunk secara periodik agar area map luas ikut ter-decode di Bedrock subchunk_request mode
    if (this.worldTracker?.usesSubChunkRequests && this.status === 'spawned') {
      const now = Date.now()
      const sig = `${hs}:${py >> 4}:${px >> 4}:${pz >> 4}`
      if (!this._lastSliceReqAt || (now - this._lastSliceReqAt) > 3500 || this._lastSliceReqSig !== sig) {
        this._lastSliceReqAt = now
        this._lastSliceReqSig = sig
        const r = Math.min(hs, 160)
        this.worldTracker.requestAreaSubChunks(px - r, py - 16, pz - r, px + r, py + 16, pz + r)
      }
    }

    // Legend:
    // 0=unloaded, 1=floor(py-1), 2=solid_wall, 3=ore, 4=water/ice, 5=lava/fire,
    // 6=container, 7=bedrock/obsidian, 8=pit_floor(py-2..4), 9=loaded_air, 10=redstone, 11=nature/wood, 12=surface_wall
    for (let dz = -hs; dz <= hs; dz++) {
      for (let dx = -hs; dx <= hs; dx++) {
        const blk = this.worldTracker ? this.worldTracker.getBlock(px + dx, py, pz + dz) : null
        let code = 0
        if (blk && blk.loaded) {
          const nm = String(blk.name || '').toLowerCase()
          if (blk.isAir || nm === 'air' || nm === 'cave_air') {
            code = 9 // open air terload
            for (let d = 1; d <= 4; d++) {
              const fl = this.worldTracker.getBlock(px + dx, py - d, pz + dz)
              if (fl && fl.loaded && !fl.isAir) {
                const fnm = String(fl.name || '').toLowerCase()
                if (fnm.includes('lava') || fnm.includes('magma')) code = 5
                else if (fnm.includes('water')) code = 4
                else if (d === 1 && (fnm.includes('chest') || fnm.includes('shulker') || fnm.includes('barrel') || fnm.includes('hopper') || fnm.includes('crafter'))) code = 6
                else code = (d === 1) ? 1 : 8
                break
              }
            }
          } else if (nm.includes('lava') || nm.includes('fire') || nm.includes('magma')) {
            code = 5
          } else if (nm.includes('water') || nm.includes('ice')) {
            code = 4
          } else if (nm.includes('chest') || nm.includes('shulker') || nm.includes('barrel') || nm.includes('hopper') || nm.includes('furnace') || nm.includes('crafter') || nm.includes('dispenser') || nm.includes('dropper')) {
            code = 6
          } else if (nm.includes('ore') || nm.includes('diamond') || nm.includes('emerald') || nm.includes('ancient_debris') || nm.includes('gold')) {
            code = 3
          } else if (nm.includes('bedrock') || nm.includes('obsidian')) {
            code = 7
          } else if (nm.includes('redstone') || nm.includes('observer') || nm.includes('piston') || nm.includes('repeater') || nm.includes('comparator') || nm.includes('rail')) {
            code = 10
          } else if (nm.includes('dirt') || nm.includes('grass') || nm.includes('sand') || nm.includes('gravel') || nm.includes('wood') || nm.includes('planks') || nm.includes('log') || nm.includes('leaves')) {
            code = 11
          } else {
            const above = this.worldTracker.getBlock(px + dx, py + 1, pz + dz)
            code = (!above || !above.loaded || above.isAir) ? 12 : 2
          }
        }
        grid.push(code)
      }
    }

    const whitelistSet = new Set((this.safety?.whitelist || []).map(w => String(w).toLowerCase()))
    const nearby = this.getNearbyPlayers()
    const players = nearby.map(np => ({
      name: np.name,
      dx: np.position ? Number((np.position.x - px).toFixed(1)) : 0,
      dz: np.position ? Number((np.position.z - pz).toFixed(1)) : 0,
      trusted: whitelistSet.has(String(np.name || '').toLowerCase())
    }))

    const pathPoints = (this._walkPath || []).map(wp => ({
      dx: wp.x - px,
      dz: wp.z - pz
    }))

    return {
      centerX: px,
      centerY: py,
      centerZ: pz,
      halfSize: hs,
      size,
      renderDistance: this.renderDistance,
      yaw: this.yaw,
      grid,
      players,
      path: pathPoints
    }
  }

  /**
   * Snapshot 3D Voxel untuk Worldview Isometrik/Top-Down gaya Factorio (radius hingga 160 / 321x321, tinggi 128 blok).
   */
  getWorld3D (radius = 64, yBelow = 48, yAbove = 80, cutY = null) {
    this._pruneOutOfRangePlayers()
    const r = Math.max(8, Math.min(160, Math.round(Number(radius) || 64)))
    const yb = Math.max(4, Math.min(128, Math.round(Number(yBelow) || 48)))
    const ya = Math.max(8, Math.min(128, Math.round(Number(yAbove) || 80)))
    const pos = this.position || { x: 0, y: 65.62, z: 0 }
    const ox = Math.floor(pos.x)
    const rawFeet = pos.y - EYE_HEIGHT
    const oy = Math.floor(rawFeet + 0.15)
    const oz = Math.floor(pos.z)

    // Minta subchunk secara periodik agar volume 3D ter-render penuh di mode Bedrock subchunk_request
    if (this.worldTracker?.usesSubChunkRequests && this.status === 'spawned') {
      const now = Date.now()
      const sig = `3d:${r}:${oy >> 4}:${ox >> 4}:${oz >> 4}`
      if (!this._lastSlice3dReqAt || (now - this._lastSlice3dReqAt) > 3500 || this._lastSlice3dReqSig !== sig) {
        this._lastSlice3dReqAt = now
        this._lastSlice3dReqSig = sig
        const reqR = Math.min(r, 160)
        this.worldTracker.requestAreaSubChunks(ox - reqR, oy - yb, oz - reqR, ox + reqR, oy + ya, oz + reqR)
      }
    }

    // Di Nether, jika cutY tidak disetel manual, potong langit-langit netherrack di atas oy + 12 agar tidak menutupi peta!
    const dim = this.worldTracker?.dimension ?? 0
    const effectiveCutY = (cutY !== null && cutY !== undefined && Number.isFinite(Number(cutY)))
      ? Math.floor(Number(cutY))
      : (dim === 1 ? oy + 12 : null)

    const vol = this.worldTracker
      ? this.worldTracker.getBlockVolume3D(ox, oy, oz, r, yb, ya, effectiveCutY)
      : { originX: ox, originY: oy, originZ: oz, radius: r, minY: oy - yb, maxY: oy + ya, format: 'i16_v2', count: 0, stats: {}, badges: [], voxelsB64: '' }

    const nearby = this.getNearbyPlayers()
    const players = nearby.map(np => {
      const skin = this.getPlayerSkin(np.name, np.uuid)
      return {
        name: np.name,
        uuid: np.uuid || '',
        dx: np.position ? Number((np.position.x - ox).toFixed(2)) : 0,
        dy: np.position ? Number(((np.position.y - EYE_HEIGHT) - oy).toFixed(2)) : 0,
        dz: np.position ? Number((np.position.z - oz).toFixed(2)) : 0,
        yaw: Number((np.yaw || 0).toFixed(1)),
        trusted: this.isFriend(np.name),
        skinHash: skin ? skin.hash : ''
      }
    })

    const selfName = this.client?.profile?.name || this.config?.username || ''
    const selfUuid = this.client?.profile?.uuid || null
    const selfSkin = this.getPlayerSkin(selfName, selfUuid) || this.getPlayerSkin(this.config?.username, selfUuid)

    const pathPoints = (this._walkPath || []).map(wp => ({
      dx: Number((wp.x - ox).toFixed(2)),
      dy: Number(((wp.y != null ? wp.y : oy) - oy).toFixed(2)),
      dz: Number((wp.z - oz).toFixed(2))
    }))

    return {
      ...vol,
      dimension: dim,
      renderDistance: this.renderDistance,
      botX: Number((pos.x - ox).toFixed(3)),
      botY: Number((rawFeet - oy).toFixed(3)),
      botZ: Number((pos.z - oz).toFixed(3)),
      yaw: Number((this.yaw || 0).toFixed(1)),
      pitch: Number((this.pitch || 0).toFixed(1)),
      botSkinHash: selfSkin ? selfSkin.hash : '',
      players,
      path: pathPoints
    }
  }

  /**
   * Simpan skin player (64x64 atau 64x32 RGBA, otomatis downsample 128x128 -> 64x64) secara real-time.
   */
  _storePlayerSkin (username, uuid, skinObj) {
    try {
      const isPersona = !!(skinObj?.persona || skinObj?.PersonaSkin ||
        (typeof skinObj?.skin_id === 'string' && skinObj.skin_id.startsWith('persona')) ||
        (typeof skinObj?.SkinId === 'string' && skinObj.SkinId.startsWith('persona')))
      let sd = skinObj
      if (sd && sd.skin_data) sd = sd.skin_data
      if (sd && sd.skin_data) sd = sd.skin_data
      if (!sd) return
      let w = Number(sd.width || sd.SkinImageWidth || 0)
      let h = Number(sd.height || sd.SkinImageHeight || 0)
      let raw = sd.data || sd.SkinData
      if (!raw || w <= 0 || h <= 0) return
      if (typeof raw === 'string') raw = Buffer.from(raw, 'base64')
      else if (raw instanceof Uint8Array && !Buffer.isBuffer(raw)) raw = Buffer.from(raw)
      if (!Buffer.isBuffer(raw) || raw.length < w * h * 4) return

      const lname = String(username || '').trim().toLowerCase()
      const luuid = String(uuid || '').trim().toLowerCase()
      if (lname && luuid) this._uuidToName.set(luuid, lname)
      const mappedName = luuid ? (this._uuidToName.get(luuid) || lname) : lname

      // Skin Persona / custom geometry (biasanya 256x256, kepala bukan di UV 64x64 standar!)
      // Jangan di-squash paksa jadi muka rusak — gunakan Classic Steve 64x64 sampai server kirim skin standar 64x64!
      const saveEntry = (entry) => {
        if (lname) this._playerSkins.set(lname, entry)
        if (luuid) {
          this._playerSkins.set(luuid, entry)
          if (mappedName) this._playerSkins.set(mappedName, entry)
        }
        if (this._playerSkins.size > 400) {
          const firstKey = this._playerSkins.keys().next().value
          if (firstKey) this._playerSkins.delete(firstKey)
        }
      }

      if (isPersona || w > 128 || h > 128) {
        const existing = (mappedName && this._playerSkins.get(mappedName)) || (luuid && this._playerSkins.get(luuid))
        if (existing && !existing.isFallback) return
        saveEntry(getClassicSteveSkinEntry())
        return
      }

      // Downsample skin HD (128x128 -> 64x64) dengan nearest-neighbor agar tajam & ringan
      if (w === 128 && h === 128) {
        const dst = Buffer.allocUnsafe(64 * 64 * 4)
        for (let y = 0; y < 64; y++) {
          for (let x = 0; x < 64; x++) {
            const sOff = ((y * 2) * 128 + (x * 2)) * 4
            const dOff = (y * 64 + x) * 4
            dst[dOff] = raw[sOff]
            dst[dOff + 1] = raw[sOff + 1]
            dst[dOff + 2] = raw[sOff + 2]
            dst[dOff + 3] = raw[sOff + 3]
          }
        }
        w = 64
        h = 64
        raw = dst
      } else if (w !== 64 || (h !== 64 && h !== 32)) {
        const dst = Buffer.allocUnsafe(64 * 64 * 4)
        for (let y = 0; y < 64; y++) {
          const sy = Math.min(h - 1, Math.floor((y * h) / 64))
          for (let x = 0; x < 64; x++) {
            const sx = Math.min(w - 1, Math.floor((x * w) / 64))
            const sOff = (sy * w + sx) * 4
            const dOff = (y * 64 + x) * 4
            dst[dOff] = raw[sOff]
            dst[dOff + 1] = raw[sOff + 1]
            dst[dOff + 2] = raw[sOff + 2]
            dst[dOff + 3] = raw[sOff + 3]
          }
        }
        w = 64
        h = 64
        raw = dst
      }

      // Verifikasi apakah area wajah standar (8..15, 8..15) benar-benar terisi (bukan custom UV kosong/rusak)
      let faceOpaque = 0
      for (let y = 8; y < 16; y++) {
        for (let x = 8; x < 16; x++) {
          if (raw[(y * w + x) * 4 + 3] >= 180) faceOpaque++
        }
      }
      if (faceOpaque < 40) {
        const existing = (mappedName && this._playerSkins.get(mappedName)) || (luuid && this._playerSkins.get(luuid))
        if (existing && !existing.isFallback) return
        saveEntry(getClassicSteveSkinEntry())
        return
      }

      // Hash cepat FNV-1a 32-bit untuk deteksi update skin secara real-time
      let hashNum = 0x811c9dc5
      for (let i = 0; i < raw.length; i += 4) {
        hashNum ^= raw[i] ^ (raw[i + 1] << 8) ^ (raw[i + 2] << 16)
        hashNum = Math.imul(hashNum, 0x01000193)
      }
      const entry = {
        width: w,
        height: h,
        rgbaB64: raw.subarray(0, w * h * 4).toString('base64'),
        hash: (hashNum >>> 0).toString(16),
        isFallback: false
      }
      saveEntry(entry)
    } catch (_) {}
  }

  getPlayerSkin (username, uuid = null) {
    const lname = String(username || '').trim().toLowerCase()
    const luuid = String(uuid || '').trim().toLowerCase()
    if (lname && this._playerSkins.has(lname)) return this._playerSkins.get(lname)
    if (luuid && this._playerSkins.has(luuid)) return this._playerSkins.get(luuid)
    // Fallback skin bot sendiri dari profile / clientData login
    const cfgName = String(this.config?.username || '').trim().toLowerCase()
    const profName = String(this.client?.profile?.name || '').trim().toLowerCase()
    const profUuid = String(this.client?.profile?.uuid || '').trim().toLowerCase()
    const isSelf = (lname && (lname === cfgName || lname === profName)) || (luuid && profUuid && luuid === profUuid)
    if (isSelf) {
      if (profName && this._playerSkins.has(profName)) return this._playerSkins.get(profName)
      if (profUuid && this._playerSkins.has(profUuid)) return this._playerSkins.get(profUuid)
      if (cfgName && this._playerSkins.has(cfgName)) return this._playerSkins.get(cfgName)
      let cd = this.client?.clientData || this.client?.options?.skinData
      if ((!cd || !cd.SkinData) && typeof this.client?.clientUserChain === 'string') {
        try {
          const parts = this.client.clientUserChain.split('.')
          if (parts.length >= 2) {
            cd = JSON.parse(Buffer.from(parts[1], 'base64url').toString('utf8'))
          }
        } catch (_) {}
      }
      if (cd && cd.SkinData && cd.SkinImageWidth && cd.SkinImageHeight) {
        this._storePlayerSkin(profName || cfgName || lname, profUuid || luuid, cd)
        const key = profName || cfgName || lname
        if (key && this._playerSkins.has(key)) return this._playerSkins.get(key)
      }
    }
    return null
  }

  setAutoReconnect (enabled) {
    this.autoReconnect = !!enabled
    if (!this.autoReconnect && this._reconnectTimer) {
      clearTimeout(this._reconnectTimer)
      this._reconnectTimer = null
    }
    this.saveToProfile()
    return this.autoReconnect
  }

  connect () {
    this._connectGen = (this._connectGen || 0) + 1
    const myGen = this._connectGen
    this._disconnected = false
    this._manualDisconnect = false
    this._hasEmittedDc = false
    this.kickReason = null
    this.error = null
    this._rakCloseReason = null
    this.entities.clear()
    this._playerEntities.clear()
    this._entitiesByUniqueId.clear()
    this.status = 'connecting'
    if (this._reconnectTimer) {
      clearTimeout(this._reconnectTimer)
      this._reconnectTimer = null
    }
    if (this._loginTimer) {
      clearTimeout(this._loginTimer)
      this._loginTimer = null
    }
    // Pastikan client, signaling HTTP, & relay lama benar-benar ditutup sebelum membuat koneksi baru (cegah double login!)
    if (this._nethernetHttp) {
      try { this._nethernetHttp.abort() } catch (_) {}
      this._nethernetHttp = null
    }
    if (this.client) {
      try { this.client.close() } catch (_) {}
      this.client = null
    }
    if (this._socksRelay) {
      try { this._socksRelay.close() } catch (_) {}
      this._socksRelay = null
    }

    const startWithIp = async (chosenIp) => {
      if (this._disconnected || myGen !== this._connectGen) return
      const portNum = Number(this.config.port) || 19132
      let transportInfo = null
      try {
        transportInfo = await detectServerTransport({
          host: this.config.host,
          ip: chosenIp,
          port: portNum,
          explicitTransport: this.config.transport
        })
      } catch (err) {
        console.warn(`[TransportDetect] bot=${this.config.username} fallback ke raknet:`, err?.message || err)
        transportInfo = { transport: 'raknet', reason: 'detect_error' }
      }
      if (this._disconnected || myGen !== this._connectGen) return

      const transportMode = transportInfo?.transport || 'raknet'
      let relay = null
      if (transportMode === 'nethernet') {
        if (this.proxyId) {
          this.status = 'error'
          this.error = 'Server memakai NetherNet HTTP/WebRTC yang belum mendukung proxy SOCKS5 UDP. Set proxy ke Direct jika ingin join.'
          this.pushChat({ system: true, message: this.error })
          this._handleDisconnect(this.error)
          return
        }
        this._connectWithHost(chosenIp, myGen, null, transportInfo)
        return
      }

      if (this.proxyId) {
        const proxy = proxyPool.get(this.proxyId)
        if (!proxy) {
          this.status = 'error'
          this.error = 'Proxy SOCKS5 tidak ditemukan di pool'
          this._handleDisconnect(this.error)
          return
        }
        try {
          this.pushChat({ system: true, message: `SOCKS5: menghubungkan via ${proxy.host}:${proxy.port}...` })
          relay = new Socks5UdpRelay(proxy, chosenIp, portNum)
          await relay.start()
          if (this._disconnected || myGen !== this._connectGen) {
            relay.close()
            return
          }
          relay.on('error', (err) => {
            if (myGen === this._connectGen && !this._disconnected) {
              this.status = 'error'
              this.error = 'SOCKS5 tunnel putus: ' + (err?.message || err)
              this._handleDisconnect(this.error)
            }
          })
          this._socksRelay = relay
          this._recordPacket('SYS', 'socks5', `UDP relay local 127.0.0.1:${relay.localPort} -> ${proxy.host}:${proxy.port}`)
        } catch (err) {
          if (relay) relay.close()
          if (myGen !== this._connectGen || this._disconnected) return
          this.status = 'error'
          this.error = 'SOCKS5 gagal: ' + (err?.message || err)
          this.pushChat({ system: true, message: this.error })
          this._handleDisconnect(this.error)
          return
        }
      }
      this._connectWithHost(chosenIp, myGen, relay, transportInfo)
    }

    if (net.isIP(this.config.host)) {
      startWithIp(this.config.host)
      return
    }
    dns.lookup(this.config.host, { family: 4, all: true }, (err, addrs) => {
      if (this._disconnected || myGen !== this._connectGen) return
      if (err || !Array.isArray(addrs) || addrs.length === 0) {
        const msg = `Host "${this.config.host}" tidak ditemukan (DNS ${err?.code || 'ENOTFOUND'})`
        this.status = 'error'
        this.error = msg
        this.pushChat({ system: true, message: msg })
        this._handleDisconnect(msg)
        return
      }
      const idx = (this._ipTryIdx || 0) % addrs.length
      this._ipTryIdx = idx + 1
      const chosenIp = addrs[idx].address
      startWithIp(chosenIp)
    })
  }

  _connectWithHost (resolvedHost, myGen = this._connectGen, socksRelay = null, transportInfo = null) {
    if (this._disconnected || myGen !== this._connectGen) {
      if (socksRelay) socksRelay.close()
      return
    }
    if (this._nethernetHttp) {
      try { this._nethernetHttp.abort() } catch (_) {}
      this._nethernetHttp = null
    }
    if (this.client) {
      try { this.client.close() } catch (_) {}
      this.client = null
    }
    const targetPort = Number(this.config.port) || 19132
    const transportMode = transportInfo?.transport || 'raknet'
    const isNethernet = transportMode === 'nethernet'
    if (isNethernet && socksRelay) {
      try { socksRelay.close() } catch (_) {}
      socksRelay = null
    }
    const viaSocks = !isNethernet && Boolean(socksRelay && socksRelay.localPort > 0)
    const nnProbe = transportInfo?.nethernetProbe || null
    const nnInfo = nnProbe?.info || null
    const resolvedVersion = isNethernet
      ? (resolveNetherNetVersion(nnInfo, this.config.version) || this.config.version || undefined)
      : (this.config.version || undefined)

    const opts = {
      host: isNethernet ? (this.config.host || resolvedHost) : (viaSocks ? '127.0.0.1' : resolvedHost),
      port: viaSocks ? socksRelay.localPort : targetPort,
      username: this.config.username || 'ISANC_Player',
      offline: !!this.config.offline,
      version: resolvedVersion,
      profilesFolder: resolveAuthFolder(this.config.username),
      // Gunakan raknet-native (C++ RakNet native) untuk server RakNet agar throughput tinggi
      // & anti-lag di area farm padat (DonutSMP/CubeCraft/Hive), sedangkan server NetherNet HTTP
      // (/v1/join seperti Minesive) memakai transport 'nethernet'.
      ...(isNethernet
        ? {
            transport: 'nethernet',
            nethernet: {
              networkId: deriveNetherNetNetworkId(nnInfo),
              signalling: 'http'
            }
          }
        : {
            raknetBackend: 'raknet-native'
          }),
      connectTimeout: isNethernet ? 20000 : 15000,
      // Lewati ping awal (dipakai bedrock-protocol buat auto-deteksi versi server).
      // Ping ini SELALU pakai backend raknet-native secara hardcoded di
      // bedrock-protocol (lihat src/createClient.js), terlepas dari raknetBackend
      // yang kita pilih, dan pernah ketemu bug "cb is not a function" pas
      // unconnectedPong nyampe telat. Kalau kamu isi field "Versi" di form,
      // itu yang dipakai langsung tanpa perlu ping buat auto-detect.
      skipPing: true,
      onMsaCode: (data) => {
        // data: { user_code, verification_uri, message, expires_in, interval }
        this.status = 'awaiting_auth'
        this.msaCode = {
          user_code: data.user_code,
          verification_uri: data.verification_uri || 'https://microsoft.com/link',
          message: data.message || null,
          expires_in: data.expires_in || null
        }
        botEvents.emit('msa_code', { bot: this, msaCode: this.msaCode })
      }
    }

    try {
      this.client = bedrock.createClient(opts)
      // bedrock.createClient dengan skipPing:true memanggil client.init() secara sinkron (RakNet sudah
      // di-bind ke resolvedHost / loopback SOCKS5). Kembalikan host/port ke domain asli sebelum Login JWT.
      if (this.client?.options) {
        this.client.options.host = this.config.host || resolvedHost
        this.client.options.port = targetPort
      }
      if (isNethernet) {
        const baseUrl = nnProbe?.baseUrl || `http://${resolvedHost}:${targetPort}`
        this._nethernetHttp = attachNethernetHttpSignaling(this.client, {
          baseUrl,
          iceGatherTimeoutMs: 3000,
          postTimeoutMs: 10000,
          onDebug: (msg) => console.log(`[NetherNetHTTP] bot=${this.config.username} ${msg}`)
        })
        this.client.once('close', () => {
          if (this._nethernetHttp) {
            this._nethernetHttp.abort()
            this._nethernetHttp = null
          }
        })
        const serverTitle = nnInfo?.name ? String(nnInfo.name).replace(/§./g, '').trim() : ''
        this.pushChat({
          system: true,
          message: `Transport: NetherNet HTTP (${serverTitle || baseUrl})`
        })
        this._recordPacket('SYS', 'nethernet', `HTTP /v1/join -> ${baseUrl} (ver=${opts.version || 'auto'})`)
      }
    } catch (err) {
      this.status = 'error'
      this.error = err.message
      if (this._nethernetHttp) {
        try { this._nethernetHttp.abort() } catch (_) {}
        this._nethernetHttp = null
      }
      if (socksRelay) socksRelay.close()
      return
    }

    const client = this.client
    const rdTarget = Number(profileStore.getAppConfig()?.renderDistanceTarget) || 96
    // Mulai dengan radius kecil (8) sebelum spawn agar lobby/server tidak kebanjiran ratusan chunk
    // saat login; setelah event 'spawn' baru kita minta render distance penuh (rdTarget = 96).
    client.viewDistance = Math.min(8, rdTarget)
    this.renderDistance = null
    client.on('chunk_radius_update', (packet) => {
      try {
        const radius = Number(packet?.chunk_radius)
        if (Number.isFinite(radius) && radius > 0) {
          const prev = this.renderDistance
          this.renderDistance = radius
          this._recordPacket('IN', 'chunk_radius_update', `radius=${radius}`)
          if (prev !== radius) {
            console.log(`[RenderDistance] bot=${this.config.username} chunk_radius=${radius} (disesuaikan server)`)
            this.pushChat({ system: true, message: `Render distance disesuaikan server: ${radius} chunk.` })
          }
        }
      } catch (_) {}
    })
    this.worldTracker.attach(client, this.config.version)
    this.schematicBuilder.attachWorldListener()

    const attachSafeDeserializer = () => {
      try {
        const des = client.deserializer
        if (!des || des._isancSafeWrapped) return
        des._isancSafeWrapped = true
        const origParse = des.parsePacketBuffer.bind(des)
        let mappings = des.proto?.types?.mcpe_packet?.[1]?.[0]?.type?.[1]?.mappings
        if (!mappings || Object.keys(mappings).length === 0) {
          try {
            const mcVer = client.options?.version || this.config.version
            if (mcVer) {
              const md = require('minecraft-data')('bedrock_' + mcVer)
              mappings = md?.protocol?.types?.mcpe_packet?.[1]?.[0]?.type?.[1]?.mappings || {}
            }
          } catch (_) {
            mappings = {}
          }
        }
        const alwaysSkipIds = new Set()
        const sellModeAllowedIds = new Set()
        let levelEventId = -1
        let blockEntityDataId = -1
        let moveEntityDeltaId = -1
        let moveEntityId = -1
        let updateBlockId = -1
        let updateSubchunkBlocksId = -1
        let addItemEntityId = -1
        const alwaysSkipNames = new Set([
          'level_sound_event', 'level_sound_event_v2', 'level_sound_event_old',
          'play_sound', 'spawn_particle_effect', 'set_entity_data',
          'entity_event', 'animate', 'animate_entity', 'level_event_generic',
          'motion_prediction_hints', 'sync_entity_property', 'spawn_experience_orb'
        ])
        // Whitelist ketat saat mode Auto-Sell aktif: hanya terima paket inventory, sell/container,
        // chat/pay, survival/movement sync, safety player alert, dan keepalive koneksi.
        const sellModeAllowedNames = new Set([
          'network_settings', 'server_to_client_handshake', 'play_status',
          'resource_packs_info', 'resource_pack_stack', 'start_game', 'item_registry',
          'disconnect', 'transfer', 'change_dimension', 'respawn',
          'network_stack_latency', 'chunk_radius_update',
          'container_open', 'container_close', 'inventory_content', 'inventory_slot',
          'item_stack_response', 'player_hotbar', 'text', 'command_output',
          'open_sign', 'modal_form_request', 'clientbound_close_form',
          'move_player', 'correct_player_move_prediction', 'set_entity_motion',
          'update_attributes', 'set_health', 'completed_using_item', 'update_abilities',
          'add_player', 'player_list', 'player_skin'
        ])
        for (const [idStr, nm] of Object.entries(mappings || {})) {
          const id = Number(idStr)
          if (!Number.isFinite(id)) continue
          if (alwaysSkipNames.has(nm)) alwaysSkipIds.add(id)
          if (sellModeAllowedNames.has(nm)) sellModeAllowedIds.add(id)
          if (nm === 'level_event') levelEventId = id
          else if (nm === 'block_entity_data') blockEntityDataId = id
          else if (nm === 'move_entity_delta') moveEntityDeltaId = id
          else if (nm === 'move_entity') moveEntityId = id
          else if (nm === 'update_block') updateBlockId = id
          else if (nm === 'update_subchunk_blocks') updateSubchunkBlocksId = id
          else if (nm === 'add_item_entity') addItemEntityId = id
        }

        const hasMappings = sellModeAllowedIds.size > 0
        let blockBudgetSec = 0
        let blockBudgetCount = 0
        let itemBudgetSec = 0
        let itemBudgetCount = 0

        const readVarInt64Str = (buf, offset) => {
          let val = 0n
          let shift = 0n
          const limit = Math.min(buf.length, offset + 10)
          for (let i = offset; i < limit; i++) {
            const b = buf[i]
            val |= BigInt(b & 0x7f) << shift
            if ((b & 0x80) === 0) return val.toString()
            shift += 7n
          }
          return null
        }

        const shouldSkipRawPacket = (buf) => {
          if (!hasMappings || !Buffer.isBuffer(buf) || buf.length === 0) return false
          let hdrVal = 0
          let shift = 0
          let hdrEnd = 0
          const hdrLimit = Math.min(5, buf.length)
          for (let i = 0; i < hdrLimit; i++) {
            const b = buf[i]
            hdrVal |= (b & 0x7f) << shift
            if ((b & 0x80) === 0) {
              hdrEnd = i + 1
              break
            }
            shift += 7
          }
          if (hdrEnd <= 0) return false
          const pid = hdrVal & 0x3ff

          // Mode whitelist ultra-ringan saat Auto-Sell aktif: buang semua paket world/chunk/block/mob/item/sound
          const strictSellOnly = Boolean(
            this.autoSell &&
            this.status === 'spawned' &&
            !this.schematicBuilder?._building &&
            !this.quarryMiner?._mining &&
            !this.autoLava?._running &&
            !this.autoWalk &&
            !this._breakWaiter &&
            !this._pendingPlaceWaiter &&
            !this._pendingBlockAction &&
            !this.automation?.mobGrinder?.enabled
          )
          if (strictSellOnly) {
            if (pid === blockEntityDataId && (buf.includes('Sign') || buf.includes('sign'))) {
              return false
            }
            return !sellModeAllowedIds.has(pid)
          }

          if (alwaysSkipIds.has(pid)) return true
          if (pid === levelEventId && !this._breakWaiter) return true
          if (
            pid === blockEntityDataId &&
            !buf.includes('Chest') && !buf.includes('Shulker') && !buf.includes('Barrel') && !buf.includes('Sign') &&
            !buf.includes('chest') && !buf.includes('shulker') && !buf.includes('barrel') && !buf.includes('sign')
          ) {
            return true
          }
          if ((pid === moveEntityDeltaId || pid === moveEntityId) && !this.automation?.mobGrinder?.enabled) {
            const ridStr = readVarInt64Str(buf, hdrEnd)
            if (ridStr && !this._playerEntities.has(ridStr)) return true
          }
          if (pid === updateBlockId || pid === updateSubchunkBlocksId) {
            const needsWorldBlocks = Boolean(
              this._breakWaiter || this._pendingPlaceWaiter || this._pendingBlockAction ||
              this.schematicBuilder?._building || this.quarryMiner?._mining || this.autoLava?._running || this.autoWalk ||
              (this._lastSliceReqAt && (Date.now() - this._lastSliceReqAt) < 12000)
            )
            if (!needsWorldBlocks) {
              const sec = (Date.now() / 1000) | 0
              if (sec !== blockBudgetSec) {
                blockBudgetSec = sec
                blockBudgetCount = 0
              }
              if (++blockBudgetCount > 120) return true
            }
          }
          if (pid === addItemEntityId) {
            const needsItems = Boolean(this.quarryMiner?._mining || this.schematicBuilder?._building || this.autoWalk)
            if (!needsItems) {
              const sec = (Date.now() / 1000) | 0
              if (sec !== itemBudgetSec) {
                itemBudgetSec = sec
                itemBudgetCount = 0
              }
              if (++itemBudgetCount > 40) return true
            }
          }
          return false
        }

        if (typeof client.readPacket === 'function' && !client._isancFastReadWrapped) {
          client._isancFastReadWrapped = true
          const origReadPacket = client.readPacket.bind(client)
          client.readPacket = (packet) => {
            this._lastInboundPacketAt = Date.now()
            if (shouldSkipRawPacket(packet)) return
            try {
              return origReadPacket(packet)
            } catch (err) {
              console.error(`[ISANC ReadPacketErr] bot=${this.config.username}:`, err?.stack || err?.message || err)
            }
          }
        }

        des.parsePacketBuffer = (buf) => {
          this._lastInboundPacketAt = Date.now()
          try {
            return origParse(buf)
          } catch (e) {
            // Jangan biarkan gagal decode 1 paket non-fatal (mis. packet_block_entity_data piston/redstone
            // "Invalid tag: 105 > 20" di GeyserMC 26.65) memicu event 'error' & memutus koneksi bot!
            const now = Date.now()
            if (!this._lastDeserializeWarnAt || now - this._lastDeserializeWarnAt > 5000) {
              this._lastDeserializeWarnAt = now
              const headHex = Buffer.isBuffer(buf) ? buf.subarray(0, 32).toString('hex') : ''
              console.warn(`[ISANC PacketSkip] bot=${this.config.username} err=${e.message} head=${headHex}`)
            }
            return {
              data: { name: '_ignored_malformed_packet', params: {} },
              metadata: { size: buf?.length || 0 },
              fullBuffer: buf
            }
          }
        }
      } catch (_) {}
    }
    attachSafeDeserializer()
    client.once('connect_allowed', attachSafeDeserializer)

    const attachRakLog = () => {
      try {
        if (client.connection && !client.connection._isancSafeCloseWrapped) {
          client.connection._isancSafeCloseWrapped = true
          const origConnClose = client.connection.close?.bind(client.connection)
          if (origConnClose) {
            client.connection.close = (reason) => {
              try {
                if (client.connection.raknet || client.connection.worker || client.connection.nethernet) {
                  return origConnClose(reason)
                }
              } catch (_) {}
            }
          }
        }
        if (client.connection?.raknet && !client.connection.raknet._isancDiagAttached) {
          client.connection.raknet._isancDiagAttached = true
          client.connection.raknet.on('disconnect', (info) => {
            const detail = info && typeof info === 'object' ? (info.reason || JSON.stringify(info)) : (info ? String(info) : '')
            if (detail) this._rakCloseReason = `RakNet: ${detail}`
            console.log(`[DEBUG raknet disconnect] bot=${this.config.username} host=${resolvedHost} info=`, info)
          })
        }
        if (client.connection?.nethernet && !client.connection.nethernet._isancDiagAttached) {
          client.connection.nethernet._isancDiagAttached = true
          client.connection.nethernet.on('closeConnection', (_, reason) => {
            if (reason) this._rakCloseReason = `NetherNet: ${String(reason)}`
          })
        }
      } catch (_) {}
    }
    attachRakLog()
    client.once('connect_allowed', attachRakLog)

    const startLoginWatchdog = (timeoutMs = 20000) => {
      if (this._loginTimer) clearTimeout(this._loginTimer)
      this._loginTimer = setTimeout(() => {
        this._loginTimer = null
        if (myGen !== this._connectGen || this._disconnected || this.status === 'spawned' || this.status === 'awaiting_auth') return
        const protoStatus = client ? client.status : 'none'
        console.warn(`[ISANC] Login/handshake timeout (${this.status}, protoStatus=${protoStatus}) untuk ${this.config.username} @ ${resolvedHost}`)
        this.status = 'error'
        this.error = `Handshake timed out (${this.status})`
        this._handleDisconnect(this.error)
      }, timeoutMs)
    }

    client.on('session', () => {
      if (myGen !== this._connectGen) return
      this.msaCode = null
      this.status = 'authenticated'
      startLoginWatchdog(20000)
    })

    client.on('join', () => {
      if (myGen !== this._connectGen) return
      this.status = 'joined'
      startLoginWatchdog(45000)
      this.pushChat({ system: true, message: 'Berhasil login, menunggu spawn...' })
    })

    client.on('spawn', () => {
      if (myGen !== this._connectGen) return
      if (this._loginTimer) {
        clearTimeout(this._loginTimer)
        this._loginTimer = null
      }
      const wasRecon = this._wasDisconnected
      this.status = 'spawned'
      this.kickReason = null
      this.error = null
      this._hasEmittedDc = false
      this._wasDisconnected = false
      this._spawnedAt = Date.now()
      this._selling = false
      this._sellLoopActive = false
      this._sellSessionOpen = false
      this._checkingBal = false
      this._checkingBalSince = 0
      this._waitingBalForPay = null
      this._waitingPayResult = null
      this._groundCheckReady = false // tunda cek jatuh sampai bot bergerak / block di bawah berubah, agar tidak jatuh nembus tanah saat spawn!
      this._pendingHandledTeleport = false
      this.pushChat({ system: true, message: 'Bot sudah spawn di dunia. (Warm-up ~' + Math.round(SPAWN_GRACE_MS / 1000) + 'detik sebelum aksi aktif kayak lompat/pukul/taruh diizinkan.)' })
      // Minta render distance maksimal (96) dengan max_radius eksplisit agar otomatis ikut render distance server
      try {
        client.queue('request_chunk_radius', { chunk_radius: rdTarget, max_radius: rdTarget })
      } catch (_) {}
      this._startMoveLoop()
      this._lastInboundPacketAt = Date.now()
      this._hotbarSyncedWithServer = false
      this._moveWatchPos = this.position ? { ...this.position } : null
      this._moveStuckSince = 0
      this._lastMoveIntentAt = 0
      this._setbackHistory = []
      this._startHealthWatchdog()
      if (this.afk) this._startAfk()
      this._startAutomationLoops()
      this._recordPacket('IN', 'spawn', `pos=(${Math.floor(this.position?.x || 0)},${Math.floor(this.position?.y || 0)},${Math.floor(this.position?.z || 0)})`)
      if (this._resumeAutoLavaAfterReconnect) {
        this._resumeAutoLavaAfterReconnect = false
        setTimeout(() => {
          if (this.status === 'spawned' && this.autoLava && !this.autoLava._running && !this._manualDisconnect) {
            this.pushChat({ system: true, message: '[AutoLava] Reconnect berhasil! Melanjutkan siklus AutoLava otomatis...' })
            this.autoLava.start()
          }
        }, 4000)
      }
      if (this.autoSell) {
        if (!this._lastAutoPayCycleAt) this._lastAutoPayCycleAt = Date.now()
        setTimeout(() => {
          if (this.autoSell && this.status === 'spawned' && !this._sellLoopActive) {
            this._startAutoSellLoop()
          }
        }, 3500)
      } else if (this.autoPay && this.autoPayTarget) {
        this._ensureAutoPayTimer()
      }
      // Minta subchunk sesuai render distance di sekitar bot agar worldTracker & minimap penuh
      setTimeout(() => {
        if (this.status === 'spawned' && this.position) {
          const px = Math.floor(this.position.x)
          const py = Math.floor(this.position.y)
          const pz = Math.floor(this.position.z)
          const r = Math.min(160, Math.max(64, (this.renderDistance || 12) * 8))
          this.worldTracker.requestAreaSubChunks(px - r, py - 24, pz - r, px + r, py + 24, pz + r)
          if (this.schematicBuilder?.transformed) {
            this.schematicBuilder._requestSchematicChunks(false)
            setTimeout(() => this.schematicBuilder?._recountBuiltBlocks(), 1500)
          }
        }
      }, 1500)
      if (wasRecon) {
        botEvents.emit('reconnect_success', { bot: this })
      } else {
        botEvents.emit('spawn', { bot: this })
      }
    })

    client.on('start_game', (packet) => {
      try {
        this.runtimeId = packet.runtime_entity_id
        if (packet.player_position) this.position = { ...packet.player_position }
        if (packet.rotation) {
          this.pitch = packet.rotation.x || 0
          this.yaw = packet.rotation.y || 0
        }
        this._lastSentPos = { ...this.position }

        // PENTING (fix gerak/lompat/sneak tidak berpengaruh):
        // `tick` di player_auth_input HARUS nyambung dengan tick dunia yang
        // sedang berjalan di server, bukan mulai dari 0. Server (apalagi yang
        // pakai anti-cheat/validasi rewind kayak server kamu) memvalidasi
        // packet pergerakan terhadap tick dunia saat ini; kalau tick yang kita
        // kirim jauh melenceng (misal kita mulai dari 0 sementara server sudah
        // jalan jutaan tick), packet pergerakan/lompat/sneak akan "didiemin"/
        // ditolak diam-diam oleh server meski packet-nya sendiri terkirim
        // sukses tanpa error. `block_action` (taruh/pecah block, walau
        // dikirim lewat packet yang sama) biasanya tidak divalidasi seketat
        // itu, makanya itu tetap jalan sementara gerak/lompat/sneak mati.
        // `current_tick` (li64) di start_game adalah tick dunia saat ini,
        // dipakai sebagai titik awal counter kita.
        if (packet.current_tick != null) {
          try {
            this._authTick = BigInt(packet.current_tick)
          } catch (_) {
            this._authTick = 0n
          }
        }
      } catch (_) { /* biarkan default kalau field beda versi */ }
    })

    // Ini paket SERVER -> CLIENT (koreksi posisi / teleport dari server, misal
    // habis lompat ke tempat lain atau anti-cheat mengoreksi posisi kita).
    //
    // BUG YANG DIPERBAIKI (penyebab koordinat nggak akurat / nggak realtime,
    // dan gerak/pukul kayak nggak berpengaruh): field `runtime_entity_id` di
    // packet_start_game itu tipe protodef `varint64`, yang di-decode jadi
    // BigInt (lihat node_modules/protodef/src/datatypes/varint.js -
    // readVarLong pakai `0n`/operasi BigInt). Tapi field `runtime_id` di
    // packet_move_player itu tipe `varint` biasa (Number biasa). Kode
    // sebelumnya bandingin `packet.runtime_id === this.runtimeId` - itu sama
    // dengan `Number === BigInt`, dan di JavaScript itu SELALU `false` walau
    // angkanya identik (mis. `5 === 5n` -> false). Akibatnya paket koreksi
    // posisi dari server buat player KITA SENDIRI nggak pernah kebaca -
    // selalu nyasar ke cabang "entity lain" di bawah. Makanya posisi yang
    // ditampilkan nyangkut di titik spawn awal (nggak realtime), dan karena
    // posisi ini juga dipakai buat ngitung target pukul/taruh block, semua
    // itu keitung dari lokasi yang salah lalu ditolak diam-diam sama server.
    // Fix-nya: samakan tipe sebelum dibandingkan pakai BigInt(...).
    client.on('move_player', (packet) => {
      const pktRuntimeId = BigInt(packet.runtime_id)
      const ridKey = String(pktRuntimeId)
      if (this.runtimeId != null && pktRuntimeId === this.runtimeId) {
        const movedCorrection = this.position && packet.position ? dist3(this.position, packet.position) : 0
        this._reportServerCorrection(packet.position, packet.mode)
        this.position = { ...packet.position }
        this._lastSentPos = { ...this.position }
        if (this.worldTracker) {
          this.worldTracker.setBotChunkCenter(Math.floor(this.position.x) >> 4, Math.floor(this.position.z) >> 4)
          if (movedCorrection > 16) {
            this._stableMapBaseY = Math.floor(this.position.y - 1.5)
            this._lastSliceReqSig = null
            const px = Math.floor(this.position.x)
            const py = Math.floor(this.position.y)
            const pz = Math.floor(this.position.z)
            const reqNow = () => {
              if (!this.worldTracker || this.status !== 'spawned') return
              if (this.worldTracker.dimension === 1) {
                // Prioritaskan subY=1 (Y=16..31, permukaan lautan lava Nether) dulu!
                this.worldTracker.requestAreaSubChunks(px - 80, 16, pz - 80, px + 80, 31, pz + 80)
                this.worldTracker.requestAreaSubChunks(px - 64, 16, pz - 64, px + 64, Math.max(py + 16, 64), pz + 64)
              } else {
                this.worldTracker.requestAreaSubChunks(px - 80, py - 24, pz - 80, px + 80, py + 24, pz + 80)
              }
            }
            reqNow()
            // Follow-up setelah level_chunk baru dari server tiba pasca teleport/RTP!
            setTimeout(reqNow, 750)
            setTimeout(reqNow, 1850)
          }
        }
        this.pitch = packet.pitch
        this.yaw = packet.yaw
        this._velX = 0
        this._velZ = 0
        this._velY = 0 // server udah kasih posisi otoritatif, buang prediksi jatuh lokal
        const srvFeet = this.position.y - EYE_HEIGHT
        const srvGround = this._groundCheckReady ? this._hasSolidGroundAt(this.position.x, srvFeet, this.position.z) : null
        if (srvGround && (srvGround.solid === false || srvFeet > srvGround.topY + 0.15)) {
          this._setOnGround(false)
        } else if (typeof packet.on_ground === 'boolean') {
          this._setOnGround(packet.on_ground)
        }
        if (movedCorrection >= 0.6 || packet.mode === 'teleport' || packet.mode === 'reset') {
          this._pendingHandledTeleport = true
          this._settleUntil = Math.max(this._settleUntil || 0, Date.now() + 250)
          this.moveState.left = false
          this.moveState.right = false
        }
        if (movedCorrection >= 0.6 && packet.mode !== 'teleport' && packet.mode !== 'reset') this._recordSetback()
      } else {
        const ent = this.entities.get(ridKey)
        if (ent && packet.position) {
          ent.position = { ...packet.position }
          if (typeof packet.yaw === 'number') ent.yaw = packet.yaw
          else if (typeof packet.head_yaw === 'number') ent.yaw = packet.head_yaw
          ent.updatedAt = Date.now()
        }
      }
    })

    // Beberapa versi mengoreksi posisi lewat correct_player_move_prediction
    client.on('correct_player_move_prediction', (packet) => {
      try {
        const movedCorrection = this.position && packet.position ? dist3(this.position, packet.position) : 0
        if (packet.position) {
          this._reportServerCorrection(packet.position)
          this.position = { ...packet.position }
          this._lastSentPos = { ...this.position }
          if (this.worldTracker) {
            this.worldTracker.setBotChunkCenter(Math.floor(this.position.x) >> 4, Math.floor(this.position.z) >> 4)
          }
        }
        this._velX = 0
        this._velZ = 0
        this._velY = 0
        const srvFeet = this.position.y - EYE_HEIGHT
        const srvGround = this._groundCheckReady ? this._hasSolidGroundAt(this.position.x, srvFeet, this.position.z) : null
        if (srvGround && (srvGround.solid === false || srvFeet > srvGround.topY + 0.15)) {
          this._setOnGround(false)
        } else if (typeof packet.on_ground === 'boolean') {
          this._setOnGround(packet.on_ground)
        }
        if (packet.tick != null) {
          try {
            const srvTick = BigInt(packet.tick)
            if (srvTick > this._authTick) this._authTick = srvTick
          } catch (_) {}
        }
        this._pendingHandledTeleport = true
        this._settleUntil = Math.max(this._settleUntil || 0, Date.now() + 200)
        this.moveState.left = false
        this.moveState.right = false
        if (movedCorrection >= 0.6) this._recordSetback()
      } catch (_) {}
    })

    // Knockback / dorongan dari server saat bot dipukul atau terkena ledakan
    client.on('set_entity_motion', (packet) => {
      try {
        if (this.status !== 'spawned' || !this.runtimeId || packet.runtime_entity_id == null) return
        if (BigInt(packet.runtime_entity_id) !== BigInt(this.runtimeId)) return
        if (Date.now() < (this._settleUntil || 0)) return
        const v = packet.velocity
        if (!v) return
        const vx = Number(v.x) || 0
        const vy = Number(v.y) || 0
        const vz = Number(v.z) || 0
        if (Math.hypot(vx, vz) <= 0.01 && vy <= 0.05) return
        this._velX = vx
        this._velZ = vz
        this._groundCheckReady = true
        if (vy > 0.05) {
          this._velY = vy
          this._setOnGround(false)
        }
      } catch (_) {}
    })

    client.on('add_player', (packet) => {
      const pname = String(packet.username || '').trim()
      const lowerName = pname.toLowerCase()
      const isSelf = (this.runtimeId != null && BigInt(packet.runtime_id) === BigInt(this.runtimeId)) ||
        (lowerName && lowerName === (this.config.username || '').toLowerCase())

      const ridKey = this._ridKey(packet.runtime_id)
      const puuid = packet.uuid ? String(packet.uuid) : null
      // Hapus entri lama player yang sama (anti-duplikat UUID / username / runtimeId)
      for (const [oldK, oldEnt] of this._playerEntities) {
        if (!oldEnt || oldEnt.kind !== 'player') continue
        if (
          oldK === ridKey ||
          (puuid && oldEnt.uuid === puuid) ||
          (lowerName && oldEnt.name && oldEnt.name.toLowerCase() === lowerName)
        ) {
          this._untrackEntity(oldK)
        }
      }

      if (puuid && lowerName) this._uuidToName.set(puuid.toLowerCase(), lowerName)
      this._trackEntity(ridKey, {
        runtimeId: packet.runtime_id != null ? BigInt(packet.runtime_id) : 0n,
        uniqueId: packet.unique_id != null ? String(packet.unique_id) : null,
        uuid: puuid,
        position: packet.position ? { ...packet.position } : null,
        yaw: typeof packet.yaw === 'number' ? packet.yaw : (typeof packet.head_yaw === 'number' ? packet.head_yaw : 0),
        name: pname || 'Unknown',
        kind: 'player',
        updatedAt: Date.now()
      })

      const nearby = this.getNearbyPlayers()
      this.playersOnline = nearby.length

      if (!isSelf && this.status === 'spawned') {
        // Teman (list teman global / whitelist bot / sesama bot sendiri) TIDAK pernah memicu notif!
        if (this.isFriend(pname)) return

        const dist = packet.position && this.position
          ? Math.hypot(packet.position.x - this.position.x, packet.position.y - this.position.y, packet.position.z - this.position.z)
          : null

        const now = Date.now()
        const alertKey = lowerName.replace(/^\.+/, '')
        const lastAlert = this._lastPlayerAlertAt.get(alertKey) || 0
        if (now - lastAlert > 20000) {
          this._lastPlayerAlertAt.set(alertKey, now)
          const safetyTriggered = this._evaluateStrangerSafety(pname, dist)
          const eventData = {
            bot: this,
            player: {
              username: pname,
              distance: dist,
              position: packet.position
            },
            totalRendered: nearby.length,
            allPlayers: nearby
          }
          // Hanya kirim 1 versi notifikasi agar TIDAK dobel antara [RADAR] dan [SAFETY SHIELD]!
          if (!safetyTriggered && (this.safety?.strangerAction || 'alert') !== 'none') {
            const distStr = dist != null ? `${dist.toFixed(1)} blok` : 'jarak tidak diketahui'
            this.pushChat({
              system: true,
              message: `🚨 Stranger terdeteksi: ${pname} (${distStr}). Total di render: ${nearby.length}.`
            })
            botEvents.emit('player_nearby', eventData)
          }
          if ((this.safety?.strangerAction || 'alert') !== 'none') {
            sendPlayerAlert(eventData).catch(() => {})
          }
        }
      }
    })

    client.on('player_list', (packet) => {
      try {
        const rec = packet?.records
        if (!rec) return
        // Bedrock 1.26.60: packet.records adalah array PlayerRecord (tiap item punya .type & .skin_data)
        // Versi lama: packet.records adalah { type: 'add'|'remove', records: [...] }
        const list = Array.isArray(rec) ? rec : (Array.isArray(rec.records) ? rec.records : null)
        if (!list || !list.length) return
        const defaultType = Array.isArray(rec) ? null : rec.type
        const removeUuids = new Set()

        for (const r of list) {
          if (!r) continue
          const rType = r.type || defaultType
          if (rType === 'add') {
            const uname = String(r.username || '').trim()
            const uuid = r.uuid ? String(r.uuid) : ''
            const skinObj = r.skin_data || r.skin
            if (skinObj) this._storePlayerSkin(uname, uuid, skinObj)
          } else if (rType === 'remove') {
            if (r.uuid) removeUuids.add(String(r.uuid))
          }
        }

        if (!removeUuids.size) return
        let removedAny = false
        for (const [k, ent] of this._playerEntities) {
          if (ent?.kind === 'player' && ent.uuid && removeUuids.has(ent.uuid)) {
            this._untrackEntity(k)
            removedAny = true
          }
        }
        if (removedAny) {
          this.playersOnline = this.getNearbyPlayers().length
        }
      } catch (_) {}
    })

    client.on('player_skin', (packet) => {
      try {
        if (!packet?.skin) return
        const uuid = packet.uuid ? String(packet.uuid) : ''
        const uname = this._uuidToName.get(uuid.toLowerCase()) || ''
        this._storePlayerSkin(uname, uuid, packet.skin)
      } catch (_) {}
    })

    client.on('add_entity', (packet) => {
      const ridBig = packet.runtime_id != null ? BigInt(packet.runtime_id) : 0n
      this._trackEntity(String(ridBig), {
        runtimeId: ridBig,
        uniqueId: packet.unique_id != null ? String(packet.unique_id) : null,
        position: packet.position ? { ...packet.position } : null,
        name: packet.identifier || 'mob',
        kind: 'mob',
        updatedAt: Date.now()
      })
    })

    // Item drop di dunia (dirt/cobble dll hasil pecah block) - dipakai auto-collect sebelum kena ClearLag!
    client.on('add_item_entity', (packet) => {
      try {
        const ridBig = packet.runtime_entity_id != null ? BigInt(packet.runtime_entity_id) : 0n
        const nid = packet.item?.network_id
        const rawName = nid ? (this._itemNames.get(nid) || '') : ''
        const cleanName = rawName ? normalizeBedrockItemName(rawName, packet.item?.metadata) : (nid ? `item#${nid}` : 'item')
        this._trackEntity(String(ridBig), {
          runtimeId: ridBig,
          uniqueId: packet.entity_id_self != null ? String(packet.entity_id_self) : null,
          position: packet.position ? { ...packet.position } : null,
          name: cleanName,
          count: packet.item?.count || 1,
          kind: 'item',
          at: Date.now(),
          updatedAt: Date.now()
        })
      } catch (_) {}
    })

    client.on('take_item_entity', (packet) => {
      try {
        const k = this._ridKey(packet.runtime_entity_id)
        if (k) this._untrackEntity(k)
      } catch (_) {}
    })

    client.on('move_entity', (packet) => {
      try {
        const k = this._ridKey(packet.runtime_entity_id)
        const ent = k ? this.entities.get(k) : null
        if (ent && packet.position) {
          ent.position = { ...packet.position }
          ent.updatedAt = Date.now()
        }
      } catch (_) {}
    })

    client.on('move_entity_delta', (packet) => {
      try {
        const k = this._ridKey(packet.runtime_entity_id)
        const ent = k ? this.entities.get(k) : null
        if (ent && ent.position) {
          if (packet.x != null) ent.position.x = packet.x
          if (packet.y != null) ent.position.y = packet.y
          if (packet.z != null) ent.position.z = packet.z
          ent.updatedAt = Date.now()
        }
      } catch (_) {}
    })

    client.on('remove_entity', (packet) => {
      const targetUid = packet.entity_id_self != null ? String(packet.entity_id_self) : null
      const targetRidKey = this._ridKey(packet.entity_id_self)
      let removedName = null
      let removedPlayer = false
      const byRid = targetRidKey ? this._untrackEntity(targetRidKey) : null
      if (byRid?.kind === 'player') {
        removedPlayer = true
        removedName = byRid.name
      }
      if (targetUid) {
        const uidRidKey = this._entitiesByUniqueId.get(targetUid)
        if (uidRidKey) {
          const byUid = this._untrackEntity(uidRidKey)
          if (byUid?.kind === 'player') {
            removedPlayer = true
            removedName = removedName || byUid.name
          }
        }
      }
      if (removedPlayer) {
        const nearby = this.getNearbyPlayers()
        this.playersOnline = nearby.length
      }
      if (removedName && this.status === 'spawned') {
        this.pushChat({
          system: true,
          message: `Player ${removedName} keluar dari render range. Sisa di sekitar: ${this.playersOnline}.`
        })
      }
    })

    // BUG YANG DIPERBAIKI: update_attributes itu bisa dikirim buat ENTITY
    // MANAPUN yang keliatan sama bot (mob/pemain lain di sekitar), bukan cuma
    // buat diri sendiri. Field `runtime_entity_id` (varint64/BigInt) yang
    // nunjukin itu attribute milik siapa - kode sebelumnya nggak ngecek field
    // ini sama sekali, jadi HP yang ditampilkan di web bisa aja HP entity lain
    // yang lewat, bukan HP bot kita. Fix-nya: filter dulu sebelum dipakai.
    client.on('set_health', (packet) => {
      try {
        const wasDead = this.health <= 0
        this.health = packet.health
        if (this.health <= 0) {
          if (!wasDead) {
            this.pushChat({ system: true, message: 'Bot mati (HP 0), mencoba auto-respawn...' })
            botEvents.emit('death', { bot: this, position: { ...this.position } })
            if (this.quarryMiner) this.quarryMiner.stop() // jangan lanjut gali kalau mati
            this._startAutoRespawn()
          }
        } else {
          if (wasDead) {
            this.pushChat({ system: true, message: `Darah pulih (${this.health}/20). Respawn berhasil!` })
            botEvents.emit('respawn_success', { bot: this, position: { ...this.position } })
          }
          if (this._respawnTimer) {
            clearInterval(this._respawnTimer)
            this._respawnTimer = null
          }
        }
      } catch (_) {}
    })

    client.on('update_attributes', (packet) => {
      try {
        const isMe = this.runtimeId != null && (
          packet.runtime_entity_id === this.runtimeId ||
          BigInt(packet.runtime_entity_id) === BigInt(this.runtimeId)
        )
        if (isMe) {
          const attrs = packet.attributes || []
          const health = attrs.find(a => a.name === 'minecraft:health')
          if (health) {
            const wasDead = this.health <= 0
            this.health = health.current
            if (this.health <= 0) {
              if (!wasDead) {
                this.pushChat({ system: true, message: 'Bot mati (HP 0), mencoba auto-respawn...' })
                botEvents.emit('death', { bot: this, position: { ...this.position } })
                this._startAutoRespawn()
              }
            } else {
              if (wasDead) {
                this.pushChat({ system: true, message: `Darah pulih (${this.health}/20). Respawn berhasil!` })
                botEvents.emit('respawn_success', { bot: this, position: { ...this.position } })
              }
              if (this._respawnTimer) {
                clearInterval(this._respawnTimer)
                this._respawnTimer = null
              }
            }
          }
          const hunger = attrs.find(a => a.name === 'minecraft:player.hunger')
          if (hunger) {
            this.food = hunger.current
          }
          const sat = attrs.find(a => a.name === 'minecraft:player.saturation')
          if (sat) {
            this.saturation = sat.current
          }
          if (this.needsAutoEat() && !this._eating && !this._sellLoopActive && !this.container.open && (!this.schematicBuilder || !this.schematicBuilder._building)) {
            setTimeout(() => {
              if (this.status === 'spawned' && this.needsAutoEat() && !this._sellLoopActive && !this.container.open && (!this.schematicBuilder || !this.schematicBuilder._building)) {
                this.eatFoodIfNeeded().catch(() => {})
              }
            }, 250)
          }
        }
      } catch (_) {}
    })

    // Auto-respawn saat server mengirim packet respawn
    client.on('respawn', (packet) => {
      try {
        if (packet.runtime_entity_id != null && BigInt(packet.runtime_entity_id) !== 0n) {
          this.runtimeId = BigInt(packet.runtime_entity_id)
        }
        if (packet.position) this.position = { ...packet.position }
        this.health = 20
        this._spawnedAt = Date.now()
        if (this._respawnTimer) {
          clearInterval(this._respawnTimer)
          this._respawnTimer = null
        }
        this.pushChat({ system: true, message: 'Respawn server selesai, darah kembali 20.' })
        botEvents.emit('respawn_success', { bot: this, position: { ...this.position } })

        // Kirim konfirmasi client_ready_to_spawn (state 2)
        client.queue('respawn', {
          position: packet.position || this.position,
          state: 2, // client_ready_to_spawn
          runtime_entity_id: this.runtimeId || 0n
        })
        client.queue('player_action', {
          runtime_entity_id: this.runtimeId || 0n,
          action: 'respawn',
          position: { x: 0, y: 0, z: 0 },
          result_position: { x: 0, y: 0, z: 0 },
          face: 0
        })
      } catch (err) {
        this.pushChat({ system: true, message: 'Gagal proses packet respawn: ' + err.message })
      }
    })

    // Tabel nama item (runtime_id -> "minecraft:xxx"), dikirim server sekali pas awal join.
    // Dipakai _simplifySlot() buat nampilin nama item beneran di tas/hotbar/chest, bukan cuma
    // angka network_id mentah yang nggak berarti apa-apa buat user.
    client.on('item_registry', (packet) => {
      try {
        for (const it of (packet.itemstates || [])) {
          this._itemNames.set(it.runtime_id, it.name)
        }
      } catch (_) {}
    })

    // Isi tas/hotbar - dipakai biar tombol "TARUH" tau beneran ada block di
    // tangan atau nggak, daripada asal kirim "tangan kosong" tiap kali (yang
    // pasti gagal, karena Minecraft nggak bisa naruh block tanpa pegang block).
    //
    // window_id 'inventory' = tas utama kita. Kalau bukan itu TAPI ada chest/container
    // yang lagi kebuka (this.container.open) dan window_id-nya cocok sama punya container
    // itu, berarti ini isi si CHEST, bukan tas kita - taruh di this.container.slots biar
    // nggak ketimpa/ketimpa-in sama tas sendiri (lihat openContainer()/container_open di bawah).
    const PLAYER_WINDOWS = new Set(['inventory', 'armor', 'offhand', 'ui', 'drop_contents', 0, 119, 120, 124, -100])

    client.on('inventory_content', (packet) => {
      try {
        if (packet.window_id === 'inventory' || packet.window_id === 0) {
          const hadSellableBefore = this.inventory.some((it, i) => i < 36 && !isEmptyItem(it) && !this._isProtectedItem(it))
          this.inventory = packet.input || []
          const hasSellableNow = this.inventory.some((it, i) => i < 36 && !isEmptyItem(it) && !this._isProtectedItem(it))
          if (!hadSellableBefore && hasSellableNow && this.autoSell && !this._selling) {
            this._scheduleAutoSellTrigger()
          }
          if (this.schematicBuilder) this.schematicBuilder.onInventoryUpdated()
          if (this.quarryMiner) this.quarryMiner.onInventoryUpdated()
        } else if (packet.window_id === 'offhand' || packet.window_id === 119) {
          this.offhandItem = (packet.input && packet.input[0]) || null
        } else if (packet.window_id === 'armor' || packet.window_id === 120) {
          const inp = packet.input || []
          this.armor = [inp[0] || null, inp[1] || null, inp[2] || null, inp[3] || null]
        } else if (PLAYER_WINDOWS.has(packet.window_id)) {
          // Komponen tas pemain lain (ui / drop) - jangan timpa isi container
        } else {
          // Window id selain tas pemain adalah container/chest/menu server sungguhan
          const wid = packet.window_id
          this._containerContentCache.set(wid, packet.input || [])
          this.container.open = true
          this.container.windowId = wid
          this.container.slots = packet.input || []
          this._containerContentReady = true
        }
      } catch (_) {}
    })
    client.on('inventory_slot', (packet) => {
      try {
        if (packet.window_id === 'inventory' || packet.window_id === 0) {
          const oldItem = this.inventory[packet.slot]
          this.inventory[packet.slot] = packet.item
          // Jika ada item baru masuk (bukan kosong & sellable), langsung trigger auto-sell
          if (packet.slot < 36 && !isEmptyItem(packet.item) && isEmptyItem(oldItem) && this.autoSell && !this._selling) {
            if (!this._isProtectedItem(packet.item)) {
              this._scheduleAutoSellTrigger()
            }
          }
          if (this.schematicBuilder) this.schematicBuilder.onInventoryUpdated()
          if (this.quarryMiner) this.quarryMiner.onInventoryUpdated()
        } else if (packet.window_id === 'offhand' || packet.window_id === 119) {
          if ((packet.slot || 0) === 0) this.offhandItem = packet.item
        } else if (packet.window_id === 'armor' || packet.window_id === 120) {
          const sl = Number(packet.slot)
          if (sl >= 0 && sl < 4) this.armor[sl] = packet.item
        } else if (!PLAYER_WINDOWS.has(packet.window_id) && this.container.open) {
          this.container.slots[packet.slot] = packet.item
          const cached = this._containerContentCache.get(packet.window_id)
          if (cached) cached[packet.slot] = packet.item
        }
      } catch (_) {}
    })
    client.on('player_hotbar', (packet) => {
      try {
        if ((packet.window_id === 'inventory' || packet.window_id === 0) && typeof packet.selected_slot === 'number') {
          this.selectedHotbarSlot = packet.selected_slot
          this._hotbarSyncedWithServer = true
        }
      } catch (_) {}
    })

    // Server ngasih tau chest/container yang kita coba buka (lewat openContainer() di
    // bawah) beneran kebuka. window_id di sini yang harus kita cocokin di inventory_content/
    // inventory_slot di atas biar tau paket mana isi chest vs isi tas kita sendiri.
    client.on('container_open', (packet) => {
      try {
        clearTimeout(this._pendingContainerOpenTimeout)
        this._pendingContainerOpen = null
        if (this.signEditor.open) {
          this.signEditor = { open: false, position: null, isFront: true, lines: ['', '', '', ''], inputLine: 0, openedAt: 0 }
          this._signRawNbt = null
        }
        const cached = this._containerContentCache.get(packet.window_id) || []
        this.container = {
          open: true,
          windowId: packet.window_id,
          windowType: packet.window_type,
          position: packet.coordinates || null,
          slots: cached.length > 0 ? cached : (this.container.slots || [])
        }
        this.pushChat({ system: true, message: 'Chest/container terbuka (' + (packet.window_type || 'chest') + ').' })
      } catch (_) {}
    })

    // Sign NBT dari server (sebelum/sesudah open_sign) - simpan ke cache agar prompt bawaan
    // SignGUI (mis. baris 2-4 "^^^^^^ / Enter search") ikut kebaca & dipertahankan saat submit.
    client.on('block_entity_data', (packet) => {
      try {
        this._handleSignBlockEntityData(packet)
      } catch (_) {}
    })

    // Server (atau GeyserMC SignGUI) membuka layar editor Sign untuk input teks/angka
    client.on('open_sign', (packet) => {
      try {
        this._handleOpenSign(packet)
      } catch (_) {}
    })

    // Server / GeyserMC membuka Modal Form (CustomForm / SimpleForm / Modal)
    client.on('modal_form_request', (packet) => {
      try {
        this._handleModalFormRequest(packet)
      } catch (_) {}
    })

    client.on('clientbound_close_form', () => {
      try {
        if (this.modalForm.open) {
          this.modalForm = { open: false, formId: null, type: null, title: '', content: '', buttons: [], elements: [], openedAt: 0 }
          this._recordPacket('IN', 'clientbound_close_form', 'form ditutup server')
        }
      } catch (_) {}
    })

    // Bisa datang dari SERVER (dipaksa nutup, mis. kejauhan/block-nya ilang) - bukan cuma
    // balasan dari closeContainer() kita sendiri, jadi tetap harus didengerin di sini biar
    // state di web nggak "nyangkut" ngerasa masih kebuka padahal udah ketutup beneran.
    client.on('container_close', (packet) => {
      try {
        if (this.container.open && (packet.window_id == null || packet.window_id === this.container.windowId)) {
          this.container = { open: false, windowId: null, windowType: null, position: null, slots: [] }
          this._containerContentCache.clear()
          this._sellSessionOpen = false
          this.pushChat({ system: true, message: 'Chest/container ditutup oleh server.' })
        }
      } catch (_) {}
    })

    // Balasan dari item_stack_request (dikirim clickContainerSlot()) - satu-satunya cara
    // kita tau beneran server nerima "klik slot chest" itu atau nolak (misal stack_id nggak
    // cocok / server nggak pakai sistem ini buat menu custom-nya). ok = server SETUJU
    // aksinya (walau belum tentu artinya, misal, "masuk ke server ekonomi" beneran kejadian,
    // itu tergantung logic server-nya), error = ditolak/di-revert.
    client.on('item_stack_response', (packet) => {
      try {
        for (const resp of (packet.responses || [])) {
          const pending = this._pendingStackRequests.get(resp.request_id)
          if (!pending) continue
          clearTimeout(pending.timeout)
          this._pendingStackRequests.delete(resp.request_id)
          if (pending.resolve) {
            console.log(`[item_stack_response] ${pending.desc} -> ${resp.status}`, resp.status !== 'ok' ? JSON.stringify(resp) : '')
            if (resp.status === 'ok' && Array.isArray(resp.containers)) {
              for (const c of resp.containers) {
                const cid = c?.slot_type?.container_id
                const isPlayerInv = cid === 'hotbar_and_inventory' || cid === 'inventory' || cid === 'hotbar'
                const isArmor = cid === 'armor'
                const isOffhand = cid === 'offhand'
                const isOpenCont = cid === 'container' || cid === 'shulker' || cid === 'barrel'
                for (const sl of (c.slots || [])) {
                  const idx = Number(sl.slot != null ? sl.slot : sl.hotbar_slot)
                  const newSid = sl.item_stack_id != null ? sl.item_stack_id : sl.stack_id
                  if (isOffhand) {
                    if (idx === 0) {
                      if (sl.count === 0) {
                        this.offhandItem = EMPTY_ITEM
                      } else if (this.offhandItem && !isEmptyItem(this.offhandItem)) {
                        if (newSid != null) {
                          this.offhandItem = { ...this.offhandItem, count: sl.count || this.offhandItem.count, stack_id: newSid, has_stack_id: true }
                          if (this.offhandItem.net_id_variant) this.offhandItem.net_id_variant = { ...this.offhandItem.net_id_variant, id: newSid }
                        } else if (sl.count > 0) {
                          this.offhandItem = { ...this.offhandItem, count: sl.count }
                        }
                      }
                    }
                    continue
                  }
                  const arr = isPlayerInv ? this.inventory : (isArmor ? this.armor : (isOpenCont ? this.container?.slots : null))
                  if (!arr || !(idx >= 0 && idx < arr.length)) continue
                  if (sl.count === 0) {
                    arr[idx] = EMPTY_ITEM
                  } else if (arr[idx] && !isEmptyItem(arr[idx])) {
                    if (newSid != null) {
                      arr[idx] = { ...arr[idx], count: sl.count || arr[idx].count, stack_id: newSid, has_stack_id: true }
                      if (arr[idx].net_id_variant) arr[idx].net_id_variant = { ...arr[idx].net_id_variant, id: newSid }
                    } else if (sl.count > 0) {
                      arr[idx] = { ...arr[idx], count: sl.count }
                    }
                  }
                }
              }
            }
            pending.resolve(resp.status === 'ok')
            if (typeof pending.at === 'number') {
              this.pingMs = Math.max(1, Math.min(5000, Date.now() - pending.at))
            }
            this._recordPacket('IN', 'item_stack_response', `${pending.desc} -> ${resp.status} (${this.pingMs || 0}ms)`)
          }
          if (!pending.silent) {
            this.pushChat({
              system: true,
              message: resp.status === 'ok'
                ? (pending.desc + ' - diterima server.')
                : (pending.desc + ' - DITOLAK server (status: ' + resp.status + ').')
            })
          }
        }
      } catch (_) {}
    })

    // Bukti nyata dari server apakah "PUKUL" (mecah block) / "TARUH" beneran
    // kepakai atau ditolak diam-diam. update_block dikirim server tiap kali
    // ada block yang BENERAN berubah di dunia - kalau posisinya cocok sama
    // target pukul/taruh terakhir kita dalam beberapa detik, berarti sukses.
    // Kalau timeout duluan tanpa update_block yang cocok, kasih tau jujur
    // kemungkinan ditolak, daripada bot diem-diem aja tanpa kepastian.
    client.on('level_event', (packet) => {
      try {
        const bw = this._breakWaiter
        if (!bw || !packet || !packet.position) return
        const px = Math.floor(packet.position.x)
        const py = Math.floor(packet.position.y)
        const pz = Math.floor(packet.position.z)
        if (px !== bw.pos.x || py !== bw.pos.y || pz !== bw.pos.z) return
        if (packet.event === 'block_start_break' || packet.event === 'block_break_speed') {
          const data = Number(packet.data || 0)
          const totalTicks = data > 0 ? Math.ceil(65535 / data) : 0
          const exactMs = totalTicks * TICK_MS
          if (packet.event === 'block_start_break') {
            console.log(`[breakBlockAt level_event] block_start_break pos=(${px},${py},${pz}) ticks=${totalTicks} (~${exactMs}ms)`)
          }
          if (bw.onServerBreakRate && exactMs > 0) bw.onServerBreakRate(exactMs)
        } else if (packet.event === 'block_stop_break') {
          console.log(`[breakBlockAt level_event] block_stop_break pos=(${px},${py},${pz})`)
        }
      } catch (_) {}
    })

    client.on('update_block', (packet) => {
      try {
        if (!packet.position) return
        if (this._debugUpdateBlock) {
          console.log(`[DEBUG update_block] layer=${packet.layer} pos=(${packet.position.x},${packet.position.y},${packet.position.z}) rid=${packet.block_runtime_id} name=${this.worldTracker?.resolveBlockName(packet.block_runtime_id)}`)
        }
        if (this._pendingPlaceLog && packet.position) {
          const w = this._pendingPlaceWaiter
          if (w && packet.position.x === w.placedPos.x && packet.position.y === w.placedPos.y && packet.position.z === w.placedPos.z) {
            // handled
          } else {
            // ignore
          }
        }
      } catch (_) {}
      if (packet.position && this._breakWaiter && (packet.layer == null || packet.layer === 0)) {
        const bw = this._breakWaiter
        const p = packet.position
        if (p.x === bw.pos.x && p.y === bw.pos.y && p.z === bw.pos.z) {
          const isNowAir = this.worldTracker ? this.worldTracker.isRuntimeIdAir(packet.block_runtime_id) : (packet.block_runtime_id === 0)
          const bName = this.worldTracker?.resolveBlockName(packet.block_runtime_id)
          const isGone = this._isAirOrLiquidBlock(bName, isNowAir)
          console.log(`[breakBlockAt update_block] (${p.x},${p.y},${p.z}) rid=${packet.block_runtime_id} name=${bName} isGone=${isGone} waitingSettle=${!!bw.waitingSettle}`)
          if (isGone) {
            if (!bw.waitingSettle && bw.enterSettle) bw.enterSettle()
          } else if (bw.waitingSettle && bw.onServerRevert) {
            bw.onServerRevert(bName)
          }
        }
      }
      if (packet.position && this._pendingPlaceWaiter) {
        const w = this._pendingPlaceWaiter
        const p = packet.position
        const matchPlaced = p.x === w.placedPos.x && p.y === w.placedPos.y && p.z === w.placedPos.z
        const isNowAir = this.worldTracker
          ? this.worldTracker.isRuntimeIdAir(packet.block_runtime_id)
          : (packet.block_runtime_id === 0)
        if (matchPlaced) {
          const placedName = this.worldTracker?.resolveBlockName(packet.block_runtime_id) || ''
          const isFluid = /^(flowing_)?(lava|water)$/.test(String(placedName).toLowerCase())
          if (this._pendingPlaceLog) {
            console.log(`[update_block placedPos] (${p.x},${p.y},${p.z}) rid=${packet.block_runtime_id} name=${placedName} isAir=${isNowAir}`)
          }
          if (!isNowAir && !isFluid) {
            clearTimeout(w.timeout)
            if (w.failFastTimer) clearTimeout(w.failFastTimer)
            this._pendingPlaceWaiter = null
            this._lastBlockActionAt = Date.now()
            w.resolve(true)
          } else if (Date.now() - (w.sentAt || 0) >= 30 && !w.failFastTimer) {
            // Jika server langsung membalas air (ditolak), gagal-cepat ~300ms (cukup untuk melewati echo air GeyserMC sebelum konfirmasi Paper tiba)
            w.failFastTimer = setTimeout(() => {
              if (this._pendingPlaceWaiter === w) {
                clearTimeout(w.timeout)
                this._pendingPlaceWaiter = null
                w.resolve(false)
              }
            }, 300)
          }
        }
      }
      const pending = this._pendingBlockAction
      if (!pending || !packet.position) return
      const p = packet.position
      if (p.x === pending.pos.x && p.y === pending.pos.y && p.z === pending.pos.z) {
        clearTimeout(this._pendingBlockTimeout)
        // CATATAN: ini cuma ngecek POSISI-nya cocok, BUKAN mastiin block-nya
        // beneran jadi kosong (buat pecah) atau beneran jadi block yang
        // ditaruh (buat taruh). Bedrock kadang ngirim update_block sebagai
        // "gema"/re-sync tanpa perubahan nyata (mis. baru mulai retak/crack
        // overlay pas mecah, bukan beneran ancur). block_runtime_id di bawah
        // ini nunjukin ID block hasil akhirnya - kalau abis "berhasil dipecah"
        // block_runtime_id-nya BUKAN 0 (bukan udara), berarti ini kemungkinan
        // besar cuma gema, bukan beneran ancur. Ini bukti buat didiagnosa,
        // bukan garansi 100% berhasil.
        this.pushChat({
          system: true,
          message: (pending.kind === 'pecah' ? 'Block berhasil dipecah' : 'Block berhasil ditaruh') +
            ' (dikonfirmasi server lewat update_block, block_runtime_id baru: ' + packet.block_runtime_id + ').'
        })
        this._pendingBlockAction = null
      }
    })

    client.on('text', (packet) => {
      const parsed = parseMcText(packet.message || '', packet.parameters || [])
      const msg = parsed.plain
      if (!msg) return
      const srcParsed = packet.source_name ? parseMcText(packet.source_name).plain : ''
      this.pushChat({
        system: false,
        source: srcParsed || 'server',
        message: msg,
        segments: parsed.segments
      })
      this._recordPacket('IN', 'text', msg)
      this._handleChatMessage(msg)
    })

    client.on('disconnect', (packet) => {
      if (myGen !== this._connectGen) return
      this.status = 'disconnected'
      this.kickReason = packet && packet.message ? packet.message : null
      this._handleDisconnect(this.kickReason || 'Disconnected from server')
    })

    client.on('close', () => {
      if (myGen !== this._connectGen) return
      if (this.status !== 'kicked') this.status = 'disconnected'
      const closeDetail = this._rakCloseReason ? `Connection closed (${this._rakCloseReason})` : 'Connection closed'
      this._handleDisconnect(this.kickReason || this.error || closeDetail)
    })

    client.on('kick', (reason) => {
      if (myGen !== this._connectGen) return
      this.status = 'kicked'
      this.kickReason = typeof reason === 'string' ? reason : JSON.stringify(reason)
      this._handleDisconnect(this.kickReason || 'Kicked by server', true)
    })

    client.on('error', (err) => {
      if (myGen !== this._connectGen) return
      let detail = formatFetchError(err)
      if (detail === 'Connect timed out') {
        detail = isNethernet
          ? `Connect timed out (NetherNet WebRTC/HTTP ${resolvedHost}:${targetPort} tidak merespons)`
          : `Connect timed out (UDP RakNet ${resolvedHost}:${targetPort} tidak merespons)`
      }
      if (err && err.stack) {
        console.error(`[ISANC Error] bot=${this.config.username}: ${detail}\n${err.stack}`)
      }
      this.status = 'error'
      this.error = detail
      this._handleDisconnect(this.error)
    })

    // CATATAN PENTING: bedrock-protocol >= 3.x (src/createClient.js) SUDAH otomatis membalas
    // `network_stack_latency` ke server! Jangan tambah listener duplikat di sini karena mengirim
    // 2x balasan ping identik untuk setiap latency packet memicu kick/Connection closed di GrimAC/GeyserMC!

    client.on('disconnect', (packet) => {
      console.log('[DEBUG disconnect]', packet)
    })
    client.on('kick', (packet) => {
      console.log('[DEBUG kick]', packet)
    })
  }

  // --------------------------------------------------------------------
  // Loop utama: kirim `player_auth_input` SETIAP TICK. Ini satu-satunya
  // packet yang perlu buat jalan/lompat/sneak/mecah-block di versi modern.
  // --------------------------------------------------------------------
  // BUG YANG DIPERBAIKI (tambahan dari catatan debugging anti-cheat): pakai
  // setInterval(TICK_MS) bikin gap antar packet player_auth_input SELALU
  // persis 50.000ms - klien Minecraft asli nggak pernah sepresisi itu (ada
  // jitter alami dari render loop/OS scheduler). Beberapa anti-cheat curiga
  // ke traffic yang jitter-nya nol sebagai indikasi bot/non-human. Fix-nya:
  // jadwalkan ulang tiap tick pakai setTimeout dengan variasi acak kecil
  // (+/- TICK_JITTER_MS), rata-rata tetap 50ms jadi nggak melenceng dari
  // ritme 20Hz yang divalidasi server.
  _startMoveLoop () {
    if (this._moveTimer) return
    this._nextTickAt = Date.now() + TICK_MS
    const loop = () => {
      this._moveTimer = null
      if (this.status !== 'spawned' || !this.client || this._disconnected) return
      this._tick()
      const now = Date.now()
      this._nextTickAt = (this._nextTickAt || now) + TICK_MS
      // Clamp only if the event loop paused >250ms so we stay phase-locked at 20 TPS without burst spam.
      if (now - this._nextTickAt > 250) {
        this._nextTickAt = now + TICK_MS
      }
      const jitter = Math.floor(Math.random() * (TICK_JITTER_MS * 2 + 1)) - TICK_JITTER_MS
      const delay = Math.max(5, (this._nextTickAt + jitter) - now)
      this._moveTimer = setTimeout(loop, delay)
    }
    this._moveTimer = setTimeout(loop, TICK_MS)
  }

  _stopMoveLoop () {
    if (this._moveTimer) {
      clearTimeout(this._moveTimer)
      this._moveTimer = null
    }
    this._nextTickAt = null
  }

  _tick () {
    if (this.status !== 'spawned' || !this.client) return

    // PENTING: `input_data` itu tipe "bitflags" di protodef. Formatnya WAJIB
    // object {nama_flag: true/false}, BUKAN array nama flag. Sebelumnya di
    // sini pakai array (`flags.push('up')` dst) — itu sebabnya packet
    // ke-kirim TANPA error (jadi kelihatan "diam-diam gagal"), tapi semua
    // flag selalu kebaca 0 di sisi write, jadi server nggak pernah tahu kita
    // mau jalan/lompat/sneak. (lihat node-protodef src/datatypes/compiler-utils.js
    // fungsi Write.bitflags: `if (value[key]) val |= flags[key]` — kalau value
    // sebuah array, value['up'] selalu undefined).
    const flags = {}
    const { forward, back, left, right, sneak } = this.moveState
    if (this.autoWalk || forward || back || left || right) {
      this._lastMoveIntentAt = Date.now()
    }

    // Hitung arah gerak lokal (relatif hadap) buat move_vector, dan pindahkan
    // posisi yang KITA catat sendiri (prediksi lokal buat tampilan UI saja -
    // posisi asli tetap otoritas server, dikoreksi lewat event move_player).
    let localX = 0 // strafe kiri(-)/kanan(+)
    let localZ = 0 // maju(+)/mundur(-)

    if (this.autoWalk) {
      // ---------------- OTOPILOT KE KOORDINAT ----------------
      const dx = this.autoWalk.x - this.position.x
      const dz = this.autoWalk.z - this.position.z
      const flatDist = Math.hypot(dx, dz)
      const ARRIVE_DIST = this.autoWalk.tolerance || 0.4
      const curFeetY = this.position.y - EYE_HEIGHT
      const targetFeetY = this.autoWalk.y != null ? Number(this.autoWalk.y) : null
      const vertDiff = targetFeetY != null ? Math.abs(curFeetY - targetFeetY) : 0

      if (flatDist <= ARRIVE_DIST && (targetFeetY == null || (vertDiff <= 0.35 && this.onGround) || (this._autoWalkVertTicks || 0) > 18)) {
        this._autoWalkVertTicks = 0
        if (this._walkPath && this._walkPath.length > 0) {
          const nextWp = this._walkPath.shift()
          this.autoWalk = { ...nextWp, tolerance: this.autoWalk.tolerance }
          this._autoWalkStuckPos = { ...this.position }
          this._autoWalkStuckTicks = 0
        } else {
          if (!this.autoWalk.silent) {
            this.pushChat({ system: true, message: 'Otopilot: sudah sampai di tujuan (' + this.autoWalk.x + ', ' + this.autoWalk.z + ').' })
          }
          this.autoWalk = null
          this._finishWalk(true)
        }
      } else {
        // Hadapkan bot ke arah tujuan (konversi vektor dx/dz -> yaw, kebalikan
        // dari forwardVector() di atas: yaw 0 = +Z).
        if (flatDist > 0.05) {
          const targetYawRad = Math.atan2(-dx, dz)
          this.yaw = (((targetYawRad * 180) / Math.PI) % 360 + 360) % 360
          if (!this._breaking && Math.abs(this.pitch) > 25) this.pitch = 0
          localZ = 1 // selalu "maju" karena yaw sudah kita paksa menghadap tujuan
          flags.up = true
        } else if (targetFeetY != null && vertDiff > 0.7) {
          this._autoWalkVertTicks = (this._autoWalkVertTicks || 0) + 1
        }

        // Auto-jump langsung saat mendekati langkah naik 1 blok (dy = +1)
        if (targetFeetY != null && targetFeetY > curFeetY + 0.35 && flatDist <= 1.45 && this.onGround) {
          this.jump()
        }

        // Deteksi macet/nyangkut (tembok, pagar, beda ketinggian) -> coba lompat HANYA jika memang ada ruang kepala bebas!
        this._autoWalkStuckTicks++
        if (this._autoWalkStuckTicks >= 10) {
          const moved = this._autoWalkStuckPos ? dist3(this.position, this._autoWalkStuckPos) : 999
          const headClear = !this._hasSolidBlockAt(this.position.x, curFeetY + 2.05, this.position.z)
          if (moved < 0.15 && headClear && targetFeetY != null && targetFeetY >= curFeetY - 0.1) this.jump()
          this._autoWalkStuckPos = { ...this.position }
          this._autoWalkStuckTicks = 0
        }
      }
    } else if (forward || back || left || right) {
      // ---------------- GERAK MANUAL (tombol D-Pad) ----------------
      if (forward) { localZ += 1; flags.up = true }
      if (back) { localZ -= 1; flags.down = true }
      if (right) { localX += 1; flags.right = true }
      if (left) { localX -= 1; flags.left = true }
    }

    const curFeetStart = this.position.y - EYE_HEIGHT
    const inWater = this._isInWaterAt(this.position.x, curFeetStart, this.position.z)
    const settling = Boolean(this._settleUntil && Date.now() < this._settleUntil)
    if (settling) {
      localX = 0
      localZ = 0
      this._velX = 0
      this._velZ = 0
      delete flags.up
      delete flags.down
      delete flags.left
      delete flags.right
    }

    const drag = inWater ? 0.80 : (this.onGround ? 0.546 : 0.91)
    if (localX !== 0 || localZ !== 0) {
      const mag = Math.hypot(localX, localZ) || 1
      const nx = localX / mag
      const nz = localZ / mag
      const fwd = forwardVector(this.yaw)
      const right90 = forwardVector(this.yaw + 90)
      const accel = inWater
        ? 0.02
        : (this.onGround
            ? (sneak ? 0.03 * 0.98 : 0.1 * 0.98)
            : (sneak ? 0.006 * 0.98 : 0.02 * 0.98))
      const dirX = fwd.x * nz + right90.x * nx
      const dirZ = fwd.z * nz + right90.z * nx
      this._velX += dirX * accel
      this._velZ += dirZ * accel
    }

    if (Math.abs(this._velX) < 0.003) this._velX = 0
    if (Math.abs(this._velZ) < 0.003) this._velZ = 0

    if (this._velX !== 0 || this._velZ !== 0) {
      const nextX = this.position.x + this._velX
      const nextZ = this.position.z + this._velZ
      const curFeet = this.position.y - EYE_HEIGHT

      // Cegah menabrak/menembus tembok padat (mengurangi setback GrimAC), cegah jatuh dari tepi saat sneak (vanilla sneak edge-clamp),
      // dan auto-jump HANYA jika target memang lebih tinggi
      const wantStepUp = this.autoWalk && this.autoWalk.y != null && Number(this.autoWalk.y) > curFeet + 0.35
      const hitWallX = this._hasSolidBodyCollision(nextX, curFeet, this.position.z)
      const hitWallZ = this._hasSolidBodyCollision(this.position.x, curFeet, nextZ)
      const sneakEdgeX = sneak && this.onGround && !wantStepUp && this._hasSolidGroundAt(nextX, curFeet, this.position.z)?.solid === false
      const sneakEdgeZ = sneak && this.onGround && !wantStepUp && this._hasSolidGroundAt(this.position.x, curFeet, nextZ)?.solid === false
      if (hitWallX || hitWallZ) flags.horizontal_collision = true
      if (!hitWallX && !sneakEdgeX) {
        this.position.x = nextX
        this._velX *= drag
        this._groundCheckReady = true
      } else {
        this._velX = 0
        if (hitWallX && wantStepUp && this.onGround && !this._hasSolidBlockAt(nextX, curFeet + 1.15, this.position.z) && !this._hasSolidBlockAt(nextX, curFeet + 2.0, this.position.z)) {
          this.jump()
        }
      }
      if (!hitWallZ && !sneakEdgeZ) {
        this.position.z = nextZ
        this._velZ *= drag
        this._groundCheckReady = true
      } else {
        this._velZ = 0
        if (hitWallZ && wantStepUp && this.onGround && !this._hasSolidBlockAt(this.position.x, curFeet + 1.15, nextZ) && !this._hasSolidBlockAt(this.position.x, curFeet + 2.0, nextZ)) {
          this.jump()
        }
      }
    }

    if (sneak) {
      flags.sneaking = true
      flags.sneak_down = true
      if (!this._prevSneak) flags.start_sneaking = true
    } else if (this._prevSneak) {
      flags.stop_sneaking = true
    }
    this._prevSneak = sneak

    if (this._jumpTicks > 0) {
      flags.jumping = true
      flags.jump_down = true
      if (this._jumpTicks === 3) {
        flags.start_jumping = true
        this._velY = JUMP_VELOCITY
        this._setOnGround(false)
      }
      this._jumpTicks--
    }

    // Physics vertikal akurat berbasis WorldTracker (pendaratan di atas block baru saat pillar-up,
    // jatuh mulus saat turun/keluar tepi, physics air agar lolos GrimAC, dan cegah melayang di udara!)
    // PENTING: jika bot masih diam di tempat spawn awal (_groundCheckReady=false & tidak ada aksi break/walk),
    // JANGAN jatuhkan bot menembus tanah hanya karena subchunk/snow_layer/leaves terbaca non-solid di WorldTracker!
    const curFeetNow = this.position.y - EYE_HEIGHT
    if (this.onGround && (this._groundCheckReady || this.autoWalk || this._breaking)) {
      const ground = this._hasSolidGroundAt(this.position.x, curFeetNow, this.position.z)
      if (ground && (ground.solid === false || curFeetNow > ground.topY + 0.15)) {
        // Tidak ada lantai tepat di bawah kaki -> mulai jatuh dengan gravitasi vanilla (jangan pernah melayang!)
        this._setOnGround(false)
        this._velY = 0
      } else if (ground && ground.solid === true && Math.abs(curFeetNow - ground.topY) < 0.25) {
        this.position.y = ground.topY + EYE_HEIGHT
      }
    }

    if (!this.onGround) {
      if (inWater) {
        // Physics berenang / tenggelam vanilla di dalam air agar tidak kena freeze GrimAC
        const wantSwimUp = Boolean(this._jumpTicks > 0 || (this.autoWalk && this.autoWalk.y != null && Number(this.autoWalk.y) > curFeetNow + 0.25))
        if (wantSwimUp) {
          this._velY = Math.min(0.12, this._velY + 0.04)
          flags.jumping = true
          flags.jump_down = true
        } else {
          this._velY = Math.max(-0.14, (this._velY - 0.02) * 0.8)
        }
        const nextEyeY = this.position.y + this._velY
        const nextFeet = nextEyeY - EYE_HEIGHT
        if (this._velY > 0 && this._hasSolidBlockAt(this.position.x, nextFeet + 1.8, this.position.z)) {
          this._velY = 0
        } else if (this._velY <= 0) {
          const groundBelow = this._hasSolidGroundAt(this.position.x, nextFeet, this.position.z)
          if (groundBelow && groundBelow.solid === true && nextFeet <= groundBelow.topY + 0.05) {
            this.position.y = groundBelow.topY + EYE_HEIGHT
            this._velY = 0
            this._setOnGround(true)
          } else {
            this.position.y = nextEyeY
          }
        } else {
          this.position.y = nextEyeY
        }
      } else {
        const nextEyeY = this.position.y + this._velY
        const nextFeet = nextEyeY - EYE_HEIGHT
        if (this._velY > 0) {
          // Cek benturan atap
          if (this._hasSolidBlockAt(this.position.x, nextFeet + 1.8, this.position.z)) {
            this._velY = 0
          } else {
            this.position.y = nextEyeY
            this._velY = (this._velY - GRAVITY) * AIR_DRAG
          }
        } else {
          const groundBelow = this._hasSolidGroundAt(this.position.x, nextFeet, this.position.z)
          if (groundBelow && groundBelow.solid === true && nextFeet <= groundBelow.topY + 0.05) {
            this.position.y = groundBelow.topY + EYE_HEIGHT
            this._velY = 0
            this._setOnGround(true)
          } else {
            this.position.y = nextEyeY
            this._velY = (this._velY - GRAVITY) * AIR_DRAG
            // Fallback hanya jika chunk tidak termuat (groundBelow === null)
            if (groundBelow === null && this._airborneSince && Date.now() - this._airborneSince > JUMP_AIR_MS) {
              this._setOnGround(true)
              this._velY = 0
            }
          }
        }
      }
    }

    if (this.onGround && this._jumpTicks === 0) {
      flags.vertical_collision = true
    }

    let blockAction
    if (this._breakFinishAction && this._breakPos) {
      flags.block_action = true
      blockAction = [{
        action: this._breakFinishAction,
        position: this._breakPos,
        face: this._breakFace
      }]
      const finishedWith = this._breakFinishAction
      this._breakFinishAction = null
      if (finishedWith === 'abort_break' || finishedWith === 'stop_break') {
        this._breaking = false
        this._breakPos = null
      }
      // Catatan: saat 'predict_break', biarkan _breaking tetap aktif sampai update_block air datang
      // (atau timeoutMs mengirim abort_break) supaya server menerima stop/continue yang lengkap!
    } else if (this._breaking && this._breakPos) {
      flags.block_action = true
      blockAction = [{
        action: this._breakFirstTick ? 'start_break' : 'continue_break',
        position: this._breakPos,
        face: this._breakFace
      }]
      this._breakFirstTick = false
    }

    // Taruh block / buka container (chest, barrel, shulker box):
    // PENTING (FIX kick "Invalid block breaking action received!" di GeyserMC / DonutSMP):
    // `block_action` di player_auth_input HANYA boleh diisi aksi pemecahan block
    // (start_break / continue_break / predict_break / abort_break). JANGAN pernah taruh
    // `interact_block` di dalam `block_action`! Buka chest/shulker CUKUP lewat
    // `flags.item_interact = true` + `transaction` (action_type: 'click_block').
    let pendingTransaction
    if (this._pendingPlace) {
      flags.item_interact = true
      const pFace = this._pendingPlace.face != null ? this._pendingPlace.face : 1
      const pClick = this._pendingPlace.clickPos || { x: 0.5, y: 1, z: 0.5 }
      const refRid = this.worldTracker
        ? (this.worldTracker._getRawRuntimeId(this._pendingPlace.targetPos.x, this._pendingPlace.targetPos.y, this._pendingPlace.targetPos.z) || 0)
        : 0
      pendingTransaction = {
        legacy: { legacy_request_id: 0 },
        actions: [],
        data: {
          action_type: 'click_block',
          trigger_type: 'player_input',
          block_position: this._pendingPlace.targetPos,
          face: pFace,
          hotbar_slot: this._pendingPlace.hotbarSlot,
          hand: 'main_hand',
          held_item: this._pendingPlace.heldItem,
          player_pos: this.position,
          click_pos: pClick,
          block_runtime_id: refRid,
          client_prediction: 'success',
          client_cooldown_state: 'off'
        }
      }
      this._pendingPlace = null
    } else if (this._pendingInteractBlock) {
      // Interaksi buka block container (chest / large chest / barrel / shulker box) via player_auth_input
      // TANPA block_action (mencegah kick "Invalid block breaking action received!" di GeyserMC!)
      flags.item_interact = true
      const iFace = this._pendingInteractBlock.face != null ? this._pendingInteractBlock.face : 1
      const iClick = this._pendingInteractBlock.clickPos || { x: 0.5, y: 0.5, z: 0.5 }
      const targetRid = this.worldTracker
        ? (this.worldTracker._getRawRuntimeId(this._pendingInteractBlock.targetPos.x, this._pendingInteractBlock.targetPos.y, this._pendingInteractBlock.targetPos.z) || 0)
        : 0
      pendingTransaction = {
        legacy: { legacy_request_id: 0 },
        actions: [],
        data: {
          action_type: 'click_block',
          trigger_type: 'player_input',
          block_position: this._pendingInteractBlock.targetPos,
          face: iFace,
          hotbar_slot: this._pendingInteractBlock.hotbarSlot,
          hand: 'main_hand',
          held_item: this._pendingInteractBlock.heldItem,
          player_pos: this.position,
          click_pos: iClick,
          block_runtime_id: targetRid,
          client_prediction: 'failure',
          client_cooldown_state: 'off'
        }
      }
      this._pendingInteractBlock = null
    }

    let pendingStackReq = null
    if (this._pendingItemStackRequest) {
      flags.item_stack_request = true
      pendingStackReq = this._pendingItemStackRequest
      this._pendingItemStackRequest = null
    }

    const delta = {
      x: this.position.x - this._lastSentPos.x,
      y: this.position.y - this._lastSentPos.y,
      z: this.position.z - this._lastSentPos.z
    }
    this._lastSentPos = { ...this.position }
    // Bedrock client mengirim gaya gravitasi (delta.y < 0) + vertical_collision saat berdiri di tanah.
    // GeyserMC BedrockMovePlayer memakai (vertical_collision && prevDelta.y < 0) untuk menentukan onGround;
    // tanpa ini server menganggap bot melayang (break speed 5x lebih lambat & ditolak GrimAC!).
    if (this.onGround && this._jumpTicks === 0 && delta.y >= 0) {
      delta.y = -GRAVITY * AIR_DRAG
    }
    this._authTick += 1n
    // Cek auto-eat berkala tiap ~3 detik (60 tick) saat standby/tidak sedang build, auto-sell GUI, atau buka shulker
    if (this._authTick % 60n === 0n && this.needsAutoEat() && !this._sellLoopActive && !this.container.open &&
      (!this.schematicBuilder || (!this.schematicBuilder._building && !this.schematicBuilder._depositing && !this.schematicBuilder._containerBusy))) {
      this.eatFoodIfNeeded().catch(() => {})
    }

    if (this._pendingHandledTeleport) {
      flags.handled_teleport = true
      this._pendingHandledTeleport = false
    }

    // Di Bedrock 1.21+ / 1.26+, input_data adalah array of string (InputData enum).
    const inputDataArray = Object.keys(flags).filter(k => flags[k])

    const yawRad = deg2rad(this.yaw)
    const pitchRad = deg2rad(this.pitch)
    const camOrient = {
      x: -Math.sin(yawRad) * Math.cos(pitchRad),
      y: -Math.sin(pitchRad),
      z: Math.cos(yawRad) * Math.cos(pitchRad)
    }

    const packet = {
      pitch: this.pitch,
      yaw: this.yaw,
      position: this.position,
      move_vector: { x: localX, z: localZ },
      head_yaw: this.yaw,
      input_data: inputDataArray,
      input_mode: 'mouse',
      play_mode: 'normal',
      interaction_model: 'crosshair',
      interact_rotation: { x: this.pitch, z: this.yaw },
      tick: this._authTick,
      delta,
      analogue_move_vector: { x: localX, z: localZ },
      camera_orientation: camOrient,
      raw_move_vector: { x: localX, z: localZ }
    }
    if (blockAction) packet.block_action = blockAction
    if (pendingTransaction) packet.transaction = pendingTransaction
    if (pendingStackReq) packet.item_stack_request = pendingStackReq

    try {
      this.client.queue('player_auth_input', packet)
    } catch (err) {
      // Jangan didiamkan total kayak sebelumnya - tampilkan sesekali (di-throttle)
      // biar kelihatan di tab Chat kalau ada error serialisasi packet.
      const now = Date.now()
      if (!this._lastTickErrorAt || now - this._lastTickErrorAt > 5000) {
        this._lastTickErrorAt = now
        this.pushChat({ system: true, message: 'player_auth_input gagal (cek versi protokol): ' + err.message })
      }
    }
  }

  setMove (direction, active) {
    if (!(direction in this.moveState)) return
    if (active && this.autoWalk) this.cancelGoto() // tombol manual = ambil alih kontrol
    this.moveState[direction] = !!active
  }

  turn (deltaYaw, deltaPitch) {
    if (typeof deltaYaw === 'number') this.yaw = ((this.yaw + deltaYaw) % 360 + 360) % 360
    if (typeof deltaPitch === 'number') this.pitch = clamp(this.pitch + deltaPitch, -90, 90)
  }

  jump () {
    if (!this.client || this.status !== 'spawned') return

    // BUG YANG DIPERBAIKI (ini penyebab "spam lompat jadi fly"): sebelumnya
    // fungsi ini SELALU mengizinkan lompat lagi kapan pun tombol ditekan,
    // nggak peduli bot lagi di udara atau nggak. Di Minecraft asli kamu cuma
    // bisa lompat kalau lagi nginjek tanah - kalau server tujuan nggak
    // validasi ini (banyak server tanpa anti-cheat ketat nggak ngecek), tiap
    // kali kita kirim "start_jumping" server nambahin dorongan ke atas lagi
    // sebelum sempat jatuh penuh - di-spam terus ya numpuk jadi terbang
    // beneran (server-side), bukan sekedar bug tampilan.
    if (!this._warmedUp()) { this._warmupChat('lompat'); return }
    if (!this.onGround) return
    this._jumpTicks = 3
  }

  toggleSneak (active) {
    this.moveState.sneak = !!active
  }

  // ---------------- Otopilot: jalan sendiri ke koordinat X (Y) Z ----------------
  // Catatan penting: ini BUKAN pathfinding asli - bot cuma jalan lurus menghadap
  // titik tujuan dan lompat otomatis kalau kedeteksi macet. Jadi paling work di
  // area terbuka/rata; kalau ada jurang, air, atau rintangan rumit, bisa nyangkut.
  // Y sengaja diabaikan buat pergerakan (nggak ada terbang/climb paksa), cuma
  // dipakai dari sisi tampilan.
  gotoCoordinate (x, y, z) {
    if (!this.client || this.status !== 'spawned') return
    const target = { x: Number(x), z: Number(z) }
    target.y = (y === undefined || y === null || y === '') ? null : Number(y)
    if (Number.isNaN(target.x) || Number.isNaN(target.z) || (target.y !== null && Number.isNaN(target.y))) {
      this.pushChat({ system: true, message: 'Koordinat tidak valid.' })
      return
    }
    this.autoWalk = target
    this._autoWalkStuckPos = { ...this.position }
    this._autoWalkStuckTicks = 0
    this.pushChat({
      system: true,
      message: 'Otopilot: jalan ke (' + target.x + ', ' + (target.y === null ? '~' : target.y) + ', ' + target.z + ')...'
    })
  }

  cancelGoto () {
    if (this.autoWalk) {
      this.autoWalk = null
      this._walkPath = []
      this._finishWalk(false)
      this.pushChat({ system: true, message: 'Otopilot dibatalkan.' })
    }
  }

  _finishWalk (arrived) {
    if (this._walkTimeout) {
      clearTimeout(this._walkTimeout)
      this._walkTimeout = null
    }
    if (this._walkResolve) {
      const r = this._walkResolve
      this._walkResolve = null
      r(arrived)
    }
  }

  lookAt (tx, ty, tz) {
    if (!this.position) return
    const dx = tx - this.position.x
    const dy = ty - this.position.y
    const dz = tz - this.position.z
    const horiz = Math.hypot(dx, dz) || 0.0001
    const yawRad = Math.atan2(-dx, dz)
    this.yaw = (((yawRad * 180) / Math.PI) % 360 + 360) % 360
    this.pitch = clamp((-Math.atan2(dy, horiz) * 180) / Math.PI, -89, 89)
  }

  /**
   * A* sederhana berbasis WorldTracker untuk menghindari tembok/lubang saat auto-build atau ke chest.
   */
  _computeAStarPath (start, goal, maxNodes = 450) {
    if (!this.worldTracker) return null
    const wt = this.worldTracker
    const sx = Math.floor(start.x)
    // Di Bedrock, position.y adalah tinggi mata (kaki + 1.62) -> kurangi 1.5 untuk koordinat blok kaki
    const sy = Math.floor(start.y - 1.5)
    const sz = Math.floor(start.z)
    const gx = Math.floor(goal.x)
    const gy = Math.floor(goal.y)
    const gz = Math.floor(goal.z)

    // Jika subchunk awal tidak termuat, fallback langsung ke garis lurus
    if (!wt.isSubChunkLoaded(sx, sy, sz)) return null

    const key = (x, y, z) => `${x},${y},${z}`
    const h = (x, y, z) => Math.abs(x - gx) + Math.abs(y - gy) + Math.abs(z - gz)
    const isDanger = (blk) => {
      if (!blk || !blk.loaded) return false
      const bn = String(blk.name || '').toLowerCase().replace(/^minecraft:/, '')
      return /^(flowing_)?lava$|fire|magma|cactus|sweet_berry_bush|wither_rose/.test(bn)
    }
    const isWater = (blk) => {
      if (!blk || !blk.loaded) return false
      const bn = String(blk.name || '').toLowerCase().replace(/^minecraft:/, '')
      return /^(flowing_)?water$/.test(bn)
    }
    const isPassable = (x, y, z) => {
      const feet = wt.getBlock(x, y, z)
      if (!feet.loaded) return true
      const head = wt.getBlock(x, y + 1, z)
      const floor = wt.getBlock(x, y - 1, z)
      if (isDanger(feet) || isDanger(head) || isDanger(floor)) return false
      if (feet.isSolid || head.isSolid || (floor.loaded && !floor.isSolid)) return false
      // Tolak sel jika ada lava/api tepat sejajar kaki (y) di 4 sisi samping (cegah lava flow masuk ke kaki / hitbox kebakar!)
      for (const [adx, adz] of [[1, 0], [-1, 0], [0, 1], [0, -1]]) {
        const adj = wt.getBlock(x + adx, y, z + adz)
        if (adj.loaded && isDanger(adj)) return false
      }
      return true
    }

    const open = [{ x: sx, y: sy, z: sz, g: 0, f: h(sx, sy, sz) }]
    const cameFrom = new Map()
    const gScore = new Map([[key(sx, sy, sz), 0]])
    const closed = new Set()
    const dirs = [[1, 0], [-1, 0], [0, 1], [0, -1]]

    let iterations = 0
    while (open.length > 0 && iterations++ < maxNodes) {
      let bestIdx = 0
      for (let i = 1; i < open.length; i++) {
        if (open[i].f < open[bestIdx].f) bestIdx = i
      }
      const cur = open.splice(bestIdx, 1)[0]
      const ck = key(cur.x, cur.y, cur.z)
      if (closed.has(ck)) continue
      closed.add(ck)

      if (cur.x === gx && cur.z === gz && cur.y === gy) {
        const path = []
        let k = ck
        let node = cur
        while (node) {
          path.push({ x: node.x + 0.5, y: node.y, z: node.z + 0.5 })
          node = cameFrom.get(k)
          k = node ? key(node.x, node.y, node.z) : null
        }
        path.reverse()
        path.shift() // buang posisi awal
        return path
      }

      for (const [dx, dz] of dirs) {
        const nx = cur.x + dx
        const nz = cur.z + dz
        // Coba level sama, naik 1 block, atau turun 1-3 block (aman tanpa fall damage)
        for (const dy of [0, 1, -1, -2, -3]) {
          const ny = cur.y + dy
          const nk = key(nx, ny, nz)
          if (closed.has(nk)) continue
          if (!isPassable(nx, ny, nz)) continue
          // Jika naik 1 blok, pastikan kepala di posisi sekarang tidak mentok
          if (dy === 1) {
            const aboveCur = wt.getBlock(cur.x, cur.y + 2, cur.z)
            if (aboveCur.loaded && aboveCur.isSolid) continue
          }
          // Jika turun 1..3 blok, pastikan kolom tujuan bebas overhang setinggi kepala sekarang (ny+2 .. cur.y+1)!
          if (dy < 0) {
            let blockedDrop = false
            for (let cy = ny + 2; cy <= cur.y + 1; cy++) {
              const blk = wt.getBlock(nx, cy, nz)
              if (blk.loaded && (blk.isSolid || isDanger(blk))) { blockedDrop = true; break }
            }
            if (blockedDrop) continue
          }
          const wetPenalty = (isWater(wt.getBlock(nx, ny, nz)) || isWater(wt.getBlock(nx, ny + 1, nz))) ? 8 : 0
          const stepCost = (dy === 0 ? 1 : (dy === 1 ? 1.5 : 1.2)) + wetPenalty
          const tentativeG = cur.g + stepCost
          if (tentativeG < (gScore.get(nk) ?? Infinity)) {
            gScore.set(nk, tentativeG)
            cameFrom.set(nk, cur)
            open.push({ x: nx, y: ny, z: nz, g: tentativeG, f: tentativeG + h(nx, ny, nz) })
          }
          break
        }
      }
    }
    return null
  }

  walkToAsync (x, y, z, options = {}) {
    if (!this.client || this.status !== 'spawned') return Promise.resolve(false)
    const tolerance = options.tolerance || 0.7
    const timeoutMs = options.timeoutMs || 12000
    const targetY = y != null ? Number(y) : (this.position ? this.position.y : 64)

    this._finishWalk(false)

    const sx = Math.floor(this.position.x)
    const sy = Math.floor(this.position.y - 1.5)
    const sz = Math.floor(this.position.z)
    const gx = Math.floor(x)
    const gy = Math.floor(targetY)
    const gz = Math.floor(z)
    const astarPath = options.direct ? null : this._computeAStarPath(this.position, { x, y: targetY, z })
    if (astarPath && astarPath.length > 0) {
      const first = astarPath.shift()
      this._walkPath = astarPath.map(wp => ({ ...wp, silent: true }))
      this.autoWalk = { ...first, tolerance, silent: true }
    } else if (options.direct || (sx === gx && sz === gz && Math.abs(sy - gy) <= 1) || (this.worldTracker && !this.worldTracker.isSubChunkLoaded(sx, sy, sz))) {
      this._walkPath = []
      this.autoWalk = { x: Number(x), y: targetY, z: Number(z), tolerance, silent: true }
    } else {
      return Promise.resolve(false)
    }
    this._autoWalkStuckPos = { ...this.position }
    this._autoWalkStuckTicks = 0

    return new Promise(resolve => {
      this._walkResolve = resolve
      this._walkTimeout = setTimeout(() => {
        this.autoWalk = null
        this._walkPath = []
        this._finishWalk(false)
      }, timeoutMs)
    })
  }

  _recordSetback () {
    const now = Date.now()
    if (this._teleportGraceUntil && now < this._teleportGraceUntil) return
    this._lastSetbackAt = now
    this._setbackHistory = (this._setbackHistory || []).filter(t => now - t < 30000)
    this._setbackHistory.push(now)
    this._recentSetbacks = (this._recentSetbacks || []).filter(t => now - t < 2500)
    this._recentSetbacks.push(now)
    if (this._recentSetbacks.length >= 3) {
      // Hentikan input horizontal sejenak (350ms) & batalkan lompat supaya GrimAC resync dan melepas freeze!
      this._settleUntil = now + 350
      this._jumpTicks = 0
      this._velX = 0
      this._velZ = 0
      this._recentSetbacks = []
    }
  }

  _isInWaterAt (x, feetY, z) {
    if (!this.worldTracker) return false
    const wt = this.worldTracker
    const bx = Math.floor(x)
    const bz = Math.floor(z)
    for (const dy of [0.15, 0.85]) {
      const b = wt.getBlock(bx, Math.floor(feetY + dy), bz)
      if (b && b.loaded && b.name && /water/.test(String(b.name).toLowerCase())) {
        return true
      }
    }
    return false
  }

  _hasSolidGroundAt (x, feetY, z) {
    if (!this.worldTracker) return null
    const wt = this.worldTracker
    const by = Math.floor(feetY - 0.05)
    const centerBx = Math.floor(x)
    const centerBz = Math.floor(z)
    // Inset ±0.28 (di dalam hitbox ±0.30) + abaikan kolom dinding vertikal TETANGGA (bx !== centerBx || bz !== centerBz)
    // supaya menyentuh dinding samping saat lompat/jatuh tidak bikin bot melayang di udara,
    // NAMUN JANGAN pernah mengabaikan block padat tepat di bawah pusat kaki bot (mencegah tembus tanah!).
    const corners = [
      [x, z],
      [x - 0.28, z - 0.28],
      [x + 0.28, z - 0.28],
      [x - 0.28, z + 0.28],
      [x + 0.28, z + 0.28]
    ]
    let anyLoaded = false
    for (const [cx, cz] of corners) {
      const bx = Math.floor(cx)
      const bz = Math.floor(cz)
      const b = wt.getBlock(bx, by, bz)
      if (b.loaded) {
        anyLoaded = true
        if (b.isSolid) {
          const isSideColumn = bx !== centerBx || bz !== centerBz
          if (isSideColumn) {
            const above = wt.getBlock(bx, by + 1, bz)
            if (above.loaded && above.isSolid) continue // ini dinding vertikal samping, bukan lantai pijakan!
          }
          return { solid: true, topY: by + 1 }
        }
      }
    }
    return anyLoaded ? { solid: false } : null
  }

  _hasSolidBlockAt (x, y, z) {
    if (!this.worldTracker) return false
    const wt = this.worldTracker
    const by = Math.floor(y)
    const corners = [
      [x - 0.3, z - 0.3],
      [x + 0.3, z - 0.3],
      [x - 0.3, z + 0.3],
      [x + 0.3, z + 0.3]
    ]
    for (const [cx, cz] of corners) {
      const b = wt.getBlock(Math.floor(cx), by, Math.floor(cz))
      if (b.loaded && b.isSolid) return true
    }
    return false
  }

  _hasSolidBodyCollision (x, feetY, z) {
    if (!this.worldTracker) return false
    // Hanya cek jika titik baru benar-benar masuk ke block padat yang belum kita tempati
    const curFeetX = this.position.x
    const curFeetZ = this.position.z
    const alreadyInFeet = this._hasSolidBlockAt(curFeetX, feetY + 0.15, curFeetZ)
    const alreadyInHead = this._hasSolidBlockAt(curFeetX, feetY + 1.15, curFeetZ)
    const alreadyInTop = this._hasSolidBlockAt(curFeetX, feetY + 1.72, curFeetZ)
    if (!alreadyInFeet && this._hasSolidBlockAt(x, feetY + 0.15, z)) return true
    if (!alreadyInHead && this._hasSolidBlockAt(x, feetY + 1.15, z)) return true
    if (!alreadyInTop && this._hasSolidBlockAt(x, feetY + 1.72, z)) return true
    return false
  }

  /**
   * Taruh block dengan posisi referensi (block support), face (0..5), clickPos, dan menunggu konfirmasi update_block.
   */
  async placeBlockAt (refPos, face = 1, clickPos = { x: 0.5, y: 1, z: 0.5 }, hotbarSlot = this.selectedHotbarSlot, timeoutMs = 1200, opts = {}) {
    if (!this.client || this.status !== 'spawned') return false
    if (!this._warmedUp()) return false

    const slot = Number(hotbarSlot)
    const heldSlotItem = this.inventory[slot]
    if (isEmptyItem(heldSlotItem)) return false
    const heldName = (this._simplifySlot(heldSlotItem)?.name || '').toLowerCase()
    const isBucket = heldName === 'bucket' || heldName === 'lava_bucket' || heldName === 'water_bucket' || heldName === 'powder_snow_bucket'

    const targetPos = { x: Math.floor(refPos.x), y: Math.floor(refPos.y), z: Math.floor(refPos.z) }
    const aimX = targetPos.x + (clickPos?.x ?? 0.5)
    const aimY = targetPos.y + (clickPos?.y ?? 0.5)
    const aimZ = targetPos.z + (clickPos?.z ?? 0.5)

    // Pastikan tidak ada otopilot jalan yang masih menimpa yaw kepala, lalu arahkan kepala tepat ke titik place!
    if (this.autoWalk) this.cancelGoto()
    const aimAtTarget = async () => {
      if (opts && opts.keepLook) return
      const prevYaw = this.yaw
      const prevPitch = this.pitch
      this.lookAt(aimX, aimY, aimZ)
      const dYaw = Math.abs((((this.yaw - prevYaw) + 540) % 360) - 180)
      const dPitch = Math.abs(this.pitch - prevPitch)
      const straightDown = this.pitch >= 84 && prevPitch >= 84
      // Jika kepala baru berputar > 3° saat napak tanah (bukan sedang melompat/menunduk lurus ke bawah),
      // tunggu ~2 tick (110ms) agar player_auth_input sudut kepala baru diterima server dulu!
      if (this.onGround && !straightDown && (dYaw > 3 || dPitch > 3)) {
        await new Promise(r => setTimeout(r, 110))
      }
    }
    await aimAtTarget()
    if (!this.client || this.status !== 'spawned') return false

    // Server DonutSMP menerapkan jeda minimal ~1.85 detik antar aksi taruh/pecah block (terbukti 1500ms ditolak, >=1860ms 100% 1x jadi);
    // tunggu sisa jeda ini sekali di depan agar langsung berhasil pada percobaan pertama!
    const sinceLast = Date.now() - (this._lastBlockActionAt || 0)
    if (sinceLast < 1850) {
      await new Promise(r => setTimeout(r, 1850 - sinceLast))
      if (!this.client || this.status !== 'spawned') return false
    }

    // Arahkan ulang sekali lagi setelah jeda cooldown / lompatan (jaga-jaga move_player sempat menimpa yaw/pitch)
    await aimAtTarget()
    if (!this.client || this.status !== 'spawned') return false

    // Hitung koordinat block baru berdasarkan refPos + face
    const faceOffsets = [
      { x: 0, y: -1, z: 0 }, // 0: -Y
      { x: 0, y: 1, z: 0 },  // 1: +Y
      { x: 0, y: 0, z: -1 }, // 2: -Z
      { x: 0, y: 0, z: 1 },  // 3: +Z
      { x: -1, y: 0, z: 0 }, // 4: -X
      { x: 1, y: 0, z: 0 }   // 5: +X
    ]
    const off = faceOffsets[face] || faceOffsets[1]
    const placedPos = {
      x: Math.floor(refPos.x) + off.x,
      y: Math.floor(refPos.y) + off.y,
      z: Math.floor(refPos.z) + off.z
    }

    if (this._pendingPlaceWaiter) {
      clearTimeout(this._pendingPlaceWaiter.timeout)
      if (this._pendingPlaceWaiter.failFastTimer) clearTimeout(this._pendingPlaceWaiter.failFastTimer)
      this._pendingPlaceWaiter.resolve(false)
      this._pendingPlaceWaiter = null
    }

    return new Promise(resolve => {
      const timeout = setTimeout(() => {
        if (this._pendingPlaceWaiter && this._pendingPlaceWaiter.timeout === timeout) {
          if (this._pendingPlaceWaiter.failFastTimer) clearTimeout(this._pendingPlaceWaiter.failFastTimer)
          this._pendingPlaceWaiter = null
          // Untuk bucket, cek apakah item di slot berubah menjadi empty 'bucket'
          if (isBucket) {
            const afterName = (this._simplifySlot(this.inventory[slot])?.name || '').toLowerCase()
            if (afterName === 'bucket' || afterName !== heldName) {
              this._lastBlockActionAt = Date.now()
              resolve(true)
              return
            }
          }
          resolve(false)
        }
      }, timeoutMs)

      this._pendingPlaceWaiter = {
        refPos: { x: Math.floor(refPos.x), y: Math.floor(refPos.y), z: Math.floor(refPos.z) },
        placedPos,
        resolve,
        timeout,
        failFastTimer: null,
        sentAt: Date.now()
      }

      // JANGAN pernah klik udara sebagai support block!
      if (this.worldTracker) {
        const refBlk = this.worldTracker.getBlock(targetPos.x, targetPos.y, targetPos.z)
        if (refBlk.loaded && refBlk.isAir) {
          clearTimeout(timeout)
          this._pendingPlaceWaiter = null
          resolve(false)
          return
        }
      }

      const txHeld = toTransactionItem(heldSlotItem)
      const refRid = this.worldTracker
        ? (this.worldTracker._getRawRuntimeId(targetPos.x, targetPos.y, targetPos.z) || 0)
        : 0

      // TERBUKTI LIVE DI DONUTSMP (GeyserMC 1.26.60):
      // Pasang block WAJIB pakai standalone `inventory_transaction` (`item_use` / `click_block`)
      // dengan `has_stack_id: false` dan `client_prediction: 'failure'` (sama seperti openContainer).
      const sendGapMs = Date.now() - (this._lastBlockActionAt || 0)
      console.log(`[placeBlockAt SEND] placed=(${placedPos.x},${placedPos.y},${placedPos.z}) ref=(${targetPos.x},${targetPos.y},${targetPos.z}) f=${face} gapMs=${sendGapMs} feetY=${(this.position.y - EYE_HEIGHT).toFixed(2)} velY=${this._velY.toFixed(2)} onG=${this.onGround} pitch=${this.pitch.toFixed(1)} refRid=${refRid} cnt=${heldSlotItem?.count} sid=${heldSlotItem?.stack_id ?? 0}`)
      this._pendingPlaceLog = true
      this._lastBlockActionAt = Date.now()
      try {
        this.client.queue('inventory_transaction', {
          transaction: {
            legacy: { legacy_request_id: 0 },
            transaction_type: 'item_use',
            actions: [],
            transaction_data: {
              action_type: 'click_block',
              trigger_type: 'player_input',
              block_position: targetPos,
              face,
              hotbar_slot: slot,
              hand: 'main_hand',
              held_item: txHeld,
              player_pos: this.position,
              click_pos: clickPos,
              block_runtime_id: refRid,
              client_prediction: 'failure',
              client_cooldown_state: 'off'
            }
          }
        })
      } catch (err) {
        console.warn('[placeBlockAt] queue error:', err.message)
      }

      try {
        this.client.queue('animate', {
          action_id: 'swing_arm',
          runtime_entity_id: this.runtimeId || 0n,
          data: 0,
          has_swing_source: false
        })
      } catch (_) {}
    })
  }

  /**
   * Fast-path khusus menyedot cairan (lava/water) dengan empty bucket.
   * Jauh lebih cepat dari placeBlockAt() karena tanpa cooldown 1850ms block-placing & langsung
   * resolve begitu jumlah lava_bucket di inventory bertambah (~60-150ms vs ~3500ms).
   */
  async scoopFluidAt (targetPos, hotbarSlot = this.selectedHotbarSlot, timeoutMs = 650, minGapMs = 260) {
    if (!this.client || this.status !== 'spawned' || !this._warmedUp()) return false
    const slot = Number(hotbarSlot)
    const heldSlotItem = this.inventory[slot]
    if (isEmptyItem(heldSlotItem)) return false
    const heldName = (this._simplifySlot(heldSlotItem)?.name || '').toLowerCase()
    if (heldName !== 'bucket') return false

    const pos = { x: Math.floor(targetPos.x), y: Math.floor(targetPos.y), z: Math.floor(targetPos.z) }
    if (this.autoWalk) this.cancelGoto()

    const prevYaw = this.yaw
    const prevPitch = this.pitch
    this.lookAt(pos.x + 0.5, pos.y + 0.85, pos.z + 0.5)
    const dYaw = Math.abs((((this.yaw - prevYaw) + 540) % 360) - 180)
    const dPitch = Math.abs(this.pitch - prevPitch)
    // Tunggu 2-3 tick player_auth_input (135ms) agar sudut pandang (yaw, pitch) terbaru
    // pasti sudah diterima GeyserMC/Paper sebelum raycast BucketItem.use() dijalankan server!
    if (dYaw > 2 || dPitch > 2) {
      await new Promise(r => setTimeout(r, 135))
      if (!this.client || this.status !== 'spawned') return false
    }

    const sinceLast = Date.now() - (this._lastFluidScoopAt || 0)
    if (sinceLast < minGapMs) {
      await new Promise(r => setTimeout(r, minGapMs - sinceLast))
      if (!this.client || this.status !== 'spawned') return false
    }

    const countInv = () => {
      let lava = 0
      let empty = 0
      for (let i = 0; i < 36; i++) {
        const nm = (this._simplifySlot(this.inventory[i])?.name || '').toLowerCase()
        if (nm === 'lava_bucket') lava += (this.inventory[i]?.count || 1)
        else if (nm === 'bucket') empty += (this.inventory[i]?.count || 1)
      }
      return { lava, empty }
    }

    const before = countInv()
    if (before.empty <= 0) return false

    const freshHeld = this.inventory[slot]
    if (isEmptyItem(freshHeld)) return false
    const txHeld = toTransactionItem(freshHeld)
    const refRid = this.worldTracker ? (this.worldTracker._getRawRuntimeId(pos.x, pos.y, pos.z) || 0) : 0

    // Pastikan blok target benar-benar masih sumber lava (bukan flowing_lava / air)
    if (this.worldTracker && !this.worldTracker.isLavaSource(pos.x, pos.y, pos.z)) {
      return false
    }

    this._lastFluidScoopAt = Date.now()
    // Sesuai GeyserMC BedrockInventoryTransactionTranslator (case 0):
    // click_air diabaikan untuk bucket, hanya click_block pada blok cairan yang memanggil useItem()!
    try {
      this.client.queue('inventory_transaction', {
        transaction: {
          legacy: { legacy_request_id: 0 },
          transaction_type: 'item_use',
          actions: [],
          transaction_data: {
            action_type: 'click_block',
            trigger_type: 'player_input',
            block_position: pos,
            face: 1,
            hotbar_slot: slot,
            hand: 'main_hand',
            held_item: txHeld,
            player_pos: this.position,
            click_pos: { x: 0.5, y: 0.85, z: 0.5 },
            block_runtime_id: refRid,
            client_prediction: 'failure',
            client_cooldown_state: 'off'
          }
        }
      })
      this.client.queue('animate', {
        action_id: 'swing_arm',
        runtime_entity_id: this.runtimeId || 0n,
        data: 0,
        has_swing_source: false
      })
    } catch (_) {
      return false
    }

    const deadline = Date.now() + Math.max(250, timeoutMs)
    while (this.client && this.status === 'spawned' && Date.now() < deadline) {
      const nowC = countInv()
      if (nowC.lava > before.lava || nowC.empty < before.empty) return true
      await new Promise(r => setTimeout(r, 35))
    }
    const finalC = countInv()
    return finalC.lava > before.lava || finalC.empty < before.empty
  }

  /**
   * Klik kanan block yang sudah ada (mis. ubah delay repeater, mode comparator, buka fence_gate, flip lever).
   */
  async interactBlockAt (pos, face = 1, clickPos = { x: 0.5, y: 1.0, z: 0.5 }, hotbarSlot = this.selectedHotbarSlot) {
    if (!this.client || this.status !== 'spawned' || !this._warmedUp()) return false
    const slot = Number(hotbarSlot)
    const heldSlotItem = this.inventory[slot]
    const targetPos = { x: Math.floor(pos.x), y: Math.floor(pos.y), z: Math.floor(pos.z) }
    const txHeld = toTransactionItem(heldSlotItem)
    const refRid = this.worldTracker
      ? (this.worldTracker._getRawRuntimeId(targetPos.x, targetPos.y, targetPos.z) || 0)
      : 0
    try {
      this.client.queue('inventory_transaction', {
        transaction: {
          legacy: { legacy_request_id: 0 },
          transaction_type: 'item_use',
          actions: [],
          transaction_data: {
            action_type: 'click_block',
            trigger_type: 'player_input',
            block_position: targetPos,
            face,
            hotbar_slot: slot,
            hand: 'main_hand',
            held_item: txHeld,
            player_pos: this.position,
            click_pos: clickPos,
            block_runtime_id: refRid,
            client_prediction: 'failure',
            client_cooldown_state: 'off'
          }
        }
      })
      this.client.queue('animate', {
        action_id: 'swing_arm',
        runtime_entity_id: this.runtimeId || 0n,
        data: 0,
        has_swing_source: false
      })
      return true
    } catch (_) {
      return false
    }
  }

  /**
   * Waterlog sebuah block (mis. pale_oak_leaves) menggunakan water_bucket di slot hotbar aktif.
   * Mengonfirmasi keberhasilan ketika water_bucket di slot berubah menjadi empty bucket.
   */
  async waterlogBlockAt (pos, face = 1, clickPos = { x: 0.5, y: 0.85, z: 0.5 }, hotbarSlot = this.selectedHotbarSlot, timeoutMs = 1200) {
    if (!this.client || this.status !== 'spawned' || !this._warmedUp()) return false
    const slot = Number(hotbarSlot)
    const heldSlotItem = this.inventory[slot]
    const heldName = (this._simplifySlot(heldSlotItem)?.name || '').toLowerCase()
    if (heldName !== 'water_bucket') return false

    const targetPos = { x: Math.floor(pos.x), y: Math.floor(pos.y), z: Math.floor(pos.z) }
    if (this.autoWalk) this.cancelGoto()
    this.lookAt(targetPos.x + (clickPos?.x ?? 0.5), targetPos.y + (clickPos?.y ?? 0.85), targetPos.z + (clickPos?.z ?? 0.5))

    const sinceLast = Date.now() - (this._lastBlockActionAt || 0)
    if (sinceLast < 1850) {
      await new Promise(r => setTimeout(r, 1850 - sinceLast))
      if (!this.client || this.status !== 'spawned') return false
    }
    this.lookAt(targetPos.x + (clickPos?.x ?? 0.5), targetPos.y + (clickPos?.y ?? 0.85), targetPos.z + (clickPos?.z ?? 0.5))
    await new Promise(r => setTimeout(r, 110))
    if (!this.client || this.status !== 'spawned') return false

    const txHeld = toTransactionItem(heldSlotItem)
    const refRid = this.worldTracker
      ? (this.worldTracker._getRawRuntimeId(targetPos.x, targetPos.y, targetPos.z) || 0)
      : 0

    this._lastBlockActionAt = Date.now()
    try {
      this.client.queue('inventory_transaction', {
        transaction: {
          legacy: { legacy_request_id: 0 },
          transaction_type: 'item_use',
          actions: [],
          transaction_data: {
            action_type: 'click_block',
            trigger_type: 'player_input',
            block_position: targetPos,
            face,
            hotbar_slot: slot,
            hand: 'main_hand',
            held_item: txHeld,
            player_pos: this.position,
            click_pos: clickPos,
            block_runtime_id: refRid,
            client_prediction: 'failure',
            client_cooldown_state: 'off'
          }
        }
      })
      this.client.queue('animate', {
        action_id: 'swing_arm',
        runtime_entity_id: this.runtimeId || 0n,
        data: 0,
        has_swing_source: false
      })
    } catch (_) {
      return false
    }

    const start = Date.now()
    while (Date.now() - start < timeoutMs) {
      await new Promise(r => setTimeout(r, 120))
      const afterName = (this._simplifySlot(this.inventory[slot])?.name || '').toLowerCase()
      if (afterName === 'bucket' || afterName !== 'water_bucket') return true
    }
    return false
  }

  _isAirOrLiquidBlock (name, isAirFlag = false) {
    if (isAirFlag) return true
    const clean = String(name || '').toLowerCase().replace(/^minecraft:/, '')
    return clean === 'air' || clean === 'cave_air' || clean === 'void_air' || /^(flowing_)?(water|lava)$/.test(clean)
  }

  /**
   * Pilih sisi block yang paling terbuka & terlihat dari posisi mata bot saat ini.
   * Mencegah GrimAC menolak click/break karena menembus block tetangga (mis. deretan shulker atau daun di atas dirt).
   */
  _pickOpenFaceForPos (targetPos, preferHorizontal = true, preferredFace = null) {
    const dirs = [
      { face: 0, dx: 0, dy: -1, dz: 0, click: { x: 0.5, y: 0.0, z: 0.5 } },
      { face: 1, dx: 0, dy: 1, dz: 0, click: { x: 0.5, y: 1.0, z: 0.5 } },
      { face: 2, dx: 0, dy: 0, dz: -1, click: { x: 0.5, y: 0.5, z: 0.0 } },
      { face: 3, dx: 0, dy: 0, dz: 1, click: { x: 0.5, y: 0.5, z: 1.0 } },
      { face: 4, dx: -1, dy: 0, dz: 0, click: { x: 0.0, y: 0.5, z: 0.5 } },
      { face: 5, dx: 1, dy: 0, dz: 0, click: { x: 1.0, y: 0.5, z: 0.5 } }
    ]
    const wt = this.worldTracker
    const p = this.position
    const cx = targetPos.x + 0.5
    const cy = targetPos.y + 0.5
    const cz = targetPos.z + 0.5

    let best = null
    let bestScore = -Infinity

    for (const d of dirs) {
      // Cek geometri apakah mata bot berada di sisi luar face ini
      let dot = 0
      if (p) {
        const vx = p.x - cx
        const vy = p.y - cy
        const vz = p.z - cz
        dot = vx * d.dx + vy * d.dy + vz * d.dz
        if (dot <= 0.05) continue // back-face tidak mungkin terlihat!
      }

      const nb = wt ? wt.getBlock(targetPos.x + d.dx, targetPos.y + d.dy, targetPos.z + d.dz) : null
      const blocked = nb && nb.loaded && !nb.isAir && nb.isSolid
      let score = dot * 10
      if (blocked) score -= 1000
      if (preferHorizontal && d.face >= 2 && dot >= 0.45) score += 25
      if (preferredFace === d.face && !blocked) score += 8
      if (score > bestScore) {
        bestScore = score
        best = { face: d.face, clickPos: d.click }
      }
    }

    if (best) return best
    return { face: 1, clickPos: { x: 0.5, y: 1.0, z: 0.5 } }
  }

  /**
   * Estimasi lama waktu break block (ms) berdasarkan jenis block & tool yang dipegang di hotbar.
   */
  _estimateBreakParams (blockName) {
    const n = String(blockName || '').toLowerCase().replace(/^minecraft:/, '')
    if (/leaves|slime|tnt|torch|wire|redstone|tripwire|flower|grass|carpet|snow_layer|button|lever|repeater|comparator|glass/.test(n)) {
      return { durationMs: 550, timeoutMs: 3800, tool: null }
    }
    if (/dirt|sand|gravel|clay|soul_sand|farmland|grass_block/.test(n)) {
      return { durationMs: 1050, timeoutMs: 7000, tool: 'shovel' }
    }
    if (/wood|log|planks|fence|gate|chest|barrel|door|trapdoor|crafting/.test(n)) {
      return { durationMs: 3600, timeoutMs: 12000, tool: 'axe' }
    }
    if (/stone|cobble|deepslate|brick|concrete|obsidian|iron|gold|diamond|piston|dropper|dispenser|observer|furnace|hopper|shulker/.test(n)) {
      return { durationMs: 2800, timeoutMs: 18000, tool: 'pickaxe' }
    }
    return { durationMs: 1400, timeoutMs: 7000, tool: null }
  }

  /**
   * Pecahkan block di koordinat (x, y, z) dengan urutan block_action valid Bedrock/Geyser:
   * lookAt(openFace) -> tunggu 3 tick -> start_break -> continue_break + swing -> predict_break
   * setelah durasi Java server penuh, lalu verifikasi 450ms agar anti-cheat/Paper tidak me-revert!
   */
  async breakBlockAt (x, y, z, face = null, breakDurationMs = null, timeoutMs = null, options = {}) {
    if (!this.client || this.status !== 'spawned') return false
    if (!this._warmedUp()) return false

    const pos = { x: Math.floor(x), y: Math.floor(y), z: Math.floor(z) }
    const cur = this.worldTracker ? this.worldTracker.getBlock(pos.x, pos.y, pos.z) : null
    if (this.position) {
      const reachDist = dist3(this.position, { x: pos.x + 0.5, y: pos.y + 0.5, z: pos.z + 0.5 })
      if (reachDist > 4.5) {
        console.log(`[breakBlockAt] out of reach (${pos.x},${pos.y},${pos.z}) dist=${reachDist.toFixed(2)} botPos=(${this.position.x.toFixed(2)},${this.position.y.toFixed(2)},${this.position.z.toFixed(2)})`)
        return false
      }
    }
    console.log(`[breakBlockAt] start (${pos.x},${pos.y},${pos.z}) curLoaded=${cur?.loaded} curName=${cur?.name} isAir=${cur?.isAir} onGround=${this.onGround} botPos=(${this.position?.x?.toFixed(2)},${this.position?.y?.toFixed(2)},${this.position?.z?.toFixed(2)})`)
    if (cur && cur.loaded && cur.isAir) return true

    if (this._breakWaiter) {
      if (this._breakWaiter.cleanup) this._breakWaiter.cleanup()
      this._breakWaiter.resolve(false)
      this._breakWaiter = null
    }

    const est = this._estimateBreakParams(cur?.name)
    let useDuration = breakDurationMs != null ? Number(breakDurationMs) : est.durationMs
    let useTimeout = timeoutMs != null ? Number(timeoutMs) : est.timeoutMs

    // Jika di tas (hotbar 0-8 maupun inventory 9-35) ada tool yang cocok (shovel untuk dirt, pickaxe untuk stone/cobble, axe untuk kayu),
    // otomatis pindahkan ke hotbar (jika masih di tas utama) dan pegang tool tier terbaik!
    if (est.tool) {
      const toolTier = (nm) => {
        if (nm.includes('netherite')) return 6
        if (nm.includes('diamond')) return 5
        if (nm.includes('golden') || nm.includes('gold')) return 4
        if (nm.includes('iron')) return 3
        if (nm.includes('stone')) return 2
        if (nm.includes('wooden') || nm.includes('wood')) return 1
        return 0
      }
      let bestSlot = -1
      let bestScore = -1
      let bestName = ''
      for (let idx = 0; idx < 36; idx++) {
        const it = this.inventory[idx]
        if (isEmptyItem(it)) continue
        const name = (this._simplifySlot(it)?.name || '').toLowerCase()
        if (!name.includes(est.tool)) continue
        const score = toolTier(name) * 10 + (idx < 9 ? 1 : 0)
        if (score > bestScore) {
          bestScore = score
          bestSlot = idx
          bestName = name
        }
      }
      if (bestSlot !== -1) {
        let hbSlot = bestSlot
        if (bestSlot >= 9) {
          // Cari slot hotbar kosong dulu, lalu slot non-protected (prioritaskan slot bucket kosong / slot paling kanan)
          let targetHb = -1
          for (let i = 0; i < 9; i++) {
            if (isEmptyItem(this.inventory[i])) { targetHb = i; break }
          }
          if (targetHb === -1) {
            for (let i = 8; i >= 0; i--) {
              const nm = (this._simplifySlot(this.inventory[i])?.name || '').toLowerCase()
              if (nm === 'bucket') { targetHb = i; break }
            }
          }
          if (targetHb === -1) {
            for (let i = 8; i >= 0; i--) {
              if (!this._isProtectedItem(this.inventory[i])) { targetHb = i; break }
            }
          }
          if (targetHb === -1) targetHb = 8
          const swapped = await this.swapSlots(bestSlot, targetHb)
          await new Promise(r => setTimeout(r, 160))
          if (swapped) hbSlot = targetHb
        }
        if (hbSlot >= 0 && hbSlot < 9) {
          this.selectHotbarSlot(hbSlot)
          if (breakDurationMs == null) {
            if (est.tool === 'shovel' && /netherite|diamond|gold/.test(bestName)) {
              useDuration = 220
            } else {
              useDuration = Math.max(300, Math.round(useDuration * 0.5))
            }
          }
          await new Promise(r => setTimeout(r, 120))
        }
      } else if (breakDurationMs == null && est.tool === 'pickaxe') {
        useDuration = 10500
        useTimeout = Math.max(useTimeout, 22000)
      }
    }

    // Pilih sisi TERBUKA yang menghadap bot agar tidak menabrak block di atas/sampingnya!
    const picked = this._pickOpenFaceForPos(pos, false, face)
    const useFace = picked.face
    const clickPos = picked.clickPos

    // Arahkan crosshair TEPAT ke tengah face terbuka & tunggu 3 tick agar diterima GrimAC sebelum start_break!
    this.lookAt(pos.x + clickPos.x, pos.y + clickPos.y, pos.z + clickPos.z)
    if (options.lockPitchZero) this.pitch = 0
    await new Promise(r => setTimeout(r, 160))
    if (!this.client || this.status !== 'spawned') return false

    const swing = () => {
      try {
        if (!this.client || this.status !== 'spawned') return
        this.client.queue('animate', {
          action_id: 'swing_arm',
          runtime_entity_id: this.runtimeId || 0n,
          data: 0,
          has_swing_source: false
        })
      } catch (_) {}
    }

    return new Promise(resolve => {
      let predictTimer = null
      let retryTimer = null
      let settleTimer = null
      let swingTimer = null
      let timeoutTimer = null
      let settled = false
      let deadline = Date.now() + useTimeout
      let cycleStartedAt = Date.now()
      let lastWaitMs = useDuration

      const clearTimers = () => {
        if (predictTimer) { clearTimeout(predictTimer); predictTimer = null }
        if (retryTimer) { clearInterval(retryTimer); retryTimer = null }
        if (settleTimer) { clearTimeout(settleTimer); settleTimer = null }
        if (swingTimer) { clearInterval(swingTimer); swingTimer = null }
        if (timeoutTimer) { clearTimeout(timeoutTimer); timeoutTimer = null }
      }

      const finish = (ok) => {
        if (settled) return
        settled = true
        clearTimers()
        if (this._breakWaiter === bw) this._breakWaiter = null
        if (this._breaking) this._breakFinishAction = 'abort_break'
        else {
          this._breakPos = null
          this._breakFinishAction = null
        }
        this._lastBlockActionAt = Date.now()
        resolve(ok)
      }

      const schedulePredict = (delayMs) => {
        if (predictTimer) { clearTimeout(predictTimer); predictTimer = null }
        if (retryTimer) { clearInterval(retryTimer); retryTimer = null }
        predictTimer = setTimeout(() => {
          if (settled || bw.waitingSettle) return
          if (this._breaking && this._breakPos && this._breakPos.x === pos.x && this._breakPos.y === pos.y && this._breakPos.z === pos.z) {
            this._breakFinishAction = 'predict_break'
          }
          retryTimer = setInterval(() => {
            if (settled || bw.waitingSettle) return
            if (this._breaking && this._breakPos && this._breakPos.x === pos.x && this._breakPos.y === pos.y && this._breakPos.z === pos.z) {
              this._breakFinishAction = 'predict_break'
            }
          }, 450)
        }, Math.max(60, delayMs))
      }

      const armTimeout = () => {
        if (timeoutTimer) clearTimeout(timeoutTimer)
        const rem = Math.max(200, deadline - Date.now())
        timeoutTimer = setTimeout(() => {
          const check = this.worldTracker ? this.worldTracker.getBlock(pos.x, pos.y, pos.z) : null
          const isGone = Boolean(check && check.loaded && this._isAirOrLiquidBlock(check.name, check.isAir))
          console.log(`[breakBlockAt] timeout (${pos.x},${pos.y},${pos.z}) isGone=${isGone}`)
          finish(isGone)
        }, rem)
      }

      const startCycle = (waitMs) => {
        if (settled) return
        if (predictTimer) { clearTimeout(predictTimer); predictTimer = null }
        if (retryTimer) { clearInterval(retryTimer); retryTimer = null }
        if (settleTimer) { clearTimeout(settleTimer); settleTimer = null }
        if (swingTimer) { clearInterval(swingTimer); swingTimer = null }

        bw.waitingSettle = false
        bw.adjustedByRate = false
        cycleStartedAt = Date.now()
        lastWaitMs = waitMs

        this.lookAt(pos.x + clickPos.x, pos.y + clickPos.y, pos.z + clickPos.z)
        if (options.lockPitchZero) this.pitch = 0
        this._breakPos = pos
        this._breakFace = useFace
        this._breaking = true
        this._breakFirstTick = true
        this._breakFinishAction = null

        swing()
        swingTimer = setInterval(() => {
          if (!this._breaking || bw.waitingSettle) return
          this.lookAt(pos.x + clickPos.x, pos.y + clickPos.y, pos.z + clickPos.z)
          if (options.lockPitchZero) this.pitch = 0
          swing()
        }, 240)

        schedulePredict(waitMs)
      }

      const bw = {
        pos,
        resolve: finish,
        waitingSettle: false,
        adjustedByRate: false,
        cleanup: () => {
          settled = true
          clearTimers()
          this._breaking = false
          this._breakPos = null
          this._breakFinishAction = null
        },
        onServerBreakRate: (exactMs) => {
          if (settled || bw.waitingSettle || bw.adjustedByRate) return
          // Pastikan progress Java server penuh (>= 1.2x + 180ms) sebelum predict_break mengirim FINISH_DIGGING!
          const safeTargetMs = Math.ceil(exactMs * 1.2) + 180
          const elapsed = Date.now() - cycleStartedAt
          if (safeTargetMs > lastWaitMs || (breakDurationMs == null && Math.abs(safeTargetMs - lastWaitMs) > 250)) {
            bw.adjustedByServerRate = true
            bw.adjustedByRate = true
            lastWaitMs = safeTargetMs
            const neededTotalMs = cycleStartedAt + safeTargetMs + 3500
            const maxDeadline = Date.now() + Math.max(useTimeout, 24000)
            if (neededTotalMs > deadline) {
              deadline = Math.min(maxDeadline, neededTotalMs)
              armTimeout()
            }
            const remWait = Math.max(80, safeTargetMs - elapsed)
            console.log(`[breakBlockAt] adjust predict wait from rate: safeTargetMs=${safeTargetMs} remWait=${remWait}ms`)
            schedulePredict(remWait)
          }
        },
        enterSettle: () => {
          if (settled || bw.waitingSettle) return
          bw.waitingSettle = true
          if (predictTimer) { clearTimeout(predictTimer); predictTimer = null }
          if (retryTimer) { clearInterval(retryTimer); retryTimer = null }
          if (swingTimer) { clearInterval(swingTimer); swingTimer = null }
          this._breaking = false
          this._breakPos = null
          this._breakFinishAction = null
          settleTimer = setTimeout(() => {
            settleTimer = null
            if (settled) return
            const check = this.worldTracker ? this.worldTracker.getBlock(pos.x, pos.y, pos.z) : null
            if (check && check.loaded && !this._isAirOrLiquidBlock(check.name, check.isAir)) {
              bw.onServerRevert(check.name)
            } else {
              console.log(`[breakBlockAt] CONFIRMED GONE after settle (${pos.x},${pos.y},${pos.z}) cur=${check?.name}`)
              finish(true)
            }
          }, 450)
        },
        onServerRevert: (bName) => {
          if (settled) return
          if (settleTimer) { clearTimeout(settleTimer); settleTimer = null }
          bw.waitingSettle = false
          const rem = deadline - Date.now()
          console.log(`[breakBlockAt] server REVERTED (${pos.x},${pos.y},${pos.z}) -> ${bName}, remaining=${rem}ms`)
          if (rem < 600) {
            finish(false)
            return
          }
          const nextWait = Math.min(Math.max(400, rem - 500), Math.round(lastWaitMs * 1.35) + 200)
          startCycle(nextWait)
        }
      }

      this._breakWaiter = bw
      armTimeout()
      startCycle(useDuration)
    })
  }

  _pickContainerClickFace (targetPos) {
    return this._pickOpenFaceForPos(targetPos, true, null)
  }

  async openContainerAsync (x, y, z, timeoutMs = 4000) {
    if (!this.client || this.status !== 'spawned') return false
    if (this.autoWalk) {
      this.autoWalk = null
      this._walkPath = []
      this._finishWalk(false)
    }
    if (this.container.open) await this.closeContainerAsync()
    if (this.moveState.sneak) this.moveState.sneak = false
    const targetPos = { x: Math.floor(x), y: Math.floor(y != null ? y : this.position.y), z: Math.floor(z) }

    for (let attempt = 0; attempt < 3; attempt++) {
      const { clickPos } = this._pickContainerClickFace(targetPos)
      // Micro-nudge rotasi sebelum bidik tepat ke sisi terbuka agar GeyserMC selalu mengirim
      // MovePlayerRot segar ke Paper/GrimAC setelah container_close sebelumnya!
      this.turn(1.5, 0)
      await new Promise(r => setTimeout(r, 140))
      this.lookAt(targetPos.x + clickPos.x, targetPos.y + clickPos.y, targetPos.z + clickPos.z)
      await new Promise(r => setTimeout(r, 220))
      this._containerContentReady = false
      this._containerContentCache.clear()
      this.openContainer(targetPos.x, targetPos.y, targetPos.z)
      const opened = await this._waitForContainerOpen(attempt === 0 ? Math.min(timeoutMs, 2400) : timeoutMs)
      if (opened) {
        // Tunggu paket inventory_content segar (agar stack_id & jumlah slot 100% terbaru!)
        const startWait = Date.now()
        while ((!this._containerContentReady || !this.container.slots || this.container.slots.length === 0) && Date.now() - startWait < 1200) {
          await new Promise(r => setTimeout(r, 60))
        }
        if (this.container.open && this.container.slots && this.container.slots.length > 0) {
          return true
        }
        await this.closeContainerAsync()
      }
      await new Promise(r => setTimeout(r, 280))
    }
    return false
  }

  async closeContainerAsync () {
    this.closeContainer()
    await new Promise(r => setTimeout(r, 250))
  }

  async transferItemToContainer (invSlot, chestSlot, count) {
    if (!this.client || this.status !== 'spawned' || !this.container.open) return false
    const item = this.inventory[invSlot]
    const prevDst = this.container.slots[chestSlot]
    if (isEmptyItem(item)) return false

    const moveCount = Math.min(count || item.count || 1, item.count || 1)
    const targetContId = this.container.windowType === 'shulker' ? 'shulker' : 'container'

    // Update lokal sementara agar item_stack_response ok langsung menulis item_stack_id baru dari server
    this.container.slots[chestSlot] = { ...item, count: moveCount }
    if ((item.count || 1) <= moveCount) this.inventory[invSlot] = EMPTY_ITEM
    else this.inventory[invSlot] = { ...item, count: (item.count || 1) - moveCount }

    const ok = await this._sendContainerTransfer('hotbar_and_inventory', invSlot, targetContId, chestSlot, moveCount, item, prevDst)
    this._lastWithdrawAt = Date.now()
    if (ok) return true

    // Rollback jika ditolak server
    this.inventory[invSlot] = item
    this.container.slots[chestSlot] = prevDst
    return false
  }

  async takeItemFromContainer (chestSlot, invSlot, count) {
    if (!this.client || this.status !== 'spawned' || !this.container.open) return false
    const item = this.container.slots[chestSlot]
    const prevDst = this.inventory[invSlot]
    if (isEmptyItem(item)) return false

    // DonutSMP membatasi jeda antar-withdraw (~2.2-2.5 detik) baik setelah buka shulker maupun deposit;
    // menunggu sisa cooldown mencegah spam error item_stack_response & gagal ambil primaryItem.
    const elapsed = Date.now() - (this._lastWithdrawAt || 0)
    if (elapsed < 2350) {
      await new Promise(r => setTimeout(r, 2350 - elapsed))
      if (!this.client || this.status !== 'spawned' || !this.container.open) return false
    }

    const curItem = this.container.slots[chestSlot]
    if (isEmptyItem(curItem)) return false
    const moveCount = Math.min(count || curItem.count || 1, curItem.count || 1)
    const srcContId = this.container.windowType === 'shulker' ? 'shulker' : 'container'

    this.inventory[invSlot] = { ...curItem, count: moveCount }
    if ((curItem.count || 1) <= moveCount) this.container.slots[chestSlot] = EMPTY_ITEM
    else this.container.slots[chestSlot] = { ...curItem, count: (curItem.count || 1) - moveCount }

    const ok = await this._sendContainerTransfer(srcContId, chestSlot, 'hotbar_and_inventory', invSlot, moveCount, curItem, prevDst)
    this._lastWithdrawAt = Date.now()
    if (ok) return true

    this.inventory[invSlot] = prevDst
    this.container.slots[chestSlot] = curItem
    return false
  }

  _sendContainerTransfer (srcContainerId, srcSlot, dstContainerId, dstSlot, moveCount, srcItem, dstItem) {
    const reqId = ++this._stackRequestId
    const srcStackId = stackIdOf(srcItem)
    const dstStackId = stackIdOf(dstItem)

    return new Promise(resolve => {
      const timeout = setTimeout(() => {
        if (this._pendingStackRequests.has(reqId)) {
          this._pendingStackRequests.delete(reqId)
          resolve(true)
        }
      }, 2000)

      this._pendingStackRequests.set(reqId, {
        desc: `Transfer ${srcContainerId}#${srcSlot}(sid=${srcStackId}) -> ${dstContainerId}#${dstSlot}(sid=${dstStackId})`,
        at: Date.now(),
        timeout,
        resolve,
        silent: true
      })

      try {
        this.client.queue('item_stack_request', {
          requests: [{
            request_id: reqId,
            actions: [{
              type_id: 'take',
              legacy_type_id: 0,
              count: moveCount,
              source: {
                slot_type: { container_id: srcContainerId, dynamic_container_id: null },
                slot: srcSlot,
                stack_id: srcStackId
              },
              destination: {
                slot_type: { container_id: dstContainerId, dynamic_container_id: null },
                slot: dstSlot,
                stack_id: dstStackId
              }
            }],
            custom_names: [],
            cause: 0
          }]
        })
      } catch (_) {
        clearTimeout(timeout)
        this._pendingStackRequests.delete(reqId)
        resolve(false)
      }
    })
  }

  async _waitCommandCooldown (minGapMs = 1700) {
    const now = Date.now()
    const elapsed = now - (this._lastCommandAt || 0)
    if (elapsed < minGapMs) {
      await new Promise(r => setTimeout(r, minGapMs - elapsed))
    }
  }

  chatSend (message) {
    if (!this.client || !message) return
    try {
      if (message.startsWith('/')) {
        this._lastCommandAt = Date.now()
        this.client.write('command_request', {
          command: message,
          origin: {
            type: 'player',
            uuid: (this.client.profile && this.client.profile.uuid) || crypto.randomUUID(),
            request_id: '',
            player_entity_id: 0n
          },
          internal: false,
          version: 'latest'
        })
      } else {
        this.client.queue('text', {
          type: 'chat',
          category: 'authored',
          needs_translation: false,
          source_name: this.config.username || 'ISANC',
          xuid: '',
          platform_chat_id: '',
          has_filtered_message: false,
          message
        })
      }
      this.pushChat({ system: false, source: this.config.username, message, self: true })
    } catch (err) {
      this.pushChat({ system: true, message: 'Gagal kirim chat: ' + err.message })
    }
  }

  _findNearestEntity () {
    let nearest = null
    let nearestDist = Infinity
    for (const [k, ent] of this.entities) {
      if (!ent || !ent.position) continue
      const d = dist3(this.position, ent.position)
      if (d < nearestDist && d <= ATTACK_RANGE) {
        nearest = { key: k, id: ent.runtimeId ?? BigInt(k), ...ent }
        nearestDist = d
      }
    }
    return nearest
  }

  // Tombol "PUKUL": kalau ada entity/mob dalam jangkauan -> serang langsung
  // (inventory_transaction / item_use_on_entity). Kalau tidak ada -> mulai
  // "menahan klik kiri" ke block di depan selama BREAK_BURST_MS lewat
  // block_action di player_auth_input (server yang tentukan kapan block
  // itu benar-benar pecah, tergantung hardness block & tool).
  // Pasang "pengintai" konfirmasi dari server buat satu aksi pecah/taruh
  // block (lihat listener 'update_block' di connect()). Kalau nggak ada
  // update_block yang cocok sebelum timeout, kasih tau jujur kemungkinan
  // ditolak - daripada bot cuma diam tanpa kepastian ke user.
  _watchBlockAction (kind, pos, timeoutMs) {
    clearTimeout(this._pendingBlockTimeout)
    const pending = { kind, pos, at: Date.now() }
    this._pendingBlockAction = pending
    this._pendingBlockTimeout = setTimeout(() => {
      if (this._pendingBlockAction === pending) {
        this.pushChat({
          system: true,
          message: 'Belum ada konfirmasi dari server dalam ' + Math.round(timeoutMs / 1000) +
            ' detik buat ' + kind + ' block - kemungkinan ditolak (anti-cheat, block kelewat keras/jauh, atau memang gagal).'
        })
        this._pendingBlockAction = null
      }
    }, timeoutMs)
  }

  _raycastTargetBlock (maxDist = 4.2) {
    if (!this.position || !this.worldTracker) return null
    const yawRad = deg2rad(this.yaw)
    const pitchRad = deg2rad(this.pitch)
    const cosP = Math.cos(pitchRad)
    const dx = -Math.sin(yawRad) * cosP
    const dy = -Math.sin(pitchRad)
    const dz = Math.cos(yawRad) * cosP

    let lastAir = null
    for (let t = 0.2; t <= maxDist; t += 0.15) {
      const rx = Math.floor(this.position.x + dx * t)
      const ry = Math.floor(this.position.y + dy * t)
      const rz = Math.floor(this.position.z + dz * t)
      const blk = this.worldTracker.getBlock(rx, ry, rz)
      if (blk.loaded && !blk.isAir) {
        let face = 1
        if (lastAir) {
          const fx = lastAir.x - rx
          const fy = lastAir.y - ry
          const fz = lastAir.z - rz
          if (fy === 1) face = 1
          else if (fy === -1) face = 0
          else if (fz === -1) face = 2
          else if (fz === 1) face = 3
          else if (fx === -1) face = 4
          else if (fx === 1) face = 5
        }
        return { x: rx, y: ry, z: rz, face, name: blk.name }
      }
      lastAir = { x: rx, y: ry, z: rz }
    }
    return null
  }

  attack () {
    if (!this.client || this.status !== 'spawned') return
    if (!this._warmedUp()) { this._warmupChat('pukul'); return }

    try {
      this.client.queue('animate', {
        action_id: 'swing_arm',
        runtime_entity_id: this.runtimeId,
        data: 0,
        has_swing_source: false
      })
    } catch (_) {}

    const target = this._findNearestEntity()
    if (target) {
      try {
        this.client.queue('inventory_transaction', {
          transaction: {
            legacy: { legacy_request_id: 0 },
            transaction_type: 'item_use_on_entity',
            actions: [],
            transaction_data: {
              entity_runtime_id: target.id,
              action_type: 'attack',
              hotbar_slot: 0,
              held_item: EMPTY_ITEM_V4,
              player_pos: this.position,
              click_pos: { x: 0, y: 0, z: 0 }
            }
          }
        })
        this.pushChat({ system: true, message: 'Menyerang ' + (target.name || 'entity') })
      } catch (err) {
        this.pushChat({ system: true, message: 'Attack gagal (cek versi protokol): ' + err.message })
      }
      return
    }

    // Tidak ada entity -> cari block di depan crosshair (raycast), fallback ke block depan kaki / lantai
    if (this._breaking) return
    let targetBlk = this._raycastTargetBlock(4.2)
    if (!targetBlk && this.worldTracker) {
      const fwd = forwardVector(this.yaw)
      const fx = Math.floor(this.position.x + fwd.x)
      const feetY = Math.floor(this.position.y - 1.5)
      const fz = Math.floor(this.position.z + fwd.z)
      for (const cy of [feetY + 1, feetY, feetY - 1]) {
        const b = this.worldTracker.getBlock(fx, cy, fz)
        if (b.loaded && !b.isAir) {
          targetBlk = { x: fx, y: cy, z: fz, face: null, name: b.name }
          break
        }
      }
    }
    if (!targetBlk) {
      this.pushChat({ system: true, message: 'Tidak ada block padat di depan crosshair (hanya udara).' })
      return
    }

    this.pushChat({ system: true, message: `Mulai mecah ${targetBlk.name} di (${targetBlk.x}, ${targetBlk.y}, ${targetBlk.z})...` })
    this.breakBlockAt(targetBlk.x, targetBlk.y, targetBlk.z, targetBlk.face, null, null).then(ok => {
      this.pushChat({
        system: true,
        message: ok
          ? `Block ${targetBlk.name} di (${targetBlk.x}, ${targetBlk.y}, ${targetBlk.z}) berhasil dipecah!`
          : `Gagal memecah ${targetBlk.name} di (${targetBlk.x}, ${targetBlk.y}, ${targetBlk.z}) (mungkin keras/butuh tool atau ditolak server).`
      })
    })
  }

  placeBlock () {
    if (!this.client || this.status !== 'spawned') return
    if (!this._warmedUp()) { this._warmupChat('taruh block'); return }

    // BUG YANG DIPERBAIKI: sebelumnya held_item SELALU dikirim "tangan kosong"
    // (EMPTY_ITEM) apapun kondisinya - jadi tombol TARUH nggak akan PERNAH
    // berhasil naruh block sama sekali, wajar aja gagal, karena Minecraft
    // memang nggak bisa naruh block kalau tangan kosong (itu aturan game,
    // bukan bug protokol). Sekarang kita cek isi slot hotbar pertama beneran
    // (dilacak dari inventory_content/inventory_slot) sebelum kirim; kalau
    // kosong, kasih tau jujur daripada diam-diam gagal lagi.
    const heldSlotItem = this.inventory[this.selectedHotbarSlot]
    if (isEmptyItem(heldSlotItem)) {
      this.pushChat({
        system: true,
        message: 'Nggak bisa taruh block: slot hotbar pertama kosong (tangan kosong). Isi block dulu di slot 1 lewat game/inventory.'
      })
      return
    }

    const fwd = forwardVector(this.yaw)
    // Sama kayak fix di _breakPos: floor(y) - 1 (block tanah tepat di bawah
    // kaki) lebih konsisten daripada floor(y - 0.5), yang gampang nunjuk ke
    // udara di level kaki bot sendiri kalau Y ada pecahannya.
    const targetPos = {
      x: Math.floor(this.position.x + fwd.x),
      y: Math.floor(this.position.y - 1.5) - 1,
      z: Math.floor(this.position.z + fwd.z)
    }
    try {
      const txHeld = toTransactionItem(heldSlotItem)
      const refRid = this.worldTracker
        ? (this.worldTracker._getRawRuntimeId(targetPos.x, targetPos.y, targetPos.z) || 0)
        : 0
      this.client.queue('inventory_transaction', {
        transaction: {
          legacy: { legacy_request_id: 0 },
          transaction_type: 'item_use',
          actions: [],
          transaction_data: {
            action_type: 'click_block',
            trigger_type: 'player_input',
            block_position: targetPos,
            face: 1,
            hotbar_slot: this.selectedHotbarSlot,
            hand: 'main_hand',
            held_item: txHeld,
            player_pos: this.position,
            click_pos: { x: 0.5, y: 1, z: 0.5 },
            block_runtime_id: refRid,
            client_prediction: 'failure',
            client_cooldown_state: 'off'
          }
        }
      })
      try {
        this.client.queue('animate', {
          action_id: 'swing_arm',
          runtime_entity_id: this.runtimeId || 0n,
          data: 0,
          has_swing_source: false
        })
      } catch (_) {}
      this.pushChat({
        system: true,
        message: 'Coba taruh block di (' + targetPos.x + ', ' + targetPos.y + ', ' + targetPos.z +
          '). Posisi bot sekarang: (' + this.position.x.toFixed(2) + ', ' + this.position.y.toFixed(2) + ', ' + this.position.z.toFixed(2) + ').'
      })
      this._watchBlockAction('taruh', targetPos, ACTION_CONFIRM_TIMEOUT_MS)
    } catch (err) {
      this.pushChat({ system: true, message: 'Place block gagal (cek versi protokol): ' + err.message })
    }
  }

  // Tombol slot hotbar 1-9 di UI: pindahin slot yang lagi "dipegang" bot. Ini SATU-SATUNYA
  // cara client memberitahu server slot mana yang aktif (server_authoritative_inventory
  // nggak mengubah ini - player_hotbar tetap dipakai buat pilih slot walau nggak lagi
  // dipakai buat "link" slot ke tas seperti versi lama, lihat komentar di proto.yml).
  // Di-update optimis di sisi kita juga, karena server nggak selalu ngirim balik
  // player_hotbar buat konfirmasi kalau perubahannya sesuai ekspektasi.
  selectHotbarSlot (slot, force = false) {
    if (!this.client || this.status !== 'spawned') return
    const s = Number(slot)
    if (!Number.isInteger(s) || s < 0 || s > 8) {
      this.pushChat({ system: true, message: 'Slot hotbar harus angka 0-8 (tampilan UI 1-9).' })
      return
    }
    if (!force && this._hotbarSyncedWithServer && this.selectedHotbarSlot === s) return
    const heldItem = this.inventory[s]
    try {
      // PENTING: di Bedrock & GeyserMC (BedrockMobEquipmentTranslator), paket CLIENT -> SERVER
      // untuk ganti slot hotbar / item di tangan adalah `mob_equipment` dengan has_stack_id: false!
      const equipItem = toTransactionItem(heldItem)
      equipItem.has_stack_id = false
      delete equipItem.stack_id
      this.client.queue('mob_equipment', {
        runtime_entity_id: this.runtimeId || 0n,
        item: equipItem,
        slot: s,
        selected_slot: s,
        window_id: 'inventory'
      })
      this.selectedHotbarSlot = s
      this._hotbarSyncedWithServer = true
      const itemName = this._simplifySlot(heldItem)?.name || 'tangan kosong'
      this.pushChat({ system: true, message: `Pindah ke slot hotbar ${s + 1} (${itemName}).` })
    } catch (err) {
      this.pushChat({ system: true, message: 'Gagal pindah slot hotbar: ' + err.message })
    }
  }

  swapSlots (sourceSlot, destSlot, sourceContainer = 'hotbar_and_inventory', destContainer = 'hotbar_and_inventory') {
    if (!this.client || this.status !== 'spawned') return Promise.resolve(false)
    const normCont = (c) => (c === 'armor' || c === 'offhand' || c === 'container') ? c : 'hotbar_and_inventory'
    const srcCont = normCont(sourceContainer)
    const dstCont = normCont(destContainer)
    const src = Number(sourceSlot)
    const dst = Number(destSlot != null ? destSlot : this.selectedHotbarSlot)

    const isValidSlot = (c, s) => {
      if (!Number.isInteger(s)) return false
      if (c === 'armor') return s >= 0 && s < 4
      if (c === 'offhand') return s === 0
      if (c === 'container') return !!(this.container && this.container.open && s >= 0 && s < (this.container.slots?.length || 0))
      return s >= 0 && s < 36
    }
    if (!isValidSlot(srcCont, src) || !isValidSlot(dstCont, dst)) return Promise.resolve(false)
    if (srcCont === dstCont && src === dst) return Promise.resolve(true)

    const protoContId = (c) => {
      if (c !== 'container') return c
      const wt = String(this.container?.windowType || '').toLowerCase()
      if (wt === 'shulker_box' || wt === 'shulker') return 'shulker'
      return 'container'
    }
    const getSlotItem = (c, s) => {
      if (c === 'armor') return this.armor[s]
      if (c === 'offhand') return this.offhandItem
      if (c === 'container') return this.container.slots[s]
      return this.inventory[s]
    }
    const setSlotItem = (c, s, val) => {
      if (c === 'armor') this.armor[s] = val
      else if (c === 'offhand') this.offhandItem = val
      else if (c === 'container') {
        if (this.container && Array.isArray(this.container.slots)) this.container.slots[s] = val
        const cached = this._containerContentCache.get(this.container?.windowId)
        if (cached) cached[s] = val
      } else this.inventory[s] = val
    }

    const srcItem = getSlotItem(srcCont, src)
    const dstItem = getSlotItem(dstCont, dst)
    if (isEmptyItem(srcItem) && isEmptyItem(dstItem)) return Promise.resolve(false)

    const reqId = ++this._stackRequestId
    const srcEmpty = isEmptyItem(srcItem)
    const dstEmpty = isEmptyItem(dstItem)
    const action = (srcEmpty || dstEmpty)
      ? (() => {
          const fromCont = srcEmpty ? dstCont : srcCont
          const fromSlot = srcEmpty ? dst : src
          const toCont = srcEmpty ? srcCont : dstCont
          const toSlot = srcEmpty ? src : dst
          const movingItem = srcEmpty ? dstItem : srcItem
          return {
            type_id: 'take',
            legacy_type_id: 0,
            count: movingItem.count || 1,
            source: {
              slot_type: { container_id: protoContId(fromCont), dynamic_container_id: null },
              slot: fromSlot,
              stack_id: stackIdOf(movingItem)
            },
            destination: {
              slot_type: { container_id: protoContId(toCont), dynamic_container_id: null },
              slot: toSlot,
              stack_id: 0
            }
          }
        })()
      : {
          type_id: 'swap',
          legacy_type_id: 0,
          source: {
            slot_type: { container_id: protoContId(srcCont), dynamic_container_id: null },
            slot: src,
            stack_id: stackIdOf(srcItem)
          },
          destination: {
            slot_type: { container_id: protoContId(dstCont), dynamic_container_id: null },
            slot: dst,
            stack_id: stackIdOf(dstItem)
          }
        }

    const slotLabel = (c, s) => {
      if (c === 'armor') return ['Helm', 'Chest', 'Legs', 'Boots'][s] || `Armor#${s}`
      if (c === 'offhand') return 'Offhand'
      if (c === 'container') return `Chest#${s + 1}`
      return `slot ${s + 1}`
    }

    return new Promise(resolve => {
      const finish = (ok) => {
        if (!ok) {
          // Kembalikan state lokal jika server menolak swap/move
          setSlotItem(srcCont, src, srcItem)
          setSlotItem(dstCont, dst, dstItem)
        } else if ((dstCont === 'hotbar_and_inventory' && dst === this.selectedHotbarSlot) ||
                   (srcCont === 'hotbar_and_inventory' && src === this.selectedHotbarSlot)) {
          try {
            const activeItem = this.inventory[this.selectedHotbarSlot]
            const equipItem = toTransactionItem(activeItem)
            equipItem.has_stack_id = false
            delete equipItem.stack_id
            this.client.queue('mob_equipment', {
              runtime_entity_id: this.runtimeId || 0n,
              item: equipItem,
              slot: this.selectedHotbarSlot,
              selected_slot: this.selectedHotbarSlot,
              window_id: 'inventory'
            })
          } catch (_) {}
        }
        resolve(ok)
      }

      const timeout = setTimeout(() => {
        if (this._pendingStackRequests.has(reqId)) {
          this._pendingStackRequests.delete(reqId)
          finish(false)
        }
      }, 1500)

      this._pendingStackRequests.set(reqId, {
        desc: `Swap ${slotLabel(srcCont, src)} <-> ${slotLabel(dstCont, dst)}`,
        at: Date.now(),
        timeout,
        resolve: finish,
        silent: true
      })

      try {
        const singleReq = {
          request_id: reqId,
          actions: [action],
          custom_names: [],
          cause: 0
        }
        // GeyserMC BedrockItemStackRequestTranslator mengabaikan paket item_stack_request
        // jika tidak ada container/chest terbuka (inventoryHolder == null); untuk tas pemain,
        // wajib dikirim lewat player_auth_input (PERFORM_ITEM_STACK_REQUEST)!
        if (this.container && this.container.open) {
          this.client.queue('item_stack_request', { requests: [singleReq] })
        } else {
          this._pendingItemStackRequest = singleReq
        }

        // Update lokal sementara (di-rollback otomatis jika item_stack_response = error)
        setSlotItem(srcCont, src, dstItem)
        setSlotItem(dstCont, dst, srcItem)

        const itemName = this._simplifySlot(srcEmpty ? dstItem : srcItem)?.name || 'item'
        this.pushChat({ system: true, message: `Pindahkan ${itemName} dari ${slotLabel(srcCont, src)} ke ${slotLabel(dstCont, dst)}.` })
      } catch (err) {
        clearTimeout(timeout)
        this._pendingStackRequests.delete(reqId)
        this.pushChat({ system: true, message: 'Gagal pindahkan item: ' + err.message })
        finish(false)
      }
    })
  }

  // Tombol "Buka Chest": kirim interaksi klik-kanan ke block di koordinat yang dikasih (atau
  // block di depan bot kalau x/y/z nggak diisi) - PERSIS mekanisme yang sama kayak TARUH
  // block (inventory_transaction/item_use/click_block), bedanya di sini kita nggak peduli
  // tangan kosong atau enggak: buka chest jalan terus walau tangan kosong, servernya yang
  // nentuin block di posisi itu chest beneran atau bukan. Konfirmasi suksesnya lewat event
  // 'container_open' dari server (lihat listener di connect()), BUKAN langsung dari sini,
  // karena kita nggak bisa mastiin block-nya chest sebelum server bilang begitu.
  openContainer (x, y, z) {
    if (!this.client || this.status !== 'spawned') return
    if (!this._warmedUp()) { this._warmupChat('buka chest'); return }
    if (this.container.open) {
      this.pushChat({ system: true, message: 'Sudah ada chest yang kebuka - tutup dulu sebelum buka yang lain.' })
      return
    }

    let targetPos
    if (x !== undefined && x !== null && z !== undefined && z !== null) {
      targetPos = { x: Math.floor(x), y: Math.floor(y != null ? y : this.position.y), z: Math.floor(z) }
    } else {
      const fwd = forwardVector(this.yaw)
      targetPos = {
        x: Math.floor(this.position.x + fwd.x),
        y: Math.floor(this.position.y),
        z: Math.floor(this.position.z + fwd.z)
      }
    }

    if (this.autoWalk) {
      this.autoWalk = null
      this._walkPath = []
      this._finishWalk(false)
    }
    const heldSlotItem = this.inventory[this.selectedHotbarSlot]
    // Pastikan tidak sneak (kalau sneak sambil klik kanan chest/shulker, Minecraft malah coba taruh block!)
    if (this.moveState.sneak) this.moveState.sneak = false

    // Pilih sisi samping yang menghadap bot (GrimAC menolak jika face tidak cocok arah crosshair!)
    const { face, clickPos } = this._pickContainerClickFace(targetPos)
    this.lookAt(targetPos.x + clickPos.x, targetPos.y + clickPos.y, targetPos.z + clickPos.z)

    const txHeld = toTransactionItem(heldSlotItem)
    const targetRid = this.worldTracker
      ? (this.worldTracker._getRawRuntimeId(targetPos.x, targetPos.y, targetPos.z) || 0)
      : 0

    try {
      // Kirim standalone inventory_transaction (item_use / click_block) — ini paket RESMI yang
      // diterjemahkan GeyserMC (BedrockInventoryTransactionTranslator -> ServerboundUseItemOnPacket)
      // untuk membuka Chest, Large Chest, Barrel, dan Shulker Box (TANPA block_action agar tidak kena kick!).
      this.client.queue('inventory_transaction', {
        transaction: {
          legacy: { legacy_request_id: 0 },
          transaction_type: 'item_use',
          actions: [],
          transaction_data: {
            action_type: 'click_block',
            trigger_type: 'player_input',
            block_position: targetPos,
            face,
            hotbar_slot: this.selectedHotbarSlot,
            hand: 'main_hand',
            held_item: txHeld,
            player_pos: this.position,
            click_pos: clickPos,
            block_runtime_id: targetRid,
            client_prediction: 'failure',
            client_cooldown_state: 'off'
          }
        }
      })

      // Swing arm
      try {
        this.client.queue('animate', {
          action_id: 'swing_arm',
          runtime_entity_id: this.runtimeId || 0n,
          data: 0,
          has_swing_source: false
        })
      } catch (_) {}

      console.log(`[openContainer] click_block (${targetPos.x}, ${targetPos.y}, ${targetPos.z}) face=${face} rid=${targetRid} botPos=(${this.position?.x?.toFixed(2)}, ${this.position?.y?.toFixed(2)}, ${this.position?.z?.toFixed(2)})`)
      this.pushChat({ system: true, message: 'Coba buka chest/shulker di (' + targetPos.x + ', ' + targetPos.y + ', ' + targetPos.z + ')...' })

      clearTimeout(this._pendingContainerOpenTimeout)
      const pending = { pos: targetPos, at: Date.now() }
      this._pendingContainerOpen = pending
      this._pendingContainerOpenTimeout = setTimeout(() => {
        if (this._pendingContainerOpen === pending) {
          this.pushChat({
            system: true,
            message: 'Belum ada balasan container_open dari server - kemungkinan bukan chest/shulker, kejauhan, atau tertutup block.'
          })
          this._pendingContainerOpen = null
        }
      }, ACTION_CONFIRM_TIMEOUT_MS)
    } catch (err) {
      this.pushChat({ system: true, message: 'Buka chest/shulker gagal (cek versi protokol): ' + err.message })
    }
  }

  // Tombol "Tutup Chest": kasih tau server kita nutup container yang sekarang kebuka.
  // window_id/window_type WAJIB sama persis kayak yang dikasih server di container_open,
  // kalau nggak paket ini bisa diabaikan/dianggap invalid. State lokal langsung direset
  // optimis (nggak nunggu balasan) - toh worst case server kirim container_close lagi dan
  // listener di connect() cuma no-op karena container.open sudah false.
  closeContainer () {
    if (!this.client) return
    if (!this.container.open) return
    try {
      this.client.queue('container_close', {
        window_id: this.container.windowId,
        window_type: this.container.windowType || 'container',
        server: false
      })
    } catch (err) {
      this.pushChat({ system: true, message: 'Gagal kirim tutup chest: ' + err.message })
    }
    this.container = { open: false, windowId: null, windowType: null, position: null, slots: [] }
    this._containerContentCache.clear()
    this._containerContentReady = false
    this._sellSessionOpen = false
    this.pushChat({ system: true, message: 'Chest ditutup.' })
  }

  _signPosKey (pos) {
    if (!pos) return ''
    return `${Math.floor(pos.x)},${Math.floor(pos.y)},${Math.floor(pos.z)}`
  }

  _cloneNbt (node) {
    if (node == null || typeof node !== 'object') return node
    if (Array.isArray(node)) return node.map(item => this._cloneNbt(item))
    if (Buffer.isBuffer(node)) return Buffer.from(node)
    const out = {}
    for (const [k, v] of Object.entries(node)) {
      out[k] = this._cloneNbt(v)
    }
    return out
  }

  _extractSignLinesFromNbt (nbt, isFront = true) {
    const val = nbt?.value || {}
    const sideKey = isFront ? 'FrontText' : 'BackText'
    const fallbackSideKey = isFront ? 'BackText' : 'FrontText'
    let rawText = val?.[sideKey]?.value?.Text?.value
    if (typeof rawText !== 'string') rawText = val?.[fallbackSideKey]?.value?.Text?.value
    if (typeof rawText !== 'string' && typeof val?.Text?.value === 'string') rawText = val.Text.value
    let lines
    if (typeof rawText === 'string') {
      lines = rawText.replace(/\r/g, '').split('\n')
    } else if (
      typeof val?.Text1?.value === 'string' ||
      typeof val?.Text2?.value === 'string' ||
      typeof val?.Text3?.value === 'string' ||
      typeof val?.Text4?.value === 'string'
    ) {
      lines = [
        String(val?.Text1?.value || ''),
        String(val?.Text2?.value || ''),
        String(val?.Text3?.value || ''),
        String(val?.Text4?.value || '')
      ]
    } else {
      lines = ['', '', '', '']
    }
    while (lines.length < 4) lines.push('')
    return lines.slice(0, 4).map(l => String(l ?? ''))
  }

  _buildSignNbt (pos, lines, isFront = true, baseNbt = null) {
    const x = Math.floor(pos.x)
    const y = Math.floor(pos.y)
    const z = Math.floor(pos.z)
    const normLines = Array.from({ length: 4 }, (_, i) => String(lines?.[i] ?? '').replace(/[\r\n]/g, ''))
    const joinedText = normLines.join('\n')

    const makeTextCompound = (existing, textValue) => {
      const ev = existing?.value || {}
      return {
        type: 'compound',
        value: {
          HideGlowOutline: ev.HideGlowOutline || { type: 'byte', value: 0 },
          IgnoreLighting: ev.IgnoreLighting || { type: 'byte', value: 0 },
          PersistFormatting: ev.PersistFormatting || { type: 'byte', value: 1 },
          SignTextColor: ev.SignTextColor || { type: 'int', value: -16777216 },
          Text: { type: 'string', value: textValue },
          TextOwner: ev.TextOwner || { type: 'string', value: '' }
        }
      }
    }

    const cloned = baseNbt ? this._cloneNbt(baseNbt) : { type: 'compound', name: '', value: {} }
    if (!cloned.type) cloned.type = 'compound'
    if (cloned.name == null) cloned.name = ''
    if (!cloned.value || typeof cloned.value !== 'object') cloned.value = {}

    const v = cloned.value
    v.id = v.id && v.id.value ? v.id : { type: 'string', value: 'Sign' }
    v.x = { type: 'int', value: x }
    v.y = { type: 'int', value: y }
    v.z = { type: 'int', value: z }
    v.IsWaxed = v.IsWaxed || { type: 'byte', value: 0 }
    v.LockedForEditingBy = { type: 'long', value: -1n }

    const frontExisting = v.FrontText
    const backExisting = v.BackText
    if (isFront) {
      v.FrontText = makeTextCompound(frontExisting, joinedText)
      v.BackText = makeTextCompound(backExisting, typeof backExisting?.value?.Text?.value === 'string' ? backExisting.value.Text.value : '')
    } else {
      v.FrontText = makeTextCompound(frontExisting, typeof frontExisting?.value?.Text?.value === 'string' ? frontExisting.value.Text.value : '')
      v.BackText = makeTextCompound(backExisting, joinedText)
    }
    return cloned
  }

  _detectSignInputLine (lines) {
    const arr = Array.isArray(lines) ? lines : ['', '', '', '']
    for (let i = 0; i < 3; i++) {
      if (/[↓⬇]|v{3,}|V{3,}/.test(String(arr[i] || '')) && !String(arr[i + 1] || '').trim()) {
        return i + 1
      }
    }
    for (let i = 1; i < 4; i++) {
      if (/[↑⬆]|\^{3,}/.test(String(arr[i] || '')) && !String(arr[i - 1] || '').trim()) {
        return i - 1
      }
    }
    for (let i = 0; i < 4; i++) {
      if (!String(arr[i] || '').trim()) return i
    }
    return 0
  }

  _handleSignBlockEntityData (packet) {
    if (!packet || !packet.position || !packet.nbt) return
    const idVal = String(packet.nbt?.value?.id?.value || '')
    const hasSignText = Boolean(packet.nbt?.value?.FrontText || packet.nbt?.value?.BackText || packet.nbt?.value?.Text)
    if (!/sign/i.test(idVal) && !hasSignText) return

    const pos = {
      x: Math.floor(packet.position.x),
      y: Math.floor(packet.position.y),
      z: Math.floor(packet.position.z)
    }
    const key = this._signPosKey(pos)
    this._signNbtCache.set(key, { nbt: packet.nbt, at: Date.now() })
    if (this._signNbtCache.size > 32) {
      const oldestKey = this._signNbtCache.keys().next().value
      if (oldestKey !== undefined) this._signNbtCache.delete(oldestKey)
    }

    if (this.signEditor.open && this.signEditor.position && this._signPosKey(this.signEditor.position) === key) {
      this._signRawNbt = packet.nbt
      const lines = this._extractSignLinesFromNbt(packet.nbt, this.signEditor.isFront)
      this.signEditor.lines = lines
      this.signEditor.inputLine = this._detectSignInputLine(lines)
    }
  }

  _handleOpenSign (packet) {
    if (!packet || !packet.position) return
    const pos = {
      x: Math.floor(packet.position.x),
      y: Math.floor(packet.position.y),
      z: Math.floor(packet.position.z)
    }
    const isFront = packet.is_front !== false
    const key = this._signPosKey(pos)
    const cached = this._signNbtCache.get(key)
    const rawNbt = cached?.nbt || null
    const lines = this._extractSignLinesFromNbt(rawNbt, isFront)
    const inputLine = this._detectSignInputLine(lines)

    this._signRawNbt = rawNbt
    this.signEditor = {
      open: true,
      position: pos,
      isFront,
      lines,
      inputLine,
      openedAt: Date.now()
    }

    const preview = lines
      .map(l => l.replace(/§[0-9a-fk-or]/gi, '').trim())
      .filter(Boolean)
      .join(' | ')
    this._recordPacket('IN', 'open_sign', `pos=(${pos.x},${pos.y},${pos.z}) front=${isFront}${preview ? ' "' + preview.slice(0, 60) + '"' : ''}`)
    this.pushChat({
      system: true,
      message: `Sign input terbuka (${pos.x}, ${pos.y}, ${pos.z})${preview ? ' — ' + preview : ''}. Silakan isi teks di panel Sign lalu Enter/Kirim.`
    })
    botEvents.emit('sign_open', { botId: this.id, signEditor: this.signEditor })
  }

  submitSign (input) {
    if (!this.client || this.status !== 'spawned') {
      throw new Error('Bot belum terhubung / spawned.')
    }
    if (!this.signEditor.open || !this.signEditor.position) {
      throw new Error('Tidak ada sign editor yang sedang terbuka.')
    }

    let finalLines
    if (Array.isArray(input)) {
      finalLines = Array.from({ length: 4 }, (_, i) => String(input[i] ?? ''))
    } else {
      const str = String(input ?? '').replace(/\r/g, '')
      if (str.includes('\n')) {
        const parts = str.split('\n')
        finalLines = Array.from({ length: 4 }, (_, i) => String(parts[i] ?? ''))
      } else {
        // Default: isi baris target (mengikuti panah ↓/↑ dari server), pertahankan baris prompt lainnya
        const base = Array.isArray(this.signEditor.lines) ? this.signEditor.lines : ['', '', '', '']
        const targetIdx = Math.max(0, Math.min(3, Number(this.signEditor.inputLine) || 0))
        finalLines = Array.from({ length: 4 }, (_, i) => (i === targetIdx ? str : String(base[i] ?? '')))
      }
    }

    const pos = { ...this.signEditor.position }
    const isFront = this.signEditor.isFront !== false
    const nbt = this._buildSignNbt(pos, finalLines, isFront, this._signRawNbt)

    this.client.write('block_entity_data', {
      position: pos,
      nbt
    })

    const summary = finalLines.map(l => l.trim()).filter(Boolean).join(' | ')
    this.signEditor = { open: false, position: null, isFront: true, lines: ['', '', '', ''], inputLine: 0, openedAt: 0 }
    this._signRawNbt = null
    this._recordPacket('OUT', 'block_entity_data', `sign (${pos.x},${pos.y},${pos.z}) "${summary.slice(0, 60)}"`)
    this.pushChat({
      system: true,
      message: `Sign dikirim ke server: ${summary || '(kosong)'}`
    })
    return { ok: true, lines: finalLines }
  }

  cancelSign () {
    if (!this.signEditor.open) return { ok: true }
    const pos = this.signEditor.position ? { ...this.signEditor.position } : null
    const isFront = this.signEditor.isFront !== false
    const existingLines = Array.isArray(this.signEditor.lines) ? this.signEditor.lines : ['', '', '', '']
    const rawNbt = this._signRawNbt
    this.signEditor = { open: false, position: null, isFront: true, lines: ['', '', '', ''], inputLine: 0, openedAt: 0 }
    this._signRawNbt = null
    if (this.client && this.status === 'spawned' && pos) {
      try {
        const nbt = this._buildSignNbt(pos, existingLines, isFront, rawNbt)
        this.client.write('block_entity_data', { position: pos, nbt })
        this._recordPacket('OUT', 'block_entity_data', `sign cancel (${pos.x},${pos.y},${pos.z})`)
      } catch (_) {}
    }
    this.pushChat({ system: true, message: 'Sign input dibatalkan.' })
    return { ok: true }
  }

  _handleModalFormRequest (packet) {
    if (!packet) return
    const formId = Number(packet.form_id)
    let parsed = null
    try {
      parsed = JSON.parse(String(packet.data || '{}'))
    } catch (_) {
      parsed = null
    }
    if (!parsed || typeof parsed !== 'object') return

    const clean = (s) => String(s || '').replace(/§[0-9a-fk-or]/gi, '').trim()
    const type = String(parsed.type || 'form')
    const title = clean(parsed.title)
    const content = clean(parsed.content)
    let buttons = []
    let elements = []

    if (type === 'form' && Array.isArray(parsed.buttons)) {
      buttons = parsed.buttons.map((b, idx) => ({ index: idx, text: clean(b?.text || `Button ${idx + 1}`) }))
    } else if (type === 'modal') {
      buttons = [
        { index: 0, text: clean(parsed.button1 || 'Ya') },
        { index: 1, text: clean(parsed.button2 || 'Tidak') }
      ]
    } else if (type === 'custom_form' && Array.isArray(parsed.content)) {
      elements = parsed.content.map((el, idx) => ({
        index: idx,
        type: String(el?.type || 'label'),
        text: clean(el?.text),
        placeholder: clean(el?.placeholder),
        default: el?.default !== undefined ? el.default : '',
        options: Array.isArray(el?.options) ? el.options.map(clean) : (Array.isArray(el?.steps) ? el.steps.map(clean) : []),
        min: el?.min != null ? Number(el.min) : 0,
        max: el?.max != null ? Number(el.max) : 100,
        step: el?.step != null ? Number(el.step) : 1
      }))
    }

    this.modalForm = {
      open: true,
      formId,
      type,
      title,
      content: type === 'custom_form' ? '' : content,
      buttons,
      elements,
      openedAt: Date.now()
    }
    this._recordPacket('IN', 'modal_form_request', `id=${formId} type=${type} title="${title.slice(0, 48)}"`)
    this.pushChat({
      system: true,
      message: `Form server terbuka (${type}): ${title || 'Form #' + formId}`
    })
    botEvents.emit('modal_form_open', { botId: this.id, modalForm: this.modalForm })
  }

  submitModalForm (response) {
    if (!this.client || this.status !== 'spawned') {
      throw new Error('Bot belum terhubung / spawned.')
    }
    if (!this.modalForm.open || this.modalForm.formId == null) {
      throw new Error('Tidak ada form yang sedang terbuka.')
    }
    const formId = this.modalForm.formId
    const payload = typeof response === 'string' ? response : JSON.stringify(response)
    this.client.write('modal_form_response', {
      form_id: formId,
      has_response_data: true,
      data: payload,
      has_cancel_reason: false
    })
    this.modalForm = { open: false, formId: null, type: null, title: '', content: '', buttons: [], elements: [], openedAt: 0 }
    this._recordPacket('OUT', 'modal_form_response', `id=${formId} data=${payload.slice(0, 60)}`)
    this.pushChat({ system: true, message: `Form #${formId} dikirim ke server.` })
    return { ok: true }
  }

  cancelModalForm () {
    if (!this.modalForm.open) return { ok: true }
    const formId = this.modalForm.formId
    this.modalForm = { open: false, formId: null, type: null, title: '', content: '', buttons: [], elements: [], openedAt: 0 }
    if (this.client && this.status === 'spawned' && formId != null) {
      try {
        this.client.write('modal_form_response', {
          form_id: formId,
          has_response_data: false,
          has_cancel_reason: true,
          cancel_reason: 'closed'
        })
        this._recordPacket('OUT', 'modal_form_response', `id=${formId} cancelled`)
      } catch (_) {}
    }
    this.pushChat({ system: true, message: 'Form ditutup / dibatalkan.' })
    return { ok: true }
  }

  // Tombol "Klik Kanan": pakai item yang lagi dipegang TANPA target block (action_type
  // click_air, bukan click_block kayak TARUH). Ini yang beneran dipakai game buat item yang
  // punya "on use" langsung pas diklik kanan ke udara/ke mana aja - contohnya compass menu
  // server, makanan yang dimakan, busur yang ditarik, dll. Tombol TARUH (click_block) CUMA
  // buat naruh block ke posisi spesifik dan nggak akan pernah memicu menu semacam itu,
  // makanya sebelumnya nggak ada efeknya buat compass.
  useItem () {
    if (!this.client || this.status !== 'spawned') return
    if (!this._warmedUp()) { this._warmupChat('klik kanan / pakai item'); return }

    const heldSlotItem = this.inventory[this.selectedHotbarSlot]
    if (isEmptyItem(heldSlotItem)) {
      this.pushChat({ system: true, message: 'Tangan kosong - nggak ada item di slot hotbar aktif buat diklik kanan.' })
      return
    }

    const roundedPos = {
      x: Math.floor(this.position.x),
      y: Math.floor(this.position.y),
      z: Math.floor(this.position.z)
    }
    try {
      this.client.queue('inventory_transaction', {
        transaction: {
          legacy: { legacy_request_id: 0 },
          transaction_type: 'item_use',
          actions: [],
          transaction_data: {
            action_type: 'click_air',
            trigger_type: 'player_input',
            block_position: roundedPos, // nggak dipakai server buat click_air (lihat catatan TransactionUseItem.block_position), diisi posisi bot sekedar nilai valid
            face: 0,
            hotbar_slot: this.selectedHotbarSlot,
            held_item: toTransactionItem(heldSlotItem),
            player_pos: this.position,
            click_pos: { x: 0, y: 0, z: 0 },
            block_runtime_id: 0,
            client_prediction: 'failure',
            client_cooldown_state: 'off'
          }
        }
      })
      try {
        this.client.queue('animate', {
          action_id: 'swing_arm',
          runtime_entity_id: this.runtimeId,
          data: 0,
          has_swing_source: false
        })
      } catch (_) {}
      this.pushChat({ system: true, message: 'Klik kanan pakai item di slot ' + (this.selectedHotbarSlot + 1) + '. Kalau item ini buka menu (mis. compass), cek tab Inventaris - bagian chest bakal muncul otomatis.' })
    } catch (err) {
      this.pushChat({ system: true, message: 'Klik kanan gagal (cek versi protokol): ' + err.message })
    }
  }

  // Tombol "klik" di salah satu slot chest yang lagi kebuka. Ini yang dipakai buat "pilih
  // opsi" di menu kayak chest pemilih server (klik item server ekonomi/vanilla, dst).
  //
  // Bedrock modern (server_authoritative_inventory) nggak lagi pakai inventory_transaction
  // buat mindahin/ngeklik item di container - itu sudah digantikan packet item_stack_request
  // (lihat types.yml ItemStackRequest, komentar resminya: "essentially a replacement of the
  // InventoryTransaction packet ... for inventory specific actions, such as moving items
  // around"). Kita kirim aksi 'take': ambil item dari slot container ke slot tas kita
  // (biar aman dipakai walau menunya beneran container fisik) - buat menu FAKE/plugin kayak
  // pemilih server, biasanya plugin cukup mendeteksi ADANYA klik/take di slot itu buat
  // trigger aksinya (pindah server dll), nggak peduli barangnya beneran kepindah atau enggak.
  //
  // stack_id WAJIB dikirim biar server percaya kita "tau" isi slot itu barang apa saat ini
  // (lihat stackIdOf() di atas) - kalau salah/kadaluarsa, request bisa ditolak, makanya hasil
  // asli dari server (ok/error) selalu dilaporkan balik lewat listener 'item_stack_response'
  // di connect(), bukan diasumsikan berhasil dari sini.
  clickContainerSlot (slotIndex) {
    if (!this.client || this.status !== 'spawned') return
    if (!this.container.open) {
      this.pushChat({ system: true, message: 'Nggak ada chest yang kebuka buat diklik.' })
      return
    }
    const idx = Number(slotIndex)
    const item = this.container.slots[idx]
    if (isEmptyItem(item)) {
      this.pushChat({ system: true, message: 'Slot chest itu kosong.' })
      return
    }

    // Cari slot tujuan di tas kita: pakai slot hotbar aktif kalau kosong, kalau nggak cari
    // slot kosong pertama (0-35). Kalau tas penuh semua, tetap coba ke slot hotbar aktif -
    // besar kemungkinan gagal/ke-swap, tapi buat menu FAKE (server-select dll) ini nggak
    // masalah karena tujuan sebenarnya cuma "trigger klik", bukan beneran mindahin barang.
    let destSlot = this.selectedHotbarSlot
    if (!isEmptyItem(this.inventory[destSlot])) {
      const emptyIdx = this.inventory.findIndex((it, i) => i < 36 && isEmptyItem(it))
      if (emptyIdx !== -1) destSlot = emptyIdx
    }

    const destItem = this.inventory[destSlot]
    const destStackId = stackIdOf(destItem)
    const srcStackId = stackIdOf(item)

    const requestId = ++this._stackRequestId
    const desc = 'Klik slot container #' + (idx + 1)
    try {
      this.client.queue('item_stack_request', {
        requests: [{
          request_id: requestId,
          actions: [{
            type_id: 'take',
            legacy_type_id: 0,
            count: item.count || 1,
            source: {
              slot_type: { container_id: 'container', dynamic_container_id: null },
              slot: idx,
              stack_id: srcStackId
            },
            destination: {
              slot_type: { container_id: 'hotbar_and_inventory', dynamic_container_id: null },
              slot: destSlot,
              stack_id: destStackId
            }
          }],
          // WAJIB ada di protokol Bedrock terbaru (types.yml ItemStackRequest)
          custom_names: [],
          cause: 0
        }]
      })
      this.pushChat({ system: true, message: desc + ' - dikirim, nunggu balasan server...' })

      // DEBUG banding: log stack_id & item raw
      try {
        // eslint-disable-next-line no-console
        console.log('[clickContainerSlot] slot:', idx, 'item:', item.network_id, 'src_stack_id:', srcStackId, 'dest_slot:', destSlot, 'dest_stack_id:', destStackId)
      } catch (_) {}

      const timeout = setTimeout(() => {
        if (this._pendingStackRequests.has(requestId)) {
          this._pendingStackRequests.delete(requestId)
          this.pushChat({ system: true, message: desc + ' - belum ada balasan server dalam ' + Math.round(ACTION_CONFIRM_TIMEOUT_MS / 1000) + ' detik.' })
        }
      }, ACTION_CONFIRM_TIMEOUT_MS)
      this._pendingStackRequests.set(requestId, { desc, at: Date.now(), timeout })
    } catch (err) {
      this.pushChat({ system: true, message: 'Klik slot chest gagal (cek versi protokol): ' + err.message })
    }
  }

  clickContainerSlotAsync (slotIndex, timeoutMs = 2500, silent = false) {
    if (!this.client || this.status !== 'spawned' || !this.container.open) return Promise.resolve(false)
    const idx = Number(slotIndex)
    const item = this.container.slots[idx]
    if (isEmptyItem(item)) return Promise.resolve(false)

    // Gunakan destination 'cursor' (slot 0, stack_id 0) agar GeyserMC hanya mengirim
    // 1x Left-Click pada slot tombol GUI tanpa menyentuh slot inventory yang penuh
    // (jika diarahkan ke slot inventory yang terisi saat tas penuh, GeyserMC bisa
    // mengangkat item tas ke cursor -> semua SellMove berikutnya ditolak error).
    const srcStackId = stackIdOf(item)
    const requestId = ++this._stackRequestId
    const desc = 'Klik slot container #' + (idx + 1)

    return new Promise(resolve => {
      const timeout = setTimeout(() => {
        if (this._pendingStackRequests.has(requestId)) {
          this._pendingStackRequests.delete(requestId)
          resolve(false)
        }
      }, timeoutMs)

      this._pendingStackRequests.set(requestId, { desc, at: Date.now(), timeout, resolve, silent })

      try {
        this.client.queue('item_stack_request', {
          requests: [{
            request_id: requestId,
            actions: [{
              type_id: 'take',
              legacy_type_id: 0,
              count: item.count || 1,
              source: {
                slot_type: { container_id: 'container', dynamic_container_id: null },
                slot: idx,
                stack_id: srcStackId
              },
              destination: {
                slot_type: { container_id: 'cursor', dynamic_container_id: null },
                slot: 0,
                stack_id: 0
              }
            }],
            custom_names: [],
            cause: 0
          }]
        })
        try {
          console.log('[clickContainerSlot] slot:', idx, 'item:', item.network_id, 'src_stack_id:', srcStackId, 'dest: cursor#0')
        } catch (_) {}
      } catch (err) {
        clearTimeout(timeout)
        this._pendingStackRequests.delete(requestId)
        resolve(false)
      }
    })
  }

  dropSlotAsync (slotIndex, count = null, timeoutMs = 2000) {
    if (!this.client || this.status !== 'spawned') return Promise.resolve(false)
    const slot = Number(slotIndex)
    const item = this.inventory[slot]
    if (isEmptyItem(item)) return Promise.resolve(false)
    const dropCount = Math.max(1, Math.min(item.count || 1, Number(count) || item.count || 1))
    const srcStackId = stackIdOf(item)
    const reqId = ++this._stackRequestId

    return new Promise(resolve => {
      const timeout = setTimeout(() => {
        if (this._pendingStackRequests.has(reqId)) {
          this._pendingStackRequests.delete(reqId)
          resolve(false)
        }
      }, timeoutMs)
      this._pendingStackRequests.set(reqId, { desc: 'Drop slot #' + (slot + 1), at: Date.now(), timeout, resolve, silent: true })
      try {
        this.client.queue('item_stack_request', {
          requests: [{
            request_id: reqId,
            actions: [{
              type_id: 'drop',
              legacy_type_id: 0,
              count: dropCount,
              source: {
                slot_type: { container_id: 'hotbar_and_inventory', dynamic_container_id: null },
                slot,
                stack_id: srcStackId
              },
              randomly: false
            }],
            custom_names: [],
            cause: 0
          }]
        })
      } catch (_) {
        clearTimeout(timeout)
        this._pendingStackRequests.delete(reqId)
        resolve(false)
      }
    })
  }

  equipOffhandAsync (slotIndex, timeoutMs = 2200) {
    if (!this.client || this.status !== 'spawned') return Promise.resolve(false)
    const slot = Number(slotIndex)
    const item = this.inventory[slot]
    if (isEmptyItem(item)) return Promise.resolve(false)

    const srcStackId = stackIdOf(item)
    const offEmpty = isEmptyItem(this.offhandItem)
    const reqId = ++this._stackRequestId
    const action = offEmpty
      ? {
          type_id: 'take',
          legacy_type_id: 0,
          count: item.count || 1,
          source: {
            slot_type: { container_id: 'hotbar_and_inventory', dynamic_container_id: null },
            slot,
            stack_id: srcStackId
          },
          destination: {
            slot_type: { container_id: 'offhand', dynamic_container_id: null },
            slot: 0,
            stack_id: 0
          }
        }
      : {
          type_id: 'swap',
          legacy_type_id: 0,
          source: {
            slot_type: { container_id: 'hotbar_and_inventory', dynamic_container_id: null },
            slot,
            stack_id: srcStackId
          },
          destination: {
            slot_type: { container_id: 'offhand', dynamic_container_id: null },
            slot: 0,
            stack_id: stackIdOf(this.offhandItem)
          }
        }

    return new Promise(resolve => {
      const timeout = setTimeout(() => {
        if (this._pendingStackRequests.has(reqId)) {
          this._pendingStackRequests.delete(reqId)
          resolve(false)
        }
      }, timeoutMs)
      this._pendingStackRequests.set(reqId, { desc: 'Equip offhand slot #' + (slot + 1), at: Date.now(), timeout, resolve, silent: true })
      try {
        this.client.queue('item_stack_request', {
          requests: [{
            request_id: reqId,
            actions: [action],
            custom_names: [],
            cause: 0
          }]
        })
      } catch (_) {
        clearTimeout(timeout)
        this._pendingStackRequests.delete(reqId)
        resolve(false)
      }
    })
  }

  _isFoodName (name) {
    const n = String(name || '').toLowerCase().replace(/^minecraft:/, '')
    return /^(golden_carrot|enchanted_golden_apple|golden_apple|cooked_beef|steak|cooked_porkchop|cooked_mutton|cooked_salmon|cooked_chicken|cooked_cod|cooked_rabbit|baked_potato|bread|pumpkin_pie|apple|carrot|melon_slice|sweet_berries|glow_berries|cookie|dried_kelp)$/.test(n)
  }

  _foodPriority (name) {
    const n = String(name || '').toLowerCase().replace(/^minecraft:/, '')
    const rank = {
      golden_carrot: 100,
      cooked_beef: 90,
      steak: 90,
      cooked_porkchop: 88,
      cooked_mutton: 82,
      cooked_salmon: 80,
      cooked_chicken: 76,
      baked_potato: 72,
      bread: 70,
      cooked_cod: 68,
      cooked_rabbit: 66,
      pumpkin_pie: 64,
      golden_apple: 60,
      apple: 50,
      carrot: 45,
      melon_slice: 35,
      cookie: 30,
      sweet_berries: 25,
      glow_berries: 25,
      dried_kelp: 20,
      enchanted_golden_apple: 10
    }
    return rank[n] || 0
  }

  needsAutoEat () {
    if (!this.autoEat || this.status !== 'spawned' || !this._warmedUp()) return false
    if (this._eating || this._breaking || this.container?.open) return false
    if (Date.now() - (this._lastEatAt || 0) < 3500) return false
    // Makan jika lapar (food <= 16) ATAU HP berkurang (< 18) dan masih bisa makan (food < 20) agar cepat regen!
    if (this.food >= 20) return false
    const hungry = this.food <= 16 || (typeof this.health === 'number' && this.health > 0 && this.health < 18 && this.food < 20)
    if (!hungry) return false
    return this._findBestFoodSlot() !== -1
  }

  _findBestFoodSlot () {
    let bestSlot = -1
    let bestScore = -1
    for (let i = 0; i < 36; i++) {
      const it = this.inventory[i]
      if (isEmptyItem(it)) continue
      const nm = (this._simplifySlot(it)?.name || '').toLowerCase()
      const prio = this._foodPriority(nm)
      if (prio <= 0) continue
      const score = prio * 10 + (i < 9 ? 1 : 0)
      if (score > bestScore) {
        bestScore = score
        bestSlot = i
      }
    }
    return bestSlot
  }

  async eatFoodIfNeeded () {
    if (!this.needsAutoEat()) return false
    const foodSlot = this._findBestFoodSlot()
    if (foodSlot === -1) return false

    this._eating = true
    this._lastEatAt = Date.now()
    const prevHotbar = this.selectedHotbarSlot
    try {
      if (this.autoWalk) this.cancelGoto()
      this.toggleSneak(false)

      let hbSlot = foodSlot
      if (foodSlot >= 9) {
        let targetHb = -1
        for (let i = 0; i < 9; i++) {
          if (isEmptyItem(this.inventory[i])) { targetHb = i; break }
        }
        if (targetHb === -1) {
          for (let i = 8; i >= 0; i--) {
            const nm = (this._simplifySlot(this.inventory[i])?.name || '').toLowerCase()
            if (nm === 'bucket') { targetHb = i; break }
          }
        }
        if (targetHb === -1) {
          for (let i = 8; i >= 0; i--) {
            if (!this._isProtectedItem(this.inventory[i])) { targetHb = i; break }
          }
        }
        if (targetHb === -1) targetHb = 8
        const swapped = await this.swapSlots(foodSlot, targetHb)
        await new Promise(r => setTimeout(r, 170))
        if (!swapped) return false
        hbSlot = targetHb
      }

      const itemNow = this.inventory[hbSlot]
      if (isEmptyItem(itemNow)) return false
      const foodName = (this._simplifySlot(itemNow)?.name || 'food').toLowerCase()
      const countBefore = itemNow.count || 1
      const foodBefore = this.food

      this.selectHotbarSlot(hbSlot, true)
      await new Promise(r => setTimeout(r, 160))
      if (!this.client || this.status !== 'spawned') return false

      const txHeld = toTransactionItem(this.inventory[hbSlot] || itemNow)
      console.log(`[autoEat] mulai makan ${foodName} (slot=${hbSlot} cnt=${countBefore} food=${foodBefore}/20 hp=${this.health}/20)`)

      // Kirim inventory_transaction (item_use / click_air) -> GeyserMC menerjemahkan ke ServerboundUseItemPacket di Paper!
      this.client.queue('inventory_transaction', {
        transaction: {
          legacy: { legacy_request_id: 0 },
          transaction_type: 'item_use',
          actions: [],
          transaction_data: {
            action_type: 'click_air',
            trigger_type: 'player_input',
            block_position: { x: 0, y: 0, z: 0 },
            face: 255,
            hotbar_slot: hbSlot,
            hand: 'main_hand',
            held_item: txHeld,
            player_pos: this.position,
            click_pos: { x: 0, y: 0, z: 0 },
            block_runtime_id: 0,
            client_prediction: 'failure',
            client_cooldown_state: 'off'
          }
        }
      })

      // Tahan slot makanan selama ~1.85 detik (32 tick vanilla makan + margin RTT),
      // berhenti lebih awal segera setelah jumlah item berkurang atau food meningkat!
      let consumed = false
      const start = Date.now()
      while (Date.now() - start < 2100) {
        await new Promise(r => setTimeout(r, 120))
        if (!this.client || this.status !== 'spawned') break
        const curIt = this.inventory[hbSlot]
        const curCount = isEmptyItem(curIt) ? 0 : (curIt.count || 1)
        if (curCount < countBefore || this.food > foodBefore) {
          consumed = true
          break
        }
      }

      // Kirim item_release (consume) jika server belum menyelesaikan otomatis
      if (!consumed && this.client && this.status === 'spawned') {
        try {
          this.client.queue('inventory_transaction', {
            transaction: {
              legacy: { legacy_request_id: 0 },
              transaction_type: 'item_release',
              actions: [],
              transaction_data: {
                action_type: 'consume',
                hotbar_slot: hbSlot,
                held_item: toTransactionItem(this.inventory[hbSlot] || itemNow),
                head_pos: this.position,
                hand: 'main_hand'
              }
            }
          })
          await new Promise(r => setTimeout(r, 300))
          const curIt = this.inventory[hbSlot]
          const curCount = isEmptyItem(curIt) ? 0 : (curIt.count || 1)
          if (curCount < countBefore || this.food > foodBefore) consumed = true
        } catch (_) {}
      }

      if (consumed) {
        console.log(`[autoEat] berhasil makan ${foodName}! food=${foodBefore} -> ${this.food}/20, hp=${this.health}/20`)
        this.pushChat({ system: true, message: `Auto-eat: makan ${foodName} (lapar ${this.food}/20, HP ${this.health}/20).` })
      } else {
        console.log(`[autoEat] selesai/tidak berkurang (${foodName} food=${this.food}/20)`)
      }
      return consumed
    } catch (err) {
      console.warn('[autoEat] error:', err.message)
      return false
    } finally {
      this._eating = false
      this._lastEatAt = Date.now()
      if (prevHotbar !== this.selectedHotbarSlot && prevHotbar >= 0 && prevHotbar < 9 && this.status === 'spawned') {
        this.selectHotbarSlot(prevHotbar)
      }
    }
  }

  _isProtectedItem (item) {
    if (isEmptyItem(item)) return true
    const name = (this._itemNames.get(item.network_id) || '').toLowerCase()
    // Lindungi alat kerja utama (pickaxe/shovel/axe/sword) + makanan auto-eat agar tidak dijual/dideposit/tertimpa swap hotbar
    const protectedKeywords = ['pickaxe', 'shovel', 'axe', 'sword']
    if (protectedKeywords.some(kw => name.includes(kw))) return true
    return this._isFoodName(name)
  }

  setAutoSell (enabled) {
    this.autoSell = !!enabled
    if (this._autoSellTimer) {
      clearInterval(this._autoSellTimer)
      this._autoSellTimer = null
    }
    if (this._autoSellDebounceTimer) {
      clearTimeout(this._autoSellDebounceTimer)
      this._autoSellDebounceTimer = null
    }
    if (this.autoSell) {
      if (!this._lastAutoPayCycleAt) this._lastAutoPayCycleAt = Date.now()
      // Saat Auto-Sell aktif, jadwal Auto-Pay 10 menit dikendalikan langsung oleh loop container /sell
      if (this._autoPayTimer) {
        clearInterval(this._autoPayTimer)
        this._autoPayTimer = null
      }
      if (this._autoPayInitTimer) {
        clearTimeout(this._autoPayInitTimer)
        this._autoPayInitTimer = null
      }
      this.pushChat({ system: true, message: 'Auto-sell diaktifkan (mode stay di container /sell: isi penuh -> accept -> reset; keluar container untuk Auto-Pay tiap 10 menit).' })
      if (this.status === 'spawned') {
        this._startAutoSellLoop()
      }
    } else {
      this._sellLoopGen = (this._sellLoopGen || 0) + 1
      this._sellLoopActive = false
      this._selling = false
      if (this._sellSessionOpen && this.container.open) {
        try { this.closeContainer() } catch (_) {}
      }
      this._sellSessionOpen = false
    this.pushChat({ system: true, message: 'Auto-sell dinonaktifkan.' })
      if (this.autoPay && this.autoPayTarget) {
        this._ensureAutoPayTimer()
      }
    }
    this.saveToProfile()
    return this.autoSell
  }

  _scheduleAutoSellTrigger () {
    if (!this.autoSell || this._sellLoopActive || this._checkingBal || this.status !== 'spawned') return
    if (this._autoSellDebounceTimer) clearTimeout(this._autoSellDebounceTimer)
    this._autoSellDebounceTimer = setTimeout(() => {
      this._autoSellDebounceTimer = null
      if (this.autoSell && !this._sellLoopActive && !this._checkingBal && this.status === 'spawned') {
        this._startAutoSellLoop()
      }
    }, 500)
  }

  _startAutoSellLoop () {
    if (this._sellLoopActive || !this.autoSell || !this.client || this.status !== 'spawned') return
    this._sellLoopGen = (this._sellLoopGen || 0) + 1
    const myGen = this._sellLoopGen
    this._sellLoopActive = true
    this._runAutoSellLoop(myGen)
      .catch(err => {
        this.pushChat({ system: true, message: 'Auto-sell loop error: ' + (err?.message || err) })
      })
      .finally(() => {
        if (this._sellLoopGen === myGen) {
          this._sellLoopActive = false
          this._selling = false
        }
      })
  }

  _countSellContainerItems (confirmSlot) {
    if (!this.container.open || !Array.isArray(this.container.slots)) return 0
    let count = 0
    for (let s = 0; s < confirmSlot; s++) {
      if (!isEmptyItem(this.container.slots[s])) count++
    }
    return count
  }

  async _confirmSellContainer (confirmSlot, movedCount, reasonTag = '') {
    // Jeda acak natural sebelum klik accept agar tidak terdeteksi macro/script
    const preMin = Math.max(50, Number(this.pacing?.sellPreConfirmMinMs) || 250)
    const preMax = Math.max(preMin, Number(this.pacing?.sellPreConfirmMaxMs) || 450)
    const preDelay = preMin + Math.floor(Math.random() * (preMax - preMin + 1))
    await new Promise(r => setTimeout(r, preDelay))
    if (!this.client || this.status !== 'spawned' || !this.container.open) {
      return { ok: false, containerStillOpen: false }
    }
    if (isEmptyItem(this.container.slots[confirmSlot])) {
      return { ok: false, containerStillOpen: Boolean(this.container.open) }
    }

    const oldBtnSid = stackIdOf(this.container.slots[confirmSlot])
    const confirmStartedAt = Date.now()
    const label = reasonTag ? ` (${reasonTag})` : ''
    this.pushChat({ system: true, message: `Auto-sell: klik accept pojok kanan bawah (slot #${confirmSlot + 1}) untuk ${movedCount} stack${label}...` })
    let ok = await this.clickContainerSlotAsync(confirmSlot, 8500, true)

    // Tunggu server mereset container /sell + jeda acak sebelum batch berikutnya
    const postMin = Math.max(150, Number(this.pacing?.sellPostConfirmMinMs) || 500)
    const postMax = Math.max(postMin, Number(this.pacing?.sellPostConfirmMaxMs) || 900)
    const minPostWait = postMin + Math.floor(Math.random() * (postMax - postMin + 1))
    const waitStart = Date.now()
    const maxPostWait = Math.max(3500, minPostWait + 1200)
    while (Date.now() - waitStart < maxPostWait) {
      if (!this.container.open || this.status !== 'spawned') break
      const emptyDone = this._countSellContainerItems(confirmSlot) === 0
      const saleChatArrived = (this._lastSaleChatAt || 0) >= confirmStartedAt
      const curBtnSid = stackIdOf(this.container.slots[confirmSlot])
      const btnReset = !isEmptyItem(this.container.slots[confirmSlot]) && (curBtnSid !== oldBtnSid || Date.now() - waitStart >= minPostWait)
      if (!ok && (saleChatArrived || emptyDone)) ok = true
      if (Date.now() - waitStart >= minPostWait && (emptyDone || saleChatArrived) && btnReset) break
      await new Promise(r => setTimeout(r, 80))
    }
    if (!ok && ((this._lastSaleChatAt || 0) >= confirmStartedAt || this._countSellContainerItems(confirmSlot) === 0)) {
      ok = true
    }

    if (ok && this.container.open && Array.isArray(this.container.slots)) {
      // Pastikan slot 0..confirmSlot-1 lokal bersih untuk diisi ulang bila server hanya kirim partial slot update
      for (let s = 0; s < confirmSlot; s++) {
        this.container.slots[s] = EMPTY_ITEM
      }
      this._lastSellConfirmAt = Date.now()
      this._lastSellConfirmStacks = movedCount
      this.stats.sellRuns++
      this.stats.soldStacks += Math.max(0, Number(movedCount) || 0)
      this.pushChat({ system: true, message: `Auto-sell accept sukses (${movedCount} stack terjual). Tetap di container /sell, lanjut isi ulang.` })
      botEvents.emit('auto_sell_completed', { bot: this, count: movedCount })
    } else if (!ok) {
      this.pushChat({ system: true, message: `Auto-sell: klik konfirmasi slot #${confirmSlot + 1} belum dikonfirmasi server.` })
    }

    const containerStillOpen = Boolean(this.container.open && !isEmptyItem(this.container.slots[confirmSlot]))
    console.log(`[AutoSell] bot=${this.config.username} confirmOk=${ok} moved=${movedCount} stillOpen=${containerStillOpen} btnSid=${stackIdOf(this.container.slots?.[confirmSlot])}`)
    return { ok, containerStillOpen }
  }

  async _runAutoSellLoop (gen) {
    const SELL_IDLE_FLUSH_MS = 4000
    // Delay acak mirip klik manusia sesuai Action Pacing agar aman dari deteksi macro/script
    const nextMoveDelayMs = () => {
      const mn = Math.max(30, Number(this.pacing?.sellMoveMinMs) || 65)
      const mx = Math.max(mn, Number(this.pacing?.sellMoveMaxMs) || 115)
      const base = mn + Math.floor(Math.random() * (mx - mn + 1))
      const prob = Math.max(0, Math.min(1, Number(this.pacing?.sellMicroPauseProb ?? 0.05)))
      const pMin = Math.max(0, Number(this.pacing?.sellMicroPauseMinMs) || 80)
      const pMax = Math.max(pMin, Number(this.pacing?.sellMicroPauseMaxMs) || 140)
      const microPause = Math.random() < prob ? (pMin + Math.floor(Math.random() * (pMax - pMin + 1))) : 0
      return base + microPause
    }
    let placedInContainer = 0
    let nextContSlot = 0 // kursor monoton 0..52 per batch agar tidak pernah 2 item nabrak slot yang sama!
    let lastMovedAt = 0
    let consecutiveConfirmErrors = 0
    let consecutiveMoveErrors = 0
    if (!this._lastAutoPayCycleAt) this._lastAutoPayCycleAt = Date.now()

    const isPayDue = () => Boolean(
      this._payNowRequested ||
      (this.autoPay && this.autoPayTarget && this._lastAutoPayCycleAt > 0 && (Date.now() - this._lastAutoPayCycleAt >= this._autoPayIntervalMs))
    )

    while (this.autoSell && gen === this._sellLoopGen && !this._disconnected && this.status === 'spawned' && this.client) {
      // Tunggu jika bot sedang di-pause atau auto-build schematic / quarry mining
      if (this.paused || this.schematicBuilder?._building || this.quarryMiner?._mining) {
        await new Promise(r => setTimeout(r, 800))
        continue
      }

      // 1. Jika butuh auto-eat: accept dulu jika ada item di container -> tutup container -> makan -> buka /sell lagi
      if (this.needsAutoEat() && !this._eating) {
        if (this.container.open && this._sellSessionOpen) {
          const confirmSlot = ((this.container.slots && this.container.slots.length) || 54) - 1
          const curItems = Math.max(placedInContainer, this._countSellContainerItems(confirmSlot))
          if (curItems > 0) {
            await this._confirmSellContainer(confirmSlot, curItems, 'sebelum auto-eat')
          }
          await this.closeContainerAsync()
        }
        placedInContainer = 0
        lastMovedAt = 0
        this._selling = false
        await this.eatFoodIfNeeded().catch(() => {})
        continue
      }

      // 2. Cek jadwal Auto-Pay (tiap 10 menit sekali, atau tombol manual Pay Sekarang)
      if (isPayDue()) {
        const forceManual = this._payNowRequested
        this._payNowRequested = false
        if (this.container.open && this._sellSessionOpen) {
          const confirmSlot = ((this.container.slots && this.container.slots.length) || 54) - 1
          const curItems = Math.max(placedInContainer, this._countSellContainerItems(confirmSlot))
          if (curItems > 0) {
            await this._confirmSellContainer(confirmSlot, curItems, 'sebelum Auto-Pay 10 menit')
          }
          this.pushChat({ system: true, message: 'Auto-sell: keluar container /sell untuk menjalankan Auto-Pay (jadwal 10 menit)...' })
          await this.closeContainerAsync()
        }
        placedInContainer = 0
        lastMovedAt = 0
        this._selling = false
        this._sellSessionOpen = false
        await this.checkBalanceAndPay(forceManual)
        this._lastAutoPayCycleAt = Date.now()
        continue
      }

      // 3. Pastikan container /sell terbuka (HANYA kirim /sell jika container belum terbuka!)
      if (!this.container.open || !this._sellSessionOpen || (this.container.slots?.length || 0) < 27) {
        if (this.container.open) {
          await this.closeContainerAsync()
        }
        await this._waitCommandCooldown(1700)
        if (!this.autoSell || gen !== this._sellLoopGen || this.status !== 'spawned' || !this.client) break

        this.pushChat({ system: true, message: 'Auto-sell: membuka container /sell (stay di dalam container)...' })
        this.chatSend('/sell')
        const opened = await this._waitForContainerOpen(12000)
        if (!opened) {
          this.pushChat({ system: true, message: 'Auto-sell: GUI /sell gagal terbuka, mencoba lagi sebentar...' })
          await new Promise(r => setTimeout(r, 2500))
          continue
        }
        this._sellSessionOpen = true
        placedInContainer = 0
        nextContSlot = 0
        lastMovedAt = 0
        consecutiveConfirmErrors = 0
        consecutiveMoveErrors = 0
        await new Promise(r => setTimeout(r, 300))
      }

      // 4. Masukkan semua item sellable dari inventory (0..35) ke slot container /sell (0..52) secara berurutan
      const totalChestSlots = (this.container.slots && this.container.slots.length) || 54
      const confirmSlot = totalChestSlots - 1

      const sellableIndices = []
      for (let i = 0; i < 36; i++) {
        const it = this.inventory[i]
        if (!isEmptyItem(it) && !this._isProtectedItem(it)) {
          sellableIndices.push(i)
        }
      }

      if (sellableIndices.length > 0) {
        this._selling = true
        for (const invIdx of sellableIndices) {
          if (!this.autoSell || gen !== this._sellLoopGen || this.status !== 'spawned' || !this.container.open || !this._sellSessionOpen) break
          if (this._payNowRequested) break
          if (consecutiveMoveErrors >= 25) break
          const item = this.inventory[invIdx]
          if (isEmptyItem(item) || this._isProtectedItem(item)) continue

          while (nextContSlot < confirmSlot && !isEmptyItem(this.container.slots[nextContSlot])) {
            nextContSlot++
          }
          if (nextContSlot >= confirmSlot) break // container sudah penuh (53/53)

          const targetSlot = nextContSlot++
          const reqId = ++this._stackRequestId
          const srcStackId = stackIdOf(item)
          const savedItem = { ...item }

          // Tandai slot terisi lokal; rollback inventory bila ditolak server
          this.container.slots[targetSlot] = savedItem
          this.inventory[invIdx] = EMPTY_ITEM

          const tSlot = targetSlot
          const iSlot = invIdx
          const timeout = setTimeout(() => {
            this._pendingStackRequests.delete(reqId)
          }, 7000)
          this._pendingStackRequests.set(reqId, {
            desc: `SellMove inv#${iSlot}->cont#${tSlot}`,
            at: Date.now(),
            timeout,
            silent: true,
            resolve: (ok) => {
              if (ok) {
                consecutiveMoveErrors = 0
              } else {
                consecutiveMoveErrors++
                if (this.container.open && this.container.slots && this.container.slots[tSlot] === savedItem) {
                  this.container.slots[tSlot] = EMPTY_ITEM
                }
                if (isEmptyItem(this.inventory[iSlot])) {
                  this.inventory[iSlot] = savedItem
                }
              }
            }
          })

          try {
            this.client.queue('item_stack_request', {
              requests: [{
                request_id: reqId,
                actions: [{
                  type_id: 'take',
                  legacy_type_id: 0,
                  count: savedItem.count || 1,
                  source: {
                    slot_type: { container_id: 'hotbar_and_inventory', dynamic_container_id: null },
                    slot: iSlot,
                    stack_id: srcStackId
                  },
                  destination: {
                    slot_type: { container_id: 'container', dynamic_container_id: null },
                    slot: tSlot,
                    stack_id: 0
                  }
                }],
                custom_names: [],
                cause: 0
              }]
            })
          } catch (_) {
            clearTimeout(timeout)
            this._pendingStackRequests.delete(reqId)
            this.container.slots[tSlot] = EMPTY_ITEM
            this.inventory[iSlot] = savedItem
            continue
          }

          placedInContainer++
          lastMovedAt = Date.now()
          await new Promise(r => setTimeout(r, nextMoveDelayMs()))
        }
      }

      if (!this.autoSell || gen !== this._sellLoopGen || this.status !== 'spawned' || !this.client) break

      // Auto-recovery: hanya tutup & buka ulang /sell jika benar-benar gagal >= 25x berturut-turut
      if (consecutiveMoveErrors >= 25) {
        console.warn(`[AutoSell] bot=${this.config.username} terdeteksi ${consecutiveMoveErrors}x error pindah item berturut-turut, reset & buka ulang /sell...`)
        this.pushChat({ system: true, message: 'Auto-sell: container /sell desync, membuka ulang /sell otomatis...' })
        if (this.container.open) await this.closeContainerAsync()
        this._sellSessionOpen = false
        placedInContainer = 0
        nextContSlot = 0
        lastMovedAt = 0
        consecutiveMoveErrors = 0
        this._selling = false
        await new Promise(r => setTimeout(r, 800))
        continue
      }

      if (!this.container.open || !this._sellSessionOpen) {
        placedInContainer = 0
        nextContSlot = 0
        lastMovedAt = 0
        this._selling = false
        continue
      }

      // 5. Jika container sudah PENUH (53/53) ATAU tidak ada item baru masuk selama 3.5 detik (idle flush)
      //    ATAU jadwal Auto-Pay 10 menit tiba -> klik pojok kanan bawah (#54) TANPA keluar container!
      const occupiedNow = Math.max(this._countSellContainerItems(confirmSlot), nextContSlot)
      const containerFull = nextContSlot >= confirmSlot || this._countSellContainerItems(confirmSlot) >= confirmSlot
      const idleFlush = placedInContainer > 0 && lastMovedAt > 0 && (Date.now() - lastMovedAt >= SELL_IDLE_FLUSH_MS)
      const payDueNow = isPayDue()

      if (containerFull || idleFlush || (payDueNow && placedInContainer > 0)) {
        const batchStacks = Math.min(confirmSlot, Math.max(placedInContainer, occupiedNow))
        const reasonTag = containerFull ? 'container penuh 53/53' : (payDueNow ? 'sebelum Auto-Pay' : 'habis/jeda tas')
        const confirmRes = await this._confirmSellContainer(confirmSlot, batchStacks, reasonTag)
        placedInContainer = 0
        nextContSlot = 0
        lastMovedAt = 0
        consecutiveMoveErrors = 0
        this._selling = false

        if (!confirmRes.ok) {
          consecutiveConfirmErrors++
          if (consecutiveConfirmErrors >= 3 || !confirmRes.containerStillOpen) {
            if (this.container.open) await this.closeContainerAsync()
            this._sellSessionOpen = false
            consecutiveConfirmErrors = 0
          }
        } else {
          consecutiveConfirmErrors = 0
          if (!confirmRes.containerStillOpen) {
            this._sellSessionOpen = false
          }
        }
      } else {
        this._selling = false
        await new Promise(r => setTimeout(r, 250 + Math.floor(Math.random() * 200)))
      }
    }
  }

  async executeSellOnce (opts = {}) {
    if (!this.client || this.status !== 'spawned') {
      return { ok: false, error: 'bot belum spawn' }
    }
    if (this._sellLoopActive) {
      return { ok: true, message: 'Auto-sell berkelanjutan sudah berjalan di dalam container /sell.' }
    }
    if (this._selling) {
      return { ok: false, error: 'proses sell sedang berjalan' }
    }
    if (this._checkingBal) {
      return { ok: false, error: 'auto-pay sedang berjalan, coba sebentar lagi' }
    }

    const onlyNamesSet = Array.isArray(opts.onlyNames) && opts.onlyNames.length > 0
      ? new Set(opts.onlyNames.map(n => String(n || '').toLowerCase().replace(/^minecraft:/, '')))
      : null

    const sellableIndices = []
    for (let i = 0; i < 36; i++) {
      const it = this.inventory[i]
      if (isEmptyItem(it)) continue
      if (onlyNamesSet) {
        const nm = String(this._simplifySlot(it)?.name || '').toLowerCase().replace(/^minecraft:/, '')
        if (!onlyNamesSet.has(nm)) continue
      } else if (this._isProtectedItem(it)) {
        continue
      }
      sellableIndices.push(i)
    }

    if (sellableIndices.length === 0) {
      this.pushChat({ system: true, message: 'Auto-sell: tas bersih, tidak ada item yang perlu dijual.' })
      return { ok: true, soldCount: 0 }
    }

    this._selling = true
    this.pushChat({ system: true, message: `Jual manual: menjual ${sellableIndices.length} stack item via /sell...` })

    try {
      await this._waitCommandCooldown(1700)
      if (!this.client || this.status !== 'spawned') {
        this._selling = false
        return { ok: false, error: 'bot terputus sebelum /sell' }
      }
      this.chatSend('/sell')

      const opened = await this._waitForContainerOpen(12000)
      if (!opened) {
        this._selling = false
        this.pushChat({ system: true, message: 'Jual manual gagal: server tidak membuka GUI /sell.' })
        return { ok: false, error: 'container /sell tidak terbuka' }
      }

      let movedCount = 0
      let nextChestSlot = 0
      const totalChestSlots = (this.container.slots && this.container.slots.length) || 54
      const confirmSlot = totalChestSlots - 1

      for (const invIdx of sellableIndices) {
        const item = this.inventory[invIdx]
        if (isEmptyItem(item)) continue

        while (nextChestSlot < confirmSlot && !isEmptyItem(this.container.slots[nextChestSlot])) {
          nextChestSlot++
        }
        if (nextChestSlot >= confirmSlot) break

        const targetSlot = nextChestSlot++
        const reqId = ++this._stackRequestId
        const srcStackId = stackIdOf(item)
        this.client.queue('item_stack_request', {
          requests: [{
            request_id: reqId,
            actions: [{
              type_id: 'take',
              legacy_type_id: 0,
              count: item.count || 1,
              source: {
                slot_type: { container_id: 'hotbar_and_inventory', dynamic_container_id: null },
                slot: invIdx,
                stack_id: srcStackId
              },
              destination: {
                slot_type: { container_id: 'container', dynamic_container_id: null },
                slot: targetSlot,
                stack_id: 0
              }
            }],
            custom_names: [],
            cause: 0
          }]
        })

        movedCount++
        await new Promise(r => setTimeout(r, 65))
      }

      await this._confirmSellContainer(confirmSlot, movedCount, 'jual manual')
      if (this.container.open) {
        await this.closeContainerAsync()
      }
      this._selling = false
      return { ok: true, soldCount: movedCount }
    } catch (err) {
      if (this.container.open) {
        try { this.closeContainer() } catch (_) {}
      }
      this._selling = false
      this.pushChat({ system: true, message: 'Jual manual gagal: ' + err.message })
      return { ok: false, error: err.message }
    }
  }

  _waitForContainerOpen (timeoutMs = 6000) {
    if (this.container.open && this.container.slots && this.container.slots.length >= 27) {
      return Promise.resolve(true)
    }
    return new Promise(resolve => {
      const check = setInterval(() => {
        if (this.container.open && this.container.slots && this.container.slots.length >= 27) {
          clearInterval(check)
          clearTimeout(timeout)
          resolve(true)
        }
      }, 100)
      const timeout = setTimeout(() => {
        clearInterval(check)
        resolve(Boolean(this.container.open && this.container.slots && this.container.slots.length > 0))
      }, timeoutMs)
    })
  }

  _ensureAutoPayTimer () {
    if (this._autoPayTimer) {
      clearInterval(this._autoPayTimer)
      this._autoPayTimer = null
    }
    // Timer mandiri hanya dipakai jika Auto-Pay ON tetapi Auto-Sell OFF (saat Auto-Sell ON, jadwal 10 menit dijalankan oleh _runAutoSellLoop)
    if (!this.autoPay || !this.autoPayTarget || this.autoSell) return
    this._autoPayTimer = setInterval(() => {
      if (!this.autoPay || !this.autoPayTarget || this.autoSell || this.status !== 'spawned' || !this.client) return
      this.checkBalanceAndPay()
    }, this._autoPayIntervalMs)
  }

  setAutoPay (enabled) {
    this.autoPay = !!enabled
    this._checkingBal = false
    this._checkingBalSince = 0
    if (this._autoPayTimer) {
      clearInterval(this._autoPayTimer)
      this._autoPayTimer = null
    }
    if (this._autoPayInitTimer) {
      clearTimeout(this._autoPayInitTimer)
      this._autoPayInitTimer = null
    }
    this.pushChat({
      system: true,
      message: `Auto-pay ${this.autoPay ? 'diaktifkan (jadwal tiap 10 menit)' : 'dinonaktifkan'}.${this.autoPayTarget ? ' Target: ' + this.autoPayTarget : ' (Target belum diatur!)'}`
    })
    if (this.autoPay && this.autoPayTarget) {
      this._lastAutoPayCycleAt = Date.now()
      if (!this.autoSell) {
        this._ensureAutoPayTimer()
        if (this.status === 'spawned') {
          this._autoPayInitTimer = setTimeout(() => {
            this._autoPayInitTimer = null
            if (this.autoPay && !this.autoSell && this.status === 'spawned') {
              this.checkBalanceAndPay()
            }
          }, 500)
        }
      }
    }
    this.saveToProfile()
    return this.autoPay
  }

  setAutoPayTarget (target) {
    this.autoPayTarget = String(target || '').trim()
    this.pushChat({ system: true, message: `Target auto-pay diatur ke: ${this.autoPayTarget}` })
    if (this.autoPay && this.autoPayTarget) {
      if (!this._lastAutoPayCycleAt) this._lastAutoPayCycleAt = Date.now()
      if (!this.autoSell) {
        this._ensureAutoPayTimer()
      }
    }
    this.saveToProfile()
    return this.autoPayTarget
  }

  async checkBalanceAndPay (force = false) {
    if ((!this.autoPay && !force) || !this.autoPayTarget || !this.client || this.status !== 'spawned') return
    // Saat AutoLava aktif dengan autoPayHalfProfit, JANGAN kuras 100% saldo modal lewat timer autoPay reguler!
    // Pembagian 50% profit ditangani langsung oleh AutoLava di akhir siklus order agar modal tetap utuh & bertambah.
    if (!force && this.autoLava?._running && this.autoLava.config?.autoPayHalfProfit) return
    // Jika dipanggil manual (Cek Saldo & Pay Sekarang) saat loop container /sell sedang berjalan,
    // minta loop keluar container dengan aman dulu lalu jalankan Auto-Pay!
    if (force && this._sellLoopActive && this._sellSessionOpen) {
      this._payNowRequested = true
      this.pushChat({ system: true, message: 'Auto-pay manual diminta: keluar container /sell dulu lalu kirim saldo...' })
      return
    }
    if (!force && this._sellLoopActive && this._sellSessionOpen) return
    if (this._checkingBal && Date.now() - (this._checkingBalSince || 0) < 20000) return
    if (this._selling) {
      setTimeout(() => {
        if ((this.autoPay || force) && this.status === 'spawned' && !this._checkingBal) {
          this.checkBalanceAndPay(force)
        }
      }, 2000)
      return
    }
    if (this.container.open) {
      await this.closeContainerAsync()
    }

    this._checkingBal = true
    this._checkingBalSince = Date.now()

    try {
      await this._waitCommandCooldown(1700)
      if (!this.client || this.status !== 'spawned') return

      this.pushChat({ system: true, message: `Auto-pay: mengecek saldo bot via /bal untuk dikirim ke ${this.autoPayTarget}...` })
      this.chatSend('/bal')

      const bal = await new Promise(resolve => {
        const t = setTimeout(() => {
          if (this._waitingBalForPay) {
            this._waitingBalForPay = null
            resolve(null)
          }
        }, 12000)
        this._waitingBalForPay = (amount) => {
          clearTimeout(t)
          resolve(amount)
        }
      })

      if (bal == null) {
        this.pushChat({ system: true, message: 'Auto-pay: tidak menerima balasan saldo dari server.' })
        return
      }

      // Hitung tax 2% DonutSMP ($20k per $1M):
      // Total dipotong server = amount * 1.02 <= bal
      // Jadi payAmount = Math.floor((bal - 1) / 1.02)
      const taxRate = 0.02
      const payAmount = Math.floor((bal - 1) / (1 + taxRate))
      if (payAmount <= 0) {
        this.pushChat({ system: true, message: `Auto-pay: saldo bot $${Math.floor(bal)} (terlalu kecil untuk bayar setelah dipotong tax 2%).` })
        return
      }

      const sendPayAndWait = async () => {
        await this._waitCommandCooldown(1750)
        if (!this.client || this.status !== 'spawned') return { ok: false, cooldown: false }
        const cmd = `/pay ${this.autoPayTarget} ${payAmount}`
        this.pushChat({ system: true, message: `Auto-pay: mengirim $${payAmount.toLocaleString('id-ID')} ke ${this.autoPayTarget} (saldo $${Math.floor(bal).toLocaleString('id-ID')}, tax 2%).` })
        this.chatSend(cmd)
        return new Promise(resolve => {
          const t = setTimeout(() => {
            if (this._waitingPayResult) {
              this._waitingPayResult = null
              resolve({ ok: true, assumed: true })
            }
          }, 8000)
          this._waitingPayResult = (res) => {
            clearTimeout(t)
            resolve(res)
          }
        })
      }

      let payRes = await sendPayAndWait()
      if (!payRes.ok && payRes.cooldown) {
        await new Promise(r => setTimeout(r, 1800))
        payRes = await sendPayAndWait()
      }

      if (payRes.ok) {
        this._lastAutoPayCycleAt = Date.now()
        this.stats.paidMoney += payAmount
        this.stats.payCount++
        economyLedger.recordEvent({
          type: 'pay',
          bot: this.config?.username || this.id,
          target: this.autoPayTarget,
          amount: payAmount
        })
        botEvents.emit('auto_pay_sent', { bot: this, target: this.autoPayTarget, amount: payAmount })
      } else {
        this.pushChat({ system: true, message: `Auto-pay batal tercatat (${payRes.msg || 'ditolak server'}).` })
      }
    } catch (err) {
      this.pushChat({ system: true, message: 'Auto-pay error: ' + err.message })
    } finally {
      this._checkingBal = false
      this._checkingBalSince = 0
      this._waitingBalForPay = null
      this._waitingPayResult = null
    }
  }

  async payAmountToTarget (target, grossBudget, label = 'AutoLava profit') {
    const cleanTarget = String(target || this.autoPayTarget || '').trim()
    if (!cleanTarget || !this.client || this.status !== 'spawned') {
      return { ok: false, paid: 0, deducted: 0, error: 'target kosong atau bot belum spawn' }
    }
    const taxRate = 0.02
    const payAmount = Math.floor((Number(grossBudget || 0) - 1) / (1 + taxRate))
    if (payAmount <= 0) {
      return { ok: false, paid: 0, deducted: 0, error: 'nominal terlalu kecil setelah tax 2%' }
    }
    if (this.container.open) {
      await this.closeContainerAsync()
    }

    const sendPayAndWait = async () => {
      await this._waitCommandCooldown(1750)
      if (!this.client || this.status !== 'spawned') return { ok: false, cooldown: false }
      const cmd = `/pay ${cleanTarget} ${payAmount}`
      this.pushChat({
        system: true,
        message: `${label}: mengirim $${payAmount.toLocaleString('id-ID')} ke ${cleanTarget} (alokasi $${Math.floor(grossBudget).toLocaleString('id-ID')}, tax 2%).`
      })
      this.chatSend(cmd)
      return new Promise(resolve => {
        const t = setTimeout(() => {
          if (this._waitingPayResult) {
            this._waitingPayResult = null
            resolve({ ok: true, assumed: true })
          }
        }, 8000)
        this._waitingPayResult = (res) => {
          clearTimeout(t)
          resolve(res)
        }
      })
    }

    let payRes = await sendPayAndWait()
    if (!payRes.ok && payRes.cooldown) {
      await new Promise(r => setTimeout(r, 1800))
      payRes = await sendPayAndWait()
    }

    if (payRes.ok) {
      this._lastAutoPayCycleAt = Date.now()
      this.stats.paidMoney += payAmount
      this.stats.payCount++
      economyLedger.recordEvent({
        type: 'pay',
        bot: this.config?.username || this.id,
        target: cleanTarget,
        amount: payAmount
      })
      botEvents.emit('auto_pay_sent', { bot: this, target: cleanTarget, amount: payAmount })
      return { ok: true, paid: payAmount, deducted: Math.ceil(payAmount * (1 + taxRate)) }
    }
    this.pushChat({ system: true, message: `${label} gagal terkirim (${payRes.msg || 'ditolak server'}).` })
    return { ok: false, paid: 0, deducted: 0, error: payRes.msg || 'ditolak server' }
  }

  async fetchBalance (timeoutMs = 12000) {
    if (!this.client || this.status !== 'spawned') return null
    await this._waitCommandCooldown(1700)
    if (!this.client || this.status !== 'spawned') return null
    this.chatSend('/bal')
    return new Promise(resolve => {
      const t = setTimeout(() => {
        if (this._waitingBalForPay) {
          this._waitingBalForPay = null
          resolve(null)
        }
      }, timeoutMs)
      this._waitingBalForPay = (amount) => {
        clearTimeout(t)
        resolve(amount)
      }
    })
  }

  _handleChatMessage (rawMsg) {
    const clean = rawMsg.replace(/§[0-9a-fk-or]/gi, '').trim()

    // 1. Cek balasan balance /bal (contoh: "You have $ 1,859,312", "You have $ 3.5M", atau "Balance: $8,018")
    const balMatch = clean.match(/(?:you have|balance|saldo)[^0-9$]*(\$?\s*[\d,]+(?:\.\d+)?\s*[kmb]?)/i)
    if (balMatch) {
      const parsedBal = parseMoneyToken(balMatch[1])
      const amount = parsedBal != null ? parsedBal : parseFloat(balMatch[1].replace(/[$,\s]/g, ''))
      if (Number.isFinite(amount) && this._waitingBalForPay) {
        const cb = this._waitingBalForPay
        this._waitingBalForPay = null
        cb(amount)
      }
    }

    if (this.autoLava) {
      try { this.autoLava.onServerChat(clean) } catch (_) {}
    }

    // 1b. Cek konfirmasi/error hasil /pay
    if (this._waitingPayResult) {
      if (/^you paid\b/i.test(clean) || /\bsuccessfully paid\b/i.test(clean)) {
        const cb = this._waitingPayResult
        this._waitingPayResult = null
        cb({ ok: true })
      } else if (/wait another\b.*?\bcommand/i.test(clean)) {
        const cb = this._waitingPayResult
        this._waitingPayResult = null
        cb({ ok: false, cooldown: true, msg: clean })
      } else if (/^(?:you don'?t have enough|not enough money|couldn'?t find|player not found|cannot pay|you cannot pay|invalid amount)/i.test(clean)) {
        const cb = this._waitingPayResult
        this._waitingPayResult = null
        cb({ ok: false, cooldown: false, msg: clean })
      }
    }
    // 1c. Catat hasil uang masuk dari /sell DonutSMP (mis. "$ 6.8K", "$ 10.1K")
    if (/^\$\s*[\d,.]+\s*[kmb]?$/i.test(clean) && (this._sellLoopActive || (Date.now() - (this._lastSellConfirmAt || 0) <= 12000))) {
      const earned = parseMoneyToken(clean)
      if (earned != null && earned > 0) {
        this._lastSaleChatAt = Date.now()
        this.stats.soldMoney += earned
        economyLedger.recordEvent({
          type: 'sell',
          bot: this.config?.username || this.id,
          amount: earned,
          stacks: this._lastSellConfirmStacks || 0
        })
        this._lastSellConfirmStacks = 0
        botEvents.emit('economy_update', { bot: this, amount: earned })
      }
    }
    // Catatan: Auto-Pay kini berjalan terjadwal tiap 10 menit sekali (keluar container /sell -> /bal -> /pay -> buka /sell lagi),
    // bukan dipicu per transaksi uang masuk agar tidak mengganggu sesi container /sell.
  }

  setPaused (paused) {
    this.paused = !!paused
    if (this.paused) {
      this._selling = false
      if (this.quarryMiner?._mining) this.quarryMiner.pause('user')
      if (this.schematicBuilder?._building) this.schematicBuilder.pause()
    }
    this.pushChat({ system: true, message: this.paused ? 'Bot dijeda (Pause).' : 'Bot dilanjutkan (Resume).' })
    return this.paused
  }

  setProxy (proxyId) {
    this.proxyId = proxyId ? String(proxyId) : null
    this.config.proxyId = this.proxyId
    this.saveToProfile()
    return this.proxyId
  }

  setPacing (patch = {}) {
    this.pacing = { ...this.pacing, ...patch }
    if (patch.reconnectDelayMs != null) {
      this.reconnectDelay = Math.max(3000, Number(patch.reconnectDelayMs) || 10000)
    }
    this.saveToProfile()
    return this.pacing
  }

  getMergedWhitelist () {
    const globalFriends = (typeof profileStore.getFriends === 'function') ? profileStore.getFriends() : []
    const localWl = Array.isArray(this.safety?.whitelist) ? this.safety.whitelist : []
    const out = []
    const seen = new Set()
    for (const raw of [...globalFriends, ...localWl]) {
      const clean = String(raw || '').trim()
      if (!clean) continue
      const key = clean.replace(/^\.+/, '').toLowerCase()
      if (!key || seen.has(key)) continue
      seen.add(key)
      out.push(clean)
    }
    return out
  }

  isFriend (username) {
    const clean = String(username || '').trim().replace(/^\.+/, '').toLowerCase()
    if (!clean) return false
    const selfCfg = String(this.config?.username || '').trim().replace(/^\.+/, '').toLowerCase()
    const selfProf = String(this.client?.profile?.name || '').trim().replace(/^\.+/, '').toLowerCase()
    if (clean === selfCfg || (selfProf && clean === selfProf)) return true
    for (const other of bots.values()) {
      const oc = String(other?.config?.username || '').trim().replace(/^\.+/, '').toLowerCase()
      const op = String(other?.client?.profile?.name || '').trim().replace(/^\.+/, '').toLowerCase()
      if (clean === oc || (op && clean === op)) return true
    }
    for (const f of this.getMergedWhitelist()) {
      if (f.replace(/^\.+/, '').toLowerCase() === clean) return true
    }
    return false
  }

  setSafety (patch = {}) {
    let nextWl = this.safety.whitelist
    if (Array.isArray(patch.whitelist)) {
      const cleaned = []
      const seen = new Set()
      for (const raw of patch.whitelist) {
        const s = String(raw || '').trim()
        const k = s.replace(/^\.+/, '').toLowerCase()
        if (!k || seen.has(k)) continue
        seen.add(k)
        cleaned.push(s)
      }
      nextWl = cleaned
      if (typeof profileStore.setFriends === 'function') {
        profileStore.setFriends(cleaned)
      }
      for (const other of bots.values()) {
        if (other && other !== this && other.safety) {
          other.safety.whitelist = [...cleaned]
        }
      }
    }
    this.safety = {
      ...this.safety,
      ...patch,
      whitelist: nextWl
    }
    this.saveToProfile()
    return this.safety
  }

  setAutomation (patch = {}) {
    if (patch.afkMiner) this.automation.afkMiner = { ...this.automation.afkMiner, ...patch.afkMiner }
    if (patch.mobGrinder) this.automation.mobGrinder = { ...this.automation.mobGrinder, ...patch.mobGrinder }
    if (patch.commandScheduler) this.automation.commandScheduler = { ...this.automation.commandScheduler, ...patch.commandScheduler }
    if (patch.autoPlace) this.automation.autoPlace = { ...this.automation.autoPlace, ...patch.autoPlace }
    if (patch.autoDrop) {
      this.automation.autoDrop = {
        ...this.automation.autoDrop,
        ...patch.autoDrop,
        blacklist: Array.isArray(patch.autoDrop.blacklist)
          ? patch.autoDrop.blacklist.map(s => String(s).trim().toLowerCase()).filter(Boolean)
          : this.automation.autoDrop.blacklist
      }
    }
    if (patch.autoTotem) this.automation.autoTotem = { ...this.automation.autoTotem, ...patch.autoTotem }
    if (patch.antiAfkPro) this.automation.antiAfkPro = { ...this.automation.antiAfkPro, ...patch.antiAfkPro }
    if (this.status === 'spawned') {
      this._startAutomationLoops()
    }
    this.saveToProfile()
    return this.automation
  }

  saveToProfile () {
    try {
      profileStore.upsertProfile({
        name: this.config.name || this.config.host,
        host: this.config.host,
        port: this.config.port,
        version: this.config.version,
        username: this.config.username,
        offline: !!this.config.offline,
        proxyId: this.proxyId || null,
        autoReconnect: this.autoReconnect,
        autoEat: this.autoEat,
        afk: this.afk,
        autoSell: this.autoSell,
        autoPay: this.autoPay,
        autoPayTarget: this.autoPayTarget,
        autoPayIntervalMin: Math.round((this._autoPayIntervalMs || 600000) / 60000),
        pacing: this.pacing,
        safety: this.safety,
        automation: this.automation
      })
    } catch (_) {}
  }

  _evaluateStrangerSafety (username, dist) {
    if (!username || !this.safety) return false
    if (this.isFriend(username)) return false
    const maxRadius = Number(this.safety.strangerRadius) || 24
    if (dist != null && dist > maxRadius) return false
    const act = this.safety.strangerAction || 'alert'
    if (act === 'none') return false

    const now = Date.now()
    if (this._lastStrangerAlertAt && now - this._lastStrangerAlertAt < 5000) return false
    this._lastStrangerAlertAt = now

    const distText = dist != null ? `${dist.toFixed(1)}m` : '?m'
    this.pushChat({ system: true, message: `🛡️ Safety Shield: ${username} (${distText}) bukan teman -> aksi: ${act}` })
    botEvents.emit('safety_alert', { bot: this, kind: 'stranger', username, distance: dist, action: act })

    if (act === 'pause') {
      this.setPaused(true)
    } else if (act === 'sneak') {
      this.toggleSneak(true)
    } else if (act === 'home') {
      if (this.container.open) this.closeContainerAsync().catch(() => {})
      this.chatSend(this.safety.homeCommand || '/home')
    } else if (act === 'disconnect') {
      this.disconnect()
    }
    return true
  }

  _checkToolDurabilityGuard () {
    const minDur = Math.max(0, Number(this.safety?.minDurabilityStop) || 0)
    if (minDur <= 0) return true
    const held = this.inventory[this.selectedHotbarSlot]
    const simple = this._simplifySlot(held)
    if (!simple || simple.durability == null) return true
    if (simple.durability > minDur) return true

    if (this.safety?.autoSwitchPickaxe) {
      for (let i = 0; i < 36; i++) {
        if (i === this.selectedHotbarSlot) continue
        const s = this._simplifySlot(this.inventory[i])
        if (!s || s.durability == null) continue
        if (/pickaxe|drill/i.test(simple.name) && /pickaxe|drill/i.test(s.name) && s.durability > minDur) {
          if (i < 9) {
            this.selectHotbarSlot(i, true)
          } else {
            this.swapSlots(i, this.selectedHotbarSlot)
          }
          this.pushChat({ system: true, message: `🛡️ Auto-switch ke ${s.name} di slot #${i + 1} (durability ${s.durability}).` })
          return true
        }
      }
    }

    const now = Date.now()
    if (!this._lastDurabilityAlertAt || now - this._lastDurabilityAlertAt > 15000) {
      this._lastDurabilityAlertAt = now
      this.pushChat({ system: true, message: `⚠️ Tool ${simple.name} kritis (${simple.durability}/${simple.maxDurability}), menghentikan AFK Miner!` })
      if (this.safety?.alertLowDurability) {
        botEvents.emit('safety_alert', {
          bot: this,
          kind: 'low_durability',
          tool: simple.name,
          durability: simple.durability,
          maxDurability: simple.maxDurability
        })
      }
    }
    return false
  }

  _startAutomationLoops () {
    this._stopAutomationLoops()
    if (this.status !== 'spawned' || !this.client) return

    if (this.automation?.afkMiner?.enabled) {
      const tickMiner = async () => {
        if (!this.automation?.afkMiner?.enabled || this.status !== 'spawned' || this._disconnected) return
        if (!this.paused && !this._selling && !this.container.open && !this._eating && !this.quarryMiner?._mining && !this.schematicBuilder?._building) {
          if (!this._checkToolDurabilityGuard()) {
            this.automation.afkMiner.enabled = false
            return
          }
          if (!this._breaking && this._warmedUp()) {
            const targetBlk = this._raycastTargetBlock(4.2)
            if (targetBlk) {
              await this.breakBlockAt(targetBlk.x, targetBlk.y, targetBlk.z, targetBlk.face, null, 4000).catch(() => {})
            } else {
              this.attack()
            }
          }
        }
        const delay = Math.max(120, Number(this.automation.afkMiner.intervalMs) || 260) + Math.floor(Math.random() * 90)
        this._afkMinerTimer = setTimeout(tickMiner, delay)
      }
      this._afkMinerTimer = setTimeout(tickMiner, 600)
    }

    if (this.automation?.mobGrinder?.enabled) {
      const tickMob = () => {
        if (!this.automation?.mobGrinder?.enabled || this.status !== 'spawned' || this._disconnected) return
        if (!this.paused && !this.container.open && !this._eating && this._warmedUp()) {
          const maxR = Math.max(2.0, Math.min(5.0, Number(this.automation.mobGrinder.range) || 4.0))
          let nearest = null
          let bestD = Infinity
          for (const [rid, ent] of this.entities) {
            if (!ent || ent.kind !== 'mob' || !ent.position || !this.position) continue
            const d = dist3(this.position, ent.position)
            if (d <= maxR && d < bestD) {
              bestD = d
              nearest = { id: ent.runtimeId ?? BigInt(rid), name: ent.name }
            }
          }
          if (nearest) {
            try {
              this.client.queue('animate', {
                action_id: 'swing_arm',
                runtime_entity_id: this.runtimeId,
                data: 0,
                has_swing_source: false
              })
              this.client.queue('inventory_transaction', {
                transaction: {
                  legacy: { legacy_request_id: 0 },
                  transaction_type: 'item_use_on_entity',
                  actions: [],
                  transaction_data: {
                    entity_runtime_id: nearest.id,
                    action_type: 'attack',
                    hotbar_slot: this.selectedHotbarSlot || 0,
                    held_item: EMPTY_ITEM_V4,
                    player_pos: this.position,
                    click_pos: { x: 0, y: 0, z: 0 }
                  }
                }
              })
            } catch (_) {}
          }
        }
        const mn = Math.max(250, Number(this.automation.mobGrinder.minIntervalMs) || 650)
        const mx = Math.max(mn, Number(this.automation.mobGrinder.maxIntervalMs) || 1100)
        this._mobGrinderTimer = setTimeout(tickMob, mn + Math.floor(Math.random() * (mx - mn + 1)))
      }
      this._mobGrinderTimer = setTimeout(tickMob, 900)
    }

    if (this.automation?.autoPlace?.enabled) {
      const tickPlace = () => {
        if (!this.automation?.autoPlace?.enabled || this.status !== 'spawned' || this._disconnected) return
        if (!this.paused && !this.container.open && !this._eating && this._warmedUp()) {
          const hs = Number(this.automation.autoPlace.hotbarSlot)
          if (hs >= 0 && hs < 9 && hs !== this.selectedHotbarSlot) this.selectHotbarSlot(hs)
          this.placeBlock()
        }
        const base = Math.max(250, Number(this.automation.autoPlace.intervalMs) || 1200)
        this._autoPlaceTimer = setTimeout(tickPlace, base + Math.floor(Math.random() * 180))
      }
      this._autoPlaceTimer = setTimeout(tickPlace, 1200)
    }

    if (this.automation?.commandScheduler?.enabled) {
      const scheduleNextCmd = () => {
        if (!this.automation?.commandScheduler?.enabled || this.status !== 'spawned' || this._disconnected) return
        const sec = Math.max(5, Number(this.automation.commandScheduler.intervalSec) || 300)
        const jit = Math.max(0, Number(this.automation.commandScheduler.jitterSec) || 0)
        const delayMs = (sec * 1000) + Math.floor(Math.random() * (jit * 1000 + 1))
        this._cmdSchedTimer = setTimeout(() => {
          if (this.automation?.commandScheduler?.enabled && this.status === 'spawned' && !this.paused && !this.container.open) {
            const cmd = String(this.automation.commandScheduler.command || '').trim()
            if (cmd) this.chatSend(cmd)
          }
          scheduleNextCmd()
        }, delayMs)
      }
      scheduleNextCmd()
    }

    if (this.automation?.autoDrop?.enabled) {
      const tickDrop = async () => {
        if (!this.automation?.autoDrop?.enabled || this.status !== 'spawned' || this._disconnected) return
        if (!this.paused && !this._selling && !this.container.open && !this._eating && this._warmedUp()) {
          const list = new Set((this.automation.autoDrop.blacklist || []).map(x => String(x).toLowerCase()))
          if (list.size > 0) {
            for (let i = 0; i < 36; i++) {
              if (i === this.selectedHotbarSlot) continue
              const item = this.inventory[i]
              if (isEmptyItem(item)) continue
              const simple = this._simplifySlot(item)
              if (!simple) continue
              const clean = simple.name.toLowerCase()
              if (list.has(clean) && !this._isProtectedItem(item)) {
                await this.dropSlotAsync(i).catch(() => {})
                break
              }
            }
          }
        }
        const delay = Math.max(800, Number(this.automation.autoDrop.intervalMs) || 2500)
        this._autoDropTimer = setTimeout(tickDrop, delay)
      }
      this._autoDropTimer = setTimeout(tickDrop, 1500)
    }

    if (this.automation?.autoTotem?.enabled) {
      const tickTotem = async () => {
        if (!this.automation?.autoTotem?.enabled || this.status !== 'spawned' || this._disconnected) return
        if (!this.paused && !this.container.open && this._warmedUp()) {
          const off = this._simplifySlot(this.offhandItem)
          const hasOffTotem = off && off.name.includes('totem')
          if (!hasOffTotem) {
            for (let i = 0; i < 36; i++) {
              const s = this._simplifySlot(this.inventory[i])
              if (s && s.name.includes('totem')) {
                await this.equipOffhandAsync(i).catch(() => {})
                break
              }
            }
          }
        }
        const delay = Math.max(600, Number(this.automation.autoTotem.intervalMs) || 1200)
        this._autoTotemTimer = setTimeout(tickTotem, delay)
      }
      this._autoTotemTimer = setTimeout(tickTotem, 1200)
    }

    if (this.automation?.antiAfkPro?.enabled) {
      const tickAntiAfk = () => {
        if (!this.automation?.antiAfkPro?.enabled || this.status !== 'spawned' || this._disconnected) return
        if (!this.paused && !this.container.open && !this.autoWalk && !this.quarryMiner?._mining && !this.schematicBuilder?._building && this._warmedUp()) {
          const cfg = this.automation.antiAfkPro
          this._antiAfkStep = (this._antiAfkStep + 1) % 4
          if (cfg.mode === 'strafe_jump' || cfg.mode === 'look_spin') {
            const deltaYaw = (this._antiAfkStep % 2 === 0 ? 1 : -1) * (12 + Math.random() * 14)
            const deltaPitch = (Math.random() - 0.5) * 6
            this.yaw = ((this.yaw + deltaYaw + 540) % 360) - 180
            this.pitch = Math.max(-75, Math.min(75, this.pitch + deltaPitch))
          }
          const setbackCooldown = this._lastSetbackAt && (Date.now() - this._lastSetbackAt) < 120000
          if (cfg.mode === 'strafe_jump' && !setbackCooldown) {
            const curFeet = (this.position?.y || 0) - EYE_HEIGHT
            const right90 = forwardVector(this.yaw + 90)
            const wantRight = this._antiAfkStep % 2 === 1
            const sign = wantRight ? 1 : -1
            const blocked = this._hasSolidBodyCollision(
              this.position.x + right90.x * sign * 0.55,
              curFeet,
              this.position.z + right90.z * sign * 0.55
            )
            if (!blocked) {
              const dir = wantRight ? 'right' : 'left'
              this.setMove(dir, true)
              setTimeout(() => this.setMove(dir, false), 140)
            }
          }
          if (cfg.jump && !setbackCooldown) {
            const curFeet = (this.position?.y || 0) - EYE_HEIGHT
            const headClear = !this._hasSolidBlockAt(this.position.x, curFeet + 2.05, this.position.z)
            if (headClear) this.jump()
          }
          if (cfg.sneak) {
            this.toggleSneak(true)
            setTimeout(() => this.toggleSneak(false), 320)
          }
          if (cfg.swing && this.client) {
            try {
              this.client.queue('animate', {
                action_id: 'swing_arm',
                runtime_entity_id: this.runtimeId || 0n,
                data: 0,
                has_swing_source: false
              })
            } catch (_) {}
          }
        }
        const sec = Math.max(10, Number(this.automation.antiAfkPro.intervalSec) || 45)
        this._antiAfkTimer = setTimeout(tickAntiAfk, sec * 1000 + Math.floor(Math.random() * 2500))
      }
      this._antiAfkTimer = setTimeout(tickAntiAfk, 4000)
    }
  }

  _stopAutomationLoops () {
    for (const k of ['_afkMinerTimer', '_mobGrinderTimer', '_cmdSchedTimer', '_autoPlaceTimer', '_autoDropTimer', '_autoTotemTimer', '_antiAfkTimer']) {
      if (this[k]) {
        clearTimeout(this[k])
        this[k] = null
      }
    }
  }

  setAfk (enabled) {
    this.afk = !!enabled
    if (this.afk) {
      this._startAfk()
    } else {
      this._stopAfk()
    }
    this.saveToProfile()
  }

  _startAfk () {
    if (this._afkTimer) return
    this._afkTimer = setInterval(() => {
      if (this.status !== 'spawned' || !this.client) return
      // jitter kecil: noleh dikit + lompat, cukup lewat player_auth_input
      // yang sudah rutin dikirim tiap tick oleh _tick(); di sini kita cuma
      // ubah state-nya (yaw & jump) supaya kelihatan "aktif" ke server.
      this.turn((Math.random() * 20) - 10, 0)
      const setbackCooldown = this._lastSetbackAt && (Date.now() - this._lastSetbackAt) < 120000
      const curFeet = (this.position?.y || 0) - EYE_HEIGHT
      if (!setbackCooldown && !this._hasSolidBlockAt(this.position.x, curFeet + 2.05, this.position.z)) {
        this.jump()
      }
    }, AFK_INTERVAL_MS)
  }

  _stopAfk () {
    if (this._afkTimer) {
      clearInterval(this._afkTimer)
      this._afkTimer = null
    }
  }

  requestRespawn () {
    if (!this.client || this._disconnected) return
    try {
      const rid = this.runtimeId != null ? BigInt(this.runtimeId) : 0n
      // 1. State 2: client_ready_to_spawn (resmi Minecraft Bedrock saat klik Respawn)
      this.client.queue('respawn', {
        position: this.position || { x: 0, y: 0, z: 0 },
        state: 2,
        runtime_entity_id: rid
      })
      // 2. Player action: respawn (action ID 7)
      this.client.queue('player_action', {
        runtime_entity_id: rid,
        action: 'respawn',
        position: { x: 0, y: 0, z: 0 },
        result_position: { x: 0, y: 0, z: 0 },
        face: 0
      })
      // 3. Cadangan: state 0
      this.client.queue('respawn', {
        position: { x: 0, y: 0, z: 0 },
        state: 0,
        runtime_entity_id: rid
      })
      // 4. Cadangan Geyser / Java command: /respawn
      this.chatSend('/respawn')
    } catch (_) {}
  }

  _startAutoRespawn () {
    if (this._respawnTimer) clearInterval(this._respawnTimer)
    let tries = 0
    this.requestRespawn()
    this._respawnTimer = setInterval(() => {
      tries++
      if (this._disconnected || this.health > 0) {
        clearInterval(this._respawnTimer)
        this._respawnTimer = null
        return
      }
      if (tries > 8) {
        // Jika server menahan layar mati >24 detik, reconnect bot agar kembali spawn hidup (HP 20)
        clearInterval(this._respawnTimer)
        this._respawnTimer = null
        this.pushChat({ system: true, message: 'Respawn macet dari server, auto-reconnect bot...' })
        this.connect()
        return
      }
      this.requestRespawn()
    }, 3000)
  }

  _startHealthWatchdog () {
    this._stopHealthWatchdog()
    this._watchdogTimer = setInterval(() => {
      try {
        this._checkHealthWatchdog()
      } catch (_) {}
    }, 5000)
  }

  _stopHealthWatchdog () {
    if (this._watchdogTimer) {
      clearInterval(this._watchdogTimer)
      this._watchdogTimer = null
    }
  }

  _checkHealthWatchdog () {
    if (this.status !== 'spawned' || !this.client || this._disconnected || this._manualDisconnect) return
    const now = Date.now()

    // 1) Koneksi zombie / membeku: tidak ada SATU PUN paket masuk dari server selama >= 35 detik
    // (server Minecraft aktif selalu mengirim set_time / network_stack_latency setiap 1-5 detik)
    if (this._lastInboundPacketAt > 0 && (now - this._lastInboundPacketAt) >= 35000) {
      const silentSec = Math.round((now - this._lastInboundPacketAt) / 1000)
      this.forceReconnectAndResume(`Koneksi server membeku (${silentSec} detik tanpa paket masuk dari server)`)
      return
    }

    // 2) Server error / anti-cheat freeze: bot aktif mencoba jalan tapi posisinya TIDAK bergeser sama sekali
    // (< 0.15 blok) karena gerakan ditolak server / setback terus-menerus (BUKAN saat sedang bridge atau cari laut!).
    const tryingToMove = Boolean(
      !this.paused &&
      !this.container?.open &&
      this.autoLava?.state !== 'bridging' &&
      this._lastMoveIntentAt > 0 &&
      (now - this._lastMoveIntentAt) <= 6000
    )
    if (!tryingToMove || !this.position) {
      this._moveStuckSince = 0
      this._moveWatchPos = this.position ? { ...this.position } : null
      return
    }

    if (!this._moveWatchPos || dist3(this.position, this._moveWatchPos) >= 0.15) {
      this._moveWatchPos = { ...this.position }
      this._moveStuckSince = now
      return
    }

    if (!this._moveStuckSince) {
      this._moveStuckSince = now
      return
    }

    const stuckMs = now - this._moveStuckSince
    this._setbackHistory = (this._setbackHistory || []).filter(t => now - t < 30000)
    // Hanya reconnect jika benar-benar freeze total (< 0.15 blok) >= 60 detik ATAU setback server >= 15x dalam 30 detik
    if (stuckMs >= 60000) {
      this.forceReconnectAndResume(`Bot membeku tidak bergeser sama sekali (${Math.round(stuckMs / 1000)} detik, error/desync server)`)
      return
    }
    if (this._setbackHistory.length >= 15 && stuckMs >= 25000) {
      this.forceReconnectAndResume(`Bot terkunci setback server (${this._setbackHistory.length}x dalam 30 detik)`)
    }
  }

  forceReconnectAndResume (reason = 'Bot macet / tidak merespon server') {
    if (this._manualDisconnect || this.status === 'connecting') return false
    const now = Date.now()
    if (this._lastForceReconnectAt && (now - this._lastForceReconnectAt) < 20000) return false
    this._lastForceReconnectAt = now
    this._forceOneShotReconnect = true
    if (this.autoLava && this.autoLava._running) {
      this._resumeAutoLavaAfterReconnect = true
    }
    console.warn(`[ISANC Watchdog] bot=${this.config.username}: ${reason} — keluar server lalu masuk ulang...`)
    this.pushChat({ system: true, message: `[Watchdog] ${reason}. Keluar server lalu masuk lagi otomatis...` })
    this.status = 'disconnected'
    this._handleDisconnect(reason, false)
    return true
  }

  _handleDisconnect (reason, isKick = false) {
    this._stopMoveLoop()
    this._stopHealthWatchdog()
    this._stopAfk()
    this._stopAutomationLoops()
    if (this._socksRelay) {
      try { this._socksRelay.close() } catch (_) {}
      this._socksRelay = null
    }
    this._sellLoopGen = (this._sellLoopGen || 0) + 1
    this._sellLoopActive = false
    this._sellSessionOpen = false
    this._selling = false
    const reasonStrPre = String(reason || '')
    if (this.autoLava && this.autoLava._running) {
      if (!this._manualDisconnect && !/\b(banned|ban|blacklisted)\b/i.test(reasonStrPre) && (this.autoReconnect || this._forceOneShotReconnect)) {
        this._resumeAutoLavaAfterReconnect = true
      }
      this.autoLava.stop('Terputus dari server')
    }
    this.signEditor = { open: false, position: null, isFront: true, lines: ['', '', '', ''], inputLine: 0, openedAt: 0 }
    this._signRawNbt = null
    this._signNbtCache.clear()
    this.modalForm = { open: false, formId: null, type: null, title: '', content: '', buttons: [], elements: [], openedAt: 0 }
    this._payNowRequested = false
    this._checkingBal = false
    this._checkingBalSince = 0
    this._waitingBalForPay = null
    this._waitingPayResult = null
    if (this._autoPayTimer) {
      clearInterval(this._autoPayTimer)
      this._autoPayTimer = null
    }
    if (this._autoSellDebounceTimer) {
      clearTimeout(this._autoSellDebounceTimer)
      this._autoSellDebounceTimer = null
    }
    if (this._loginTimer) {
      clearTimeout(this._loginTimer)
      this._loginTimer = null
    }
    if (this._hasEmittedDc) return
    this._hasEmittedDc = true
    this._wasDisconnected = true

    const aliveMs = this._spawnedAt ? (Date.now() - this._spawnedAt) : 0
    if (aliveMs >= 90000) {
      this._consecutiveDisconnects = 0
    } else {
      this._consecutiveDisconnects = (this._consecutiveDisconnects || 0) + 1
    }

    const reasonStr = String(reason || '')
    const lowerReason = reasonStr.toLowerCase()
    console.log(`[ISANC Disconnect] bot=${this.config.username} isKick=${isKick} aliveMs=${aliveMs} streak=${this._consecutiveDisconnects} reason=${reasonStr}`)
    const cleanReason = reasonStr.replace(/§[0-9a-fk-or]/gi, '').replace(/\s+/g, ' ').trim() || 'Disconnected'
    this._recordPacket('SYS', isKick ? 'kick' : 'disconnect', cleanReason)
    this.pushChat({ system: true, message: `${isKick ? 'Di-kick server' : 'Koneksi terputus'}: ${cleanReason}` })
    const isBanned = /\b(banned|ban|blacklisted)\b/i.test(reasonStr)
    const policy = computeReconnectPolicy({
      reasonStr,
      aliveMs,
      consecutiveDisconnects: this._consecutiveDisconnects,
      baseDelayMs: this.reconnectDelay
    })

    if (this.client) {
      try { this.client.close() } catch (_) {}
      this.client = null
    }

    if (!policy.shouldReconnect) {
      this.autoReconnect = false
      if (this._reconnectTimer) {
        clearTimeout(this._reconnectTimer)
        this._reconnectTimer = null
      }
      if (policy.stopReason === 'too_many_prespawn_failures') {
        const stopMsg = `Auto-reconnect dihentikan setelah ${this._consecutiveDisconnects}x gagal sebelum spawn (${reasonStr || 'terminated'}) agar tidak kena rate-limit Xbox/server.`
        console.warn(`[ISANC] ${this.config.username}: ${stopMsg}`)
        this.pushChat({ system: true, message: stopMsg })
      }
    }

    if (isBanned || isKick) {
      economyLedger.recordEvent({
        type: isBanned ? 'ban' : 'kick',
        bot: this.config?.username || this.id,
        note: reasonStr.replace(/§[0-9a-fk-or]/gi, '').replace(/\s+/g, ' ').trim()
      })
    }

    botEvents.emit('disconnect', { bot: this, reason, isKick, isBanned })

    const wantReconnect = (this.autoReconnect || this._forceOneShotReconnect) && !this._manualDisconnect
    if (policy.shouldReconnect && wantReconnect && !this._reconnectTimer) {
      const delay = this._forceOneShotReconnect ? Math.min(policy.delayMs, 6000) : policy.delayMs
      this._forceOneShotReconnect = false
      botEvents.emit('reconnecting', { bot: this, delayMs: delay })
      this._reconnectTimer = setTimeout(() => {
        this._reconnectTimer = null
        if (!this._manualDisconnect && this.status !== 'spawned') {
          console.log(`[ISANC] Auto-reconnecting bot ${this.config.username} (${this.id})...`)
          this.connect()
        }
      }, delay)
    } else {
      this._forceOneShotReconnect = false
    }
  }

  disconnect () {
    this._connectGen = (this._connectGen || 0) + 1
    this._disconnected = true
    this._manualDisconnect = true
    this._forceOneShotReconnect = false
    this._resumeAutoLavaAfterReconnect = false
    this._stopHealthWatchdog()
    if (this._reconnectTimer) {
      clearTimeout(this._reconnectTimer)
      this._reconnectTimer = null
    }
    if (this._loginTimer) {
      clearTimeout(this._loginTimer)
      this._loginTimer = null
    }
    if (this._respawnTimer) {
      clearInterval(this._respawnTimer)
      this._respawnTimer = null
    }
    if (this._autoSellTimer) {
      clearInterval(this._autoSellTimer)
      this._autoSellTimer = null
    }
    if (this._autoPayTimer) {
      clearInterval(this._autoPayTimer)
      this._autoPayTimer = null
    }
    if (this._autoSellDebounceTimer) {
      clearTimeout(this._autoSellDebounceTimer)
      this._autoSellDebounceTimer = null
    }
    this._sellLoopGen = (this._sellLoopGen || 0) + 1
    this._sellLoopActive = false
    this._sellSessionOpen = false
    this._selling = false
    if (this.autoLava && this.autoLava._running) this.autoLava.stop('Terputus dari server')
    this.signEditor = { open: false, position: null, isFront: true, lines: ['', '', '', ''], inputLine: 0, openedAt: 0 }
    this._signRawNbt = null
    this._signNbtCache.clear()
    this.modalForm = { open: false, formId: null, type: null, title: '', content: '', buttons: [], elements: [], openedAt: 0 }
    this._payNowRequested = false
    this._checkingBal = false
    this._checkingBalSince = 0
    this._waitingBalForPay = null
    this._waitingPayResult = null
    this._stopMoveLoop()
    this._stopAfk()
    this._stopAutomationLoops()
    if (this._socksRelay) {
      try { this._socksRelay.close() } catch (_) {}
      this._socksRelay = null
    }
    if (this.schematicBuilder) this.schematicBuilder.pause()
    this._finishWalk(false)
    if (this._pendingPlaceWaiter) {
      clearTimeout(this._pendingPlaceWaiter.timeout)
      this._pendingPlaceWaiter.resolve(false)
      this._pendingPlaceWaiter = null
    }
    clearTimeout(this._breakTimeout)
    clearTimeout(this._pendingBlockTimeout)
    clearTimeout(this._pendingContainerOpenTimeout)
    for (const pending of this._pendingStackRequests.values()) clearTimeout(pending.timeout)
    this._pendingStackRequests.clear()
    try {
      if (this.client) this.client.close()
    } catch (_) {}
    this.status = 'disconnected'
  }
}

function createBot (config, options = {}) {
  const saved = profileStore.findProfileByAccount(config.username, config.host)
  const merged = {
    ...(saved || {}),
    ...config,
    proxyId: config.proxyId !== undefined ? config.proxyId : (saved?.proxyId || null),
    pacing: { ...(saved?.pacing || {}), ...(config.pacing || {}) },
    safety: { ...(saved?.safety || {}), ...(config.safety || {}) },
    automation: {
      afkMiner: { ...(saved?.automation?.afkMiner || {}), ...(config.automation?.afkMiner || {}) },
      mobGrinder: { ...(saved?.automation?.mobGrinder || {}), ...(config.automation?.mobGrinder || {}) },
      commandScheduler: { ...(saved?.automation?.commandScheduler || {}), ...(config.automation?.commandScheduler || {}) },
      autoPlace: { ...(saved?.automation?.autoPlace || {}), ...(config.automation?.autoPlace || {}) }
    }
  }

  // Cegah bot ganda dengan username yang sama (biar gak saling kick di server)
  for (const [existingId, existingBot] of bots.entries()) {
    if (existingBot.config.username === merged.username && existingBot.config.host === merged.host) {
      console.log(`[ISANC] Bot ${merged.username} sudah ada (${existingId}). Menutup instansi lama...`)
      existingBot.disconnect()
      bots.delete(existingId)
    }
  }
  const id = nowId()
  const bot = new Bot(id, merged)
  bots.set(id, bot)
  bot.saveToProfile()
  if (!options.connectLater) {
    bot.connect()
  }
  return id
}

function getBot (id) {
  return bots.get(id) || null
}

function listBots () {
  return Array.from(bots.values()).map(b => b.toStatusJSON())
}

function getAllBotInstances () {
  return Array.from(bots.values())
}

function removeBot (id) {
  const bot = bots.get(id)
  if (!bot) return false
  bot.disconnect()
  bots.delete(id)
  return true
}

function stopAllBots () {
  let count = 0
  for (const bot of bots.values()) {
    bot.disconnect()
    count++
  }
  return count
}

function startSavedFleet ({ includeAll = false } = {}) {
  const profiles = profileStore.listProfiles()
  const startedIds = []
  let delayOffset = 0
  for (const prof of profiles) {
    if (!includeAll && !prof.autoStart) continue
    // Hindari spawn berbarengan (<2s) agar tidak memicu connection throttling
    const already = Array.from(bots.values()).find(
      b => b.config.username.toLowerCase() === prof.username.toLowerCase() && b.status === 'spawned'
    )
    if (already) continue
    const id = createBot(prof, { connectLater: delayOffset > 0 })
    if (delayOffset > 0) {
      const bot = getBot(id)
      setTimeout(() => {
        if (bot && bot.status !== 'spawned' && !bot._manualDisconnect) {
          bot.connect()
        }
      }, delayOffset)
    }
    startedIds.push(id)
    delayOffset += 2500
  }
  return startedIds
}

module.exports = {
  createBot,
  getBot,
  listBots,
  getAllBotInstances,
  removeBot,
  stopAllBots,
  startSavedFleet,
  botEvents,
  Bot
}