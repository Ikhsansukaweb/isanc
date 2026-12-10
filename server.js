'use strict'

try {
  process.loadEnvFile()
} catch (_) {}

require('./lib/netResilience').installAuthNetworkResilience()

const fs = require('fs')
const path = require('path')
const express = require('express')
const cors = require('cors')
const { v4: uuidv4 } = require('uuid')
const {
  createBot,
  getBot,
  listBots,
  getAllBotInstances,
  removeBot,
  stopAllBots,
  startSavedFleet,
  botEvents
} = require('./lib/botManager')
const { proxyPool, profileStore, economyLedger, scriptRunner } = require('./lib/services')
const { TelegramController } = require('./lib/telegramBot')
const { getDiscordWebhook, setDiscordWebhook } = require('./lib/discordNotifier')
const { listSavedSchematics, saveSchematicBuffer, getSchematicPath } = require('./lib/schematicParser')

const PORT = process.env.PORT || 3003
const DB_PATH = path.join(__dirname, 'data', 'servers.json')

const app = express()
app.use(cors())
app.use(express.json())
app.use(express.static(path.join(__dirname, 'public')))

// ---------- JSON "database" sederhana untuk daftar server tersimpan ----------
function readDb () {
  try {
    return JSON.parse(fs.readFileSync(DB_PATH, 'utf8'))
  } catch (e) {
    return { servers: [] }
  }
}
function writeDb (db) {
  fs.writeFileSync(DB_PATH, JSON.stringify(db, null, 2))
}

// ---------- REST API: saved server configs ----------
app.get('/api/servers', (req, res) => {
  res.json(readDb().servers)
})

app.post('/api/servers', (req, res) => {
  const { name, host, port, version, username, offline } = req.body
  if (!host || !username) return res.status(400).json({ error: 'host dan username wajib diisi' })
  const db = readDb()
  const entry = {
    id: uuidv4(),
    name: name || host,
    host,
    port: port || 19132,
    version: version || '',
    username,
    offline: !!offline
  }
  db.servers.push(entry)
  writeDb(db)
  res.json(entry)
})

app.delete('/api/servers/:id', (req, res) => {
  const db = readDb()
  db.servers = db.servers.filter((s) => s.id !== req.params.id)
  writeDb(db)
  res.json({ ok: true })
})

// ---------- REST API: bot control ----------
// Catatan: tidak ada event emitter di botManager, semua status (termasuk
// kode login Microsoft & chat masuk) diambil frontend lewat polling
// GET /api/bot/:id tiap ~1 detik. Lihat toStatusJSON() di lib/botManager.js.

app.get('/api/bots', (req, res) => {
  res.json(listBots())
})

app.post('/api/bot/connect', (req, res) => {
  const { host, port, version, username, offline, proxyId, proxySpec, autoStart, autoSell, autoPay, autoPayTarget } = req.body || {}
  if (!host || !username) return res.status(400).json({ error: 'host dan username wajib diisi' })
  let resolvedProxyId = proxyId || null
  if (!resolvedProxyId && proxySpec) {
    try {
      const added = proxyPool.add(proxySpec)
      resolvedProxyId = added.id
    } catch (err) {
      return res.status(400).json({ error: 'Format proxy salah: ' + err.message })
    }
  }
  const id = createBot({
    host,
    port,
    version,
    username,
    offline,
    proxyId: resolvedProxyId,
    autoStart,
    autoSell,
    autoPay,
    autoPayTarget
  })
  res.json({ id })
})

app.post('/api/bot/:id/connect', (req, res) => {
  const bot = getBot(req.params.id)
  if (!bot) return res.status(404).json({ error: 'bot tidak ditemukan' })
  bot.connect()
  res.json({ ok: true })
})

app.post('/api/bot/:id/pause', (req, res) => {
  const bot = getBot(req.params.id)
  if (!bot) return res.status(404).json({ error: 'bot tidak ditemukan' })
  const paused = bot.setPaused(!!req.body?.paused)
  res.json({ ok: true, paused })
})

app.post('/api/bot/:id/respawn', (req, res) => {
  const bot = getBot(req.params.id)
  if (!bot) return res.status(404).json({ error: 'bot tidak ditemukan' })
  bot.requestRespawn()
  res.json({ ok: true })
})

app.post('/api/bot/:id/autoreconnect', (req, res) => {
  const bot = getBot(req.params.id)
  if (!bot) return res.status(404).json({ error: 'bot tidak ditemukan' })
  const autoReconnect = bot.setAutoReconnect(!!req.body?.enabled)
  res.json({ ok: true, autoReconnect })
})

app.post('/api/bot/:id/autoeat', (req, res) => {
  const bot = getBot(req.params.id)
  if (!bot) return res.status(404).json({ error: 'bot tidak ditemukan' })
  bot.autoEat = !!req.body?.enabled
  bot.saveToProfile()
  res.json({ ok: true, autoEat: bot.autoEat })
})

app.post('/api/bot/:id/proxy', (req, res) => {
  const bot = getBot(req.params.id)
  if (!bot) return res.status(404).json({ error: 'bot tidak ditemukan' })
  const pid = req.body?.proxyId ? String(req.body.proxyId) : null
  if (pid && !proxyPool.get(pid)) {
    return res.status(404).json({ error: 'proxy tidak ditemukan di pool' })
  }
  bot.setProxy(pid)
  res.json({ ok: true, proxyId: bot.proxyId })
})

app.post('/api/bot/:id/pacing', (req, res) => {
  const bot = getBot(req.params.id)
  if (!bot) return res.status(404).json({ error: 'bot tidak ditemukan' })
  const pacing = bot.setPacing(req.body || {})
  res.json({ ok: true, pacing })
})

app.post('/api/bot/:id/safety', (req, res) => {
  const bot = getBot(req.params.id)
  if (!bot) return res.status(404).json({ error: 'bot tidak ditemukan' })
  const safety = bot.setSafety(req.body || {})
  res.json({ ok: true, safety })
})

app.get('/api/friends', (req, res) => {
  res.json({ ok: true, friends: profileStore.getFriends() })
})

app.post('/api/friends', (req, res) => {
  const { username, friends } = req.body || {}
  const updated = Array.isArray(friends) ? profileStore.setFriends(friends) : profileStore.addFriend(username)
  for (const b of getAllBots()) {
    if (b && b.safety) b.safety.whitelist = [...updated]
  }
  res.json({ ok: true, friends: updated })
})

app.delete('/api/friends/:name', (req, res) => {
  const name = decodeURIComponent(req.params.name || '')
  const updated = profileStore.removeFriend(name)
  for (const b of getAllBots()) {
    if (b && b.safety) b.safety.whitelist = [...updated]
  }
  res.json({ ok: true, friends: updated })
})

app.post('/api/bot/:id/automation', (req, res) => {
  const bot = getBot(req.params.id)
  if (!bot) return res.status(404).json({ error: 'bot tidak ditemukan' })
  const automation = bot.setAutomation(req.body || {})
  res.json({ ok: true, automation })
})

app.get('/api/bot/:id/worldslice', (req, res) => {
  const bot = getBot(req.params.id)
  if (!bot) return res.status(404).json({ error: 'bot tidak ditemukan' })
  const hs = req.query.halfSize !== undefined ? Number(req.query.halfSize) : 0
  const yOff = Number(req.query.yOffset) || 0
  const fixedY = (req.query.fixedY !== undefined && req.query.fixedY !== '') ? Number(req.query.fixedY) : null
  res.json({ ok: true, slice: bot.getWorldSlice(hs, yOff, fixedY) })
})

app.get('/api/bot/:id/world3d', (req, res) => {
  const bot = getBot(req.params.id)
  if (!bot) return res.status(404).json({ error: 'bot tidak ditemukan' })
  const radius = req.query.radius !== undefined ? Number(req.query.radius) : 64
  const yBelow = req.query.yBelow !== undefined ? Number(req.query.yBelow) : 64
  const yAbove = req.query.yAbove !== undefined ? Number(req.query.yAbove) : 64
  const cutY = (req.query.cutY !== undefined && req.query.cutY !== '') ? Number(req.query.cutY) : null
  res.json({ ok: true, world3d: bot.getWorld3D(radius, yBelow, yAbove, cutY) })
})

app.get('/api/bot/:id/skin/:key', (req, res) => {
  const bot = getBot(req.params.id)
  if (!bot) return res.status(404).json({ error: 'bot tidak ditemukan' })
  const key = decodeURIComponent(req.params.key || '')
  const uuid = req.query.uuid ? String(req.query.uuid) : null
  const skin = bot.getPlayerSkin(key, uuid)
  if (!skin) return res.status(404).json({ ok: false, error: 'skin belum tersedia' })
  res.json({ ok: true, width: skin.width, height: skin.height, hash: skin.hash, rgbaB64: skin.rgbaB64 })
})

app.post('/api/bot/:id/disconnect', (req, res) => {
  removeBot(req.params.id)
  res.json({ ok: true })
})

app.get('/api/bot/:id', (req, res) => {
  const bot = getBot(req.params.id)
  if (!bot) return res.status(404).json({ error: 'bot tidak ditemukan' })
  res.json(bot.toStatusJSON())
})

app.post('/api/bot/:id/chat', (req, res) => {
  const bot = getBot(req.params.id)
  if (!bot) return res.status(404).json({ error: 'bot tidak ditemukan' })
  bot.chatSend(req.body.message || '')
  res.json({ ok: true })
})

app.post('/api/bot/:id/move', (req, res) => {
  const bot = getBot(req.params.id)
  if (!bot) return res.status(404).json({ error: 'bot tidak ditemukan' })
  bot.setMove(req.body.direction, req.body.active)
  res.json({ ok: true })
})

app.post('/api/bot/:id/look', (req, res) => {
  const bot = getBot(req.params.id)
  if (!bot) return res.status(404).json({ error: 'bot tidak ditemukan' })
  const { yaw = 0, pitch = 0 } = req.body
  bot.turn(yaw, pitch)
  res.json({ ok: true })
})

app.post('/api/bot/:id/jump', (req, res) => {
  const bot = getBot(req.params.id)
  if (!bot) return res.status(404).json({ error: 'bot tidak ditemukan' })
  bot.jump()
  res.json({ ok: true })
})

app.post('/api/bot/:id/sneak', (req, res) => {
  const bot = getBot(req.params.id)
  if (!bot) return res.status(404).json({ error: 'bot tidak ditemukan' })
  bot.toggleSneak(!!req.body.active)
  res.json({ ok: true })
})

app.post('/api/bot/:id/attack', (req, res) => {
  const bot = getBot(req.params.id)
  if (!bot) return res.status(404).json({ error: 'bot tidak ditemukan' })
  bot.attack()
  res.json({ ok: true })
})

app.post('/api/bot/:id/break', async (req, res) => {
  const bot = getBot(req.params.id)
  if (!bot) return res.status(404).json({ error: 'bot tidak ditemukan' })
  const { x, y, z, face, durationMs, timeoutMs } = req.body || {}
  if (x === undefined || y === undefined || z === undefined) {
    return res.status(400).json({ error: 'x, y, z wajib diisi' })
  }
  const broken = await bot.breakBlockAt(x, y, z, face ?? null, durationMs ?? null, timeoutMs ?? null)
  res.json({ ok: true, broken })
})

app.post('/api/bot/:id/place', async (req, res) => {
  const bot = getBot(req.params.id)
  if (!bot) return res.status(404).json({ error: 'bot tidak ditemukan' })
  const { x, y, z, face, clickPos, hotbarSlot } = req.body || {}
  if (x !== undefined && y !== undefined && z !== undefined) {
    const f = face != null ? Number(face) : 1
    const cp = clickPos || { x: 0.5, y: f === 1 ? 1.0 : 0.5, z: 0.5 }
    bot.lookAt(Math.floor(x) + cp.x, Math.floor(y) + cp.y, Math.floor(z) + cp.z)
    await new Promise(r => setTimeout(r, 180))
    const placed = await bot.placeBlockAt({ x: Math.floor(x), y: Math.floor(y), z: Math.floor(z) }, f, cp, hotbarSlot != null ? Number(hotbarSlot) : bot.selectedHotbarSlot, 1500)
    return res.json({ ok: true, placed })
  }
  bot.placeBlock()
  res.json({ ok: true })
})

app.post('/api/bot/:id/goto', (req, res) => {
  const bot = getBot(req.params.id)
  if (!bot) return res.status(404).json({ error: 'bot tidak ditemukan' })
  const { x, y, z } = req.body
  if (x === undefined || z === undefined) return res.status(400).json({ error: 'x dan z wajib diisi' })
  bot.gotoCoordinate(x, y, z)
  res.json({ ok: true })
})

app.post('/api/bot/:id/goto/cancel', (req, res) => {
  const bot = getBot(req.params.id)
  if (!bot) return res.status(404).json({ error: 'bot tidak ditemukan' })
  bot.cancelGoto()
  res.json({ ok: true })
})

app.post('/api/bot/:id/hotbar', (req, res) => {
  const bot = getBot(req.params.id)
  if (!bot) return res.status(404).json({ error: 'bot tidak ditemukan' })
  bot.selectHotbarSlot(req.body.slot)
  res.json({ ok: true })
})

app.post('/api/bot/:id/swap', (req, res) => {
  const bot = getBot(req.params.id)
  if (!bot) return res.status(404).json({ error: 'bot tidak ditemukan' })
  const { sourceSlot, destSlot, sourceContainer, destContainer } = req.body || {}
  bot.swapSlots(sourceSlot, destSlot, sourceContainer, destContainer)
  res.json({ ok: true })
})

app.post('/api/bot/:id/interact', (req, res) => {
  const bot = getBot(req.params.id)
  if (!bot) return res.status(404).json({ error: 'bot tidak ditemukan' })
  bot.useItem()
  res.json({ ok: true })
})

app.post('/api/bot/:id/container/click', (req, res) => {
  const bot = getBot(req.params.id)
  if (!bot) return res.status(404).json({ error: 'bot tidak ditemukan' })
  if (req.body.slot === undefined) return res.status(400).json({ error: 'slot wajib diisi' })
  bot.clickContainerSlot(req.body.slot)
  res.json({ ok: true })
})

app.post('/api/bot/:id/container/open', (req, res) => {
  const bot = getBot(req.params.id)
  if (!bot) return res.status(404).json({ error: 'bot tidak ditemukan' })
  const { x, y, z } = req.body || {}
  bot.openContainer(x, y, z)
  res.json({ ok: true })
})

app.post('/api/bot/:id/container/close', (req, res) => {
  const bot = getBot(req.params.id)
  if (!bot) return res.status(404).json({ error: 'bot tidak ditemukan' })
  bot.closeContainer()
  res.json({ ok: true })
})

app.post('/api/bot/:id/sign', (req, res) => {
  const bot = getBot(req.params.id)
  if (!bot) return res.status(404).json({ error: 'bot tidak ditemukan' })
  try {
    const body = req.body || {}
    if (body.cancel) {
      return res.json(bot.cancelSign())
    }
    const input = Array.isArray(body.lines) ? body.lines : (body.text ?? '')
    const result = bot.submitSign(input)
    res.json(result)
  } catch (err) {
    res.status(400).json({ error: err.message })
  }
})

app.post('/api/bot/:id/form', (req, res) => {
  const bot = getBot(req.params.id)
  if (!bot) return res.status(404).json({ error: 'bot tidak ditemukan' })
  try {
    const body = req.body || {}
    if (body.cancel) {
      return res.json(bot.cancelModalForm())
    }
    const result = bot.submitModalForm(body.response)
    res.json(result)
  } catch (err) {
    res.status(400).json({ error: err.message })
  }
})

app.post('/api/bot/:id/afk', (req, res) => {
  const bot = getBot(req.params.id)
  if (!bot) return res.status(404).json({ error: 'bot tidak ditemukan' })
  bot.setAfk(!!req.body.enabled)
  res.json({ ok: true })
})

app.post('/api/bot/:id/autosell', (req, res) => {
  const bot = getBot(req.params.id)
  if (!bot) return res.status(404).json({ error: 'bot tidak ditemukan' })
  const enabled = bot.setAutoSell(!!req.body.enabled, req.body.intervalMs)
  res.json({ ok: true, autoSell: enabled })
})

app.post('/api/bot/:id/autopay', (req, res) => {
  const bot = getBot(req.params.id)
  if (!bot) return res.status(404).json({ error: 'bot tidak ditemukan' })
  if (req.body.target !== undefined) bot.setAutoPayTarget(req.body.target)
  if (req.body.enabled !== undefined) bot.setAutoPay(!!req.body.enabled)
  res.json({ ok: true, autoPay: bot.autoPay, autoPayTarget: bot.autoPayTarget })
})

app.post('/api/bot/:id/pay', async (req, res) => {
  const bot = getBot(req.params.id)
  if (!bot) return res.status(404).json({ error: 'bot tidak ditemukan' })
  await bot.checkBalanceAndPay()
  res.json({ ok: true })
})

app.post('/api/bot/:id/sell', async (req, res) => {
  const bot = getBot(req.params.id)
  if (!bot) return res.status(404).json({ error: 'bot tidak ditemukan' })
  const result = await bot.executeSellOnce()
  res.json(result)
})

app.get('/api/settings/discord', (req, res) => {
  res.json({ webhookUrl: getDiscordWebhook() })
})

app.post('/api/settings/discord', (req, res) => {
  const ok = setDiscordWebhook(req.body.webhookUrl)
  res.json({ ok, webhookUrl: getDiscordWebhook() })
})

app.get('/api/bot/:id/players', (req, res) => {
  const bot = getBot(req.params.id)
  if (!bot) return res.status(404).json({ error: 'bot tidak ditemukan' })
  const players = bot.getNearbyPlayers()
  res.json({ ok: true, count: players.length, players })
})

// ---------- REST API: Schematic Auto-Builder ----------
app.get('/api/schematics', (req, res) => {
  res.json({ ok: true, files: listSavedSchematics() })
})

app.post('/api/schematics/upload', express.raw({ type: '*/*', limit: '25mb' }), (req, res) => {
  try {
    const fileName = req.headers['x-filename'] || req.query.name || 'schematic.litematic'
    const buf = Buffer.isBuffer(req.body) ? req.body : Buffer.from(req.body || '')
    if (!buf.length) return res.status(400).json({ error: 'file kosong' })
    const saved = saveSchematicBuffer(String(fileName), buf)
    res.json({ ok: true, ...saved })
  } catch (err) {
    res.status(400).json({ error: err.message })
  }
})

app.get('/api/bot/:id/schematic', (req, res) => {
  const bot = getBot(req.params.id)
  if (!bot) return res.status(404).json({ error: 'bot tidak ditemukan' })
  res.json({ ok: true, schematic: bot.schematicBuilder.getSummary() })
})

app.get('/api/bot/:id/schematic/catalog', (req, res) => {
  const bot = getBot(req.params.id)
  if (!bot) return res.status(404).json({ error: 'bot tidak ditemukan' })
  res.json({ ok: true, catalog: bot.schematicBuilder.getStorageCatalog() })
})

app.get('/api/bot/:id/schematic/nearby-containers', async (req, res) => {
  const bot = getBot(req.params.id)
  if (!bot) return res.status(404).json({ error: 'bot tidak ditemukan' })
  const radius = Math.min(32, Math.max(4, Number(req.query.radius) || 24))
  if (bot.position && bot.worldTracker) {
    const px = Math.floor(bot.position.x)
    const py = Math.floor(bot.position.y - 1.5)
    const pz = Math.floor(bot.position.z)
    const requested = bot.worldTracker.requestAreaSubChunks(px - radius, py - 12, pz - radius, px + radius, py + 12, pz + radius)
    if (requested > 0) await new Promise(r => setTimeout(r, 900))
  }
  const containers = bot.worldTracker ? bot.worldTracker.findNearbyContainers(bot.position, radius, 12) : []
  res.json({ ok: true, count: containers.length, containers })
})

app.post('/api/bot/:id/schematic/load', async (req, res) => {
  const bot = getBot(req.params.id)
  if (!bot) return res.status(404).json({ error: 'bot tidak ditemukan' })
  try {
    const filePath = getSchematicPath(req.body.fileName)
    if (!filePath) return res.status(404).json({ error: 'file schematic tidak ditemukan' })
    const summary = await bot.schematicBuilder.loadSchematic(req.body.fileName, filePath)
    res.json({ ok: true, schematic: summary })
  } catch (err) {
    res.status(400).json({ error: err.message })
  }
})

app.post('/api/bot/:id/schematic/origin', (req, res) => {
  const bot = getBot(req.params.id)
  if (!bot) return res.status(404).json({ error: 'bot tidak ditemukan' })
  try {
    const { x, y, z, anchor, nudge, useBotPos } = req.body || {}
    let summary
    if (useBotPos) {
      const p = bot.position || { x: 0, y: 64, z: 0 }
      summary = bot.schematicBuilder.setOrigin(Math.floor(p.x), Math.floor(p.y), Math.floor(p.z), anchor)
    } else if (nudge) {
      summary = bot.schematicBuilder.nudgeOrigin(nudge.dx || 0, nudge.dy || 0, nudge.dz || 0)
    } else if (x === undefined && y === undefined && z === undefined && anchor) {
      summary = bot.schematicBuilder.setCornerAnchor(anchor)
    } else {
      summary = bot.schematicBuilder.setOrigin(x, y, z, anchor)
    }
    res.json({ ok: true, schematic: summary })
  } catch (err) {
    res.status(400).json({ error: err.message })
  }
})

app.post('/api/bot/:id/schematic/rotate', async (req, res) => {
  const bot = getBot(req.params.id)
  if (!bot) return res.status(404).json({ error: 'bot tidak ditemukan' })
  try {
    const summary = bot.schematicBuilder.setRotation(req.body?.rotation ?? 0)
    const scan = bot.schematicBuilder.transformed ? await bot.schematicBuilder.scanArea(1000) : null
    res.json({ ok: true, schematic: summary, scan })
  } catch (err) {
    res.status(400).json({ error: err.message })
  }
})

app.post('/api/bot/:id/schematic/chest', (req, res) => {
  const bot = getBot(req.params.id)
  if (!bot) return res.status(404).json({ error: 'bot tidak ditemukan' })
  try {
    const body = req.body || {}
    if (body.clear) {
      bot.schematicBuilder.clearSupplyChests()
    } else if (body.removeIndex !== undefined) {
      bot.schematicBuilder.removeSupplyChest(body.removeIndex)
    } else if (Array.isArray(body.chests)) {
      bot.schematicBuilder.addSupplyChestsBatch(body.chests)
    } else {
      const { x, y, z } = body
      bot.schematicBuilder.addSupplyChest(x, y, z)
    }
    res.json({ ok: true, schematic: bot.schematicBuilder.getSummary() })
  } catch (err) {
    res.status(400).json({ error: err.message })
  }
})

app.post('/api/bot/:id/schematic/scan', async (req, res) => {
  const bot = getBot(req.params.id)
  if (!bot) return res.status(404).json({ error: 'bot tidak ditemukan' })
  try {
    const scan = await bot.schematicBuilder.scanArea(1200)
    res.json({ ok: true, scan })
  } catch (err) {
    res.status(400).json({ error: err.message })
  }
})

app.post('/api/bot/:id/schematic/scan-chests', async (req, res) => {
  const bot = getBot(req.params.id)
  if (!bot) return res.status(404).json({ error: 'bot tidak ditemukan' })
  try {
    const sb = bot.schematicBuilder
    let openedCount = 0
    for (const ch of sb.supplyChests) {
      const ok = await sb.scanSupplyChest(ch).catch(() => false)
      if (ok) openedCount++
    }
    if (sb.transformed) sb.checkMaterials()
    res.json({ ok: true, openedCount, totalChests: sb.supplyChests.length, schematic: sb.getSummary() })
  } catch (err) {
    res.status(400).json({ error: err.message })
  }
})

app.post('/api/bot/:id/schematic/materials', (req, res) => {
  const bot = getBot(req.params.id)
  if (!bot) return res.status(404).json({ error: 'bot tidak ditemukan' })
  try {
    const materials = bot.schematicBuilder.checkMaterials()
    res.json({ ok: true, materials })
  } catch (err) {
    res.status(400).json({ error: err.message })
  }
})

app.post('/api/bot/:id/schematic/start', async (req, res) => {
  const bot = getBot(req.params.id)
  if (!bot) return res.status(404).json({ error: 'bot tidak ditemukan' })
  try {
    const result = await bot.schematicBuilder.prepareAndStart(req.body || {})
    res.json({ ok: true, result, schematic: bot.schematicBuilder.getSummary() })
  } catch (err) {
    res.status(400).json({ error: err.message })
  }
})

app.post('/api/bot/:id/schematic/pause', (req, res) => {
  const bot = getBot(req.params.id)
  if (!bot) return res.status(404).json({ error: 'bot tidak ditemukan' })
  bot.schematicBuilder.pause()
  res.json({ ok: true, schematic: bot.schematicBuilder.getSummary() })
})

app.post('/api/bot/:id/schematic/stop', (req, res) => {
  const bot = getBot(req.params.id)
  if (!bot) return res.status(404).json({ error: 'bot tidak ditemukan' })
  bot.schematicBuilder.stop(true)
  res.json({ ok: true, schematic: bot.schematicBuilder.getSummary() })
})

// ---------- Auto-dig / Tunnel 3x2 (Cave) ----------
app.post('/api/bot/:id/dig', (req, res) => {
  const bot = getBot(req.params.id)
  if (!bot) return res.status(404).json({ error: 'bot tidak ditemukan' })
  const { action, mode, dir, length, width, height, shardPickaxe, bridgeHoles, stopOnLava, x1, y1, z1, x2, y2, z2 } = req.body || {}
  if (action === 'stop') { bot.quarryMiner.stop(); return res.json({ ok: true, quarry: bot.quarryMiner.getSummary() }) }
  if (action === 'pause') { bot.quarryMiner.pause('user'); return res.json({ ok: true, quarry: bot.quarryMiner.getSummary() }) }
  if (action === 'resume') { bot.quarryMiner.resume(); return res.json({ ok: true, quarry: bot.quarryMiner.getSummary() }) }
  if (action === 'status') return res.json({ ok: true, quarry: bot.quarryMiner.getSummary() })

  if (mode === 'tunnel' && dir && [x1, y1, z1, x2, y2, z2].some(v => typeof v !== 'number')) {
    bot.quarryMiner.startTunnel({
      dir,
      length: Number(length) || 32,
      width: Number(width) || 3,
      height: Number(height) || 3,
      shardPickaxe: shardPickaxe !== undefined ? !!shardPickaxe : true,
      bridgeHoles: bridgeHoles !== undefined ? !!bridgeHoles : true,
      stopOnLava: stopOnLava !== undefined ? !!stopOnLava : true
    }).catch(err => {
      console.error('[dig/tunnel] error:', err && err.message)
    })
    return res.json({ ok: true, quarry: bot.quarryMiner.getSummary() })
  }

  if ([x1, y1, z1, x2, y2, z2].some(v => typeof v !== 'number')) {
    return res.status(400).json({ error: 'butuh x1,y1,z1,x2,y2,z2 (number) atau mode=tunnel&dir=facing atau action=stop|pause|resume|status' })
  }
  bot.quarryMiner.start(x1, y1, z1, x2, y2, z2, {
    mode: mode || 'auto',
    shardPickaxe: shardPickaxe !== undefined ? !!shardPickaxe : true,
    bridgeHoles: bridgeHoles !== undefined ? !!bridgeHoles : true,
    stopOnLava: stopOnLava !== undefined ? !!stopOnLava : true
  }).catch(err => {
    console.error('[dig] error:', err && err.message)
  })
  res.json({ ok: true, quarry: bot.quarryMiner.getSummary() })
})

// ---------- Auto Lava (Order Bucket -> Collect -> Scoop Nether Lava -> /sell) ----------
app.get('/api/bot/:id/autolava', (req, res) => {
  const bot = getBot(req.params.id)
  if (!bot) return res.status(404).json({ error: 'bot tidak ditemukan' })
  res.json({ ok: true, autoLava: bot.autoLava.getSummary() })
})

app.post('/api/bot/:id/autolava/config', (req, res) => {
  const bot = getBot(req.params.id)
  if (!bot) return res.status(404).json({ error: 'bot tidak ditemukan' })
  try {
    const summary = bot.autoLava.configure(req.body || {})
    res.json({ ok: true, autoLava: summary })
  } catch (err) {
    res.status(400).json({ error: err.message })
  }
})

app.post('/api/bot/:id/autolava/start', (req, res) => {
  const bot = getBot(req.params.id)
  if (!bot) return res.status(404).json({ error: 'bot tidak ditemukan' })
  try {
    const summary = bot.autoLava.start(req.body || null)
    res.json({ ok: true, autoLava: summary })
  } catch (err) {
    res.status(400).json({ error: err.message })
  }
})

app.post('/api/bot/:id/autolava/stop', (req, res) => {
  const bot = getBot(req.params.id)
  if (!bot) return res.status(404).json({ error: 'bot tidak ditemukan' })
  const summary = bot.autoLava.stop('Dihentikan pengguna')
  res.json({ ok: true, autoLava: summary })
})

// ---------- Baca blok dari worldTracker (buat verifikasi hasil gali) ----------
app.post('/api/bot/:id/blocks', (req, res) => {
  const bot = getBot(req.params.id)
  if (!bot) return res.status(404).json({ error: 'bot tidak ditemukan' })
  if (!bot.worldTracker) return res.status(400).json({ error: 'worldTracker belum siap' })
  const { x1, y1, z1, x2, y2, z2 } = req.body || {}
  if ([x1, y1, z1, x2, y2, z2].some(v => typeof v !== 'number')) {
    return res.status(400).json({ error: 'butuh x1,y1,z1,x2,y2,z2 (number)' })
  }
  const ax = [Math.min(x1, x2), Math.max(x1, x2)]
  const ay = [Math.min(y1, y2), Math.max(y1, y2)]
  const az = [Math.min(z1, z2), Math.max(z1, z2)]
  if ((ax[1] - ax[0] + 1) * (ay[1] - ay[0] + 1) * (az[1] - az[0] + 1) > 20000) {
    return res.status(400).json({ error: 'volume terlalu besar (maks 20000 blok)' })
  }
  const out = []
  for (let y = ay[0]; y <= ay[1]; y++) {
    for (let x = ax[0]; x <= ax[1]; x++) {
      for (let z = az[0]; z <= az[1]; z++) {
        const b = bot.worldTracker.getBlock(x, y, z)
        out.push({ x, y, z, name: b?.name || null, loaded: !!b?.loaded, solid: !!b?.isSolid })
      }
    }
  }
  res.json({ count: out.length, blocks: out })
})

// ---------- SSE Live Events ----------
app.get('/api/events', (req, res) => {
  res.setHeader('Content-Type', 'text/event-stream')
  res.setHeader('Cache-Control', 'no-cache')
  res.setHeader('Connection', 'keep-alive')
  res.flushHeaders?.()

  const sendEvent = (event, data) => {
    try {
      res.write(`event: ${event}\ndata: ${JSON.stringify(data)}\n\n`)
    } catch (_) {}
  }

  sendEvent('snapshot', { bots: listBots() })

  const onChat = (p) => sendEvent('bot_chat', p)
  const onEco = (p) => sendEvent('economy_update', { bot: p.bot?.config?.username, amount: p.amount })
  const onSafety = (p) => sendEvent('safety_alert', { bot: p.bot?.config?.username, kind: p.kind, username: p.username, action: p.action })
  botEvents.on('bot_chat', onChat)
  botEvents.on('economy_update', onEco)
  botEvents.on('safety_alert', onSafety)

  const timer = setInterval(() => {
    sendEvent('tick', { ts: Date.now(), bots: listBots().length })
  }, 1000)

  req.on('close', () => {
    clearInterval(timer)
    botEvents.off('bot_chat', onChat)
    botEvents.off('economy_update', onEco)
    botEvents.off('safety_alert', onSafety)
  })
})

// ---------- Proxy Pool SOCKS5 UDP ----------
app.get('/api/proxies', (req, res) => {
  res.json({ ok: true, proxies: proxyPool.list(getAllBotInstances()) })
})

app.post('/api/proxies', (req, res) => {
  try {
    const spec = req.body?.spec != null ? req.body.spec : req.body
    const entry = proxyPool.add(spec)
    res.json({ ok: true, proxy: entry })
  } catch (err) {
    res.status(400).json({ error: err.message })
  }
})

app.post('/api/proxies/bulk', (req, res) => {
  try {
    const out = proxyPool.addBulk(req.body?.list || '')
    res.json({ ok: true, ...out })
  } catch (err) {
    res.status(400).json({ error: err.message })
  }
})

app.post('/api/proxies/:id/test', async (req, res) => {
  try {
    const probeHost = req.body?.probeHost || 'Donutsmp.net'
    const probePort = Number(req.body?.probePort) || 19132
    const tested = await proxyPool.test(req.params.id, { probeHost, probePort })
    res.json({ ok: tested.status !== 'ERROR', proxy: tested })
  } catch (err) {
    res.status(404).json({ error: err.message })
  }
})

app.post('/api/proxies/test-all', async (req, res) => {
  const probeHost = req.body?.probeHost || 'Donutsmp.net'
  const probePort = Number(req.body?.probePort) || 19132
  const results = await proxyPool.testAll({ probeHost, probePort })
  res.json({ ok: true, proxies: results })
})

app.post('/api/proxies/remove-dead', (req, res) => {
  const removed = proxyPool.removeDead()
  res.json({ ok: true, removed })
})

app.post('/api/proxies/auto-assign', (req, res) => {
  const maxPerIp = Math.max(1, Number(req.body?.maxPerIp) || profileStore.getAppConfig().maxBotsPerProxy || 2)
  const bots = getAllBotInstances()
  let assigned = 0
  for (const b of bots) {
    const picked = proxyPool.pickLeastLoaded(bots, maxPerIp)
    if (picked) {
      b.setProxy(picked.id)
      assigned++
    }
  }
  res.json({ ok: true, assigned })
})

app.delete('/api/proxies/:id', (req, res) => {
  const ok = proxyPool.remove(req.params.id)
  if (!ok) return res.status(404).json({ error: 'Proxy tidak ditemukan' })
  res.json({ ok: true })
})

// ---------- Fleet Profiles & App Settings ----------
app.get('/api/profiles', (req, res) => {
  res.json({ ok: true, profiles: profileStore.listProfiles() })
})

app.post('/api/profiles', (req, res) => {
  try {
    const prof = profileStore.upsertProfile(req.body || {})
    res.json({ ok: true, profile: prof })
  } catch (err) {
    res.status(400).json({ error: err.message })
  }
})

app.delete('/api/profiles/:id', (req, res) => {
  const ok = profileStore.removeProfile(req.params.id)
  if (!ok) return res.status(404).json({ error: 'Profile tidak ditemukan' })
  res.json({ ok: true })
})

app.post('/api/fleet/start-all', (req, res) => {
  const includeAll = req.body?.includeAll !== false
  const startedIds = startSavedFleet({ includeAll })
  res.json({ ok: true, startedCount: startedIds.length, startedIds })
})

app.post('/api/fleet/stop-all', (req, res) => {
  const stoppedCount = stopAllBots()
  res.json({ ok: true, stoppedCount })
})

app.get('/api/settings/app', (req, res) => {
  const cfg = profileStore.getAppConfig()
  cfg.discordWebhookUrl = cfg.discordWebhookUrl || getDiscordWebhook() || ''
  res.json({ ok: true, config: cfg })
})

app.post('/api/settings/app', (req, res) => {
  const updated = profileStore.updateAppConfig(req.body || {})
  if (req.body?.discordWebhookUrl !== undefined) {
    setDiscordWebhook(req.body.discordWebhookUrl)
  }
  res.json({ ok: true, config: updated })
})

// ---------- Script Executor ----------
app.get('/api/scripts', (req, res) => {
  res.json({ ok: true, files: scriptRunner.listScripts(), state: scriptRunner.getState() })
})

app.post('/api/scripts', (req, res) => {
  try {
    const savedName = scriptRunner.saveScript(req.body?.name, req.body?.content)
    res.json({ ok: true, name: savedName })
  } catch (err) {
    res.status(400).json({ error: err.message })
  }
})

app.delete('/api/scripts/:name', (req, res) => {
  try {
    const deleted = scriptRunner.deleteScript(req.params.name)
    res.json({ ok: deleted })
  } catch (err) {
    res.status(400).json({ error: err.message })
  }
})

app.post('/api/scripts/run', async (req, res) => {
  const { botId, code, name } = req.body || {}
  const bot = getBot(botId) || getAllBotInstances()[0]
  if (!bot) return res.status(400).json({ error: 'Tidak ada bot aktif untuk menjalankan script' })
  try {
    const r = await scriptRunner.run(bot, String(code || ''), name || 'custom.js')
    res.json(r)
  } catch (err) {
    res.status(400).json({ error: err.message })
  }
})

app.post('/api/scripts/stop', (req, res) => {
  res.json({ ok: true, stopped: scriptRunner.stop() })
})

// ---------- Economy Ledger ----------
app.get('/api/economy', (req, res) => {
  const hours = Number(req.query.hours) || 24
  res.json({ ok: true, ...economyLedger.getSummary(hours) })
})

process.on('uncaughtException', (err) => {
  console.error('[uncaughtException]', err && err.stack ? err.stack : err)
})
process.on('unhandledRejection', (err) => {
  console.error('[unhandledRejection]', err && err.stack ? err.stack : err)
})

const server = app.listen(PORT, () => {
  console.log(`ISANC server jalan di http://localhost:${PORT}`)
  const cfg = profileStore.getAppConfig()
  if (cfg.discordWebhookUrl) setDiscordWebhook(cfg.discordWebhookUrl)
  if (cfg.autoStartFleet) {
    setTimeout(() => startSavedFleet({ includeAll: false }), 1500)
  }
})

const telegramBot = new TelegramController()
telegramBot.start()

function shutdown () {
  console.log('[ISANC] Mematikan server...')
  telegramBot.stop()
  server.close(() => {
    process.exit(0)
  })
}

process.on('SIGINT', shutdown)
process.on('SIGTERM', shutdown)
