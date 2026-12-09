'use strict'

const { EventEmitter } = require('events')

const EYE_HEIGHT = 1.62

function sleep (ms) {
  return new Promise(r => setTimeout(r, ms))
}

function dist3 (a, b) {
  return Math.hypot(a.x - b.x, a.y - b.y, a.z - b.z)
}

function getPickaxeDurability (item) {
  if (!item) return { current: 0, max: 2031, damage: 2031, percent: 0 }
  let max = 2031
  const nm = String(item.name || '').toLowerCase()
  if (nm.includes('netherite')) max = 2031
  else if (nm.includes('diamond')) max = 1561
  else if (nm.includes('iron')) max = 250
  else if (nm.includes('gold')) max = 32
  else if (nm.includes('stone')) max = 131
  else if (nm.includes('wood')) max = 59

  let damage = 0
  if (typeof item.metadata === 'number' && item.metadata > 0) {
    damage = item.metadata
  }
  const nbtVal = item.extra?.nbt?.nbt?.value || item.extra?.nbt?.value || item.extra?.nbt
  if (nbtVal?.Damage?.value != null) {
    damage = Number(nbtVal.Damage.value)
  } else if (nbtVal?.Damage != null) {
    damage = Number(nbtVal.Damage)
  } else if (nbtVal?.tag?.value?.Damage?.value != null) {
    damage = Number(nbtVal.tag.value.Damage.value)
  }

  const current = Math.max(0, max - damage)
  return {
    current,
    max,
    damage,
    percent: Math.max(0, Math.min(100, Math.round((current / max) * 100)))
  }
}

function isDangerBlock (name) {
  if (!name) return false
  const clean = String(name).toLowerCase().replace(/^minecraft:/, '')
  return /^(flowing_)?lava$|fire|soul_fire|magma/.test(clean)
}

function isFallingBlock (name) {
  if (!name) return false
  const clean = String(name).toLowerCase().replace(/^minecraft:/, '')
  return /^(sand|red_sand|gravel|suspicious_sand|suspicious_gravel|anvil)$/.test(clean) || clean.endsWith('_concrete_powder')
}

function isFillerBlock (name) {
  if (!name) return false
  const clean = String(name).toLowerCase().replace(/^minecraft:/, '')
  return /^(cobblestone|cobbled_deepslate|stone|deepslate|netherrack|dirt|andesite|diorite|granite|tuff|basalt|blackstone|oak_planks)$/.test(clean)
}

/**
 * Konversi arah ('north'|'south'|'east'|'west'|'facing') + yaw menjadi vektor maju (fx, fz).
 */
function resolveTunnelAxis (dir = 'facing', yaw = 0) {
  const d = String(dir || 'facing').trim().toLowerCase()
  if (d === 'north' || d === '-z') return { dir: 'north', fx: 0, fz: -1 }
  if (d === 'south' || d === '+z') return { dir: 'south', fx: 0, fz: 1 }
  if (d === 'east' || d === '+x') return { dir: 'east', fx: 1, fz: 0 }
  if (d === 'west' || d === '-x') return { dir: 'west', fx: -1, fz: 0 }

  // Bedrock yaw: 0 = +Z (south), 180 = -Z (north), -90/270 = +X (east), 90 = -X (west)
  const rad = (Number(yaw) || 0) * Math.PI / 180
  const vx = -Math.sin(rad)
  const vz = Math.cos(rad)
  if (Math.abs(vx) >= Math.abs(vz)) {
    return vx >= 0 ? { dir: 'east', fx: 1, fz: 0 } : { dir: 'west', fx: -1, fz: 0 }
  }
  return vz >= 0 ? { dir: 'south', fx: 0, fz: 1 } : { dir: 'north', fx: 0, fz: -1 }
}

/**
 * Bangun daftar slice terurut untuk mode Cave/Tunnel 3x2 (atas ke bawah, tengah lalu kiri/kanan).
 */
function planTunnelSlices ({ startX, startY, startZ, fx, fz, length = 16, width = 3, height = 2 }) {
  const len = Math.max(1, Math.min(2000, Math.round(Number(length) || 16)))
  const w = Math.max(1, Math.min(7, Math.round(Number(width) || 3)))
  const h = Math.max(1, Math.min(5, Math.round(Number(height) || 2)))

  // Vektor tegak lurus kanan terhadap arah maju (fx, fz)
  const rx = -fz
  const rz = fx

  // Offset lateral diurutkan dari tengah (0, +1, -1, ...) agar lubang jalan terbuka lebih dulu
  const rawLat = []
  const halfLeft = -Math.floor((w - 1) / 2)
  const halfRight = halfLeft + w - 1
  for (let o = halfLeft; o <= halfRight; o++) rawLat.push(o)
  rawLat.sort((a, b) => Math.abs(a) - Math.abs(b) || a - b)

  const slices = []
  for (let step = 1; step <= len; step++) {
    const cx = startX + fx * step
    const cz = startZ + fz * step
    const blocks = []
    // Atas-ke-bawah agar pasir/gravel tidak menimpa bot sebelum diproses
    for (let dy = h - 1; dy >= 0; dy--) {
      for (const lat of rawLat) {
        blocks.push({
          x: cx + rx * lat,
          y: startY + dy,
          z: cz + rz * lat,
          dy,
          lat
        })
      }
    }
    slices.push({
      step,
      center: { x: cx, y: startY, z: cz },
      standPos: { x: cx, y: startY, z: cz },
      blocks
    })
  }
  return slices
}

class QuarryMiner extends EventEmitter {
  constructor (bot, botEvents) {
    super()
    this.bot = bot
    this.botEvents = botEvents

    this.state = 'idle' // idle | mining | paused | completed | error
    this.mode = 'tunnel' // 'tunnel' | 'area'
    this.pauseReason = null
    this.area = null // { minX, maxX, minY, maxY, minZ, maxZ }
    this.tunnel = null // { dir, fx, fz, length, width, height, step, bridgeHoles, stopOnLava, startX, startY, startZ }
    this.currentSliceY = null
    this.stats = {
      totalBlocks: 0,
      brokenCount: 0,
      percent: 0,
      startedAt: null,
      lastDurability: null
    }

    this._loopRunning = false
    this._abortRequested = false
  }

  get _mining () {
    return this.state === 'mining'
  }

  getSummary () {
    const pick = this._findPickaxe()
    const dur = pick ? getPickaxeDurability(pick.item) : null
    return {
      state: this.state,
      mode: this.mode,
      pauseReason: this.pauseReason,
      area: this.area,
      tunnel: this.tunnel ? { ...this.tunnel } : null,
      currentSliceY: this.currentSliceY,
      stats: {
        ...this.stats,
        durability: dur
      },
      freeSlots: this._freeSlots()
    }
  }

  setArea (x1, y1, z1, x2, y2, z2) {
    const minX = Math.floor(Math.min(x1, x2))
    const maxX = Math.floor(Math.max(x1, x2))
    const minY = Math.floor(Math.min(y1, y2))
    const maxY = Math.floor(Math.max(y1, y2))
    const minZ = Math.floor(Math.min(z1, z2))
    const maxZ = Math.floor(Math.max(z1, z2))
    this.area = { minX, maxX, minY, maxY, minZ, maxZ }
    this.stats.totalBlocks = (maxX - minX + 1) * (maxY - minY + 1) * (maxZ - minZ + 1)
    this.stats.brokenCount = 0
    this.stats.percent = 0
  }

  /**
   * Mulai menggali terowongan/cave otomatis 3 lebar x 2 tinggi (atau ukuran kustom).
   */
  async startTunnel (opts = {}) {
    if (this._loopRunning) {
      this._abortRequested = true
      await sleep(250)
    }
    const pos = this.bot.position || { x: 0, y: 64, z: 0 }
    const startY = opts.startY != null ? Math.floor(Number(opts.startY)) : (this._feetY() ?? Math.floor(pos.y - EYE_HEIGHT))
    const startX = opts.startX != null ? Math.floor(Number(opts.startX)) : Math.floor(pos.x)
    const startZ = opts.startZ != null ? Math.floor(Number(opts.startZ)) : Math.floor(pos.z)
    const axis = resolveTunnelAxis(opts.dir || 'facing', this.bot.yaw || 0)

    const length = Math.max(1, Math.min(2000, Math.round(Number(opts.length) || 32)))
    const width = Math.max(1, Math.min(7, Math.round(Number(opts.width) || 3)))
    const height = Math.max(1, Math.min(5, Math.round(Number(opts.height) || 2)))

    this.mode = 'tunnel'
    this.tunnel = {
      dir: axis.dir,
      fx: axis.fx,
      fz: axis.fz,
      length,
      width,
      height,
      step: 0,
      bridgeHoles: opts.bridgeHoles !== undefined ? !!opts.bridgeHoles : true,
      stopOnLava: opts.stopOnLava !== undefined ? !!opts.stopOnLava : true,
      startX,
      startY,
      startZ
    }

    const slices = planTunnelSlices(this.tunnel)
    let minX = Infinity, maxX = -Infinity, minY = Infinity, maxY = -Infinity, minZ = Infinity, maxZ = -Infinity
    let total = 0
    for (const s of slices) {
      for (const b of s.blocks) {
        total++
        if (b.x < minX) minX = b.x
        if (b.x > maxX) maxX = b.x
        if (b.y < minY) minY = b.y
        if (b.y > maxY) maxY = b.y
        if (b.z < minZ) minZ = b.z
        if (b.z > maxZ) maxZ = b.z
      }
    }
    this.area = { minX, maxX, minY, maxY, minZ, maxZ }
    this.currentSliceY = startY
    this.stats = {
      totalBlocks: total,
      brokenCount: 0,
      percent: 0,
      startedAt: Date.now(),
      lastDurability: null
    }
    this._launchLoop()
  }

  /**
   * Mulai Quarry 3D (x1..x2, y1..y2, z1..z2). Jika bentuknya koridor 3x2 & mode tidak dipaksa 'area',
   * otomatis berjalan sebagai cave tunnel terurut dari sisi terdekat ke bot.
   */
  async start (x1, y1, z1, x2, y2, z2, opts = {}) {
    if (this._loopRunning) {
      this._abortRequested = true
      await sleep(250)
    }

    if (opts.mode === 'tunnel' && opts.dir && x1 == null) {
      return this.startTunnel(opts)
    }

    if (x1 != null) {
      this.setArea(x1, y1, z1, x2, y2, z2)
    }
    if (!this.area) {
      throw new Error('Koordinat area belum ditentukan')
    }

    const sx = this.area.maxX - this.area.minX + 1
    const sy = this.area.maxY - this.area.minY + 1
    const sz = this.area.maxZ - this.area.minZ + 1

    const autoTunnel = opts.mode === 'tunnel' || (
      opts.mode !== 'area' &&
      sy >= 2 && sy <= 3 &&
      ((sx <= 3 && sz > 3) || (sz <= 3 && sx > 3))
    )

    if (autoTunnel) {
      const pos = this.bot.position || { x: this.area.minX, y: this.area.minY + EYE_HEIGHT, z: this.area.minZ }
      const alongZ = sz >= sx
      let dir, startX, startZ, length
      if (alongZ) {
        const dMin = Math.abs(pos.z - this.area.minZ)
        const dMax = Math.abs(pos.z - this.area.maxZ)
        dir = dMin <= dMax ? 'south' : 'north'
        startX = Math.floor((this.area.minX + this.area.maxX) / 2)
        startZ = dMin <= dMax ? (this.area.minZ - 1) : (this.area.maxZ + 1)
        length = sz
      } else {
        const dMin = Math.abs(pos.x - this.area.minX)
        const dMax = Math.abs(pos.x - this.area.maxX)
        dir = dMin <= dMax ? 'east' : 'west'
        startZ = Math.floor((this.area.minZ + this.area.maxZ) / 2)
        startX = dMin <= dMax ? (this.area.minX - 1) : (this.area.maxX + 1)
        length = sx
      }
      return this.startTunnel({
        dir,
        length,
        width: Math.min(3, alongZ ? sx : sz),
        height: sy,
        bridgeHoles: opts.bridgeHoles !== undefined ? !!opts.bridgeHoles : true,
        stopOnLava: opts.stopOnLava !== undefined ? !!opts.stopOnLava : true,
        startX,
        startY: this.area.minY,
        startZ
      })
    }

    this.mode = 'area'
    this.tunnel = null
    this.stats.startedAt = Date.now()
    this._launchLoop()
  }

  _launchLoop () {
    this._abortRequested = false
    this.state = 'mining'
    this.pauseReason = null
    const runner = this.mode === 'tunnel' ? this._runTunnelLoop() : this._runAreaLoop()
    runner.catch(err => {
      console.error('[QuarryMiner] Error in loop:', err)
      this.state = 'error'
      this.emit('error', err)
      if (this.botEvents) this.botEvents.emit('quarry_error', { bot: this.bot, error: err })
    })
  }

  pause (reason = 'user') {
    this.state = 'paused'
    this.pauseReason = reason
    this.emit('paused', { reason, stats: this.stats })
    if (this.botEvents) this.botEvents.emit('quarry_paused', { bot: this.bot, reason, stats: this.stats })
  }

  resume () {
    if (this.state === 'paused') {
      this.state = 'mining'
      this.pauseReason = null
      this.emit('resumed')
      if (this.botEvents) this.botEvents.emit('quarry_resumed', { bot: this.bot })
    }
  }

  stop () {
    this._abortRequested = true
    this.state = 'idle'
    this.pauseReason = null
    if (this.bot?.cancelWalk) this.bot.cancelWalk(true)
    this.emit('stopped')
    if (this.botEvents) this.botEvents.emit('quarry_stopped', { bot: this.bot })
  }

  onInventoryUpdated () {
    if (this.state === 'paused' && this.pauseReason === 'low_durability') {
      const pick = this._findPickaxe()
      if (pick) {
        const dur = getPickaxeDurability(pick.item)
        if (dur.current > 300) {
          console.log(`[QuarryMiner] Durability pulih ke ${dur.current}/${dur.max}. Auto-resume!`)
          this.emit('durability_recovered', dur)
          if (this.botEvents) this.botEvents.emit('quarry_durability_recovered', { bot: this.bot, dur })
          this.resume()
        }
      }
    }
  }

  _feetY () {
    const y = this.bot.position?.y
    if (y == null) return null
    return Math.floor(y - EYE_HEIGHT)
  }

  _aimAtBlock (bx, by, bz) {
    const pos = this.bot.position
    if (!pos) return
    const dx = (bx + 0.5) - pos.x
    const dy = (by + 0.5) - pos.y
    const dz = (bz + 0.5) - pos.z
    const horiz = Math.hypot(dx, dz) || 1e-6
    this.bot.yaw = (-Math.atan2(dx, dz) * 180) / Math.PI
    this.bot.pitch = Math.max(-89, Math.min(89, (-Math.atan2(dy, horiz) * 180) / Math.PI))
  }

  _inArea (x, y, z) {
    const a = this.area
    return a && x >= a.minX && x <= a.maxX && y >= a.minY && y <= a.maxY && z >= a.minZ && z <= a.maxZ
  }

  _block (x, y, z) {
    const wt = this.bot.worldTracker
    return wt ? wt.getBlock(x, y, z) : null
  }

  _findPickaxe () {
    const minDur = Math.max(0, Number(this.bot.safety?.minDurabilityStop) || 15)
    let fallback = null
    for (let i = 0; i < 36; i++) {
      const it = this.bot.inventory?.[i]
      if (!it) continue
      const name = String(this.bot._simplifySlot(it)?.name || '').toLowerCase()
      if (name.includes('pickaxe') || name.includes('drill')) {
        const dur = getPickaxeDurability(it)
        if (dur.current > minDur) return { slot: i, item: it, name }
        if (!fallback) fallback = { slot: i, item: it, name }
      }
    }
    return fallback
  }

  _freeSlots () {
    if (!Array.isArray(this.bot.inventory)) return 36
    let free = 0
    for (let i = 0; i < 36; i++) {
      const it = this.bot.inventory[i]
      if (!it || it.network_id === 0 || (it.count || 0) <= 0) free++
    }
    return free
  }

  async _ensureToolAndSpace () {
    if (this._freeSlots() <= 1) {
      if (this.bot.autoSell && !this.bot._selling && typeof this.bot.sellInventory === 'function') {
        await this.bot.sellInventory().catch(() => {})
      }
      if (this._freeSlots() <= 1) {
        this.pause('inventory_full')
        this.emit('inventory_full')
        if (this.botEvents) this.botEvents.emit('quarry_inventory_full', { bot: this.bot })
        return { ok: false }
      }
    }

    const pick = this._findPickaxe()
    if (!pick) {
      this.pause('no_pickaxe')
      this.emit('no_pickaxe')
      if (this.botEvents) this.botEvents.emit('quarry_no_pickaxe', { bot: this.bot })
      return { ok: false }
    }

    const dur = getPickaxeDurability(pick.item)
    this.stats.lastDurability = dur
    const minThreshold = Math.max(15, Number(this.bot.safety?.minDurabilityStop) || 50)
    if (dur.current <= minThreshold) {
      this.pause('low_durability')
      this.emit('low_durability', dur)
      if (this.botEvents) this.botEvents.emit('quarry_low_durability', { bot: this.bot, dur })
      return { ok: false }
    }

    if (pick.slot !== this.bot.selectedHotbarSlot) {
      if (pick.slot < 9) {
        await this.bot.selectHotbarSlot(pick.slot, true)
      } else {
        await this.bot.swapSlots(pick.slot, this.bot.selectedHotbarSlot)
      }
      await sleep(80)
    }
    return { ok: true, dur }
  }

  checkLavaDanger (pos) {
    const offsets = [
      [0, 0, 0], [1, 0, 0], [-1, 0, 0],
      [0, 1, 0], [0, -1, 0], [0, 0, 1], [0, 0, -1]
    ]
    for (const [dx, dy, dz] of offsets) {
      const b = this._block(pos.x + dx, pos.y + dy, pos.z + dz)
      if (b && b.loaded && isDangerBlock(b.name)) {
        return { x: pos.x + dx, y: pos.y + dy, z: pos.z + dz, name: b.name }
      }
    }
    return null
  }

  checkLanding (pos, minY) {
    const feet = this._feetY()
    if (feet == null) return { ok: true }
    if (pos.y > minY) return { ok: true }
    const below = this._block(pos.x, minY - 1, pos.z)
    if (!below || !below.loaded) return { ok: false, reason: 'unchunked_below' }
    if (isDangerBlock(below.name)) return { ok: false, reason: 'lava_below' }
    if (!below.isSolid) return { ok: false, reason: 'void_below' }
    return { ok: true }
  }

  _countSolid () {
    const a = this.area
    if (!a) return 0
    let c = 0
    for (let y = a.minY; y <= a.maxY; y++) {
      for (let x = a.minX; x <= a.maxX; x++) {
        for (let z = a.minZ; z <= a.maxZ; z++) {
          const b = this._block(x, y, z)
          if (b && b.loaded && !b.isAir && b.isSolid) c++
        }
      }
    }
    return c
  }

  _nearestSolid () {
    const a = this.area
    const pos = this.bot.position
    if (!a || !pos) return null
    let best = null
    let bestD = Infinity
    for (let y = a.maxY; y >= a.minY; y--) {
      for (let x = a.minX; x <= a.maxX; x++) {
        for (let z = a.minZ; z <= a.maxZ; z++) {
          const b = this._block(x, y, z)
          if (!b || !b.loaded || b.isAir || !b.isSolid) continue
          const d = Math.hypot(x + 0.5 - pos.x, y + 0.5 - pos.y, z + 0.5 - pos.z)
          if (d < bestD) {
            bestD = d
            best = { x, y, z }
          }
        }
      }
    }
    return best
  }

  async _bridgeFloorHole (fx, floorY, fz, stepCenter) {
    const below = this._block(stepCenter.x, floorY - 1, stepCenter.z)
    if (!below || !below.loaded) return false
    if (below.isSolid) return true
    if (isDangerBlock(below.name)) return false

    if (!this.tunnel?.bridgeHoles) return false

    // Cari filler block di inventory
    let fillerSlot = -1
    for (let i = 0; i < 36; i++) {
      const simple = this.bot._simplifySlot(this.bot.inventory?.[i])
      if (simple && isFillerBlock(simple.name)) {
        fillerSlot = i
        break
      }
    }
    if (fillerSlot < 0) return false

    if (fillerSlot < 9 && fillerSlot !== this.bot.selectedHotbarSlot) {
      await this.bot.selectHotbarSlot(fillerSlot, true)
    } else if (fillerSlot >= 9) {
      const targetSlot = (this.bot.selectedHotbarSlot + 1) % 9
      await this.bot.swapSlots(fillerSlot, targetSlot)
      await this.bot.selectHotbarSlot(targetSlot, true)
    }

    // Referensi block tepat di belakang langkah baru: (cx - fx, floorY - 1, cz - fz) dengan face ke arah depan
    const refX = stepCenter.x - fx
    const refY = floorY - 1
    const refZ = stepCenter.z - fz
    let face = 3
    if (fx === 1) face = 5
    else if (fx === -1) face = 4
    else if (fz === 1) face = 3
    else if (fz === -1) face = 2

    const refBlk = this._block(refX, refY, refZ)
    if (!refBlk || !refBlk.loaded || !refBlk.isSolid) return false

    this._aimAtBlock(refX, refY, refZ)
    await sleep(60)
    await this.bot.placeBlockAt({ x: refX, y: refY, z: refZ }, face, { x: 0.5, y: 0.5, z: 0.5 }, this.bot.selectedHotbarSlot, 1200)
    await sleep(160)
    const verify = this._block(stepCenter.x, floorY - 1, stepCenter.z)
    return !!(verify && verify.loaded && verify.isSolid)
  }

  async _breakBlockSafe (bx, by, bz) {
    for (let attempt = 0; attempt < 4; attempt++) {
      if (this._abortRequested || this.state !== 'mining') return false
      const b = this._block(bx, by, bz)
      if (b && b.loaded && (b.isAir || !b.isSolid)) return true

      if (this.tunnel?.stopOnLava !== false) {
        const danger = this.checkLavaDanger({ x: bx, y: by, z: bz })
        if (danger) {
          this.pause('lava')
          this.emit('lava_danger', danger)
          if (this.botEvents) this.botEvents.emit('quarry_lava_danger', { bot: this.bot, danger })
          return false
        }
      }

      const pos = this.bot.position
      if (pos && Math.hypot(bx + 0.5 - pos.x, by + 0.5 - pos.y, bz + 0.5 - pos.z) > 4.6) {
        return false
      }

      this.currentSliceY = by
      this._aimAtBlock(bx, by, bz)
      await sleep(65)
      await this.bot.breakBlockAt(bx, by, bz)
      await sleep(180)

      const after = this._block(bx, by, bz)
      if (after && after.loaded && (after.isAir || !after.isSolid)) {
        // Cek apakah block di atasnya pasir/gravel jatuh ke spot ini -> ulangi sampai bersih
        const above = this._block(bx, by + 1, bz)
        if (above && above.loaded && isFallingBlock(above.name)) {
          await sleep(240)
          const settled = this._block(bx, by, bz)
          if (settled && settled.loaded && settled.isSolid) continue
        }
        return true
      }
    }
    return false
  }

  async _runTunnelLoop () {
    this._loopRunning = true
    try {
      const cfg = this.tunnel
      const slices = planTunnelSlices(cfg)
      const total = slices.reduce((acc, s) => acc + s.blocks.length, 0)
      this.stats.totalBlocks = total
      let processed = 0
      let lastReport = 0
      let fail = 0

      for (const slice of slices) {
        while (this.state === 'paused' && !this._abortRequested) await sleep(400)
        if (this._abortRequested || this.bot.status !== 'spawned' || this.bot._disconnected) return

        cfg.step = slice.step
        this.emit('slice_started', { step: slice.step, totalSteps: cfg.length, center: slice.center })
        if (this.botEvents) {
          this.botEvents.emit('quarry_slice_started', {
            bot: this.bot,
            sliceTopY: cfg.startY + cfg.height - 1,
            sliceBottomY: cfg.startY,
            floorY: cfg.startY - 1,
            step: slice.step
          })
        }

        // Sebelum menggali, pastikan bot cukup dekat dengan slice ini (maks 4 blok)
        const distCenter = this.bot.position
          ? Math.hypot(slice.center.x + 0.5 - this.bot.position.x, slice.center.z + 0.5 - this.bot.position.z)
          : 0
        if (distCenter > 3.6 && typeof this.bot.walkToAsync === 'function') {
          const approachX = slice.center.x - cfg.fx * 2 + 0.5
          const approachZ = slice.center.z - cfg.fz * 2 + 0.5
          await this.bot.walkToAsync(approachX, cfg.startY, approachZ, { tolerance: 0.75, timeoutMs: 5000 }).catch(() => {})
        }

        for (const blk of slice.blocks) {
          while (this.state === 'paused' && !this._abortRequested) await sleep(400)
          if (this._abortRequested || this.bot.status !== 'spawned' || this.bot._disconnected) return

          const check = await this._ensureToolAndSpace()
          if (!check.ok) {
            await sleep(500)
            continue
          }

          const existing = this._block(blk.x, blk.y, blk.z)
          if (existing && existing.loaded && (existing.isAir || !existing.isSolid)) {
            processed++
            continue
          }

          const broken = await this._breakBlockSafe(blk.x, blk.y, blk.z)
          if (this.state === 'paused') {
            await sleep(400)
            continue
          }
          if (broken) {
            fail = 0
            this.stats.brokenCount++
            processed++
          } else {
            fail++
            if (fail >= 6) {
              this.pause('break_failed')
              this.emit('break_failed', { pos: blk })
              if (this.botEvents) this.botEvents.emit('quarry_break_failed', { bot: this.bot, pos: blk, remaining: total - processed })
              fail = 0
              while (this.state === 'paused' && !this._abortRequested) await sleep(400)
              if (this._abortRequested) return
            }
          }
        }

        // Cek lantai aman sebelum melangkah masuk ke slice yang baru digali
        const floorReady = await this._bridgeFloorHole(cfg.fx, cfg.startY, cfg.fz, slice.center)
        if (!floorReady) {
          this.pause('unsafe_floor')
          this.emit('unsafe_floor', { pos: slice.center })
          if (this.botEvents) this.botEvents.emit('quarry_unsafe_floor', { bot: this.bot, y: cfg.startY - 1 })
          while (this.state === 'paused' && !this._abortRequested) await sleep(400)
          if (this._abortRequested) return
        }

        // Melangkah masuk ke tengah terowongan agar bot terus maju di dalam cave
        if (typeof this.bot.walkToAsync === 'function') {
          await this.bot.walkToAsync(slice.standPos.x + 0.5, cfg.startY, slice.standPos.z + 0.5, {
            tolerance: 0.48,
            timeoutMs: 6500
          }).catch(() => {})
        }

        this.stats.percent = Math.min(100, Math.round((processed / Math.max(1, total)) * 100))
        if (this.stats.brokenCount - lastReport >= 18 || slice.step === cfg.length) {
          lastReport = this.stats.brokenCount
          const dur = this.stats.lastDurability
          this.emit('progress', { brokenCount: this.stats.brokenCount, totalBlocks: total, percent: this.stats.percent, durability: dur, step: slice.step })
          if (this.botEvents) {
            this.botEvents.emit('quarry_progress', {
              bot: this.bot,
              brokenCount: this.stats.brokenCount,
              totalBlocks: total,
              percent: this.stats.percent,
              durability: dur,
              sliceY: this.currentSliceY,
              step: slice.step
            })
          }
        }
      }

      this.state = 'completed'
      this.stats.percent = 100
      this.emit('completed', this.stats)
      if (this.botEvents) this.botEvents.emit('quarry_completed', { bot: this.bot, stats: this.stats })
    } finally {
      this._loopRunning = false
    }
  }

  _reachableTargets () {
    const pos = this.bot.position
    const a = this.area
    const feet = this._feetY()
    if (!pos || !a || feet == null) return []

    const list = []
    const minY = Math.max(a.minY, feet)
    const maxY = Math.min(a.maxY, feet + 2)

    for (let y = maxY; y >= minY; y--) {
      for (let x = a.minX; x <= a.maxX; x++) {
        for (let z = a.minZ; z <= a.maxZ; z++) {
          const b = this._block(x, y, z)
          if (!b || !b.loaded || b.isAir || !b.isSolid) continue
          const d = dist3(pos, { x: x + 0.5, y: y + 0.5, z: z + 0.5 })
          if (d <= 4.3) {
            const penalty = Math.max(0, y - feet) * 0.5 + (y - a.minY) * 0.01
            list.push({ x, y, z, d, score: d - penalty })
          }
        }
      }
    }
    list.sort((u, v) => u.score - v.score)
    return list
  }

  _findAimSpot (target) {
    const a = this.area
    const pos = this.bot.position
    const feet = this._feetY()
    if (!a || !pos || feet == null) return null

    let best = null
    let bestD = Infinity
    for (let dx = -3; dx <= 3; dx++) {
      for (let dz = -3; dz <= 3; dz++) {
        if (dx === 0 && dz === 0) continue
        const x = target.x + dx
        const z = target.z + dz
        const dTarget = Math.hypot(x + 0.5 - (target.x + 0.5), z + 0.5 - (target.z + 0.5))
        if (dTarget < 1.1 || dTarget > 3.6) continue
        for (const dy of [0, -1, 1]) {
          const y = target.y + dy
          if (y < a.minY) continue
          const floor = this._block(x, y - 1, z)
          const feetB = this._block(x, y, z)
          const headB = this._block(x, y + 1, z)
          if (!floor || !floor.loaded || !floor.isSolid) continue
          if (feetB && feetB.loaded && feetB.isSolid) continue
          if (headB && headB.loaded && headB.isSolid) continue
          const dBot = Math.hypot(x + 0.5 - pos.x, z + 0.5 - pos.z)
          if (dBot < bestD) {
            bestD = dBot
            best = { x, y, z }
          }
        }
      }
    }
    return best
  }

  async _runAreaLoop () {
    this._loopRunning = true
    try {
      const solidStart = this._countSolid() || this.stats.totalBlocks || 1
      this.stats.totalBlocks = solidStart
      let lastReport = 0
      let fail = 0

      while (!this._abortRequested) {
        if (this.bot.status !== 'spawned' || this.bot._disconnected) {
          await sleep(1000)
          continue
        }
        if (this.state === 'paused') {
          await sleep(500)
          continue
        }
        if (this.state !== 'mining') break

        const check = await this._ensureToolAndSpace()
        if (!check.ok) {
          await sleep(800)
          continue
        }

        const targets = this._reachableTargets()
        const pick = targets[0] || null
        if (pick) {
          const landing = this.checkLanding(pick, this.area.minY)
          if (!landing.ok) {
            this.pause('unsafe_floor')
            this.emit('unsafe_floor', landing)
            if (this.botEvents) this.botEvents.emit('quarry_unsafe_floor', { bot: this.bot, landing, y: pick.y })
            continue
          }

          const ok = await this._breakBlockSafe(pick.x, pick.y, pick.z)
          if (ok) {
            fail = 0
            this.stats.brokenCount++
          } else if (this.state === 'mining') {
            fail++
          }
        } else {
          const remaining = this._countSolid()
          this.stats.brokenCount = Math.max(this.stats.brokenCount, solidStart - remaining)
          if (remaining === 0) break
          const near = this._nearestSolid()
          const spot = near ? this._findAimSpot(near) : null
          if (spot && typeof this.bot.walkToAsync === 'function') {
            await this.bot.walkToAsync(spot.x + 0.5, spot.y, spot.z + 0.5, { tolerance: 0.6, timeoutMs: 7000 }).catch(() => {})
          } else {
            fail++
          }
          await sleep(120)
        }

        if (fail >= 6) {
          this.pause('break_failed')
          this.emit('break_failed', { pos: pick })
          if (this.botEvents) this.botEvents.emit('quarry_break_failed', { bot: this.bot, pos: pick })
          fail = 0
          continue
        }

        const remaining = this._countSolid()
        const done = Math.max(this.stats.brokenCount, solidStart - remaining)
        this.stats.brokenCount = done
        this.stats.percent = Math.min(100, Math.round((done / Math.max(1, solidStart)) * 100))
        if (done - lastReport >= 30 || remaining === 0) {
          lastReport = done
          this.emit('progress', { brokenCount: done, totalBlocks: solidStart, percent: this.stats.percent, durability: check.dur })
          if (this.botEvents) {
            this.botEvents.emit('quarry_progress', {
              bot: this.bot,
              brokenCount: done,
              totalBlocks: solidStart,
              percent: this.stats.percent,
              durability: check.dur,
              sliceY: this.currentSliceY,
              remaining
            })
          }
        }
      }

      if (!this._abortRequested && this.state === 'mining') {
        this.state = 'completed'
        this.stats.percent = 100
        this.emit('completed', this.stats)
        if (this.botEvents) this.botEvents.emit('quarry_completed', { bot: this.bot, stats: this.stats })
      }
    } finally {
      this._loopRunning = false
    }
  }
}

module.exports = {
  QuarryMiner,
  getPickaxeDurability,
  isDangerBlock,
  isFallingBlock,
  resolveTunnelAxis,
  planTunnelSlices
}
