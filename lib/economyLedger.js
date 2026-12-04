'use strict'

const fs = require('fs')
const path = require('path')

const LEDGER_PATH = path.join(__dirname, '..', 'data', 'economy.json')

/**
 * Parse nominal mata uang DonutSMP / server ekonomi dari chat:
 * - "$ 6.8K" -> 6800
 * - "$ 1.25M" -> 1250000
 * - "$ 1,859,312" -> 1859312
 * - "$ 2.5B" -> 2500000000
 */
function parseMoneyToken (raw) {
  if (!raw) return null
  const clean = String(raw).replace(/§[0-9a-fk-or]/gi, '').trim()
  const m = clean.match(/\$\s*([\d,]+(?:\.\d+)?)\s*([kmb])?\b/i)
  if (!m) return null
  const num = parseFloat(m[1].replace(/,/g, ''))
  if (!Number.isFinite(num) || num <= 0) return null
  const unit = (m[2] || '').toLowerCase()
  const mult = unit === 'b' ? 1e9 : (unit === 'm' ? 1e6 : (unit === 'k' ? 1e3 : 1))
  return Math.round(num * mult)
}

class EconomyLedger {
  constructor (filePath = LEDGER_PATH) {
    this.filePath = filePath
    this.events = [] // { id, at, type: 'sell'|'pay'|'ban'|'kick', bot, target, amount, stacks, note }
    this._saveTimer = null
    this._load()
  }

  _load () {
    try {
      const raw = JSON.parse(fs.readFileSync(this.filePath, 'utf8'))
      if (Array.isArray(raw?.events)) {
        const cutoff = Date.now() - 30 * 24 * 3600 * 1000
        this.events = raw.events.filter(e => e && e.at >= cutoff).slice(-5000)
      }
    } catch (_) {
      this.events = []
    }
  }

  _scheduleSave () {
    if (this._saveTimer) return
    this._saveTimer = setTimeout(() => {
      this._saveTimer = null
      this.flush()
    }, 2000)
  }

  flush () {
    try {
      fs.mkdirSync(path.dirname(this.filePath), { recursive: true })
      fs.writeFileSync(this.filePath, JSON.stringify({ updatedAt: Date.now(), events: this.events.slice(-5000) }, null, 2))
    } catch (err) {
      console.error('[EconomyLedger] Gagal simpan:', err.message)
    }
  }

  recordEvent (evt) {
    const entry = {
      at: evt.at || Date.now(),
      type: String(evt.type || 'sell'),
      bot: String(evt.bot || 'ISANC'),
      target: evt.target ? String(evt.target) : '',
      amount: Math.max(0, Math.round(Number(evt.amount) || 0)),
      stacks: Math.max(0, Math.round(Number(evt.stacks) || 0)),
      note: evt.note ? String(evt.note).slice(0, 180) : ''
    }
    this.events.push(entry)
    if (this.events.length > 5000) {
      this.events.splice(0, this.events.length - 5000)
    }
    this._scheduleSave()
    return entry
  }

  getSummary (windowHours = 24) {
    const now = Date.now()
    const cutoff = now - Math.max(1, windowHours) * 3600 * 1000
    const hourCutoff = now - 3600 * 1000

    let sellTotal = 0
    let sellStacks = 0
    let sellCount = 0
    let payTotal = 0
    let payCount = 0
    let lastHourSell = 0
    let lastHourStacks = 0

    const byBot = new Map()
    const hourlyBuckets = Array.from({ length: 12 }, (_, idx) => ({
      bucketStart: now - (11 - idx) * 3600 * 1000,
      sell: 0,
      pay: 0
    }))

    for (const ev of this.events) {
      if (ev.at < cutoff) continue
      let b = byBot.get(ev.bot)
      if (!b) {
        b = { bot: ev.bot, sellTotal: 0, sellStacks: 0, sellCount: 0, payTotal: 0, payCount: 0, lastAt: 0 }
        byBot.set(ev.bot, b)
      }
      if (ev.at > b.lastAt) b.lastAt = ev.at

      const hoursAgo = Math.floor((now - ev.at) / 3600000)
      const hIdx = 11 - hoursAgo

      if (ev.type === 'sell') {
        sellTotal += ev.amount
        sellStacks += ev.stacks
        sellCount++
        b.sellTotal += ev.amount
        b.sellStacks += ev.stacks
        b.sellCount++
        if (ev.at >= hourCutoff) {
          lastHourSell += ev.amount
          lastHourStacks += ev.stacks
        }
        if (hIdx >= 0 && hIdx < 12) hourlyBuckets[hIdx].sell += ev.amount
      } else if (ev.type === 'pay') {
        payTotal += ev.amount
        payCount++
        b.payTotal += ev.amount
        b.payCount++
        if (hIdx >= 0 && hIdx < 12) hourlyBuckets[hIdx].pay += ev.amount
      }
    }

    return {
      windowHours,
      totals: {
        sellTotal,
        sellStacks,
        sellCount,
        payTotal,
        payCount,
        lastHourSell,
        lastHourStacks
      },
      bots: Array.from(byBot.values()).sort((a, b) => b.sellTotal - a.sellTotal),
      hourly: hourlyBuckets,
      recent: this.events.slice(-80).reverse()
    }
  }
}

module.exports = {
  EconomyLedger,
  parseMoneyToken
}
