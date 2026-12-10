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

function isUnbreakableBlock (name) {
  if (!name) return false
  const clean = String(name).toLowerCase().replace(/^minecraft:/, '')
  return /^(bedrock|barrier|end_portal_frame|end_portal|end_gateway|command_block|chain_command_block|repeating_command_block|structure_block|jigsaw|reinforced_deepslate)$/.test(clean)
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
 * Hitung daftar titik tengah panel 3x3x1 vertikal untuk sebuah dinding (width x height).
 * Untuk tunnel 3x3 standar: hanya 1 titik pusat (lat=0, dy=1) -> 1x break Shard Pickaxe hancurkan 9 blok!
 */
function computeWallShardCenters (halfLeft, halfRight, h) {
  const latCenters = []
  for (let l = halfLeft + 1; l <= halfRight; l += 3) latCenters.push(Math.min(l, halfRight))
  if (latCenters.length === 0) latCenters.push(0)
  // Jika lebar 3 (halfLeft=-1, halfRight=1), pastikan pusat tepat di 0
  if (halfRight - halfLeft + 1 === 3) {
    latCenters.length = 0
    latCenters.push(0)
  } else {
    latCenters.sort((a, b) => Math.abs(a) - Math.abs(b) || a - b)
  }

  const dyCenters = []
  if (h <= 3) {
    dyCenters.push(Math.min(1, h - 1))
  } else {
    for (let dy = 1; dy < h; dy += 3) dyCenters.push(Math.min(dy, h - 1))
  }

  const centers = []
  for (const dy of dyCenters) {
    for (const lat of latCenters) centers.push({ lat, dy })
  }
  return centers
}

/**
 * Bangun daftar slice dinding vertikal 3x3x1 terurut untuk mode Auto-Tunnel (sejajar depan bot).
 * Prioritas blok: pusat dinding 3x3x1 (lat=0, dy=1) PERTAMA agar Shard Pickaxe langsung
 * merontokkan seluruh dinding 3x3x1 dalam 1x pukul!
 */
function planTunnelSlices ({ startX, startY, startZ, fx, fz, length = 32, width = 3, height = 3, shardPickaxe = true }) {
  const len = Math.max(1, Math.min(2000, Math.round(Number(length) || 32)))
  const w = Math.max(1, Math.min(9, Math.round(Number(width) || 3)))
  const h = Math.max(1, Math.min(6, Math.round(Number(height) || 3)))

  // Vektor tegak lurus kanan terhadap arah maju (fx, fz)
  const rx = -fz
  const rz = fx

  const halfLeft = -Math.floor((w - 1) / 2)
  const halfRight = halfLeft + w - 1
  const rawLat = []
  for (let o = halfLeft; o <= halfRight; o++) rawLat.push(o)
  rawLat.sort((a, b) => Math.abs(a) - Math.abs(b) || a - b)

  const shardOffsets = computeWallShardCenters(halfLeft, halfRight, h)
  const centerDy = Math.min(1, h - 1)

  const slices = []
  for (let step = 1; step <= len; step++) {
    const cx = startX + fx * step
    const cz = startZ + fz * step

    const panelCenters = shardOffsets.map(o => ({
      x: cx + rx * o.lat,
      y: startY + o.dy,
      z: cz + rz * o.lat,
      dy: o.dy,
      lat: o.lat
    }))

    const blocks = []
    const added = new Set()
    const pushBlk = (lat, dy) => {
      const key = `${lat},${dy}`
      if (added.has(key)) return
      added.add(key)
      blocks.push({
        x: cx + rx * lat,
        y: startY + dy,
        z: cz + rz * lat,
        dy,
        lat,
        walkCritical: (lat === 0 && dy <= 1)
      })
    }

    if (shardPickaxe) {
      // 1) Pusat dinding 3x3x1 dulu (1x break = hancurkan 9 blok sejajar dinding!)
      for (const o of shardOffsets) pushBlk(o.lat, o.dy)
      // 2) Kolom jalan tengah (lat=0) supaya jalur bot pasti kebuka
      pushBlk(0, centerDy)
      pushBlk(0, 0)
      if (h >= 3) pushBlk(0, 2)
    }

    // 3) Sisa blok dinding atas-ke-bawah, tengah lalu kiri/kanan (fallback bila bukan Shard Pickaxe)
    for (let dy = h - 1; dy >= 0; dy--) {
      for (const lat of rawLat) pushBlk(lat, dy)
    }

    slices.push({
      step,
      fx,
      fz,
      center: { x: cx, y: startY, z: cz },
      wallCenter: { x: cx, y: startY + centerDy, z: cz },
      standPos: { x: cx, y: startY, z: cz },
      panelCenters,
      blocks
    })
  }
  return slices
}

/**
 * Bangun daftar dinding vertikal 3x3x1 untuk Quarry Area Box (x1..x2, y1..y2, z1..z2).
 * Menggali per band tinggi 3 blok (atas -> bawah), per jalur lebar 3 blok (serpentine),
 * dan per langkah maju 1 blok (dinding 3x3x1 vertikal di depan bot!).
 */
function planAreaWallPanels (area, botPos = null) {
  const { minX, maxX, minY, maxY, minZ, maxZ } = area
  const sx = maxX - minX + 1
  const sz = maxZ - minZ + 1
  const alongZ = sz >= sx

  // Band Y dari atas ke bawah, masing-masing tinggi hingga 3 blok
  const yBands = []
  for (let topY = maxY; topY >= minY; topY -= 3) {
    const botY = Math.max(minY, topY - 2)
    yBands.push({ botY, topY })
  }

  // Jalur lateral lebar 3 blok
  const latMin = alongZ ? minX : minZ
  const latMax = alongZ ? maxX : maxZ
  const lanes = []
  for (let l0 = latMin; l0 <= latMax; l0 += 3) {
    const l1 = Math.min(latMax, l0 + 2)
    const lCenter = Math.floor((l0 + l1) / 2)
    lanes.push({ l0, l1, lCenter })
  }

  // Mulai dari sisi yang paling dekat dengan bot
  const depMin = alongZ ? minZ : minX
  const depMax = alongZ ? maxZ : maxX
  let startFromMin = true
  if (botPos) {
    const bDep = alongZ ? botPos.z : botPos.x
    startFromMin = Math.abs(bDep - depMin) <= Math.abs(bDep - depMax)
    const bLat = alongZ ? botPos.x : botPos.z
    if (Math.abs(bLat - latMax) < Math.abs(bLat - latMin)) {
      lanes.reverse()
    }
  }

  const slices = []
  let stepIdx = 0

  for (const band of yBands) {
    let dirForward = startFromMin
    for (let li = 0; li < lanes.length; li++) {
      const lane = lanes[li]
      const dStart = dirForward ? depMin : depMax
      const dEnd = dirForward ? depMax : depMin
      const dStep = dirForward ? 1 : -1
      const fx = alongZ ? 0 : dStep
      const fz = alongZ ? dStep : 0
      const bandH = band.topY - band.botY + 1
      const centerY = band.botY + Math.min(1, bandH - 1)

      for (let d = dStart; dirForward ? (d <= dEnd) : (d >= dEnd); d += dStep) {
        stepIdx++
        const cx = alongZ ? lane.lCenter : d
        const cz = alongZ ? d : lane.lCenter

        const blocks = []
        const added = new Set()
        const pushCoord = (bx, by, bz) => {
          const k = `${bx},${by},${bz}`
          if (added.has(k)) return
          added.add(k)
          blocks.push({
            x: bx,
            y: by,
            z: bz,
            dy: by - band.botY,
            lat: (alongZ ? bx : bz) - lane.lCenter,
            walkCritical: (bx === cx && bz === cz && by <= band.botY + 1)
          })
        }

        // Pusat dinding 3x3x1 PERTAMA!
        pushCoord(cx, centerY, cz)
        pushCoord(cx, band.botY, cz)
        if (band.topY >= band.botY + 2) pushCoord(cx, band.botY + 2, cz)

        // Sisa blok di panel 3x3x1 ini
        for (let by = band.topY; by >= band.botY; by--) {
          for (let l = lane.l0; l <= lane.l1; l++) {
            const bx = alongZ ? l : d
            const bz = alongZ ? d : l
            pushCoord(bx, by, bz)
          }
        }

        slices.push({
          step: stepIdx,
          fx,
          fz,
          bandBotY: band.botY,
          bandTopY: band.topY,
          laneIndex: li,
          center: { x: cx, y: band.botY, z: cz },
          wallCenter: { x: cx, y: centerY, z: cz },
          standPos: { x: cx, y: band.botY, z: cz },
          panelCenters: [{ x: cx, y: centerY, z: cz, dy: centerY - band.botY, lat: 0 }],
          blocks
        })
      }
      dirForward = !dirForward
    }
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
    this.tunnel = null // { dir, fx, fz, length, width, height, step, shardPickaxe, bridgeHoles, stopOnLava, startX, startY, startZ }
    this.shardPickaxe = true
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
      shardPickaxe: this.shardPickaxe,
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
   * Mulai menggali terowongan/tunnel 3x3x1 vertikal otomatis (dioptimalkan untuk Shard Pickaxe 3x3x1!).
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
    const width = Math.max(1, Math.min(9, Math.round(Number(opts.width) || 3)))
    const height = Math.max(1, Math.min(6, Math.round(Number(opts.height) || 3)))
    const shardPickaxe = opts.shardPickaxe !== undefined ? !!opts.shardPickaxe : true
    this.shardPickaxe = shardPickaxe

    this.mode = 'tunnel'
    this.tunnel = {
      dir: axis.dir,
      fx: axis.fx,
      fz: axis.fz,
      length,
      width,
      height,
      step: 0,
      shardPickaxe,
      bridgeHoles: opts.bridgeHoles !== undefined ? !!opts.bridgeHoles : true,
      stopOnLava: opts.stopOnLava !== undefined ? !!opts.stopOnLava : true,
      startX,
      startY,
      startZ
    }

    const slices = planTunnelSlices(this.tunnel)
    let minX = Infinity; let maxX = -Infinity; let minY = Infinity; let maxY = -Infinity; let minZ = Infinity; let maxZ = -Infinity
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
   * Mulai Quarry 3D (x1..x2, y1..y2, z1..z2) dengan pola dinding vertikal 3x3x1 Shard Pickaxe.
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

    const shardPickaxe = opts.shardPickaxe !== undefined ? !!opts.shardPickaxe : true
    this.shardPickaxe = shardPickaxe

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
        shardPickaxe,
        bridgeHoles: opts.bridgeHoles !== undefined ? !!opts.bridgeHoles : true,
        stopOnLava: opts.stopOnLava !== undefined ? !!opts.stopOnLava : true,
        startX,
        startY: this.area.minY,
        startZ
      })
    }

    this.mode = 'area'
    this.tunnel = {
      dir: 'area',
      fx: 0,
      fz: 1,
      length: 0,
      width: 3,
      height: 3,
      step: 0,
      shardPickaxe,
      bridgeHoles: opts.bridgeHoles !== undefined ? !!opts.bridgeHoles : true,
      stopOnLava: opts.stopOnLava !== undefined ? !!opts.stopOnLava : true
    }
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
      this._stopMotion()
      this.state = 'error'
      this.emit('error', err)
      if (this.botEvents) this.botEvents.emit('quarry_error', { bot: this.bot, error: err })
    })
  }

  _stopMotion () {
    if (!this.bot) return
    if (this.bot.moveState) {
      this.bot.moveState.forward = false
      this.bot.moveState.back = false
      this.bot.moveState.left = false
      this.bot.moveState.right = false
      this.bot.moveState.sneak = false
    }
    if (this.bot.autoWalk) this.bot.autoWalk = null
    if (this.bot._walkPath) this.bot._walkPath = []
  }

  pause (reason = 'user') {
    this._stopMotion()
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
    this._stopMotion()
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
    return Math.floor(y - EYE_HEIGHT + 0.12)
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

  _block (x, y, z) {
    const wt = this.bot.worldTracker
    return wt ? wt.getBlock(x, y, z) : null
  }

  _isBlockClear (x, y, z) {
    const b = this._block(x, y, z)
    return !!(b && b.loaded && (b.isAir || !b.isSolid))
  }

  _findPickaxe () {
    const minDur = Math.max(0, Number(this.bot.safety?.minDurabilityStop) || 15)
    let fallback = null
    // Prioritaskan pickaxe terbaik (netherite > diamond > iron > stone > wood) atau yang ada kata shard/drill
    const scoreOf = (name) => {
      let sc = 0
      if (name.includes('shard') || name.includes('drill') || name.includes('hammer')) sc += 100
      if (name.includes('netherite')) sc += 60
      else if (name.includes('diamond')) sc += 50
      else if (name.includes('iron')) sc += 30
      else if (name.includes('stone')) sc += 20
      else if (name.includes('wood')) sc += 10
      return sc
    }
    let best = null
    let bestScore = -1
    for (let i = 0; i < 36; i++) {
      const it = this.bot.inventory?.[i]
      if (!it) continue
      const simple = this.bot._simplifySlot(it)
      const name = String(simple?.name || '').toLowerCase()
      const disp = String(simple?.displayName || '').toLowerCase()
      if (name.includes('pickaxe') || name.includes('drill') || disp.includes('shard') || disp.includes('pickaxe')) {
        const dur = getPickaxeDurability(it)
        const sc = scoreOf(name + ' ' + disp) + (i === this.bot.selectedHotbarSlot ? 5 : 0)
        if (dur.current > minDur && sc > bestScore) {
          bestScore = sc
          best = { slot: i, item: it, name }
        }
        if (!fallback) fallback = { slot: i, item: it, name }
      }
    }
    return best || fallback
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
      await sleep(70)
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

  /**
   * Pastikan lantai di (stepCenter.x, floorY - 1, stepCenter.z) aman untuk diinjak.
   * Jika subchunk belum termuat, minta subchunk dulu dan tunggu sebentar (tidak langsung pause!).
   */
  async _ensureSafeFloor (fx, floorY, fz, stepCenter, cfg) {
    let below = this._block(stepCenter.x, floorY - 1, stepCenter.z)
    if (!below || !below.loaded) {
      if (this.bot.worldTracker?.requestAreaSubChunks) {
        this.bot.worldTracker.requestAreaSubChunks(
          stepCenter.x - 8, floorY - 8, stepCenter.z - 8,
          stepCenter.x + 8, floorY + 8, stepCenter.z + 8
        )
      }
      await sleep(220)
      below = this._block(stepCenter.x, floorY - 1, stepCenter.z)
      // Jika masih belum dimuat, jangan blokir gerak secara palsu
      if (!below || !below.loaded) return { ok: true }
    }
    if (below.isSolid) return { ok: true }
    if (isDangerBlock(below.name)) {
      if (cfg?.stopOnLava !== false) return { ok: false, reason: 'lava', danger: { x: stepCenter.x, y: floorY - 1, z: stepCenter.z, name: below.name } }
    }
    if (!cfg?.bridgeHoles) return { ok: false, reason: 'unsafe_floor' }

    const bridged = await this._bridgeFloorHole(fx, floorY, fz, stepCenter)
    return bridged ? { ok: true } : { ok: false, reason: 'unsafe_floor' }
  }

  async _bridgeFloorHole (fx, floorY, fz, stepCenter) {
    const below = this._block(stepCenter.x, floorY - 1, stepCenter.z)
    if (below && below.loaded && below.isSolid) return true
    if (below && below.loaded && isDangerBlock(below.name)) return false

    let fillerSlot = -1
    for (let i = 0; i < 36; i++) {
      const simple = this.bot._simplifySlot(this.bot.inventory?.[i])
      if (simple && isFillerBlock(simple.name)) {
        fillerSlot = i
        break
      }
    }
    if (fillerSlot < 0) return false

    const prevSlot = this.bot.selectedHotbarSlot
    if (fillerSlot < 9 && fillerSlot !== this.bot.selectedHotbarSlot) {
      await this.bot.selectHotbarSlot(fillerSlot, true)
    } else if (fillerSlot >= 9) {
      const targetSlot = (this.bot.selectedHotbarSlot + 1) % 9
      await this.bot.swapSlots(fillerSlot, targetSlot)
      await this.bot.selectHotbarSlot(targetSlot, true)
    }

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

    if (this.bot.moveState) this.bot.moveState.sneak = true
    this._aimAtBlock(refX, refY, refZ)
    await sleep(60)
    await this.bot.placeBlockAt({ x: refX, y: refY, z: refZ }, face, { x: 0.5, y: 0.5, z: 0.5 }, this.bot.selectedHotbarSlot, 1200)
    await sleep(160)
    if (this.bot.moveState) this.bot.moveState.sneak = false
    if (prevSlot !== this.bot.selectedHotbarSlot) {
      await this.bot.selectHotbarSlot(prevSlot, true).catch(() => {})
    }
    const verify = this._block(stepCenter.x, floorY - 1, stepCenter.z)
    return !!(verify && verify.loaded && verify.isSolid)
  }

  /**
   * Gerak langsung (direct yaw steering + forward physics) yang anti-macet!
   * Tidak bergantung pada A* yang sering gagal di lorong baru digali.
   * Jika ada blok menghalangi kaki/kepala di depan, langsung hancurkan atau lompat otomatis.
   */
  async _walkDirectTo (targetX, targetY, targetZ, opts = {}) {
    if (!this.bot || !this.bot.position || !this.bot.moveState) return false
    const tolerance = opts.tolerance ?? 0.42
    const timeoutMs = opts.timeoutMs ?? 5500
    const allowBreakObstacle = opts.allowBreakObstacle !== false

    // Hentikan autoWalk lama agar tidak saling tarik-menarik
    this.bot.autoWalk = null
    this.bot._walkPath = []
    this.bot.moveState.back = false
    this.bot.moveState.left = false
    this.bot.moveState.right = false
    this.bot.moveState.sneak = false

    const startTime = Date.now()
    let lastProgressAt = startTime
    let lastProgressPos = { x: this.bot.position.x, z: this.bot.position.z }
    let stuckRecoveries = 0

    try {
      while (!this._abortRequested && this.state === 'mining' && this.bot.status === 'spawned' && !this.bot._disconnected) {
        const pos = this.bot.position
        const dx = targetX - pos.x
        const dz = targetZ - pos.z
        const hDist = Math.hypot(dx, dz)

        if (hDist <= tolerance) {
          this.bot.moveState.forward = false
          return true
        }
        if (Date.now() - startTime > timeoutMs) {
          this.bot.moveState.forward = false
          return hDist <= Math.max(tolerance * 1.8, 0.9)
        }

        // Arahkan bot tepat ke titik tujuan
        this.bot.yaw = (-Math.atan2(dx, dz) * 180) / Math.PI
        this.bot.pitch = 0
        this.bot.moveState.forward = true

        // Cek progres tiap 320ms — kalau nyangkut, langsung atasi!
        const moved = Math.hypot(pos.x - lastProgressPos.x, pos.z - lastProgressPos.z)
        if (moved >= 0.14) {
          lastProgressPos = { x: pos.x, z: pos.z }
          lastProgressAt = Date.now()
          stuckRecoveries = 0
        } else if (Date.now() - lastProgressAt >= 340) {
          this.bot.moveState.forward = false
          stuckRecoveries++
          const ux = dx / (hDist || 1)
          const uz = dz / (hDist || 1)
          const fy = this._feetY() ?? Math.floor(targetY)
          const nx = Math.floor(pos.x + ux * 0.72)
          const nz = Math.floor(pos.z + uz * 0.72)
          const bFeet = this._block(nx, fy, nz)
          const bHead = this._block(nx, fy + 1, nz)
          const bAbove = this._block(nx, fy + 2, nz)

          const feetBlocked = !!(bFeet && bFeet.loaded && bFeet.isSolid)
          const headBlocked = !!(bHead && bHead.loaded && bHead.isSolid)
          const aboveClear = !bAbove || !bAbove.loaded || !bAbove.isSolid

          if (feetBlocked && !headBlocked && aboveClear && targetY > fy) {
            // Langkah naik 1 blok
            if (typeof this.bot.jump === 'function') this.bot.jump()
            this.bot.moveState.forward = true
            await sleep(220)
          } else if (allowBreakObstacle && (headBlocked || feetBlocked)) {
            // Hancurkan blok yang menghalangi jalur jalan (mis. gravel jatuh / ujung dinding tersisa)
            if (headBlocked && !isUnbreakableBlock(bHead.name)) {
              await this._breakBlockSafe(nx, fy + 1, nz, { maxAttempts: 2 })
            }
            if (feetBlocked && !isUnbreakableBlock(bFeet.name)) {
              await this._breakBlockSafe(nx, fy, nz, { maxAttempts: 2 })
            }
          } else {
            // Micro-jump untuk lepas dari tepi blok / slab
            if (typeof this.bot.jump === 'function' && stuckRecoveries <= 2) {
              this.bot.jump()
              this.bot.moveState.forward = true
              await sleep(200)
            }
          }

          lastProgressPos = { x: this.bot.position.x, z: this.bot.position.z }
          lastProgressAt = Date.now()
          if (stuckRecoveries >= 5) return false
        }

        await sleep(50)
      }
      return false
    } finally {
      if (this.bot?.moveState) this.bot.moveState.forward = false
    }
  }

  async _breakBlockSafe (bx, by, bz, opts = {}) {
    const maxAttempts = opts.maxAttempts || 3
    for (let attempt = 0; attempt < maxAttempts; attempt++) {
      if (this._abortRequested || this.state !== 'mining') return false
      const b = this._block(bx, by, bz)
      if (b && b.loaded && (b.isAir || !b.isSolid)) return true
      if (b && b.loaded && isUnbreakableBlock(b.name)) return false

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
      if (pos) {
        const reach = Math.hypot(bx + 0.5 - pos.x, by + 0.5 - pos.y, bz + 0.5 - pos.z)
        if (reach > 4.35) {
          // Otomatis dekati blok kalau kejauhan!
          const dirX = pos.x - (bx + 0.5)
          const dirZ = pos.z - (bz + 0.5)
          const dLen = Math.hypot(dirX, dirZ) || 1
          const apX = (bx + 0.5) + (dirX / dLen) * 2.2
          const apZ = (bz + 0.5) + (dirZ / dLen) * 2.2
          await this._walkDirectTo(apX, by, apZ, { tolerance: 0.7, timeoutMs: 3500, allowBreakObstacle: false })
          const reachAfter = Math.hypot(bx + 0.5 - this.bot.position.x, by + 0.5 - this.bot.position.y, bz + 0.5 - this.bot.position.z)
          if (reachAfter > 4.55) return false
        }
      }

      // Pastikan berhenti jalan saat mengayun pickaxe agar server tidak menolak karena gerak terlalu cepat
      if (this.bot.moveState) this.bot.moveState.forward = false
      this.currentSliceY = by
      this._aimAtBlock(bx, by, bz)
      await sleep(55)
      await this.bot.breakBlockAt(bx, by, bz)
      await sleep(opts.isShardCenter ? 160 : 120)

      const after = this._block(bx, by, bz)
      if (after && after.loaded && (after.isAir || !after.isSolid)) {
        const above = this._block(bx, by + 1, bz)
        if (above && above.loaded && isFallingBlock(above.name)) {
          await sleep(220)
          const settled = this._block(bx, by, bz)
          if (settled && settled.loaded && settled.isSolid) continue
        }
        return true
      }
    }
    return false
  }

  /**
   * Hancurkan 1 dinding vertikal 3x3x1 (atau ukuran kustom) di depan bot.
   * Dengan Shard Pickaxe 3x3x1: 1x break di pusat dinding langsung membersihkan semua 9 blok!
   * Jika masih ada blok solid tersisa (mis. bukan shard pickaxe / gravel jatuh), otomatis dibersihkan.
   */
  async _mineWallSlice (slice, cfg) {
    const check = await this._ensureToolAndSpace()
    if (!check.ok) return { ok: false, cleared: 0, paused: true }

    // Hitung jumlah solid sebelum menggali untuk menghitung brokenCount akurat (termasuk 9 blok hasil Shard Pickaxe!)
    const countSolidInSlice = () => {
      let c = 0
      for (const blk of slice.blocks) {
        const b = this._block(blk.x, blk.y, blk.z)
        if (!b || !b.loaded || (!b.isAir && b.isSolid)) c++
      }
      return c
    }

    const solidBefore = countSolidInSlice()
    if (solidBefore === 0) return { ok: true, cleared: 0 }

    // Dekati dinding jika masih lebih jauh dari 3.4 blok
    if (this.bot.position) {
      const dWall = Math.hypot(slice.wallCenter.x + 0.5 - this.bot.position.x, slice.wallCenter.z + 0.5 - this.bot.position.z)
      if (dWall > 3.4) {
        const apX = slice.center.x - (slice.fx || 0) * 1.6 + 0.5
        const apZ = slice.center.z - (slice.fz || 0) * 1.6 + 0.5
        await this._walkDirectTo(apX, slice.center.y, apZ, { tolerance: 0.65, timeoutMs: 4500 })
      }
    }

    // Cek lava di dinding sebelum mulai pukul
    if (cfg?.stopOnLava !== false) {
      for (const blk of slice.blocks) {
        const danger = this.checkLavaDanger(blk)
        if (danger) {
          this.pause('lava')
          this.emit('lava_danger', danger)
          if (this.botEvents) this.botEvents.emit('quarry_lava_danger', { bot: this.bot, danger })
          return { ok: false, cleared: 0, paused: true }
        }
      }
    }

    // FASE 1: Hancurkan titik PUSAT dinding 3x3x1 dulu!
    if (cfg?.shardPickaxe !== false && Array.isArray(slice.panelCenters)) {
      for (const pc of slice.panelCenters) {
        if (this._abortRequested || this.state !== 'mining') return { ok: false, cleared: 0 }
        if (this._isBlockClear(pc.x, pc.y, pc.z)) continue
        const toolOk = await this._ensureToolAndSpace()
        if (!toolOk.ok) return { ok: false, cleared: 0, paused: true }
        await this._breakBlockSafe(pc.x, pc.y, pc.z, { isShardCenter: true, maxAttempts: 3 })
        if (this.state === 'paused') return { ok: false, cleared: 0, paused: true }
      }
      // Tunggu sebentar agar paket update_block dari 8 blok sekitar dinding 3x3x1 masuk semua
      await sleep(110)
    }

    // FASE 2: Verifikasi & bersihkan sisa blok solid di dinding (jika ada yang bertahan / bukan Shard Pickaxe)
    let walkBlockedFails = 0
    for (const blk of slice.blocks) {
      while (this.state === 'paused' && !this._abortRequested) await sleep(400)
      if (this._abortRequested || this.bot.status !== 'spawned' || this.bot._disconnected) {
        return { ok: false, cleared: 0 }
      }

      const existing = this._block(blk.x, blk.y, blk.z)
      if (existing && existing.loaded && (existing.isAir || !existing.isSolid || isUnbreakableBlock(existing.name))) {
        continue
      }

      const toolOk = await this._ensureToolAndSpace()
      if (!toolOk.ok) return { ok: false, cleared: 0, paused: true }

      const broken = await this._breakBlockSafe(blk.x, blk.y, blk.z, { maxAttempts: blk.walkCritical ? 3 : 2 })
      if (this.state === 'paused') return { ok: false, cleared: 0, paused: true }
      if (!broken && blk.walkCritical) {
        walkBlockedFails++
      }
    }

    const solidAfter = countSolidInSlice()
    const cleared = Math.max(0, solidBefore - solidAfter)
    return { ok: walkBlockedFails < 2, cleared }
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
      let consecutiveFails = 0

      // Arahkan bot sejajar dengan arah tunnel dari awal
      const baseYaw = (-Math.atan2(cfg.fx, cfg.fz) * 180) / Math.PI
      this.bot.yaw = baseYaw
      this.bot.pitch = 0

      for (const slice of slices) {
        while (this.state === 'paused' && !this._abortRequested) await sleep(350)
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

        // 1) Hancurkan dinding 3x3x1 vertikal di depan bot
        const res = await this._mineWallSlice(slice, cfg)
        if (this._abortRequested || this.bot.status !== 'spawned' || this.bot._disconnected) return
        if (res.paused) {
          while (this.state === 'paused' && !this._abortRequested) await sleep(350)
          if (this._abortRequested) return
        }
        if (res.ok) {
          consecutiveFails = 0
          this.stats.brokenCount += Math.max(res.cleared, 0)
        } else {
          consecutiveFails++
          if (consecutiveFails >= 3) {
            this.pause('break_failed')
            this.emit('break_failed', { pos: slice.wallCenter })
            if (this.botEvents) this.botEvents.emit('quarry_break_failed', { bot: this.bot, pos: slice.wallCenter, remaining: total - processed })
            consecutiveFails = 0
            while (this.state === 'paused' && !this._abortRequested) await sleep(350)
            if (this._abortRequested) return
          }
        }
        processed += slice.blocks.length

        // 2) Cek lantai aman & bridge lubang jika perlu
        const floorCheck = await this._ensureSafeFloor(cfg.fx, cfg.startY, cfg.fz, slice.center, cfg)
        if (!floorCheck.ok) {
          this.pause(floorCheck.reason || 'unsafe_floor')
          if (floorCheck.reason === 'lava') {
            this.emit('lava_danger', floorCheck.danger)
            if (this.botEvents) this.botEvents.emit('quarry_lava_danger', { bot: this.bot, danger: floorCheck.danger })
          } else {
            this.emit('unsafe_floor', { pos: slice.center })
            if (this.botEvents) this.botEvents.emit('quarry_unsafe_floor', { bot: this.bot, y: cfg.startY - 1 })
          }
          while (this.state === 'paused' && !this._abortRequested) await sleep(350)
          if (this._abortRequested) return
        }

        // 3) Jalan lurus masuk ke tengah lorong (direct steering — anti macet!)
        await this._walkDirectTo(slice.standPos.x + 0.5, cfg.startY, slice.standPos.z + 0.5, {
          tolerance: 0.44,
          timeoutMs: 5000,
          allowBreakObstacle: true
        })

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

      this._stopMotion()
      this.state = 'completed'
      this.stats.percent = 100
      this.emit('completed', this.stats)
      if (this.botEvents) this.botEvents.emit('quarry_completed', { bot: this.bot, stats: this.stats })
    } finally {
      this._stopMotion()
      this._loopRunning = false
    }
  }

  /**
   * Area Box Quarry dengan pola dinding vertikal 3x3x1 (Shard Pickaxe friendly & anti-macet).
   */
  async _runAreaLoop () {
    this._loopRunning = true
    try {
      const cfg = this.tunnel || { shardPickaxe: this.shardPickaxe, bridgeHoles: true, stopOnLava: true }
      const slices = planAreaWallPanels(this.area, this.bot.position)
      cfg.length = slices.length
      const total = slices.reduce((acc, s) => acc + s.blocks.length, 0)
      this.stats.totalBlocks = Math.max(1, total)
      let processed = 0
      let lastReport = 0
      let consecutiveFails = 0

      for (const slice of slices) {
        while (this.state === 'paused' && !this._abortRequested) await sleep(350)
        if (this._abortRequested || this.bot.status !== 'spawned' || this.bot._disconnected) return

        cfg.step = slice.step
        this.currentSliceY = slice.bandBotY

        // Cek apakah seluruh panel 3x3x1 ini sudah kosong (air) -> skip cepat tanpa perlu jalan ke sana!
        let hasSolid = false
        for (const blk of slice.blocks) {
          const b = this._block(blk.x, blk.y, blk.z)
          if (!b || !b.loaded || (!b.isAir && b.isSolid && !isUnbreakableBlock(b.name))) {
            hasSolid = true
            break
          }
        }
        if (!hasSolid) {
          processed += slice.blocks.length
          this.stats.percent = Math.min(100, Math.round((processed / Math.max(1, total)) * 100))
          continue
        }

        // Dekati posisi berdiri di depan dinding 3x3x1 ini
        const approachX = slice.center.x - slice.fx * 1.5 + 0.5
        const approachZ = slice.center.z - slice.fz * 1.5 + 0.5
        if (this.bot.position) {
          const dAp = Math.hypot(approachX - this.bot.position.x, approachZ - this.bot.position.z)
          if (dAp > 2.6) {
            await this._walkDirectTo(approachX, slice.bandBotY, approachZ, { tolerance: 0.75, timeoutMs: 6500, allowBreakObstacle: true })
          }
        }

        const res = await this._mineWallSlice(slice, cfg)
        if (this._abortRequested || this.bot.status !== 'spawned' || this.bot._disconnected) return
        if (res.paused) {
          while (this.state === 'paused' && !this._abortRequested) await sleep(350)
          if (this._abortRequested) return
        }
        if (res.ok) {
          consecutiveFails = 0
          this.stats.brokenCount += Math.max(res.cleared, 0)
        } else {
          consecutiveFails++
          if (consecutiveFails >= 4) {
            this.pause('break_failed')
            this.emit('break_failed', { pos: slice.wallCenter })
            if (this.botEvents) this.botEvents.emit('quarry_break_failed', { bot: this.bot, pos: slice.wallCenter, remaining: total - processed })
            consecutiveFails = 0
            while (this.state === 'paused' && !this._abortRequested) await sleep(350)
            if (this._abortRequested) return
          }
        }
        processed += slice.blocks.length

        // Jalan masuk ke panel yang barusan digali kalau lantainya aman
        const floorCheck = await this._ensureSafeFloor(slice.fx, slice.bandBotY, slice.fz, slice.center, cfg)
        if (floorCheck.ok) {
          await this._walkDirectTo(slice.standPos.x + 0.5, slice.bandBotY, slice.standPos.z + 0.5, {
            tolerance: 0.5,
            timeoutMs: 4500,
            allowBreakObstacle: true
          })
        }

        this.stats.percent = Math.min(100, Math.round((processed / Math.max(1, total)) * 100))
        if (this.stats.brokenCount - lastReport >= 27 || slice.step === slices.length) {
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

      if (!this._abortRequested && this.state === 'mining') {
        this._stopMotion()
        this.state = 'completed'
        this.stats.percent = 100
        this.emit('completed', this.stats)
        if (this.botEvents) this.botEvents.emit('quarry_completed', { bot: this.bot, stats: this.stats })
      }
    } finally {
      this._stopMotion()
      this._loopRunning = false
    }
  }
}

module.exports = {
  QuarryMiner,
  getPickaxeDurability,
  resolveTunnelAxis,
  planTunnelSlices,
  planAreaWallPanels,
  isDangerBlock,
  isFallingBlock,
  isFillerBlock
}
