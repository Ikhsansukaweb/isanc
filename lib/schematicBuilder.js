'use strict'

const fs = require('fs')
const path = require('path')
const {
  parseSchematicFile,
  transformSchematic,
  calculateMaterialRequirements,
  blocksMatch,
  itemsMatch,
  isAirBlock,
  isWaterloggedBlock,
  canonicalItemKey,
  getItemStackSize,
  rotationLabel
} = require('./schematicParser')

const STORAGE_DIR = path.join(__dirname, '..', 'data')
const INVENTORY_SAFE_SLOTS = 31 // dari 36 slot tas, sisakan slot buffer (1 stack dirt temporary + pickaxe/sword/swap)
const AUTO_DEPOSIT_THRESHOLD = 28 // otomatis simpan ke chest/shulker saat slot terisi >= 28
const TEMP_BLOCK_ITEM = 'dirt'
const TEMP_BLOCK_REQUIRED = 64 // 1 stack dirt untuk scaffolding temporary
const PLACE_DELAY_MS = 280
const MAX_REACH = 4.2
const MIN_STAND_DIST = 1.85

// 6 tetangga untuk mencari support block saat menaruh block baru
// face = sisi dari block support yang diklik (0=-Y, 1=+Y, 2=-Z, 3=+Z, 4=-X, 5=+X)
const SUPPORT_NEIGHBORS = [
  { dx: 0, dy: -1, dz: 0, face: 1, click: { x: 0.5, y: 1.0, z: 0.5 } }, // taruh di atas block bawah
  { dx: 0, dy: 0, dz: -1, face: 3, click: { x: 0.5, y: 0.5, z: 1.0 } }, // klik sisi +Z block utara
  { dx: 0, dy: 0, dz: 1, face: 2, click: { x: 0.5, y: 0.5, z: 0.0 } },  // klik sisi -Z block selatan
  { dx: -1, dy: 0, dz: 0, face: 5, click: { x: 1.0, y: 0.5, z: 0.5 } }, // klik sisi +X block barat
  { dx: 1, dy: 0, dz: 0, face: 4, click: { x: 0.0, y: 0.5, z: 0.5 } },  // klik sisi -X block timur
  { dx: 0, dy: 1, dz: 0, face: 0, click: { x: 0.5, y: 0.0, z: 0.5 } }   // klik sisi bawah block atas
]

function sleep (ms) {
  return new Promise(r => setTimeout(r, ms))
}

function posKey (x, y, z) {
  return `${x},${y},${z}`
}

class SchematicBuilder {
  constructor (bot, botEvents) {
    this.bot = bot
    this.botEvents = botEvents

    this.state = 'idle' // idle | configuring | blocked | waiting_items | depositing | building | paused | completed
    this.schematic = null // raw parsed schematic
    this.fileName = null
    this.origin = null // { x, y, z } koordinat pojok patokan yang diinput user
    this.cornerAnchor = 'nw' // nw (minX,minZ) | ne (maxX,minZ) | sw (minX,maxZ) | se (maxX,maxZ)
    this.rotation = 0 // 0 | 90 | 180 | 270
    this.transformed = null // hasil transformSchematic()
    this._schemBlockMap = new Map() // posKey -> schematic block
    this._waterloggedKeys = new Set() // posKey block waterlogged yang sudah diisi air
    this._waterlogFailedKeys = new Set()
    this.checkInteriorAir = true // deteksi juga batu/block padat yang menutup bagian dalam schematic

    // Daftar chest / shulker box penyimpanan item schematic
    // [{ x, y, z, kind: 'chest'|'large_chest'|'shulker_box'|'barrel', contents: Map<canonicalItemName, count>, totalSlots, freeSlots, scanned, lastScannedAt }]
    this.supplyChests = []
    this._needChestNotified = false
    this._dropSpot = null

    // Temporary scaffolding block (dirt 1 stack) — dipasang buat jangkau tempat tinggi/menggantung lalu di-break lagi
    this.requireTempBlock = true
    this.tempBlockItem = TEMP_BLOCK_ITEM
    this.tempBlockCount = TEMP_BLOCK_REQUIRED
    this.tempBlocks = [] // [{ x, y, z }]
    this._lastLayerY = null

    // Hasil scan terakhir
    this.lastScan = null
    this.lastMaterials = null
    this.stats = {
      totalBlocks: 0,
      builtBlocks: 0,
      failedBlocks: 0,
      skippedBlocks: 0
    }
    this._failedKeys = new Set()
    this._layerExhaustedYs = new Set()
    this._pendingTempDrops = []
    this._lastMilestone = 0

    // Kontrol loop & watcher
    this._buildRunId = 0
    this._building = false
    this._depositing = false
    this._containerBusy = false
    this._containerQueue = Promise.resolve()
    this._invDebounceTimer = null
    this._blockWatchTimer = null
    this._obstructionPollTimer = null
    this._lastMissingNotifAt = 0
    this._lastBlockedNotifAt = 0
    this._boundBlockChange = (evt) => this._onWorldBlockChange(evt)

    // Muat catatan chest/shulker & konfigurasi schematic tersimpan (tahan restart server)
    this._loadStorageCatalog()
    this._restorePromise = this._restoreSavedSchematic()
  }

  _runContainerTask (fn) {
    const run = async () => {
      this._containerBusy = true
      try {
        return await fn()
      } finally {
        this._containerBusy = false
      }
    }
    const next = this._containerQueue.then(run, run)
    this._containerQueue = next.catch(() => {})
    return next
  }

  _storageFilePath () {
    const safeUser = String(this.bot?.config?.username || 'default').replace(/[^a-zA-Z0-9_-]/g, '_')
    return path.join(STORAGE_DIR, `schematic_storage_${safeUser}.json`)
  }

  _saveStorageCatalog () {
    try {
      if (!fs.existsSync(STORAGE_DIR)) fs.mkdirSync(STORAGE_DIR, { recursive: true })
      const data = {
        updatedAt: Date.now(),
        schematicConfig: this.fileName ? {
          fileName: this.fileName,
          origin: this.origin ? { ...this.origin } : null,
          cornerAnchor: this.cornerAnchor || 'nw',
          rotation: Number(this.rotation || 0),
          checkInteriorAir: Boolean(this.checkInteriorAir)
        } : null,
        supplyChests: this.supplyChests.map(c => ({
          x: c.x,
          y: c.y,
          z: c.z,
          kind: c.kind || 'chest',
          totalSlots: c.totalSlots || 54,
          freeSlots: c.freeSlots ?? 54,
          scanned: Boolean(c.scanned),
          lastScannedAt: c.lastScannedAt || null,
          contents: Array.from((c.contents || new Map()).entries())
        })),
        tempBlocks: this.tempBlocks.slice(0, 500)
      }
      fs.writeFileSync(this._storageFilePath(), JSON.stringify(data, null, 2))
    } catch (_) {}
  }

  _loadStorageCatalog () {
    try {
      const fp = this._storageFilePath()
      if (!fs.existsSync(fp)) return
      const parsed = JSON.parse(fs.readFileSync(fp, 'utf8'))
      if (parsed?.schematicConfig && parsed.schematicConfig.fileName) {
        this._savedSchematicConfig = parsed.schematicConfig
      }
      if (Array.isArray(parsed?.supplyChests)) {
        this.supplyChests = parsed.supplyChests.map(c => ({
          x: Math.floor(Number(c.x)),
          y: Math.floor(Number(c.y)),
          z: Math.floor(Number(c.z)),
          kind: c.kind || 'chest',
          totalSlots: Number(c.totalSlots) || 54,
          freeSlots: c.freeSlots != null ? Number(c.freeSlots) : 54,
          scanned: Boolean(c.scanned),
          lastScannedAt: c.lastScannedAt || null,
          contents: new Map(Array.isArray(c.contents) ? c.contents : [])
        }))
      }
      if (Array.isArray(parsed?.tempBlocks)) {
        this.tempBlocks = parsed.tempBlocks
          .filter(tb => tb && Number.isFinite(Number(tb.x)) && Number.isFinite(Number(tb.y)) && Number.isFinite(Number(tb.z)))
          .map(tb => ({ x: Math.floor(Number(tb.x)), y: Math.floor(Number(tb.y)), z: Math.floor(Number(tb.z)) }))
      }
    } catch (_) {}
  }

  async _restoreSavedSchematic () {
    const cfg = this._savedSchematicConfig
    if (!cfg || !cfg.fileName || this.schematic) return
    try {
      const schemPath = path.join(STORAGE_DIR, 'schematics', cfg.fileName)
      if (!fs.existsSync(schemPath)) return
      const parsed = await parseSchematicFile(schemPath)
      if (!parsed || !parsed.blocks || parsed.blocks.length === 0) return
      if (this.schematic) return // user sudah muat schematic baru sementara parsing berlangsung

      this.schematic = parsed
      this.fileName = cfg.fileName
      this.cornerAnchor = ['nw', 'ne', 'sw', 'se'].includes(cfg.cornerAnchor) ? cfg.cornerAnchor : 'nw'
      this.rotation = Number(cfg.rotation || 0)
      if (typeof cfg.checkInteriorAir === 'boolean') this.checkInteriorAir = cfg.checkInteriorAir
      if (cfg.origin && Number.isFinite(Number(cfg.origin.x)) && Number.isFinite(Number(cfg.origin.y)) && Number.isFinite(Number(cfg.origin.z))) {
        this.origin = {
          x: Math.floor(Number(cfg.origin.x)),
          y: Math.floor(Number(cfg.origin.y)),
          z: Math.floor(Number(cfg.origin.z))
        }
      }
      this._rebuildTransform()
      this.state = 'configuring'
      console.log(`[SchematicRestore] Settingan schematic dipulihkan otomatis: ${this.fileName} origin=(${this.origin?.x},${this.origin?.y},${this.origin?.z}) anchor=${this.cornerAnchor} rot=${this.rotation}`)
    } catch (err) {
      console.warn('[SchematicRestore] Gagal restore settingan:', err.message)
    }
  }

  _detectContainerKind (x, y, z, slotCount = null) {
    const wt = this.bot?.worldTracker
    const wb = wt ? wt.getBlock(x, y, z) : null
    const name = wb && wb.loaded ? String(wb.name || '').toLowerCase() : ''
    if (name.includes('shulker')) return 'shulker_box'
    if (name.includes('barrel')) return 'barrel'
    if (slotCount != null && slotCount >= 54) return 'large_chest'
    if (slotCount === 27 && name.includes('chest')) return 'chest'
    return slotCount === 27 ? 'shulker_or_chest' : 'large_chest'
  }

  getStorageCatalog () {
    const combined = new Map()
    const containers = this.supplyChests.map((c, idx) => {
      const items = Array.from((c.contents || new Map()).entries())
        .filter(([, cnt]) => cnt > 0)
        .map(([itemName, count]) => ({ itemName, count }))
        .sort((a, b) => b.count - a.count)
      for (const it of items) {
        combined.set(it.itemName, (combined.get(it.itemName) || 0) + it.count)
      }
      return {
        index: idx + 1,
        x: c.x,
        y: c.y,
        z: c.z,
        kind: c.kind || 'chest',
        totalSlots: c.totalSlots || 54,
        freeSlots: c.freeSlots ?? 54,
        scanned: Boolean(c.scanned),
        lastScannedAt: c.lastScannedAt || null,
        items
      }
    })
    const totalItems = Array.from(combined.entries())
      .map(([itemName, count]) => ({ itemName, count }))
      .sort((a, b) => b.count - a.count)
    return { containers, totalItems }
  }

  attachWorldListener () {
    if (this.bot.worldTracker) {
      this.bot.worldTracker.removeListener('block_change', this._boundBlockChange)
      this.bot.worldTracker.on('block_change', this._boundBlockChange)
    }
  }

  // -------------------------------------------------------------------------
  // Konfigurasi Schematic (Load, Origin, Rotasi, Chest)
  // -------------------------------------------------------------------------
  async loadSchematic (filePathOrName, fullPath) {
    this.stop(false)
    const targetPath = fullPath || filePathOrName
    const parsed = await parseSchematicFile(targetPath)
    if (!parsed || !parsed.blocks || parsed.blocks.length === 0) {
      throw new Error('Schematic kosong (tidak ada block non-air).')
    }

    this.schematic = parsed
    this.fileName = path.basename(targetPath)
    this.rotation = 0
    this._failedKeys.clear()
    this._lastMilestone = 0
    this._needChestNotified = false
    this.lastScan = null
    this.lastMaterials = null

    // Default origin jika belum diisi: posisi bot saat ini
    if (!this.origin && this.bot.position) {
      this.origin = {
        x: Math.floor(this.bot.position.x),
        y: Math.floor(this.bot.position.y),
        z: Math.floor(this.bot.position.z)
      }
    }

    this._rebuildTransform()
    this.state = 'configuring'
    this._saveStorageCatalog()
    this.bot.pushChat({
      system: true,
      message: `Schematic "${this.fileName}" dimuat (${this.schematic.width}x${this.schematic.height}x${this.schematic.length}, ${this.schematic.blocks.length} block).`
    })
    return this.getSummary()
  }

  setOrigin (x, y, z, anchor = null) {
    const ox = Math.floor(Number(x))
    const oy = Math.floor(Number(y))
    const oz = Math.floor(Number(z))
    if (Number.isNaN(ox) || Number.isNaN(oy) || Number.isNaN(oz)) {
      throw new Error('Koordinat pojok tidak valid.')
    }
    if (anchor && ['nw', 'ne', 'sw', 'se'].includes(String(anchor).toLowerCase())) {
      this.cornerAnchor = String(anchor).toLowerCase()
    }
    this.origin = { x: ox, y: oy, z: oz }
    this._failedKeys.clear()
    this._lastMilestone = 0
    if (this.schematic) {
      this._rebuildTransform()
      this._requestSchematicChunks()
      if (this.state === 'idle' || this.state === 'completed') {
        this.state = 'configuring'
      }
    }
    this._saveStorageCatalog()
    this.bot.pushChat({
      system: true,
      message: `Pojok schematic (${this.cornerAnchor.toUpperCase()}) diatur ke (${ox}, ${oy}, ${oz}), rotasi ${rotationLabel(this.rotation)}.`
    })
    return this.getSummary()
  }

  setCornerAnchor (anchor) {
    const a = String(anchor || 'nw').toLowerCase()
    if (!['nw', 'ne', 'sw', 'se'].includes(a)) {
      throw new Error('Sudut pojok harus salah satu dari: nw, ne, sw, se')
    }
    this.cornerAnchor = a
    this._failedKeys.clear()
    this._lastMilestone = 0
    if (this.schematic && this.origin) {
      this._rebuildTransform()
      this._requestSchematicChunks()
    }
    this._saveStorageCatalog()
    return this.getSummary()
  }

  nudgeOrigin (dx = 0, dy = 0, dz = 0) {
    if (!this.origin) {
      const p = this.bot.position || { x: 0, y: 64, z: 0 }
      this.origin = { x: Math.floor(p.x), y: Math.floor(p.y), z: Math.floor(p.z) }
    }
    return this.setOrigin(this.origin.x + Number(dx || 0), this.origin.y + Number(dy || 0), this.origin.z + Number(dz || 0))
  }

  setRotation (deg) {
    const rot = (((Math.round(Number(deg) / 90) * 90) % 360) + 360) % 360
    this.rotation = rot
    this._failedKeys.clear()
    this._lastMilestone = 0
    if (this.schematic && this.origin) {
      this._rebuildTransform()
      this._requestSchematicChunks()
    }
    this._saveStorageCatalog()
    this.bot.pushChat({
      system: true,
      message: `Arah/rotasi schematic diubah ke ${rotationLabel(rot)}.`
    })
    return this.getSummary()
  }

  toggleCheckInteriorAir () {
    this.checkInteriorAir = !this.checkInteriorAir
    this._saveStorageCatalog()
    return this.checkInteriorAir
  }

  addSupplyChest (x, y, z, kindHint = null) {
    const cx = Math.floor(Number(x))
    const cy = Math.floor(Number(y))
    const cz = Math.floor(Number(z))
    if (Number.isNaN(cx) || Number.isNaN(cy) || Number.isNaN(cz)) {
      throw new Error('Koordinat chest/shulker tidak valid.')
    }
    const existing = this.supplyChests.find(c => c.x === cx && c.y === cy && c.z === cz)
    if (!existing) {
      const detectedKind = kindHint || this._detectContainerKind(cx, cy, cz, null)
      const estSlots = detectedKind === 'shulker_box' || detectedKind === 'barrel' ? 27 : 54
      this.supplyChests.push({
        x: cx,
        y: cy,
        z: cz,
        kind: detectedKind,
        contents: new Map(),
        totalSlots: estSlots,
        freeSlots: estSlots,
        scanned: false,
        lastScannedAt: null
      })
      this._saveStorageCatalog()
    }
    this._needChestNotified = false
    this.bot.pushChat({
      system: true,
      message: `Chest/Shulker penyimpanan #${this.supplyChests.length} ditambahkan di (${cx}, ${cy}, ${cz}).`
    })
    return this.supplyChests
  }

  addSupplyChestsBatch (coords) {
    const added = []
    for (const c of (coords || [])) {
      const before = this.supplyChests.length
      this.addSupplyChest(c.x, c.y, c.z, c.kind || null)
      if (this.supplyChests.length > before) {
        added.push(this.supplyChests[this.supplyChests.length - 1])
      }
    }
    return added
  }

  removeSupplyChest (index) {
    const idx = Number(index)
    if (Number.isInteger(idx) && idx >= 0 && idx < this.supplyChests.length) {
      this.supplyChests.splice(idx, 1)
      this._saveStorageCatalog()
    }
    return this.supplyChests
  }

  clearSupplyChests () {
    this.supplyChests = []
    this._needChestNotified = false
    this._saveStorageCatalog()
  }

  _rebuildTransform () {
    if (!this.schematic || !this.origin) {
      this.transformed = null
      return
    }
    const rot = (((Math.round(Number(this.rotation) / 90) * 90) % 360) + 360) % 360
    const outW = (rot === 90 || rot === 270) ? this.schematic.length : this.schematic.width
    const outL = (rot === 90 || rot === 270) ? this.schematic.width : this.schematic.length

    // Hitung minX, minY, minZ dari pojok patokan (nw/ne/sw/se)
    let minX = this.origin.x
    let minZ = this.origin.z
    if (this.cornerAnchor === 'ne') {
      minX = this.origin.x - Math.max(0, outW - 1)
    } else if (this.cornerAnchor === 'sw') {
      minZ = this.origin.z - Math.max(0, outL - 1)
    } else if (this.cornerAnchor === 'se') {
      minX = this.origin.x - Math.max(0, outW - 1)
      minZ = this.origin.z - Math.max(0, outL - 1)
    }

    this.transformed = transformSchematic(this.schematic, { x: minX, y: this.origin.y, z: minZ }, rot)
    this._schemBlockMap = new Map()
    for (const sb of this.transformed.blocks) {
      this._schemBlockMap.set(posKey(sb.x, sb.y, sb.z), sb)
    }
    this.stats.totalBlocks = this.transformed.blocks.length
  }

  _requestSchematicChunks (force = false) {
    if (!this.transformed || !this.bot.worldTracker) return 0
    const b = this.transformed.bounds
    return this.bot.worldTracker.requestAreaSubChunks(
      b.minX - 2,
      b.minY - 2,
      b.minZ - 2,
      b.maxX + 2,
      b.maxY + 2,
      b.maxZ + 2,
      force
    )
  }

  // -------------------------------------------------------------------------
  // 1. Scan Area & Deteksi Block Penghalang (batu / deepslate / dll)
  // -------------------------------------------------------------------------
  async scanArea (waitForChunksMs = 1400) {
    if (!this.transformed) {
      throw new Error('Pilih schematic & atur koordinat pojok terlebih dahulu.')
    }

    const reqCount = this._requestSchematicChunks(false)
    if (reqCount > 0 && waitForChunksMs > 0) {
      await sleep(waitForChunksMs)
    }

    const wt = this.bot.worldTracker
    // Kalibrasi ID udara (air) dari posisi kaki/kepala bot agar akurat di server Geyser/custom-block
    if (wt && this.bot.position) {
      wt.calibrateAirAtPosition(this.bot.position.x, this.bot.position.y, this.bot.position.z)
    }
    const bounds = this.transformed.bounds
    const schemMap = new Map()
    for (const sb of this.transformed.blocks) {
      schemMap.set(posKey(sb.x, sb.y, sb.z), sb)
    }

    let loadedCount = 0
    let unloadedCount = 0
    let alreadyBuilt = 0
    let needBuild = 0
    const obstructions = [] // { x, y, z, foundBlock, neededBlock } — penghalang non-dirt yg perlu dibersihkan user
    const autoBreakObstructions = [] // { x, y, z, foundBlock, neededBlock } — dirt yg dihancurkan otomatis oleh bot
    const obstructionCounts = new Map()

    // A. Cek semua posisi block yang harus ditaruh schematic
    for (const sb of this.transformed.blocks) {
      const wb = wt.getBlock(sb.x, sb.y, sb.z)
      if (!wb.loaded) {
        unloadedCount++
        needBuild++
        continue
      }
      loadedCount++
      if (blocksMatch(wb.name, sb.name)) {
        alreadyBuilt++
      } else if (!wb.isAir) {
        const entry = {
          x: sb.x,
          y: sb.y,
          z: sb.z,
          foundBlock: wb.name,
          neededBlock: sb.name
        }
        if (this._isAutoBreakableObstruction(wb.name, sb.name)) {
          autoBreakObstructions.push(entry)
        } else {
          obstructions.push(entry)
          obstructionCounts.set(wb.name, (obstructionCounts.get(wb.name) || 0) + 1)
        }
        needBuild++
      } else {
        needBuild++
      }
    }

    // B. Cek ruang kosong (air) di dalam bounding box schematic agar ruangan bawah tanah
    // (mis. Y = -54) juga mendeteksi batu yang menutupi bagian dalam schematic!
    const volume = this.transformed.width * this.transformed.height * this.transformed.length
    if (this.checkInteriorAir && volume <= 250000) {
      for (let y = bounds.minY; y <= bounds.maxY; y++) {
        for (let z = bounds.minZ; z <= bounds.maxZ; z++) {
          for (let x = bounds.minX; x <= bounds.maxX; x++) {
            const key = posKey(x, y, z)
            if (schemMap.has(key)) continue
            const wb = wt.getBlock(x, y, z)
            if (!wb.loaded) continue
            if (!wb.isAir) {
              const entry = {
                x,
                y,
                z,
                foundBlock: wb.name,
                neededBlock: 'air'
              }
              if (this._isAutoBreakableObstruction(wb.name, 'air')) {
                autoBreakObstructions.push(entry)
              } else {
                obstructions.push(entry)
                obstructionCounts.set(wb.name, (obstructionCounts.get(wb.name) || 0) + 1)
              }
            }
          }
        }
      }
    }

    // Urutkan penghalang dari Y terbawah lalu terdekat ke pojok
    obstructions.sort((a, b) => (a.y - b.y) || (a.x - b.x) || (a.z - b.z))
    autoBreakObstructions.sort((a, b) => (b.y - a.y) || (a.x - b.x) || (a.z - b.z))

    const byBlock = Array.from(obstructionCounts.entries())
      .map(([name, count]) => ({ name, count }))
      .sort((a, b) => b.count - a.count)

    this.stats.totalBlocks = this.transformed.blocks.length
    this.stats.builtBlocks = alreadyBuilt

    const result = {
      at: Date.now(),
      totalBlocks: this.transformed.blocks.length,
      loadedCount,
      unloadedCount,
      alreadyBuilt,
      needBuild,
      obstructed: obstructions.length > 0,
      obstructionCount: obstructions.length,
      autoBreakCount: autoBreakObstructions.length,
      autoBreakObstructions: autoBreakObstructions.slice(0, 500),
      byBlock,
      obstructions: obstructions.slice(0, 50), // simpan 50 pertama untuk ditampilkan
      allLoaded: unloadedCount === 0
    }
    this.lastScan = result
    return result
  }

  _isAutoBreakableObstruction (foundBlock, neededBlock = 'air') {
    if (!foundBlock) return false
    const cleanFound = String(foundBlock).replace(/^minecraft:/, '').toLowerCase()
    if (cleanFound !== 'dirt' && !itemsMatch(foundBlock, this.tempBlockItem)) return false
    if (neededBlock && neededBlock !== 'air' && blocksMatch(foundBlock, neededBlock)) return false
    return true
  }

  _queueAutoBreakDirtObstructions (list) {
    if (!Array.isArray(list) || list.length === 0) return 0
    const existing = new Set(this.tempBlocks.map(tb => posKey(tb.x, tb.y, tb.z)))
    let added = 0
    for (const o of list) {
      if (!o || typeof o.x !== 'number') continue
      const k = posKey(o.x, o.y, o.z)
      if (existing.has(k)) continue
      existing.add(k)
      this.tempBlocks.push({ x: o.x, y: o.y, z: o.z })
      added++
    }
    if (added > 0) this._saveStorageCatalog()
    return added
  }

  // -------------------------------------------------------------------------
  // 2. Hitung Kebutuhan Item (Inventory + Supply Chest) & Cek Overflow Tas
  // -------------------------------------------------------------------------
  _getInventoryItemCounts () {
    const counts = new Map()
    let occupiedSlots = 0
    for (let i = 0; i < 36; i++) {
      const slot = this.bot.inventory[i]
      if (!slot || !slot.network_id) continue
      occupiedSlots++
      const simple = this.bot._simplifySlot(slot)
      if (!simple || !simple.name) continue
      const key = canonicalItemKey(simple.name)
      counts.set(key, (counts.get(key) || 0) + (simple.count || 1))
    }
    return { counts, occupiedSlots }
  }

  _getChestItemCounts () {
    const counts = new Map()
    for (const ch of this.supplyChests) {
      for (const [k, cnt] of ch.contents.entries()) {
        counts.set(k, (counts.get(k) || 0) + cnt)
      }
    }
    return counts
  }

  _getRemainingUnbuiltBlocks () {
    if (!this.transformed) return []
    const wt = this.bot.worldTracker
    const remaining = []
    for (const sb of this.transformed.blocks) {
      const wb = wt ? wt.getBlock(sb.x, sb.y, sb.z) : null
      if (wb && wb.loaded && blocksMatch(wb.name, sb.name)) continue
      remaining.push(sb)
    }
    return remaining
  }

  checkMaterials () {
    if (!this.transformed) {
      throw new Error('Pilih schematic & atur koordinat pojok terlebih dahulu.')
    }

    const remainingBlocks = this._getRemainingUnbuiltBlocks()
    const wt = this.bot.worldTracker
    const doneWaterlogKeys = new Set(this._waterloggedKeys)
    const remainingSet = new Set(remainingBlocks.map(b => posKey(b.x, b.y, b.z)))
    let extraWaterlogCount = 0
    for (const sb of this.transformed.blocks) {
      const k = posKey(sb.x, sb.y, sb.z)
      const wb = wt ? wt.getBlock(sb.x, sb.y, sb.z) : null
      if (wb && wb.loaded && wb.isWaterlogged) {
        doneWaterlogKeys.add(k)
        this._waterloggedKeys.add(k)
        continue
      }
      if (remainingSet.has(k)) continue
      if (isWaterloggedBlock(sb) && !doneWaterlogKeys.has(k)) {
        extraWaterlogCount++
      }
    }
    const req = calculateMaterialRequirements(remainingBlocks, doneWaterlogKeys)
    if (extraWaterlogCount > 0) {
      const existingWater = req.items.find(it => itemsMatch(it.itemName, 'water_bucket'))
      if (existingWater) {
        const oldSlots = existingWater.slots
        existingWater.count += extraWaterlogCount
        existingWater.slots = Math.ceil(existingWater.count / existingWater.stackSize)
        req.totalSlots += (existingWater.slots - oldSlots)
      } else {
        const stackSize = getItemStackSize('water_bucket')
        const slots = Math.ceil(extraWaterlogCount / stackSize)
        req.items.push({ itemName: 'water_bucket', count: extraWaterlogCount, stackSize, slots })
        req.totalSlots += slots
      }
      req.items.sort((a, b) => b.count - a.count)
    }
    const { counts: invCounts, occupiedSlots } = this._getInventoryItemCounts()
    const chestCounts = this._getChestItemCounts()

    // Selalu tambahkan 1 stack temporary block (dirt 64) untuk scaffolding saat build posisi tinggi/susah dijangkau
    const reqItems = req.items.map(it => ({ ...it }))
    let totalSlotsWithTemp = req.totalSlots
    if (this.requireTempBlock && remainingBlocks.length > 0) {
      const existingTemp = reqItems.find(it => itemsMatch(it.itemName, this.tempBlockItem))
      if (existingTemp) {
        const oldSlots = existingTemp.slots
        existingTemp.count += this.tempBlockCount
        existingTemp.slots = Math.ceil(existingTemp.count / existingTemp.stackSize)
        existingTemp.includesTempBlock = true
        totalSlotsWithTemp += (existingTemp.slots - oldSlots)
      } else {
        const tempStack = getItemStackSize(this.tempBlockItem)
        const tempSlots = Math.ceil(this.tempBlockCount / tempStack)
        reqItems.unshift({
          itemName: this.tempBlockItem,
          count: this.tempBlockCount,
          stackSize: tempStack,
          slots: tempSlots,
          isTempBlock: true
        })
        totalSlotsWithTemp += tempSlots
      }
    }

    const list = []
    const missing = []
    let readyCount = 0

    for (const item of reqItems) {
      let haveInv = 0
      for (const [k, v] of invCounts.entries()) {
        if (itemsMatch(k, item.itemName)) haveInv += v
      }
      let haveChest = 0
      for (const [k, v] of chestCounts.entries()) {
        if (itemsMatch(k, item.itemName)) haveChest += v
      }

      const haveTotal = haveInv + haveChest
      // Untuk temporary block (dirt scaffolding) yang bukan bahan permanen schematic:
      // minta 1 stack (64) kalau belum ada (< 16), tapi kalau bot sudah pegang >= 16
      // (mis. sisa 63 karena 1 sudah terpasang di dunia) tetap dianggap SIAP agar tidak nyangkut!
      let miss = Math.max(0, item.count - haveTotal)
      if (item.isTempBlock && !item.includesTempBlock && haveTotal >= Math.min(item.count, 16)) {
        miss = 0
      }
      const entry = {
        itemName: item.itemName,
        needed: item.count,
        haveInv,
        haveChest,
        haveTotal,
        missing: miss,
        stackSize: item.stackSize,
        slotsNeeded: item.slots,
        missingStacks: Math.ceil(miss / item.stackSize),
        isTempBlock: Boolean(item.isTempBlock),
        includesTempBlock: Boolean(item.includesTempBlock)
      }
      list.push(entry)
      if (miss > 0) missing.push(entry)
      else readyCount++
    }

    const needsChest = totalSlotsWithTemp > INVENTORY_SAFE_SLOTS
    const overflowSlots = Math.max(0, totalSlotsWithTemp - INVENTORY_SAFE_SLOTS)
    const largeChestsNeeded = Math.ceil(overflowSlots / 54)
    const shulkersNeeded = Math.ceil(overflowSlots / 27)
    const registeredChestCapacity = this.supplyChests.reduce((acc, c) => acc + (c.totalSlots || 54), 0)
    const registeredChestFreeSlots = this.supplyChests.reduce((acc, c) => acc + (c.freeSlots ?? 54), 0)
    const result = {
      at: Date.now(),
      totalRemainingBlocks: remainingBlocks.length,
      totalSlotsNeeded: totalSlotsWithTemp,
      overflowSlots,
      largeChestsNeeded,
      shulkersNeeded,
      tempBlockItem: this.tempBlockItem,
      tempBlockCount: this.tempBlockCount,
      registeredChestCount: this.supplyChests.length,
      registeredChestCapacity,
      registeredChestFreeSlots,
      inventorySafeSlots: INVENTORY_SAFE_SLOTS,
      inventoryOccupiedSlots: occupiedSlots,
      needsChest,
      hasChestConfigured: this.supplyChests.length > 0,
      hasEnoughChestCapacity: !needsChest || registeredChestCapacity >= overflowSlots,
      ready: missing.length === 0,
      readyItemsCount: readyCount,
      totalItemTypes: list.length,
      items: list,
      missing
    }
    this.lastMaterials = result
    return result
  }

  // -------------------------------------------------------------------------
  // 3. Flow Utama: Cek Area -> Cek Bahan -> Tunggu Drop / Chest -> Auto-Build
  // -------------------------------------------------------------------------
  async prepareAndStart (options = {}) {
    if (!this.transformed) {
      throw new Error('Pilih schematic & atur koordinat pojok terlebih dahulu.')
    }
    if (this.bot.status !== 'spawned') {
      throw new Error('Bot belum spawn di server.')
    }

    this.attachWorldListener()
    this._dropSpot = this.bot.position ? { ...this.bot.position } : null

    // 1. Scan area untuk penghalang (batu / block lain). Block dirt penghalang dihancurkan bot otomatis.
    const scan = await this.scanArea(1500)
    if (scan.autoBreakObstructions && scan.autoBreakObstructions.length > 0) {
      this._queueAutoBreakDirtObstructions(scan.autoBreakObstructions)
    }

    if (scan.obstructed && !options.ignoreObstructions) {
      this.state = 'blocked'
      this._startObstructionWatcher()
      this._emitBlocked(scan, true)
      return { action: 'blocked', scan }
    }

    // 2. Scan isi chest yang terdaftar jika belum pernah discan
    for (const ch of this.supplyChests) {
      if (!ch.scanned) {
        await this.scanSupplyChest(ch).catch(() => {})
      }
    }

    // 3. Cek kelengkapan item & kapasitas inventory
    const mat = this.checkMaterials()

    if (mat.needsChest && !mat.hasChestConfigured) {
      this._needChestNotified = true
      this.botEvents.emit('schematic_need_chest', {
        bot: this.bot,
        builder: this,
        materials: mat
      })
    }

    if (!mat.ready && !options.allowPartial) {
      this.state = 'waiting_items'
      this._emitMissingItems(mat, true)
      return { action: 'waiting_items', scan, materials: mat }
    }

    // 4. Semua siap (area bersih & item lengkap) -> otomatis mulai build!
    this._allowPartial = Boolean(options.allowPartial)
    this.startBuild()
    return { action: 'building', scan, materials: mat }
  }

  // Dipanggil dari Bot saat inventory_content / inventory_slot berubah (player drop item ke bot!)
  onInventoryUpdated () {
    if (this._depositing || this._building || this._containerBusy) return
    if (this.state !== 'waiting_items' && this.state !== 'configuring') return
    if (!this.transformed) return

    clearTimeout(this._invDebounceTimer)
    this._invDebounceTimer = setTimeout(async () => {
      if (this._depositing || this._building || this._containerBusy) return
      if (this.state !== 'waiting_items' && this.state !== 'configuring') return
      try {
        const mat = this.checkMaterials()

        // Cek apakah tas bot sudah hampir penuh -> OTOMATIS simpan dulu ke chest/shulker & catat isinya!
        if (mat.inventoryOccupiedSlots >= AUTO_DEPOSIT_THRESHOLD) {
          if (this.supplyChests.length > 0) {
            await this.depositExcessToChest()
            return
          } else if (!this._needChestNotified) {
            this._needChestNotified = true
            this.botEvents.emit('schematic_need_chest', {
              bot: this.bot,
              builder: this,
              materials: mat,
              reason: 'Tas bot sudah penuh saat menerima drop item! Kirim koordinat chest/shulker.'
            })
            return
          }
        }

        // Jika dalam mode menunggu item & semua bahan (+ 1 stack dirt temporary) sudah lengkap -> auto-build!
        if (this.state === 'waiting_items' && mat.ready) {
          const scan = await this.scanArea(600)
          if (scan.autoBreakObstructions && scan.autoBreakObstructions.length > 0) {
            this._queueAutoBreakDirtObstructions(scan.autoBreakObstructions)
          }
          if (scan.obstructed) {
            this.state = 'blocked'
            this._startObstructionWatcher()
            this._emitBlocked(scan, true)
            return
          }
          this.botEvents.emit('schematic_auto_start', {
            bot: this.bot,
            builder: this,
            materials: mat
          })
          this.startBuild()
        }
      } catch (_) {}
    }, 1500)
  }

  // Dipanggil otomatis ketika ada block berubah di sekitar schematic (player membukakan batu)
  _onWorldBlockChange (evt) {
    if (this.state !== 'blocked' || !this.transformed) return
    const b = this.transformed.bounds
    if (evt.x < b.minX || evt.x > b.maxX || evt.y < b.minY || evt.y > b.maxY || evt.z < b.minZ || evt.z > b.maxZ) {
      return
    }
    clearTimeout(this._blockWatchTimer)
    this._blockWatchTimer = setTimeout(() => {
      this._recheckObstructionsAuto()
    }, 1800)
  }

  _startObstructionWatcher () {
    this._stopObstructionWatcher()
    this._obstructionPollTimer = setInterval(() => {
      if (this.state !== 'blocked') {
        this._stopObstructionWatcher()
        return
      }
      this._recheckObstructionsAuto()
    }, 7000)
  }

  _stopObstructionWatcher () {
    if (this._obstructionPollTimer) {
      clearInterval(this._obstructionPollTimer)
      this._obstructionPollTimer = null
    }
    clearTimeout(this._blockWatchTimer)
  }

  async _recheckObstructionsAuto () {
    if (this.state !== 'blocked' || !this.transformed) return
    try {
      const scan = await this.scanArea(0)
      if (!scan.obstructed) {
        this._stopObstructionWatcher()
        this.botEvents.emit('schematic_area_clear', {
          bot: this.bot,
          builder: this,
          scan
        })
        // Lanjut cek bahan otomatis
        const mat = this.checkMaterials()
        if (mat.needsChest && !mat.hasChestConfigured && !this._needChestNotified) {
          this._needChestNotified = true
          this.botEvents.emit('schematic_need_chest', {
            bot: this.bot,
            builder: this,
            materials: mat
          })
        }
        if (mat.ready) {
          this.botEvents.emit('schematic_auto_start', {
            bot: this.bot,
            builder: this,
            materials: mat
          })
          this.startBuild()
        } else {
          this.state = 'waiting_items'
          this._emitMissingItems(mat, true)
        }
      }
    } catch (_) {}
  }

  _emitBlocked (scan, force = false) {
    const now = Date.now()
    if (!force && now - this._lastBlockedNotifAt < 10000) return
    this._lastBlockedNotifAt = now
    this.botEvents.emit('schematic_blocked', {
      bot: this.bot,
      builder: this,
      scan
    })
  }

  _emitMissingItems (materials, force = false) {
    const now = Date.now()
    if (!force && now - this._lastMissingNotifAt < 10000) return
    this._lastMissingNotifAt = now
    this.botEvents.emit('schematic_missing_items', {
      bot: this.bot,
      builder: this,
      materials
    })
  }

  // -------------------------------------------------------------------------
  // 4. Manajemen Chest (Scan, Deposit Sisa Item, Withdraw Bahan)
  // -------------------------------------------------------------------------
  /**
   * Cek apakah garis pandang 3D dari eyePos ke titik (tx, ty, tz) pada targetBlock bebas halangan solid.
   */
  _hasClearRayToPoint (eyePos, tx, ty, tz, targetBlock, maxDist = 4.25) {
    if (!eyePos || !this.bot?.worldTracker) return true
    const wt = this.bot.worldTracker
    const dist = Math.hypot(tx - eyePos.x, ty - eyePos.y, tz - eyePos.z)
    if (dist > maxDist) return false
    const steps = Math.max(4, Math.ceil(dist * 7))
    for (let i = 1; i < steps; i++) {
      const t = i / steps
      const sx = Math.floor(eyePos.x + (tx - eyePos.x) * t)
      const sy = Math.floor(eyePos.y + (ty - eyePos.y) * t)
      const sz = Math.floor(eyePos.z + (tz - eyePos.z) * t)
      if (targetBlock && sx === targetBlock.x && sy === targetBlock.y && sz === targetBlock.z) return true
      const blk = wt.getBlock(sx, sy, sz)
      if (blk && blk.loaded && blk.isSolid) return false
    }
    return true
  }

  _hasClearRayToContainer (eyePos, chestX, chestY, chestZ) {
    if (!eyePos || !this.bot?.worldTracker || !this.bot._pickOpenFaceForPos) return true
    const targetPos = { x: chestX, y: chestY, z: chestZ }
    const { clickPos } = this.bot._pickOpenFaceForPos(targetPos, true, null)
    return this._hasClearRayToPoint(eyePos, chestX + clickPos.x, chestY + clickPos.y, chestZ + clickPos.z, targetPos, 4.25)
  }

  async _openSupplyContainer (chest) {
    if (!chest || this.bot.status !== 'spawned') return false
    await this._descendToY(chest.y, this._buildRunId)

    // Coba sampai 3 kali dari sisi terbuka yang berbeda (jangan berdiri di atas tutup shulker & wajib jarak <= 4.2!)
    for (let attempt = 0; attempt < 3; attempt++) {
      const walked = await this._walkNearBlock(chest.x, chest.y, chest.z, 2.3, {
        avoidOnTop: true,
        requireClearRay: true,
        attempt
      })
      const pNow = this.bot.position
      const distNow = pNow ? Math.hypot(pNow.x - (chest.x + 0.5), pNow.y - (chest.y + 0.5), pNow.z - (chest.z + 0.5)) : 99
      if ((!walked && distNow > 4.1) || distNow > 4.2) {
        await sleep(250)
        continue
      }

      this.bot.cancelGoto()
      this.bot.toggleSneak(false)
      await sleep(200)

      const opened = await this.bot.openContainerAsync(chest.x, chest.y, chest.z, 4000)
      if (opened) return true

      await sleep(300)
    }
    return false
  }

  async scanSupplyChest (chest) {
    return this._runContainerTask(async () => {
      if (!chest || this.bot.status !== 'spawned') return false
      const opened = await this._openSupplyContainer(chest)
      if (!opened) return false

      await sleep(350)
      this._syncChestContentsFromOpenContainer(chest)
      await this.bot.closeContainerAsync()
      await sleep(200)
      return true
    })
  }

  _syncChestContentsFromOpenContainer (chest) {
    const slots = this.bot.container?.slots || []
    // JANGAN menimpa katalog jika container belum punya daftar slot valid (mis. gagal load atau keburu ditutup)
    if (!this.bot.container?.open || !Array.isArray(slots) || slots.length === 0) {
      return
    }
    const map = new Map()
    let freeSlots = 0
    for (let i = 0; i < slots.length; i++) {
      const s = slots[i]
      if (!s || !s.network_id) {
        freeSlots++
        continue
      }
      const simple = this.bot._simplifySlot(s)
      if (!simple || !simple.name) continue
      const key = canonicalItemKey(simple.name)
      map.set(key, (map.get(key) || 0) + (simple.count || 1))
    }
    chest.contents = map
    chest.totalSlots = slots.length || chest.totalSlots || 54
    chest.kind = this._detectContainerKind(chest.x, chest.y, chest.z, chest.totalSlots)
    chest.freeSlots = freeSlots
    chest.scanned = true
    chest.lastScannedAt = Date.now()
    this._saveStorageCatalog()
  }

  _isRequiredSchematicItem (itemName) {
    if (!this.lastMaterials) {
      if (this.transformed) this.checkMaterials()
    }
    if (!this.lastMaterials) return false
    return this.lastMaterials.items.some(it => itemsMatch(itemName, it.itemName))
  }

  /**
   * Simpan item schematic berlebih dari inventory ke supply chest/shulker box & catat isinya!
   * SELALU pertahankan 1 stack temporary block (dirt) + alat (pickaxe/sword) di tas bot.
   */
  depositExcessToChest (options = {}) {
    return this._runContainerTask(() => this._depositExcessUnlocked(options))
  }

  async _depositExcessUnlocked (options = {}) {
    if (this._depositing || this.supplyChests.length === 0) return { ok: false, moved: 0 }
    const prevState = this.state
    this._depositing = true
    if (!options.silentState) this.state = 'depositing'
    let totalMoved = 0

    try {
      const keepNames = new Set((options.keepItemNames || []).map(n => canonicalItemKey(n)))
      const priorityKeep = options.keepItemNames && options.keepItemNames[0] ? canonicalItemKey(options.keepItemNames[0]) : null
      let reservedTempDirt = 0
      const keptBucketCount = { lava_bucket: 0, water_bucket: 0 }
      const maxKeepBucket = Number(options.maxKeepPerBucket ?? 2)

      // Kumpulkan SEMUA slot tas (9..35 dulu, lalu hotbar 0..8) yang bisa disimpan ke chest/shulker
      const candidateSlots = []
      const scanOrder = []
      for (let i = 9; i < 36; i++) scanOrder.push(i)
      for (let i = 0; i < 9; i++) scanOrder.push(i)

      for (const i of scanOrder) {
        const it = this.bot.inventory[i]
        if (!it || !it.network_id) continue
        if (this.bot._isProtectedItem(it)) continue
        const simple = this.bot._simplifySlot(it)
        if (!simple || !simple.name) continue
        const cname = canonicalItemKey(simple.name)

        // Pertahankan 1 stack dirt untuk temporary scaffolding
        if (this.requireTempBlock && itemsMatch(simple.name, this.tempBlockItem) && reservedTempDirt < this.tempBlockCount) {
          reservedTempDirt += (simple.count || 1)
          continue
        }
        // Batasi ember tunggal (lava_bucket / water_bucket) agar tidak memblokir seluruh 36 slot tas!
        if (cname === 'lava_bucket' || cname === 'water_bucket') {
          const isImmediate = priorityKeep && itemsMatch(cname, priorityKeep)
          if (!isImmediate && keptBucketCount[cname] >= maxKeepBucket) {
            candidateSlots.push(i)
            continue
          }
          if (isImmediate || (keepNames.size > 0 && Array.from(keepNames).some(k => itemsMatch(cname, k)))) {
            keptBucketCount[cname]++
            continue
          }
        }
        // Jangan deposit item yang sedang langsung dibutuhkan untuk batch build saat ini
        if (keepNames.size > 0 && Array.from(keepNames).some(k => itemsMatch(simple.name, k))) {
          continue
        }
        if (this._isRequiredSchematicItem(simple.name) || simple.name === 'bucket' || options.depositAllNonProtected) {
          candidateSlots.push(i)
        }
      }

      if (candidateSlots.length === 0) {
        return { ok: true, moved: 0 }
      }

      // Jika bot sedang berada tinggi di atas scaffolding, turun dulu ke ketinggian chest
      if (this.supplyChests.length > 0) {
        await this._descendToY(this.supplyChests[0].y, this._buildRunId)
      }

      let cursor = 0
      for (const chest of this.supplyChests) {
        if (cursor >= candidateSlots.length) break
        if (chest.scanned && chest.freeSlots <= 0) continue

        const opened = await this._openSupplyContainer(chest)
        if (!opened) continue

        await sleep(300)
        const chestSlots = this.bot.container.slots || []

        while (cursor < candidateSlots.length) {
          const invSlot = candidateSlots[cursor]
          const item = this.bot.inventory[invSlot]
          if (!item || !item.network_id) {
            cursor++
            continue
          }

          // Cari slot kosong di chest/shulker
          let emptyChestSlot = -1
          for (let c = 0; c < chestSlots.length; c++) {
            if (!chestSlots[c] || !chestSlots[c].network_id) {
              emptyChestSlot = c
              break
            }
          }
          if (emptyChestSlot === -1) break // chest/shulker ini penuh, lanjut ke chest/shulker berikutnya

          const ok = await this.bot.transferItemToContainer(invSlot, emptyChestSlot, item.count || 1)
          if (ok) {
            totalMoved++
          }
          cursor++
          await sleep(180)
        }

        // Tunggu sebentar agar server selesai sinkronisasi slot sebelum mencatat & menutup chest/shulker
        await sleep(300)
        // Catat & simpan isi terbaru chest/shulker ini
        this._syncChestContentsFromOpenContainer(chest)
        await this.bot.closeContainerAsync()
        await sleep(250)
      }

      // Kembali ke lokasi drop item jika sedang menunggu drop
      if (this._dropSpot && prevState === 'waiting_items' && !options.skipReturnToDrop) {
        await this._walkNearBlock(this._dropSpot.x, this._dropSpot.y, this._dropSpot.z, 2.0)
      }

      if (totalMoved > 0 && !options.silentState) {
        this.bot.pushChat({
          system: true,
          message: `Chest/Shulker Schematic: ${totalMoved} stack item berhasil disimpan & dicatat.`
        })
        const updatedMat = this.checkMaterials()
        this.botEvents.emit('schematic_chest_stored', {
          bot: this.bot,
          builder: this,
          movedStacks: totalMoved,
          materials: updatedMat
        })
      }

      // Jika masih ada sisa item di tas tapi SEMUA chest/shulker penuh -> minta tambah chest/shulker di Telegram!
      if (cursor < candidateSlots.length && !this._needChestNotified) {
        this._needChestNotified = true
        this.botEvents.emit('schematic_need_chest', {
          bot: this.bot,
          builder: this,
          materials: this.checkMaterials(),
          reason: `Semua ${this.supplyChests.length} chest/shulker sudah penuh! Tambahkan koordinat chest atau shulker box baru.`
        })
      }

      return { ok: true, moved: totalMoved }
    } finally {
      this._depositing = false
      if (this.state === 'depositing') {
        this.state = prevState === 'depositing' ? 'waiting_items' : prevState
      }
    }
  }

  /**
   * Bolak-balik ke Chest/Shulker untuk mengambil item yang dibutuhkan saat build.
   * Jika tas penuh, simpan dulu item yang belum dibutuhkan ke Chest/Shulker supaya ada ruang!
   */
  withdrawNeededFromChest (neededItemNames) {
    return this._runContainerTask(() => this._withdrawNeededUnlocked(neededItemNames))
  }

  async _withdrawNeededUnlocked (neededItemNames) {
    if (this.supplyChests.length === 0 || neededItemNames.length === 0) return 0
    const primaryItem = canonicalItemKey(neededItemNames[0])
    const wantedSet = new Set(neededItemNames.map(n => canonicalItemKey(n)))

    const countFreeInv = () => {
      let f = 0
      for (let i = 0; i < 36; i++) {
        if (!this.bot.inventory[i] || !this.bot.inventory[i].network_id) f++
      }
      return f
    }

    // Cek ruang kosong di tas bot; kalau < 6 slot kosong, titip dulu item lain (termasuk kelebihan bucket) ke chest/shulker!
    if (countFreeInv() < 6) {
      await this._depositExcessUnlocked({
        silentState: true,
        skipReturnToDrop: true,
        keepItemNames: neededItemNames.slice(0, 3),
        maxKeepPerBucket: primaryItem === 'lava_bucket' || primaryItem === 'water_bucket' ? 4 : 1
      })
    }

    // Urutkan chest: yang memiliki `primaryItem` (item utama yang dibutuhkan SAAT INI) di urutan PERTAMA!
    const chestHasItem = (ch, itemKey) => {
      if (!ch.scanned) return true
      for (const [k, cnt] of ch.contents.entries()) {
        if (cnt > 0 && itemsMatch(k, itemKey)) return true
      }
      return false
    }
    const orderedChests = [...this.supplyChests].sort((a, b) => {
      const aPri = chestHasItem(a, primaryItem) ? 0 : 1
      const bPri = chestHasItem(b, primaryItem) ? 0 : 1
      return aPri - bPri
    })

    let totalTaken = 0

    for (const chest of orderedChests) {
      // Cek cepat berdasarkan catatan katalog isi chest/shulker
      if (chest.scanned) {
        let hasAny = false
        for (const [k, cnt] of chest.contents.entries()) {
          if (cnt > 0 && Array.from(wantedSet).some(w => itemsMatch(k, w))) {
            hasAny = true
            break
          }
        }
        if (!hasAny) continue
      }

      const opened = await this._openSupplyContainer(chest)
      if (!opened) continue

      await sleep(300)
      const chestSlots = this.bot.container.slots || []

      // Ambil item prioritas (primaryItem) DULU, baru item upcoming lainnya agar tidak kehabisan slot tas!
      const invBucketCount = (name) => {
        let c = 0
        for (let i = 0; i < 36; i++) {
          const it = this.bot.inventory[i]
          if (!it || !it.network_id) continue
          const smp = this.bot._simplifySlot(it)
          if (smp && itemsMatch(smp.name, name)) c++
        }
        return c
      }
      const maxPrimaryBuckets = 6
      const maxUpcomingBuckets = 2

      const slotIndices = []
      for (let c = 0; c < chestSlots.length; c++) {
        const s = chestSlots[c]
        if (!s || !s.network_id) continue
        const simple = this.bot._simplifySlot(s)
        if (!simple || !simple.name) continue
        if (itemsMatch(simple.name, primaryItem)) slotIndices.push({ c, pri: true, name: canonicalItemKey(simple.name) })
      }
      for (let c = 0; c < chestSlots.length; c++) {
        const s = chestSlots[c]
        if (!s || !s.network_id) continue
        const simple = this.bot._simplifySlot(s)
        if (!simple || !simple.name) continue
        if (itemsMatch(simple.name, primaryItem)) continue
        if (Array.from(wantedSet).some(w => itemsMatch(simple.name, w))) {
          slotIndices.push({ c, pri: false, name: canonicalItemKey(simple.name) })
        }
      }

      for (const { c, pri, name } of slotIndices) {
        const s = chestSlots[c]
        if (!s || !s.network_id) continue

        // Batasi ember tunggal (lava_bucket / water_bucket) agar tidak memenuhi semua slot tas!
        if (name === 'lava_bucket' || name === 'water_bucket') {
          const curCount = invBucketCount(name)
          const limit = pri ? maxPrimaryBuckets : maxUpcomingBuckets
          if (curCount >= limit) continue
        }

        // Cari slot kosong di tas bot; sisakan minimal 3 slot jika ini cuma upcoming item dan primaryItem belum ketemu!
        let emptyInv = -1
        let emptyCount = 0
        for (let i = 0; i < 36; i++) {
          if (!this.bot.inventory[i] || !this.bot.inventory[i].network_id) {
            if (emptyInv === -1) emptyInv = i
            emptyCount++
          }
        }
        const needReserve = !pri && this._findInventorySlotForItem(primaryItem) === -1 ? 4 : 2
        if (emptyInv === -1 || emptyCount <= needReserve) break

        let ok = false
        for (let tryTake = 0; tryTake < 3; tryTake++) {
          ok = await this.bot.takeItemFromContainer(c, emptyInv, s.count || 1)
          if (ok) break
          await sleep(1100 + tryTake * 500)
        }
        if (ok) {
          totalTaken++
          await sleep(250)
        } else {
          await sleep(250)
        }
      }

      // Update catatan isi chest/shulker setelah diambil
      this._syncChestContentsFromOpenContainer(chest)
      await this.bot.closeContainerAsync()
      await sleep(250)

      // Jika item prioritas pertama (block saat ini) sudah didapat, bisa langsung balik build
      if (totalTaken > 0 && this._findInventorySlotForItem(neededItemNames[0]) !== -1) break
    }

    return totalTaken
  }

  // -------------------------------------------------------------------------
  // 5. Auto-Build Execution Loop (Layer by Layer dari Y paling bawah ke atas)
  // -------------------------------------------------------------------------
  startBuild () {
    if (!this.transformed) throw new Error('Schematic belum siap.')
    if (this._building) return
    this._stopObstructionWatcher()
    this.state = 'building'
    this._building = true
    const runId = ++this._buildRunId
    this._buildLoop(runId).catch(err => {
      if (this._buildRunId !== runId) return
      this._building = false
      this.state = 'paused'
      this.bot.pushChat({ system: true, message: 'Schematic build berhenti karena error: ' + err.message })
      this.botEvents.emit('schematic_error', { bot: this.bot, builder: this, error: err.message })
    })
  }

  pause () {
    this._buildRunId++
    this._building = false
    this._stopObstructionWatcher()
    this.bot.cancelGoto()
    if (this.state === 'building' || this.state === 'waiting_items' || this.state === 'blocked') {
      this.state = 'paused'
    }
  }

  stop (resetAll = true) {
    this._buildRunId++
    this._building = false
    this._depositing = false
    this._stopObstructionWatcher()
    clearTimeout(this._invDebounceTimer)
    this._pendingTempDrops = []
    this.bot.cancelGoto()
    if (resetAll) {
      this.state = 'idle'
      this.schematic = null
      this.fileName = null
      this.transformed = null
      this.lastScan = null
      this.lastMaterials = null
      this._failedKeys.clear()
      this._waterloggedKeys.clear()
      this._waterlogFailedKeys.clear()
      this._lastMilestone = 0
      this._savedSchematicConfig = null
      this._saveStorageCatalog()
    } else {
      this.state = this.schematic ? 'configuring' : 'idle'
    }
  }

  _isFluidName (name) {
    const n = String(name || '').toLowerCase().replace(/^minecraft:/, '')
    return n === 'lava' || n === 'water' || n === 'flowing_lava' || n === 'flowing_water'
  }

  _isHazardBlock (wb) {
    if (!wb || !wb.loaded) return false
    const n = String(wb.name || '').toLowerCase().replace(/^minecraft:/, '')
    return /^(flowing_)?lava$|fire|magma|cactus|sweet_berry_bush|wither_rose/.test(n)
  }

  _getBlockPhase (block) {
    const n = String(block?.name || '').toLowerCase()
    if (this._isFluidName(n)) return 4
    if (/redstone_wire|repeater|comparator|torch|lever|tripwire|button|pressure_plate|rail|sign|carpet/.test(n)) return 2
    if (/piston|observer|dropper|dispenser|hopper|fence_gate|door|trapdoor|chest|furnace|smoker|lectern|loom|stonecutter/.test(n)) return 1
    return 0
  }

  /**
   * Pastikan seluruh cekungan/basin fluid pada ketinggian `block.y` (BFS semua sel fluid yang terhubung)
   * memiliki lantai padat di bawahnya DAN seluruh dinding penahan di 4 sisi horizontal sudah terpasang,
   * baik di dalam maupun di batas luar schematic — sehingga lava/air tidak mungkin tumpah/mengalir bebas!
   */
  _isFluidSafeToPlace (block) {
    const wt = this.bot.worldTracker
    if (!wt) return false
    const queue = [{ x: block.x, y: block.y, z: block.z }]
    const visited = new Set([posKey(block.x, block.y, block.z)])
    const horizDirs = [[1, 0], [-1, 0], [0, 1], [0, -1]]

    while (queue.length > 0 && visited.size <= 64) {
      const cell = queue.shift()

      // 1. Lantai tepat di bawah setiap sel fluid WAJIB padat & sudah terpasang
      const belowSchem = this._schemBlockMap.get(posKey(cell.x, cell.y - 1, cell.z))
      const belowWorld = wt.getBlock(cell.x, cell.y - 1, cell.z)
      if (!belowWorld.loaded || belowWorld.isAir || this._isFluidName(belowWorld.name)) {
        return false
      }
      if (belowSchem && !this._isFluidName(belowSchem.name) && !blocksMatch(belowWorld.name, belowSchem.name)) {
        return false
      }

      // 2. Setiap sisi horizontal basin WAJIB tertutup dinding padat (atau sesama fluid dalam basin)
      for (const [dx, dz] of horizDirs) {
        const nx = cell.x + dx
        const nz = cell.z + dz
        const nk = posKey(nx, cell.y, nz)
        const nSchem = this._schemBlockMap.get(nk)
        if (nSchem) {
          if (this._isFluidName(nSchem.name)) {
            if (!visited.has(nk)) {
              visited.add(nk)
              queue.push({ x: nx, y: cell.y, z: nz })
            }
            continue
          }
          const wb = wt.getBlock(nx, cell.y, nz)
          if (!wb.loaded || wb.isAir || !blocksMatch(wb.name, nSchem.name)) {
            return false
          }
        } else {
          // Di luar schematic: pastikan ada dinding padat di dunia agar fluid tidak meluber ke luar!
          const wb = wt.getBlock(nx, cell.y, nz)
          if (!wb.loaded || wb.isAir || this._isFluidName(wb.name)) {
            return false
          }
        }
      }
    }
    return true
  }

  /**
   * Daun (`*_leaves`) bisa langsung di-waterlog sendiri (1 block penuh menahan air tanpa luber).
   * Untuk block non-daun (mis. stairs/slab/fence waterlogged), tunggu dinding penahan di sekitarnya terpasang dulu.
   */
  _isWaterlogSafeToPlace (block) {
    const clean = String(block?.name || '').toLowerCase().replace(/^minecraft:/, '')
    if (clean.includes('leaves')) return true
    const wt = this.bot.worldTracker
    if (!wt) return true
    const checks = [
      [0, -1, 0],
      [1, 0, 0],
      [-1, 0, 0],
      [0, 0, 1],
      [0, 0, -1]
    ]
    for (const [dx, dy, dz] of checks) {
      const nSchem = this._schemBlockMap.get(posKey(block.x + dx, block.y + dy, block.z + dz))
      if (!nSchem || this._isFluidName(nSchem.name)) continue
      const wb = wt.getBlock(nSchem.x, nSchem.y, nSchem.z)
      if (!wb.loaded || wb.isAir || !blocksMatch(wb.name, nSchem.name)) {
        return false
      }
    }
    return true
  }

  /**
   * Cek apakah sisi `face` dari block `refPos` secara geometris TERLIHAT dari posisi mata `eyePos`.
   * GrimAC / server Paper menolak click_block pada back-face (mis. klik atas block saat mata lebih rendah).
   */
  _isFaceVisibleFrom (eyePos, refPos, face) {
    if (!eyePos || !refPos) return true
    switch (face) {
      case 0: return eyePos.y <= refPos.y + 0.05         // -Y (bawah)
      case 1: return eyePos.y >= refPos.y + 0.95         // +Y (atas)
      case 2: return eyePos.z <= refPos.z + 0.05         // -Z (utara)
      case 3: return eyePos.z >= refPos.z + 0.95         // +Z (selatan)
      case 4: return eyePos.x <= refPos.x + 0.05         // -X (barat)
      case 5: return eyePos.x >= refPos.x + 0.95         // +X (timur)
      default: return true
    }
  }

  /**
   * Hitung kebutuhan arah pandang, posisi berdiri, support face wajib, dan post-click
   * sesuai aturan placement Minecraft Java (via GeyserMC) untuk setiap jenis block directional/redstone.
   */
  _getPlacementRequirements (block) {
    const n = String(block?.name || '').toLowerCase()
    const props = block?.properties || {}
    const facing = String(props.facing || '').toLowerCase()
    const faceAttach = String(props.face || '').toLowerCase()

    const req = {
      requiredSupport: null,    // { dx, dy, dz, face, click } wajib (mis. tripwire_hook / repeater)
      lookYaw: null,            // yaw wajib saat place (0=+Z south, 90=-X west, 180=-Z north, 270=+X east)
      lookPitch: null,          // pitch wajib saat place (-75=lihat atas, +75=lihat bawah)
      verticalRelation: null,   // 'below' | 'above' | null
      preferredSide: null,      // { dx, dz } sisi posisi berdiri ideal relatif ke block
      postInteractCount: 0      // jumlah klik kanan setelah pasang (repeater delay, open gate, dll)
    }

    const YAW_FOR_LOOK = { south: 0, west: 90, north: 180, east: 270 }
    const OPPOSITE_DIR = { north: 'south', south: 'north', east: 'west', west: 'east', up: 'down', down: 'up' }
    const SIDE_OFFSET = {
      north: { dx: 0, dz: -2 },
      south: { dx: 0, dz: 2 },
      east: { dx: 2, dz: 0 },
      west: { dx: -2, dz: 0 }
    }
    const FLOOR_SUPPORT = SUPPORT_NEIGHBORS[0] // dy=-1, face=1
    const WALL_SUPPORT_BY_FACING = {
      south: SUPPORT_NEIGHBORS[1], // menempel di dinding utara (dz=-1, face=3)
      north: SUPPORT_NEIGHBORS[2], // menempel di dinding selatan (dz=+1, face=2)
      east: SUPPORT_NEIGHBORS[3],  // menempel di dinding barat (dx=-1, face=5)
      west: SUPPORT_NEIGHBORS[4]   // menempel di dinding timur (dx=+1, face=4)
    }

    // 0. Fluid (lava/water): WAJIB tuang DARI ATAS tepi kolam (`verticalRelation = 'above'`, berdiri di y = block.y + 1)
    //    menghadap lurus ke dasar kolam (FLOOR_SUPPORT), bukan dari samping/bawah dinding!
    if (this._isFluidName(n)) {
      req.verticalRelation = 'above'
      req.requiredSupport = FLOOR_SUPPORT
      return req
    }

    // 1. Block yang menempel ke lantai/dinding tertentu
    if (n === 'tripwire_hook' || n.endsWith('_wall_torch') || n === 'wall_torch' || n === 'redstone_wall_torch') {
      if (WALL_SUPPORT_BY_FACING[facing]) req.requiredSupport = WALL_SUPPORT_BY_FACING[facing]
      if (SIDE_OFFSET[facing]) req.preferredSide = SIDE_OFFSET[facing]
      return req
    }
    if (n === 'lever' || n.endsWith('_button')) {
      if (faceAttach === 'wall' && WALL_SUPPORT_BY_FACING[facing]) {
        req.requiredSupport = WALL_SUPPORT_BY_FACING[facing]
        if (SIDE_OFFSET[facing]) req.preferredSide = SIDE_OFFSET[facing]
      } else if (faceAttach === 'ceiling') {
        req.requiredSupport = SUPPORT_NEIGHBORS[5]
        req.verticalRelation = 'below'
      } else {
        req.requiredSupport = FLOOR_SUPPORT
        if (YAW_FOR_LOOK[facing] != null) req.lookYaw = YAW_FOR_LOOK[facing]
      }
      if (n === 'lever' && (props.powered === 'true' || props.powered === true)) {
        req.postInteractCount = 1
      }
      return req
    }
    if (n === 'redstone_wire' || n === 'redstone_torch' || n === 'torch' || n === 'trip_wire' || n === 'tripwire' || n.endsWith('_pressure_plate') || n.endsWith('_carpet') || n.endsWith('rail')) {
      if (n !== 'trip_wire' && n !== 'tripwire') {
        req.requiredSupport = FLOOR_SUPPORT
      }
      return req
    }

    // 2. Repeater & Comparator (wajib di lantai; di Java `facing` = sisi input = lawan arah pandang player)
    if (n.includes('repeater') || n.includes('comparator')) {
      req.requiredSupport = FLOOR_SUPPORT
      const lookDir = OPPOSITE_DIR[facing]
      if (lookDir && YAW_FOR_LOOK[lookDir] != null) {
        req.lookYaw = YAW_FOR_LOOK[lookDir]
        // Berdiri di sisi `facing` sambil menghadap `lookDir`
        if (SIDE_OFFSET[facing]) req.preferredSide = SIDE_OFFSET[facing]
      }
      if (n.includes('repeater')) {
        const delay = Math.max(1, Math.min(4, Number(props.delay) || 1))
        if (delay > 1) req.postInteractCount = delay - 1
      } else if (n.includes('comparator') && String(props.mode || '').toLowerCase() === 'subtract') {
        req.postInteractCount = 1
      }
      return req
    }

    // 3. Piston, Sticky Piston, Dropper, Dispenser (6-arah: menghadap KE ARAH player = opposite of look)
    if (n === 'piston' || n === 'sticky_piston' || n === 'dropper' || n === 'dispenser') {
      if (facing === 'down') {
        req.verticalRelation = 'below'
        req.lookPitch = -75
      } else if (facing === 'up') {
        req.verticalRelation = 'above'
        req.lookPitch = 75
      } else if (OPPOSITE_DIR[facing]) {
        req.lookYaw = YAW_FOR_LOOK[OPPOSITE_DIR[facing]]
        req.lookPitch = 0
        req.preferredSide = SIDE_OFFSET[facing]
      }
      return req
    }

    // 4. Observer (di Java ObserverBlock: FACING = arah pandang player / sensor menghadap searah pandang)
    if (n === 'observer') {
      if (facing === 'up') {
        req.verticalRelation = 'below'
        req.lookPitch = -75
      } else if (facing === 'down') {
        req.verticalRelation = 'above'
        req.lookPitch = 75
      } else if (YAW_FOR_LOOK[facing] != null) {
        req.lookYaw = YAW_FOR_LOOK[facing]
        req.lookPitch = 0
        // Berdiri di sisi lawan `facing` sambil menghadap `facing`
        req.preferredSide = SIDE_OFFSET[OPPOSITE_DIR[facing]]
      }
      return req
    }

    // 5. Fence gate, Stairs, Trapdoor, Door (menghadap searah pandang horizontal player)
    if (n.includes('fence_gate') || n.endsWith('_stairs') || n.includes('trapdoor') || n.endsWith('_door')) {
      if (YAW_FOR_LOOK[facing] != null) {
        req.lookYaw = YAW_FOR_LOOK[facing]
        req.preferredSide = SIDE_OFFSET[OPPOSITE_DIR[facing]]
      }
      if (n.includes('fence_gate') && (props.open === 'true' || props.open === true)) {
        req.postInteractCount = 1
      }
      return req
    }

    // 6. Chest, Furnace, Hopper, Barrel (horizontal menghadap player)
    if (n.includes('chest') || n.includes('furnace') || n === 'smoker' || n === 'barrel') {
      if (OPPOSITE_DIR[facing] && YAW_FOR_LOOK[OPPOSITE_DIR[facing]] != null) {
        req.lookYaw = YAW_FOR_LOOK[OPPOSITE_DIR[facing]]
        req.preferredSide = SIDE_OFFSET[facing]
      }
      return req
    }

    return req
  }

  async _buildLoop (runId) {
    this.bot.pushChat({
      system: true,
      message: `Mulai auto-build schematic "${this.fileName}" (${this.transformed.blocks.length} block)...`
    })

    let consecutiveFailures = 0
    let builtSinceFailedClear = 0
    let layerRetryCount = 0
    let lastRetryLayerY = null
    this._layerExhaustedYs.clear()

    // Jika ada dirt penghalang di area schematic (misal sisa scaffolding / tanah), antrekan & bersihkan otomatis tanpa alert Telegram
    const initScan = await this.scanArea(0).catch(() => null)
    if (initScan && initScan.autoBreakObstructions && initScan.autoBreakObstructions.length > 0) {
      const queued = this._queueAutoBreakDirtObstructions(initScan.autoBreakObstructions)
      if (queued > 0) {
        this.bot.pushChat({
          system: true,
          message: `Terdeteksi ${queued} block dirt penghalang di area schematic — bot menghancurkannya otomatis.`
        })
      }
      const onlyDirtObstructions = new Set(initScan.autoBreakObstructions.map(o => posKey(o.x, o.y, o.z)))
      await this._cleanupTempBlocks(runId, { keepBelowY: null, onlyCoords: onlyDirtObstructions })
      if (this._buildRunId !== runId) return
    }

    while (this._buildRunId === runId && this.state === 'building') {
      if (this.bot.status !== 'spawned' || !this.bot.client) {
        await sleep(1500)
        continue
      }

      // Auto-eat saat lapar atau HP berkurang (sebelum aksi build agar tidak bentrok ganti slot hotbar!)
      if (this.bot.needsAutoEat && this.bot.needsAutoEat()) {
        await this.bot.eatFoodIfNeeded()
        if (this._buildRunId !== runId) return
      }

      // Guard keselamatan nyawa: hentikan build segera jika bot sekarat (mis. kena lava/api/serangan)
      if (typeof this.bot.health === 'number' && this.bot.health > 0 && this.bot.health <= 10) {
        this.bot.cancelGoto()
        this._building = false
        this.state = 'paused'
        this.bot.pushChat({
          system: true,
          message: `⚠️ Build dijeda otomatis demi keselamatan! HP bot turun ke ${this.bot.health}/20 (hindari bahaya lava/damage).`
        })
        this.botEvents.emit('schematic_error', {
          bot: this.bot,
          builder: this,
          error: `Build dijeda otomatis: HP bot kritis (${this.bot.health}/20), cek apakah bot terkena lava atau serangan.`
        })
        return
      }

      // Pilih tugas berikutnya secara STRICT PER-LAYER (selesaikan seluruh layer Y dulu sebelum naik ke Y+1!)
      const next = this._pickNextBlock()
      if (!next) {
        // Jika masih ada block yang tadi di-skip sementara padahal ada progress di pass ini,
        // turun dulu dari pilar lama (jika ada) lalu ulangi 1 pass bersih untuk block tersisa!
        if ((this._failedKeys.size > 0 || this._layerExhaustedYs.size > 0) && builtSinceFailedClear > 0) {
          this._failedKeys.clear()
          this._layerExhaustedYs.clear()
          layerRetryCount = 0
          builtSinceFailedClear = 0
          consecutiveFailures = 0
          if (this.tempBlocks.length > 0) {
            await this._cleanupTempBlocks(runId, { keepBelowY: null })
          }
          continue
        }
        // Bersihkan & kumpulkan semua sisa temporary block (dirt scaffolding) sebelum selesai
        if (this.tempBlocks.length > 0) {
          await this._cleanupTempBlocks(runId, { forceAll: true })
        } else if (this._pendingTempDrops && this._pendingTempDrops.length > 0) {
          await this._collectTempDrops(runId, { maxRange: 10 })
        }
        // Cek apakah benar-benar selesai semua di worldTracker
        const finalScan = await this.scanArea(500)
        this._building = false
        this.stats.builtBlocks = finalScan.alreadyBuilt
        if (finalScan.needBuild === 0 || (finalScan.alreadyBuilt > 0 && this._failedKeys.size > 0)) {
          this.state = 'completed'
          this.bot.pushChat({
            system: true,
            message: `Auto-build schematic "${this.fileName}" selesai! (${finalScan.alreadyBuilt}/${finalScan.totalBlocks} block terpasang).`
          })
          this.botEvents.emit('schematic_completed', {
            bot: this.bot,
            builder: this,
            stats: { ...this.stats, builtBlocks: finalScan.alreadyBuilt }
          })
        } else {
          this.state = 'paused'
          this.botEvents.emit('schematic_error', {
            bot: this.bot,
            builder: this,
            error: `Build dijeda: tersisa ${finalScan.needBuild} block belum terpasang (terpasang ${finalScan.alreadyBuilt}/${finalScan.totalBlocks}). Pastikan bahan (termasuk water_bucket/lava_bucket & dirt) cukup.`
          })
        }
        return
      }

      // Mode strict per-layer: semua sisa block di layer Y ini sempat di-skip -> bersihkan skip layer ini & coba ulang dari sisi lain!
      if (next.kind === 'retry_layer') {
        const retryY = next.y
        for (const sb of this.transformed.blocks) {
          if (sb.y === retryY) this._failedKeys.delete(posKey(sb.x, sb.y, sb.z))
        }
        if (lastRetryLayerY !== retryY) {
          lastRetryLayerY = retryY
          layerRetryCount = 0
        }
        if (builtSinceFailedClear > 0) {
          builtSinceFailedClear = 0
          layerRetryCount = 0
          consecutiveFailures = 0
          continue
        }
        layerRetryCount++
        if (layerRetryCount <= 3) {
          console.log(`[SchematicBuild] Strict Layer Y=${retryY}: ulangi pass #${layerRetryCount} agar layer ini beres dulu sebelum naik!`)
          await this._escapeIfTrapped(runId)
          if (this._buildRunId !== runId) return
          // Jika sedang di atas temp pillar yang jauh, turun ke lantai agar bisa dekati sisi lain layer Y ini
          if (this.tempBlocks.length > 0 && this.bot.position) {
            const bx = Math.floor(this.bot.position.x)
            const bz = Math.floor(this.bot.position.z)
            const fy = Math.floor(this.bot.position.y - 1.5)
            if (this.tempBlocks.some(tb => tb.x === bx && tb.z === bz && tb.y === fy - 1)) {
              await this._descendToY(retryY - 5, runId)
              if (this._buildRunId !== runId) return
            }
          }
          await sleep(300)
          continue
        }
        // Sudah 3x retry penuh di layer Y tanpa progress -> tandai exhausted sementara agar tidak macet selamanya
        console.log(`[SchematicBuild] Layer Y=${retryY} masih menyisakan block tak terjangkau setelah 3x retry, lanjut sementara ke layer berikutnya.`)
        this._layerExhaustedYs.add(retryY)
        layerRetryCount = 0
        continue
      }

      const { block, kind } = next
      const wt = this.bot.worldTracker

      if (this._lastLayerY !== null && block.y > this._lastLayerY) {
        this.bot.pushChat({
          system: true,
          message: `✅ Layer Y=${this._lastLayerY} selesai! Lanjut ke Layer Y=${block.y}...`
        })
        layerRetryCount = 0
      }

      // Jika naik ke layer baru, atau temp block sudah sangat banyak (>= 24), atau stok dirt mulai tipis (< 14),
      // baru pecahkan & collect temp block lama yang jauh dari area kerja aktif (jangan hancurkan pilar yang sedang dipakai!)
      const layerAdvanced = this._lastLayerY !== null && block.y > this._lastLayerY && this.tempBlocks.length > 0
      const cleanupCooldownOk = !this._lastCleanupIdleAt || (Date.now() - this._lastCleanupIdleAt > 15000)
      const dirtInInv = this._getInventoryItemCounts().counts.get(canonicalItemKey(this.tempBlockItem)) || 0
      const needMidLayerCleanup = (this.tempBlocks.length >= 24 || (dirtInInv < 14 && this.tempBlocks.length >= 4)) && cleanupCooldownOk
      if (layerAdvanced || needMidLayerCleanup) {
        const cleaned = await this._cleanupTempBlocks(runId, {
          keepBelowY: null,
          avoidLayerY: block.y,
          avoidNearPos: needMidLayerCleanup && !layerAdvanced ? block : null
        })
        if (this._buildRunId !== runId) return
        this._lastCleanupIdleAt = cleaned > 0 ? 0 : Date.now()
      } else if (this._pendingTempDrops && this._pendingTempDrops.length >= 3) {
        await this._collectTempDrops(runId, { maxRange: 8 })
        if (this._buildRunId !== runId) return
      }
      this._lastLayerY = block.y

      // ---- TUGAS WATERLOG (isi air ke pale_oak_leaves / stairs / slab waterlogged) ----
      if (kind === 'waterlog') {
        const wlOk = await this._waterlogBlockTask(block, runId)
        if (this._buildRunId !== runId) return
        if (wlOk === 'missing_item') {
          if (this._allowPartial) {
            this._waterlogFailedKeys.add(posKey(block.x, block.y, block.z))
            continue
          }
          this._building = false
          this.state = 'waiting_items'
          const mat = this.checkMaterials()
          this._emitMissingItems(mat, true)
          return
        }
        if (wlOk) {
          consecutiveFailures = 0
        } else {
          this._waterlogFailedKeys.add(posKey(block.x, block.y, block.z))
          consecutiveFailures++
          if (consecutiveFailures >= 8) {
            this._building = false
            this.state = 'paused'
            this.botEvents.emit('schematic_error', {
              bot: this.bot,
              builder: this,
              error: `Build dijeda otomatis: gagal mengisi air (waterlog) pada ${block.name} di (${block.x}, ${block.y}, ${block.z}).`
            })
            return
          }
        }
        await sleep(PLACE_DELAY_MS)
        continue
      }

      // ---- TUGAS PASANG BLOCK ----
      let support = next.support
      const currentWorldBlock = wt.getBlock(block.x, block.y, block.z)

      // Jika ternyata sudah terpasang
      if (currentWorldBlock.loaded && blocksMatch(currentWorldBlock.name, block.name)) {
        this._recountBuiltBlocks()
        continue
      }

      // Jika ketutup block lain di posisi target
      if (currentWorldBlock.loaded && !currentWorldBlock.isAir) {
        // Jika ternyata itu temporary block kita sendiri atau block dirt penghalang, pecahkan & collect otomatis tanpa berhenti/minta ke Telegram!
        const tempIdx = this.tempBlocks.findIndex(tb => tb.x === block.x && tb.y === block.y && tb.z === block.z)
        if (tempIdx !== -1 || this._isAutoBreakableObstruction(currentWorldBlock.name, block.name)) {
          const curFeet = this.bot.position ? Math.floor(this.bot.position.y - 1.5) : block.y
          if (block.y < curFeet - 2) {
            await this._descendToY(block.y, runId)
            if (this._buildRunId !== runId) return
          }
          let dist = this.bot.position
            ? Math.hypot(this.bot.position.x - (block.x + 0.5), this.bot.position.y - (block.y + 0.5), this.bot.position.z - (block.z + 0.5))
            : 0
          let hasRay = this._hasClearRayToPoint(this.bot.position, block.x + 0.5, block.y + 0.5, block.z + 0.5, block, 3.9)
          if (dist > 3.2 || !hasRay) {
            const stand = this._findBestStandPosition(block, block, { maxDist: 3.6 })
            if (stand) {
              await this.bot.walkToAsync(stand.x + 0.5, stand.y, stand.z + 0.5, { timeoutMs: 7000, tolerance: 0.45 })
            } else {
              await this._walkNearBlock(block.x, block.y, block.z, 2.5)
            }
            if (this._buildRunId !== runId) return
            dist = this.bot.position
              ? Math.hypot(this.bot.position.x - (block.x + 0.5), this.bot.position.y - (block.y + 0.5), this.bot.position.z - (block.z + 0.5))
              : 0
            hasRay = this._hasClearRayToPoint(this.bot.position, block.x + 0.5, block.y + 0.5, block.z + 0.5, block, 3.9)
          }
          let broke = false
          if (dist <= 3.9 && hasRay) {
            broke = await this.bot.breakBlockAt(block.x, block.y, block.z, null, null, null)
          }
          if (broke) {
            if (tempIdx !== -1) this.tempBlocks.splice(tempIdx, 1)
            await this._collectDroppedAt(block.x, block.y, block.z, runId)
          } else {
            this._queueAutoBreakDirtObstructions([{ x: block.x, y: block.y, z: block.z }])
            this._failedKeys.add(posKey(block.x, block.y, block.z))
          }
          continue
        }
        // Jangan panik kalau target adalah fluid yang sudah terisi air/lava mengalir
        if (this._isFluidName(block.name) && this._isFluidName(currentWorldBlock.name)) {
          this._recountBuiltBlocks()
          continue
        }
        this._building = false
        this.state = 'blocked'
        const scan = await this.scanArea(0)
        this._startObstructionWatcher()
        this._emitBlocked(scan, true)
        return
      }

      // Skip block tanpa item (misal bagian atas pintu / flowing water level > 0)
      if (!block.itemName) {
        this._failedKeys.add(posKey(block.x, block.y, block.z))
        continue
      }

      // Pastikan item tersedia di inventory (kalau habis, bolak-balik ambil dari chest/shulker!)
      let invSlot = this._findInventorySlotForItem(block.itemName)
      if (invSlot === -1) {
        const upcomingItems = this._getUpcomingNeededItemNames(8)
        if (!upcomingItems.includes(block.itemName)) upcomingItems.unshift(block.itemName)
        const taken = await this.withdrawNeededFromChest(upcomingItems)
        if (this._buildRunId !== runId) return
        if (taken > 0) {
          invSlot = this._findInventorySlotForItem(block.itemName)
        }
        // Jika masih belum terambil padahal ada di chest, hanya deposit paksa jika slot kosong < 4; lalu coba ambil ulang khusus item ini!
        if (invSlot === -1 && this.supplyChests.length > 0) {
          const chestCounts = this._getChestItemCounts()
          const inChest = Array.from(chestCounts.entries()).some(([k, cnt]) => cnt > 0 && itemsMatch(k, block.itemName))
          if (inChest) {
            const freeNow = this.bot.inventory.filter(it => !it || !it.network_id).length
            if (freeNow < 6) {
              await this.depositExcessToChest({
                silentState: true,
                skipReturnToDrop: true,
                keepItemNames: [block.itemName],
                maxKeepPerBucket: 0,
                depositAllNonProtected: true
              })
            }
            await this.withdrawNeededFromChest([block.itemName])
            invSlot = this._findInventorySlotForItem(block.itemName)
          }
        }
      }

      if (invSlot === -1) {
        this._building = false
        this.state = 'waiting_items'
        const mat = this.checkMaterials()
        this._emitMissingItems(mat, true)
        return
      }

      const req = this._getPlacementRequirements(block)

      // 1. Pastikan BOT NAIK / TURUN ke ketinggian yang tepat DULU sebelum pasang block!
      //    - Prioritas utama: berdiri 1 block DI ATAS block yang mau dipasang (`feetY = block.y + 1`, mis. pasang Y=-50 -> bot di atas -50 / feetY=-49)
      //      agar pandangan bebas dari dinding layer yg sama, bisa jalan di atas block yg sudah jadi, dan tuang lava/waterlog langsung dari atas!
      //    - Pengecualian directional khusus (piston facing=down / observer facing=up): bot HARUS di bawah (`block.y - 2`).
      let desiredFeetY = block.y + 1
      if (req.verticalRelation === 'below') desiredFeetY = block.y - 2
      else if (req.verticalRelation === 'above') desiredFeetY = block.y + 1

      await this._ensureBotElevation(desiredFeetY, block, req, runId)
      if (this._buildRunId !== runId) return

      // 2. Pastikan block punya support padat (pasang temporary dirt dari bawah jika melayang!)
      support = await this._ensureReachAndSupport(block, req, runId)
      if (this._buildRunId !== runId) return

      // JANGAN PERNAH pasang ke angin!
      if (!support) {
        console.log(`[SchematicBuild] Skip sementara (${block.x}, ${block.y}, ${block.z}) — belum ada block penyangga padat`)
        this.stats.failedBlocks++
        this._failedKeys.add(posKey(block.x, block.y, block.z))
        consecutiveFailures++
        if (consecutiveFailures >= 8) {
          this._building = false
          this.state = 'paused'
          this.botEvents.emit('schematic_error', {
            bot: this.bot,
            builder: this,
            error: `Build dijeda otomatis: 8x berturut-turut tidak bisa menaruh block (tidak ada block penyangga / di luar jangkauan di sekitar (${block.x}, ${block.y}, ${block.z})).`
          })
          return
        }
        continue
      }

      // 2b. Jika selama membuat pilar penyangga bot sempat turun/belum mencapai desiredFeetY
      //     (mis. baru naruh 1 blok pijakan sementara target berada di atas 3 blok), NAIK dulu ke desiredFeetY!
      const postSupportFeetY = Math.floor((this.bot.position?.y ?? block.y) - 1.5)
      const postSupportRefY = block.y + support.dy
      if (postSupportFeetY < desiredFeetY || (support.face === 1 && !this._isFaceVisibleFrom(this.bot.position, { x: block.x + support.dx, y: postSupportRefY, z: block.z + support.dz }, 1))) {
        await this._ensureBotElevation(desiredFeetY, block, req, runId)
        if (this._buildRunId !== runId) return
      }

      // 3. Pindahkan item target ke hotbar & pilih slotnya
      invSlot = this._findInventorySlotForItem(block.itemName)
      if (invSlot === -1) continue
      let hotbarSlot = invSlot
      if (invSlot >= 9) {
        hotbarSlot = this._pickHotbarTargetSlot()
        const swapped = await this.bot.swapSlots(invSlot, hotbarSlot)
        await sleep(160)
        if (!swapped || !this.bot.inventory[hotbarSlot] || !itemsMatch(this.bot._simplifySlot(this.bot.inventory[hotbarSlot])?.name, block.itemName)) {
          const checkHotbar = this._findInventorySlotForItem(block.itemName)
          if (checkHotbar >= 0 && checkHotbar < 9) {
            hotbarSlot = checkHotbar
          } else {
            console.log(`[SchematicBuild] Gagal pindah ${block.itemName} ke hotbar slot ${hotbarSlot + 1}, skip sementara`)
            this._failedKeys.add(posKey(block.x, block.y, block.z))
            continue
          }
        }
      }
      this.bot.selectHotbarSlot(hotbarSlot)
      await sleep(160)

      // 4. Jalan ke posisi berdiri yang aman, terlihat face-nya, dan sesuai arah directional block!
      const refPos = {
        x: block.x + support.dx,
        y: block.y + support.dy,
        z: block.z + support.dz
      }
      const minStandY = req.verticalRelation === 'above'
        ? block.y + 1
        : (req.verticalRelation === 'below' ? undefined : block.y - 1)
      const standPos = this._findBestStandPosition(block, {
        refPos,
        face: support.face,
        click: support.click,
        req,
        minFeetY: minStandY,
        maxFeetY: req.verticalRelation === 'below' ? block.y - 1 : block.y + 2,
        preferFeetY: desiredFeetY
      })
      if (standPos) {
        const distToBlock = Math.hypot(
          this.bot.position.x - (block.x + 0.5),
          this.bot.position.y - (block.y + 0.5),
          this.bot.position.z - (block.z + 0.5)
        )
        const faceVisibleNow = this._isFaceVisibleFrom(this.bot.position, refPos, support.face)
        const rayClearNow = this._hasClearRayToPoint(
          this.bot.position,
          refPos.x + support.click.x,
          refPos.y + support.click.y,
          refPos.z + support.click.z,
          refPos,
          MAX_REACH - 0.1
        )
        const insideTarget = this._isBotOverlappingBlock(block)
        const needReposition = distToBlock > MAX_REACH - 0.55 || !faceVisibleNow || !rayClearNow || insideTarget ||
          (req.preferredSide && Math.hypot(this.bot.position.x - (standPos.x + 0.5), this.bot.position.z - (standPos.z + 0.5)) > 1.2)
        if (needReposition) {
          await this.bot.walkToAsync(standPos.x + 0.5, standPos.y, standPos.z + 0.5, {
            tolerance: 0.35,
            timeoutMs: 9000
          })
          if (this._buildRunId !== runId) return
        }
      }

      // Cek ulang support jika ada sisi lain yang lebih terlihat & bebas halangan dari posisi berdiri terbaru
      const rayAfterWalk = this._hasClearRayToPoint(
        this.bot.position,
        refPos.x + support.click.x,
        refPos.y + support.click.y,
        refPos.z + support.click.z,
        refPos,
        MAX_REACH - 0.1
      )
      if (!req.requiredSupport && (!this._isFaceVisibleFrom(this.bot.position, refPos, support.face) || !rayAfterWalk)) {
        const betterSup = this._findSupportNeighbor(block, { eyePos: this.bot.position })
        if (betterSup) {
          support = betterSup
          refPos.x = block.x + support.dx
          refPos.y = block.y + support.dy
          refPos.z = block.z + support.dz
        }
      }

      // Jika face masih belum terlihat (mis. gagal naik saat pillar), coba naik lagi sekali dan skip bersih bila tetap di bawah
      if (!this._isFaceVisibleFrom(this.bot.position, refPos, support.face)) {
        await this._ensureBotElevation(desiredFeetY, block, req, runId)
        if (this._buildRunId !== runId) return
        if (!this._isFaceVisibleFrom(this.bot.position, refPos, support.face)) {
          console.log(`[SchematicBuild] Skip sementara (${block.x}, ${block.y}, ${block.z}) — ketinggian/sudut pandang belum cukup (botEyeY=${this.bot.position?.y?.toFixed(2)}, refY=${refPos.y}, face=${support.face})`)
          this._failedKeys.add(posKey(block.x, block.y, block.z))
          continue
        }
      }

      const refWorld = wt.getBlock(refPos.x, refPos.y, refPos.z)
      if (refWorld.loaded && (refWorld.isAir || this._isFluidName(refWorld.name))) {
        this.stats.failedBlocks++
        this._failedKeys.add(posKey(block.x, block.y, block.z))
        consecutiveFailures++
        continue
      }

      // Guard khusus sebelum menuang lava/air: pastikan basin masih 100% tertutup, bot berada di luar jarak tumpah,
      // dan tidak menumpuk lava ke air (yang bikin obsidian) atau sebaliknya!
      if (this._isFluidName(block.name)) {
        if (!this._isFluidSafeToPlace(block)) {
          this._failedKeys.add(posKey(block.x, block.y, block.z))
          continue
        }
        const bp = this.bot.position
        const horizFluid = bp ? Math.hypot(bp.x - (block.x + 0.5), bp.z - (block.z + 0.5)) : 99
        const botFeetFluid = bp ? Math.floor(bp.y - 1.5) : block.y
        // WAJIB tuang lava/air DARI ATAS (berdiri minimal di tepi y = block.y + 1), JANGAN PERNAH paksa tuang dari bawah/samping dinding!
        if (botFeetFluid < block.y + 1) {
          console.log(`[SchematicBuild] Tahan tuang ${block.name} di (${block.x},${block.y},${block.z}) — bot masih di bawah/sejajar kolam (feetY=${botFeetFluid} < ${block.y + 1})`)
          this._failedKeys.add(posKey(block.x, block.y, block.z))
          continue
        }
        const minSafeFluidHoriz = 0.8
        if (horizFluid < minSafeFluidHoriz || (bp && Math.floor(bp.x) === block.x && Math.floor(bp.z) === block.z)) {
          console.log(`[SchematicBuild] Tahan tuang ${block.name} di (${block.x},${block.y},${block.z}) — bot terlalu dekat (${horizFluid.toFixed(2)} blok)`)
          this._failedKeys.add(posKey(block.x, block.y, block.z))
          continue
        }
        const curTarget = wt.getBlock(block.x, block.y, block.z)
        const curClean = String(curTarget.name || '').toLowerCase().replace(/^minecraft:/, '')
        const wantLava = /lava/.test(block.name)
        if (curTarget.loaded && ((wantLava && /water/.test(curClean)) || (!wantLava && /lava/.test(curClean)))) {
          this._building = false
          this.state = 'paused'
          this.botEvents.emit('schematic_error', {
            bot: this.bot,
            builder: this,
            error: `Build dijeda otomatis: posisi (${block.x},${block.y},${block.z}) untuk ${block.name} sudah terisi ${curClean} (berisiko jadi obsidian/stone).`
          })
          return
        }
      }

      // Cek jangkauan akhir & garis pandang 3D bebas halangan sebelum klik agar tidak menaruh di belakang block lain!
      const checkAimAndDist = () => {
        const ax = refPos.x + support.click.x
        const ay = refPos.y + support.click.y
        const az = refPos.z + support.click.z
        const distNow = this.bot.position
          ? Math.hypot(this.bot.position.x - (block.x + 0.5), this.bot.position.y - (block.y + 0.5), this.bot.position.z - (block.z + 0.5))
          : 0
        const visOk = this._isFaceVisibleFrom(this.bot.position, refPos, support.face)
        const rayOk = this._hasClearRayToPoint(this.bot.position, ax, ay, az, refPos, MAX_REACH - 0.1)
        return { ax, ay, az, distNow, visOk, rayOk }
      }

      let aimInfo = checkAimAndDist()
      if (aimInfo.distNow > MAX_REACH - 0.15 || !aimInfo.visOk || !aimInfo.rayOk) {
        const altStand = this._findBestStandPosition(block, {
          refPos,
          face: support.face,
          click: support.click,
          req,
          minFeetY: minStandY,
          maxFeetY: req.verticalRelation === 'below' ? block.y - 1 : block.y + 2,
          preferFeetY: desiredFeetY,
          excludePos: this.bot.position ? { x: Math.floor(this.bot.position.x), y: Math.floor(this.bot.position.y - 1.5), z: Math.floor(this.bot.position.z) } : null
        })
        if (altStand) {
          await this.bot.walkToAsync(altStand.x + 0.5, altStand.y, altStand.z + 0.5, { tolerance: 0.35, timeoutMs: 7000 })
          if (this._buildRunId !== runId) return
          aimInfo = checkAimAndDist()
        }
      }

      if (aimInfo.distNow > MAX_REACH - 0.15) {
        console.log(`[SchematicBuild] Skip sementara (${block.x}, ${block.y}, ${block.z}) — di luar jangkauan (dist=${aimInfo.distNow.toFixed(2)})`)
        this._failedKeys.add(posKey(block.x, block.y, block.z))
        // Jika bot terjebak di atas pilar dirt tinggi sehingga tidak bisa menjangkau target lain, turun dulu!
        if (this.tempBlocks.length > 0) await this._descendToY(Math.min(desiredFeetY, block.y - 1), runId)
        continue
      }
      if (!aimInfo.visOk || !aimInfo.rayOk) {
        console.log(`[SchematicBuild] Skip sementara (${block.x}, ${block.y}, ${block.z}) — terhalang block lain (vis=${aimInfo.visOk}, ray=${aimInfo.rayOk})`)
        this._failedKeys.add(posKey(block.x, block.y, block.z))
        continue
      }

      // 5. Arahkan pandangan bot (yaw & pitch) dengan AKURAT agar arah block sesuai schematic!
      const applyAim = () => {
        this.bot.lookAt(refPos.x + support.click.x, refPos.y + support.click.y, refPos.z + support.click.z)
        if (req.lookYaw != null) this.bot.yaw = req.lookYaw
        if (req.lookPitch != null) this.bot.pitch = req.lookPitch
      }
      applyAim()

      // Sneak jika block penyangga bisa diklik kanan (kecuali saat menaruh bucket fluid)
      const refName = String(refWorld.name || '').toLowerCase()
      const needSneak = !this._isFluidName(block.name) &&
        /chest|shulker|barrel|hopper|dropper|dispenser|furnace|gate|door|trapdoor|repeater|comparator|lever|button|anvil|crafting|observer/.test(refName)
      if (needSneak) {
        this.bot.toggleSneak(true)
        await sleep(180)
      } else {
        await sleep(180) // tunggu 3-4 tick agar yaw/pitch terbaru sudah diterima server sebelum click_block
      }

      // 6. Taruh block: coba 1x dari posisi ini; jika gagal, LANGSUNG pindah ke posisi/sisi lain (tidak coba 3x di tempat!)
      let placed = false
      const tryPlaceOnce = async () => {
        const keepDirectionalLook = req.lookYaw != null || req.lookPitch != null
        const ok = await this.bot.placeBlockAt(refPos, support.face, support.click, hotbarSlot, 1200, { keepLook: keepDirectionalLook })
        const checkAfter = wt.getBlock(block.x, block.y, block.z)
        return (ok && (!checkAfter.loaded || !checkAfter.isAir)) || (checkAfter.loaded && !checkAfter.isAir)
      }

      if (this._buildRunId === runId) {
        placed = await tryPlaceOnce()
      }
      if (!placed && this._buildRunId === runId) {
        // Gagal 1x -> langsung pindah posisi berdiri (atau ganti support face yang terbuka) dan coba 1x lagi!
        const curStand = this.bot.position
          ? { x: Math.floor(this.bot.position.x), y: Math.floor(this.bot.position.y - 1.5), z: Math.floor(this.bot.position.z) }
          : null
        const altPos = this._findBestStandPosition(block, {
          refPos,
          face: support.face,
          click: support.click,
          req,
          minFeetY: minStandY,
          maxFeetY: support.face === 1 ? block.y + 1 : undefined,
          excludePos: curStand
        })
        if (altPos) {
          if (needSneak) this.bot.toggleSneak(false)
          const moved = await this.bot.walkToAsync(altPos.x + 0.5, altPos.y, altPos.z + 0.5, { tolerance: 0.35, timeoutMs: 6500 })
          if (this._buildRunId === runId && moved) {
            if (!req.requiredSupport) {
              const altSup = this._findSupportNeighbor(block, { eyePos: this.bot.position })
              if (altSup) {
                support = altSup
                refPos.x = block.x + support.dx
                refPos.y = block.y + support.dy
                refPos.z = block.z + support.dz
              }
            }
            const recheck = checkAimAndDist()
            if (recheck.distNow <= MAX_REACH - 0.15 && recheck.visOk && recheck.rayOk) {
              applyAim()
              if (needSneak) this.bot.toggleSneak(true)
              await sleep(180)
              placed = await tryPlaceOnce()
            }
          }
        }
      }

      if (needSneak) {
        this.bot.toggleSneak(false)
        await sleep(80)
      }

      if (placed) {
        consecutiveFailures = 0
        builtSinceFailedClear++
        // Terapkan state lanjutan (delay repeater, mode comparator, buka fence_gate, flip lever)
        if (req.postInteractCount > 0) {
          await this._applyPostPlaceState(block, req, hotbarSlot)
        }
        // Jika baru saja memasang daun (leaves) yang butuh waterlog, LANGSUNG isi air di tempat
        // selagi bot sudah berada tepat di depannya (tanpa tunggu phase 3 / terhalang block lain)!
        const placedCleanName = String(block.name || '').toLowerCase().replace(/^minecraft:/, '')
        if (placedCleanName.endsWith('_leaves') && isWaterloggedBlock(block) && !this._waterloggedKeys.has(posKey(block.x, block.y, block.z))) {
          const wlNow = await this._waterlogBlockTask(block, runId)
          if (this._buildRunId !== runId) return
          if (wlNow === 'missing_item') {
            this._building = false
            this.state = 'waiting_items'
            const mat = this.checkMaterials()
            this._emitMissingItems(mat, true)
            return
          }
        }
        this._recountBuiltBlocks()
        this._checkMilestone()
      } else {
        console.log(`[SchematicBuild] Gagal pasang ${block.name} di (${block.x}, ${block.y}, ${block.z}) (ref: ${refPos.x},${refPos.y},${refPos.z} face=${support.face} botEyeY=${this.bot.position?.y?.toFixed(2)})`)
        this.stats.failedBlocks++
        this._failedKeys.add(posKey(block.x, block.y, block.z))
        consecutiveFailures++
        if (consecutiveFailures >= 8) {
          this._building = false
          this.state = 'paused'
          this.botEvents.emit('schematic_error', {
            bot: this.bot,
            builder: this,
            error: `Build dijeda otomatis: 8 block berturut-turut gagal terpasang di server (terakhir: ${block.name} di (${block.x}, ${block.y}, ${block.z})). Cek posisi/jangkauan bot.`
          })
          return
        }
      }

      // Jeda aman anti-cheat antar pemasangan block
      await sleep(PLACE_DELAY_MS + Math.floor(Math.random() * 80))
    }
  }

  async _applyPostPlaceState (block, req, hotbarSlot) {
    if (!req || !req.postInteractCount) return
    this.bot.toggleSneak(false)
    this.bot.lookAt(block.x + 0.5, block.y + 0.5, block.z + 0.5)
    await sleep(140)
    for (let i = 0; i < req.postInteractCount; i++) {
      await this.bot.interactBlockAt(block, 1, { x: 0.5, y: 0.5, z: 0.5 }, hotbarSlot)
      await sleep(160)
    }
  }

  /**
   * Isi air (waterlog) ke block yang memiliki properti waterlogged=true (seperti pale_oak_leaves).
   */
  async _waterlogBlockTask (block, runId) {
    const k = posKey(block.x, block.y, block.z)
    if (this._waterloggedKeys.has(k)) return true
    const wbNow = this.bot.worldTracker ? this.bot.worldTracker.getBlock(block.x, block.y, block.z) : null
    if (wbNow && wbNow.loaded && wbNow.isWaterlogged) {
      this._waterloggedKeys.add(k)
      return true
    }

    let invSlot = this._findInventorySlotForItem('water_bucket')
    if (invSlot === -1) {
      const taken = await this.withdrawNeededFromChest(['water_bucket', ...this._getUpcomingNeededItemNames(6)])
      if (this._buildRunId !== runId) return false
      if (taken > 0) invSlot = this._findInventorySlotForItem('water_bucket')
    }
    if (invSlot === -1) return 'missing_item'

    // Naik/turun ke ketinggian agar salah satu sisi leaves terlihat jelas
    await this._ensureBotElevation(Math.max(block.y - 1, Math.floor((this.bot.position?.y ?? block.y) - 1.5)), block, {}, runId)
    if (this._buildRunId !== runId) return false

    // Pilih sisi TERBUKA block leaves yang langsung terlihat (bukan terhalang block tetangga!)
    const pickVisibleFace = () => {
      if (this.bot._pickOpenFaceForPos) {
        const picked = this.bot._pickOpenFaceForPos(block, false, null)
        if (picked) return { face: picked.face, click: picked.clickPos }
      }
      const p = this.bot.position
      if (!p) return { face: 1, click: { x: 0.5, y: 1.0, z: 0.5 } }
      const candidates = [
        { face: 1, click: { x: 0.5, y: 1.0, z: 0.5 } },
        { face: 3, click: { x: 0.5, y: 0.5, z: 1.0 } },
        { face: 2, click: { x: 0.5, y: 0.5, z: 0.0 } },
        { face: 5, click: { x: 1.0, y: 0.5, z: 0.5 } },
        { face: 4, click: { x: 0.0, y: 0.5, z: 0.5 } },
        { face: 0, click: { x: 0.5, y: 0.0, z: 0.5 } }
      ]
      for (const c of candidates) {
        if (this._isFaceVisibleFrom(p, block, c.face)) return c
      }
      return candidates[0]
    }

    const standPos = this._findBestStandPosition(block, {})
    if (standPos) {
      const d = Math.hypot(this.bot.position.x - (block.x + 0.5), this.bot.position.y - (block.y + 0.5), this.bot.position.z - (block.z + 0.5))
      if (d > MAX_REACH - 0.4 || this._isBotOverlappingBlock(block)) {
        await this.bot.walkToAsync(standPos.x + 0.5, standPos.y, standPos.z + 0.5, { tolerance: 0.55, timeoutMs: 8000 })
        if (this._buildRunId !== runId) return false
      }
    }

    invSlot = this._findInventorySlotForItem('water_bucket')
    if (invSlot === -1) return 'missing_item'
    let hotbarSlot = invSlot
    if (invSlot >= 9) {
      hotbarSlot = this._pickHotbarTargetSlot()
      const swapped = await this.bot.swapSlots(invSlot, hotbarSlot)
      await sleep(160)
      if (!swapped || !itemsMatch(this.bot._simplifySlot(this.bot.inventory[hotbarSlot])?.name, 'water_bucket')) {
        const retrySlot = this._findInventorySlotForItem('water_bucket')
        if (retrySlot >= 0 && retrySlot < 9) hotbarSlot = retrySlot
        else return false
      }
    }
    this.bot.selectHotbarSlot(hotbarSlot)
    this.bot.toggleSneak(false)
    await sleep(160)

    const tryWaterlogOnce = async () => {
      const vis = pickVisibleFace()
      this.bot.lookAt(block.x + vis.click.x, block.y + vis.click.y, block.z + vis.click.z)
      await sleep(180)
      const ok = await this.bot.waterlogBlockAt(block, vis.face, vis.click, hotbarSlot, 1200)
      if (ok) {
        this._waterloggedKeys.add(k)
        return true
      }
      return false
    }

    if (await tryWaterlogOnce()) return true
    if (this._buildRunId !== runId) return false

    // Gagal 1x -> langsung pindah posisi lain lalu coba 1x lagi
    const curStand = this.bot.position
      ? { x: Math.floor(this.bot.position.x), y: Math.floor(this.bot.position.y - 1.5), z: Math.floor(this.bot.position.z) }
      : null
    const altPos = this._findBestStandPosition(block, { excludePos: curStand })
    if (altPos) {
      const moved = await this.bot.walkToAsync(altPos.x + 0.5, altPos.y, altPos.z + 0.5, { tolerance: 0.4, timeoutMs: 6000 })
      if (this._buildRunId === runId && moved) {
        return await tryWaterlogOnce()
      }
    }
    return false
  }

  _recountBuiltBlocks () {
    if (!this.transformed || !this.bot.worldTracker) return
    const wt = this.bot.worldTracker
    let built = 0
    for (const sb of this.transformed.blocks) {
      const wb = wt.getBlock(sb.x, sb.y, sb.z)
      if (wb.loaded && !wb.isAir && blocksMatch(wb.name, sb.name)) built++
    }
    this.stats.builtBlocks = built
  }

  _isSchematicPosition (x, y, z) {
    if (!this._schemBlockMap) return false
    return this._schemBlockMap.has(posKey(x, y, z))
  }

  async _selectTempBlockHotbar () {
    let slot = this._findInventorySlotForItem(this.tempBlockItem)
    if (slot === -1) {
      await this.withdrawNeededFromChest([this.tempBlockItem])
      slot = this._findInventorySlotForItem(this.tempBlockItem)
      if (slot === -1) return -1
    }
    let hotbarSlot = slot
    if (slot >= 9) {
      hotbarSlot = this._pickHotbarTargetSlot()
      await this.bot.swapSlots(slot, hotbarSlot)
      await sleep(160)
    }
    this.bot.selectHotbarSlot(hotbarSlot)
    await sleep(150)
    return hotbarSlot
  }

  async _placeTempBlockAt (tx, ty, tz, opts = {}) {
    const wt = this.bot.worldTracker
    const existing = wt.getBlock(tx, ty, tz)
    if (existing.loaded && !existing.isAir && !this._isFluidName(existing.name)) return true

    let support = this._findSupportNeighbor({ x: tx, y: ty, z: tz }, { eyePos: this.bot.position })
    if (!support) return false

    let refPos = { x: tx + support.dx, y: ty + support.dy, z: tz + support.dz }
    const needMinFeetY = opts.minFeetY != null
      ? opts.minFeetY
      : (support.face === 1 ? ty - 1 : undefined)
    const standPos = this._findBestStandPosition({ x: tx, y: ty, z: tz }, {
      refPos,
      face: support.face,
      minFeetY: needMinFeetY
    })
    if (standPos) {
      const d = Math.hypot(this.bot.position.x - (tx + 0.5), this.bot.position.y - (ty + 0.5), this.bot.position.z - (tz + 0.5))
      if (d > MAX_REACH - 0.35 || !this._isFaceVisibleFrom(this.bot.position, refPos, support.face) || this._isBotOverlappingBlock({ x: tx, y: ty, z: tz })) {
        await this.bot.walkToAsync(standPos.x + 0.5, standPos.y, standPos.z + 0.5, { tolerance: 0.45, timeoutMs: 8000 })
      }
    }

    // Evaluasi ulang support dari posisi berdiri terbaru & tolak klik back-face, di luar reach, atau overlapping
    support = this._findSupportNeighbor({ x: tx, y: ty, z: tz }, { eyePos: this.bot.position })
    if (!support) return false
    refPos = { x: tx + support.dx, y: ty + support.dy, z: tz + support.dz }
    const distAfter = this.bot.position
      ? Math.hypot(this.bot.position.x - (tx + 0.5), this.bot.position.y - (ty + 0.5), this.bot.position.z - (tz + 0.5))
      : 0
    if (distAfter > MAX_REACH - 0.15) return false
    if (!this._isFaceVisibleFrom(this.bot.position, refPos, support.face)) return false
    if (this._isBotOverlappingBlock({ x: tx, y: ty, z: tz })) return false

    const hotbarSlot = await this._selectTempBlockHotbar()
    if (hotbarSlot === -1) return false

    if (!this._hasClearRayToPoint(this.bot.position, refPos.x + support.click.x, refPos.y + support.click.y, refPos.z + support.click.z, refPos, MAX_REACH - 0.1)) {
      return false
    }

    this.bot.lookAt(refPos.x + support.click.x, refPos.y + support.click.y, refPos.z + support.click.z)
    await sleep(160)

    // Coba 1x di posisi ini; jika gagal, langsung pindah ke posisi berdiri lain lalu coba 1x lagi!
    const tryTempOnce = async () => {
      const placed = await this.bot.placeBlockAt(refPos, support.face, support.click, hotbarSlot, 1200)
      const check = wt.getBlock(tx, ty, tz)
      return (placed && (!check.loaded || !check.isAir)) || (check.loaded && !check.isAir)
    }

    let ok = await tryTempOnce()
    if (!ok) {
      const curStand = this.bot.position
        ? { x: Math.floor(this.bot.position.x), y: Math.floor(this.bot.position.y - 1.5), z: Math.floor(this.bot.position.z) }
        : null
      const altStand = this._findBestStandPosition({ x: tx, y: ty, z: tz }, {
        refPos,
        face: support.face,
        click: support.click,
        minFeetY: needMinFeetY,
        excludePos: curStand
      })
      if (altStand) {
        const moved = await this.bot.walkToAsync(altStand.x + 0.5, altStand.y, altStand.z + 0.5, { tolerance: 0.35, timeoutMs: 6000 })
        if (moved && this._isFaceVisibleFrom(this.bot.position, refPos, support.face) &&
          this._hasClearRayToPoint(this.bot.position, refPos.x + support.click.x, refPos.y + support.click.y, refPos.z + support.click.z, refPos, MAX_REACH - 0.1) &&
          !this._isBotOverlappingBlock({ x: tx, y: ty, z: tz })) {
          this.bot.lookAt(refPos.x + support.click.x, refPos.y + support.click.y, refPos.z + support.click.z)
          await sleep(160)
          ok = await tryTempOnce()
        }
      }
    }

    if (ok && !this._isSchematicPosition(tx, ty, tz)) {
      if (!this.tempBlocks.some(b => b.x === tx && b.y === ty && b.z === tz)) {
        this.tempBlocks.push({ x: tx, y: ty, z: tz })
        this._saveStorageCatalog()
      }
    }
    return ok
  }

  /**
   * Pastikan bot naik (pillar-up dirt / tangga) atau turun ke ketinggian `desiredFeetY`
   * sebelum menaruh block di layer lebih tinggi atau block directional khusus (piston/observer).
   */
  async _ensureBotElevation (desiredFeetY, block, req, runId) {
    if (!this.bot.position || !this.bot.worldTracker) return
    const wt = this.bot.worldTracker
    // Jika bot terjebak di dalam sumur/ruang tertutup 1x1 (semua 4 sisi terhalang dinding),
    // naik keluar pakai 1-2 temp dirt lalu bongkar lagi di belakangnya!
    await this._escapeIfTrapped(runId)
    if (this._buildRunId !== runId) return false

    const curFeetY = Math.floor(this.bot.position.y - 1.5)

    // Jika terlalu tinggi (mis. untuk pasang piston facing=down dari bawah) -> turun dulu!
    if (req && req.verticalRelation === 'below' && curFeetY > desiredFeetY) {
      await this._descendToY(desiredFeetY, runId)
      return
    }

    // Sudah cukup tinggi untuk menjangkau top-face / layer ini — jika target jauh dan tidak ada jalan A* langsung,
    // coba JEMBATAN HORIZONTAL (place block ke depan — jauh lebih hemat dirt daripada turun-naik pilar baru!),
    // baru fallback turun jika jembatan tidak memungkinkan.
    if (curFeetY >= desiredFeetY) {
      const horizFar = Math.hypot(this.bot.position.x - (block.x + 0.5), this.bot.position.z - (block.z + 0.5))
      if (horizFar > MAX_REACH - 0.35) {
        const nearPlat = this._findBestStandPosition(block, { minFeetY: desiredFeetY - 1, maxFeetY: desiredFeetY + 1, req })
        const canWalk = nearPlat && this.bot._computeAStarPath && this.bot._computeAStarPath(this.bot.position, nearPlat)
        if (!canWalk) {
          // 1. Coba bangun jembatan horizontal langsung di ketinggian sekarang (pakai block schematic asli jika cocok, atau dirt)
          const bridged = await this._bridgeBotHorizontally(block, runId, { maxSteps: 6 })
          if (this._buildRunId !== runId) return false
          if (bridged) return true

          // 2. Jika tidak bisa menjembatani (mis. terhalang sel schematic non-solid / terlalu jauh), turun jika di atas temp pillar
          const bx = Math.floor(this.bot.position.x)
          const bz = Math.floor(this.bot.position.z)
          const onTempPillar = this.tempBlocks.some(tb => tb.x === bx && tb.z === bz && tb.y === curFeetY - 1)
          if (onTempPillar) {
            await this._descendToY(curFeetY - 8, runId)
            if (this._buildRunId !== runId) return false
          } else {
            return false
          }
        } else {
          return true
        }
      } else {
        return true
      }
    }

    // 1. Cek apakah sudah ada platform pijakan padat pada ketinggian desiredFeetY YANG BENAR-BENAR BISA DICAPAI via A*!
    const existingPlatform = this._findBestStandPosition(block, { minFeetY: desiredFeetY, maxFeetY: desiredFeetY + 1, req })
    if (existingPlatform && existingPlatform.y >= desiredFeetY) {
      const pathOk = Math.abs(existingPlatform.y - curFeetY) <= 1 ||
        Boolean(this.bot._computeAStarPath && this.bot._computeAStarPath(this.bot.position, existingPlatform))
      if (pathOk) {
        const walked = await this.bot.walkToAsync(existingPlatform.x + 0.5, existingPlatform.y, existingPlatform.z + 0.5, {
          tolerance: 0.5,
          timeoutMs: 8000
        })
        if (this._buildRunId !== runId) return
        if (walked && Math.floor(this.bot.position.y - 1.5) >= desiredFeetY) return
      }
    }

    // 2. Cari kolom pillar aman di luar/sekitar block target (WAJIB terjangkau A* dan punya garis pandang bersih dari puncaknya!)
    const pillarSpot = this._findSafePillarSpot(block, desiredFeetY, req)
    if (!pillarSpot) {
      // JANGAN PERNAH pillar ke atas secara membabi-buta jika tidak ada titik pillar yang dekat & aman di sekitar target!
      return false
    }
    const distHoriz = Math.hypot(this.bot.position.x - (pillarSpot.x + 0.5), this.bot.position.z - (pillarSpot.z + 0.5))
    if (distHoriz > 0.45) {
      await this.bot.walkToAsync(pillarSpot.x + 0.5, curFeetY, pillarSpot.z + 0.5, {
        tolerance: 0.3,
        timeoutMs: 7000
      })
      if (this._buildRunId !== runId) return false
    }

    // Pastikan bot BENAR-BENAR sudah tiba di pillarSpot & dekat dengan block target sebelum mulai menumpuk dirt ke atas!
    const distAfterSpot = Math.hypot(this.bot.position.x - (pillarSpot.x + 0.5), this.bot.position.z - (pillarSpot.z + 0.5))
    const distAfterBlock = Math.hypot(this.bot.position.x - (block.x + 0.5), this.bot.position.z - (block.z + 0.5))
    if (distAfterSpot > 0.85 || distAfterBlock > 3.6) {
      return false
    }

    const updatedFeetY = Math.floor(this.bot.position.y - 1.5)
    const stepsNeeded = Math.max(0, desiredFeetY - updatedFeetY)
    if (stepsNeeded > 0) {
      return await this._pillarBotUp(stepsNeeded, runId)
    }
    return true
  }

  /**
   * Cek apakah block schematic aman dipakai langsung sebagai pijakan/pillar ke atas
   * (block penuh solid non-directional seperti cobblestone/glass/stone/obsidian).
   */
  _isSafeScaffoldSchematicBlock (sb) {
    if (!sb || !sb.name || !sb.itemName) return false
    const n = String(sb.name).toLowerCase().replace(/^minecraft:/, '')
    if (this._isFluidName(n) || isWaterloggedBlock(sb)) return false
    if (/leaves|piston|observer|dropper|dispenser|hopper|chest|shulker|barrel|furnace|smoker|stairs|slab|wall|fence|gate|door|trapdoor|redstone|repeater|comparator|torch|lever|button|plate|carpet|snow|glass_pane|bars|chain|lantern|sign|banner|sand|gravel|concrete_powder|anvil|tnt|magma|cactus|slime|honey|scaffolding|fire|rail|vine|web|berry|wither|tripwire|hook|string|bed|cake|candle|flower|sapling|bush|kelp|coral/.test(n)) {
      return false
    }
    return /cobblestone|stone|deepslate|brick|planks|obsidian|concrete|terracotta|glass|wool|quartz|netherrack|basalt|blackstone|andesite|diorite|granite|prismarine|purpur|end_stone|copper|iron_block|gold_block|diamond_block|emerald_block|dirt|mud|log|wood|clay/.test(n)
  }

  _findSafePillarSpot (block, desiredFeetY, req) {
    const wt = this.bot.worldTracker
    const p = this.bot.position || { x: block.x, y: block.y + 1.62, z: block.z }
    const curFeetY = Math.floor(p.y - 1.5)
    let best = null
    let bestScore = Infinity

    const minHorizPillar = desiredFeetY >= block.y + 1 ? 0.9 : MIN_STAND_DIST
    for (let dx = -3; dx <= 3; dx++) {
      for (let dz = -3; dz <= 3; dz++) {
        const horiz = Math.hypot(dx, dz)
        if (horiz < minHorizPillar || horiz > 3.2) continue
        const px = block.x + dx
        const pz = block.z + dz

        // Kolom dari curFeetY sampai desiredFeetY + 2 harus bebas block padat;
        // jika posisi schematic di sepanjang kolom adalah block solid biasa yang stoknya kita bawa,
        // BOLEH dipakai langsung sebagai pilar scaffolding ke atas (hemat dirt)!
        let clear = true
        let realScaffoldBlocks = 0
        for (let y = curFeetY; y <= desiredFeetY + 2; y++) {
          const wb = wt.getBlock(px, y, pz)
          if (wb.loaded && !wb.isAir) {
            clear = false
            break
          }
          if (y < desiredFeetY && this._isSchematicPosition(px, y, pz)) {
            const sbHere = this._schemBlockMap?.get(posKey(px, y, pz))
            if (sbHere && this._isSafeScaffoldSchematicBlock(sbHere) && this._findInventorySlotForItem(sbHere.itemName) !== -1) {
              realScaffoldBlocks++
            } else {
              clear = false
              break
            }
          }
        }
        if (!clear) continue

        // Lantai bawah kolom harus padat & tidak berbahaya
        const floor = wt.getBlock(px, curFeetY - 1, pz)
        if (this._isHazardBlock(floor)) continue
        if (floor.loaded && !floor.isSolid) continue

        // Pastikan dari puncak pilar nanti BENAR-BENAR ada sisi support yang terlihat & bebas halangan 3D
        // (agar bot TIDAK PERNAH capek-capek naik pilar 3 blok lalu langsung "Skip terhalang block lain" dan turun lagi!)
        const topEye = { x: px + 0.5, y: desiredFeetY + 1.62, z: pz + 0.5 }
        const supAtTop = this._findSupportNeighbor(block, { requiredSupport: req?.requiredSupport, eyePos: topEye })
        if (supAtTop) {
          const sRef = { x: block.x + supAtTop.dx, y: block.y + supAtTop.dy, z: block.z + supAtTop.dz }
          const visTop = this._isFaceVisibleFrom(topEye, sRef, supAtTop.face)
          const rayTop = this._hasClearRayToPoint(topEye, sRef.x + supAtTop.click.x, sRef.y + supAtTop.click.y, sRef.z + supAtTop.click.z, sRef, MAX_REACH - 0.1)
          if (!visTop || !rayTop) continue
        } else if (!this._hasClearRayToPoint(topEye, block.x + 0.5, block.y + 0.5, block.z + 0.5, block, MAX_REACH)) {
          continue
        }

        // Pastikan titik dasar pilar BENAR-BENAR bisa dijangkau jalan kaki (A*) dari posisi bot sekarang
        const distFromBot = Math.hypot(px + 0.5 - p.x, pz + 0.5 - p.z)
        if (distFromBot > 1.2 && this.bot._computeAStarPath) {
          const pathToSpot = this.bot._computeAStarPath(p, { x: px, y: curFeetY, z: pz })
          if (!pathToSpot) continue
        }

        let score = distFromBot
        if (realScaffoldBlocks > 0) score -= Math.min(3.5, realScaffoldBlocks * 1.5)
        if (horiz >= 2.8) score += 3.0 // hindari berdiri terlalu jauh agar tidak gagal raycast top-face
        if (req && req.preferredSide) {
          score += Math.hypot(dx - req.preferredSide.dx, dz - req.preferredSide.dz) * 1.5
        }
        if (score < bestScore) {
          bestScore = score
          best = { x: px, z: pz }
        }
      }
    }
    return best
  }

  /**
   * Pastikan block punya block penyangga padat (jika melayang, pasang pilar temporary dirt dari bawah).
   */
  async _ensureReachAndSupport (block, req, runId) {
    const wt = this.bot.worldTracker
    let support = this._findSupportNeighbor(block, { requiredSupport: req?.requiredSupport, eyePos: this.bot.position })

    // Jika tetangga samping yang ditemukan ternyata tidak punya posisi berdiri yang bisa melihat face-nya,
    // jangan paksakan fallback sisi samping yang mustahil diklik — bangun penyangga di bawah block (face=1)!
    if (support && !req?.requiredSupport) {
      const sRef = { x: block.x + support.dx, y: block.y + support.dy, z: block.z + support.dz }
      const visNow = this._isFaceVisibleFrom(this.bot.position, sRef, support.face)
      const reachNow = this.bot.position
        ? Math.hypot(this.bot.position.x - (block.x + 0.5), this.bot.position.y - (block.y + 0.5), this.bot.position.z - (block.z + 0.5)) <= MAX_REACH - 0.2
        : true
      if (!visNow || !reachNow) {
        const standCheck = this._findBestStandPosition(block, {
          refPos: sRef,
          face: support.face,
          req,
          minFeetY: support.face === 1 ? block.y - 1 : Math.min(block.y - 1, Math.floor((this.bot.position?.y ?? block.y) - 1.5))
        })
        if (!standCheck) support = null
      }
    }

    if (!support) {
      // Jika block wajib menempel ke support tertentu (mis. tripwire_hook/repeater), bangun support-nya dulu jika belum ada
      if (req && req.requiredSupport) {
        const sx = block.x + req.requiredSupport.dx
        const sy = block.y + req.requiredSupport.dy
        const sz = block.z + req.requiredSupport.dz
        const nb = wt.getBlock(sx, sy, sz)
        if (nb.loaded && !nb.isAir && !this._isFluidName(nb.name)) {
          return req.requiredSupport
        }
        return null
      }

      // Pastikan subchunk di bawah block sudah termuat sebelum mencari lantai padat
      const belowSample = wt.getBlock(block.x, block.y - 2, block.z)
      if (!belowSample.loaded && wt.requestSubChunk) {
        wt.requestSubChunk(block.x, block.y - 2, block.z, true)
        await sleep(400)
      }

      // Cari lantai padat tertinggi di bawah (block.x, block.y - 1, block.z), maksimal 18 blok ke bawah
      let groundY = null
      for (let y = block.y - 1; y >= block.y - 18; y--) {
        const wb = wt.getBlock(block.x, y, block.z)
        if (wb.loaded && !wb.isAir && !this._isFluidName(wb.name)) {
          groundY = y
          break
        }
      }
      const verticalSteps = groundY !== null ? (block.y - 1 - groundY) : Infinity

      // UTAMAKAN JEMBATAN HORIZONTAL di y = block.y - 1 (atau y = block.y) jika butuh lebih sedikit block daripada pilar dari tanah!
      // Menghemat dirt secara drastis saat membangun di ketinggian!
      let hBridge = this._findHorizontalSupportBridge(block.x, block.y - 1, block.z, 4)
      if (!hBridge || hBridge.length > verticalSteps) {
        // Coba juga jembatan 1-3 block di y = block.y menuju salah satu tetangga samping block
        for (const [dx, dz] of [[1, 0], [-1, 0], [0, 1], [0, -1]]) {
          const cand = this._findHorizontalSupportBridge(block.x + dx, block.y, block.z + dz, 3, {
            excludeKey: posKey(block.x, block.y, block.z)
          })
          if (cand && (!hBridge || cand.length < hBridge.length)) {
            hBridge = cand
          }
        }
      }

      if (hBridge && hBridge.length > 0 && hBridge.length <= Math.min(4, verticalSteps)) {
        let bridgeOk = true
        for (const cell of hBridge) {
          if (this._buildRunId !== runId) return null
          const placedCell = await this._placeScaffoldOrRealBlockAt(cell.x, cell.y, cell.z, runId, { minFeetY: cell.y - 1 })
          if (!placedCell) {
            bridgeOk = false
            break
          }
          await sleep(140)
        }
        if (bridgeOk) {
          support = this._findSupportNeighbor(block, { eyePos: this.bot.position })
        }
      }

      // Jika jembatan horizontal tidak tersedia/lebih panjang daripada pilar vertikal, bangun pilar vertikal dari bawah
      if (!support && groundY !== null) {
        let pillarOk = true
        for (let py = groundY + 1; py <= block.y - 1; py++) {
          if (this._buildRunId !== runId) return null
          const feetY = Math.floor((this.bot.position?.y ?? py) - 1.5)
          if (py > feetY + 1) {
            // Langsung naik ke ketinggian final target (block.y - 1) agar tidak perlu pillar setengah-setengah (1 blok lalu kurang tinggi)!
            await this._ensureBotElevation(Math.max(py - 1, block.y - 1), { x: block.x, y: py, z: block.z }, {}, runId)
          }
          const ok = await this._placeScaffoldOrRealBlockAt(block.x, py, block.z, runId, { minFeetY: py - 1 })
          if (!ok) {
            pillarOk = false
            break
          }
          await sleep(160)
        }
        if (pillarOk) {
          support = this._findSupportNeighbor(block, { eyePos: this.bot.position })
        }
      }

      // Fallback: coba taruh 1 temp block di tetangga yang sudah punya support padat (hindari posisi schematic!)
      if (!support) {
        for (const n of SUPPORT_NEIGHBORS) {
          const sx = block.x + n.dx
          const sy = block.y + n.dy
          const sz = block.z + n.dz
          if (this._isSchematicPosition(sx, sy, sz)) continue
          const nb = wt.getBlock(sx, sy, sz)
          if (nb.loaded && nb.isAir && this._findSupportNeighbor({ x: sx, y: sy, z: sz })) {
            const ok = await this._placeTempBlockAt(sx, sy, sz)
            if (ok) {
              support = n
              break
            }
          }
        }
      }
    }

    return support
  }

  /**
   * Cari jembatan horizontal terpendek pada ketinggian `ty` untuk menghubungkan `(tx, ty, tz)`
   * ke block padat terdekat yang sudah ada (maks `maxLen` blok). Mengembalikan array koordinat
   * berurutan dari sisi dekat jangkar padat menuju `(tx, ty, tz)`.
   */
  _findHorizontalSupportBridge (tx, ty, tz, maxLen = 4, opts = {}) {
    const wt = this.bot.worldTracker
    if (!wt) return null
    const startBlk = wt.getBlock(tx, ty, tz)
    if (!startBlk.loaded || !startBlk.isAir) return null
    if (!this._canUseCellForScaffold(tx, ty, tz)) return null

    const startKey = posKey(tx, ty, tz)
    if (opts.excludeKey && startKey === opts.excludeKey) return null

    const dirs = [[1, 0], [-1, 0], [0, 1], [0, -1]]
    const visited = new Set([startKey])
    const queue = [{ x: tx, z: tz, path: [{ x: tx, y: ty, z: tz }] }]

    while (queue.length > 0) {
      const cur = queue.shift()
      // Cek apakah node ini bersebelahan langsung dengan block padat yang sudah ada (bisa dijadikan jangkar!)
      for (const [dx, dz] of dirs) {
        const ax = cur.x + dx
        const az = cur.z + dz
        const ab = wt.getBlock(ax, ty, az)
        if (ab.loaded && !ab.isAir && ab.isSolid && !this._isFluidName(ab.name)) {
          // Balik urutan: pasang mulai dari sel yang menempel ke jangkar padat -> menuju (tx, ty, tz)!
          return cur.path.slice().reverse()
        }
      }
      if (cur.path.length >= maxLen) continue
      for (const [dx, dz] of dirs) {
        const nx = cur.x + dx
        const nz = cur.z + dz
        const nk = posKey(nx, ty, nz)
        if (visited.has(nk)) continue
        if (opts.excludeKey && nk === opts.excludeKey) continue
        visited.add(nk)
        const nb = wt.getBlock(nx, ty, nz)
        if (!nb.loaded || !nb.isAir) continue
        if (!this._canUseCellForScaffold(nx, ty, nz)) continue
        queue.push({ x: nx, z: nz, path: [...cur.path, { x: nx, y: ty, z: nz }] })
      }
    }
    return null
  }

  _canUseCellForScaffold (x, y, z) {
    if (!this._isSchematicPosition(x, y, z)) return true
    const sbHere = this._schemBlockMap ? this._schemBlockMap.get(posKey(x, y, z)) : null
    return Boolean(
      sbHere &&
      this._isSafeScaffoldSchematicBlock(sbHere) &&
      this._findInventorySlotForItem(sbHere.itemName) !== -1
    )
  }

  /**
   * Pasang block scaffolding di (x, y, z): otomatis memakai block schematic asli jika sel itu memang
   * butuh block solid sederhana yang ada di inventory, atau fallback temporary dirt!
   */
  async _placeScaffoldOrRealBlockAt (x, y, z, runId, opts = {}) {
    const wt = this.bot.worldTracker
    const wb = wt ? wt.getBlock(x, y, z) : null
    if (wb && wb.loaded && !wb.isAir && wb.isSolid) return true

    const schemHere = this._schemBlockMap ? this._schemBlockMap.get(posKey(x, y, z)) : null
    const useReal = Boolean(
      schemHere &&
      this._isSafeScaffoldSchematicBlock(schemHere) &&
      this._findInventorySlotForItem(schemHere.itemName) !== -1
    )
    if (!useReal) {
      if (this._isSchematicPosition(x, y, z)) return false
      return await this._placeTempBlockAt(x, y, z, opts)
    }

    // Pasang block schematic asli pada (x, y, z)
    const sup = this._findSupportNeighbor({ x, y, z }, { eyePos: this.bot.position })
    if (!sup) return false
    const refPos = { x: x + sup.dx, y: y + sup.dy, z: z + sup.dz }
    let invSlot = this._findInventorySlotForItem(schemHere.itemName)
    if (invSlot === -1) return false
    let hb = invSlot
    if (invSlot >= 9) {
      hb = this._pickHotbarTargetSlot()
      const swapped = await this.bot.swapSlots(invSlot, hb)
      await sleep(160)
      if (!swapped) return false
    }
    this.bot.selectHotbarSlot(hb)
    await sleep(130)

    const dist = this.bot.position
      ? Math.hypot(this.bot.position.x - (x + 0.5), this.bot.position.y - (y + 0.5), this.bot.position.z - (z + 0.5))
      : 0
    const vis = this._isFaceVisibleFrom(this.bot.position, refPos, sup.face)
    const ray = this._hasClearRayToPoint(this.bot.position, refPos.x + sup.click.x, refPos.y + sup.click.y, refPos.z + sup.click.z, refPos, MAX_REACH - 0.1)
    if (dist > MAX_REACH - 0.2 || !vis || !ray) {
      const stand = this._findBestStandPosition({ x, y, z }, { refPos, face: sup.face, click: sup.click, minFeetY: opts.minFeetY })
      if (stand) {
        await this.bot.walkToAsync(stand.x + 0.5, stand.y, stand.z + 0.5, { tolerance: 0.35, timeoutMs: 6000 })
        if (this._buildRunId !== runId) return false
      }
    }
    const dist2 = this.bot.position
      ? Math.hypot(this.bot.position.x - (x + 0.5), this.bot.position.y - (y + 0.5), this.bot.position.z - (z + 0.5))
      : 0
    if (dist2 > MAX_REACH - 0.1) return false
    if (!this._isFaceVisibleFrom(this.bot.position, refPos, sup.face)) return false
    if (!this._hasClearRayToPoint(this.bot.position, refPos.x + sup.click.x, refPos.y + sup.click.y, refPos.z + sup.click.z, refPos, MAX_REACH - 0.1)) return false

    this.bot.lookAt(refPos.x + sup.click.x, refPos.y + sup.click.y, refPos.z + sup.click.z)
    await sleep(140)
    const ok = await this.bot.placeBlockAt(refPos, sup.face, sup.click, hb, 1500)
    if (ok) {
      this._recountBuiltBlocks()
      return true
    }
    return false
  }

  /**
   * Bangun jembatan horizontal (place block ke depan sambil sneak di tepi block) pada ketinggian `curFeetY - 1`
   * untuk menjangkau `targetBlock` tanpa perlu turun ke lantai dan bikin pilar baru yang boros dirt!
   */
  async _bridgeBotHorizontally (targetBlock, runId, opts = {}) {
    if (!this.bot.position || !this.bot.worldTracker) return false
    const wt = this.bot.worldTracker
    const maxSteps = opts.maxSteps || 6
    const startX = Math.floor(this.bot.position.x)
    const curFeetY = Math.floor(this.bot.position.y - 1.5)
    const startZ = Math.floor(this.bot.position.z)
    const floorY = curFeetY - 1

    // Harus sedang berdiri di atas block padat sebelum mulai menjembatani
    const startFloor = wt.getBlock(startX, floorY, startZ)
    if (!startFloor.loaded || !startFloor.isSolid) return false

    // Cari jalur jembatan horizontal 2D terpendek (Dijkstra mini, memprioritaskan block padat eksisting lalu air yg aman di-bridge)
    const dirs = [[1, 0], [-1, 0], [0, 1], [0, -1]]
    const startKey = `${startX},${startZ}`
    const bestCost = new Map([[startKey, 0]])
    const parent = new Map()
    const pq = [{ x: startX, z: startZ, cost: 0, steps: 0 }]
    let goalNode = null

    while (pq.length > 0) {
      pq.sort((a, b) => a.cost - b.cost)
      const cur = pq.shift()
      const ck = `${cur.x},${cur.z}`
      if (cur.cost > (bestCost.get(ck) ?? Infinity)) continue

      const hdToTarget = Math.hypot(cur.x + 0.5 - (targetBlock.x + 0.5), cur.z + 0.5 - (targetBlock.z + 0.5))
      if (cur.steps > 0 && hdToTarget >= 1.1 && hdToTarget <= 3.1) {
        const eyeTest = { x: cur.x + 0.5, y: curFeetY + 1.62, z: cur.z + 0.5 }
        const dist3 = Math.hypot(eyeTest.x - (targetBlock.x + 0.5), eyeTest.y - (targetBlock.y + 0.5), eyeTest.z - (targetBlock.z + 0.5))
        if (dist3 <= MAX_REACH - 0.25 && this._hasClearRayToPoint(eyeTest, targetBlock.x + 0.5, targetBlock.y + 0.5, targetBlock.z + 0.5, targetBlock, MAX_REACH)) {
          goalNode = cur
          break
        }
      }
      if (cur.steps >= maxSteps) continue

      for (const [dx, dz] of dirs) {
        const nx = cur.x + dx
        const nz = cur.z + dz
        // Jangan jalan menabrak sel targetBlock sendiri
        if (nx === targetBlock.x && nz === targetBlock.z && (curFeetY === targetBlock.y || curFeetY + 1 === targetBlock.y)) continue
        const feetB = wt.getBlock(nx, curFeetY, nz)
        const headB = wt.getBlock(nx, curFeetY + 1, nz)
        if ((feetB.loaded && feetB.isSolid) || this._isHazardBlock(feetB)) continue
        if ((headB.loaded && headB.isSolid) || this._isHazardBlock(headB)) continue

        const flB = wt.getBlock(nx, floorY, nz)
        if (!flB.loaded || this._isHazardBlock(flB)) continue
        let stepCost = 0
        if (flB.isSolid) {
          stepCost = 0.5 // sudah ada lantai padat — gratis jalan!
        } else if (flB.isAir) {
          if (!this._canUseCellForScaffold(nx, floorY, nz)) continue
          stepCost = this._isSchematicPosition(nx, floorY, nz) ? 1.0 : 1.6
        } else {
          continue
        }

        const nk = `${nx},${nz}`
        const nCost = cur.cost + stepCost
        if (nCost < (bestCost.get(nk) ?? Infinity)) {
          bestCost.set(nk, nCost)
          parent.set(nk, { x: cur.x, z: cur.z })
          pq.push({ x: nx, z: nz, cost: nCost, steps: cur.steps + 1 })
        }
      }
    }

    if (!goalNode) return false

    // Rekonstruksi daftar langkah jembatan
    const stepsList = []
    let trace = { x: goalNode.x, z: goalNode.z }
    while (trace && !(trace.x === startX && trace.z === startZ)) {
      stepsList.push(trace)
      trace = parent.get(`${trace.x},${trace.z}`)
    }
    stepsList.reverse()
    if (stepsList.length === 0) return false

    const sideFaceFor = (dx, dz) => {
      if (dx === 1) return { face: 5, click: { x: 1.0, y: 0.75, z: 0.5 } }
      if (dx === -1) return { face: 4, click: { x: 0.0, y: 0.75, z: 0.5 } }
      if (dz === 1) return { face: 3, click: { x: 0.5, y: 0.75, z: 1.0 } }
      return { face: 2, click: { x: 0.5, y: 0.75, z: 0.0 } }
    }

    let movedAny = false
    let cx = startX
    let cz = startZ
    try {
      for (const step of stepsList) {
        if (this._buildRunId !== runId) break
        const nx = step.x
        const nz = step.z
        const dx = nx - cx
        const dz = nz - cz
        const flNow = wt.getBlock(nx, floorY, nz)

        if (!flNow.loaded || !flNow.isSolid) {
          // Tentukan pakai block schematic asli (jika cocok) atau temp dirt
          const schemHere = this._schemBlockMap ? this._schemBlockMap.get(posKey(nx, floorY, nz)) : null
          const useReal = Boolean(
            schemHere &&
            this._isSafeScaffoldSchematicBlock(schemHere) &&
            this._findInventorySlotForItem(schemHere.itemName) !== -1
          )
          let slotNow = -1
          if (useReal) {
            const invSlot = this._findInventorySlotForItem(schemHere.itemName)
            if (invSlot >= 0) {
              slotNow = invSlot
              if (invSlot >= 9) {
                slotNow = this._pickHotbarTargetSlot()
                const swapped = await this.bot.swapSlots(invSlot, slotNow)
                await sleep(150)
                if (!swapped) slotNow = -1
              }
              if (slotNow >= 0) {
                this.bot.selectHotbarSlot(slotNow)
                await sleep(120)
              }
            }
          } else {
            if (this._isSchematicPosition(nx, floorY, nz)) break
            slotNow = await this._selectTempBlockHotbar()
          }
          if (slotNow === -1) break

          // Sneak & maju ke tepi block saat ini (0.72 = 1.22 -> mata sudah 0.22 blok melewati bidang sisi agar lolos GrimAC,
          // dan hitbox ±0.30 masih 0.08 blok aman di atas block pijakan + dilindungi vanilla sneak edge-clamp!)
          this.bot.toggleSneak(true)
          await sleep(120)
          const edgeX = cx + 0.5 + dx * 0.72
          const edgeZ = cz + 0.5 + dz * 0.72
          await this.bot.walkToAsync(edgeX, curFeetY, edgeZ, { direct: true, tolerance: 0.08, timeoutMs: 2500 })
          if (this._buildRunId !== runId) break
          if (Math.floor(this.bot.position.y - 1.5) < curFeetY) break // kalau sempat jatuh, hentikan jembatan

          const { face, click } = sideFaceFor(dx, dz)
          const refBlock = { x: cx, y: floorY, z: cz }
          this.bot.lookAt(refBlock.x + click.x, refBlock.y + click.y, refBlock.z + click.z)
          await sleep(150)

          const placed = await this.bot.placeBlockAt(refBlock, face, click, slotNow, 1500)
          const verifyBlk = wt.getBlock(nx, floorY, nz)
          if (!placed && (!verifyBlk.loaded || !verifyBlk.isSolid)) {
            break
          }
          if (useReal) {
            this._recountBuiltBlocks()
          } else if (!this._isSchematicPosition(nx, floorY, nz)) {
            if (!this.tempBlocks.some(b => b.x === nx && b.y === floorY && b.z === nz)) {
              this.tempBlocks.push({ x: nx, y: floorY, z: nz })
              this._saveStorageCatalog()
            }
          }
        }

        // Langkahkan kaki ke atas block jembatan yang baru (tetap aman di curFeetY)
        const walkedStep = await this.bot.walkToAsync(nx + 0.5, curFeetY, nz + 0.5, { tolerance: 0.3, timeoutMs: 3000 })
        if (!walkedStep || Math.floor(this.bot.position.y - 1.5) < curFeetY) break
        cx = nx
        cz = nz
        movedAny = true
      }
    } finally {
      this.bot.toggleSneak(false)
    }

    const finalDist = Math.hypot(this.bot.position.x - (targetBlock.x + 0.5), this.bot.position.z - (targetBlock.z + 0.5))
    return movedAny && finalDist <= MAX_REACH
  }

  /**
   * Deteksi jika bot terjebak di sumur/ruang 1x1 (semua 4 arah samping tertutup dinding sehingga tidak bisa jalan/bridge),
   * lalu pillar-up keluar ke bibir dinding & hancurkan dirt pelarian di belakangnya!
   */
  async _escapeIfTrapped (runId) {
    if (!this.bot.position || !this.bot.worldTracker) return false
    const wt = this.bot.worldTracker
    const bx = Math.floor(this.bot.position.x)
    const curFeetY = Math.floor(this.bot.position.y - 1.5)
    const bz = Math.floor(this.bot.position.z)
    const dirs = [[1, 0], [-1, 0], [0, 1], [0, -1]]

    // Cek apakah minimal 1 dari 4 arah horizontal bisa dilangkahi (rata, naik 1, atau turun 1-2 ke lantai padat / udara terbuka)
    const canExitSide = (x, fy, z) => {
      for (const [dx, dz] of dirs) {
        const nx = x + dx
        const nz = z + dz
        const f0 = wt.getBlock(nx, fy, nz)
        const h0 = wt.getBlock(nx, fy + 1, nz)
        // Rata atau turun
        if ((!f0.loaded || !f0.isSolid) && (!h0.loaded || !h0.isSolid)) {
          return true
        }
        // Naik 1 blok (step up)
        const h1 = wt.getBlock(nx, fy + 2, nz)
        const aboveHead = wt.getBlock(x, fy + 2, z)
        if (f0.loaded && f0.isSolid && (!h0.loaded || !h0.isSolid) && (!h1.loaded || !h1.isSolid) && (!aboveHead.loaded || !aboveHead.isSolid)) {
          return true
        }
      }
      return false
    }

    if (canExitSide(bx, curFeetY, bz)) return false

    // Terjebak 4 sisi! Cari ketinggian keluar minimal (1..3 blok ke atas) yang punya tepi dinding aman untuk dipijak
    let stepsNeeded = 0
    let exitCell = null
    for (let h = 1; h <= 3; h++) {
      // Pastikan kolom di atas kepala bebas untuk naik h blok
      let clearUp = true
      for (let cy = curFeetY + 2; cy <= curFeetY + h + 1; cy++) {
        const b = wt.getBlock(bx, cy, bz)
        if (b.loaded && b.isSolid) {
          clearUp = false
          break
        }
      }
      if (!clearUp) break

      const targetFy = curFeetY + h
      for (const [dx, dz] of dirs) {
        const nx = bx + dx
        const nz = bz + dz
        const fl = wt.getBlock(nx, targetFy - 1, nz)
        const ft = wt.getBlock(nx, targetFy, nz)
        const hd = wt.getBlock(nx, targetFy + 1, nz)
        if (fl.loaded && fl.isSolid && !this._isHazardBlock(fl) && (!ft.loaded || !ft.isSolid) && (!hd.loaded || !hd.isSolid)) {
          stepsNeeded = h
          exitCell = { x: nx, y: targetFy, z: nz }
          break
        }
      }
      if (exitCell) break
    }

    if (!exitCell || stepsNeeded <= 0) return false
    console.log(`[SchematicBuild] Bot terjebak di ruang tertutup (${bx},${curFeetY},${bz}) — pillar keluar ${stepsNeeded} blok ke (${exitCell.x},${exitCell.y},${exitCell.z})`)
    const escapeBlocks = []
    for (let h = 0; h < stepsNeeded; h++) {
      escapeBlocks.push({ x: bx, y: curFeetY + h, z: bz })
    }
    const climbed = await this._pillarBotUp(stepsNeeded, runId, { escapeMode: true })
    if (!climbed || this._buildRunId !== runId) return false

    await this.bot.walkToAsync(exitCell.x + 0.5, exitCell.y, exitCell.z + 0.5, { direct: true, tolerance: 0.35, timeoutMs: 3500 })
    if (this._buildRunId !== runId) return false

    // Bersihkan kembali dirt pelarian dari sumur tepat setelah berhasil keluar (JANGAN jalan masuk lagi ke sumur untuk pungut!)
    const onlyEscape = new Set(escapeBlocks.map(p => posKey(p.x, p.y, p.z)))
    await this._cleanupTempBlocks(runId, { keepBelowY: null, onlyCoords: onlyEscape, skipCollect: true, skipDropSweep: true })
    return true
  }

  /**
   * Pillar-up tepat di bawah kaki bot: otomatis memakai block schematic asli jika posisi vertikalnya
   * cocok (cobblestone/glass/stone dll), atau fallback temporary dirt + cek penuh clearance kepala!
   */
  async _pillarBotUp (steps, runId, opts = {}) {
    if (steps <= 0) return false

    let climbed = 0
    for (let s = 0; s < steps; s++) {
      if (this._buildRunId !== runId) return climbed > 0
      const px = Math.floor(this.bot.position.x)
      const pz = Math.floor(this.bot.position.z)
      const startFeetY = Math.floor(this.bot.position.y - 1.5)

      // Tengahkan posisi bot SECARA KETAT (<= 0.12 blok) supaya hitbox ±0.30 tidak nyangkut pinggir block atas saat lompat!
      const offCenter = Math.hypot(this.bot.position.x - (px + 0.5), this.bot.position.z - (pz + 0.5))
      if (offCenter > 0.12) {
        await this.bot.walkToAsync(px + 0.5, startFeetY, pz + 0.5, { tolerance: 0.10, timeoutMs: 2400 })
        if (this._buildRunId !== runId) return climbed > 0
      }

      // Pastikan seluruh hitbox kepala (center + 4 sudut ±0.30) benar-benar bebas dari atap/overhang!
      const headBlk = this.bot.worldTracker ? this.bot.worldTracker.getBlock(px, startFeetY + 2, pz) : null
      const headBlocked = (headBlk && headBlk.loaded && headBlk.isSolid) ||
        (this.bot._hasSolidBlockAt && this.bot._hasSolidBlockAt(this.bot.position.x, startFeetY + 2.05, this.bot.position.z))
      if (headBlocked) break

      // Pilih block untuk pillar: pakai block schematic asli jika posisi (px, startFeetY, pz) memang butuh block solid sederhana!
      const schemHere = this._schemBlockMap ? this._schemBlockMap.get(posKey(px, startFeetY, pz)) : null
      const useRealBlock = Boolean(
        schemHere &&
        this._isSafeScaffoldSchematicBlock(schemHere) &&
        this._findInventorySlotForItem(schemHere.itemName) !== -1
      )

      const selectPillarSlot = async () => {
        if (useRealBlock) {
          let invSlot = this._findInventorySlotForItem(schemHere.itemName)
          if (invSlot === -1) return -1
          let hb = invSlot
          if (invSlot >= 9) {
            hb = this._pickHotbarTargetSlot()
            const swapped = await this.bot.swapSlots(invSlot, hb)
            await sleep(160)
            if (!swapped) return -1
          }
          this.bot.selectHotbarSlot(hb)
          await sleep(140)
          return hb
        }
        return await this._selectTempBlockHotbar()
      }

      // Tunggu sampai benar-benar napak tanah sebelum lompat
      for (let w = 0; w < 12 && !this.bot.onGround; w++) await sleep(50)

      this.bot.lookAt(px + 0.5, startFeetY - 0.1, pz + 0.5)
      this.bot.pitch = 88
      await sleep(100)

      let stepSuccess = false
      for (let retry = 0; retry < 2; retry++) {
        if (this._buildRunId !== runId) break
        const slotNow = await selectPillarSlot()
        if (slotNow === -1) break

        // Pastikan benar-benar napak tanah sebelum tiap lompatan
        for (let w = 0; w < 14 && !this.bot.onGround; w++) await sleep(50)
        if (!this.bot.onGround) {
          await sleep(150)
          continue
        }

        // Tengahkan ulang secara ketat jika posisi sempat bergeser
        const curOff = Math.hypot(this.bot.position.x - (px + 0.5), this.bot.position.z - (pz + 0.5))
        if (curOff > 0.14) {
          await this.bot.walkToAsync(px + 0.5, startFeetY, pz + 0.5, { tolerance: 0.10, timeoutMs: 2000 })
        }

        // Cek ulang kepala sebelum melompat
        if (this.bot._hasSolidBlockAt && this.bot._hasSolidBlockAt(this.bot.position.x, startFeetY + 2.05, this.bot.position.z)) {
          break
        }

        // Pastikan cooldown server (~1.5s + margin jitter jaringan) sudah lewat SEBELUM melompat
        const sinceAction = Date.now() - (this.bot._lastBlockActionAt || 0)
        if (sinceAction < 1600) {
          await sleep(1600 - sinceAction)
          if (this._buildRunId !== runId || !this.bot.onGround) continue
        }

        // Arahkan kepala tepat ke bawah kaki (pitch=89°) SETELAH selesai tunggu cooldown (agar tidak tertimpa move_player!)
        this.bot.lookAt(px + 0.5, startFeetY - 0.1, pz + 0.5)
        this.bot.pitch = 89
        await sleep(100)

        this.bot.jump()
        // Poll tiap 15ms sampai kaki bot >= startFeetY + 1.05, lalu tunggu 1 server tick (65ms) di puncak (+1.25)
        // supaya posisi AABB pemain di Paper/GeyserMC sudah 100% di atas block baru sebelum click_block diproses!
        const jumpStart = Date.now()
        let peakFeet = startFeetY
        while (Date.now() - jumpStart < 420) {
          const feetNow = (this.bot.position?.y ?? 0) - 1.6200103759765625
          if (feetNow > peakFeet) peakFeet = feetNow
          if (feetNow >= startFeetY + 1.05) break
          await sleep(15)
        }

        // Jika lompatan mentok atap (< +0.95 blok), langsung berhenti daripada spam gagal
        if (peakFeet < startFeetY + 0.95) break

        // Tunggu 65ms (~1.3 tick) saat bot masih melayang di puncak lompatan (+1.22..+1.25)
        // agar player_auth_input posisi tinggi sudah sempat diproses server sebelum click_block tiba!
        await sleep(65)

        const placed = await this.bot.placeBlockAt(
          { x: px, y: startFeetY - 1, z: pz },
          1,
          { x: 0.5, y: 1.0, z: 0.5 },
          slotNow,
          1000
        )

        // Tunggu bot mendarat di atas block baru
        await sleep(340)
        const newFeetY = Math.floor(this.bot.position.y - 1.5)
        const checkBlk = this.bot.worldTracker ? this.bot.worldTracker.getBlock(px, startFeetY, pz) : null
        if (placed || (checkBlk && checkBlk.loaded && !checkBlk.isAir)) {
          if (useRealBlock) {
            this._recountBuiltBlocks()
          } else if (opts.escapeMode || !this._isSchematicPosition(px, startFeetY, pz)) {
            if (!this.tempBlocks.some(b => b.x === px && b.y === startFeetY && b.z === pz)) {
              this.tempBlocks.push({ x: px, y: startFeetY, z: pz })
              this._saveStorageCatalog()
            }
          }
          if (newFeetY > startFeetY) {
            stepSuccess = true
            climbed++
            break
          }
        }
        await sleep(220)
      }
      if (!stepSuccess) break
    }
    return climbed > 0
  }

  /**
   * Turun dengan aman ke ketinggian `targetY` dengan memecah pilar dirt di bawah kaki
   * (otomatis jatuh mulus + langsung collect dirt yang pecah!).
   */
  async _descendToY (targetY, runId) {
    if (!this.bot.position || !this.bot.worldTracker) return
    const wt = this.bot.worldTracker
    let guard = 0
    while (this._buildRunId === runId && guard++ < 25) {
      const curFeetY = Math.floor(this.bot.position.y - 1.5)
      if (curFeetY <= targetY) break

      const px = Math.floor(this.bot.position.x)
      const pz = Math.floor(this.bot.position.z)
      const underY = curFeetY - 1
      const belowUnder = wt.getBlock(px, underY - 1, pz)
      if (this._isHazardBlock(belowUnder) || this._isHazardBlock(wt.getBlock(px, underY, pz))) {
        break
      }
      const tempIdx = this.tempBlocks.findIndex(tb => tb.x === px && tb.y === underY && tb.z === pz)
      if (tempIdx !== -1 && !this._isSchematicPosition(px, underY, pz)) {
        const broke = await this.bot.breakBlockAt(px, underY, pz, 1, null, null)
        if (broke) {
          this.tempBlocks.splice(tempIdx, 1)
          this._pendingTempDrops.push({ x: px, y: underY, z: pz, at: Date.now() })
          // Tunggu jatuh 1 blok & otomatis collect dirt yang pecah di bawah kaki!
          await sleep(450)
          continue
        }
      }
      // Jika tidak berdiri di atas temp block (mis. berdiri di atas tembok schematic di Y=-48 saat mau ke shulker di Y=-53),
      // cari tepi platform terdekat yang aman untuk melangkah turun (utamakan jatuh <= 3 blok tanpa damage; maks 5 blok jika HP > 14)!
      const hpNow = typeof this.bot.health === 'number' && this.bot.health > 0 ? this.bot.health : 20
      const maxDrop = hpNow > 14 ? 5 : 3
      const dirs = [[1, 0], [-1, 0], [0, 1], [0, -1]]
      let bestStepDown = null
      let bestStepScore = Infinity

      for (let ox = -5; ox <= 5; ox++) {
        for (let oz = -5; oz <= 5; oz++) {
          const ex = px + ox
          const ez = pz + oz
          const edgeDist = Math.hypot(ox, oz)
          if (edgeDist > 5.2) continue

          // Cek posisi tepi (ex, curFeetY, ez) bisa diinjak & dicapai
          const eFl = wt.getBlock(ex, curFeetY - 1, ez)
          const eFt = wt.getBlock(ex, curFeetY, ez)
          const eHd = wt.getBlock(ex, curFeetY + 1, ez)
          if (!eFl.loaded || !eFl.isSolid || this._isHazardBlock(eFl)) continue
          if ((eFt.loaded && eFt.isSolid) || this._isHazardBlock(eFt)) continue
          if ((eHd.loaded && eHd.isSolid) || this._isHazardBlock(eHd)) continue

          // Cek apakah ada tetangga samping yang bisa dilangkahi turun ke lantai aman
          let localDrop = null
          for (const [dx, dz] of dirs) {
            const nx = ex + dx
            const nz = ez + dz
            const nFt = wt.getBlock(nx, curFeetY, nz)
            const nHd = wt.getBlock(nx, curFeetY + 1, nz)
            if ((nFt.loaded && nFt.isSolid) || this._isHazardBlock(nFt)) continue
            if ((nHd.loaded && nHd.isSolid) || this._isHazardBlock(nHd)) continue

            // Telusuri kolom jatuh ke bawah sampai ketemu lantai padat aman
            let hazardInFall = false
            for (let drop = 1; drop <= maxDrop; drop++) {
              const landY = curFeetY - drop
              const bCell = wt.getBlock(nx, landY, nz)
              if (this._isHazardBlock(bCell)) {
                hazardInFall = true
                break
              }
              if (bCell.loaded && bCell.isSolid) break // terlalu dangkal / solid di atasnya
              const flBelow = wt.getBlock(nx, landY - 1, nz)
              if (this._isHazardBlock(flBelow)) {
                hazardInFall = true
                break
              }
              if (flBelow.loaded && flBelow.isSolid) {
                const dmgPenalty = drop <= 3 ? 0 : (drop - 3) * 14
                const sc = dmgPenalty + edgeDist + Math.abs(landY - targetY) * 0.3
                if (sc < bestStepScore) {
                  localDrop = { ex, ez, nx, nz, landY, drop, sc }
                }
                break
              }
            }
            if (hazardInFall) continue
          }

          if (localDrop && localDrop.sc < bestStepScore) {
            const reachable = (ox === 0 && oz === 0) ||
              (this.bot._computeAStarPath && this.bot._computeAStarPath(this.bot.position, { x: ex, y: curFeetY, z: ez }))
            if (reachable) {
              bestStepScore = localDrop.sc
              bestStepDown = localDrop
            }
          }
        }
      }

      if (!bestStepDown) break

      this.bot.toggleSneak(false)
      if (bestStepDown.ex !== px || bestStepDown.ez !== pz) {
        await this.bot.walkToAsync(bestStepDown.ex + 0.5, curFeetY, bestStepDown.ez + 0.5, { tolerance: 0.35, timeoutMs: 4500 })
        if (this._buildRunId !== runId) break
      }
      await this.bot.walkToAsync(bestStepDown.nx + 0.5, bestStepDown.landY, bestStepDown.nz + 0.5, { direct: true, tolerance: 0.45, timeoutMs: 3500 })
      // Tunggu mendarat mulus di lantai bawah
      for (let w = 0; w < 24 && !this.bot.onGround; w++) await sleep(50)
      const afterFeetY = Math.floor(this.bot.position.y - 1.5)
      if (afterFeetY >= curFeetY) break
    }
  }

  /**
   * Cari koordinat lantai aman di sekitar (x, y, z) tempat item drop jatuh.
   */
  _findDropFloorY (x, y, z) {
    const wt = this.bot.worldTracker
    if (!wt) return null
    for (let fy = Math.floor(y); fy >= Math.floor(y) - 5; fy--) {
      const floor = wt.getBlock(x, fy - 1, z)
      const feet = wt.getBlock(x, fy, z)
      const head = wt.getBlock(x, fy + 1, z)
      if (this._isHazardBlock(floor) || this._isHazardBlock(feet) || this._isHazardBlock(head)) return null
      if (floor.loaded && floor.isSolid && (!feet.loaded || !feet.isSolid) && (!head.loaded || !head.isSolid)) {
        return fy
      }
    }
    return null
  }

  /**
   * Jalan tepat ke lokasi bekas temp block / entitas item drop agar item dirt ter-collect sebelum kena ClearLag!
   */
  async _collectDroppedAt (x, y, z, runId) {
    if (this._buildRunId !== runId || !this.bot.position || !this.bot.worldTracker) return
    const curFeetY = Math.floor(this.bot.position.y - 1.5)

    // Prioritaskan posisi asli entity item drop jika sudah terlacak lewat add_item_entity
    let targetX = x + 0.5
    let targetZ = z + 0.5
    let sampleY = y
    if (this.bot.entities) {
      let bestItemDist = 2.6
      for (const ent of this.bot.entities.values()) {
        if (!ent || ent.kind !== 'item' || !ent.position) continue
        if (!itemsMatch(ent.name, this.tempBlockItem)) continue
        const d = Math.hypot(ent.position.x - (x + 0.5), ent.position.z - (z + 0.5))
        if (d < bestItemDist) {
          bestItemDist = d
          targetX = ent.position.x
          targetZ = ent.position.z
          sampleY = ent.position.y
        }
      }
    }

    const dropFloorY = this._findDropFloorY(Math.floor(targetX), sampleY, Math.floor(targetZ))
    if (dropFloorY === null) return

    // Jangan pernah jalan masuk ke calon lubang lava/water schematic atau sumur 3-4 dinding hanya demi pungut 1 dirt!
    const dropCellX = Math.floor(targetX)
    const dropCellZ = Math.floor(targetZ)
    const schemAtDrop = this._schemBlockMap ? this._schemBlockMap.get(posKey(dropCellX, dropFloorY, dropCellZ)) : null
    if (schemAtDrop && this._isFluidName(schemAtDrop.name)) return
    let walledSides = 0
    for (const [dx, dz] of [[1, 0], [-1, 0], [0, 1], [0, -1]]) {
      const b0 = this.bot.worldTracker.getBlock(dropCellX + dx, dropFloorY, dropCellZ + dz)
      const b1 = this.bot.worldTracker.getBlock(dropCellX + dx, dropFloorY + 1, dropCellZ + dz)
      if ((b0.loaded && b0.isSolid) && (b1.loaded && b1.isSolid)) walledSides++
    }
    if (walledSides >= 3) return

    // Jika masih tinggi di atas pilar dan drop jatuh ke bawah, catat dulu agar langsung diambil saat turun/selesai cleanup!
    if (Math.abs(dropFloorY - curFeetY) > 1) {
      this._pendingTempDrops.push({ x: Math.floor(targetX), y: dropFloorY, z: Math.floor(targetZ), at: Date.now() })
      return
    }
    const horiz = Math.hypot(this.bot.position.x - targetX, this.bot.position.z - targetZ)
    if (horiz > 5.5) {
      this._pendingTempDrops.push({ x: Math.floor(targetX), y: dropFloorY, z: Math.floor(targetZ), at: Date.now() })
      return
    }
    await sleep(220)
    if (horiz > 0.65) {
      await this.bot.walkToAsync(targetX, dropFloorY, targetZ, { tolerance: 0.45, timeoutMs: 2500 })
    }
    await sleep(260)
  }

  /**
   * Sapu & ambil semua item temporary block yang tercecer (dari add_item_entity maupun antrian pecahan pilar)
   * sebelum hilang oleh ClearLag server.
   */
  async _collectTempDrops (runId, opts = {}) {
    if (this._buildRunId !== runId || !this.bot.position || !this.bot.worldTracker) return 0
    const maxRange = opts.maxRange || 9
    const now = Date.now()
    const targets = []
    const seen = new Set()

    // 1. Kumpulkan semua item entity tempBlockItem (dirt) yang benar-benar ada di sekitar bot
    if (this.bot.entities) {
      for (const [rid, ent] of this.bot.entities) {
        if (!ent || ent.kind !== 'item' || !ent.position) continue
        if (!itemsMatch(ent.name, this.tempBlockItem)) continue
        const hd = Math.hypot(ent.position.x - this.bot.position.x, ent.position.z - this.bot.position.z)
        if (hd > maxRange) continue
        const bx = Math.floor(ent.position.x)
        const bz = Math.floor(ent.position.z)
        const fy = this._findDropFloorY(bx, ent.position.y, bz)
        if (fy === null) continue
        const k = `${bx},${fy},${bz}`
        if (!seen.has(k)) {
          seen.add(k)
          targets.push({ x: ent.position.x, y: fy, z: ent.position.z, dist: hd, rid })
        }
      }
    }

    // 2. Sertakan koordinat pecahan temp block terbaru (< 20 detik) yang belum disapu
    this._pendingTempDrops = (this._pendingTempDrops || []).filter(d => now - d.at < 20000)
    for (const d of this._pendingTempDrops) {
      const fy = this._findDropFloorY(d.x, d.y, d.z)
      if (fy === null) continue
      const hd = Math.hypot((d.x + 0.5) - this.bot.position.x, (d.z + 0.5) - this.bot.position.z)
      if (hd > maxRange) continue
      const k = `${d.x},${fy},${d.z}`
      if (!seen.has(k)) {
        seen.add(k)
        targets.push({ x: d.x + 0.5, y: fy, z: d.z + 0.5, dist: hd })
      }
    }

    if (targets.length === 0) {
      this._pendingTempDrops = []
      return 0
    }

    targets.sort((a, b) => (Math.abs(a.y - (this.bot.position.y - 1.5)) - Math.abs(b.y - (this.bot.position.y - 1.5))) || (a.dist - b.dist))
    let collected = 0
    for (const tgt of targets) {
      if (this._buildRunId !== runId) break
      // Kalau sudah dipungut (entity hilang) lewat saja
      if (tgt.rid != null && this.bot.entities && !this.bot.entities.has(tgt.rid)) continue

      const curFeetY = Math.floor(this.bot.position.y - 1.5)
      if (tgt.y < curFeetY - 2) {
        await this._descendToY(tgt.y, runId)
        if (this._buildRunId !== runId) break
      }
      const dNow = Math.hypot(this.bot.position.x - tgt.x, this.bot.position.z - tgt.z)
      if (dNow > 0.7 || Math.abs(Math.floor(this.bot.position.y - 1.5) - tgt.y) > 0) {
        const walked = await this.bot.walkToAsync(tgt.x, tgt.y, tgt.z, { tolerance: 0.5, timeoutMs: 3200 })
        if (walked) {
          collected++
          await sleep(180)
        }
      } else {
        collected++
        await sleep(180)
      }
    }
    this._pendingTempDrops = []
    return collected
  }

  /**
   * Pecahkan kembali temporary block (dirt scaffolding) yang sudah tidak dibutuhkan
   * lalu langsung WALK OVER untuk collect/ambil kembali item dirt ke inventory!
   */
  async _cleanupTempBlocks (runId, opts = {}) {
    if (this.tempBlocks.length === 0) return 0
    const wt = this.bot.worldTracker
    // Urutkan dari Y paling atas ke bawah agar bot turun/bongkar dengan aman
    this.tempBlocks.sort((a, b) => b.y - a.y)
    let broken = 0
    const remaining = []

    for (const tb of this.tempBlocks) {
      if (this._buildRunId !== runId) {
        remaining.push(tb)
        continue
      }
      if (opts.onlyCoords && !opts.onlyCoords.has(posKey(tb.x, tb.y, tb.z))) {
        remaining.push(tb)
        continue
      }
      const wb = wt ? wt.getBlock(tb.x, tb.y, tb.z) : null
      if (wb && wb.loaded && wb.isAir) continue
      const schemAtTb = this._schemBlockMap ? this._schemBlockMap.get(posKey(tb.x, tb.y, tb.z)) : null
      if (wb && wb.loaded) {
        // Hanya boleh menghancurkan dirt/tempBlock — jangan pernah menghancurkan block schematic asli atau block lain
        if (!this._isAutoBreakableObstruction(wb.name, schemAtTb ? schemAtTb.name : 'air')) {
          continue
        }
      } else if (schemAtTb) {
        continue
      }

      // Jika bukan forceAll dan bukan dirt yg menghalangi sel schematic:
      // jangan pecahkan dirt scaffolding jika tepat di atasnya masih ada block schematic YANG BELUM terpasang!
      if (!opts.forceAll && !schemAtTb) {
        const aboveSchem = this._schemBlockMap ? this._schemBlockMap.get(posKey(tb.x, tb.y + 1, tb.z)) : null
        if (aboveSchem && wt) {
          const aboveWorld = wt.getBlock(aboveSchem.x, aboveSchem.y, aboveSchem.z)
          if (!aboveWorld.loaded || !blocksMatch(aboveWorld.name, aboveSchem.name)) {
            remaining.push(tb)
            continue
          }
        }
      }

      // Jangan pecahkan block pijakan yang sedang diinjak bot atau pilar aktif dekat target kerja kecuali forceAll
      if (!opts.forceAll && this.bot.position) {
        const bx = Math.floor(this.bot.position.x)
        const bFeetY = Math.floor(this.bot.position.y - 1.5)
        const bz = Math.floor(this.bot.position.z)
        if (tb.x === bx && tb.z === bz && tb.y <= bFeetY - 1) {
          remaining.push(tb)
          continue
        }
        if (opts.avoidNearPos && !schemAtTb) {
          const hdTarget = Math.hypot(tb.x - opts.avoidNearPos.x, tb.z - opts.avoidNearPos.z)
          if (hdTarget <= 3.5) {
            remaining.push(tb)
            continue
          }
        }
      }

      const curFeetNow = this.bot.position ? Math.floor(this.bot.position.y - 1.5) : tb.y
      if (tb.y < curFeetNow - 2) {
        await this._descendToY(tb.y, runId)
        if (this._buildRunId !== runId) {
          remaining.push(tb)
          continue
        }
      }

      let dist = this.bot.position
        ? Math.hypot(this.bot.position.x - (tb.x + 0.5), this.bot.position.y - (tb.y + 0.5), this.bot.position.z - (tb.z + 0.5))
        : 0
      let hasRay = this._hasClearRayToPoint(this.bot.position, tb.x + 0.5, tb.y + 0.5, tb.z + 0.5, tb, 3.9)
      if (dist > 3.0 || !hasRay) {
        const stand = this._findBestStandPosition(tb, tb, { maxDist: 3.6 })
        if (stand) {
          await this.bot.walkToAsync(stand.x + 0.5, stand.y, stand.z + 0.5, { timeoutMs: 7000, tolerance: 0.45 })
        } else {
          await this._walkNearBlock(tb.x, tb.y, tb.z, 2.5)
        }
        if (this._buildRunId !== runId) {
          remaining.push(tb)
          continue
        }
        dist = this.bot.position
          ? Math.hypot(this.bot.position.x - (tb.x + 0.5), this.bot.position.y - (tb.y + 0.5), this.bot.position.z - (tb.z + 0.5))
          : 0
        hasRay = this._hasClearRayToPoint(this.bot.position, tb.x + 0.5, tb.y + 0.5, tb.z + 0.5, tb, 3.9)
      }
      if (dist > 3.9 || !hasRay) {
        remaining.push(tb)
        continue
      }

      const ok = await this.bot.breakBlockAt(tb.x, tb.y, tb.z, null, null, null)
      if (ok) {
        broken++
        // Jalan mendekat ke titik pecah agar item dirt ter-collect kembali ke tas bot (kecuali skipCollect saat keluar dari sumur!)
        if (!opts.skipCollect) {
          await this._collectDroppedAt(tb.x, tb.y, tb.z, runId)
        }
      } else {
        remaining.push(tb)
      }
      await sleep(120)
    }

    this.tempBlocks = remaining
    this._saveStorageCatalog()
    if (broken > 0) {
      this.bot.pushChat({ system: true, message: `Scaffolding: ${broken} temporary block (dirt) dihancurkan & dikumpulkan.` })
    }
    if (!opts.skipDropSweep && (broken > 0 || (this._pendingTempDrops && this._pendingTempDrops.length > 0))) {
      await this._collectTempDrops(runId, { maxRange: 9 })
    }
    return broken
  }

  _pickNextBlock () {
    const wt = this.bot.worldTracker
    const botPos = this.bot.position || { x: 0, y: 0, z: 0 }

    // 1. STRICT PER-LAYER: cari Y terendah yang masih punya block belum selesai (ABAIKAN _failedKeys dulu)
    //    agar bot WAJIB menuntaskan seluruh layer Y terlebih dahulu dan tidak loncat ke Y+1 lalu menutup layer bawah!
    let strictLayerY = Infinity
    for (const sb of this.transformed.blocks) {
      if (this._layerExhaustedYs && this._layerExhaustedYs.has(sb.y)) continue
      const k = posKey(sb.x, sb.y, sb.z)
      const wb = wt.getBlock(sb.x, sb.y, sb.z)
      const alreadyPlaced = wb.loaded && blocksMatch(wb.name, sb.name)

      if (alreadyPlaced) {
        if (wb.isWaterlogged) {
          this._waterloggedKeys.add(k)
          continue
        }
        if (isWaterloggedBlock(sb) && !this._waterloggedKeys.has(k) && !this._waterlogFailedKeys.has(k) && this._isWaterlogSafeToPlace(sb)) {
          if (sb.y < strictLayerY) strictLayerY = sb.y
        }
        continue
      }

      if (!sb.itemName) continue
      // Fluid yang basin-nya belum jadi tidak boleh mengunci layer Y+1; tapi semua solid/leaves/directional/fluid-siap WAJIB beres di layer ini!
      if (this._isFluidName(sb.name) && !this._isFluidSafeToPlace(sb)) continue
      if (sb.y < strictLayerY) strictLayerY = sb.y
    }

    if (strictLayerY === Infinity) return null

    // 2. Kumpulkan kandidat aktif HANYA pada strictLayerY
    const candidatesAtY = []
    let skippedOnStrictLayer = 0

    for (const sb of this.transformed.blocks) {
      if (sb.y !== strictLayerY) continue
      const k = posKey(sb.x, sb.y, sb.z)
      const wb = wt.getBlock(sb.x, sb.y, sb.z)
      const alreadyPlaced = wb.loaded && blocksMatch(wb.name, sb.name)

      if (alreadyPlaced) {
        if (wb.isWaterlogged) {
          this._waterloggedKeys.add(k)
          continue
        }
        if (isWaterloggedBlock(sb) && !this._waterloggedKeys.has(k) && !this._waterlogFailedKeys.has(k) && this._isWaterlogSafeToPlace(sb)) {
          candidatesAtY.push({ kind: 'waterlog', block: sb, phase: 3 })
        }
        continue
      }

      if (!sb.itemName) continue
      if (this._isFluidName(sb.name) && !this._isFluidSafeToPlace(sb)) continue
      if (this._failedKeys.has(k)) {
        skippedOnStrictLayer++
        continue
      }

      const phase = this._getBlockPhase(sb)
      candidatesAtY.push({ kind: 'place', block: sb, phase })
    }

    // Jika semua sisa block di strictLayerY sempat masuk _failedKeys -> minta retry pass di layer Y yang sama (JANGAN loncat ke Y+1!)
    if (candidatesAtY.length === 0) {
      if (skippedOnStrictLayer > 0) {
        return { kind: 'retry_layer', y: strictLayerY }
      }
      return null
    }

    // Di layer terendah: WAJIB selesaikan phase lebih rendah dulu:
    // Phase 0 (solid/dinding) -> Phase 1 (piston/observer/directional) -> Phase 2 (redstone) -> Phase 3 (waterlog leaves) -> Phase 4 (lava/water)!
    let best = null
    let bestScore = Infinity

    for (const cand of candidatesAtY) {
      const sb = cand.block
      const dist = Math.hypot(sb.x + 0.5 - botPos.x, sb.z + 0.5 - botPos.z)
      let support = null
      let supportPenalty = 0
      let rayPenalty = 0
      if (cand.kind === 'place') {
        const req = this._getPlacementRequirements(sb)
        support = this._findSupportNeighbor(sb, { requiredSupport: req.requiredSupport, eyePos: botPos })
        supportPenalty = support ? 0 : 500
        if (support) {
          const sRef = { x: sb.x + support.dx, y: sb.y + support.dy, z: sb.z + support.dz }
          const clearNow = this._isFaceVisibleFrom(botPos, sRef, support.face) &&
            this._hasClearRayToPoint(botPos, sRef.x + support.click.x, sRef.y + support.click.y, sRef.z + support.click.z, sRef, MAX_REACH - 0.1)
          rayPenalty = clearNow ? -30 : 40
        }
      }
      // Dalam jangkauan langsung (<= 4 blok): bangun dari BELAKANG KE DEPAN (terjauh dulu)
      // supaya block baru tidak menghalangi garis pandang block di belakangnya!
      const orderDist = dist <= 4.0 ? (4.2 - dist) : (10 + dist)
      const score = cand.phase * 10000 + supportPenalty + rayPenalty + orderDist
      if (score < bestScore) {
        bestScore = score
        best = { kind: cand.kind, block: sb, support, phase: cand.phase }
      }
    }
    return best
  }

  _findSupportNeighbor (block, opts = {}) {
    const wt = this.bot.worldTracker
    if (opts.requiredSupport) {
      const n = opts.requiredSupport
      const nb = wt.getBlock(block.x + n.dx, block.y + n.dy, block.z + n.dz)
      if (nb.loaded && !nb.isAir && !this._isFluidName(nb.name)) {
        return n
      }
      return null
    }

    let visibleFallback = null
    let fallback = null
    for (const n of SUPPORT_NEIGHBORS) {
      const rx = block.x + n.dx
      const ry = block.y + n.dy
      const rz = block.z + n.dz
      const nb = wt.getBlock(rx, ry, rz)
      if (nb.loaded && !nb.isAir && !this._isFluidName(nb.name)) {
        if (!opts.eyePos) return n
        const rBlock = { x: rx, y: ry, z: rz }
        if (this._isFaceVisibleFrom(opts.eyePos, rBlock, n.face)) {
          if (this._hasClearRayToPoint(opts.eyePos, rx + n.click.x, ry + n.click.y, rz + n.click.z, rBlock, MAX_REACH - 0.1)) {
            return n
          }
          if (!visibleFallback) visibleFallback = n
        }
        if (!fallback) fallback = n
      }
    }
    return visibleFallback || fallback
  }

  _findInventorySlotForItem (requiredItemName) {
    for (let i = 0; i < 9; i++) {
      const it = this.bot.inventory[i]
      if (!it || !it.network_id) continue
      const simple = this.bot._simplifySlot(it)
      if (simple && itemsMatch(simple.name, requiredItemName)) return i
    }
    for (let i = 9; i < 36; i++) {
      const it = this.bot.inventory[i]
      if (!it || !it.network_id) continue
      const simple = this.bot._simplifySlot(it)
      if (simple && itemsMatch(simple.name, requiredItemName)) return i
    }
    return -1
  }

  _pickHotbarTargetSlot () {
    for (let i = 0; i < 9; i++) {
      if (!this.bot.inventory[i] || !this.bot.inventory[i].network_id) return i
    }
    for (let i = 8; i >= 0; i--) {
      const it = this.bot.inventory[i]
      if (!this.bot._isProtectedItem(it)) return i
    }
    return 0
  }

  _getUpcomingNeededItemNames (limit = 10) {
    const names = []
    const seen = new Set()
    const remaining = this._getRemainingUnbuiltBlocks()
    remaining.sort((a, b) => a.y - b.y)
    for (const b of remaining) {
      if (isWaterloggedBlock(b) && !seen.has('water_bucket')) {
        seen.add('water_bucket')
        names.push('water_bucket')
      }
      if (!b.itemName || seen.has(b.itemName)) continue
      seen.add(b.itemName)
      names.push(b.itemName)
      if (names.length >= limit) break
    }
    return names
  }

  _isBotOverlappingBlock (block) {
    const p = this.bot.position
    if (!p) return false
    const feetY = Math.floor(p.y - 1.5)
    const overlapX = (p.x + 0.42) > block.x && (p.x - 0.42) < (block.x + 1)
    const overlapZ = (p.z + 0.42) > block.z && (p.z - 0.42) < (block.z + 1)
    const overlapY = block.y === feetY || block.y === feetY + 1
    return overlapX && overlapZ && overlapY
  }

  _findBestStandPosition (block, opts = {}) {
    const wt = this.bot.worldTracker
    const p = this.bot.position || { x: block.x, y: block.y + 1.62, z: block.z }
    const botFeetY = Math.floor(p.y - 1.5)
    const minY = opts.minFeetY != null ? opts.minFeetY : (botFeetY - 2)
    const maxY = opts.maxFeetY != null ? opts.maxFeetY : (botFeetY + 2)
    const placingFluid = this._isFluidName(block.name)
    let best = null
    let bestCost = Infinity

    for (let dx = -3; dx <= 3; dx++) {
      for (let dz = -3; dz <= 3; dz++) {
        const horiz = Math.hypot(dx, dz)
        // Jika posisi berdiri berada 1+ blok DI ATAS block target (ty >= block.y + 1), jarak horizontal >= 0.9
        // (berdiri tepat di block sebelah pada layer yg sama) 100% aman tanpa tabrakan hitbox!
        if (horiz < 0.9 || horiz > 3.5) continue

        const tx = block.x + dx
        const tz = block.z + dz
        if (tx === block.x && tz === block.z) continue

        for (let ty = minY; ty <= maxY; ty++) {
          if (ty <= block.y && horiz < MIN_STAND_DIST) continue
          if (opts.excludePos && tx === opts.excludePos.x && ty === opts.excludePos.y && tz === opts.excludePos.z) continue
          const eyePos = { x: tx + 0.5, y: ty + 1.62, z: tz + 0.5 }
          const dist3d = Math.hypot(eyePos.x - (block.x + 0.5), eyePos.y - (block.y + 0.5), eyePos.z - (block.z + 0.5))
          if (dist3d > MAX_REACH - 0.55) continue

          if (opts.refPos && opts.face != null) {
            if (!this._isFaceVisibleFrom(eyePos, opts.refPos, opts.face)) continue
            const cPos = opts.click || { x: 0.5, y: 0.5, z: 0.5 }
            if (!this._hasClearRayToPoint(eyePos, opts.refPos.x + cPos.x, opts.refPos.y + cPos.y, opts.refPos.z + cPos.z, opts.refPos, MAX_REACH - 0.1)) {
              continue
            }
          }

          const floor = wt.getBlock(tx, ty - 1, tz)
          const feet = wt.getBlock(tx, ty, tz)
          const head = wt.getBlock(tx, ty + 1, tz)

          if (this._isHazardBlock(floor) || this._isHazardBlock(feet) || this._isHazardBlock(head)) continue
          const walkable = !feet.loaded || (floor.isSolid && feet.isAir && head.isAir)
          if (!walkable) continue

          // Hindari berdiri di dalam sel calon lava/water schematic agar tidak mengurung diri di dalam sumur 1x1!
          const schemAtFeet = this._schemBlockMap ? this._schemBlockMap.get(posKey(tx, ty, tz)) : null
          const schemAtHead = this._schemBlockMap ? this._schemBlockMap.get(posKey(tx, ty + 1, tz)) : null
          if ((schemAtFeet && this._isFluidName(schemAtFeet.name)) || (schemAtHead && this._isFluidName(schemAtHead.name))) {
            continue
          }

          let moveCost = Math.hypot(tx + 0.5 - p.x, (ty - botFeetY) * 1.5, tz + 0.5 - p.z)
          const prefY = opts.preferFeetY != null ? opts.preferFeetY : (opts.req?.verticalRelation === 'below' ? block.y - 2 : block.y + 1)
          if (ty === prefY) {
            moveCost -= 4.5 // Prioritaskan berdiri tepat 1 block DI ATAS block yang mau dipasang!
          } else if (ty < prefY) {
            moveCost += (prefY - ty) * 2.5
          }
          if (horiz >= 2.8) moveCost += 3.5
          if (opts.req && opts.req.preferredSide) {
            moveCost += Math.hypot(dx - opts.req.preferredSide.dx, dz - opts.req.preferredSide.dz) * 2.5
          }
          if (moveCost < bestCost) {
            bestCost = moveCost
            best = { x: tx, y: ty, z: tz }
          }
        }
      }
    }

    if (!best && opts.minFeetY == null) {
      const vx = p.x - (block.x + 0.5)
      const vz = p.z - (block.z + 0.5)
      const mag = Math.hypot(vx, vz) || 1
      const fx = Math.floor(block.x + (vx / mag) * 2.2)
      const fz = Math.floor(block.z + (vz / mag) * 2.2)
      const fFloor = wt.getBlock(fx, botFeetY - 1, fz)
      const fFeet = wt.getBlock(fx, botFeetY, fz)
      const fHead = wt.getBlock(fx, botFeetY + 1, fz)
      const safeFallback = !this._isHazardBlock(fFloor) && !this._isHazardBlock(fFeet) && !this._isHazardBlock(fHead) &&
        (!fFeet.loaded || (fFeet.isAir && fHead.isAir)) && (!fFloor.loaded || fFloor.isSolid)
      if (safeFallback) return { x: fx, y: botFeetY, z: fz }
    }
    return best
  }

  async _walkNearBlock (x, y, z, maxDist = 2.6, opts = {}) {
    const p = this.bot.position
    const wt = this.bot.worldTracker
    const curFeetY = p ? Math.floor(p.y - 1.5) : y
    const onTopOfTarget = p && Math.floor(p.x) === x && Math.floor(p.z) === z && curFeetY >= y
    const curDist = p ? Math.hypot(p.x - (x + 0.5), curFeetY - y, p.z - (z + 0.5)) : 999
    const rayOkNow = !opts.requireClearRay || !p || this._hasClearRayToContainer(p, x, y, z)
    if (curDist <= maxDist && curDist >= 1.15 && !onTopOfTarget && rayOkNow && !(opts.attempt > 0)) {
      return true
    }

    // Cari titik berdiri di lorong terbuka tepat di depan/samping container (bukan terjepit antar shulker & bukan di atas tutupnya!)
    const offsets = [
      [2, 0], [-2, 0], [0, 2], [0, -2],
      [1, 0], [-1, 0], [0, 1], [0, -1],
      [2, 1], [2, -1], [-2, 1], [-2, -1],
      [1, 2], [-1, 2], [1, -2], [-1, -2]
    ]
    const candidates = []
    for (const [ox, oz] of offsets) {
      const tx = x + ox
      const tz = z + oz
      const ty = y
      const floor = wt ? wt.getBlock(tx, ty - 1, tz) : null
      const feet = wt ? wt.getBlock(tx, ty, tz) : null
      const head = wt ? wt.getBlock(tx, ty + 1, tz) : null
      const clearHere = (!floor || !floor.loaded || floor.isSolid) &&
        (!feet || !feet.loaded || !feet.isSolid) &&
        (!head || !head.loaded || !head.isSolid)
      if (!clearHere) continue
      if (this._isHazardBlock(floor) || this._isHazardBlock(feet) || this._isHazardBlock(head)) continue
      if (opts.requireClearRay && !this._hasClearRayToContainer({ x: tx + 0.5, y: ty + 1.62, z: tz + 0.5 }, x, y, z)) continue

      // Cek agar tidak ada block penghalang tepat di antara (tx,ty,tz) dan (x,y,z) (penting untuk deretan shulker!)
      const midX = Math.round((tx + x) / 2)
      const midZ = Math.round((tz + z) / 2)
      if ((midX !== tx || midZ !== tz) && (midX !== x || midZ !== z)) {
        const midBlk = wt ? wt.getBlock(midX, ty, midZ) : null
        if (midBlk && midBlk.loaded && midBlk.isSolid) continue
      }

      // Hitung seberapa lega area sekitar titik berdiri (hindari celah sempit antar 2 shulker!)
      let openNeighbors = 0
      for (const [nx, nz] of [[1, 0], [-1, 0], [0, 1], [0, -1]]) {
        const nb = wt ? wt.getBlock(tx + nx, ty, tz + nz) : null
        if (!nb || !nb.loaded || !nb.isSolid) openNeighbors++
      }
      const d = p ? Math.hypot(tx + 0.5 - p.x, tz + 0.5 - p.z) : 0
      const perpendicularBonus = (ox === 0 || oz === 0) ? -1.8 : 0
      const idealPenalty = Math.abs(Math.hypot(ox, oz) - 2.0) * 1.5
      const score = d + idealPenalty + perpendicularBonus - openNeighbors * 0.8
      candidates.push({ x: tx + 0.5, y: ty, z: tz + 0.5, score })
    }

    candidates.sort((a, b) => a.score - b.score)
    const idx = Math.min(opts.attempt || 0, Math.max(0, candidates.length - 1))
    const target = candidates[idx] || { x: x + 2.0, y, z: z + 0.5 }

    await this.bot.walkToAsync(target.x, target.y, target.z, {
      tolerance: 0.45,
      timeoutMs: 12000
    })
    const after = this.bot.position
    if (!after) return true
    const afterFeetY = Math.floor(after.y - 1.5)
    const stillOnTop = Math.floor(after.x) === x && Math.floor(after.z) === z && afterFeetY >= y
    if (opts.avoidOnTop && stillOnTop) return false
    return Math.hypot(after.x - (x + 0.5), afterFeetY - y, after.z - (z + 0.5)) <= maxDist + 1.5
  }

  _checkMilestone () {
    if (!this.stats.totalBlocks) return
    const pct = Math.floor((this.stats.builtBlocks / this.stats.totalBlocks) * 100)
    for (const m of [25, 50, 75]) {
      if (pct >= m && this._lastMilestone < m) {
        this._lastMilestone = m
        this.botEvents.emit('schematic_progress', {
          bot: this.bot,
          builder: this,
          percent: m,
          stats: { ...this.stats }
        })
      }
    }
  }

  getSummary () {
    const b = this.transformed ? this.transformed.bounds : null
    return {
      state: this.state,
      fileName: this.fileName,
      origin: this.origin ? { ...this.origin } : null,
      cornerAnchor: this.cornerAnchor,
      rotation: this.rotation,
      rotationLabel: rotationLabel(this.rotation),
      checkInteriorAir: this.checkInteriorAir,
      dimensions: this.transformed
        ? { width: this.transformed.width, height: this.transformed.height, length: this.transformed.length }
        : null,
      bounds: b ? { ...b } : null,
      corners: b
        ? {
            nw: { x: b.minX, y: b.minY, z: b.minZ },
            ne: { x: b.maxX, y: b.minY, z: b.minZ },
            sw: { x: b.minX, y: b.minY, z: b.maxZ },
            se: { x: b.maxX, y: b.minY, z: b.maxZ }
          }
        : null,
      stats: { ...this.stats },
      supplyChests: this.supplyChests.map(c => ({
        x: c.x,
        y: c.y,
        z: c.z,
        kind: c.kind || 'chest',
        scanned: c.scanned,
        totalSlots: c.totalSlots || 54,
        freeSlots: c.freeSlots,
        itemTypes: c.contents.size
      })),
      tempBlockItem: this.tempBlockItem,
      tempBlockCount: this.tempBlockCount,
      activeTempBlocks: this.tempBlocks.length,
      lastScan: this.lastScan
        ? {
            obstructed: this.lastScan.obstructed,
            obstructionCount: this.lastScan.obstructionCount,
            alreadyBuilt: this.lastScan.alreadyBuilt,
            needBuild: this.lastScan.needBuild,
            unloadedCount: this.lastScan.unloadedCount,
            byBlock: this.lastScan.byBlock.slice(0, 6)
          }
        : null,
      lastMaterials: this.lastMaterials
        ? {
            ready: this.lastMaterials.ready,
            totalSlotsNeeded: this.lastMaterials.totalSlotsNeeded,
            needsChest: this.lastMaterials.needsChest,
            missingCount: this.lastMaterials.missing.length
          }
        : null
    }
  }
}

module.exports = { SchematicBuilder, INVENTORY_SAFE_SLOTS }
