'use strict'

const { EventEmitter } = require('events')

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
  if (nm.includes('diamond')) max = 1561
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
  return /^(flowing_)?lava$|fire|magma/.test(clean)
}

class QuarryMiner extends EventEmitter {
  constructor (bot, botEvents) {
    super()
    this.bot = bot
    this.botEvents = botEvents

    this.state = 'idle' // idle | mining | paused | completed
    this.pauseReason = null // 'low_durability' | 'lava' | 'user' | 'out_of_reach'
    this.area = null // { minX, maxX, minY, maxY, minZ, maxZ }
    this.currentSliceY = null
    this.stats = {
      totalBlocks: 0,
      brokenCount: 0,
      startedAt: null,
      lastDurability: null
    }

    this._loopRunning = false
    this._abortRequested = false
  }

  getSummary () {
    const pick = this._findPickaxe()
    const dur = pick ? getPickaxeDurability(pick.item) : null
    return {
      state: this.state,
      pauseReason: this.pauseReason,
      area: this.area,
      currentSliceY: this.currentSliceY,
      stats: {
        ...this.stats,
        durability: dur
      },
      freeSlots: this._freeSlots ? this._freeSlots() : null
    }
  }

  _findPickaxe () {
    for (let i = 0; i < 36; i++) {
      const it = this.bot.inventory[i]
      if (!it) continue
      const name = String(this.bot._simplifySlot(it)?.name || '').toLowerCase()
      if (name.includes('pickaxe') || name.includes('drill')) {
        return { slot: i, item: it, name }
      }
    }
    return null
  }

  async _ensurePickaxeEquipped () {
    const found = this._findPickaxe()
    if (!found) return null

    if (found.slot >= 9) {
      // Swapping ke hotbar slot 0
      await this.bot.swapSlots(found.slot, 0)
      await sleep(150)
      this.bot.selectHotbarSlot(0)
    } else if (this.bot.selectedHotbarSlot !== found.slot) {
      this.bot.selectHotbarSlot(found.slot)
      await sleep(100)
    }
    return this.bot.inventory[this.bot.selectedHotbarSlot]
  }

  checkLavaDanger (targetPos) {
    if (!this.bot.worldTracker) return null
    const wt = this.bot.worldTracker
    for (let dx = -2; dx <= 2; dx++) {
      for (let dy = -4; dy <= 2; dy++) {
        for (let dz = -2; dz <= 2; dz++) {
          const blk = wt.getBlock(targetPos.x + dx, targetPos.y + dy, targetPos.z + dz)
          if (blk && blk.loaded && isDangerBlock(blk.name)) {
            return { x: targetPos.x + dx, y: targetPos.y + dy, z: targetPos.z + dz, name: blk.name }
          }
        }
      }
    }
    return null
  }

  // Lantai pijakan setelah slice ini dibuang harus solid, kalau tidak bot jatuh ke void/lava
  checkLanding (targetPos, bottomY) {
    if (!this.bot.worldTracker) return { ok: true }
    const wt = this.bot.worldTracker
    for (let dx = -1; dx <= 1; dx++) {
      for (let dz = -1; dz <= 1; dz++) {
        const blk = wt.getBlock(targetPos.x + dx, bottomY - 1, targetPos.z + dz)
        if (!blk || !blk.loaded) continue
        if (!blk.isSolid) return { ok: false, reason: 'lantai bawah kosong', at: { x: targetPos.x + dx, y: bottomY - 1, z: targetPos.z + dz }, name: blk.name }
        if (isDangerBlock(blk.name)) return { ok: false, reason: 'lantai bawah berbahaya', at: { x: targetPos.x + dx, y: bottomY - 1, z: targetPos.z + dz }, name: blk.name }
      }
    }
    return { ok: true }
  }

  setArea (x1, y1, z1, x2, y2, z2) {
    this.area = {
      minX: Math.min(Math.floor(x1), Math.floor(x2)),
      maxX: Math.max(Math.floor(x1), Math.floor(x2)),
      minY: Math.min(Math.floor(y1), Math.floor(y2)),
      maxY: Math.max(Math.floor(y1), Math.floor(y2)),
      minZ: Math.min(Math.floor(z1), Math.floor(z2)),
      maxZ: Math.max(Math.floor(z1), Math.floor(z2))
    }
    const dx = this.area.maxX - this.area.minX + 1
    const dy = this.area.maxY - this.area.minY + 1
    const dz = this.area.maxZ - this.area.minZ + 1
    this.stats.totalBlocks = dx * dy * dz
    this.stats.brokenCount = 0
  }

  async start (x1, y1, z1, x2, y2, z2) {
    if (x1 != null) {
      this.setArea(x1, y1, z1, x2, y2, z2)
    }
    if (!this.area) {
      throw new Error('Koordinat area belum ditentukan')
    }

    if (this._loopRunning) return
    this._abortRequested = false
    this.state = 'mining'
    this.pauseReason = null
    this.stats.startedAt = Date.now()

    this._runLoop().catch(err => {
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

  _snapHeadToCardinal (targetX, targetZ) {
    if (!this.bot.position) return
    const dx = targetX - this.bot.position.x
    const dz = targetZ - this.bot.position.z

    let yaw = 0
    if (Math.abs(dz) >= Math.abs(dx)) {
      yaw = dz >= 0 ? 0 : 180 // South (+Z) or North (-Z)
    } else {
      yaw = dx >= 0 ? 270 : 90 // East (+X) or West (-X)
    }

    this.bot.yaw = yaw
    this.bot.pitch = 0 // Arah lurus datar ke depan, anti-miring!
  }

  _feetY () {
    const y = this.bot.position?.y
    if (y == null) return null
    return Math.floor(y - 1.5) // position.y = tinggi mata; block kaki = y-1.5
  }

  _inArea (x, y, z) {
    const a = this.area
    return a && x >= a.minX && x <= a.maxX && y >= a.minY && y <= a.maxY && z >= a.minZ && z <= a.maxZ
  }

  _block (x, y, z) {
    const wt = this.bot.worldTracker
    return wt ? wt.getBlock(x, y, z) : null
  }

  // blok padat = kandidat digali (air/liquid/cair dianggap kosong)
  _isMineable (x, y, z) {
    const b = this._block(x, y, z)
    if (!b || !b.loaded) return false
    return b.isSolid && !isDangerBlock(b.name)
  }

  _hasOpenNeighbor (x, y, z) {
    const n = [[1, 0, 0], [-1, 0, 0], [0, 1, 0], [0, -1, 0], [0, 0, 1], [0, 0, -1]]
    for (const [dx, dy, dz] of n) {
      const b = this._block(x + dx, y + dy, z + dz)
      if (b && b.loaded && b.isAir) return true
    }
    return false
  }

  _dist (x, y, z) {
    const p = this.bot.position
    if (!p) return Infinity
    return dist3(p, { x: x + 0.5, y: y + 0.5, z: z + 0.5 })
  }

  // Sel padat di sekitar bot yang masih bisa dijangkau (<=4.2 blok)
  // ponytail: scan lokal 11^3 cukup buat pit 60x60 karena bot ikut turun; kalau
  // nanti butuh "jalan ke blok terdekat" (tunnel panjang), tambah pathfinder khusus.
  _reachableTargets () {
    const out = []
    const p = this.bot.position
    if (!p) return out
    const a = this.area
    const bx = Math.floor(p.x)
    const by = this._feetY()
    const bz = Math.floor(p.z)
    const R = 5
    for (let y = Math.max(a.minY, by - R); y <= Math.min(a.maxY, by + R); y++) {
      for (let z = Math.max(a.minZ, bz - R); z <= Math.min(a.maxZ, bz + R); z++) {
        for (let x = Math.max(a.minX, bx - R); x <= Math.min(a.maxX, bx + R); x++) {
          if (!this._isMineable(x, y, z)) continue
          const d = this._dist(x, y, z)
          if (d > 4.2) continue
          out.push({ x, y, z, d, open: this._hasOpenNeighbor(x, y, z) })
        }
      }
    }
    out.sort((m, n) => (n.open - m.open) || (n.y - m.y) || (m.d - n.d)) // atas dulu biar tidak bikin overhang
    return out
  }

  _countSolid () {
    const a = this.area
    const wt = this.bot.worldTracker
    let n = 0
    const box = wt.getBlock // bind sekali, hindari lookup properti per sel
    for (let y = a.minY; y <= a.maxY; y++) {
      for (let z = a.minZ; z <= a.maxZ; z++) {
        for (let x = a.minX; x <= a.maxX; x++) {
          const b = box.call(wt, x, y, z)
          if (b && b.loaded && b.isSolid && !isDangerBlock(b.name)) n++
        }
      }
    }
    return n
  }

  _freeSlots () {
    const inv = this.bot.inventory || []
    let free = 0
    for (let i = 0; i < 36; i++) if (!inv[i] || !inv[i].network_id) free++
    return free
  }

  // Turun 1 blok: pukul lantai di bawah kaki (dicek bahaya dulu)
  async _sinkOne () {
    const feet = this._feetY()
    if (feet == null) return false
    const x = Math.floor(this.bot.position.x)
    const z = Math.floor(this.bot.position.z)

    const below = this._block(x, feet - 1, z)
    if (below?.loaded && below.isAir) return true // sudah kosong, biar gravitasi

    const danger = this.checkLavaDanger({ x, y: feet - 1, z })
    if (danger) {
      this.pause('lava')
      this.emit('lava_danger', danger)
      if (this.botEvents) this.botEvents.emit('quarry_lava_danger', { bot: this.bot, danger })
      return false
    }
    const landing = this.checkLanding({ x, y: feet - 1, z }, feet - 1)
    if (!landing.ok) {
      this.pause('unsafe_floor')
      this.emit('unsafe_floor', landing)
      if (this.botEvents) this.botEvents.emit('quarry_unsafe_floor', { bot: this.bot, landing, y: feet - 1 })
      return false
    }
    this._snapHeadToCardinal(x, z)
    await sleep(80)
    return this.bot.breakBlockAt(x, feet - 1, z)
  }

  async _waitWhilePaused () {
    while (this.state === 'paused') {
      if (this._abortRequested) return false
      await sleep(500)
    }
    return true
  }

  // Blok padat terdekat di seluruh area (buat jalan mendekat kalau radius lokal kosong)
  _nearestSolid () {
    const a = this.area
    const eye = this._eye()
    if (!eye) return null
    let best = null
    let bd = Infinity
    for (let y = a.minY; y <= a.maxY; y++) {
      for (let z = a.minZ; z <= a.maxZ; z++) {
        for (let x = a.minX; x <= a.maxX; x++) {
          if (!this._isMineable(x, y, z)) continue
          const d = Math.hypot(x + 0.5 - eye.x, y + 0.5 - eye.y, z + 0.5 - eye.z)
          if (d < bd) { bd = d; best = { x, y, z } }
        }
      }
    }
    return best
  }

  // Pijakan aman terdekat untuk mendekati blok (tanpa syarat raycast)
  _findApproachSpot (t) {
    const wt = this.bot.worldTracker
    if (!wt) return null
    let best = null
    let bd = Infinity
    for (let r = 2; r <= 4; r++) {
      for (let dx = -r; dx <= r; dx++) {
        for (let dz = -r; dz <= r; dz++) {
          if (Math.max(Math.abs(dx), Math.abs(dz)) !== r) continue
          for (const dy of [0, 1, -1, 2, -2]) {
            const sx = t.x + dx
            const sy = t.y + dy
            const sz = t.z + dz
            const floor = wt.getBlock(sx, sy - 1, sz)
            const feet = wt.getBlock(sx, sy, sz)
            const head = wt.getBlock(sx, sy + 1, sz)
            if (!floor || !floor.loaded || !floor.isSolid || isDangerBlock(floor.name)) continue
            if (!feet || !feet.loaded || feet.isSolid || isDangerBlock(feet.name)) continue
            if (!head || !head.loaded || head.isSolid || isDangerBlock(head.name)) continue
            const d = Math.hypot(sx + 0.5 - (t.x + 0.5), sy + 1.62 - (t.y + 0.5), sz + 0.5 - (t.z + 0.5))
            if (d < bd) { bd = d; best = { x: sx, y: sy, z: sz } }
          }
        }
      }
    }
    return best
  }

  _eye () { return this.bot.position || null }

  // Blok harus kelihatan & dalam jangkauan (pola sama dengan mode schematic: <=3.9 + raycast)
  _canHit (t, maxDist = 3.6) {
    const eye = this._eye()
    if (!eye) return false
    const d = Math.hypot(t.x + 0.5 - eye.x, t.y + 0.5 - eye.y, t.z + 0.5 - eye.z)
    if (d > maxDist) return false
    const sb = this.bot.schematicBuilder
    if (sb && typeof sb._hasClearRayToPoint === 'function') {
      return sb._hasClearRayToPoint(eye, t.x + 0.5, t.y + 0.5, t.z + 0.5, t, 3.9)
    }
    return true
  }

  // Cari pijakan aman di sekitar blok yang ray-nya benar-benar sampai ke blok itu
  _findAimSpot (t) {
    const wt = this.bot.worldTracker
    if (!wt) return null
    const sb = this.bot.schematicBuilder
    let best = null
    let bestD = Infinity
    for (let r = 1; r <= 3; r++) {
      for (let dx = -r; dx <= r; dx++) {
        for (let dz = -r; dz <= r; dz++) {
          if (Math.max(Math.abs(dx), Math.abs(dz)) !== r) continue
          for (const dy of [0, 1, -1, 2]) {
            const sx = t.x + dx
            const sy = t.y + dy
            const sz = t.z + dz
            const floor = wt.getBlock(sx, sy - 1, sz)
            const feet = wt.getBlock(sx, sy, sz)
            const head = wt.getBlock(sx, sy + 1, sz)
            if (!floor || !floor.loaded || !floor.isSolid || isDangerBlock(floor.name)) continue
            if (!feet || !feet.loaded || feet.isSolid || isDangerBlock(feet.name)) continue
            if (!head || !head.loaded || head.isSolid || isDangerBlock(head.name)) continue
            const eye = { x: sx + 0.5, y: sy + 1.62, z: sz + 0.5 }
            const d = Math.hypot(eye.x - (t.x + 0.5), eye.y - (t.y + 0.5), eye.z - (t.z + 0.5))
            if (d > 3.55 || d >= bestD) continue
            if (sb && typeof sb._hasClearRayToPoint === 'function' &&
                !sb._hasClearRayToPoint(eye, t.x + 0.5, t.y + 0.5, t.z + 0.5, t, 3.9)) continue
            best = { x: sx, y: sy, z: sz }
            bestD = d
          }
        }
      }
    }
    return best
  }

  async _runLoop () {
    this._loopRunning = true
    console.log(`[QuarryMiner] Mulai gali area:`, this.area)

    try {
      if (!this.bot.worldTracker) throw new Error('worldTracker belum siap')

      let remaining = this._countSolid()
      const solidStart = remaining
      this.stats.solidStart = solidStart
      this.stats.totalBlocks = (this.area.maxX - this.area.minX + 1) * (this.area.maxY - this.area.minY + 1) * (this.area.maxZ - this.area.minZ + 1)
      this.stats.brokenCount = 0
      console.log(`[QuarryMiner] Blok padat awal: ${solidStart} dari ${this.stats.totalBlocks}`)

      let fail = 0
      let lastReport = 0

      while (remaining > 0) {
        if (this._abortRequested || this.state === 'idle') return
        if (!(await this._waitWhilePaused())) return

        if (this._freeSlots() < 2) {
          this.pause('inventory_full')
          this.emit('inventory_full', { free: this._freeSlots() })
          if (this.botEvents) this.botEvents.emit('quarry_inventory_full', { bot: this.bot })
          continue
        }

        const heldItem = await this._ensurePickaxeEquipped()
        if (!heldItem) {
          this.pause('no_pickaxe')
          this.emit('no_pickaxe')
          if (this.botEvents) this.botEvents.emit('quarry_no_pickaxe', { bot: this.bot })
          continue
        }
        const dur = getPickaxeDurability(heldItem)
        this.stats.lastDurability = dur
        if (dur.current > 0 && dur.current <= 80) {
          this.pause('low_durability')
          this.emit('low_durability', dur)
          if (this.botEvents) this.botEvents.emit('quarry_low_durability', { bot: this.bot, dur })
          continue
        }

        const targets = this._reachableTargets()
        let pick = targets.find(t => this._canHit(t))

        if (pick) {
          const danger = this.checkLavaDanger(pick)
          if (danger) {
            console.warn(`[QuarryMiner] Lava di (${danger.x}, ${danger.y}, ${danger.z})`)
            this.pause('lava')
            this.emit('lava_danger', danger)
            if (this.botEvents) this.botEvents.emit('quarry_lava_danger', { bot: this.bot, danger })
            continue
          }
          // cek void hanya di dasar area (di bawah minY), bukan di tiap layer
          const landing = this.checkLanding(pick, this.area.minY)
          if (!landing.ok) {
            console.warn(`[QuarryMiner] ${landing.reason} di (${pick.x}, ${this.area.minY - 1}, ${pick.z})`)
            this.pause('unsafe_floor')
            this.emit('unsafe_floor', landing)
            if (this.botEvents) this.botEvents.emit('quarry_unsafe_floor', { bot: this.bot, landing, y: pick.y })
            continue
          }

          this.currentSliceY = pick.y
          this._snapHeadToCardinal(pick.x, pick.z)
          await sleep(80)
          await this.bot.breakBlockAt(pick.x, pick.y, pick.z) // default param = sama seperti mode schematic
          await sleep(200)

          const after = this._block(pick.x, pick.y, pick.z)
          if (after && after.loaded && after.isAir) {
            fail = 0
            this.stats.brokenCount += 1
            this._confirmed = (this._confirmed || 0) + 1
            if (this._confirmed % 20 === 0) {
              remaining = this._countSolid()
              this.stats.brokenCount = solidStart - remaining
            }
          } else {
            fail++
            console.warn(`[QuarryMiner] Gagal pecah (${pick.x}, ${pick.y}, ${pick.z}) percobaan ${fail}`)
          }
        } else {
          // Tidak ada blok padat yang kelihatan. Kalau area benar-benar kosong -> selesai.
          remaining = this._countSolid()
          this.stats.brokenCount = solidStart - remaining
          if (remaining === 0) break
          // Geser ke pijakan lain; kalau lokal kosong, jalan mendekat ke blok padat terdekat
          let spot = targets[0] ? this._findAimSpot(targets[0]) : null
          if (!spot) {
            const near = this._nearestSolid()
            spot = near ? (this._findAimSpot(near) || this._findApproachSpot(near)) : null
          }
          if (spot) {
            await this.bot.walkToAsync(spot.x + 0.5, spot.y, spot.z + 0.5, { tolerance: 0.6, timeoutMs: 8000 })
          } else {
            const moved = await this._sinkOne()
            if (moved) { await sleep(400); continue }
            fail++
          }
          await sleep(120)
        }

        if (fail >= 6) {
          this.pause('break_failed')
          this.emit('break_failed', { pos: pick })
          if (this.botEvents) this.botEvents.emit('quarry_break_failed', { bot: this.bot, pos: pick, remaining })
          fail = 0
          continue
        }

        const reportEvery = 300
        if (this.stats.brokenCount - lastReport >= reportEvery || (Date.now() - (this._lastReportAt || 0)) > 600000) {
          this._lastReportAt = Date.now()
          lastReport = this.stats.brokenCount
          remaining = this._countSolid()
          const done = solidStart - remaining
          this.stats.brokenCount = done
          this.stats.percent = Math.min(100, Math.round((done / solidStart) * 100))
          this.emit('progress', { brokenCount: done, totalBlocks: solidStart, percent: this.stats.percent, durability: dur })
          if (this.botEvents) {
            this.botEvents.emit('quarry_progress', {
              bot: this.bot,
              brokenCount: done,
              totalBlocks: solidStart,
              percent: this.stats.percent,
              durability: dur,
              sliceY: this.currentSliceY,
              remaining
            })
          }
        }
      }

      this.state = 'completed'
      this.stats.percent = 100
      this.emit('completed', this.stats)
      if (this.botEvents) {
        this.botEvents.emit('quarry_completed', { bot: this.bot, stats: this.stats })
      }
    } finally {
      this._loopRunning = false
    }
  }
}

module.exports = {
  QuarryMiner,
  getPickaxeDurability
}
