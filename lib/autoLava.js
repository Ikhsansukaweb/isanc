'use strict'

const { EventEmitter } = require('events')

const EYE_HEIGHT = 1.62
const TAX_RATE = 0.02

// Registry lintas-bot untuk koordinasi fleet AutoLava:
// - Mencegah 2 bot ngumpul di titik bridge/lava yang sama (otomatis menyebar ke sektor berbeda)
// - Mencegah 2 bot berebut klik blok lava/bridge yang sama
const ACTIVE_AUTOLAVA_INSTANCES = new Set()
const CLAIMED_COORDS = new Map() // "kind:x,y,z" -> { botId, exp }

function yieldEventLoop () {
  return new Promise(resolve => setImmediate(resolve))
}

function claimCoord (kind, x, y, z, botId, ttlMs = 7000) {
  const now = Date.now()
  if (CLAIMED_COORDS.size > 400) {
    for (const [k, v] of CLAIMED_COORDS) {
      if (now >= v.exp) CLAIMED_COORDS.delete(k)
    }
  }
  CLAIMED_COORDS.set(`${kind}:${x},${y},${z}`, { botId, exp: now + ttlMs })
}

function isClaimedByPeer (kind, x, y, z, botId) {
  const rec = CLAIMED_COORDS.get(`${kind}:${x},${y},${z}`)
  if (!rec) return false
  if (Date.now() >= rec.exp) {
    CLAIMED_COORDS.delete(`${kind}:${x},${y},${z}`)
    return false
  }
  return rec.botId !== botId
}

function sleep (ms) {
  return new Promise(r => setTimeout(r, ms))
}

function dist3 (a, b) {
  return Math.hypot(a.x - b.x, a.y - b.y, a.z - b.z)
}

function stripColor (s) {
  return String(s || '').replace(/§[0-9a-fk-or]/gi, '').trim()
}

/**
 * Parse angka uang DonutSMP seperti "$ 10K each", "$ 11.6K", "3.5M", "$ 5,000", "250" -> Number.
 */
function parseMoneyText (text) {
  const clean = stripColor(text)
  const m = clean.match(/\$?\s*([\d.,]+)\s*([kmb])?\b/i)
  if (!m) return null
  let numStr = m[1]
  const suf = (m[2] || '').toLowerCase()
  if (suf) {
    numStr = numStr.replace(/,/g, '')
  } else {
    // Jika koma dipakai sebagai pemisah ribuan (mis. 5,000), hapus koma
    if (/^\d{1,3}(,\d{3})+(\.\d+)?$/.test(numStr)) {
      numStr = numStr.replace(/,/g, '')
    } else {
      numStr = numStr.replace(/,/g, '')
    }
  }
  const val = parseFloat(numStr)
  if (!Number.isFinite(val) || val < 0) return null
  if (suf === 'k') return val * 1e3
  if (suf === 'm') return val * 1e6
  if (suf === 'b') return val * 1e9
  return val
}

/**
 * Parse jumlah delivered dari lore seperti "30/100 Delivered", "1.5k/4k Delivered" -> { delivered, total }.
 */
function parseDeliveredLore (loreArr) {
  for (const raw of (loreArr || [])) {
    const clean = stripColor(raw)
    const m = clean.match(/([\d.,]+\s*[kmb]?)\s*\/\s*([\d.,]+\s*[kmb]?)\s*delivered/i)
    if (m) {
      const delivered = parseMoneyText(m[1])
      const total = parseMoneyText(m[2])
      if (delivered != null && total != null) {
        return { delivered: Math.round(delivered), total: Math.round(total) }
      }
    }
  }
  return null
}

/**
 * Parse harga per item dari lore order seperti "$ 5K each" atau "$ 1,200 each".
 */
function parseOrderEachPrice (loreArr) {
  for (const raw of (loreArr || [])) {
    const clean = stripColor(raw)
    if (/each/i.test(clean) || /^\$\s*[\d.,]+/.test(clean)) {
      const p = parseMoneyText(clean)
      if (p != null && p > 0) return p
    }
  }
  return null
}

/**
 * Pastikan slot adalah BUCKET kosong biasa ("bucket"), BUKAN lava_bucket / water_bucket / axolotl_bucket dll.
 */
function isPlainBucketSlot (simp) {
  if (!simp || !simp.name) return false
  const nm = String(simp.name).toLowerCase().replace(/^minecraft:/, '')
  if (nm !== 'bucket') return false
  const disp = stripColor(simp.displayName || '').toLowerCase()
  if (disp && /(lava|water|milk|axolotl|fish|salmon|cod|puffer|tadpole|powder|snow)/i.test(disp)) {
    return false
  }
  return true
}

function isLavaBucketSlot (simp) {
  if (!simp || !simp.name) return false
  const nm = String(simp.name).toLowerCase().replace(/^minecraft:/, '')
  return nm === 'lava_bucket'
}

function isBridgeBlockSlot (simp) {
  if (!simp || !simp.name) return false
  const nm = String(simp.name).toLowerCase().replace(/^minecraft:/, '')
  return /^(dirt|netherrack|cobblestone|cobbled_deepslate|stone|basalt|blackstone|deepslate|oak_planks)$/.test(nm)
}

function isDirtSlot (simp) {
  if (!simp || !simp.name) return false
  const nm = String(simp.name).toLowerCase().replace(/^minecraft:/, '')
  return nm === 'dirt'
}

function isGoldenCarrotSlot (simp) {
  if (!simp || !simp.name) return false
  const nm = String(simp.name).toLowerCase().replace(/^minecraft:/, '')
  return nm === 'golden_carrot'
}

/**
 * Pilih listing item termurah di /ah (prioritas 1 stack penuh = 64, atau >= 32) dari slot 0..44.
 * Mengembalikan daftar terurut (termurah dulu) agar bisa retry otomatis jika item #1 sudah dibeli orang lain.
 */
function findCheapestAhListings (items, targetItemName, maxPrice = 0, minStackCount = 1) {
  const target = String(targetItemName || '').toLowerCase().replace(/^minecraft:/, '')
  const matched = []
  for (const it of (items || [])) {
    if (!it || it.slot >= 45) continue
    const nm = String(it.name || '').toLowerCase().replace(/^minecraft:/, '')
    if (nm !== target) continue
    const cnt = Math.max(1, Number(it.count) || 1)
    if (cnt < minStackCount) continue
    let price = null
    for (const raw of (it.lore || [])) {
      const clean = stripColor(raw)
      if (/price|^\$/i.test(clean) && !/each/i.test(clean)) {
        const p = parseMoneyText(clean)
        if (p != null && p > 0) { price = p; break }
      }
    }
    if (price == null) {
      for (const raw of (it.lore || [])) {
        const p = parseMoneyText(raw)
        if (p != null && p > 0) { price = p; break }
      }
    }
    if (price == null || price <= 0) continue
    if (maxPrice > 0 && price > maxPrice) continue
    matched.push({ slot: it.slot, count: cnt, price, unitPrice: price / cnt, disp: it.displayName || target })
  }
  if (matched.length === 0) return []
  const fullStacks = matched.filter(x => x.count >= 64)
  const pool = fullStacks.length > 0 ? fullStacks : (matched.filter(x => x.count >= 32).length > 0 ? matched.filter(x => x.count >= 32) : matched)
  pool.sort((a, b) => a.unitPrice - b.unitPrice || a.price - b.price || b.count - a.count)
  return pool
}

function findCheapestDirtListing (items, maxPrice = 0) {
  const list = findCheapestAhListings(items, 'dirt', maxPrice)
  return list.length > 0 ? list[0] : null
}

function findCheapestFoodListing (items, maxPrice = 0) {
  const list = findCheapestAhListings(items, 'golden_carrot', maxPrice)
  return list.length > 0 ? list[0] : null
}

/**
 * Hitung jumlah bucket yang bisa di-order berdasarkan saldo + pajak 2% DonutSMP.
 * Total biaya = amount * pricePerBucket * (1 + taxRate) <= availableBalance.
 */
function calculateOrderAmount ({ balance, pricePerBucket, reserveBalance = 0, maxOrderAmount = 0, taxRate = TAX_RATE }) {
  const usable = Math.max(0, Number(balance || 0) - Math.max(0, Number(reserveBalance || 0)))
  const price = Math.max(1, Math.floor(Number(pricePerBucket || 0)))
  // Sedikit buffer $1 agar tidak gagal pembulatan tax server
  const rawMax = Math.floor(Math.max(0, usable - 1) / (price * (1 + taxRate)))
  let amount = rawMax
  if (maxOrderAmount > 0) amount = Math.min(amount, Math.floor(maxOrderAmount))
  return {
    amount: Math.max(0, amount),
    pricePerBucket: price,
    estimatedTotal: Math.ceil(Math.max(0, amount) * price * (1 + taxRate))
  }
}

/**
 * Hitung pembagian profit siklus AutoLava:
 * default 50% profit dikirim ke target Auto-Pay (memperhitungkan tax 2% /pay),
 * sisanya (modal awal + 50% profit) tetap di saldo bot sebagai modal siklus berikutnya.
 */
function calculateCycleProfitPayout ({
  balanceNow,
  cycleCapitalBefore = 0,
  cycleSellRevenue = 0,
  cycleDirtSpent = 0,
  profitPayPct = 50,
  taxRate = TAX_RATE
}) {
  const bal = Math.max(0, Number(balanceNow || 0))
  const pct = Math.max(0, Math.min(100, Number(profitPayPct) || 0))
  if (pct <= 0) {
    return { profit: 0, grossShare: 0, payAmount: 0, remainingCapital: Math.floor(bal) }
  }
  const rawProfit = cycleCapitalBefore > 0
    ? (bal - Number(cycleCapitalBefore))
    : Math.min(bal, Math.max(0, Number(cycleSellRevenue || 0) - Number(cycleDirtSpent || 0)))
  const profit = Math.max(0, Math.floor(rawProfit))
  const grossShare = Math.floor(profit * (pct / 100))
  const payAmount = grossShare > 1 ? Math.floor((grossShare - 1) / (1 + taxRate)) : 0
  const deducted = payAmount > 0 ? Math.ceil(payAmount * (1 + taxRate)) : 0
  const remainingCapital = Math.max(0, Math.floor(bal - deducted))
  return { profit, grossShare, payAmount, deducted, remainingCapital }
}

function isDangerBlockName (name) {
  if (!name) return false
  const clean = String(name).toLowerCase().replace(/^minecraft:/, '')
  return /^(flowing_)?lava$|fire|soul_fire|magma|cactus|sweet_berry_bush|wither_rose/.test(clean)
}

class AutoLava extends EventEmitter {
  constructor (bot, botEvents) {
    super()
    this.bot = bot
    this.botEvents = botEvents

    this.state = 'idle' // idle | checking_balance | checking_price | creating_order | waiting_delivery | collecting_buckets | finding_lava | scooping_lava | rtping | selling_lava | error
    this.statusText = 'Idle'
    this._running = false
    this._runGen = 0

    this.config = {
      priceMarkupPct: 5, // default +5% di atas harga bucket biasa termahal orang lain agar order kita #1
      priceOffset: 0, // opsional tambahan flat ($) setelah markup %
      maxPricePerBucket: 0, // 0 = ikut harga pasar (+5%); >0 = batas maksimum harga per bucket
      fallbackPrice: 2500, // dipakai jika tidak ada order bucket sama sekali di market
      maxOrderAmount: 0, // 0 = habiskan saldo (minus reserve & tax 2%); >0 = batasi jumlah per order
      reserveBalance: 0, // saldo minimum yang tidak dipakai order
      collectHalfInventory: true, // ambil maksimal setengah inventory slot buat empty bucket, sisanya buat lava_bucket
      scanRadius: 96, // radius scan lautan lava (0 = otomatis ikut full renderDistance hingga 128 blok)
      rtpCommand: '/rtp nether',
      deliveryWaitTimeoutSec: 600, // maksimal tunggu delivery sebelum cek ulang
      minOrderAmount: 1,
      enableAutoBridge: true, // otomatis bikin jembatan/jalan pakai dirt untuk menjangkau lautan lava
      autoBuyDirt: true, // otomatis beli 1 stack dirt termurah di /ah dirt jika blok bridge habis
      minBridgeBlocks: 8, // batas minimum blok bridge sebelum beli lagi di /ah dirt
      maxDirtStackPrice: 50000, // batas harga aman 1 stack dirt di /ah dirt (0 = tanpa batas)
      autoBuyFood: true, // otomatis beli 1 stack golden_carrot termurah di /ah golden carrot + auto eat
      minFoodCount: 8, // batas minimum golden carrot sebelum beli stack baru
      maxFoodStackPrice: 120000, // batas harga aman 1 stack golden carrot (0 = tanpa batas)
      scoopGapMs: 260, // jeda cepat antar sedot lava (ms)
      autoPayHalfProfit: true, // kirim setengah (50%) hasil profit ke Auto-Pay, sisanya jadi modal AutoLava lagi
      profitPayPct: 50, // persen profit bersih yang dikirim ke target Auto-Pay (default 50%)
      profitPayTarget: '' // kosong = otomatis ikut bot.autoPayTarget (mis. Sannbets)
    }

    this.stats = {
      balance: 0,
      lastMarketBucketPrice: 0,
      orderPrice: 0,
      orderedAmount: 0,
      deliveredCount: 0,
      ordersPlaced: 0,
      bucketsCollected: 0,
      lavaScooped: 0,
      lavaSold: 0,
      rtpCount: 0,
      blocksBridged: 0,
      dirtStacksBought: 0,
      foodStacksBought: 0,
      cyclesCompleted: 0,
      cycleCapitalBefore: 0,
      cycleSellRevenue: 0,
      cycleDirtSpent: 0,
      lastCycleProfit: 0,
      totalProfitPaid: 0,
      startedAt: 0
    }

    this._pendingOrderConfirm = null
    this._pendingRtpCooldownSec = 0
    this._failedLavaCoords = new Map() // "x,y,z" -> expiryTimestamp
    this._failedBridgeCoords = new Map() // "x,y,z" -> expiryTimestamp
    this._orderActive = false
    this._lastDeliveryChatAt = 0
    this._lastHealthCheck = 20
    this._bridgeStepsThisArea = 0
    this._consecutiveWalkFails = 0
    this._consecutiveStuckCycles = 0
    this._walkHopsWithoutScoop = 0
    this._flatDownhillHops = 0
    this._consecutiveIgnoredRtps = 0
    this._lastProgressAt = 0
    this._lastProgressPos = null
    this._lastProgressSig = ''
    this._lastRtpAt = 0
  }

  configure (opts = {}) {
    if (opts.priceMarkupPct != null) this.config.priceMarkupPct = Math.max(0, Math.min(200, Number(opts.priceMarkupPct) || 0))
    if (opts.priceOffset != null) this.config.priceOffset = Math.max(0, Math.floor(Number(opts.priceOffset) || 0))
    if (opts.maxPricePerBucket != null) this.config.maxPricePerBucket = Math.max(0, Math.floor(Number(opts.maxPricePerBucket) || 0))
    if (opts.fallbackPrice != null) this.config.fallbackPrice = Math.max(1, Math.floor(Number(opts.fallbackPrice) || 2500))
    if (opts.maxOrderAmount != null) this.config.maxOrderAmount = Math.max(0, Math.floor(Number(opts.maxOrderAmount) || 0))
    if (opts.reserveBalance != null) this.config.reserveBalance = Math.max(0, Math.floor(Number(opts.reserveBalance) || 0))
    if (opts.collectHalfInventory != null) this.config.collectHalfInventory = Boolean(opts.collectHalfInventory)
    if (opts.scanRadius != null) this.config.scanRadius = Math.max(0, Math.min(160, Math.floor(Number(opts.scanRadius) || 0)))
    if (opts.rtpCommand && String(opts.rtpCommand).trim()) {
      let cmd = String(opts.rtpCommand).trim()
      if (!cmd.startsWith('/')) cmd = '/' + cmd
      this.config.rtpCommand = cmd
    }
    if (opts.deliveryWaitTimeoutSec != null) {
      this.config.deliveryWaitTimeoutSec = Math.max(30, Math.min(3600, Math.floor(Number(opts.deliveryWaitTimeoutSec) || 600)))
    }
    if (opts.enableAutoBridge != null) this.config.enableAutoBridge = Boolean(opts.enableAutoBridge)
    if (opts.autoBuyDirt != null) this.config.autoBuyDirt = Boolean(opts.autoBuyDirt)
    if (opts.minBridgeBlocks != null) this.config.minBridgeBlocks = Math.max(1, Math.min(64, Math.floor(Number(opts.minBridgeBlocks) || 8)))
    if (opts.maxDirtStackPrice != null) this.config.maxDirtStackPrice = Math.max(0, Math.floor(Number(opts.maxDirtStackPrice) || 0))
    if (opts.autoBuyFood != null) this.config.autoBuyFood = Boolean(opts.autoBuyFood)
    if (opts.minFoodCount != null) this.config.minFoodCount = Math.max(1, Math.min(64, Math.floor(Number(opts.minFoodCount) || 8)))
    if (opts.maxFoodStackPrice != null) this.config.maxFoodStackPrice = Math.max(0, Math.floor(Number(opts.maxFoodStackPrice) || 0))
    if (opts.scoopGapMs != null) this.config.scoopGapMs = Math.max(160, Math.min(2000, Math.floor(Number(opts.scoopGapMs) || 260)))
    if (opts.autoPayHalfProfit != null) this.config.autoPayHalfProfit = Boolean(opts.autoPayHalfProfit)
    if (opts.profitPayPct != null) this.config.profitPayPct = Math.max(0, Math.min(100, Number(opts.profitPayPct) || 0))
    if (opts.profitPayTarget != null) this.config.profitPayTarget = String(opts.profitPayTarget).trim()
    return this.getSummary()
  }

  getSummary () {
    const inv = this._inspectInventory()
    return {
      running: this._running,
      state: this.state,
      statusText: this.statusText,
      config: { ...this.config },
      stats: { ...this.stats },
      inventory: {
        emptyBuckets: inv.emptyBuckets,
        emptyBucketSlots: inv.emptyBucketSlots,
        lavaBuckets: inv.lavaBuckets,
        bridgeBlocks: inv.bridgeBlocks,
        foodCount: inv.foodCount,
        freeSlots: inv.freeSlots
      }
    }
  }

  _setState (state, statusText) {
    this.state = state
    this.statusText = statusText || state
    this.emit('status', this.getSummary())
  }

  _log (msg) {
    this.bot.pushChat({ system: true, message: `[AutoLava] ${msg}` })
  }

  onServerChat (cleanMsg) {
    if (!cleanMsg) return
    const text = stripColor(cleanMsg)

    // 1) "Players delivered you 30" atau "Players delivered you 1.5k"
    const delMatch = text.match(/players?\s+delivered\s+you\s+([\d.,]+\s*[kmb]?)/i)
    if (delMatch) {
      const qty = parseMoneyText(delMatch[1])
      if (qty != null && qty > 0) {
        this.stats.deliveredCount += Math.round(qty)
        this._lastDeliveryChatAt = Date.now()
        if (this._running) {
          this._setState(
            this.state,
            `Order terisi +${Math.round(qty)} (${this.stats.deliveredCount}/${this.stats.orderedAmount || '?'})`
          )
        }
      }
      return
    }

    // 2) "You ordered 30 Buckets"
    if (/you\s+ordered\s+/i.test(text)) {
      if (this._pendingOrderConfirm) {
        this._pendingOrderConfirm({ ok: true, message: text })
        this._pendingOrderConfirm = null
      }
      return
    }

    // 3) "You don't have enough money to place this order" / "You don't have enough money for this"
    if (/don'?t\s+have\s+enough\s+money/i.test(text)) {
      this._lastAhError = 'no_money'
      if (this._pendingOrderConfirm) {
        this._pendingOrderConfirm({ ok: false, noMoney: true, message: text })
        this._pendingOrderConfirm = null
      }
      return
    }

    if (/already\s+bought|no\s+longer\s+available/i.test(text)) {
      this._lastAhError = 'already_bought'
      return
    }

    // 4) RTP cooldown: "You must wait 12 seconds..." / "Cooldown: 8s"
    const cdMatch = text.match(/(?:wait|cooldown)[^\d]*(\d+)\s*(?:s|sec|second)/i)
    if (cdMatch && /rtp|teleport|cooldown|wait/i.test(text)) {
      const sec = Math.max(1, Math.min(120, parseInt(cdMatch[1], 10) || 5))
      this._pendingRtpCooldownSec = sec
      return
    }

    // 5) Hasil uang masuk dari /sell lava DonutSMP (mis. "$ 200K", "$ 188K") saat AutoLava menjual lava
    if (this._running && /^\$\s*[\d,.]+\s*[kmb]?$/i.test(text) && (this.state === 'selling_lava' || (Date.now() - (this._lastLavaSellAt || 0) <= 10000))) {
      const earned = parseMoneyText(text)
      if (earned != null && earned > 0) {
        this.stats.cycleSellRevenue += earned
      }
    }
  }

  start (opts = null) {
    if (opts && typeof opts === 'object') this.configure(opts)
    if (this._running) return this.getSummary()
    if (!this.bot.client || this.bot.status !== 'spawned') {
      throw new Error('Bot belum terhubung / spawned.')
    }

    this._running = true
    ACTIVE_AUTOLAVA_INSTANCES.add(this)
    const gen = ++this._runGen
    this.stats.startedAt = Date.now()
    this._failedLavaCoords.clear()
    this._failedBridgeCoords.clear()
    this._bridgeStepsThisArea = 0
    this._consecutiveWalkFails = 0
    this._consecutiveStuckCycles = 0
    this._walkHopsWithoutScoop = 0
    this._flatDownhillHops = 0
    this._consecutiveIgnoredRtps = 0
    this._lastProgressAt = Date.now()
    this._lastProgressPos = this.bot.position ? { ...this.bot.position } : null
    this._lastProgressSig = ''
    this._lastHealthCheck = this.bot.health || 20
    this._setState('checking_balance', 'Memulai siklus AutoLava...')
    this._log('AutoLava dimulai!')

    this._runMainLoop(gen).catch(err => {
      if (this._runGen !== gen) return
      this._running = false
      this._setState('error', `Error: ${err.message}`)
      this._log(`Berhenti karena error: ${err.message}`)
    })
    return this.getSummary()
  }

  stop (reason = 'Dihentikan pengguna') {
    this._runGen++
    const wasRunning = this._running
    this._running = false
    ACTIVE_AUTOLAVA_INSTANCES.delete(this)
    this._pendingOrderConfirm = null
    if (this.bot) {
      this.bot.moveState.sneak = false
      try { this.bot.cancelGoto() } catch (_) {}
    }
    this._setState('idle', reason)
    if (wasRunning) this._log(reason)
    return this.getSummary()
  }

  _isAlive (gen) {
    return this._running && this._runGen === gen && this.bot && this.bot.client && this.bot.status === 'spawned'
  }

  _inspectInventory () {
    let emptyBuckets = 0
    let emptyBucketSlots = 0
    let lavaBuckets = 0
    let bridgeBlocks = 0
    let foodCount = 0
    let freeSlots = 0
    const bucketSlotIndices = []
    const lavaSlotIndices = []
    const bridgeSlotIndices = []

    for (let i = 0; i < 36; i++) {
      const raw = this.bot.inventory[i]
      const simp = this.bot._simplifySlot(raw)
      if (!simp) {
        freeSlots++
      } else if (isPlainBucketSlot(simp)) {
        emptyBuckets += (simp.count || 1)
        emptyBucketSlots++
        bucketSlotIndices.push(i)
      } else if (isLavaBucketSlot(simp)) {
        lavaBuckets += (simp.count || 1)
        lavaSlotIndices.push(i)
      } else if (isBridgeBlockSlot(simp)) {
        bridgeBlocks += (simp.count || 1)
        bridgeSlotIndices.push(i)
      } else if (isGoldenCarrotSlot(simp)) {
        foodCount += (simp.count || 1)
      }
    }
    return { emptyBuckets, emptyBucketSlots, lavaBuckets, bridgeBlocks, foodCount, freeSlots, bucketSlotIndices, lavaSlotIndices, bridgeSlotIndices }
  }

  _getContainerSimplified () {
    if (!this.bot.container?.open || !Array.isArray(this.bot.container.slots)) return []
    const out = []
    for (let i = 0; i < this.bot.container.slots.length; i++) {
      const simp = this.bot._simplifySlot(this.bot.container.slots[i])
      if (simp) out.push({ slot: i, ...simp })
    }
    return out
  }

  _containerFingerprint () {
    const items = this._getContainerSimplified()
    return items.slice(0, 20).map(x => `${x.slot}:${x.name}:${x.count}:${x.displayName || ''}:${(x.lore || [])[0] || ''}`).join('|')
  }

  async _waitContainerChange (prevFp, gen, timeoutMs = 8000) {
    const deadline = Date.now() + timeoutMs
    while (this._isAlive(gen) && Date.now() < deadline) {
      if (this.bot.container?.open) {
        const cur = this._containerFingerprint()
        if (cur && cur !== prevFp) {
          await sleep(220)
          return true
        }
      }
      await sleep(160)
    }
    return false
  }

  async _waitContainerOpen (gen, timeoutMs = 10000) {
    const deadline = Date.now() + timeoutMs
    while (this._isAlive(gen) && Date.now() < deadline) {
      if (this.bot.container?.open && this.bot.container.slots?.length > 0) {
        await sleep(320)
        return true
      }
      await sleep(150)
    }
    return false
  }

  async _waitSignOpen (gen, timeoutMs = 8000) {
    const deadline = Date.now() + timeoutMs
    while (this._isAlive(gen) && Date.now() < deadline) {
      if (this.bot.signEditor?.open) {
        await sleep(180)
        return true
      }
      await sleep(120)
    }
    return false
  }

  async _clickAndWaitChange (slotIdx, gen, timeoutMs = 8000) {
    const prevFp = this._containerFingerprint()
    this.bot.clickContainerSlot(slotIdx)
    return this._waitContainerChange(prevFp, gen, timeoutMs)
  }

  async _closeContainerSafe () {
    if (this.bot.signEditor?.open) {
      try { this.bot.cancelSign() } catch (_) {}
      await sleep(250)
    }
    if (this.bot.container?.open) {
      try { await this.bot.closeContainerAsync() } catch (_) {
        try { this.bot.closeContainer() } catch (_) {}
      }
      await sleep(300)
    }
  }

  // =====================================================================
  // PHASE 1: Cek harga bucket biasa di /order buckets (scan halaman next)
  // =====================================================================
  async _checkMarketBucketPrice (gen) {
    this._setState('checking_price', 'Cek harga bucket biasa di /order buckets...')
    await this._closeContainerSafe()
    await this.bot._waitCommandCooldown(1800)
    if (!this._isAlive(gen)) return null

    this.bot.chatSend('/order buckets')
    if (!await this._waitContainerOpen(gen, 12000)) {
      this._log('Gagal membuka /order buckets, coba pakai harga fallback.')
      return this.config.fallbackPrice
    }

    let highestPrice = 0
    const maxPages = 15
    for (let page = 1; page <= maxPages; page++) {
      if (!this._isAlive(gen)) return null
      const items = this._getContainerSimplified()
      // Hanya scan slot item order (0..44)
      for (const it of items) {
        if (it.slot >= 45) continue
        if (!isPlainBucketSlot(it)) continue
        const p = parseOrderEachPrice(it.lore)
        if (p != null && p > highestPrice) {
          highestPrice = p
        }
      }

      if (highestPrice > 0) {
        this._log(`Harga bucket biasa termahal di halaman ${page}: $${highestPrice.toLocaleString('id-ID')}/item`)
        break
      }

      const nextBtn = items.find(x => x.slot >= 45 && (/next/i.test(stripColor(x.displayName)) || x.slot === 53))
      if (!nextBtn) break

      this._setState('checking_price', `Bucket biasa belum ada di hal ${page}, buka halaman ${page + 1}...`)
      const changed = await this._clickAndWaitChange(nextBtn.slot, gen, 7000)
      if (!changed) break
      await sleep(250)
    }

    const marketPrice = highestPrice > 0 ? highestPrice : this.config.fallbackPrice
    this.stats.lastMarketBucketPrice = marketPrice
    const markupPct = Math.max(0, Number(this.config.priceMarkupPct) || 0)
    let targetPrice = Math.max(1, Math.ceil(marketPrice * (1 + markupPct / 100)) + (this.config.priceOffset || 0))
    if (this.config.maxPricePerBucket > 0) {
      targetPrice = Math.min(targetPrice, this.config.maxPricePerBucket)
    }
    this._log(`Target harga order bucket: $${targetPrice.toLocaleString('id-ID')} (pasar $${marketPrice.toLocaleString('id-ID')} + ${markupPct}%${this.config.priceOffset ? ' +$' + this.config.priceOffset : ''})`)
    return targetPrice
  }

  // =====================================================================
  // PHASE 2: Buka Your Orders, cek apakah sudah ada order bucket,
  // atau buat New Order bucket dengan tax 2%
  // =====================================================================
  async _openYourOrders (gen, fromCurrentOrderMenu = false) {
    if (!fromCurrentOrderMenu || !this.bot.container?.open) {
      await this._closeContainerSafe()
      await this.bot._waitCommandCooldown(1800)
      if (!this._isAlive(gen)) return false
      this.bot.chatSend('/order')
      if (!await this._waitContainerOpen(gen, 12000)) return false
    }

    const items = this._getContainerSimplified()
    const yourOrdersBtn = items.find(x => x.slot >= 45 && /your order/i.test(stripColor(x.displayName))) ||
      items.find(x => x.slot === 51 && x.name === 'chest')
    if (!yourOrdersBtn) {
      // Mungkin sudah di dalam Your Orders
      if (items.some(x => x.slot < 45 && /new order/i.test(stripColor(x.displayName)))) return true
      return false
    }
    const changed = await this._clickAndWaitChange(yourOrdersBtn.slot, gen, 8000)
    await sleep(300)
    return changed || this.bot.container?.open
  }

  _findExistingBucketOrderSlot () {
    const items = this._getContainerSimplified()
    for (const it of items) {
      if (it.slot >= 45) continue
      if (isPlainBucketSlot(it)) {
        const del = parseDeliveredLore(it.lore)
        return { ...it, deliveredInfo: del }
      }
    }
    return null
  }

  async _createBucketOrder (gen, balance, pricePerBucket) {
    // Sisakan uang saku minimal $50K untuk beli dirt & golden carrot di /ah kalau saldo besar (> $150K)
    const autoPocket = (this.config.autoBuyDirt || this.config.autoBuyFood) && balance > 150000 ? 50000 : 0
    const effectiveReserve = Math.max(this.config.reserveBalance || 0, autoPocket)
    const calc = calculateOrderAmount({
      balance,
      pricePerBucket,
      reserveBalance: effectiveReserve,
      maxOrderAmount: this.config.maxOrderAmount,
      taxRate: TAX_RATE
    })

    if (calc.amount < this.config.minOrderAmount) {
      this._setState('checking_balance', `Saldo $${Math.floor(balance)} belum cukup untuk order bucket @ $${calc.pricePerBucket} (+2% tax).`)
      this._log(`Saldo $${Math.floor(balance).toLocaleString('id-ID')} kurang untuk order bucket @ $${calc.pricePerBucket.toLocaleString('id-ID')} (+2% tax).`)
      await this._closeContainerSafe()
      return false
    }

    this._setState('creating_order', `Membuat order ${calc.amount} Bucket @ $${calc.pricePerBucket} (+2% tax)...`)

    if (!await this._openYourOrders(gen, true)) {
      throw new Error('Gagal membuka menu Your Orders')
    }

    // Jika ternyata sudah ada order bucket aktif, jangan buat dobel
    const existing = this._findExistingBucketOrderSlot()
    if (existing) {
      this._log('Sudah ada order Bucket aktif di Your Orders, menggunakan order yang ada.')
      this._orderActive = true
      return true
    }

    const yoItems = this._getContainerSimplified()
    const newOrderBtn = yoItems.find(x => x.slot < 45 && /new order/i.test(stripColor(x.displayName)))
    if (!newOrderBtn) {
      throw new Error('Tidak ada slot New Order kosong di Your Orders')
    }

    // 1) Klik New Order
    if (!await this._clickAndWaitChange(newOrderBtn.slot, gen, 8000)) {
      throw new Error('Layar New Order tidak terbuka')
    }

    // 2) Klik Item (slot 12 / disp "Item")
    let cfgItems = this._getContainerSimplified()
    const itemBtn = cfgItems.find(x => /^item$/i.test(stripColor(x.displayName))) || cfgItems.find(x => x.slot === 12)
    if (!itemBtn) throw new Error('Tombol pilih Item tidak ditemukan')
    if (!await this._clickAndWaitChange(itemBtn.slot, gen, 8000)) {
      throw new Error('Layar pilih item tidak terbuka')
    }

    // 3) Klik Search (oak_sign) -> tulis "bucket"
    const selItems = this._getContainerSimplified()
    const searchBtn = selItems.find(x => x.slot >= 45 && (/search/i.test(stripColor(x.displayName)) || x.name === 'oak_sign'))
    if (!searchBtn) throw new Error('Tombol Search item tidak ditemukan')
    this.bot.clickContainerSlot(searchBtn.slot)
    if (!await this._waitSignOpen(gen, 8000)) {
      throw new Error('Sign Search item tidak terbuka')
    }
    this.bot.submitSign('bucket')
    if (!await this._waitContainerOpen(gen, 10000)) {
      throw new Error('Hasil pencarian bucket tidak muncul')
    }
    await sleep(300)

    // 4) Pilih item "bucket" biasa
    const srchItems = this._getContainerSimplified()
    const bucketChoice = srchItems.find(x => x.slot < 45 && isPlainBucketSlot(x))
    if (!bucketChoice) throw new Error('Item Bucket biasa tidak ditemukan di hasil search')
    if (!await this._clickAndWaitChange(bucketChoice.slot, gen, 8000)) {
      throw new Error('Gagal kembali ke layar New Order setelah memilih Bucket')
    }

    // 5) Set Amount & Price via Sign, lalu Confirm (retry 1x dengan amount sedikit lebih kecil jika kurang uang)
    let curAmount = calc.amount
    for (let attempt = 0; attempt < 2; attempt++) {
      if (!this._isAlive(gen)) return false

      cfgItems = this._getContainerSimplified()
      const amountBtn = cfgItems.find(x => /amount/i.test(stripColor(x.displayName))) || cfgItems.find(x => x.slot === 13)
      if (!amountBtn) throw new Error('Tombol Amount tidak ditemukan')
      this.bot.clickContainerSlot(amountBtn.slot)
      if (!await this._waitSignOpen(gen, 8000)) throw new Error('Sign Amount tidak terbuka')
      this.bot.submitSign(String(curAmount))
      if (!await this._waitContainerOpen(gen, 10000)) throw new Error('Container tidak kembali setelah isi Amount')
      await sleep(250)

      if (attempt === 0) {
        cfgItems = this._getContainerSimplified()
        const priceBtn = cfgItems.find(x => /price/i.test(stripColor(x.displayName))) || cfgItems.find(x => x.slot === 14)
        if (!priceBtn) throw new Error('Tombol Price tidak ditemukan')
        this.bot.clickContainerSlot(priceBtn.slot)
        if (!await this._waitSignOpen(gen, 8000)) throw new Error('Sign Price tidak terbuka')
        this.bot.submitSign(String(calc.pricePerBucket))
        if (!await this._waitContainerOpen(gen, 10000)) throw new Error('Container tidak kembali setelah isi Price')
        await sleep(250)
      }

      // 6) Klik Confirm
      cfgItems = this._getContainerSimplified()
      const confirmBtn = cfgItems.find(x => /confirm/i.test(stripColor(x.displayName))) ||
        cfgItems.find(x => x.name === 'lime_stained_glass_pane') ||
        cfgItems.find(x => x.slot === 16)
      if (!confirmBtn) throw new Error('Tombol Confirm order tidak ditemukan')

      const confirmPromise = new Promise(resolve => {
        const t = setTimeout(() => {
          this._pendingOrderConfirm = null
          resolve({ ok: true, assumed: true })
        }, 5000)
        this._pendingOrderConfirm = (res) => {
          clearTimeout(t)
          resolve(res)
        }
      })

      this.bot.clickContainerSlot(confirmBtn.slot)
      const res = await confirmPromise
      if (res.ok) {
        this.stats.orderPrice = calc.pricePerBucket
        this.stats.orderedAmount = curAmount
        this.stats.deliveredCount = 0
        this.stats.ordersPlaced++
        this._orderActive = true
        this._log(`Order dibuat: ${curAmount} Buckets @ $${calc.pricePerBucket.toLocaleString('id-ID')} (est. total $${calc.estimatedTotal.toLocaleString('id-ID')} incl. tax 2%).`)
        await this._closeContainerSafe()
        return true
      }

      if (res.noMoney && curAmount > 1) {
        curAmount = Math.max(1, Math.floor(curAmount * 0.96))
        this._log(`Saldo sedikit kurang saat confirm, coba ulang dengan amount ${curAmount}...`)
        await sleep(400)
        continue
      }
      throw new Error(res.message || 'Order ditolak server')
    }

    await this._closeContainerSafe()
    return false
  }

  // =====================================================================
  // PHASE 3: Tunggu order terisi (notif "Players delivered you X")
  // =====================================================================
  async _waitForOrderDelivery (gen) {
    this._setState(
      'waiting_delivery',
      `Menunggu order bucket terisi (${this.stats.deliveredCount}/${this.stats.orderedAmount || '?'})...`
    )
    const startAt = Date.now()
    const maxWaitMs = (this.config.deliveryWaitTimeoutSec || 600) * 1000
    let lastRecheckAt = Date.now()

    while (this._isAlive(gen)) {
      if (this.stats.orderedAmount > 0 && this.stats.deliveredCount >= this.stats.orderedAmount) {
        this._log(`Order penuh! (${this.stats.deliveredCount}/${this.stats.orderedAmount} delivered). Siap collect.`)
        return true
      }

      // Jika sudah ada delivery dan tidak ada notif baru selama 20 detik, atau timeout tercapai, cek di Your Orders!
      const idleAfterDelivery = this.stats.deliveredCount > 0 && (Date.now() - this._lastDeliveryChatAt > 20000)
      const periodicCheck = (Date.now() - lastRecheckAt > 45000)
      if (idleAfterDelivery || periodicCheck || (Date.now() - startAt >= maxWaitMs)) {
        lastRecheckAt = Date.now()
        const ok = await this._openYourOrders(gen, false)
        if (ok) {
          const existing = this._findExistingBucketOrderSlot()
          await this._closeContainerSafe()
          if (!existing) {
            this._orderActive = false
            return false
          }
          if (existing.deliveredInfo) {
            this.stats.deliveredCount = Math.max(this.stats.deliveredCount, existing.deliveredInfo.delivered)
            this.stats.orderedAmount = existing.deliveredInfo.total
            if (existing.deliveredInfo.delivered >= existing.deliveredInfo.total && existing.deliveredInfo.total > 0) {
              this._log(`Terverifikasi di Your Orders: ${existing.deliveredInfo.delivered}/${existing.deliveredInfo.total} Delivered!`)
              return true
            }
            // Jika sudah ada cukup banyak delivered (mis. >= 16) dan sudah lama menunggu, collect dulu sambil jalan!
            if (existing.deliveredInfo.delivered >= 16 && (Date.now() - startAt >= 60000)) {
              this._log(`Sudah terkumpul ${existing.deliveredInfo.delivered}/${existing.deliveredInfo.total}, collect dulu untuk mulai ambil lava!`)
              return true
            }
          }
        }
        if (Date.now() - startAt >= maxWaitMs) {
          return this.stats.deliveredCount > 0
        }
      }

      this._setState(
        'waiting_delivery',
        `Menunggu delivery bucket (${this.stats.deliveredCount}/${this.stats.orderedAmount || '?'})...`
      )
      await sleep(1500)
    }
    return false
  }

  // =====================================================================
  // PHASE 4: Collect bucket dari Your Orders (maksimal SETENGAH INVENTORY!)
  // =====================================================================
  async _collectBucketsFromOrder (gen) {
    this._setState('collecting_buckets', 'Membuka /order -> Your Orders -> Collect bucket...')
    if (!await this._openYourOrders(gen, false)) {
      await this._closeContainerSafe()
      return { collected: 0, orderRemaining: false }
    }

    const bucketOrder = this._findExistingBucketOrderSlot()
    if (!bucketOrder) {
      await this._closeContainerSafe()
      this._orderActive = false
      return { collected: 0, orderRemaining: false }
    }
    this._orderActive = true
    if (bucketOrder.deliveredInfo) {
      this.stats.deliveredCount = Math.max(this.stats.deliveredCount, bucketOrder.deliveredInfo.delivered)
      this.stats.orderedAmount = bucketOrder.deliveredInfo.total
    }

    // Tunggu sebentar jika DonutSMP baru reopen window Your Orders lalu klik order bucket kita (retry 2x jika ditolak saat transisi)
    await sleep(450)
    let openedDetail = await this._clickAndWaitChange(bucketOrder.slot, gen, 6000)
    if (!openedDetail && this._isAlive(gen)) {
      await sleep(600)
      if (this.bot.container?.open) {
        const retryOrder = this._findExistingBucketOrderSlot()
        if (retryOrder) {
          openedDetail = await this._clickAndWaitChange(retryOrder.slot, gen, 6000)
        }
      }
    }
    if (!openedDetail) {
      await this._closeContainerSafe()
      return { collected: 0, orderRemaining: true }
    }

    // Cari tombol Collect di layar detail order (biasanya slot 14 / chest / hopper / disp "Collect")
    const detailItems = this._getContainerSimplified()
    const collectBtn = detailItems.find(x => /collect|claim|drop/i.test(stripColor(x.displayName))) ||
      detailItems.find(x => x.slot === 14 && x.name !== 'red_stained_glass_pane') ||
      detailItems.find(x => x.name === 'chest' || x.name === 'hopper')

    if (!collectBtn) {
      await this._closeContainerSafe()
      return { collected: 0, orderRemaining: true }
    }

    if (!await this._clickAndWaitChange(collectBtn.slot, gen, 8000)) {
      await this._closeContainerSafe()
      return { collected: 0, orderRemaining: true }
    }

    // Di layar Collect: ambil bucket sampai maksimal SETENGAH INVENTORY (cadangkan slot untuk dirt & golden carrot!)
    const invBefore = this._inspectInventory()
    const reserveBridgeSlot = (this.config.enableAutoBridge && invBefore.bridgeBlocks === 0) ? 1 : 0
    const reserveFoodSlot = (this.config.autoBuyFood && invBefore.foodCount === 0) ? 1 : 0
    const usableSlots = Math.max(2, invBefore.freeSlots + invBefore.emptyBucketSlots - reserveBridgeSlot - reserveFoodSlot)
    const maxBucketSlots = this.config.collectHalfInventory
      ? Math.max(1, Math.floor(usableSlots / 2))
      : Math.max(1, usableSlots - 1)

    let collectedCount = 0
    let remainingInStorage = false

    for (let step = 0; step < 54; step++) {
      if (!this._isAlive(gen) || !this.bot.container?.open) break
      const invNow = this._inspectInventory()
      if (invNow.emptyBucketSlots >= maxBucketSlots || invNow.freeSlots <= Math.max(1, Math.floor(usableSlots / 2))) {
        remainingInStorage = this._getContainerSimplified().some(x => x.slot < 45 && isPlainBucketSlot(x))
        break
      }

      const storageItems = this._getContainerSimplified()
      const bSlot = storageItems.find(x => x.slot < 45 && isPlainBucketSlot(x))
      if (!bSlot) {
        remainingInStorage = false
        break
      }

      const prevBuckets = invNow.emptyBuckets
      this.bot.clickContainerSlot(bSlot.slot)
      // Tunggu inventory terupdate
      const wDeadline = Date.now() + 2500
      while (this._isAlive(gen) && Date.now() < wDeadline) {
        if (this._inspectInventory().emptyBuckets > prevBuckets) break
        await sleep(100)
      }
      const afterBuckets = this._inspectInventory().emptyBuckets
      if (afterBuckets > prevBuckets) {
        collectedCount += (afterBuckets - prevBuckets)
        this.stats.bucketsCollected += (afterBuckets - prevBuckets)
      } else {
        await sleep(200)
      }
      await sleep(140)
    }

    await this._closeContainerSafe()
    if (collectedCount > 0) {
      this._log(`Berhasil collect ${collectedCount} empty bucket (setengah inventory, sisanya kosong untuk lava).`)
    }
    return { collected: collectedCount, orderRemaining: remainingInStorage }
  }

  // =====================================================================
  // PHASE 5: Cari Lava Sumber di Nether secara AMAN + /rtp nether
  // =====================================================================
  _isSafeStandCell (x, y, z) {
    const wt = this.bot.worldTracker
    if (!wt) return false
    const floor = wt.getBlock(x, y - 1, z)
    const feet = wt.getBlock(x, y, z)
    const head = wt.getBlock(x, y + 1, z)
    if (!floor.loaded || !feet.loaded || !head.loaded) return false
    if (!floor.isSolid || isDangerBlockName(floor.name)) return false
    if (feet.isSolid || head.isSolid) return false
    if (isDangerBlockName(feet.name) || isDangerBlockName(head.name)) return false
    // WAJIB: tidak boleh ada lava/flowing_lava/api di 8 tetangga sejajar kaki (y)
    // maupun tepat di atasnya (y+1) agar lava flow mustahil mengalir ke kaki atau membakar hitbox bot!
    for (let dx = -1; dx <= 1; dx++) {
      for (let dz = -1; dz <= 1; dz++) {
        if (dx === 0 && dz === 0) continue
        const adjFeet = wt.getBlock(x + dx, y, z + dz)
        if (adjFeet.loaded && isDangerBlockName(adjFeet.name)) return false
        const adjHead = wt.getBlock(x + dx, y + 1, z + dz)
        if (adjHead.loaded && isDangerBlockName(adjHead.name)) return false
      }
    }
    return true
  }

  _countAdjacentHazards (x, y, z) {
    const wt = this.bot.worldTracker
    if (!wt) return 0
    let hazards = 0
    for (const [dx, dz] of [[1, 0], [-1, 0], [0, 1], [0, -1]]) {
      const b0 = wt.getBlock(x + dx, y, z + dz)
      const b1 = wt.getBlock(x + dx, y - 1, z + dz)
      if ((b0.loaded && isDangerBlockName(b0.name)) || (b1.loaded && isDangerBlockName(b1.name))) {
        hazards++
      }
    }
    return hazards
  }

  /**
   * Raycast 3D sederhana dari mata bot ke permukaan lava target untuk memastikan TIDAK kehalang blok solid
   * maupun blok lava lain di antara mata dan target (menghilangkan error "kehalang block"!).
   */
  _hasClearLineOfSight (eyeX, eyeY, eyeZ, tx, ty, tz, targetBlock) {
    const wt = this.bot.worldTracker
    if (!wt) return true
    const dx = tx - eyeX
    const dy = ty - eyeY
    const dz = tz - eyeZ
    const total = Math.hypot(dx, dy, dz)
    if (total < 0.2) return true
    const steps = Math.ceil(total / 0.25)
    for (let s = 1; s < steps; s++) {
      const frac = s / steps
      const px = Math.floor(eyeX + dx * frac)
      const py = Math.floor(eyeY + dy * frac)
      const pz = Math.floor(eyeZ + dz * frac)
      if (targetBlock && px === targetBlock.x && py === targetBlock.y && pz === targetBlock.z) {
        return true
      }
      const blk = wt.getBlock(px, py, pz)
      if (!blk.loaded) continue
      if (blk.isSolid) return false
    }
    return true
  }

  _findLavaFromStandCell (sx, sy, sz, eyeX, eyeY, eyeZ) {
    const wt = this.bot.worldTracker
    let best = null
    let bestDist = Infinity
    for (let dx = -3; dx <= 3; dx++) {
      for (let dz = -3; dz <= 3; dz++) {
        if (dx === 0 && dz === 0) continue
        const hDist = Math.hypot((sx + dx + 0.5) - eyeX, (sz + dz + 0.5) - eyeZ)
        // Reach diperketat (<= 3.35 horiz, <= 3.65 3D) agar tidak pernah kena error "posisi kejauhan"!
        if (hDist < 0.85 || hDist > 3.35) continue
        for (let dy = -3; dy <= -1; dy++) {
          const lx = sx + dx
          const ly = sy + dy
          const lz = sz + dz
          const eyeDist = Math.hypot((lx + 0.5) - eyeX, (ly + 0.85) - eyeY, (lz + 0.5) - eyeZ)
          if (eyeDist > 3.65 || eyeDist >= bestDist) continue
          const key = `${lx},${ly},${lz}`
          if (this._failedLavaCoords.has(key)) continue
          if (!wt.isLavaSource(lx, ly, lz)) continue
          // Pastikan di atas blok lava adalah udara bersih (bukan blok solid & bukan air terjun lava jatuh!)
          const above = wt.getBlock(lx, ly + 1, lz)
          if (above.loaded && (above.isSolid || /lava/i.test(String(above.name || '')))) continue
          // Pastikan garis pandang dari mata ke permukaan lava TIDAK kehalang blok solid!
          if (!this._hasClearLineOfSight(eyeX, eyeY, eyeZ, lx + 0.5, ly + 0.85, lz + 0.5, { x: lx, y: ly, z: lz })) continue
          bestDist = eyeDist
          best = { x: lx, y: ly, z: lz }
        }
      }
    }
    return best
  }

  _getPeerBots () {
    const peers = []
    for (const inst of ACTIVE_AUTOLAVA_INSTANCES) {
      if (inst === this || !inst._running) continue
      const p = inst.bot?.position
      if (!p) continue
      peers.push({ id: inst.bot.id, x: p.x, y: p.y, z: p.z })
    }
    return peers
  }

  /**
   * Penalti jarak agar bot yang berdekatan otomatis menyebar ke sisi/sektor lautan lava yang berbeda
   * (tidak saling menumpuk di 1 jembatan atau berebut blok lava yang sama).
   */
  _peerRepulsionPenalty (x, z, peers) {
    if (!peers || peers.length === 0) return 0
    let penalty = 0
    for (const pr of peers) {
      const d = Math.hypot(x - pr.x, z - pr.z)
      if (d < 6) penalty += 60 - d * 5
      else if (d < 16) penalty += (16 - d) * 2.4
      else if (d < 26) penalty += (26 - d) * 0.6
    }
    return penalty
  }

  /**
   * Cek apakah koordinat chunk (x,z) punya data di worldTracker (skip super cepat tanpa getBlock penuh).
   */
  _isChunkColumnLoaded (x, z) {
    const wt = this.bot.worldTracker
    if (!wt) return false
    if (wt.blockOverrides && wt.blockOverrides.size > 0 && wt.chunks.size === 0) return true
    const cx = Math.floor(x / 16)
    const cz = Math.floor(z / 16)
    return wt.chunks.has(`${cx},${cz}`)
  }

  _getEffectiveScanRadius () {
    const rdBlocks = Math.min(128, Math.max(48, (Number(this.bot.renderDistance) || 12) * 8))
    const cfg = Number(this.config.scanRadius)
    if (!Number.isFinite(cfg) || cfg <= 0) return rdBlocks
    return Math.max(24, Math.min(160, Math.max(cfg, Math.min(112, rdBlocks))))
  }

  /**
   * Scan SELURUH area ter-render secara ASYNC-CHUNKED (yield setiap ~8ms agar server HTTP & packet
   * TIDAK PERNAH freeze meski banyak bot aktif!).
   */
  async _findLavaOceanClusterAsync (gen = null) {
    const wt = this.bot.worldTracker
    const pos = this.bot.position
    if (!wt || !pos) return null

    const bx = Math.floor(pos.x)
    const by = Math.floor(pos.y - 1.5)
    const bz = Math.floor(pos.z)
    const radius = this._getEffectiveScanRadius()
    const radiusSq = radius * radius
    const step = radius > 64 ? 4 : 3
    const peers = this._getPeerBots()

    let awayDx = 0
    let awayDz = 0
    for (const pr of peers) {
      const pd = Math.hypot(pos.x - pr.x, pos.z - pr.z)
      if (pd < 22) {
        if (pd > 0.2) {
          awayDx += (pos.x - pr.x) / pd
          awayDz += (pos.z - pr.z) / pd
        } else {
          const h = String(this.bot.id || '').split('').reduce((a, c) => a + c.charCodeAt(0), 0)
          const ang = (h % 8) * (Math.PI / 4)
          awayDx += Math.cos(ang)
          awayDz += Math.sin(ang)
        }
      }
    }

    let best = null
    let bestScore = -Infinity
    let sliceStart = Date.now()

    for (let dx = -radius; dx <= radius; dx += step) {
      if (gen != null && !this._isAlive(gen)) return null
      if (Date.now() - sliceStart >= 8) {
        await yieldEventLoop()
        sliceStart = Date.now()
      }

      for (let dz = -radius; dz <= radius; dz += step) {
        const dSq = dx * dx + dz * dz
        if (dSq > radiusSq || dSq < 9) continue
        const lx = bx + dx
        const lz = bz + dz
        if (!this._isChunkColumnLoaded(lx, lz)) continue

        const yCandidates = []
        for (let dy = -6; dy <= 2; dy++) yCandidates.push(by + dy)
        if (by >= 20 && by <= 60) {
          if (!yCandidates.includes(31)) yCandidates.push(31)
          if (!yCandidates.includes(30)) yCandidates.push(30)
        }

        for (const ly of yCandidates) {
          if (!wt.isLavaSource(lx, ly, lz)) continue
          const above = wt.getBlock(lx, ly + 1, lz)
          if (above.loaded && (above.isSolid || /lava/i.test(String(above.name || '')))) continue

          let density = 1
          for (const [odx, odz] of [[2, 0], [-2, 0], [0, 2], [0, -2], [4, 0], [-4, 0], [0, 4], [0, -4]]) {
            if (wt.isLavaSource(lx + odx, ly, lz + odz)) density++
          }
          // Jangan kejar kolam kecil / tetesan lava di langit-langit Nether (Y > 36, density < 7) — fokus lautan lava Y=31!
          if (ly > 36 && density < 7) continue
          const hDist = Math.hypot(dx, dz)
          const yDiff = Math.abs(ly - (by - 1))
          const peerPen = this._peerRepulsionPenalty(lx, lz, peers)
          let spreadBonus = 0
          if ((awayDx !== 0 || awayDz !== 0) && hDist > 1) {
            spreadBonus = ((dx / hDist) * awayDx + (dz / hDist) * awayDz) * 18
          }
          const oceanBonus = (ly <= 34 && density >= 3) ? 40 : 0
          const score = density * 16 + oceanBonus - hDist * 0.75 - yDiff * 3.0 - peerPen + spreadBonus
          if (score > bestScore) {
            bestScore = score
            best = { x: lx, y: ly, z: lz, density, dist: hDist, yDiff }
          }
          break
        }
      }
    }
    return best
  }

  _findLavaOceanCluster () {
    const wt = this.bot.worldTracker
    const pos = this.bot.position
    if (!wt || !pos) return null
    const bx = Math.floor(pos.x)
    const by = Math.floor(pos.y - 1.5)
    const bz = Math.floor(pos.z)
    const radius = this._getEffectiveScanRadius()
    const radiusSq = radius * radius
    const step = radius > 64 ? 4 : 3
    let best = null
    let bestScore = -Infinity
    for (let dx = -radius; dx <= radius; dx += step) {
      for (let dz = -radius; dz <= radius; dz += step) {
        const dSq = dx * dx + dz * dz
        if (dSq > radiusSq || dSq < 9) continue
        const lx = bx + dx
        const lz = bz + dz
        if (!this._isChunkColumnLoaded(lx, lz)) continue
        const yCandidates = []
        for (let dy = -6; dy <= 2; dy++) yCandidates.push(by + dy)
        if (by >= 20 && by <= 60) {
          if (!yCandidates.includes(31)) yCandidates.push(31)
          if (!yCandidates.includes(30)) yCandidates.push(30)
        }
        for (const ly of yCandidates) {
          if (!wt.isLavaSource(lx, ly, lz)) continue
          const above = wt.getBlock(lx, ly + 1, lz)
          if (above.loaded && (above.isSolid || /lava/i.test(String(above.name || '')))) continue
          let density = 1
          for (const [odx, odz] of [[2, 0], [-2, 0], [0, 2], [0, -2], [4, 0], [-4, 0], [0, 4], [0, -4]]) {
            if (wt.isLavaSource(lx + odx, ly, lz + odz)) density++
          }
          if (ly > 36 && density < 7) continue
          const hDist = Math.hypot(dx, dz)
          const oceanBonus = (ly <= 34 && density >= 3) ? 40 : 0
          const score = density * 16 + oceanBonus - hDist * 0.75 - Math.abs(ly - (by - 1)) * 3.0
          if (score > bestScore) {
            bestScore = score
            best = { x: lx, y: ly, z: lz, density, dist: hDist }
          }
          break
        }
      }
    }
    return best
  }

  async _findReachableLavaTargetAsync (gen = null) {
    const wt = this.bot.worldTracker
    const pos = this.bot.position
    if (!wt || !pos) return null

    const now = Date.now()
    for (const [k, exp] of this._failedLavaCoords) {
      if (now >= exp) this._failedLavaCoords.delete(k)
    }

    const bx = Math.floor(pos.x)
    const by = Math.floor(pos.y - 1.5)
    const bz = Math.floor(pos.z)
    const walkRadius = Math.min(52, this._getEffectiveScanRadius())
    const radiusSq = walkRadius * walkRadius
    const peers = this._getPeerBots()

    if (this._isSafeStandCell(bx, by, bz)) {
      const immediateLava = this._findLavaFromStandCell(bx, by, bz, pos.x, pos.y, pos.z)
      if (immediateLava && !isClaimedByPeer('lava', immediateLava.x, immediateLava.y, immediateLava.z, this.bot.id)) {
        return {
          lava: immediateLava,
          stand: { x: bx, y: by, z: bz },
          walkDist: 0
        }
      }
    }

    const queue = [{ x: bx, y: by, z: bz, steps: 0 }]
    const visited = new Set([`${bx},${by},${bz}`])
    const dirs = [[1, 0], [-1, 0], [0, 1], [0, -1]]
    const maxNodes = 900
    let head = 0
    let sliceStart = Date.now()
    let bestCand = null
    let bestScore = Infinity

    while (head < queue.length && visited.size < maxNodes) {
      if (gen != null && !this._isAlive(gen)) return null
      if ((head & 63) === 0 && Date.now() - sliceStart >= 8) {
        await yieldEventLoop()
        sliceStart = Date.now()
      }

      const cur = queue[head++]
      if (cur.steps > 0) {
        if (bestCand && cur.steps > bestCand.walkDist + 6) break
        const hazards = this._countAdjacentHazards(cur.x, cur.y, cur.z)
        if (hazards < 4) {
          const lava = this._findLavaFromStandCell(
            cur.x, cur.y, cur.z,
            cur.x + 0.5, cur.y + EYE_HEIGHT, cur.z + 0.5
          )
          if (lava && !isClaimedByPeer('lava', lava.x, lava.y, lava.z, this.bot.id)) {
            const score = cur.steps + this._peerRepulsionPenalty(cur.x, cur.z, peers)
            if (score < bestScore) {
              bestScore = score
              bestCand = {
                lava,
                stand: { x: cur.x, y: cur.y, z: cur.z },
                walkDist: cur.steps
              }
              if (score <= 3) break
            }
          }
        }
      }

      if (cur.steps >= walkRadius) continue
      for (const [dx, dz] of dirs) {
        const nx = cur.x + dx
        const nz = cur.z + dz
        if ((nx - bx) * (nx - bx) + (nz - bz) * (nz - bz) > radiusSq) continue
        for (const dy of [0, 1, -1]) {
          const ny = cur.y + dy
          const nk = `${nx},${ny},${nz}`
          if (visited.has(nk)) continue
          if (!this._isSafeStandCell(nx, ny, nz)) continue
          if (dy === 1) {
            const ceil = wt.getBlock(cur.x, cur.y + 2, cur.z)
            if (ceil.loaded && ceil.isSolid) continue
          } else if (dy === -1) {
            const dropHead = wt.getBlock(nx, cur.y + 1, nz)
            if (dropHead.loaded && dropHead.isSolid) continue
          }
          visited.add(nk)
          queue.push({ x: nx, y: ny, z: nz, steps: cur.steps + 1 })
          break
        }
      }
    }

    return bestCand
  }

  _findReachableLavaTarget () {
    const wt = this.bot.worldTracker
    const pos = this.bot.position
    if (!wt || !pos) return null
    const now = Date.now()
    for (const [k, exp] of this._failedLavaCoords) {
      if (now >= exp) this._failedLavaCoords.delete(k)
    }
    const bx = Math.floor(pos.x)
    const by = Math.floor(pos.y - 1.5)
    const bz = Math.floor(pos.z)
    const walkRadius = Math.min(48, this._getEffectiveScanRadius())
    const radiusSq = walkRadius * walkRadius
    if (this._isSafeStandCell(bx, by, bz)) {
      const immediateLava = this._findLavaFromStandCell(bx, by, bz, pos.x, pos.y, pos.z)
      if (immediateLava) return { lava: immediateLava, stand: { x: bx, y: by, z: bz }, walkDist: 0 }
    }
    const queue = [{ x: bx, y: by, z: bz, steps: 0 }]
    const visited = new Set([`${bx},${by},${bz}`])
    const dirs = [[1, 0], [-1, 0], [0, 1], [0, -1]]
    let head = 0
    while (head < queue.length && visited.size < 600) {
      const cur = queue[head++]
      if (cur.steps > 0 && this._countAdjacentHazards(cur.x, cur.y, cur.z) < 4) {
        const lava = this._findLavaFromStandCell(cur.x, cur.y, cur.z, cur.x + 0.5, cur.y + EYE_HEIGHT, cur.z + 0.5)
        if (lava) return { lava, stand: { x: cur.x, y: cur.y, z: cur.z }, walkDist: cur.steps }
      }
      if (cur.steps >= walkRadius) continue
      for (const [dx, dz] of dirs) {
        const nx = cur.x + dx
        const nz = cur.z + dz
        if ((nx - bx) * (nx - bx) + (nz - bz) * (nz - bz) > radiusSq) continue
        for (const dy of [0, 1, -1]) {
          const ny = cur.y + dy
          const nk = `${nx},${ny},${nz}`
          if (visited.has(nk) || !this._isSafeStandCell(nx, ny, nz)) continue
          if (dy === 1) {
            const ceil = wt.getBlock(cur.x, cur.y + 2, cur.z)
            if (ceil.loaded && ceil.isSolid) continue
          }
          visited.add(nk)
          queue.push({ x: nx, y: ny, z: nz, steps: cur.steps + 1 })
          break
        }
      }
    }
    return null
  }

  async _ensureEmptyBucketInHotbar () {
    const cur = this.bot._simplifySlot(this.bot.inventory[this.bot.selectedHotbarSlot])
    if (isPlainBucketSlot(cur)) return true

    // Cari di hotbar 0..8 dulu
    for (let i = 0; i < 9; i++) {
      const simp = this.bot._simplifySlot(this.bot.inventory[i])
      if (isPlainBucketSlot(simp)) {
        this.bot.selectHotbarSlot(i)
        await sleep(120)
        return true
      }
    }

    // Jika ada di tas (9..35), swap ke hotbar slot 0
    for (let i = 9; i < 36; i++) {
      const simp = this.bot._simplifySlot(this.bot.inventory[i])
      if (isPlainBucketSlot(simp)) {
        this.bot.selectHotbarSlot(0)
        await sleep(100)
        this.bot.swapSlots(i, 0)
        await sleep(300)
        return true
      }
    }
    return false
  }

  async _ensureBridgeBlockInHotbar () {
    const cur = this.bot._simplifySlot(this.bot.inventory[this.bot.selectedHotbarSlot])
    if (isBridgeBlockSlot(cur)) return true

    for (const preferDirt of [true, false]) {
      for (let i = 0; i < 9; i++) {
        const simp = this.bot._simplifySlot(this.bot.inventory[i])
        if (preferDirt ? isDirtSlot(simp) : isBridgeBlockSlot(simp)) {
          this.bot.selectHotbarSlot(i)
          await sleep(120)
          return true
        }
      }
    }

    const dstHotbar = isPlainBucketSlot(this.bot._simplifySlot(this.bot.inventory[0])) ? 1 : 0
    for (const preferDirt of [true, false]) {
      for (let i = 9; i < 36; i++) {
        const simp = this.bot._simplifySlot(this.bot.inventory[i])
        if (preferDirt ? isDirtSlot(simp) : isBridgeBlockSlot(simp)) {
          this.bot.selectHotbarSlot(dstHotbar)
          await sleep(100)
          this.bot.swapSlots(i, dstHotbar)
          await sleep(300)
          return true
        }
      }
    }
    return false
  }

  // =====================================================================
  // AUTO-BUY STACK TERMURAH DARI /ah (DIPAKAI UNTUK DIRT & GOLDEN CARROT)
  // =====================================================================
  async _buyCheapestStackFromAh (gen, { command, itemName, label, maxPrice, stateName, countGetter, onBought }) {
    this._setState(stateName, `Membeli 1 stack ${label} termurah di ${command}...`)
    this.bot.cancelGoto()
    this.bot.moveState.sneak = false
    await this._closeContainerSafe()

    // Jika slot kosong habis atau uang mungkin mepet dan ada lava_bucket, jual lava dulu biar ada duit & slot!
    const invPre = this._inspectInventory()
    if (invPre.freeSlots === 0 && invPre.lavaBuckets > 0) {
      await this._sellLavaBuckets(gen)
      if (!this._isAlive(gen)) return false
    }

    for (let round = 0; round < 2; round++) {
      await this.bot._waitCommandCooldown(1800)
      if (!this._isAlive(gen)) return false

      const beforeCount = countGetter()
      let ahOpened = false
      for (let openTry = 0; openTry < 2; openTry++) {
        if (!this._isAlive(gen)) return false
        this.bot.chatSend(command)
        if (await this._waitContainerOpen(gen, 12000)) {
          ahOpened = true
          break
        }
        if (openTry === 0) {
          this._log(`Retrying ${command}...`)
          await sleep(2200)
        }
      }
      if (!ahOpened) {
        this._log(`Gagal membuka ${command}.`)
        return false
      }

      // Pastikan Sort diatur ke Lowest Price — HANYA klik tombol yang lore-nya memuat "Lowest Price"!
      for (let clickTry = 0; clickTry < 5; clickTry++) {
        if (!this._isAlive(gen) || !this.bot.container?.open) break
        const items = this._getContainerSimplified()
        const sortBtn = items.find(x =>
          x.slot >= 45 &&
          Array.isArray(x.lore) &&
          x.lore.some(l => /lowest\s*price/i.test(stripColor(l)))
        )
        if (!sortBtn) break
        const loreList = sortBtn.lore
        const isLowestActive = loreList.some(line => /lowest\s*price/i.test(stripColor(line)) && (/§[a-z0-9]|▪|»|✔/i.test(String(line))))
        if (isLowestActive) break
        const hasAnyMarker = loreList.some(line => /§[a-z0-9]|▪|»|✔/i.test(String(line)))
        if (!hasAnyMarker && clickTry >= 1) break
        await this._clickAndWaitChange(sortBtn.slot, gen, 5000)
        await sleep(300)
        if (!this.bot.container?.open) break
      }

      if (!this.bot.container?.open) {
        await this._closeContainerSafe()
        return false
      }

      // Cari stack minimal 32-64; jika halaman 1 cuma berisi eceran x1, otomatis klik Next page hingga 6 halaman!
      let listings = []
      const preferredMinCount = 32
      for (let page = 1; page <= 6; page++) {
        if (!this._isAlive(gen) || !this.bot.container?.open) break
        const pageItems = this._getContainerSimplified()
        const stackMatches = findCheapestAhListings(pageItems, itemName, maxPrice, preferredMinCount)
        if (stackMatches.length > 0) {
          listings = stackMatches
          break
        }
        const nextBtn = pageItems.find(x => x.slot >= 45 && (/next/i.test(stripColor(x.displayName)) || x.slot === 53))
        if (!nextBtn) {
          // Halaman terakhir tetap tidak ada stack >=32 -> fallback ke stack terbesar minimal 8
          listings = findCheapestAhListings(pageItems, itemName, maxPrice, 8)
          break
        }
        const movedPage = await this._clickAndWaitChange(nextBtn.slot, gen, 5000)
        if (!movedPage) break
        await sleep(220)
      }
      if (listings.length === 0) {
        this._log(`Tidak ditemukan stack ${label} (>=8) yang sesuai di ${command}.`)
        await this._closeContainerSafe()
        return false
      }

      // Coba listing termurah #1 (kalau keduluan dibeli orang, round ke-2 ambil yang baru!)
      const picked = listings[Math.min(round, listings.length - 1)]
      this._lastAhError = null
      this._log(`Membeli ${label} x${picked.count} termurah di ${command} (harga $${Math.floor(picked.price).toLocaleString('id-ID')})...`)
      const changed = await this._clickAndWaitChange(picked.slot, gen, 7000)
      await sleep(300)

      if (changed && this.bot.container?.open) {
        const confItems = this._getContainerSimplified()
        const confirmBtn = confItems.find(x => /confirm|buy|purchase/i.test(stripColor(x.displayName))) ||
          confItems.find(x => x.name === 'lime_stained_glass_pane')
        if (confirmBtn) {
          this.bot.clickContainerSlot(confirmBtn.slot)
          const buyDeadline = Date.now() + 2500
          while (this._isAlive(gen) && Date.now() < buyDeadline) {
            if (countGetter() > beforeCount || this._lastAhError) break
            await sleep(120)
          }
        }
      }

      await this._closeContainerSafe()
      const afterCount = countGetter()
      if (afterCount > beforeCount) {
        if (onBought) onBought(afterCount - beforeCount, picked.price)
        this._log(`Berhasil beli +${afterCount - beforeCount} ${label} dari ${command}!`)
        return true
      }

      // Jika gagal karena kurang uang dan punya lava_bucket, jual lava dulu lalu retry!
      if (this._lastAhError === 'no_money' && this._inspectInventory().lavaBuckets > 0) {
        this._log(`Saldo kurang saat beli ${label}, menjual lava di tas dulu lalu coba lagi...`)
        await this._sellLavaBuckets(gen)
        continue
      }
      if (this._lastAhError === 'already_bought') {
        this._log(`Listing ${label} keduluan dibeli orang, coba listing termurah berikutnya...`)
        continue
      }
      break
    }
    return false
  }

  async _buyCheapestDirtFromAh (gen) {
    return this._buyCheapestStackFromAh(gen, {
      command: '/ah dirt',
      itemName: 'dirt',
      label: 'Dirt',
      maxPrice: this.config.maxDirtStackPrice,
      stateName: 'buying_dirt',
      countGetter: () => this._inspectInventory().bridgeBlocks,
      onBought: (_delta, price) => {
        this.stats.dirtStacksBought++
        this.stats.cycleDirtSpent += price
      }
    })
  }

  async _buyCheapestGoldenCarrotFromAh (gen) {
    return this._buyCheapestStackFromAh(gen, {
      command: '/ah golden carrot',
      itemName: 'golden_carrot',
      label: 'Golden Carrot',
      maxPrice: this.config.maxFoodStackPrice,
      stateName: 'buying_food',
      countGetter: () => this._inspectInventory().foodCount,
      onBought: (_delta, price) => {
        this.stats.foodStacksBought++
        this.stats.cycleDirtSpent += price // ikut dihitung sebagai biaya operasional siklus
      }
    })
  }

  // =====================================================================
  // AUTO-BRIDGE SERPENTINE / BOLAK-BALIK HABISIN LAUTAN LAVA (ASYNC-CHUNKED)
  // =====================================================================
  async _findBridgeCandidatesAsync (targetOcean = null, maxResults = 4, gen = null) {
    const wt = this.bot.worldTracker
    const pos = this.bot.position
    if (!wt || !pos) return []

    const now = Date.now()
    for (const [k, exp] of this._failedBridgeCoords) {
      if (now >= exp) this._failedBridgeCoords.delete(k)
    }

    const nearestLava = targetOcean || await this._findLavaOceanClusterAsync(gen)
    if (!nearestLava) return []

    const bx = Math.floor(pos.x)
    const by = Math.floor(pos.y - 1.5)
    const bz = Math.floor(pos.z)
    const searchRad = Math.min(56, this._getEffectiveScanRadius())
    const radiusSq = searchRad * searchRad
    const peers = this._getPeerBots()

    const queue = [{ x: bx, y: by, z: bz, steps: 0 }]
    const visited = new Set([`${bx},${by},${bz}`])
    const cardinals = [
      { dx: 0, dz: -1, face: 2, clickPos: { x: 0.5, y: 0.85, z: 0.0 } },
      { dx: 0, dz: 1, face: 3, clickPos: { x: 0.5, y: 0.85, z: 1.0 } },
      { dx: -1, dz: 0, face: 4, clickPos: { x: 0.0, y: 0.85, z: 0.5 } },
      { dx: 1, dz: 0, face: 5, clickPos: { x: 1.0, y: 0.85, z: 0.5 } }
    ]
    let head = 0
    const found = []
    const seenPlaceKeys = new Set()
    let sliceStart = Date.now()

    while (head < queue.length && visited.size < 900) {
      if (gen != null && !this._isAlive(gen)) return []
      if ((head & 63) === 0 && Date.now() - sliceStart >= 8) {
        await yieldEventLoop()
        sliceStart = Date.now()
      }

      const cur = queue[head++]
      const curDistToLava = Math.hypot(cur.x - nearestLava.x, cur.z - nearestLava.z)
      // Hanya bridge jika tinggi jembatan <= 3 blok di atas lava (mis. Y=32..34 untuk laut Y=31),
      // JANGAN pernah bikin jembatan tinggi di langit (Y=35..37) yang tidak bisa menyedot lava!
      if (cur.y - nearestLava.y <= 3) {
        for (const dir of cardinals) {
          const nx = cur.x + dir.dx
          const nz = cur.z + dir.dz
          const placeY = cur.y - 1
          const bKey = `${nx},${placeY},${nz}`
          if (this._failedBridgeCoords.has(bKey) || seenPlaceKeys.has(bKey)) continue
          if (isClaimedByPeer('bridge', nx, placeY, nz, this.bot.id)) continue

          const placeBlk = wt.getBlock(nx, placeY, nz)
          const feetBlk = wt.getBlock(nx, cur.y, nz)
          const headBlk = wt.getBlock(nx, cur.y + 1, nz)
          if (!placeBlk.loaded || placeBlk.isSolid) continue
          if (!feetBlk.loaded || feetBlk.isSolid || isDangerBlockName(feetBlk.name)) continue
          if (!headBlk.loaded || headBlk.isSolid || isDangerBlockName(headBlk.name)) continue

          let sideFeetLava = false
          for (let adx = -1; adx <= 1 && !sideFeetLava; adx++) {
            for (let adz = -1; adz <= 1; adz++) {
              const adj = wt.getBlock(nx + adx, cur.y, nz + adz)
              if (adj.loaded && isDangerBlockName(adj.name)) { sideFeetLava = true; break }
            }
          }
          if (sideFeetLava) continue

          const nextDistToLava = Math.hypot(nx - nearestLava.x, nz - nearestLava.z)
          const belowPlace = wt.getBlock(nx, placeY - 1, nz)
          const overLava = (placeBlk.name === 'lava' || (belowPlace.loaded && /lava/i.test(String(belowPlace.name || ''))))
          if (nextDistToLava >= curDistToLava - 0.1 && !overLava) continue

          const refFloor = wt.getBlock(cur.x, cur.y - 1, cur.z)
          if (!refFloor.loaded || !refFloor.isSolid || isDangerBlockName(refFloor.name)) continue

          seenPlaceKeys.add(bKey)
          const peerPen = this._peerRepulsionPenalty(nx, nz, peers)
          const score = cur.steps * 0.35 + nextDistToLava + peerPen
          found.push({
            stand: { x: cur.x, y: cur.y, z: cur.z },
            refBlock: { x: cur.x, y: cur.y - 1, z: cur.z },
            placePos: { x: nx, y: placeY, z: nz },
            stepAfter: { x: nx, y: cur.y, z: nz },
            dx: dir.dx,
            dz: dir.dz,
            face: dir.face,
            clickPos: dir.clickPos,
            walkDist: cur.steps,
            nearestLava,
            score
          })
        }
      }

      if (cur.steps >= 44) continue
      for (const dir of cardinals) {
        const nx = cur.x + dir.dx
        const nz = cur.z + dir.dz
        if ((nx - bx) * (nx - bx) + (nz - bz) * (nz - bz) > radiusSq) continue
        for (const dy of [0, 1, -1]) {
          const ny = cur.y + dy
          const nk = `${nx},${ny},${nz}`
          if (visited.has(nk)) continue
          if (!this._isSafeStandCell(nx, ny, nz)) continue
          if (dy === 1) {
            const ceil = wt.getBlock(cur.x, cur.y + 2, cur.z)
            if (ceil.loaded && ceil.isSolid) continue
          } else if (dy === -1) {
            const dropHead = wt.getBlock(nx, cur.y + 1, nz)
            if (dropHead.loaded && dropHead.isSolid) continue
          }
          visited.add(nk)
          queue.push({ x: nx, y: ny, z: nz, steps: cur.steps + 1 })
          break
        }
      }
    }

    found.sort((a, b) => a.score - b.score)
    return found.slice(0, maxResults)
  }

  _findBridgeCandidate (targetOcean = null) {
    const wt = this.bot.worldTracker
    const pos = this.bot.position
    if (!wt || !pos) return null
    const nearestLava = targetOcean || this._findLavaOceanCluster()
    if (!nearestLava) return null
    const bx = Math.floor(pos.x)
    const by = Math.floor(pos.y - 1.5)
    const bz = Math.floor(pos.z)
    const cardinals = [
      { dx: 0, dz: -1, face: 2, clickPos: { x: 0.5, y: 0.85, z: 0.0 } },
      { dx: 0, dz: 1, face: 3, clickPos: { x: 0.5, y: 0.85, z: 1.0 } },
      { dx: -1, dz: 0, face: 4, clickPos: { x: 0.0, y: 0.85, z: 0.5 } },
      { dx: 1, dz: 0, face: 5, clickPos: { x: 1.0, y: 0.85, z: 0.5 } }
    ]
    const queue = [{ x: bx, y: by, z: bz, steps: 0 }]
    const visited = new Set([`${bx},${by},${bz}`])
    let head = 0
    let best = null
    let bestScore = Infinity
    while (head < queue.length && visited.size < 350) {
      const cur = queue[head++]
      const curDistToLava = Math.hypot(cur.x - nearestLava.x, cur.z - nearestLava.z)
      for (const dir of cardinals) {
        const nx = cur.x + dir.dx
        const nz = cur.z + dir.dz
        const placeY = cur.y - 1
        const placeBlk = wt.getBlock(nx, placeY, nz)
        const feetBlk = wt.getBlock(nx, cur.y, nz)
        const headBlk = wt.getBlock(nx, cur.y + 1, nz)
        if (!placeBlk.loaded || placeBlk.isSolid) continue
        if (!feetBlk.loaded || feetBlk.isSolid || isDangerBlockName(feetBlk.name)) continue
        if (!headBlk.loaded || headBlk.isSolid || isDangerBlockName(headBlk.name)) continue
        const nextDistToLava = Math.hypot(nx - nearestLava.x, nz - nearestLava.z)
        const belowPlace = wt.getBlock(nx, placeY - 1, nz)
        const overLava = (placeBlk.name === 'lava' || (belowPlace.loaded && /lava/i.test(String(belowPlace.name || ''))))
        if (nextDistToLava >= curDistToLava - 0.1 && !overLava) continue
        const refFloor = wt.getBlock(cur.x, cur.y - 1, cur.z)
        if (!refFloor.loaded || !refFloor.isSolid || isDangerBlockName(refFloor.name)) continue
        const score = cur.steps * 0.45 + nextDistToLava
        if (score < bestScore) {
          bestScore = score
          best = {
            stand: { x: cur.x, y: cur.y, z: cur.z },
            refBlock: { x: cur.x, y: cur.y - 1, z: cur.z },
            placePos: { x: nx, y: placeY, z: nz },
            stepAfter: { x: nx, y: cur.y, z: nz },
            dx: dir.dx,
            dz: dir.dz,
            face: dir.face,
            clickPos: dir.clickPos,
            walkDist: cur.steps,
            nearestLava
          }
        }
      }
      if (cur.steps >= 20) continue
      for (const dir of cardinals) {
        const nx = cur.x + dir.dx
        const nz = cur.z + dir.dz
        for (const dy of [0, 1, -1]) {
          const ny = cur.y + dy
          const nk = `${nx},${ny},${nz}`
          if (visited.has(nk) || !this._isSafeStandCell(nx, ny, nz)) continue
          visited.add(nk)
          queue.push({ x: nx, y: ny, z: nz, steps: cur.steps + 1 })
          break
        }
      }
    }
    return best
  }

  async _walkCloserToLavaOcean (ocean, gen) {
    const wt = this.bot.worldTracker
    const pos = this.bot.position
    if (!wt || !pos || !ocean) return false

    const bx = Math.floor(pos.x)
    const by = Math.floor(pos.y - 1.5)
    const bz = Math.floor(pos.z)
    const targetY = ocean.y + 1
    const curHDist = Math.hypot(bx - ocean.x, bz - ocean.z)
    const curDist3 = Math.hypot(bx - ocean.x, (by - targetY) * 2.5, bz - ocean.z)
    const needDownhill = (by - targetY) >= 4
    if (!needDownhill && curDist3 <= 6) return false

    const queue = [{ x: bx, y: by, z: bz, steps: 0 }]
    const visited = new Set([`${bx},${by},${bz}`])
    // Urutkan arah BFS agar selalu memprioritaskan langkah menuju arah lautan lava dulu
    const toOceanX = ocean.x - bx
    const toOceanZ = ocean.z - bz
    const dirs = [[1, 0], [-1, 0], [0, 1], [0, -1]].sort((a, b) => {
      const da = a[0] * toOceanX + a[1] * toOceanZ
      const db = b[0] * toOceanX + b[1] * toOceanZ
      return db - da
    })
    const peers = this._getPeerBots()
    let head = 0
    let bestDownhill = null
    let bestDownhillScore = curDist3 - 2.0
    let bestFlatCloser = null
    let bestFlatScore = curHDist - 6.0
    let sliceStart = Date.now()

    while (head < queue.length && visited.size < 1400) {
      if (!this._isAlive(gen)) return false
      if ((head & 63) === 0 && Date.now() - sliceStart >= 8) {
        await yieldEventLoop()
        sliceStart = Date.now()
      }

      const cur = queue[head++]
      if (cur.steps >= 2) {
        const d3 = Math.hypot(cur.x - ocean.x, (cur.y - targetY) * 2.5, cur.z - ocean.z)
        const hDist = Math.hypot(cur.x - ocean.x, cur.z - ocean.z)
        const pPen = this._peerRepulsionPenalty(cur.x, cur.z, peers) * 0.4
        if (!needDownhill || cur.y < by) {
          const score = d3 + pPen
          if (score < bestDownhillScore) {
            bestDownhillScore = score
            bestDownhill = cur
          }
        } else if (needDownhill && cur.y <= by + 1 && (this._flatDownhillHops || 0) < 2) {
          // Jika bot di atas dataran tinggi (mis. Y=48) & lereng turun berjarak 20-35 blok,
          // izinkan maksimal 2 hop datar yang BENAR-BENAR mendekat secara horizontal (>6 blok) untuk mencapai bibir lereng!
          const flatScore = hDist + pPen
          if (flatScore < bestFlatScore) {
            bestFlatScore = flatScore
            bestFlatCloser = cur
          }
        }
      }
      if (cur.steps >= 32) continue
      for (const [dx, dz] of dirs) {
        const nx = cur.x + dx
        const nz = cur.z + dz
        for (const dy of [-2, -1, 0, 1]) {
          const ny = cur.y + dy
          const nk = `${nx},${ny},${nz}`
          if (visited.has(nk)) continue
          if (!this._isSafeStandCell(nx, ny, nz)) continue
          if (dy === 1) {
            const ceil = wt.getBlock(cur.x, cur.y + 2, cur.z)
            if (ceil.loaded && ceil.isSolid) continue
          } else if (dy < 0) {
            let blockedDrop = false
            for (let cy = ny + 2; cy <= cur.y + 1; cy++) {
              const blk = wt.getBlock(nx, cy, nz)
              if (blk.loaded && (blk.isSolid || isDangerBlockName(blk.name))) { blockedDrop = true; break }
            }
            if (blockedDrop) continue
          }
          visited.add(nk)
          queue.push({ x: nx, y: ny, z: nz, steps: cur.steps + 1 })
          break
        }
      }
    }

    const bestWalk = bestDownhill || bestFlatCloser
    if (!bestWalk) return false
    const isFlatHop = Boolean(needDownhill && !bestDownhill && bestFlatCloser)
    const dispDist = Math.round(isFlatHop ? bestFlatScore : bestDownhillScore)
    this._setState('finding_lava', `Berjalan menuju lautan lava (${ocean.x}, ${ocean.y}, ${ocean.z}) [Y:${by}->${bestWalk.y}, jarak ${dispDist} blok]...`)
    this.bot.moveState.sneak = false
    const arrived = await this.bot.walkToAsync(
      bestWalk.x + 0.5,
      bestWalk.y,
      bestWalk.z + 0.5,
      { tolerance: 0.45, timeoutMs: 16000 }
    )
    if (!this._isAlive(gen)) return false
    if (await this._checkEmergencyHazard(gen)) return false
    const moved = Math.hypot(this.bot.position.x - pos.x, this.bot.position.y - pos.y, this.bot.position.z - pos.z)
    if (arrived || moved >= 2.0) {
      if (isFlatHop) this._flatDownhillHops = (this._flatDownhillHops || 0) + 1
      else if (bestWalk.y < by) this._flatDownhillHops = 0
      return true
    }
    return false
  }

  async _tryAutoBridgeTowardLava (gen, targetOcean = null) {
    if (!this.config.enableAutoBridge) return false
    if (this._bridgeStepsThisArea >= 32) return false

    const candidates = await this._findBridgeCandidatesAsync(targetOcean, 4, gen)
    if (candidates.length === 0) return false

    let inv = this._inspectInventory()
    if (inv.bridgeBlocks < this.config.minBridgeBlocks && this.config.autoBuyDirt) {
      if (inv.freeSlots <= 1 && inv.lavaBuckets > 0) {
        await this._sellLavaBuckets(gen)
        if (!this._isAlive(gen)) return false
      }
      await this._buyCheapestDirtFromAh(gen)
      if (!this._isAlive(gen)) return false
      inv = this._inspectInventory()
    }
    if (inv.bridgeBlocks <= 0) return false

    for (const cand of candidates) {
      if (!this._isAlive(gen)) return false
      claimCoord('bridge', cand.placePos.x, cand.placePos.y, cand.placePos.z, this.bot.id, 8000)

      if (cand.walkDist > 0) {
        this._setState('bridging', `Menuju tepi (${cand.stand.x}, ${cand.stand.y}, ${cand.stand.z}) untuk bridge ke lautan lava...`)
        this.bot.moveState.sneak = false
        const arrived = await this.bot.walkToAsync(
          cand.stand.x + 0.5,
          cand.stand.y,
          cand.stand.z + 0.5,
          { tolerance: 0.45, timeoutMs: 15000 }
        )
        if (!this._isAlive(gen)) return false
        if (await this._checkEmergencyHazard(gen)) return false
        if (!arrived) {
          this._failedBridgeCoords.set(`${cand.placePos.x},${cand.placePos.y},${cand.placePos.z}`, Date.now() + 60000)
          continue
        }
      }

      if (!await this._ensureBridgeBlockInHotbar()) return false

      this._setState('bridging', `Menaruh blok bridge di (${cand.placePos.x}, ${cand.placePos.y}, ${cand.placePos.z})...`)
      this.bot.moveState.sneak = true
      const edgeX = cand.stand.x + 0.5 + (cand.dx || 0) * 0.54
      const edgeZ = cand.stand.z + 0.5 + (cand.dz || 0) * 0.54
      await this.bot.walkToAsync(edgeX, cand.stand.y, edgeZ, { direct: true, tolerance: 0.12, timeoutMs: 2200 })
      if (!this._isAlive(gen)) { this.bot.moveState.sneak = false; return false }

      const ok = await this.bot.placeBlockAt(
        cand.refBlock,
        cand.face,
        cand.clickPos,
        this.bot.selectedHotbarSlot,
        1600
      )
      await sleep(220)

      const placedNow = this.bot.worldTracker?.getBlock(cand.placePos.x, cand.placePos.y, cand.placePos.z)
      if (ok || (placedNow && placedNow.loaded && placedNow.isSolid)) {
        this.stats.blocksBridged++
        this._bridgeStepsThisArea++
        this._consecutiveStuckCycles = 0
        await this.bot.walkToAsync(
          cand.stepAfter.x + 0.5,
          cand.stepAfter.y,
          cand.stepAfter.z + 0.5,
          { tolerance: 0.4, timeoutMs: 5000 }
        )
        this.bot.moveState.sneak = false
        return true
      }

      this.bot.moveState.sneak = false
      this._failedBridgeCoords.set(`${cand.placePos.x},${cand.placePos.y},${cand.placePos.z}`, Date.now() + 60000)
    }

    return false
  }

  async _scoopLavaAt (lavaPos, gen) {
    if (!this._isAlive(gen)) return false
    if (!await this._ensureEmptyBucketInHotbar()) return false

    const pos = this.bot.position
    if (pos) {
      const realDist = Math.hypot((lavaPos.x + 0.5) - pos.x, (lavaPos.y + 0.85) - pos.y, (lavaPos.z + 0.5) - pos.z)
      if (realDist > 3.85) {
        console.log(`[AutoLava scoopSkip] bot=${this.bot.config.username} tooFar dist=${realDist.toFixed(2)} lava=(${lavaPos.x},${lavaPos.y},${lavaPos.z})`)
        return false
      }
      if (!this._hasClearLineOfSight(pos.x, pos.y, pos.z, lavaPos.x + 0.5, lavaPos.y + 0.85, lavaPos.z + 0.5, lavaPos)) {
        console.log(`[AutoLava scoopSkip] bot=${this.bot.config.username} blockedLOS dist=${realDist.toFixed(2)} lava=(${lavaPos.x},${lavaPos.y},${lavaPos.z})`)
        return false
      }
    }

    const beforeEmpty = this._inspectInventory().emptyBuckets
    if (beforeEmpty <= 0) return false

    const gapMs = Math.max(160, Number(this.config.scoopGapMs) || 260)
    let ok = false
    if (typeof this.bot.scoopFluidAt === 'function' && (this._consecutiveScoopFails || 0) < 2) {
      ok = await this.bot.scoopFluidAt(lavaPos, this.bot.selectedHotbarSlot, 650, gapMs)
    }
    if (!ok && this._isAlive(gen) && (this._consecutiveScoopFails || 0) >= 2) {
      // Fallback ke placeBlockAt (1850ms gap, terbukti di DonutSMP) jika fast scoop gagal 2x berturut-turut
      const invBeforeFb = this._inspectInventory()
      await this.bot.placeBlockAt({ x: lavaPos.x, y: lavaPos.y, z: lavaPos.z }, 1, { x: 0.5, y: 0.85, z: 0.5 }, this.bot.selectedHotbarSlot, 1200, { allowFluidTarget: true })
      const invAfterFb = this._inspectInventory()
      ok = (invAfterFb.lavaBuckets > invBeforeFb.lavaBuckets || invAfterFb.emptyBuckets < invBeforeFb.emptyBuckets)
      if (ok) console.log(`[AutoLava scoopFallback OK] bot=${this.bot.config.username} pos=(${lavaPos.x},${lavaPos.y},${lavaPos.z})`)
    }

    if (ok) {
      this.stats.lavaScooped++
      this._consecutiveScoopFails = 0
      this._bridgeStepsThisArea = 0 // reset counter karena bridge masih produktif dapat lava!
      this._walkHopsWithoutScoop = 0
      this._flatDownhillHops = 0
      return true
    }
    this._consecutiveScoopFails = (this._consecutiveScoopFails || 0) + 1
    return false
  }

  async _checkEmergencyHazard (gen) {
    if (this.bot.health != null && this.bot.health <= 0) {
      this._setState('waiting_respawn', 'Bot mati (HP 0), menunggu respawn...')
      this.bot.cancelGoto()
      this.bot.moveState.sneak = false
      const deadSince = Date.now()
      while (this._isAlive(gen) && (this.bot.health == null || this.bot.health <= 0)) {
        if (Date.now() - deadSince > 20000) {
          this.stop('Berhenti otomatis karena bot mati (HP 0)')
          return true
        }
        await sleep(500)
      }
      this._lastHealthCheck = this.bot.health || 20
      return true
    }

    const pos = this.bot.position
    const wt = this.bot.worldTracker
    if (!pos || !wt) return false
    const bx = Math.floor(pos.x)
    // Pakai Math.round(pos.y - EYE_HEIGHT) agar saat berdiri di atas soul_sand (tinggi 0.875) di tepi lautan Y=31
    // TIDAK salah terbaca Y=31 lalu kabur /rtp nether padahal bot aman di daratan tepi laut!
    const by = Math.round(pos.y - EYE_HEIGHT)
    const bz = Math.floor(pos.z)
    const feet = wt.getBlock(bx, by, bz)
    const standingInLava = feet.loaded && isDangerBlockName(feet.name)
    const hpNow = this.bot.health != null ? this.bot.health : 20
    const prevHp = this._lastHealthCheck || 20
    this._lastHealthCheck = hpNow
    // Hanya emergency RTP jika:
    // 1) Kaki bot BENAR-BENAR masuk ke dalam blok lava/api (bukan sekadar berdiri aman di tepi lautan lava!), ATAU
    // 2) HP kritis (<= 10) dan terus berkurang (kalau cuma fall damage 1-2 HP di HP 16-18 jangan kabur dari lautan lava!)
    const criticalDamage = (hpNow <= 10 && hpNow < prevHp)

    if (standingInLava || criticalDamage) {
      this._log(`BAHAYA: ${standingInLava ? 'kaki masuk lava/api' : `HP kritis (${Math.round(hpNow)}/20)`}! Menghindar dengan /rtp nether...`)
      this.bot.cancelGoto()
      this.bot.moveState.sneak = false
      await this._doRtpNether(gen, true)
      return true
    }
    return false
  }

  /**
   * Pastikan subchunk sekitar bot (termasuk subY=1 tempat lautan lava Nether Y=31!) benar-benar
   * sudah diminta SETELAH level_chunk tiba dan sudah ter-decode sebelum bot memindai / memutuskan RTP!
   */
  async _ensureLavaSubChunksLoaded (gen, maxWaitMs = 4500) {
    const wt = this.bot.worldTracker
    const pos = this.bot.position
    if (!wt || !pos) return 0
    // Mode unit-test offline tanpa client jaringan tidak perlu menunggu paket subchunk
    if (!wt._client && !wt.usesSubChunkRequests) return 25

    const px = Math.floor(pos.x)
    const py = Math.floor(pos.y)
    const pz = Math.floor(pos.z)
    const pcx = px >> 4
    const pcz = pz >> 4
    const r = Math.min(96, this._getEffectiveScanRadius())
    const minY = 16 // WAJIB sertakan subY=1 (Y=16..31) tempat lautan lava Nether berada!
    const maxY = Math.max(py + 16, 64)

    const countDecodedOceanChunks = () => {
      let cols = 0
      let decodedLavaLayer = 0
      for (let dcx = -3; dcx <= 3; dcx++) {
        for (let dcz = -3; dcz <= 3; dcz++) {
          const col = wt.chunks.get(`${pcx + dcx},${pcz + dcz}`)
          if (!col) continue
          cols++
          // subY = 1 adalah Y=16..31 (permukaan lautan lava Y=31!)
          if (col.has(1)) decodedLavaLayer++
        }
      }
      return { cols, decodedLavaLayer }
    }

    const startAt = Date.now()
    let lastReqAt = 0
    while (this._isAlive(gen) && (Date.now() - startAt) < maxWaitMs) {
      const { cols, decodedLavaLayer } = countDecodedOceanChunks()
      if (decodedLavaLayer >= 14) return decodedLavaLayer
      // Kirim subchunk_request berkala begitu kolom level_chunk baru mulai berdatangan
      // Prioritaskan lapisan lautan lava (Y=16..31) DULU agar server segera mengirimnya!
      if (cols > 0 && wt.usesSubChunkRequests && Date.now() - lastReqAt >= 550) {
        lastReqAt = Date.now()
        wt.requestAreaSubChunks(px - r, 16, pz - r, px + r, 31, pz + r)
        wt.requestAreaSubChunks(px - Math.min(r, 64), minY, pz - Math.min(r, 64), px + Math.min(r, 64), maxY, pz + Math.min(r, 64))
      }
      await sleep(250)
    }
    return countDecodedOceanChunks().decodedLavaLayer
  }

  async _doRtpNether (gen, forceEmergency = false) {
    // Jeda ringan 8 detik agar tidak spam perintah, tapi tetap cepat cari lautan lava baru jika lokasi kosong
    const sinceRtp = Date.now() - (this._lastRtpAt || 0)
    if (!forceEmergency && sinceRtp < 8000) {
      await sleep(Math.min(2500, 8000 - sinceRtp))
      return false
    }
    this._lastRtpAt = Date.now()
    this._setState('rtping', `Tidak ada lautan lava di area ter-render, menjalankan ${this.config.rtpCommand}...`)
    await this._closeContainerSafe()
    this.bot.cancelGoto()
    this.bot.moveState.sneak = false

    const startPos = this.bot.position ? { ...this.bot.position } : null
    this._pendingRtpCooldownSec = 0

    await this.bot._waitCommandCooldown(2000)
    if (!this._isAlive(gen)) return false

    this.bot.chatSend(this.config.rtpCommand)
    this.stats.rtpCount++

    // Tunggu perpindahan koordinat (> 25 blok), GUI pilihan dimensi RTP, atau cooldown chat
    const deadline = Date.now() + 14000
    let teleported = false
    let clickedRtpGui = false
    while (this._isAlive(gen) && Date.now() < deadline) {
      if (this._pendingRtpCooldownSec > 0) {
        this._consecutiveIgnoredRtps = 0
        const waitSec = this._pendingRtpCooldownSec
        this._pendingRtpCooldownSec = 0
        this._setState('rtping', `Cooldown RTP ${waitSec} detik, menunggu...`)
        await sleep((waitSec + 1) * 1000)
        return false
      }
      // Jika /rtp membuka GUI pemilihan dimensi (Overworld / Nether / End), klik Nether otomatis!
      if (!clickedRtpGui && this.bot.container?.open && this.bot.container.slots?.length > 0) {
        const rtpItems = this._getContainerSimplified()
        const netherBtn = rtpItems.find(x => /nether/i.test(stripColor(x.displayName)) || x.name === 'netherrack')
        if (netherBtn) {
          clickedRtpGui = true
          this._consecutiveIgnoredRtps = 0
          this.bot.clickContainerSlot(netherBtn.slot)
          await sleep(400)
        }
      }
      if (startPos && this.bot.position) {
        const moved = Math.hypot(this.bot.position.x - startPos.x, this.bot.position.z - startPos.z)
        if (moved > 25) {
          teleported = true
          break
        }
      }
      await sleep(250)
    }

    if (teleported && this.bot.position && this.bot.worldTracker) {
      this._failedLavaCoords.clear()
      this._failedBridgeCoords.clear()
      this._bridgeStepsThisArea = 0
      this._consecutiveWalkFails = 0
      this._consecutiveStuckCycles = 0
      this._walkHopsWithoutScoop = 0
      this._flatDownhillHops = 0
      this._consecutiveIgnoredRtps = 0
      const px = Math.floor(this.bot.position.x)
      const py = Math.floor(this.bot.position.y)
      const pz = Math.floor(this.bot.position.z)
      this._setState('finding_lava', `RTP berhasil ke (${px}, ${py}, ${pz}), memuat subchunk lautan lava Y=31...`)
      const decoded = await this._ensureLavaSubChunksLoaded(gen, 5000)
      this._log(`RTP ke (${px}, ${py}, ${pz}): ${decoded} chunk lapisan lava (Y=16..31) ter-decode.`)
      return true
    }

    await sleep(3000)
    return false
  }

  // =====================================================================
  // PHASE 6: Jual semua lava_bucket via /sell (JANGAN jual empty bucket!)
  // =====================================================================
  async _sellLavaBuckets (gen) {
    const inv = this._inspectInventory()
    if (inv.lavaBuckets <= 0) return true

    this._setState('selling_lava', `Menjual ${inv.lavaBuckets} Lava Bucket via /sell...`)
    this.bot.cancelGoto()
    this.bot.moveState.sneak = false
    await this._closeContainerSafe()

    this._lastLavaSellAt = Date.now()
    const res = await this.bot.executeSellOnce({ onlyNames: ['lava_bucket'] })
    if (!this._isAlive(gen)) return false

    if (res && res.ok && res.soldCount > 0) {
      this._lastLavaSellAt = Date.now()
      this.stats.lavaSold += res.soldCount
      this._log(`Berhasil menjual ${res.soldCount} Lava Bucket!`)
      await sleep(700)
      return true
    }

    this._log(`Gagal/tunda /sell lava (${res?.error || 'unknown'}), coba lagi sebentar...`)
    await sleep(2500)
    return false
  }

  // =====================================================================
  // MAIN CONTINUOUS CYCLE
  // =====================================================================
  async _runMainLoop (gen) {
    if (this.config.autoBuyFood) this.bot.autoEat = true
    while (this._isAlive(gen)) {
      if (await this._checkEmergencyHazard(gen)) continue

      const inv = this._inspectInventory()

      // 0) Auto-Beli Golden Carrot stack di /ah golden carrot & Auto-Eat otomatis!
      if (this.config.autoBuyFood && inv.foodCount < (this.config.minFoodCount || 8)) {
        const sinceFoodTry = Date.now() - (this._lastFoodBuyAttemptAt || 0)
        const foodRetryGapMs = (this._foodBuyMisses || 0) >= 1 ? 180000 : 45000
        if (sinceFoodTry >= foodRetryGapMs) {
          this._lastFoodBuyAttemptAt = Date.now()
          const bought = await this._buyCheapestGoldenCarrotFromAh(gen)
          this._foodBuyMisses = bought ? 0 : ((this._foodBuyMisses || 0) + 1)
          if (!this._isAlive(gen)) break
        }
      }
      if (this.bot.autoEat && this.bot.needsAutoEat()) {
        this._setState('eating', `Makan Golden Carrot (HP ${Math.round(this.bot.health || 0)}/20, Food ${Math.round(this.bot.food || 0)}/20)...`)
        await this._closeContainerSafe()
        await this.bot.eatFoodIfNeeded()
        if (!this._isAlive(gen)) break
      }

      // 1) Jika tas penuh lava (tidak ada slot kosong) ATAU empty bucket habis tapi masih ada lava -> JUAL DULU!
      if (inv.lavaBuckets > 0 && (inv.freeSlots === 0 || inv.emptyBuckets === 0)) {
        await this._sellLavaBuckets(gen)
        if (this._inspectInventory().emptyBuckets === 0 && this._inspectInventory().lavaBuckets === 0) {
          this.stats.cyclesCompleted++
        }
        continue
      }

      // 2) Jika masih punya empty bucket & ada slot kosong -> CARI & SEDOT LAVA (FULL RENDER + AUTO-BRIDGE)!
      if (inv.emptyBuckets > 0 && inv.freeSlots > 0) {
        this._setState('finding_lava', `Memindai lautan lava (radius ${this._getEffectiveScanRadius()} blok | empty=${inv.emptyBuckets}, lava=${inv.lavaBuckets}, free=${inv.freeSlots})...`)

        // Pastikan subchunk di sekitar bot sudah ter-request luas
        if (this.bot.position && this.bot.worldTracker) {
          const px = Math.floor(this.bot.position.x)
          const py = Math.floor(this.bot.position.y)
          const pz = Math.floor(this.bot.position.z)
          if (!this.bot.worldTracker.isSubChunkLoaded(px, py - 2, pz)) {
            const r = Math.min(96, this._getEffectiveScanRadius())
            this.bot.worldTracker.requestAreaSubChunks(px - r, py - 16, pz - r, px + r, py + 16, pz + r)
            await sleep(1500)
          }
        }

        const target = await this._findReachableLavaTargetAsync(gen)
        if (!target || this._consecutiveWalkFails >= 2) {
          this._consecutiveWalkFails = 0
          // Pastikan subchunk lapisan lava (Y=16..31) sudah benar-benar ter-decode sebelum scan / RTP!
          await this._ensureLavaSubChunksLoaded(gen, 2200)
          if (!this._isAlive(gen)) break

          // Scan SELURUH area ter-render (async-chunked, 0 lag!) untuk habisin lautan lava sampai tuntas!
          const ocean = await this._findLavaOceanClusterAsync(gen)
          if (ocean && this._walkHopsWithoutScoop < 10) {
            // 1) Jika jembatan mentok daratan atau spawn di lereng atas (mis. Y=45), jalan menyusuri daratan/turun lereng
            // lalu belok menuju sisi lautan lava yang masih penuh!
            const walkedCloser = await this._walkCloserToLavaOcean(ocean, gen)
            if (walkedCloser) {
              this._walkHopsWithoutScoop++
              this._consecutiveStuckCycles = 0
              continue
            }
            // 2) Bridge (maks 4 kandidat tepi/cabang di jembatan atau daratan ujung -> belok & balik lagi habisin laut!)
            const bridged = await this._tryAutoBridgeTowardLava(gen, ocean)
            if (bridged) {
              this._walkHopsWithoutScoop = 0
              this._consecutiveStuckCycles = 0
              continue
            }
            this._consecutiveStuckCycles++
            const maxStuckBeforeRtp = ocean.density >= 3 ? 6 : 4
            if (this._consecutiveStuckCycles < maxStuckBeforeRtp) {
              await sleep(900)
              continue
            }
          }
          // Lautan lava benar-benar sudah habis / tidak ada jalur turun di seluruh area ter-render -> /rtp nether!
          this._walkHopsWithoutScoop = 0
          this._consecutiveStuckCycles = 0
          await this._doRtpNether(gen, false)
          continue
        }
        claimCoord('lava', target.lava.x, target.lava.y, target.lava.z, this.bot.id, 6000)
        this._consecutiveStuckCycles = 0

        // Jalan aman di atas tanah solid via A* anti-lava (kecepatan normal agar tidak macet di soul sand!)
        if (target.walkDist > 0.35) {
          this._setState('scooping_lava', `Berjalan aman ke pinggir lava (${target.lava.x}, ${target.lava.y}, ${target.lava.z})...`)
          this.bot.moveState.sneak = false
          const arrived = await this.bot.walkToAsync(
            target.stand.x + 0.5,
            target.stand.y,
            target.stand.z + 0.5,
            { tolerance: 0.35, timeoutMs: 14000 }
          )
          if (!this._isAlive(gen)) break
          if (await this._checkEmergencyHazard(gen)) continue
          if (!arrived) {
            const curD = dist3(this.bot.position, { x: target.lava.x + 0.5, y: target.lava.y + 0.5, z: target.lava.z + 0.5 })
            if (curD > 4.3) {
              this._consecutiveWalkFails++
              this._failedLavaCoords.set(`${target.lava.x},${target.lava.y},${target.lava.z}`, Date.now() + 90000)
              continue
            }
          }
          this._consecutiveWalkFails = 0
        } else {
          this._consecutiveWalkFails = 0
        }

        // Sedot lava sumber (cepat ~300-450ms/bucket + sudah terverifikasi reach <= 3.65 & bebas halangan blok)!
        this._setState('scooping_lava', `Mengambil lava (${target.lava.x}, ${target.lava.y}, ${target.lava.z}) | lava=${inv.lavaBuckets}, sisa bucket=${inv.emptyBuckets}`)
        const scooped = await this._scoopLavaAt(target.lava, gen)
        if (!scooped) {
          this._failedLavaCoords.set(`${target.lava.x},${target.lava.y},${target.lava.z}`, Date.now() + 120000)
        }
        await sleep(35)
        continue
      }

      // 3) Empty bucket habis! Coba collect dulu dari order yang sudah ada di Your Orders
      const col = await this._collectBucketsFromOrder(gen)
      if (!this._isAlive(gen)) break
      if (col.collected > 0) {
        continue
      }

      // 4) Jika ada order yang masih aktif menunggu delivery, tunggu delivery-nya!
      if (this._orderActive) {
        const delivered = await this._waitForOrderDelivery(gen)
        if (!this._isAlive(gen)) break
        if (delivered) continue
      }

      // 5) Tidak ada bucket & tidak ada order aktif -> CEK SALDO (/bal) -> BAGI 50% PROFIT KE AUTO-PAY -> CEK HARGA -> ORDER BARU!
      this._setState('checking_balance', 'Mengecek saldo bot via /bal...')
      let bal = await this.bot.fetchBalance(12000)
      if (!this._isAlive(gen)) break
      if (bal == null) {
        this._log('Tidak ada balasan /bal, coba lagi 5 detik...')
        await sleep(5000)
        continue
      }
      this.stats.balance = bal
      this._log(`Saldo bot: $${Math.floor(bal).toLocaleString('id-ID')}`)

      // Bagi hasil profit ke target Auto-Pay (default 50% profit dikirim, sisanya jadi modal AutoLava lagi!)
      const payTarget = (this.config.profitPayTarget || this.bot.autoPayTarget || '').trim()
      const hadActivityThisCycle = this.stats.cycleSellRevenue > 0 || this.stats.lavaSold > 0 || this.stats.cycleCapitalBefore > 0
      if (this.config.autoPayHalfProfit && payTarget && hadActivityThisCycle) {
        const payout = calculateCycleProfitPayout({
          balanceNow: bal,
          cycleCapitalBefore: this.stats.cycleCapitalBefore,
          cycleSellRevenue: this.stats.cycleSellRevenue,
          cycleDirtSpent: this.stats.cycleDirtSpent,
          profitPayPct: this.config.profitPayPct,
          taxRate: TAX_RATE
        })
        if (payout.payAmount > 0) {
          this._setState('paying_profit', `Kirim ${this.config.profitPayPct}% profit ($${payout.payAmount.toLocaleString('id-ID')}) ke ${payTarget}...`)
          const payRes = await this.bot.payAmountToTarget(payTarget, payout.grossShare, `[AutoLava ${this.config.profitPayPct}% Profit]`)
          if (!this._isAlive(gen)) break
          if (payRes.ok) {
            this.stats.lastCycleProfit = payout.profit
            this.stats.totalProfitPaid += payRes.paid
            bal = Math.max(0, bal - payRes.deducted)
            this.stats.balance = bal
            this._log(`Profit siklus: $${payout.profit.toLocaleString('id-ID')} -> kirim $${payRes.paid.toLocaleString('id-ID')} ke ${payTarget}, sisa modal $${Math.floor(bal).toLocaleString('id-ID')} untuk AutoLava berikutnya!`)
          }
        }
      }

      const orderPrice = await this._checkMarketBucketPrice(gen)
      if (!this._isAlive(gen)) break
      if (!orderPrice) {
        await sleep(4000)
        continue
      }

      const placed = await this._createBucketOrder(gen, bal, orderPrice)
      if (!this._isAlive(gen)) break
      if (!placed) {
        // Saldo kurang -> tunggu 15 detik sebelum cek saldo ulang
        await sleep(15000)
        continue
      }

      // Catat modal awal siklus baru ini untuk menghitung profit bersih siklus berikutnya!
      this.stats.cycleCapitalBefore = bal
      this.stats.cycleSellRevenue = 0
      this.stats.cycleDirtSpent = 0

      // Tunggu order terisi -> lalu loop akan otomatis collect setengah inventory & mulai ambil lava!
      await this._waitForOrderDelivery(gen)
    }
  }
}

module.exports = {
  AutoLava,
  parseMoneyText,
  parseDeliveredLore,
  parseOrderEachPrice,
  isPlainBucketSlot,
  isLavaBucketSlot,
  isBridgeBlockSlot,
  findCheapestAhListings,
  findCheapestDirtListing,
  findCheapestFoodListing,
  calculateOrderAmount,
  calculateCycleProfitPayout,
  TAX_RATE
}
