'use strict'

const fs = require('fs')
const path = require('path')
const { botEvents, createBot, getBot, listBots, removeBot } = require('./botManager')
const { proxyPool } = require('./services')
const { getDiscordWebhook, setDiscordWebhook } = require('./discordNotifier')
const {
  SUPPORTED_EXTENSIONS,
  listSavedSchematics,
  saveSchematicBuffer,
  getSchematicPath,
  rotationLabel
} = require('./schematicParser')

const DB_PATH = path.join(__dirname, '..', 'data', 'servers.json')

function readServers () {
  try {
    return JSON.parse(fs.readFileSync(DB_PATH, 'utf8')).servers || []
  } catch (_) {
    return []
  }
}

function escapeHtml (str) {
  if (str == null) return ''
  return String(str)
    .replace(/&/g, '&amp;')
    .replace(/</g, '&lt;')
    .replace(/>/g, '&gt;')
    .replace(/"/g, '&quot;')
    .slice(0, 300)
}

function getWibTime (date = new Date()) {
  return new Intl.DateTimeFormat('id-ID', {
    timeZone: 'Asia/Jakarta',
    hour: '2-digit',
    minute: '2-digit',
    second: '2-digit',
    hour12: false
  }).format(date instanceof Date ? date : new Date(date)) + ' WIB'
}

function healthBar (health) {
  const hp = Math.max(0, Math.min(20, Math.round(Number(health) || 0)))
  return `${hp}/20 HP`
}

function statusBadge (status) {
  switch (status) {
    case 'spawned': return 'ONLINE (SPAWNED)'
    case 'joined': return 'JOINED'
    case 'authenticated': return 'AUTHENTICATED'
    case 'awaiting_auth': return 'AWAITING AUTH'
    case 'connecting': return 'CONNECTING'
    case 'disconnected': return 'DISCONNECTED'
    case 'kicked': return 'KICKED'
    case 'error': return 'ERROR'
    default: return (status || 'UNKNOWN').toUpperCase()
  }
}

function schemStateBadge (state) {
  switch (state) {
    case 'idle': return 'IDLE (BELUM ADA FILE)'
    case 'configuring': return 'SIAP / KONFIGURASI'
    case 'blocked': return 'TERHALANG BLOCK'
    case 'waiting_items': return 'MENUNGGU DROP ITEM'
    case 'depositing': return 'MENYIMPAN KE CHEST'
    case 'building': return 'SEDANG AUTO-BUILD'
    case 'paused': return 'DIJEDA (PAUSED)'
    case 'completed': return 'SELESAI (100%)'
    default: return (state || 'IDLE').toUpperCase()
  }
}

/**
 * Parser koordinat fleksibel dari pesan Telegram:
 * - "32424 -54 543534" (X Y Z)
 * - "x 32424 z 543534 y -54" atau "x:32424, y:-54, z:543534" (urutan bebas!)
 * - "here" / "sini" -> posisi bot saat ini
 */
function parseCoordInput (rawText, bot) {
  const txt = String(rawText || '').trim().toLowerCase()
  if (txt === 'here' || txt === 'sini' || txt === 'posisi') {
    if (bot && bot.position) {
      return {
        x: Math.floor(bot.position.x),
        y: Math.floor(bot.position.y),
        z: Math.floor(bot.position.z)
      }
    }
    return null
  }

  // Coba format bernama: x <num> y <num> z <num> (urutan apa saja)
  const xm = txt.match(/\bx\s*[:=]?\s*(-?\d+(?:\.\d+)?)/i)
  const ym = txt.match(/\by\s*[:=]?\s*(-?\d+(?:\.\d+)?)/i)
  const zm = txt.match(/\bz\s*[:=]?\s*(-?\d+(?:\.\d+)?)/i)
  if (xm && ym && zm) {
    return {
      x: Math.floor(Number(xm[1])),
      y: Math.floor(Number(ym[1])),
      z: Math.floor(Number(zm[1]))
    }
  }

  // Format angka berurutan: X Y Z
  const nums = txt.match(/-?\d+(?:\.\d+)?/g)
  if (nums && nums.length >= 3) {
    return {
      x: Math.floor(Number(nums[0])),
      y: Math.floor(Number(nums[1])),
      z: Math.floor(Number(nums[2]))
    }
  }

  return null
}

/**
 * Parser banyak koordinat sekaligus (1 baris atau dipisah titik koma ';')
 * Contoh:
 *   -199205 -52 112746
 *   -199205 -52 112748
 *   -199205 -52 112750
 *   -199205 -52 112752
 */
function parseMultiCoordInput (rawText, bot) {
  const chunks = String(rawText || '')
    .split(/[\r\n;]+/)
    .map(s => s.trim())
    .filter(Boolean)
  const coords = []
  for (const line of chunks) {
    const c = parseCoordInput(line, bot)
    if (c) coords.push(c)
  }
  return coords
}

class TelegramController {
  constructor () {
    this.token = process.env.TELEGRAM_BOT_TOKEN
    this.adminChatId = String(process.env.TELEGRAM_CHAT_ID || '8460192289')
    this.running = false
    this.offset = 0
    this.notificationsEnabled = true
    this.pendingInput = new Map() // chatId -> { action: 'chat', botId: string }
    this._nearbyContainersCache = new Map() // botId -> [{ x, y, z, kind, label, distance }]
    this._economyStats = new Map() // botName -> { botName, sellRuns, sellStacks, payCount, payTotal, byTarget: Map<target, { amount, count }> }
    this._economyWindowStart = Date.now()
    this._hourlyReportTimer = null
    this._economyReportIntervalMs = 60 * 60 * 1000
  }

  start () {
    if (!this.token) {
      console.warn('[TelegramBot] TELEGRAM_BOT_TOKEN belum diset di .env')
      return
    }
    this.running = true
    console.log(`[TelegramBot] Memulai Telegram Controller untuk chat ID ${this.adminChatId}...`)
    this._bindBotEvents()
    this._startHourlyReportTimer()
    this._pollLoop()
  }

  stop () {
    this.running = false
    if (this._hourlyReportTimer) {
      clearInterval(this._hourlyReportTimer)
      this._hourlyReportTimer = null
    }
  }

  _startHourlyReportTimer () {
    if (this._hourlyReportTimer) {
      clearInterval(this._hourlyReportTimer)
      this._hourlyReportTimer = null
    }
    this._economyWindowStart = Date.now()
    this._hourlyReportTimer = setInterval(() => {
      this.sendHourlyEconomyReport().catch(err => {
        console.warn('[TelegramBot HourlyReport] Error:', err?.message || err)
      })
    }, this._economyReportIntervalMs)
  }

  _getBotEconomyBucket (bot) {
    const botName = (bot?.config?.username || bot?.id || 'ISANC').trim()
    let bucket = this._economyStats.get(botName)
    if (!bucket) {
      bucket = {
        botName,
        sellRuns: 0,
        sellStacks: 0,
        payCount: 0,
        payTotal: 0,
        byTarget: new Map()
      }
      this._economyStats.set(botName, bucket)
    }
    return bucket
  }

  _recordAutoSell (bot, count) {
    const bucket = this._getBotEconomyBucket(bot)
    bucket.sellRuns += 1
    bucket.sellStacks += Math.max(0, Number(count) || 0)
  }

  _recordAutoPay (bot, target, amount) {
    const bucket = this._getBotEconomyBucket(bot)
    const cleanTarget = String(target || '-').trim() || '-'
    const val = Math.max(0, Math.floor(Number(amount) || 0))
    bucket.payCount += 1
    bucket.payTotal += val
    const prev = bucket.byTarget.get(cleanTarget) || { amount: 0, count: 0 }
    prev.amount += val
    prev.count += 1
    bucket.byTarget.set(cleanTarget, prev)
  }

  async sendHourlyEconomyReport () {
    const now = Date.now()
    const windowStart = this._economyWindowStart || (now - this._economyReportIntervalMs)
    const snapshot = Array.from(this._economyStats.values())
    this._economyStats.clear()
    this._economyWindowStart = now

    if (!this.notificationsEnabled) return false

    const activeBots = listBots().filter(b => b.autoSell || b.autoPay)
    if (snapshot.length === 0 && activeBots.length === 0) return false

    const startStr = getWibTime(windowStart).replace(/:\d{2}\s*WIB$/, ' WIB')
    const endStr = getWibTime(now).replace(/:\d{2}\s*WIB$/, ' WIB')
    const elapsedMins = Math.max(1, Math.round((now - windowStart) / 60000))

    let grandPayTotal = 0
    let grandPayCount = 0
    let grandSellRuns = 0
    let grandSellStacks = 0
    const globalTargets = new Map()
    const botLines = []

    const entriesByName = new Map(snapshot.map(s => [s.botName, s]))
    for (const b of activeBots) {
      const name = b.config?.username || b.id || 'ISANC'
      if (!entriesByName.has(name)) {
        entriesByName.set(name, {
          botName: name,
          sellRuns: 0,
          sellStacks: 0,
          payCount: 0,
          payTotal: 0,
          byTarget: new Map(),
          idleTarget: b.autoPay ? (b.autoPayTarget || '') : ''
        })
      }
    }

    for (const s of entriesByName.values()) {
      grandSellRuns += s.sellRuns
      grandSellStacks += s.sellStacks
      grandPayTotal += s.payTotal
      grandPayCount += s.payCount

      botLines.push(`• Bot: <code>${escapeHtml(s.botName)}</code>`)
      botLines.push(`  Auto-Sell: <b>${s.sellRuns}x</b> (<b>${s.sellStacks.toLocaleString('id-ID')} stack</b>)`)
      botLines.push(`  Auto-Pay: <b>$ ${s.payTotal.toLocaleString('id-ID')}</b> (${s.payCount}x kirim)`)
      if (s.byTarget.size > 0) {
        for (const [target, info] of s.byTarget.entries()) {
          botLines.push(`   ↳ ke <code>${escapeHtml(target)}</code>: <b>$ ${info.amount.toLocaleString('id-ID')}</b> (${info.count}x)`)
          const gt = globalTargets.get(target) || { amount: 0, count: 0 }
          gt.amount += info.amount
          gt.count += info.count
          globalTargets.set(target, gt)
        }
      } else if (s.idleTarget) {
        botLines.push(`   ↳ target aktif: <code>${escapeHtml(s.idleTarget)}</code> (belum ada transfer)`)
      }
    }

    const totalLines = [
      `Total Auto-Sell: <b>${grandSellRuns}x</b> (<b>${grandSellStacks.toLocaleString('id-ID')} stack</b>)`,
      `Total Auto-Pay: <b>$ ${grandPayTotal.toLocaleString('id-ID')}</b> (${grandPayCount}x kirim)`
    ]
    if (globalTargets.size > 0) {
      for (const [target, info] of globalTargets.entries()) {
        totalLines.push(`• Total ke <code>${escapeHtml(target)}</code>: <b>$ ${info.amount.toLocaleString('id-ID')}</b> (${info.count}x)`)
      }
    }

    const text = [
      '<b>[ LAPORAN AUTO-SELL & AUTO-PAY (1 JAM) ]</b>',
      '----------------------------------------',
      `Periode: <code>${startStr} - ${endStr}</code> (~${elapsedMins} menit)`,
      '',
      ...botLines,
      '',
      '<b>Ringkasan Total:</b>',
      ...totalLines,
      '----------------------------------------',
      '<i>Notifikasi satuan dimatikan; laporan dikirim otomatis tiap 1 jam.</i>'
    ].join('\n')

    await this.sendMessage(this.adminChatId, text)
    return true
  }

  async _api (method, body = {}) {
    try {
      const res = await fetch(`https://api.telegram.org/bot${this.token}/${method}`, {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify(body),
        signal: AbortSignal.timeout(35000)
      })
      const data = await res.json()
      if (!data.ok) {
        // Abaikan error "message is not modified"
        if (data.description && data.description.includes('message is not modified')) {
          return null
        }
        console.warn(`[TelegramBot API ${method}] Error:`, data.description)
      }
      return data
    } catch (err) {
      if (err.name !== 'TimeoutError' && !err.message?.includes('aborted')) {
        console.warn(`[TelegramBot API ${method}] Network error:`, err.message)
      }
      return null
    }
  }

  async sendMessage (chatId, text, replyMarkup = null) {
    const payload = {
      chat_id: chatId,
      text,
      parse_mode: 'HTML',
      disable_web_page_preview: true
    }
    if (replyMarkup) payload.reply_markup = replyMarkup
    return this._api('sendMessage', payload)
  }

  async editMessage (chatId, messageId, text, replyMarkup = null) {
    const payload = {
      chat_id: chatId,
      message_id: messageId,
      text,
      parse_mode: 'HTML',
      disable_web_page_preview: true
    }
    if (replyMarkup) payload.reply_markup = replyMarkup
    return this._api('editMessageText', payload)
  }

  async answerCallback (id, text = '', showAlert = false) {
    return this._api('answerCallbackQuery', {
      callback_query_id: id,
      text,
      show_alert: showAlert
    })
  }

  // -------------------------------------------------------------------------
  // Bot Lifecycle Event Bindings
  // -------------------------------------------------------------------------
  _bindBotEvents () {
    botEvents.on('disconnect', ({ bot, reason, isKick }) => {
      if (!this.notificationsEnabled) return
      const title = isKick ? 'BOT DI-KICK DARI SERVER' : 'BOT DISCONNECTED'
      const reconText = bot.autoReconnect
        ? '<i>Auto-reconnect aktif (~10s)...</i>'
        : '<i>Auto-reconnect off.</i>'

      const text = [
        `<b>[ ${title} ]</b>`,
        '----------------------------------------',
        `Bot: <code>${escapeHtml(bot.config.username || 'ISANC')}</code>`,
        `Server: <code>${escapeHtml(bot.config.host)}:${bot.config.port}</code>`,
        `Alasan: <code>${escapeHtml(reason || 'Koneksi terputus')}</code>`,
        `Waktu: <code>${getWibTime()}</code>`,
        '----------------------------------------',
        reconText
      ].join('\n')

      const keyboard = {
        inline_keyboard: [
          [
            { text: 'Reconnect Sekarang', callback_data: `bot:reconn:${bot.id}` },
            { text: 'Detail Bot', callback_data: `bot:view:${bot.id}` }
          ]
        ]
      }
      this.sendMessage(this.adminChatId, text, keyboard)
    })

    botEvents.on('death', ({ bot }) => {
      if (!this.notificationsEnabled) return
      const text = [
        '<b>[ BOT TEWAS (HP 0) ]</b>',
        '----------------------------------------',
        `Bot: <code>${bot.config.username || 'ISANC'}</code>`,
        `Server: <code>${bot.config.host}:${bot.config.port}</code>`,
        `Waktu: <code>${getWibTime()}</code>`,
        '----------------------------------------',
        '<i>Menjalankan auto-respawn...</i>'
      ].join('\n')

      const keyboard = {
        inline_keyboard: [
          [
            { text: 'Respawn Manual', callback_data: `bot:respawn:${bot.id}` },
            { text: 'Detail Bot', callback_data: `bot:view:${bot.id}` }
          ]
        ]
      }
      this.sendMessage(this.adminChatId, text, keyboard)
    })

    botEvents.on('reconnect_success', ({ bot }) => {
      if (!this.notificationsEnabled) return
      const text = [
        '<b>[ RECONNECT BERHASIL ]</b>',
        '----------------------------------------',
        `Bot: <code>${bot.config.username || 'ISANC'}</code>`,
        `Server: <code>${bot.config.host}:${bot.config.port}</code>`,
        `Health: <code>${healthBar(bot.health)}</code>`,
        `Waktu: <code>${getWibTime()}</code>`,
        '----------------------------------------',
        '<i>Bot sudah kembali spawn di server.</i>'
      ].join('\n')

      const keyboard = {
        inline_keyboard: [
          [{ text: 'Buka Kontrol', callback_data: `bot:view:${bot.id}` }]
        ]
      }
      this.sendMessage(this.adminChatId, text, keyboard)
    })

    botEvents.on('auto_sell_completed', ({ bot, count }) => {
      this._recordAutoSell(bot, count)
    })

    botEvents.on('auto_pay_sent', ({ bot, target, amount }) => {
      this._recordAutoPay(bot, target, amount)
    })

    botEvents.on('player_nearby', ({ bot, player, totalRendered }) => {
      if (!this.notificationsEnabled) return
      if (bot && typeof bot.isFriend === 'function' && bot.isFriend(player?.username)) return
      const distStr = player.distance != null ? `${player.distance.toFixed(1)} blok` : 'Tidak diketahui'

      const text = [
        '<b>[ RADAR: PLAYER TERDETEKSI ]</b>',
        '----------------------------------------',
        `Bot: <code>${escapeHtml(bot.config.username || 'ISANC')}</code>`,
        `Player: <code>${escapeHtml(player.username)}</code>`,
        `Jarak: <code>${distStr}</code>`,
        `Total Render: <code>${totalRendered} player</code>`,
        `Waktu: <code>${getWibTime()}</code>`,
        '----------------------------------------',
        '<i>Player lain masuk ke area render bot.</i>'
      ].join('\n')

      const keyboard = {
        inline_keyboard: [
          [{ text: 'Buka Kontrol', callback_data: `bot:view:${bot.id}` }]
        ]
      }
      this.sendMessage(this.adminChatId, text, keyboard)
    })

    botEvents.on('msa_code', ({ bot, msaCode }) => {
      const text = [
        '<b>[ LOGIN MICROSOFT DIPERLUKAN ]</b>',
        '----------------------------------------',
        `Bot: <code>${bot.config.username}</code>`,
        `Kode Login: <code>${msaCode.user_code}</code>`,
        `URL: ${msaCode.verification_uri}`,
        '----------------------------------------',
        '<i>Buka link lalu masukkan kode di atas.</i>'
      ].join('\n')

      const keyboard = {
        inline_keyboard: [
          [{ text: 'Buka Link Microsoft', url: msaCode.verification_uri }],
          [{ text: 'Buka Kontrol', callback_data: `bot:view:${bot.id}` }]
        ]
      }
      this.sendMessage(this.adminChatId, text, keyboard)
    })

    botEvents.on('safety_alert', ({ bot, kind, username, distance, action, tool, durability, maxDurability }) => {
      if (!this.notificationsEnabled) return
      if (kind === 'stranger' && bot && typeof bot.isFriend === 'function' && bot.isFriend(username)) return
      let lines = ['<b>[ 🛡️ SAFETY SHIELD ALERT ]</b>', '----------------------------------------']
      lines.push(`Bot: <code>${escapeHtml(bot.config?.username || 'ISANC')}</code>`)
      if (kind === 'stranger') {
        const d = distance != null ? `${Number(distance).toFixed(1)} blok` : '? blok'
        lines.push(`Pemicu: <b>Stranger (${escapeHtml(username)})</b> jarak ${d}`)
        lines.push(`Aksi Otomatis: <code>${escapeHtml(action || 'alert')}</code>`)
      } else if (kind === 'low_durability') {
        lines.push(`Pemicu: <b>Durability Kritis</b>`)
        lines.push(`Tool: <code>${escapeHtml(tool || 'pickaxe')}</code> (${durability}/${maxDurability})`)
        lines.push(`Aksi Otomatis: <code>AFK Miner dihentikan</code>`)
      }
      lines.push(`Waktu: <code>${getWibTime()}</code>`)
      this.sendMessage(this.adminChatId, lines.join('\n'), {
        inline_keyboard: [[{ text: 'Buka Kontrol', callback_data: `bot:view:${bot.id}` }]]
      })
    })

    // -----------------------------------------------------------------------
    // Schematic Auto-Builder Events
    // -----------------------------------------------------------------------
    botEvents.on('schematic_blocked', ({ bot, builder, scan }) => {
      if (!this.notificationsEnabled) return
      const summaryLines = (scan.byBlock || []).slice(0, 6).map(b => `• <code>${escapeHtml(b.name)}</code>: <b>${b.count}</b> blok`)
      const coordLines = (scan.obstructions || []).slice(0, 15).map(o =>
        `• <code>${escapeHtml(o.foundBlock)}</code> di <code>(${o.x}, ${o.y}, ${o.z})</code>`
      )
      const more = scan.obstructionCount > coordLines.length
        ? `\n<i>...dan ${scan.obstructionCount - coordLines.length} koordinat lainnya.</i>`
        : ''

      const text = [
        '<b>[ SCHEMATIC TERHALANG BLOCK ]</b>',
        '----------------------------------------',
        `Bot: <code>${escapeHtml(bot.config.username || 'ISANC')}</code>`,
        `File: <code>${escapeHtml(builder.fileName || '-')}</code>`,
        `Arah: <code>${rotationLabel(builder.rotation)}</code>`,
        `Total Penghalang: <b>${scan.obstructionCount} blok</b>`,
        '',
        '<b>Jenis Block Penghalang:</b>',
        ...summaryLines,
        '',
        '<b>Koordinat Terhalang (bawah ke atas):</b>',
        ...coordLines,
        more,
        '----------------------------------------',
        '<i>Buka/hancurkan block di koordinat tersebut, atau putar arah schematic (0°/90°/180°/270°). Bot otomatis mendeteksi saat sudah bersih!</i>'
      ].filter(Boolean).join('\n')

      const keyboard = {
        inline_keyboard: [
          [
            { text: '0°', callback_data: `schem:rot:${bot.id}:0` },
            { text: '90°', callback_data: `schem:rot:${bot.id}:90` },
            { text: '180°', callback_data: `schem:rot:${bot.id}:180` },
            { text: '270°', callback_data: `schem:rot:${bot.id}:270` }
          ],
          [
            { text: 'Cek Ulang Area', callback_data: `schem:scan:${bot.id}` },
            { text: 'Menu Schematic', callback_data: `schem:view:${bot.id}` }
          ]
        ]
      }
      this.sendMessage(this.adminChatId, text, keyboard)
    })

    botEvents.on('schematic_area_clear', ({ bot, builder }) => {
      if (!this.notificationsEnabled) return
      const text = [
        '<b>[ AREA SCHEMATIC BERSIH ]</b>',
        '----------------------------------------',
        `Bot: <code>${escapeHtml(bot.config.username || 'ISANC')}</code>`,
        `File: <code>${escapeHtml(builder.fileName || '-')}</code>`,
        `Arah: <code>${rotationLabel(builder.rotation)}</code>`,
        '----------------------------------------',
        '<i>Tidak ada lagi block penghalang! Bot melanjutkan pengecekan bahan...</i>'
      ].join('\n')
      this.sendMessage(this.adminChatId, text, {
        inline_keyboard: [[{ text: 'Menu Schematic', callback_data: `schem:view:${bot.id}` }]]
      })
    })

    botEvents.on('schematic_need_chest', ({ bot, builder, materials, reason }) => {
      if (!this.notificationsEnabled) return
      const lcNeeded = materials.largeChestsNeeded || Math.ceil(Math.max(0, materials.totalSlotsNeeded - materials.inventorySafeSlots) / 54)
      const shulkerNeeded = materials.shulkersNeeded || Math.ceil(Math.max(0, materials.totalSlotsNeeded - materials.inventorySafeSlots) / 27)
      const text = [
        '<b>[ BUTUH KOORDINAT CHEST / SHULKER ]</b>',
        '----------------------------------------',
        `Bot: <code>${escapeHtml(bot.config.username || 'ISANC')}</code>`,
        `File: <code>${escapeHtml(builder.fileName || '-')}</code>`,
        `Total Slot Bahan: <b>${materials.totalSlotsNeeded} slot</b> (kapasitas tas: ${materials.inventorySafeSlots} slot)`,
        `Estimasi Kebutuhan: <b>~${lcNeeded} Large Chest</b> atau <b>~${shulkerNeeded} Shulker Box</b>`,
        `Chest/Shulker Terdaftar: <b>${builder.supplyChests.length}</b>`,
        reason ? `Catatan: <i>${escapeHtml(reason)}</i>` : '',
        '----------------------------------------',
        'Tekan tombol di bawah lalu kirim <b>koordinat Chest atau Shulker Box</b> (bisa kirim <b>banyak sekaligus</b>, 1 baris = 1 koordinat!).'
      ].filter(Boolean).join('\n')

      this.sendMessage(this.adminChatId, text, {
        inline_keyboard: [
          [{ text: '📦 Tambah Chest / Shulker (Multi)', callback_data: `schem:setchest:${bot.id}` }],
          [{ text: 'Kelola Chest / Shulker', callback_data: `schem:chestmenu:${bot.id}` }],
          [{ text: 'Menu Schematic', callback_data: `schem:view:${bot.id}` }]
        ]
      })
    })

    botEvents.on('schematic_missing_items', ({ bot, builder, materials }) => {
      if (!this.notificationsEnabled) return
      const missLines = (materials.missing || []).slice(0, 20).map(m => {
        const stacks = m.missingStacks > 1 ? ` (~${m.missingStacks} stack)` : ''
        const tempTag = m.isTempBlock
          ? ' <i>[temporary scaffolding]</i>'
          : (m.includesTempBlock ? ' <i>[+1 stack scaffolding]</i>' : '')
        return `• <code>${escapeHtml(m.itemName)}</code>${tempTag}: kurang <b>${m.missing}</b>${stacks} (punya ${m.haveTotal}/${m.needed})`
      })
      const more = materials.missing.length > missLines.length
        ? `\n<i>...dan ${materials.missing.length - missLines.length} jenis item lainnya.</i>`
        : ''

      const chestNote = materials.needsChest
        ? (materials.hasChestConfigured
            ? `\n<i>Chest/Shulker terdaftar (${builder.supplyChests.length}) — saat tas penuh bot otomatis simpan & catat isinya ke Chest/Shulker, lalu bolak-balik ambil saat build.</i>`
            : '\n<i>⚠️ Bahan melebihi kapasitas tas! Atur koordinat Chest / Shulker Box terlebih dahulu.</i>')
        : ''

      const text = [
        '<b>[ ITEM SCHEMATIC BELUM LENGKAP ]</b>',
        '----------------------------------------',
        `Bot: <code>${escapeHtml(bot.config.username || 'ISANC')}</code>`,
        `File: <code>${escapeHtml(builder.fileName || '-')}</code>`,
        `Slot Dibutuhkan: <code>${materials.totalSlotsNeeded} slot</code> (termasuk 1 stack <code>${escapeHtml(materials.tempBlockItem || 'dirt')}</code> temporary)`,
        '',
        '<b>Daftar Item Kurang:</b>',
        ...missLines,
        more,
        chestNote,
        '----------------------------------------',
        '<i>Drop item di atas ke bot. Saat tas penuh bot otomatis pindahkan ke Chest/Shulker & mencatat isinya. Begitu semua item lengkap, bot OTOMATIS mulai build!</i>'
      ].filter(Boolean).join('\n')

      const rows = [
        [
          { text: 'Cek Bahan Ulang', callback_data: `schem:mat:${bot.id}` },
          { text: '📦 Chest / Shulker', callback_data: `schem:chestmenu:${bot.id}` }
        ],
        [
          { text: '📥 Simpan ke Chest', callback_data: `schem:deposit:${bot.id}` },
          { text: 'Menu Schematic', callback_data: `schem:view:${bot.id}` }
        ]
      ]
      this.sendMessage(this.adminChatId, text, { inline_keyboard: rows })
    })

    botEvents.on('schematic_chest_stored', ({ bot, movedStacks, materials }) => {
      if (!this.notificationsEnabled) return
      const missCount = materials?.missing?.length || 0
      const text = [
        '<b>[ SISA ITEM DISIMPAN KE CHEST ]</b>',
        '----------------------------------------',
        `Bot: <code>${escapeHtml(bot.config.username || 'ISANC')}</code>`,
        `Dipindahkan: <b>${movedStacks} stack</b> ke chest`,
        `Sisa Jenis Item Kurang: <b>${missCount}</b>`,
        '----------------------------------------',
        missCount > 0
          ? '<i>Tas bot sudah longgar kembali. Silakan lanjut drop item yang kurang!</i>'
          : '<i>Semua item sudah lengkap!</i>'
      ].join('\n')
      this.sendMessage(this.adminChatId, text, {
        inline_keyboard: [[{ text: 'Menu Schematic', callback_data: `schem:view:${bot.id}` }]]
      })
    })

    botEvents.on('schematic_auto_start', ({ bot, builder }) => {
      if (!this.notificationsEnabled) return
      const text = [
        '<b>[ ITEM LENGKAP — MULAI AUTO-BUILD! ]</b>',
        '----------------------------------------',
        `Bot: <code>${escapeHtml(bot.config.username || 'ISANC')}</code>`,
        `File: <code>${escapeHtml(builder.fileName || '-')}</code>`,
        `Pojok: <code>(${builder.origin?.x}, ${builder.origin?.y}, ${builder.origin?.z})</code>`,
        `Arah: <code>${rotationLabel(builder.rotation)}</code>`,
        '----------------------------------------',
        '<i>Semua bahan lengkap & area bersih. Bot mulai membangun schematic dari bawah ke atas!</i>'
      ].join('\n')
      this.sendMessage(this.adminChatId, text, {
        inline_keyboard: [
          [
            { text: 'Pause Build', callback_data: `schem:pause:${bot.id}` },
            { text: 'Menu Schematic', callback_data: `schem:view:${bot.id}` }
          ]
        ]
      })
    })

    botEvents.on('schematic_progress', ({ bot, builder, percent, stats }) => {
      if (!this.notificationsEnabled) return
      const text = [
        `<b>[ PROGRESS SCHEMATIC: ${percent}% ]</b>`,
        '----------------------------------------',
        `Bot: <code>${escapeHtml(bot.config.username || 'ISANC')}</code>`,
        `File: <code>${escapeHtml(builder.fileName || '-')}</code>`,
        `Terpasang: <b>${stats.builtBlocks} / ${stats.totalBlocks}</b> blok`
      ].join('\n')
      this.sendMessage(this.adminChatId, text, {
        inline_keyboard: [[{ text: 'Menu Schematic', callback_data: `schem:view:${bot.id}` }]]
      })
    })

    botEvents.on('schematic_completed', ({ bot, builder, stats }) => {
      if (!this.notificationsEnabled) return
      const text = [
        '<b>[ SCHEMATIC SELESAI DIBANGUN! ]</b>',
        '----------------------------------------',
        `Bot: <code>${escapeHtml(bot.config.username || 'ISANC')}</code>`,
        `File: <code>${escapeHtml(builder.fileName || '-')}</code>`,
        `Terpasang: <b>${stats.builtBlocks} / ${stats.totalBlocks}</b> blok`,
        stats.failedBlocks ? `Gagal/Skip: <code>${stats.failedBlocks}</code> blok` : '',
        `Waktu: <code>${getWibTime()}</code>`,
        '----------------------------------------',
        '<i>Auto-build schematic telah selesai.</i>'
      ].filter(Boolean).join('\n')
      this.sendMessage(this.adminChatId, text, {
        inline_keyboard: [[{ text: 'Menu Schematic', callback_data: `schem:view:${bot.id}` }]]
      })
    })

    botEvents.on('schematic_error', ({ bot, builder, error }) => {
      if (!this.notificationsEnabled) return
      const text = [
        '<b>[ SCHEMATIC BUILD ERROR ]</b>',
        '----------------------------------------',
        `Bot: <code>${escapeHtml(bot.config.username || 'ISANC')}</code>`,
        `File: <code>${escapeHtml(builder.fileName || '-')}</code>`,
        `Error: <code>${escapeHtml(error)}</code>`
      ].join('\n')
      this.sendMessage(this.adminChatId, text, {
        inline_keyboard: [[{ text: 'Menu Schematic', callback_data: `schem:view:${bot.id}` }]]
      })
    })

    // -----------------------------------------------------------------------
    // Quarry Miner (Auto-Dig 3x2) Events
    // -----------------------------------------------------------------------
    botEvents.on('quarry_low_durability', ({ bot, dur }) => {
      if (!this.notificationsEnabled) return
      const text = [
        '<b>⚠️ [ ALERT: DURABILITY PICKAXE MAU HABIS ]</b>',
        '----------------------------------------',
        `Bot: <code>${escapeHtml(bot.config.username || 'ISANC')}</code>`,
        `Sisa Durability: <b>${dur.current} / ${dur.max}</b> (<b>${dur.percent}%</b>)`,
        'Status: <b>Jeda Gali Otomatis</b>',
        '----------------------------------------',
        '<i>Pickaxe tetap dipegang di tangan utama.</i>',
        '<b>Silakan lempar EXP Bottle ke bot sekarang!</b>',
        '<i>Ketik /dig resume setelah durability terisi kembali.</i>'
      ].join('\n')

      const keyboard = {
        inline_keyboard: [
          [{ text: 'Lanjutkan (/dig resume)', callback_data: `quarry:resume:${bot.id}` }],
          [{ text: 'Hentikan (/dig stop)', callback_data: `quarry:stop:${bot.id}` }]
        ]
      }
      this.sendMessage(this.adminChatId, text, keyboard)
    })

    botEvents.on('quarry_durability_recovered', ({ bot, dur }) => {
      if (!this.notificationsEnabled) return
      const text = [
        '<b>✅ [ DURABILITY PICKAXE PULIH ]</b>',
        '----------------------------------------',
        `Bot: <code>${escapeHtml(bot.config.username || 'ISANC')}</code>`,
        `Durability: <b>${dur.current} / ${dur.max}</b> (<b>${dur.percent}%</b>)`,
        '----------------------------------------',
        '<i>Bot otomatis melanjutkan proses penggalian 3x2.</i>'
      ].join('\n')
      this.sendMessage(this.adminChatId, text)
    })

    botEvents.on('quarry_lava_danger', ({ bot, danger }) => {
      if (!this.notificationsEnabled) return
      const text = [
        '<b>🚨 [ ALERT: BAHAYA LAVA TERDETEKSI ]</b>',
        '----------------------------------------',
        `Bot: <code>${escapeHtml(bot.config.username || 'ISANC')}</code>`,
        `Jenis: <code>${escapeHtml(danger.name)}</code>`,
        '----------------------------------------',
        '<i>Bot mundur dan berhenti menggali agar aman.</i>',
        '<i>Ketik /dig resume jika area sudah aman.</i>'
      ].join('\n')

      const keyboard = {
        inline_keyboard: [
          [{ text: 'Lanjutkan Gali', callback_data: `quarry:resume:${bot.id}` }],
          [{ text: 'Hentikan', callback_data: `quarry:stop:${bot.id}` }]
        ]
      }
      this.sendMessage(this.adminChatId, text, keyboard)
    })

    botEvents.on('quarry_slice_started', ({ bot, sliceTopY, sliceBottomY, floorY }) => {
      if (!this.notificationsEnabled) return
      const text = `⛏️ <b>[ AUTO-GALI: LAYER Y=${sliceTopY}..${sliceBottomY} ]</b>\nBot <code>${escapeHtml(bot.config.username)}</code> sedang menggali slice vertikal Y=${sliceTopY}..${sliceBottomY} (pijakan aman: Y=${floorY}).`
      this.sendMessage(this.adminChatId, text)
    })

    botEvents.on('quarry_progress', ({ bot, brokenCount, totalBlocks, percent, durability, sliceY }) => {
      if (!this.notificationsEnabled) return
      const text = `⛏️ <b>[ PROGRESS GALI: ${percent}% ]</b>\n` +
        `Bot: <code>${escapeHtml(bot.config.username)}</code> | Layer Y: <code>${sliceY}</code>\n` +
        `Tergali: <b>${brokenCount.toLocaleString('id-ID')} / ${totalBlocks.toLocaleString('id-ID')} blok</b>\n` +
        `Durability: <b>${durability ? `${durability.current}/${durability.max}` : '-'}</b>`
      this.sendMessage(this.adminChatId, text)
    })

    const quarryPauseAlert = (title, hint) => ({ bot }) => {
      if (!this.notificationsEnabled) return
      const s = bot.quarryMiner ? bot.quarryMiner.getSummary() : null
      const text = [
        `<b>[ AUTO-DIG: ${title} ]</b>`,
        '----------------------------------------',
        `Bot: <code>${escapeHtml(bot.config.username || 'ISANC')}</code>`,
        s ? `Progress: <b>${s.stats.brokenCount} / ${s.stats.totalBlocks}</b> blok` : '',
        '----------------------------------------',
        `<i>${hint}</i>`
      ].filter(Boolean).join('\n')
      this.sendMessage(this.adminChatId, text, {
        inline_keyboard: [
          [{ text: 'Lanjutkan', callback_data: `quarry:resume:${bot.id}` }],
          [{ text: 'Hentikan', callback_data: `quarry:stop:${bot.id}` }]
        ]
      })
    }

    botEvents.on('quarry_stalled', quarryPauseAlert('MACET', 'Tidak ada blok yang bisa dijangkau dari posisi bot. Pindahkan bot atau lanjutkan manual.'))
    botEvents.on('quarry_inventory_full', quarryPauseAlert('INVENTORY PENUH', 'Tas bot penuh. Jual/kosongkan dulu, lalu lanjutkan.'))
    botEvents.on('quarry_no_pickaxe', quarryPauseAlert('PICKAXE HILANG', 'Pickaxe tidak ada di tas bot. Taruh pickaxe dulu, lalu lanjutkan.'))
    botEvents.on('quarry_unsafe_floor', quarryPauseAlert('LANTAI TIDAK AMAN', 'Di bawah area tidak ada blok solid (void/cave/lava). Bot berhenti biar tidak jatuh.'))
    botEvents.on('quarry_break_failed', quarryPauseAlert('GAGAL MEMECAH BLOCK', 'Block tidak hancur setelah beberapa percobaan (kemungkinan protected/region). Bot berhenti biar tidak mukul udara terus.'))

    botEvents.on('quarry_completed', ({ bot, stats }) => {
      if (!this.notificationsEnabled) return
      const durMinutes = stats.startedAt ? Math.round((Date.now() - stats.startedAt) / 60000) : 0
      const text = [
        '<b>🎉 [ PENGGALIAN 3x2 SELESAI ]</b>',
        '----------------------------------------',
        `Bot: <code>${escapeHtml(bot.config.username || 'ISANC')}</code>`,
        `Total Blok Dihancurkan: <b>${stats.brokenCount.toLocaleString('id-ID')} blok</b>`,
        `Lama Pengerjaan: <b>${durMinutes} menit</b>`,
        '----------------------------------------',
        '<i>Area kotak bawah tanah berhasil digali bersih!</i>'
      ].join('\n')
      this.sendMessage(this.adminChatId, text)
    })
  }

  // -------------------------------------------------------------------------
  // Long Polling Loop
  // -------------------------------------------------------------------------
  async _pollLoop () {
    let delay = 1000
    while (this.running) {
      try {
        const res = await this._api('getUpdates', {
          offset: this.offset,
          timeout: 25,
          allowed_updates: ['message', 'callback_query']
        })

        if (res && res.ok && Array.isArray(res.result)) {
          delay = 500
          for (const update of res.result) {
            this.offset = update.update_id + 1
            await this._handleUpdate(update)
          }
        } else {
          delay = Math.min(delay * 1.5, 5000)
        }
      } catch (e) {
        delay = 3000
      }
      await new Promise(r => setTimeout(r, delay))
    }
  }

  // -------------------------------------------------------------------------
  // Update Dispatcher
  // -------------------------------------------------------------------------
  async _handleUpdate (update) {
    if (update.message) {
      await this._handleMessage(update.message)
    } else if (update.callback_query) {
      await this._handleCallback(update.callback_query)
    }
  }

  async _handleMessage (msg) {
    const chatId = String(msg.chat.id)
    const text = (msg.text || '').trim()

    // Cek otorisasi
    if (chatId !== this.adminChatId) {
      await this.sendMessage(chatId, '⛔ <b>Akses Ditolak</b>\nBot controller ini khusus pemilik ISANC.')
      return
    }

    if (text === '/cancel') {
      this.pendingInput.delete(chatId)
      await this.sendMessage(chatId, '🚫 <i>Aksi input dibatalkan.</i>', this._buildMainMenuMarkup())
      return
    }

    // Upload file schematic langsung via Telegram Document (.litematic / .schem / .schematic / .mcstructure)
    if (msg.document) {
      await this._handleSchematicDocument(chatId, msg.document)
      return
    }

    // Cek apakah ada input chat/command yang ditunggu
    if (this.pendingInput.has(chatId)) {
      const pending = this.pendingInput.get(chatId)
      this.pendingInput.delete(chatId)

      if (pending.action === 'set_discord_webhook') {
        const url = text.trim()
        if (!url.startsWith('https://discord.com/api/webhooks/')) {
          await this.sendMessage(chatId, '❌ Format URL Discord Webhook tidak valid.\nHarus diawali <code>https://discord.com/api/webhooks/...</code>', this._buildMainMenuMarkup())
          return
        }
        setDiscordWebhook(url)
        await this.sendMessage(chatId, '✅ <b>Discord Webhook berhasil disimpan!</b>\nBot akan langsung mengirim alert embed ke Discord setiap ada player lain masuk ke render distance.', this._buildMainMenuMarkup())
        return
      }

      const bot = getBot(pending.botId)
      if (!bot) {
        await this.sendMessage(chatId, '❌ <i>Bot sudah tidak aktif.</i>', this._buildMainMenuMarkup())
        return
      }

      if (pending.action === 'schem_origin') {
        const coord = parseCoordInput(text, bot)
        if (!coord) {
          this.pendingInput.set(chatId, pending)
          await this.sendMessage(
            chatId,
            '❌ Format koordinat tidak dikenali.\nKirim contoh: <code>32424 -54 543534</code> atau <code>x 32424 z 543534 y -54</code> atau ketik <code>here</code>.\n<i>Ketik /cancel untuk batal.</i>'
          )
          return
        }
        try {
          bot.schematicBuilder.setOrigin(coord.x, coord.y, coord.z)
          const { text: originTxt, markup } = this._renderOriginMenu(bot.id)
          await this.sendMessage(
            chatId,
            `✅ <b>Koordinat pojok schematic disimpan!</b>\nPatokan (${bot.schematicBuilder.cornerAnchor.toUpperCase()}): <code>(${coord.x}, ${coord.y}, ${coord.z})</code>\n\n` + originTxt,
            markup
          )
        } catch (err) {
          await this.sendMessage(chatId, `❌ Gagal mengatur pojok schematic: <code>${escapeHtml(err.message)}</code>`)
        }
        return
      }

      if (pending.action === 'schem_chest') {
        const coords = parseMultiCoordInput(text, bot)
        if (coords.length === 0) {
          this.pendingInput.set(chatId, pending)
          await this.sendMessage(
            chatId,
            '❌ Format koordinat chest tidak dikenali.\nKirim 1 atau banyak chest sekaligus (1 baris = 1 chest):\n<code>-199205 -52 112746\n-199205 -52 112748\n-199205 -52 112750\n-199205 -52 112752</code>\n<i>Ketik /cancel untuk batal.</i>'
          )
          return
        }
        try {
          const added = bot.schematicBuilder.addSupplyChestsBatch(coords)
          const coordSummary = coords.map((c, i) => `${i + 1}. <code>(${c.x}, ${c.y}, ${c.z})</code>`).join('\n')
          await this.sendMessage(
            chatId,
            `✅ <b>${added.length} chest penyimpanan ditambahkan!</b> (Total terdaftar: ${bot.schematicBuilder.supplyChests.length} chest)\n${coordSummary}`
          )
          // Jika tas sudah hampir penuh, langsung simpan sisa item ke chest
          const mat = bot.schematicBuilder.transformed ? bot.schematicBuilder.checkMaterials() : null
          if (mat && mat.inventoryOccupiedSlots >= 28 && !mat.ready) {
            await bot.schematicBuilder.depositExcessToChest()
          }
          const { text: menuTxt, markup } = this._renderChestMenu(bot.id)
          await this.sendMessage(chatId, menuTxt, markup)
        } catch (err) {
          await this.sendMessage(chatId, `❌ Gagal menambah chest: <code>${escapeHtml(err.message)}</code>`)
        }
        return
      }

      if (pending.action === 'set_pay_target') {
        const targetUsername = text.replace(/[^a-zA-Z0-9_]/g, '').trim()
        if (!targetUsername) {
          await this.sendMessage(chatId, '❌ Username tidak valid. Gunakan huruf/angka/underscore.')
          return
        }
        bot.setAutoPayTarget(targetUsername)
        await this.sendMessage(
          chatId,
          `✅ Target Auto-Pay diatur ke: <b>${targetUsername}</b>\nSetiap 10 menit, bot akan keluar container /sell, cek saldo via /bal, transfer via /pay ${targetUsername} [jumlah], lalu kembali ke /sell.`,
          {
            inline_keyboard: [
              [
                { text: `💸 Auto-Pay: ${bot.autoPay ? 'ON' : 'OFF'}`, callback_data: `bot:autopay:${bot.id}` },
                { text: '🎮 Kontrol Bot', callback_data: `bot:view:${bot.id}` }
              ]
            ]
          }
        )
        return
      }

      bot.chatSend(text)
      const isCmd = text.startsWith('/')
      await this.sendMessage(
        chatId,
        `✅ ${isCmd ? '<b>Command</b>' : '<b>Pesan</b>'} terkirim ke <b>${bot.config.username}</b>:\n<code>${text}</code>`,
        {
          inline_keyboard: [
            [
              { text: '💬 Kirim Lagi', callback_data: `bot:chat:${bot.id}` },
              { text: '🎮 Kontrol Bot', callback_data: `bot:view:${bot.id}` }
            ]
          ]
        }
      )
      return
    }

    // Command handling
    if (text === '/start' || text === '/menu' || text === '/dashboard') {
      const { text: txt, markup } = this._renderDashboard()
      await this.sendMessage(chatId, txt, markup)
    } else if (text === '/bots' || text === '/status') {
      const { text: txt, markup } = this._renderBotsList()
      await this.sendMessage(chatId, txt, markup)
    } else if (text === '/servers') {
      const { text: txt, markup } = this._renderServersList()
      await this.sendMessage(chatId, txt, markup)
    } else if (text === '/schematic' || text === '/schem') {
      const bots = listBots()
      if (bots.length === 0) {
        await this.sendMessage(chatId, '❌ Tidak ada bot aktif. Hubungkan bot dulu lewat /servers.')
        return
      }
      const { text: txt, markup } = this._renderSchematicMenu(bots[0].id)
      await this.sendMessage(chatId, txt, markup)
    } else if (text.startsWith('/setpojok') || text.startsWith('/pojok')) {
      const bots = listBots()
      if (bots.length === 0) {
        await this.sendMessage(chatId, '❌ Tidak ada bot aktif. Hubungkan bot dulu lewat /servers.')
        return
      }
      const bot = getBot(bots[0].id)
      const arg = text.replace(/^\/(?:setpojok|pojok)/i, '').trim()
      if (!arg) {
        const { text: txt, markup } = this._renderOriginMenu(bot.id)
        await this.sendMessage(chatId, txt, markup)
        return
      }
      const coord = parseCoordInput(arg, bot)
      if (!coord) {
        await this.sendMessage(
          chatId,
          '❌ Format koordinat pojok tidak dikenali.\nContoh:\n• <code>/setpojok 32424 -54 543534</code>\n• <code>/setpojok x 32424 z 543534 y -54</code>\n• <code>/setpojok here</code>'
        )
        return
      }
      bot.schematicBuilder.setOrigin(coord.x, coord.y, coord.z)
      const { text: txt, markup } = this._renderOriginMenu(bot.id)
      await this.sendMessage(chatId, `✅ Pojok schematic diatur ke <code>(${coord.x}, ${coord.y}, ${coord.z})</code>!\n\n` + txt, markup)
    } else if (text.startsWith('/setchest') || text.startsWith('/chest')) {
      const bots = listBots()
      if (bots.length === 0) {
        await this.sendMessage(chatId, '❌ Tidak ada bot aktif.')
        return
      }
      const bot = getBot(bots[0].id)
      const arg = text.replace(/^\/(?:setchest|chest)/i, '').trim()
      if (!arg) {
        const { text: txt, markup } = this._renderChestMenu(bot.id)
        await this.sendMessage(chatId, txt, markup)
        return
      }
      const coords = parseMultiCoordInput(arg, bot)
      if (coords.length === 0) {
        this.pendingInput.set(chatId, { action: 'schem_chest', botId: bot.id })
        await this.sendMessage(
          chatId,
          '📦 Kirim 1 atau banyak koordinat chest sekaligus (1 baris = 1 chest):\n<code>-199205 -52 112746\n-199205 -52 112748\n-199205 -52 112750\n-199205 -52 112752</code>'
        )
        return
      }
      const added = bot.schematicBuilder.addSupplyChestsBatch(coords)
      const { text: txt, markup } = this._renderChestMenu(bot.id)
      await this.sendMessage(chatId, `✅ <b>${added.length} chest ditambahkan!</b> (Total: ${bot.schematicBuilder.supplyChests.length} chest)\n\n` + txt, markup)
    } else if (text.startsWith('/setdiscord') || text.startsWith('/discord')) {
      const url = text.replace(/^\/(?:setdiscord|discord)/, '').trim()
      if (!url) {
        this.pendingInput.set(chatId, { action: 'set_discord_webhook' })
        const cur = getDiscordWebhook()
        await this.sendMessage(
          chatId,
          `🔗 <b>PENGATURAN DISCORD WEBHOOK</b>\n━━━━━━━━━━━━━━━━━━━━\nStatus saat ini: <code>${cur ? 'Terpasang' : 'Belum diatur'}</code>\n\nKirimkan URL Discord Webhook kamu untuk menerima notifikasi player sekitar:`
        )
        return
      }
      if (!url.startsWith('https://discord.com/api/webhooks/')) {
        await this.sendMessage(chatId, '❌ Format URL Discord Webhook tidak valid.\nHarus diawali <code>https://discord.com/api/webhooks/...</code>')
        return
      }
      setDiscordWebhook(url)
      await this.sendMessage(chatId, '✅ <b>Discord Webhook berhasil disimpan!</b>\nSetiap ada player masuk render bot, bot akan langsung mengirim notifikasi embed ke Discord.')
    } else if (text.startsWith('/say ') || text.startsWith('/cmd ')) {
      const bots = listBots()
      if (bots.length === 0) {
        await this.sendMessage(chatId, '❌ Tidak ada bot yang aktif saat ini.')
        return
      }
      const raw = text.slice(5).trim()
      const bot = getBot(bots[0].id)
      if (bot) {
        bot.chatSend(raw)
        await this.sendMessage(chatId, `✅ Terkirim ke <b>${bot.config.username}</b>:\n<code>${raw}</code>`)
      }
    } else if (/^\/dig\b/i.test(text)) {
      const parts = text.split(/\s+/).slice(1)
      const sub = (parts[0] || '').toLowerCase()
      const bots = listBots()
      if (bots.length === 0) {
        await this.sendMessage(chatId, '❌ Tidak ada bot aktif. Hubungkan bot dulu lewat /servers.')
        return
      }
      if (['stop', 'pause', 'resume', 'status'].includes(sub)) {
        const bot = getBot(bots[0].id)
        if (sub === 'stop') {
          bot.quarryMiner.stop()
          await this.sendMessage(chatId, `🛑 Penggalian bot <b>${escapeHtml(bot.config.username)}</b> dihentikan.`)
        } else if (sub === 'pause') {
          bot.quarryMiner.pause('user')
          await this.sendMessage(chatId, `⏸️ Penggalian bot <b>${escapeHtml(bot.config.username)}</b> dijeda.`)
        } else if (sub === 'resume') {
          bot.quarryMiner.resume()
          await this.sendMessage(chatId, `▶️ Penggalian bot <b>${escapeHtml(bot.config.username)}</b> dilanjutkan.`)
        } else {
          const s = bot.quarryMiner.getSummary()
          const dur = s.stats.durability ? `\nDurability Pickaxe: <b>${s.stats.durability.current}/${s.stats.durability.max}</b> (${s.stats.durability.percent}%)` : ''
          const area = s.area ? `\nArea: <code>X ${s.area.minX}..${s.area.maxX} | Y ${s.area.minY}..${s.area.maxY} | Z ${s.area.minZ}..${s.area.maxZ}</code>` : ''
          const pct = s.stats.totalBlocks ? Math.min(100, Math.round((s.stats.brokenCount / s.stats.totalBlocks) * 100)) : 0
          await this.sendMessage(chatId, [
            '<b>⛏️ STATUS AUTO-DIG</b>',
            '----------------------------------------',
            `Bot: <code>${escapeHtml(bot.config.username)}</code>`,
            `State: <b>${s.state.toUpperCase()}</b>${s.pauseReason ? ` (${s.pauseReason})` : ''}`,
            `Progress: <b>${s.stats.brokenCount.toLocaleString('id-ID')} / ${s.stats.totalBlocks.toLocaleString('id-ID')} blok</b> (${pct}%)` + dur + area
          ].join('\n'))
        }
        return
      }
      const nums = parts.join(' ').match(/-?\d+/g)
      if (!nums || nums.length !== 6) {
        await this.sendMessage(chatId, [
          '⛏️ <b>AUTO-DIG 3x2 (SHARD PICKAXE)</b>',
          'Format: <code>/dig x1 y1 z1 x2 y2 z2</code>',
          'Contoh: <code>/dig -199353 -50 111946 -199294 -36 112006</code>',
          '',
          'Bot menggali <b>atap ke bawah</b> dengan area 3 lebar x 2 tinggi per pukulan.',
          'Pickaxe otomatis dipegang; jika durability kritis, alert dikirim ke sini.',
          '',
          '<code>/dig status</code> · <code>/dig pause</code> · <code>/dig resume</code> · <code>/dig stop</code>'
        ].join('\n'))
        return
      }
      const [x1, y1, z1, x2, y2, z2] = nums.map(Number)
      const bot = getBot(bots[0].id)
      const pick = bot.inventory.find(i => {
        const n = String(i?.name || '').toLowerCase()
        return n.includes('pickaxe') || n.includes('drill')
      })
      if (!pick) {
        await this.sendMessage(chatId, '❌ <b>Pickaxe tidak ditemukan di inventory bot!</b>\nPastikan pickaxe ada di hotbar/tas sebelum memulai /dig.')
        return
      }
      await this.sendMessage(chatId, [
        '⛏️ <b>MEMULAI AUTO-DIG 3x2</b>',
        '----------------------------------------',
        `Bot: <code>${escapeHtml(bot.config.username)}</code>`,
        `Area: <code>X ${Math.min(x1, x2)}..${Math.max(x1, x2)} | Y ${Math.min(y1, y2)}..${Math.max(y1, y2)} | Z ${Math.min(z1, z2)}..${Math.max(z1, z2)}</code>`,
        `Arah: <b>Atap → Bawah</b> (slice 2 blok vertikal)`,
        '<i>Bot berdiri di lantai aman di luar area 3x3, kepala lurus ke depan, dan berhenti otomatis jika ada lava / durability habis.</i>'
      ].join('\n'))
      bot.quarryMiner.start(x1, y1, z1, x2, y2, z2).catch(async err => {
        await this.sendMessage(chatId, `❌ Gagal memulai auto-dig: <code>${escapeHtml(err.message)}</code>`)
      })
    } else if (/^\/proxy\b/i.test(text)) {
      const arg = text.replace(/^\/proxy\b/i, '').trim()
      if (arg) {
        try {
          const added = proxyPool.add(arg)
          const tested = await proxyPool.test(added.id, { probeHost: 'Donutsmp.net', probePort: 19132 })
          await this.sendMessage(chatId, `🌐 Proxy ditambahkan & dites:\n<code>${escapeHtml(tested.host)}:${tested.port}</code>\nStatus: <b>${escapeHtml(tested.status)}</b> (${tested.pingMs >= 0 ? tested.pingMs + 'ms' : '-'})`)
        } catch (err) {
          await this.sendMessage(chatId, `❌ Gagal tambah proxy: <code>${escapeHtml(err.message)}</code>`)
        }
        return
      }
      const { text: ptxt, markup } = this._renderProxyMenu()
      await this.sendMessage(chatId, ptxt, markup)
    } else {
      // Default: buka menu dashboard
      const { text: txt, markup } = this._renderDashboard()
      await this.sendMessage(chatId, txt, markup)
    }
  }

  // -------------------------------------------------------------------------
  // Callback Query (Button Clicks) Handling
  // -------------------------------------------------------------------------
  async _handleCallback (cb) {
    const chatId = String(cb.message?.chat?.id || '')
    const msgId = cb.message?.message_id
    const data = cb.data || ''

    if (chatId !== this.adminChatId) {
      await this.answerCallback(cb.id, 'Akses ditolak', true)
      return
    }

    // 1. Menu Navigasi
    if (data === 'menu:main') {
      await this.answerCallback(cb.id)
      const { text, markup } = this._renderDashboard()
      await this.editMessage(chatId, msgId, text, markup)
    } else if (data === 'menu:bots') {
      await this.answerCallback(cb.id)
      const { text, markup } = this._renderBotsList()
      await this.editMessage(chatId, msgId, text, markup)
    } else if (data === 'menu:servers') {
      await this.answerCallback(cb.id)
      const { text, markup } = this._renderServersList()
      await this.editMessage(chatId, msgId, text, markup)
    } else if (data === 'menu:schematic') {
      await this.answerCallback(cb.id)
      const { text, markup } = this._renderSchematicHub()
      await this.editMessage(chatId, msgId, text, markup)
    } else if (data === 'menu:refresh') {
      await this.answerCallback(cb.id, 'Status disegarkan!')
      const { text, markup } = this._renderDashboard()
      await this.editMessage(chatId, msgId, text, markup)
    } else if (data === 'menu:setdiscord') {
      await this.answerCallback(cb.id)
      this.pendingInput.set(chatId, { action: 'set_discord_webhook' })
      const cur = getDiscordWebhook()
      const text = [
        '🔗 <b>PENGATURAN DISCORD WEBHOOK</b>',
        '━━━━━━━━━━━━━━━━━━━━',
        `Status: <code>${cur ? '✅ Terpasang' : '❌ Belum diatur'}</code>`,
        '',
        'Kirimkan URL Discord Webhook channel kamu:',
        '<i>Format: https://discord.com/api/webhooks/...</i>',
        '',
        '<i>Ketik /cancel untuk membatalkan.</i>'
      ].join('\n')
      await this.sendMessage(chatId, text, {
        inline_keyboard: [[{ text: '🚫 Batal', callback_data: 'menu:main' }]]
      })
    } else if (data === 'menu:notif:toggle') {
      this.notificationsEnabled = !this.notificationsEnabled
      await this.answerCallback(cb.id, `Notifikasi: ${this.notificationsEnabled ? 'ON' : 'OFF'}`)
      const { text, markup } = this._renderDashboard()
      await this.editMessage(chatId, msgId, text, markup)
    } else if (data === 'menu:proxies') {
      await this.answerCallback(cb.id)
      const { text, markup } = this._renderProxyMenu()
      await this.editMessage(chatId, msgId, text, markup)
    } else if (data === 'proxy:testall') {
      await this.answerCallback(cb.id, 'Menguji semua proxy SOCKS5 UDP...')
      await proxyPool.testAll({ probeHost: 'Donutsmp.net', probePort: 19132 })
      const { text, markup } = this._renderProxyMenu()
      await this.editMessage(chatId, msgId, text, markup)
    }

    // 2. Kontrol Bot Satuan
    else if (data.startsWith('bot:view:')) {
      const botId = data.split(':')[2]
      await this.answerCallback(cb.id)
      const { text, markup } = this._renderBotDetail(botId)
      await this.editMessage(chatId, msgId, text, markup)
    } else if (data.startsWith('bot:conn:')) {
      const botId = data.split(':')[2]
      const bot = getBot(botId)
      if (!bot) {
        await this.answerCallback(cb.id, 'Bot tidak ditemukan!', true)
        return
      }
      bot.connect()
      await this.answerCallback(cb.id, `Menghubungkan ${bot.config.username}...`)
      setTimeout(async () => {
        const { text, markup } = this._renderBotDetail(botId)
        await this.editMessage(chatId, msgId, text, markup)
      }, 1000)
    } else if (data.startsWith('bot:reconn:')) {
      const botId = data.split(':')[2]
      const bot = getBot(botId)
      if (!bot) {
        await this.answerCallback(cb.id, 'Bot tidak ditemukan!', true)
        return
      }
      bot.connect()
      await this.answerCallback(cb.id, `Mencoba reconnect ${bot.config.username}...`)
    } else if (data.startsWith('bot:disc:')) {
      const botId = data.split(':')[2]
      const bot = getBot(botId)
      if (!bot) {
        await this.answerCallback(cb.id, 'Bot tidak ditemukan!', true)
        return
      }
      bot.disconnect()
      await this.answerCallback(cb.id, `Memutus ${bot.config.username}...`)
      const { text, markup } = this._renderBotDetail(botId)
      await this.editMessage(chatId, msgId, text, markup)
    } else if (data.startsWith('bot:respawn:')) {
      const botId = data.split(':')[2]
      const bot = getBot(botId)
      if (!bot) {
        await this.answerCallback(cb.id, 'Bot tidak ditemukan!', true)
        return
      }
      bot.requestRespawn()
      await this.answerCallback(cb.id, 'Request respawn terkirim!')
      setTimeout(async () => {
        const { text, markup } = this._renderBotDetail(botId)
        await this.editMessage(chatId, msgId, text, markup)
      }, 1000)
    } else if (data.startsWith('bot:afk:')) {
      const botId = data.split(':')[2]
      const bot = getBot(botId)
      if (!bot) {
        await this.answerCallback(cb.id, 'Bot tidak ditemukan!', true)
        return
      }
      const nextAfk = !bot.afk
      bot.setAfk(nextAfk)
      await this.answerCallback(cb.id, `AFK mode: ${nextAfk ? 'ON' : 'OFF'}`)
      const { text, markup } = this._renderBotDetail(botId)
      await this.editMessage(chatId, msgId, text, markup)
    } else if (data.startsWith('bot:autosell:')) {
      const botId = data.split(':')[2]
      const bot = getBot(botId)
      if (!bot) {
        await this.answerCallback(cb.id, 'Bot tidak ditemukan!', true)
        return
      }
      const nextSell = bot.setAutoSell(!bot.autoSell)
      await this.answerCallback(cb.id, `Auto-sell: ${nextSell ? 'ON' : 'OFF'}`)
      const { text, markup } = this._renderBotDetail(botId)
      await this.editMessage(chatId, msgId, text, markup)
    } else if (data.startsWith('bot:sellnow:')) {
      const botId = data.split(':')[2]
      const bot = getBot(botId)
      if (!bot) {
        await this.answerCallback(cb.id, 'Bot tidak ditemukan!', true)
        return
      }
      await this.answerCallback(cb.id, 'Menjalankan /sell sekarang...')
      bot.executeSellOnce()
    } else if (data.startsWith('bot:autopay:')) {
      const botId = data.split(':')[2]
      const bot = getBot(botId)
      if (!bot) {
        await this.answerCallback(cb.id, 'Bot tidak ditemukan!', true)
        return
      }
      if (!bot.autoPay && !bot.autoPayTarget) {
        await this.answerCallback(cb.id)
        this.pendingInput.set(chatId, { action: 'set_pay_target', botId })
        const text = [
          '🎯 <b>ATUR TARGET AUTO-PAY</b>',
          '━━━━━━━━━━━━━━━━━━━━',
          `Bot: <b>${bot.config.username}</b>`,
          '',
          'Ketik <b>username Minecraft akun utama</b> yang akan menerima uang (contoh: <code>SannBets</code>):'
        ].join('\n')
        await this.sendMessage(chatId, text, {
          inline_keyboard: [[{ text: '🚫 Batal', callback_data: `bot:view:${botId}` }]]
        })
        return
      }
      const nextPay = bot.setAutoPay(!bot.autoPay)
      await this.answerCallback(cb.id, `Auto-pay: ${nextPay ? 'ON' : 'OFF'}`)
      const { text, markup } = this._renderBotDetail(botId)
      await this.editMessage(chatId, msgId, text, markup)
    } else if (data.startsWith('bot:setpaytarget:')) {
      const botId = data.split(':')[2]
      const bot = getBot(botId)
      if (!bot) {
        await this.answerCallback(cb.id, 'Bot tidak ditemukan!', true)
        return
      }
      await this.answerCallback(cb.id)
      this.pendingInput.set(chatId, { action: 'set_pay_target', botId })
      const text = [
        '🎯 <b>ATUR TARGET AUTO-PAY</b>',
        '━━━━━━━━━━━━━━━━━━━━',
        `Bot: <b>${bot.config.username}</b>`,
        `Target Sekarang: <code>${bot.autoPayTarget || 'Belum diatur'}</code>`,
        '',
        'Ketik <b>username Minecraft akun utama</b> yang akan menerima uang:',
        '<i>Contoh: SannBets</i>',
        '',
        '<i>Ketik /cancel untuk membatalkan.</i>'
      ].join('\n')
      await this.sendMessage(chatId, text, {
        inline_keyboard: [[{ text: '🚫 Batal', callback_data: `bot:view:${botId}` }]]
      })
    } else if (data.startsWith('bot:paynow:')) {
      const botId = data.split(':')[2]
      const bot = getBot(botId)
      if (!bot) {
        await this.answerCallback(cb.id, 'Bot tidak ditemukan!', true)
        return
      }
      if (!bot.autoPayTarget) {
        await this.answerCallback(cb.id, 'Atur target pay dulu!', true)
        return
      }
      await this.answerCallback(cb.id, 'Cek saldo & bayar sekarang...')
      bot.checkBalanceAndPay(true)
    } else if (data.startsWith('bot:autorecon:')) {
      const botId = data.split(':')[2]
      const bot = getBot(botId)
      if (!bot) {
        await this.answerCallback(cb.id, 'Bot tidak ditemukan!', true)
        return
      }
      const nextRecon = bot.setAutoReconnect(!bot.autoReconnect)
      await this.answerCallback(cb.id, `Auto-reconnect: ${nextRecon ? 'ON' : 'OFF'}`)
      const { text, markup } = this._renderBotDetail(botId)
      await this.editMessage(chatId, msgId, text, markup)
    } else if (data.startsWith('bot:jump:')) {
      const botId = data.split(':')[2]
      const bot = getBot(botId)
      if (bot) bot.jump()
      await this.answerCallback(cb.id, '⬆️ Melompat!')
    } else if (data.startsWith('bot:atk:')) {
      const botId = data.split(':')[2]
      const bot = getBot(botId)
      if (bot) bot.attack()
      await this.answerCallback(cb.id, '⚔️ Attack!')
    } else if (data.startsWith('bot:chat:')) {
      const botId = data.split(':')[2]
      const bot = getBot(botId)
      if (!bot) {
        await this.answerCallback(cb.id, 'Bot tidak ditemukan!', true)
        return
      }
      await this.answerCallback(cb.id)
      this.pendingInput.set(chatId, { action: 'chat', botId })
      const text = [
        `💬 <b>KIRIM CHAT / COMMAND</b>`,
        '━━━━━━━━━━━━━━━━━━━━',
        `Target Bot: <b>${bot.config.username}</b>`,
        '',
        'Ketik pesan yang ingin dikirim ke server:',
        '• Pesan biasa: <code>halo semua</code>',
        '• Command: <code>/bal</code>, <code>/spawn</code>, <code>/pay</code>',
        '',
        '<i>Ketik /cancel untuk membatalkan.</i>'
      ].join('\n')
      await this.sendMessage(chatId, text, {
        inline_keyboard: [[{ text: '🚫 Batal', callback_data: `bot:view:${botId}` }]]
      })
    } else if (data.startsWith('bot:delete:')) {
      const botId = data.split(':')[2]
      removeBot(botId)
      await this.answerCallback(cb.id, 'Bot telah dihapus.')
      const { text, markup } = this._renderBotsList()
      await this.editMessage(chatId, msgId, text, markup)
    }

    // 3. Connect dari Server Tersimpan
    else if (data.startsWith('server:launch:')) {
      const srvId = data.split(':')[2]
      const servers = readServers()
      const srv = servers.find(s => s.id === srvId)
      if (!srv) {
        await this.answerCallback(cb.id, 'Server tidak ditemukan!', true)
        return
      }
      const newBotId = createBot({
        host: srv.host,
        port: srv.port,
        version: srv.version,
        username: srv.username,
        offline: srv.offline,
        autoReconnect: true
      })
      await this.answerCallback(cb.id, `🚀 Meluncurkan ${srv.username}...`)
      setTimeout(async () => {
        const { text, markup } = this._renderBotDetail(newBotId)
        await this.editMessage(chatId, msgId, text, markup)
      }, 1000)
    }

    // 4. Quarry Miner Callbacks
    else if (data.startsWith('quarry:')) {
      const [, action, botId] = data.split(':')
      const bot = getBot(botId)
      if (!bot) {
        await this.answerCallback(cb.id, 'Bot tidak ditemukan!', true)
        return
      }
      if (action === 'resume') {
        bot.quarryMiner.resume()
        await this.answerCallback(cb.id, '▶️ Penggalian dilanjutkan')
      } else if (action === 'stop') {
        bot.quarryMiner.stop()
        await this.answerCallback(cb.id, '🛑 Penggalian dihentikan')
      } else if (action === 'pause') {
        bot.quarryMiner.pause('user')
        await this.answerCallback(cb.id, '⏸️ Penggalian dijeda')
      } else {
        await this.answerCallback(cb.id)
      }
      const s = bot.quarryMiner.getSummary()
      const pct = s.stats.totalBlocks ? Math.min(100, Math.round((s.stats.brokenCount / s.stats.totalBlocks) * 100)) : 0
      await this.editMessage(chatId, msgId, [
        '<b>⛏️ KONTROL AUTO-DIG</b>',
        '----------------------------------------',
        `Bot: <code>${escapeHtml(bot.config.username)}</code>`,
        `State: <b>${s.state.toUpperCase()}</b>${s.pauseReason ? ` (${s.pauseReason})` : ''}`,
        `Progress: <b>${s.stats.brokenCount.toLocaleString('id-ID')} / ${s.stats.totalBlocks.toLocaleString('id-ID')} blok</b> (${pct}%)`,
        s.stats.durability ? `Durability: <b>${s.stats.durability.current}/${s.stats.durability.max}</b>` : ''
      ].filter(Boolean).join('\n'), {
        inline_keyboard: [[
          { text: 'Pause', callback_data: `quarry:pause:${bot.id}` },
          { text: 'Stop', callback_data: `quarry:stop:${bot.id}` }
        ]]
      })
    }

    // 4. Schematic Auto-Builder Callbacks
    else if (data.startsWith('schem:')) {
      await this._handleSchematicCallback(cb, chatId, msgId, data)
    }
  }

  async _handleSchematicDocument (chatId, doc) {
    const fileName = doc.file_name || 'schematic.litematic'
    const ext = path.extname(fileName).toLowerCase()
    if (!SUPPORTED_EXTENSIONS.includes(ext)) {
      await this.sendMessage(
        chatId,
        `❌ Format file <code>${escapeHtml(fileName)}</code> tidak didukung.\nFormat yang didukung: <code>${SUPPORTED_EXTENSIONS.join(', ')}</code>`
      )
      return
    }

    try {
      const fileInfo = await this._api('getFile', { file_id: doc.file_id })
      if (!fileInfo || !fileInfo.ok || !fileInfo.result?.file_path) {
        await this.sendMessage(chatId, '❌ Gagal mengambil info file dari Telegram.')
        return
      }
      const fileUrl = `https://api.telegram.org/file/bot${this.token}/${fileInfo.result.file_path}`
      const res = await fetch(fileUrl, { signal: AbortSignal.timeout(30000) })
      if (!res.ok) throw new Error(`HTTP ${res.status}`)
      const buf = Buffer.from(await res.arrayBuffer())
      const saved = saveSchematicBuffer(fileName, buf)

      // Tentukan target bot: dari pendingInput atau bot pertama yang aktif
      const pending = this.pendingInput.get(chatId)
      if (pending && pending.action === 'schem_upload') {
        this.pendingInput.delete(chatId)
      }
      const targetBotId = (pending && pending.botId) || (listBots()[0] && listBots()[0].id)
      const bot = targetBotId ? getBot(targetBotId) : null

      if (!bot) {
        await this.sendMessage(
          chatId,
          `✅ File <code>${escapeHtml(saved.fileName)}</code> berhasil disimpan ke <code>data/schematics/</code>.\nHubungkan bot terlebih dahulu lalu buka menu <b>Schematic Builder</b>.`
        )
        return
      }

      const summary = await bot.schematicBuilder.loadSchematic(saved.fileName, saved.path)
      this.pendingInput.set(chatId, { action: 'schem_origin', botId: bot.id })

      const dims = summary.dimensions
        ? `${summary.dimensions.width} x ${summary.dimensions.height} x ${summary.dimensions.length}`
        : '-'
      const text = [
        '✅ <b>SCHEMATIC BERHASIL DIMUAT!</b>',
        '----------------------------------------',
        `Bot: <code>${escapeHtml(bot.config.username)}</code>`,
        `File: <code>${escapeHtml(saved.fileName)}</code>`,
        `Ukuran (P x T x L): <code>${dims}</code>`,
        `Total Block: <b>${summary.stats.totalBlocks}</b>`,
        '----------------------------------------',
        'Sekarang kirim <b>koordinat pojok schematic (dan Y paling bawah)</b>:',
        '• Contoh 1: <code>32424 -54 543534</code> (X Y Z)',
        '• Contoh 2: <code>x 32424 z 543534 y -54</code>',
        '• Atau ketik <code>here</code> untuk posisi bot sekarang.',
        '',
        '<i>Ketik /cancel untuk membatalkan.</i>'
      ].join('\n')

      await this.sendMessage(chatId, text, {
        inline_keyboard: [[{ text: 'Buka Menu Schematic', callback_data: `schem:view:${bot.id}` }]]
      })
    } catch (err) {
      await this.sendMessage(chatId, `❌ Gagal memproses file schematic: <code>${escapeHtml(err.message)}</code>`)
    }
  }

  async _handleSchematicCallback (cb, chatId, msgId, data) {
    const parts = data.split(':')
    const action = parts[1]
    const botId = parts[2]
    const extra = parts.slice(3).join(':')

    const bot = getBot(botId)
    if (!bot) {
      await this.answerCallback(cb.id, 'Bot tidak ditemukan!', true)
      return
    }
    const sb = bot.schematicBuilder

    if (action === 'view') {
      await this.answerCallback(cb.id)
      const { text, markup } = this._renderSchematicMenu(botId)
      await this.editMessage(chatId, msgId, text, markup)
    } else if (action === 'files') {
      await this.answerCallback(cb.id)
      this.pendingInput.set(chatId, { action: 'schem_upload', botId })
      const { text, markup } = this._renderSchematicFilesList(botId)
      await this.editMessage(chatId, msgId, text, markup)
    } else if (action === 'load') {
      const idx = Number(extra)
      const files = listSavedSchematics()
      const picked = files[idx]
      if (!picked) {
        await this.answerCallback(cb.id, 'File tidak ditemukan!', true)
        return
      }
      try {
        await sb.loadSchematic(picked.fileName, picked.path)
        await this.answerCallback(cb.id, `Memuat ${picked.fileName}...`)
        this.pendingInput.set(chatId, { action: 'schem_origin', botId })
        const dims = sb.transformed ? `${sb.transformed.width}x${sb.transformed.height}x${sb.transformed.length}` : '-'
        const text = [
          '📐 <b>ATUR KOORDINAT POJOK SCHEMATIC</b>',
          '----------------------------------------',
          `File: <code>${escapeHtml(picked.fileName)}</code> (${dims}, ${sb.stats.totalBlocks} blok)`,
          '',
          'Kirim koordinat <b>pojok schematic + Y paling bawah</b>:',
          '• Contoh: <code>32424 -54 543534</code>',
          '• Atau: <code>x 32424 z 543534 y -54</code>',
          '• Atau ketik <code>here</code> (pakai posisi bot sekarang).',
          '',
          '<i>Ketik /cancel untuk batal.</i>'
        ].join('\n')
        await this.sendMessage(chatId, text, {
          inline_keyboard: [[{ text: 'Buka Menu Schematic', callback_data: `schem:view:${botId}` }]]
        })
      } catch (err) {
        await this.answerCallback(cb.id, 'Gagal load: ' + err.message, true)
      }
    } else if (action === 'originmenu') {
      await this.answerCallback(cb.id)
      const { text, markup } = this._renderOriginMenu(botId)
      await this.editMessage(chatId, msgId, text, markup)
    } else if (action === 'originhere') {
      if (!bot.position) {
        await this.answerCallback(cb.id, 'Posisi bot belum tersedia!', true)
        return
      }
      const px = Math.floor(bot.position.x)
      const py = Math.floor(bot.position.y)
      const pz = Math.floor(bot.position.z)
      sb.setOrigin(px, py, pz)
      await this.answerCallback(cb.id, `Pojok diatur ke (${px}, ${py}, ${pz})!`)
      const { text, markup } = this._renderOriginMenu(botId)
      await this.editMessage(chatId, msgId, text, markup)
    } else if (action === 'anchor') {
      const a = extra.toLowerCase()
      try {
        sb.setCornerAnchor(a)
        await this.answerCallback(cb.id, `Sudut patokan diubah ke ${a.toUpperCase()}!`)
        const { text, markup } = this._renderOriginMenu(botId)
        await this.editMessage(chatId, msgId, text, markup)
      } catch (err) {
        await this.answerCallback(cb.id, err.message, true)
      }
    } else if (action === 'nudge') {
      const [dx, dy, dz] = extra.split(',').map(Number)
      sb.nudgeOrigin(dx || 0, dy || 0, dz || 0)
      await this.answerCallback(cb.id, `Digeser (${dx || 0}, ${dy || 0}, ${dz || 0})`)
      const { text, markup } = this._renderOriginMenu(botId)
      await this.editMessage(chatId, msgId, text, markup)
    } else if (action === 'setorigin') {
      await this.answerCallback(cb.id)
      this.pendingInput.set(chatId, { action: 'schem_origin', botId })
      const cur = sb.origin ? `(${sb.origin.x}, ${sb.origin.y}, ${sb.origin.z})` : 'Belum diatur'
      const text = [
        '📍 <b>KETIK KOORDINAT POJOK SCHEMATIC</b>',
        '----------------------------------------',
        `Bot: <b>${escapeHtml(bot.config.username)}</b>`,
        `Sudut Patokan: <code>${sb.cornerAnchor.toUpperCase()}</code>`,
        `Pojok Saat Ini: <code>${cur}</code>`,
        '',
        'Kirim koordinat <b>pojok schematic & Y paling bawah</b>:',
        '• Contoh: <code>32424 -54 543534</code> (X Y Z)',
        '• Atau: <code>x 32424 z 543534 y -54</code>',
        '• Atau ketik <code>here</code> untuk posisi bot sekarang.',
        '',
        '<i>Ketik /cancel untuk batal.</i>'
      ].join('\n')
      await this.sendMessage(chatId, text, {
        inline_keyboard: [[{ text: 'Batal', callback_data: `schem:originmenu:${botId}` }]]
      })
    } else if (action === 'rot') {
      const deg = Number(extra)
      if (!sb.schematic) {
        await this.answerCallback(cb.id, 'Pilih file schematic dulu!', true)
        return
      }
      sb.setRotation(deg)
      await this.answerCallback(cb.id, `Diputar ke ${deg}° — mengecek area...`)
      try {
        const scan = await sb.scanArea(1200)
        const { text, markup } = this._renderSchematicMenu(botId)
        await this.editMessage(chatId, msgId, text, markup)
        if (scan.obstructed) {
          sb.state = 'blocked'
          sb._startObstructionWatcher()
          botEvents.emit('schematic_blocked', { bot, builder: sb, scan })
        } else if (scan.allLoaded) {
          await this.sendMessage(
            chatId,
            `✅ Rotasi <b>${rotationLabel(deg)}</b> aman — tidak ada block penghalang di area schematic!`,
            { inline_keyboard: [[{ text: 'Mulai Cek Bahan & Build', callback_data: `schem:start:${botId}` }]] }
          )
        } else {
          await this.sendMessage(
            chatId,
            `ℹ️ Rotasi diubah ke <b>${rotationLabel(deg)}</b>. (${scan.unloadedCount} blok di luar chunk ter-load — dekatkan bot ke area schematic lalu cek lagi).`
          )
        }
      } catch (err) {
        await this.sendMessage(chatId, `❌ Error cek rotasi: <code>${escapeHtml(err.message)}</code>`)
      }
    } else if (action === 'scan') {
      if (!sb.transformed) {
        await this.answerCallback(cb.id, 'Pilih schematic & koordinat pojok dulu!', true)
        return
      }
      await this.answerCallback(cb.id, 'Memindai area schematic...')
      try {
        const scan = await sb.scanArea(1500)
        const { text, markup } = this._renderSchematicMenu(botId)
        await this.editMessage(chatId, msgId, text, markup)
        if (scan.obstructed) {
          sb.state = 'blocked'
          sb._startObstructionWatcher()
          botEvents.emit('schematic_blocked', { bot, builder: sb, scan })
        } else if (!scan.allLoaded) {
          await this.sendMessage(
            chatId,
            `⚠️ Sebagian chunk area schematic belum ter-load (<code>${scan.unloadedCount}</code> blok belum terbaca).\nDekatkan bot ke koordinat pojok <code>(${sb.origin.x}, ${sb.origin.y}, ${sb.origin.z})</code> lalu tekan Cek Area lagi.`,
            {
              inline_keyboard: [
                [{ text: 'Jalan ke Pojok Schematic', callback_data: `schem:goto:${botId}` }],
                [{ text: 'Cek Ulang Area', callback_data: `schem:scan:${botId}` }]
              ]
            }
          )
        } else {
          await this.sendMessage(
            chatId,
            `✅ <b>AREA BERSIH!</b>\nTidak ada block penghalang.\nSudah terpasang: <code>${scan.alreadyBuilt}/${scan.totalBlocks}</code> blok.`,
            {
              inline_keyboard: [
                [{ text: 'Cek Bahan & Mulai Auto-Build', callback_data: `schem:start:${botId}` }]
              ]
            }
          )
        }
      } catch (err) {
        await this.sendMessage(chatId, `❌ Gagal scan area: <code>${escapeHtml(err.message)}</code>`)
      }
    } else if (action === 'mat') {
      if (!sb.transformed) {
        await this.answerCallback(cb.id, 'Pilih schematic & koordinat pojok dulu!', true)
        return
      }
      await this.answerCallback(cb.id, 'Menghitung bahan schematic...')
      try {
        for (const ch of sb.supplyChests) {
          await sb.scanSupplyChest(ch).catch(() => {})
        }
        const mat = sb.checkMaterials()
        const { text, markup } = this._renderSchematicMenu(botId)
        await this.editMessage(chatId, msgId, text, markup)

        if (mat.needsChest && !mat.hasChestConfigured) {
          botEvents.emit('schematic_need_chest', { bot, builder: sb, materials: mat })
        }
        if (mat.ready) {
          await this.sendMessage(
            chatId,
            `✅ <b>SEMUA BAHAN LENGKAP!</b> (${mat.totalRemainingBlocks} blok tersisa, ${mat.totalSlotsNeeded} slot).`,
            {
              inline_keyboard: [[{ text: 'Mulai Auto-Build Sekarang', callback_data: `schem:start:${botId}` }]]
            }
          )
        } else {
          sb.state = 'waiting_items'
          botEvents.emit('schematic_missing_items', { bot, builder: sb, materials: mat })
        }
      } catch (err) {
        await this.sendMessage(chatId, `❌ Gagal cek bahan: <code>${escapeHtml(err.message)}</code>`)
      }
    } else if (action === 'chestmenu') {
      await this.answerCallback(cb.id)
      const { text, markup } = this._renderChestMenu(botId)
      await this.editMessage(chatId, msgId, text, markup)
    } else if (action === 'findchests') {
      await this.answerCallback(cb.id, 'Memindai Chest & Shulker di render bot...')
      try {
        if (bot.position && bot.worldTracker) {
          const px = Math.floor(bot.position.x)
          const py = Math.floor(bot.position.y - 1.5)
          const pz = Math.floor(bot.position.z)
          const req = bot.worldTracker.requestAreaSubChunks(px - 24, py - 12, pz - 24, px + 24, py + 12, pz + 24)
          if (req > 0) await new Promise(r => setTimeout(r, 1000))
        }
        const found = bot.worldTracker ? bot.worldTracker.findNearbyContainers(bot.position, 24, 12) : []
        this._nearbyContainersCache.set(botId, found)
        const { text, markup } = this._renderNearbyContainersMenu(botId)
        await this.editMessage(chatId, msgId, text, markup)
      } catch (err) {
        await this.sendMessage(chatId, `❌ Gagal scan sekitar: <code>${escapeHtml(err.message)}</code>`)
      }
    } else if (action === 'pickchest') {
      const idx = Number(extra)
      const list = this._nearbyContainersCache.get(botId) || []
      const item = list[idx]
      if (!item) {
        await this.answerCallback(cb.id, 'Data scan kadaluarsa, tekan Scan Ulang!', true)
        return
      }
      const existingIdx = sb.supplyChests.findIndex(c => c.x === item.x && c.y === item.y && c.z === item.z)
      if (existingIdx !== -1) {
        sb.removeSupplyChest(existingIdx)
        await this.answerCallback(cb.id, `Dihapus: ${item.label} (${item.x}, ${item.y}, ${item.z})`)
      } else {
        sb.addSupplyChest(item.x, item.y, item.z, item.kind)
        await this.answerCallback(cb.id, `Dipilih: ${item.label} (${item.x}, ${item.y}, ${item.z})`)
      }
      const { text, markup } = this._renderNearbyContainersMenu(botId)
      await this.editMessage(chatId, msgId, text, markup)
    } else if (action === 'pickall') {
      const list = this._nearbyContainersCache.get(botId) || []
      if (list.length === 0) {
        await this.answerCallback(cb.id, 'Tidak ada Chest/Shulker terdeteksi!', true)
        return
      }
      const added = sb.addSupplyChestsBatch(list)
      await this.answerCallback(cb.id, `${added.length} Chest/Shulker baru ditambahkan!`)
      const { text, markup } = this._renderNearbyContainersMenu(botId)
      await this.editMessage(chatId, msgId, text, markup)
    } else if (action === 'catalog') {
      await this.answerCallback(cb.id)
      const { text, markup } = this._renderStorageCatalog(botId)
      await this.editMessage(chatId, msgId, text, markup)
    } else if (action === 'delchest') {
      const idx = Number(extra)
      sb.removeSupplyChest(idx)
      await this.answerCallback(cb.id, `Chest #${idx + 1} dihapus.`)
      const { text, markup } = this._renderChestMenu(botId)
      await this.editMessage(chatId, msgId, text, markup)
    } else if (action === 'scanchests') {
      if (sb.supplyChests.length === 0) {
        await this.answerCallback(cb.id, 'Belum ada chest terdaftar!', true)
        return
      }
      await this.answerCallback(cb.id, `Memindai ${sb.supplyChests.length} chest...`)
      let okCount = 0
      for (const ch of sb.supplyChests) {
        const ok = await sb.scanSupplyChest(ch).catch(() => false)
        if (ok) okCount++
      }
      if (sb.transformed) sb.checkMaterials()
      const { text, markup } = this._renderChestMenu(botId)
      await this.editMessage(chatId, msgId, text, markup)
      await this.sendMessage(chatId, `✅ Selesai memindai chest: <b>${okCount}/${sb.supplyChests.length}</b> chest berhasil dibuka & dihitung isinya.`)
    } else if (action === 'setchest') {
      await this.answerCallback(cb.id)
      this.pendingInput.set(chatId, { action: 'schem_chest', botId })
      const existing = sb.supplyChests.length
        ? sb.supplyChests.map((c, i) => `${i + 1}. <code>(${c.x}, ${c.y}, ${c.z})</code>`).join('\n')
        : '<i>Belum ada chest</i>'
      const text = [
        '📦 <b>TAMBAH KOORDINAT CHEST (MULTI-CHEST)</b>',
        '----------------------------------------',
        `Chest Terdaftar (${sb.supplyChests.length}):\n${existing}`,
        '',
        'Kirim <b>1 atau BANYAK koordinat chest sekaligus</b> (1 baris = 1 chest, atau pisahkan pakai <code>;</code>):',
        '<code>-199205 -52 112746\n-199205 -52 112748\n-199205 -52 112750\n-199205 -52 112752</code>',
        '',
        '<i>Tips: Untuk Large Chest (double chest), cukup masukkan 1 koordinat salah satu sisinya saja.</i>',
        '<i>Ketik /cancel untuk batal.</i>'
      ].join('\n')
      await this.sendMessage(chatId, text, {
        inline_keyboard: [[{ text: 'Batal', callback_data: `schem:chestmenu:${botId}` }]]
      })
    } else if (action === 'clearchest') {
      sb.clearSupplyChests()
      await this.answerCallback(cb.id, 'Semua daftar chest dikosongkan.')
      const { text, markup } = this._renderChestMenu(botId)
      await this.editMessage(chatId, msgId, text, markup)
    } else if (action === 'deposit') {
      if (sb.supplyChests.length === 0) {
        await this.answerCallback(cb.id, 'Atur koordinat chest/shulker dulu!', true)
        return
      }
      await this.answerCallback(cb.id, 'Menyimpan item dari tas ke Chest/Shulker...')
      const res = await sb.depositExcessToChest({ depositAllNonProtected: true })
      const { text, markup } = this._renderChestMenu(botId)
      await this.editMessage(chatId, msgId, text, markup)
      if (!res || res.moved === 0) {
        await this.sendMessage(chatId, 'ℹ️ Tidak ada item yang dipindahkan (tas kosong, hanya berisi alat/dirt scaffolding, atau chest/shulker gagal dibuka/penuh).')
      }
    } else if (action === 'toggleair') {
      const next = sb.toggleCheckInteriorAir()
      await this.answerCallback(cb.id, `Cek ruang dalam: ${next ? 'ON' : 'OFF'}`)
      const { text, markup } = this._renderSchematicMenu(botId)
      await this.editMessage(chatId, msgId, text, markup)
    } else if (action === 'goto') {
      if (!sb.origin) {
        await this.answerCallback(cb.id, 'Pojok schematic belum diatur!', true)
        return
      }
      bot.gotoCoordinate(sb.origin.x, sb.origin.y, sb.origin.z)
      await this.answerCallback(cb.id, `Bot berjalan menuju (${sb.origin.x}, ${sb.origin.y}, ${sb.origin.z})...`)
    } else if (action === 'start') {
      if (!sb.transformed) {
        await this.answerCallback(cb.id, 'Pilih schematic & pojok dulu!', true)
        return
      }
      await this.answerCallback(cb.id, 'Memeriksa area & bahan...')
      try {
        await sb.prepareAndStart()
        const { text, markup } = this._renderSchematicMenu(botId)
        await this.editMessage(chatId, msgId, text, markup)
      } catch (err) {
        await this.sendMessage(chatId, `❌ Gagal mulai auto-build: <code>${escapeHtml(err.message)}</code>`)
      }
    } else if (action === 'pause') {
      sb.pause()
      await this.answerCallback(cb.id, 'Auto-build dijeda.')
      const { text, markup } = this._renderSchematicMenu(botId)
      await this.editMessage(chatId, msgId, text, markup)
    } else if (action === 'stop') {
      sb.stop(true)
      await this.answerCallback(cb.id, 'Schematic dihentikan & direset.')
      const { text, markup } = this._renderSchematicMenu(botId)
      await this.editMessage(chatId, msgId, text, markup)
    }
  }

  // -------------------------------------------------------------------------
  // Screen Renderers
  // -------------------------------------------------------------------------
  _renderDashboard () {
    const bots = listBots()
    const spawnedCount = bots.filter(b => b.status === 'spawned').length
    const servers = readServers()

    const text = [
      '<b>ISANC CONTROLLER</b>',
      '----------------------------------------',
      `Status Bot: <b>${spawnedCount} online</b> / ${bots.length} total`,
      `Database: <b>${servers.length} server</b> tersimpan`,
      `Discord Webhook: <code>${getDiscordWebhook() ? 'Connected' : 'Not Set'}</code>`,
      `Notifikasi Alert: <code>${this.notificationsEnabled ? 'ON' : 'OFF'}</code>`,
      `Waktu Server: <code>${getWibTime()}</code>`,
      '----------------------------------------',
      'Pilih menu kontrol:'
    ].join('\n')

    const markup = {
      inline_keyboard: [
        [
          { text: `Daftar Bot (${bots.length})`, callback_data: 'menu:bots' },
          { text: `Server Tersimpan (${servers.length})`, callback_data: 'menu:servers' }
        ],
        [
          { text: `📐 Schematic Builder (${listSavedSchematics().length} file)`, callback_data: 'menu:schematic' },
          { text: `🌐 Proxy Pool (${proxyPool.list().length})`, callback_data: 'menu:proxies' }
        ],
        [
          { text: 'Set Discord Webhook', callback_data: 'menu:setdiscord' },
          { text: 'Refresh', callback_data: 'menu:refresh' }
        ],
        [
          { text: `Alert: ${this.notificationsEnabled ? 'ENABLED' : 'DISABLED'}`, callback_data: 'menu:notif:toggle' }
        ]
      ]
    }
    return { text, markup }
  }

  _renderSchematicHub () {
    const bots = listBots()
    if (bots.length === 1) {
      return this._renderSchematicMenu(bots[0].id)
    }
    const files = listSavedSchematics()
    const lines = [
      '<b>📐 SCHEMATIC AUTO-BUILDER</b>',
      '----------------------------------------',
      `File Tersimpan: <b>${files.length} file</b>`,
      `Bot Aktif: <b>${bots.length} bot</b>`,
      '----------------------------------------'
    ]
    const rows = []
    if (bots.length === 0) {
      lines.push('<i>Belum ada bot yang online. Hubungkan bot dulu lewat Server Tersimpan, atau kirim langsung file .litematic/.schem/.schematic/.mcstructure ke chat ini!</i>')
      rows.push([{ text: 'Launch Bot dari Server', callback_data: 'menu:servers' }])
    } else {
      lines.push('Pilih bot untuk membuka menu Schematic Builder:')
      bots.forEach(b => {
        rows.push([{ text: `📐 ${b.config.username} (${statusBadge(b.status)})`, callback_data: `schem:view:${b.id}` }])
      })
    }
    rows.push([{ text: 'Kembali ke Menu Utama', callback_data: 'menu:main' }])
    return { text: lines.join('\n'), markup: { inline_keyboard: rows } }
  }

  _renderBotsList () {
    const bots = listBots()

    let text = [
      '<b>DAFTAR BOT ISANC</b>',
      '----------------------------------------'
    ]

    if (bots.length === 0) {
      text.push('<i>Belum ada bot aktif saat ini.</i>')
      text.push('<i>Pilih server tersimpan untuk menjalankan bot.</i>')
    } else {
      bots.forEach((b, idx) => {
        text.push(`${idx + 1}. <b>${b.config.username}</b> [${statusBadge(b.status)}]`)
        text.push(`   <code>${b.config.host}:${b.config.port}</code>`)
      })
    }
    text.push('----------------------------------------')

    const rows = []
    bots.forEach(b => {
      rows.push([{ text: `${b.config.username} (${b.config.host}) - ${statusBadge(b.status)}`, callback_data: `bot:view:${b.id}` }])
    })

    rows.push([
      { text: 'Launch dari Server', callback_data: 'menu:servers' },
      { text: 'Kembali', callback_data: 'menu:main' }
    ])

    return { text: text.join('\n'), markup: { inline_keyboard: rows } }
  }

  _renderBotDetail (botId) {
    const bot = getBot(botId)
    if (!bot) {
      return {
        text: '<b>[ ERROR ]</b>\nBot tidak ditemukan atau sudah ditutup.',
        markup: { inline_keyboard: [[{ text: 'Daftar Bot', callback_data: 'menu:bots' }]] }
      }
    }

    const st = bot.toStatusJSON()

    const lines = [
      `<b>BOT: ${st.config.username}</b>`,
      '----------------------------------------',
      `Status: <b>${statusBadge(st.status)}</b>`,
      `Server: <code>${st.config.host}:${st.config.port}</code> (${st.config.version || 'Auto'})`,
      `Health: <code>${healthBar(st.health)}</code>`,
      `Rendered: <code>${st.renderedPlayersCount || 0} player di sekitar</code>`,
      `Auto-Recon: <code>${st.autoReconnect ? 'ON' : 'OFF'}</code>`,
      `AFK Mode: <code>${st.afk ? 'ON' : 'OFF'}</code>`,
      `Auto-Sell: <code>${st.autoSell ? 'ON' : 'OFF'}</code>`,
      `Auto-Pay: <code>${st.autoPay ? 'ON' : 'OFF'}</code> (Target: <code>${st.autoPayTarget || 'None'}</code>)`,
      `Proxy: <code>${escapeHtml(st.proxyLabel || 'Direct')}</code> · Ping: <code>${st.pingMs != null ? st.pingMs + ' ms' : '-'}</code>`
    ]

    if (st.nearbyPlayers && st.nearbyPlayers.length > 0) {
      lines.push('----------------------------------------')
      lines.push('<b>Player di Area Render:</b>')
      st.nearbyPlayers.slice(0, 6).forEach((p, idx) => {
        const d = p.distance != null ? `${p.distance}m` : '?'
        lines.push(`${idx + 1}. <b>${escapeHtml(p.name)}</b> (${d})`)
      })
    }

    if (st.error) lines.push(`Error: <code>${escapeHtml(st.error)}</code>`)
    if (st.kickReason) lines.push(`Kick Reason: <code>${escapeHtml(st.kickReason)}</code>`)
    if (st.msaCode) {
      lines.push('----------------------------------------')
      lines.push(`Kode Auth: <code>${st.msaCode.user_code}</code>`)
      lines.push(`URL: ${st.msaCode.verification_uri}`)
    }
    lines.push('----------------------------------------')

    const isSpawned = st.status === 'spawned'
    const keyboard = [
      [
        { text: isSpawned ? 'Connected' : 'Connect', callback_data: `bot:conn:${bot.id}` },
        { text: 'Disconnect', callback_data: `bot:disc:${bot.id}` }
      ],
      [
        { text: 'Respawn', callback_data: `bot:respawn:${bot.id}` },
        { text: `AFK: ${st.afk ? 'ON' : 'OFF'}`, callback_data: `bot:afk:${bot.id}` }
      ],
      [
        { text: `Auto-Sell: ${st.autoSell ? 'ON' : 'OFF'}`, callback_data: `bot:autosell:${bot.id}` },
        { text: 'Jual Sekarang', callback_data: `bot:sellnow:${bot.id}` }
      ],
      [
        { text: `Auto-Pay: ${st.autoPay ? 'ON' : 'OFF'}`, callback_data: `bot:autopay:${bot.id}` },
        { text: `Target: ${st.autoPayTarget || 'Set'}`, callback_data: `bot:setpaytarget:${bot.id}` }
      ],
      [
        { text: 'Cek Saldo & Pay Sekarang', callback_data: `bot:paynow:${bot.id}` }
      ],
      [
        { text: `📐 Schematic Builder (${st.schematic?.fileName ? st.schematic.state.toUpperCase() : 'IDLE'})`, callback_data: `schem:view:${bot.id}` }
      ],
      [
        { text: `Auto-Recon: ${st.autoReconnect ? 'ON' : 'OFF'}`, callback_data: `bot:autorecon:${bot.id}` },
        { text: 'Kirim Chat / Cmd', callback_data: `bot:chat:${bot.id}` }
      ],
      [
        { text: 'Lompat', callback_data: `bot:jump:${bot.id}` },
        { text: 'Attack', callback_data: `bot:atk:${bot.id}` }
      ],
      [
        { text: 'Hapus Bot', callback_data: `bot:delete:${bot.id}` },
        { text: 'Refresh', callback_data: `bot:view:${bot.id}` }
      ],
      [
        { text: 'Kembali ke Daftar', callback_data: 'menu:bots' }
      ]
    ]

    if (st.msaCode?.verification_uri) {
      keyboard.unshift([{ text: 'Buka Link Microsoft', url: st.msaCode.verification_uri }])
    }

    return { text: lines.join('\n'), markup: { inline_keyboard: keyboard } }
  }

  _renderServersList () {
    const servers = readServers()
    const text = [
      '<b>SERVER TERSIMPAN</b>',
      '----------------------------------------',
      'Pilih server untuk meluncurkan bot:',
      '----------------------------------------'
    ]

    const rows = []
    if (servers.length === 0) {
      text.push('<i>Belum ada server tersimpan.</i>')
    } else {
      servers.forEach((s) => {
        rows.push([
          {
            text: `[${s.username}] ${s.name || s.host}`,
            callback_data: `server:launch:${s.id}`
          }
        ])
      })
    }

    rows.push([
      { text: 'Daftar Bot Aktif', callback_data: 'menu:bots' },
      { text: 'Kembali', callback_data: 'menu:main' }
    ])

    return { text: text.join('\n'), markup: { inline_keyboard: rows } }
  }

  _renderSchematicMenu (botId) {
    const bot = getBot(botId)
    if (!bot) {
      return {
        text: '<b>[ ERROR ]</b>\nBot tidak ditemukan.',
        markup: { inline_keyboard: [[{ text: 'Daftar Bot', callback_data: 'menu:bots' }]] }
      }
    }
    const sb = bot.schematicBuilder
    const sum = sb.getSummary()

    const dims = sum.dimensions
      ? `${sum.dimensions.width} x ${sum.dimensions.height} x ${sum.dimensions.length}`
      : '-'
    const originStr = sum.origin
      ? `X: ${sum.origin.x}, Y: ${sum.origin.y}, Z: ${sum.origin.z}`
      : 'Belum diatur'
    const boundsStr = sum.bounds
      ? `X:${sum.bounds.minX}..${sum.bounds.maxX} | Y:${sum.bounds.minY}..${sum.bounds.maxY} | Z:${sum.bounds.minZ}..${sum.bounds.maxZ}`
      : '-'
    const chestsStr = sum.supplyChests.length > 0
      ? sum.supplyChests.map(c => `(${c.x},${c.y},${c.z})`).join(', ')
      : 'Belum diatur'

    const lines = [
      `<b>SCHEMATIC BUILDER — ${escapeHtml(bot.config.username)}</b>`,
      '----------------------------------------',
      `Status: <b>${schemStateBadge(sum.state)}</b>`,
      `File: <code>${escapeHtml(sum.fileName || 'Belum dipilih')}</code>`,
      `Ukuran (W×H×L): <code>${dims}</code>`,
      `Pojok Bawah (${(sum.cornerAnchor || 'nw').toUpperCase()}): <code>${originStr}</code>`,
      `Arah / Putar: <code>${sum.rotationLabel}</code>`,
      `Area: <code>${boundsStr}</code>`,
      `Progress: <b>${sum.stats.builtBlocks} / ${sum.stats.totalBlocks}</b> blok`,
      `Chest Simpanan: <code>${chestsStr}</code>`,
      `Cek Ruang Dalam: <code>${sum.checkInteriorAir ? 'ON (deteksi batu dalam ruangan)' : 'OFF'}</code>`
    ]

    if (sum.lastScan) {
      lines.push(`Scan Terakhir: <code>${sum.lastScan.obstructed ? `TERHALANG (${sum.lastScan.obstructionCount} blok)` : 'BERSIH'}</code>`)
    }
    if (sum.lastMaterials) {
      lines.push(`Bahan: <code>${sum.lastMaterials.ready ? 'LENGKAP' : `KURANG (${sum.lastMaterials.missingCount} jenis)`}</code> (${sum.lastMaterials.totalSlotsNeeded} slot)`)
    }
    lines.push('----------------------------------------')
    lines.push('<i>Tips: Kamu juga bisa langsung kirim file .litematic / .schem / .schematic / .mcstructure ke chat ini!</i>')

    const r = sum.rotation
    const isRunning = sum.state === 'building'
    const keyboard = [
      [
        { text: 'Pilih / Upload File', callback_data: `schem:files:${bot.id}` },
        { text: '📍 Set Koor Pojok', callback_data: `schem:originmenu:${bot.id}` }
      ],
      [
        { text: r === 0 ? '[0°]' : '0°', callback_data: `schem:rot:${bot.id}:0` },
        { text: r === 90 ? '[90°]' : '90°', callback_data: `schem:rot:${bot.id}:90` },
        { text: r === 180 ? '[180°]' : '180°', callback_data: `schem:rot:${bot.id}:180` },
        { text: r === 270 ? '[270°]' : '270°', callback_data: `schem:rot:${bot.id}:270` }
      ],
      [
        { text: 'Cek Area (Batu)', callback_data: `schem:scan:${bot.id}` },
        { text: 'Cek Bahan (Item)', callback_data: `schem:mat:${bot.id}` }
      ],
      [
        { text: `📦 Kelola Chest (${sum.supplyChests.length})`, callback_data: `schem:chestmenu:${bot.id}` },
        { text: 'Simpan ke Chest', callback_data: `schem:deposit:${bot.id}` }
      ],
      [
        { text: `Cek Dalam: ${sum.checkInteriorAir ? 'ON' : 'OFF'}`, callback_data: `schem:toggleair:${bot.id}` },
        { text: 'Reset Chest', callback_data: `schem:clearchest:${bot.id}` }
      ],
      [
        isRunning
          ? { text: 'Pause Build', callback_data: `schem:pause:${bot.id}` }
          : { text: 'Mulai Auto-Build', callback_data: `schem:start:${bot.id}` },
        { text: 'Stop & Reset', callback_data: `schem:stop:${bot.id}` }
      ],
      [
        { text: 'Refresh', callback_data: `schem:view:${bot.id}` },
        { text: 'Kembali ke Bot', callback_data: `bot:view:${bot.id}` }
      ]
    ]

    return { text: lines.join('\n'), markup: { inline_keyboard: keyboard } }
  }

  _renderOriginMenu (botId) {
    const bot = getBot(botId)
    if (!bot) {
      return {
        text: '<b>[ ERROR ]</b>\nBot tidak ditemukan.',
        markup: { inline_keyboard: [[{ text: 'Daftar Bot', callback_data: 'menu:bots' }]] }
      }
    }
    const sb = bot.schematicBuilder
    const sum = sb.getSummary()
    const a = sum.cornerAnchor || 'nw'
    const botPos = bot.position
      ? `(${Math.floor(bot.position.x)}, ${Math.floor(bot.position.y)}, ${Math.floor(bot.position.z)})`
      : 'Belum spawn'

    const lines = [
      `<b>📍 SET KOORDINAT POJOK SCHEMATIC</b>`,
      '----------------------------------------',
      `File: <code>${escapeHtml(sum.fileName || 'Belum dipilih')}</code>`,
      `Posisi Bot: <code>${botPos}</code>`,
      `Pojok Patokan (${a.toUpperCase()}): <code>${sum.origin ? `(${sum.origin.x}, ${sum.origin.y}, ${sum.origin.z})` : 'Belum diatur'}</code>`,
      `Rotasi: <code>${sum.rotationLabel}</code>`
    ]

    if (sum.corners && sum.bounds) {
      lines.push('----------------------------------------')
      lines.push('<b>4 Sudut Bawah Schematic:</b>')
      lines.push(`• NW (MinX, MinZ): <code>(${sum.corners.nw.x}, ${sum.corners.nw.y}, ${sum.corners.nw.z})</code>`)
      lines.push(`• NE (MaxX, MinZ): <code>(${sum.corners.ne.x}, ${sum.corners.ne.y}, ${sum.corners.ne.z})</code>`)
      lines.push(`• SW (MinX, MaxZ): <code>(${sum.corners.sw.x}, ${sum.corners.sw.y}, ${sum.corners.sw.z})</code>`)
      lines.push(`• SE (MaxX, MaxZ): <code>(${sum.corners.se.x}, ${sum.corners.se.y}, ${sum.corners.se.z})</code>`)
      lines.push(`Tinggi Y: <code>${sum.bounds.minY} .. ${sum.bounds.maxY}</code>`)
    }
    lines.push('----------------------------------------')
    lines.push('<i>Bisa juga langsung ketik: /setpojok X Y Z</i>')

    const keyboard = [
      [
        { text: '✏️ Ketik Koor Manual', callback_data: `schem:setorigin:${bot.id}` },
        { text: '🧍 Pakai Posisi Bot', callback_data: `schem:originhere:${bot.id}` }
      ],
      [
        { text: a === 'nw' ? '[NW +X+Z]' : 'NW +X+Z', callback_data: `schem:anchor:${bot.id}:nw` },
        { text: a === 'ne' ? '[NE -X+Z]' : 'NE -X+Z', callback_data: `schem:anchor:${bot.id}:ne` }
      ],
      [
        { text: a === 'sw' ? '[SW +X-Z]' : 'SW +X-Z', callback_data: `schem:anchor:${bot.id}:sw` },
        { text: a === 'se' ? '[SE -X-Z]' : 'SE -X-Z', callback_data: `schem:anchor:${bot.id}:se` }
      ],
      [
        { text: 'X -1', callback_data: `schem:nudge:${bot.id}:-1,0,0` },
        { text: 'X +1', callback_data: `schem:nudge:${bot.id}:1,0,0` },
        { text: 'Y -1', callback_data: `schem:nudge:${bot.id}:0,-1,0` },
        { text: 'Y +1', callback_data: `schem:nudge:${bot.id}:0,1,0` },
        { text: 'Z -1', callback_data: `schem:nudge:${bot.id}:0,0,-1` },
        { text: 'Z +1', callback_data: `schem:nudge:${bot.id}:0,0,1` }
      ],
      [
        { text: 'Cek Area (Batu)', callback_data: `schem:scan:${bot.id}` },
        { text: 'Mulai Auto-Build', callback_data: `schem:start:${bot.id}` }
      ],
      [
        { text: 'Kembali ke Schematic', callback_data: `schem:view:${bot.id}` }
      ]
    ]

    return { text: lines.join('\n'), markup: { inline_keyboard: keyboard } }
  }

  _renderChestMenu (botId) {
    const bot = getBot(botId)
    if (!bot) {
      return {
        text: '<b>[ ERROR ]</b>\nBot tidak ditemukan.',
        markup: { inline_keyboard: [[{ text: 'Daftar Bot', callback_data: 'menu:bots' }]] }
      }
    }
    const sb = bot.schematicBuilder
    const sum = sb.getSummary()
    const mat = sb.transformed ? sb.checkMaterials() : null
    const totalSlots = mat ? mat.totalSlotsNeeded : 0
    const lcNeeded = mat ? mat.largeChestsNeeded : 0
    const totalCap = sb.supplyChests.reduce((acc, c) => acc + (c.totalSlots || 54), 0)

    const lines = [
      `<b>📦 KELOLA CHEST &amp; SHULKER BOX</b>`,
      '----------------------------------------',
      `Bot: <code>${escapeHtml(bot.config.username)}</code>`,
      mat ? `Kebutuhan Bahan: <b>${totalSlots} slot</b> (~<b>${lcNeeded} Large Chest</b> / ~<b>${mat.shulkersNeeded || Math.ceil(totalSlots / 27)} Shulker</b>)` : 'Schematic: <i>belum dimuat</i>',
      `Container Terdaftar: <b>${sb.supplyChests.length}</b> (kapasitas ~${totalCap} slot)`,
      '----------------------------------------'
    ]

    const rows = [
      [
        { text: '📡 Scan Chest/Shulker Sekitar', callback_data: `schem:findchests:${bot.id}` }
      ],
      [
        { text: '➕ Input Manual (Bisa Banyak)', callback_data: `schem:setchest:${bot.id}` }
      ],
      [
        { text: '🔍 Buka & Scan Isi', callback_data: `schem:scanchests:${bot.id}` },
        { text: '📋 Catatan Isi', callback_data: `schem:catalog:${bot.id}` }
      ],
      [
        { text: '📥 Simpan Sisa Tas ke Chest/Shulker', callback_data: `schem:deposit:${bot.id}` }
      ]
    ]

    if (sb.supplyChests.length === 0) {
      lines.push('<i>Belum ada Chest atau Shulker Box yang didaftarkan.</i>')
    } else {
      sb.supplyChests.forEach((c, idx) => {
        const label = c.kind === 'shulker_box' ? 'Shulker' : (c.kind === 'barrel' ? 'Barrel' : (c.totalSlots >= 54 ? 'Large Chest' : 'Chest/Shulker'))
        const slotInfo = c.scanned
          ? `${c.freeSlots}/${c.totalSlots} kosong · ${c.contents.size} jenis`
          : 'belum discan'
        lines.push(`${idx + 1}. <b>${label}</b> <code>(${c.x}, ${c.y}, ${c.z})</code> — ${slotInfo}`)
      })
      // Tombol hapus per chest (2 per baris, maks 10 tombol)
      const delRow = []
      sb.supplyChests.slice(0, 10).forEach((c, idx) => {
        delRow.push({ text: `❌ Hapus #${idx + 1}`, callback_data: `schem:delchest:${bot.id}:${idx}` })
        if (delRow.length === 2) {
          rows.push([...delRow])
          delRow.length = 0
        }
      })
      if (delRow.length > 0) rows.push(delRow)
      rows.push([{ text: '🗑️ Reset Semua Chest/Shulker', callback_data: `schem:clearchest:${bot.id}` }])
    }

    lines.push('----------------------------------------')
    lines.push('<i>Mendukung Chest, Large Chest, Barrel, dan Shulker Box (yang ditaruh). Kirim banyak koordinat sekaligus (1 baris = 1 koordinat) atau pakai /setchest X Y Z</i>')
    rows.push([{ text: 'Kembali ke Schematic', callback_data: `schem:view:${bot.id}` }])
    return { text: lines.join('\n'), markup: { inline_keyboard: rows } }
  }

  _renderNearbyContainersMenu (botId) {
    const bot = getBot(botId)
    if (!bot) {
      return {
        text: '<b>[ ERROR ]</b>\nBot tidak ditemukan.',
        markup: { inline_keyboard: [[{ text: 'Daftar Bot', callback_data: 'menu:bots' }]] }
      }
    }
    const sb = bot.schematicBuilder
    const list = this._nearbyContainersCache.get(botId) || []
    const pos = bot.position
      ? `(${Math.floor(bot.position.x)}, ${Math.floor(bot.position.y - 1.5)}, ${Math.floor(bot.position.z)})`
      : '-'

    const lines = [
      '<b>📡 CHEST &amp; SHULKER TERDETEKSI DI SEKITAR BOT</b>',
      '----------------------------------------',
      `Bot: <code>${escapeHtml(bot.config.username)}</code>`,
      `Posisi Kaki Bot: <code>${pos}</code>`,
      `Terdeteksi (radius 24 blok): <b>${list.length} container</b>`,
      `Sudah Dipilih: <b>${sb.supplyChests.length} container</b>`,
      '----------------------------------------'
    ]

    const rows = []
    if (list.length === 0) {
      lines.push('<i>Belum ada Chest atau Shulker Box terdeteksi di render bot.</i>')
      lines.push('<i>Pastikan bot berdiri dekat Chest/Shulker (atau sudah ditaruh di tanah) lalu klik Scan Ulang.</i>')
    } else {
      lines.push('Tap tombol di bawah untuk <b>pilih / batal pilih</b> Chest atau Shulker Box:')
      list.slice(0, 14).forEach((c, idx) => {
        const picked = sb.supplyChests.some(s => s.x === c.x && s.y === c.y && s.z === c.z)
        const icon = picked ? '✅' : '➕'
        lines.push(`${idx + 1}. ${icon} <b>${c.label}</b> <code>(${c.x}, ${c.y}, ${c.z})</code> — ${c.distance}m`)
        rows.push([{
          text: `${icon} ${c.label} (${c.x}, ${c.y}, ${c.z}) · ${c.distance}m`,
          callback_data: `schem:pickchest:${bot.id}:${idx}`
        }])
      })
      if (list.length > 14) {
        lines.push(`<i>...dan ${list.length - 14} container lainnya.</i>`)
      }
      rows.push([
        { text: `✅ Pilih Semua (${list.length})`, callback_data: `schem:pickall:${bot.id}` }
      ])
    }

    rows.push([
      { text: '🔄 Scan Ulang', callback_data: `schem:findchests:${bot.id}` },
      { text: '🔍 Buka & Scan Isi', callback_data: `schem:scanchests:${bot.id}` }
    ])
    rows.push([
      { text: '📦 Kelola Chest/Shulker', callback_data: `schem:chestmenu:${bot.id}` },
      { text: 'Menu Schematic', callback_data: `schem:view:${bot.id}` }
    ])

    return { text: lines.join('\n'), markup: { inline_keyboard: rows } }
  }

  _renderStorageCatalog (botId) {
    const bot = getBot(botId)
    if (!bot) {
      return {
        text: '<b>[ ERROR ]</b>\nBot tidak ditemukan.',
        markup: { inline_keyboard: [[{ text: 'Daftar Bot', callback_data: 'menu:bots' }]] }
      }
    }
    const catalog = bot.schematicBuilder.getStorageCatalog()
    const lines = [
      `<b>📋 CATATAN ISI CHEST / SHULKER</b>`,
      '----------------------------------------',
      `Bot: <code>${escapeHtml(bot.config.username)}</code>`,
      `Total Container: <b>${catalog.containers.length}</b>`,
      '----------------------------------------'
    ]

    if (catalog.containers.length === 0) {
      lines.push('<i>Belum ada Chest/Shulker yang terdaftar.</i>')
    } else {
      for (const c of catalog.containers) {
        const label = c.kind === 'shulker_box' ? 'Shulker' : (c.totalSlots >= 54 ? 'Large Chest' : 'Chest/Shulker')
        lines.push(`<b>#${c.index} ${label}</b> <code>(${c.x}, ${c.y}, ${c.z})</code> [${c.freeSlots}/${c.totalSlots} kosong]:`)
        if (!c.scanned) {
          lines.push('   <i>Belum discan</i>')
        } else if (c.items.length === 0) {
          lines.push('   <i>Kosong</i>')
        } else {
          c.items.slice(0, 8).forEach(it => {
            lines.push(`   • <code>${escapeHtml(it.itemName)}</code>: <b>${it.count}</b>`)
          })
          if (c.items.length > 8) {
            lines.push(`   <i>...dan ${c.items.length - 8} jenis item lainnya</i>`)
          }
        }
      }
    }

    if (catalog.totalItems.length > 0) {
      lines.push('----------------------------------------')
      lines.push(`<b>Total Jenis Item Tersimpan:</b> ${catalog.totalItems.length} jenis`)
    }

    const rows = [
      [
        { text: '🔍 Scan Ulang Semua', callback_data: `schem:scanchests:${bot.id}` },
        { text: 'Kelola Chest/Shulker', callback_data: `schem:chestmenu:${bot.id}` }
      ],
      [{ text: 'Kembali ke Schematic', callback_data: `schem:view:${bot.id}` }]
    ]
    return { text: lines.join('\n'), markup: { inline_keyboard: rows } }
  }

  _renderSchematicFilesList (botId) {
    const files = listSavedSchematics()
    const lines = [
      '<b>PILIH / UPLOAD FILE SCHEMATIC</b>',
      '----------------------------------------',
      'Kirim langsung file <code>.litematic</code>, <code>.schem</code>, <code>.schematic</code>, atau <code>.mcstructure</code> ke chat Telegram ini, atau pilih file tersimpan di bawah:',
      '----------------------------------------'
    ]

    const rows = []
    if (files.length === 0) {
      lines.push('<i>Belum ada file tersimpan di folder data/schematics/.</i>')
    } else {
      files.slice(0, 15).forEach((f, idx) => {
        const kb = (f.sizeBytes / 1024).toFixed(1)
        lines.push(`${idx + 1}. <code>${escapeHtml(f.fileName)}</code> (${kb} KB)`)
        rows.push([{ text: `${f.fileName} (${kb} KB)`, callback_data: `schem:load:${botId}:${idx}` }])
      })
    }

    rows.push([{ text: 'Kembali ke Schematic', callback_data: `schem:view:${botId}` }])
    return { text: lines.join('\n'), markup: { inline_keyboard: rows } }
  }

  _renderProxyMenu () {
    const proxies = proxyPool.list()
    const lines = [
      '<b>🌐 SOCKS5 UDP PROXY POOL</b>',
      '----------------------------------------',
      `Total Proxy: <b>${proxies.length}</b>`,
      'Ketik <code>/proxy host:port[:user:pass]</code> untuk menambah & tes langsung.'
    ]
    if (proxies.length > 0) {
      lines.push('----------------------------------------')
      proxies.slice(0, 15).forEach((p, idx) => {
        const ms = p.pingMs >= 0 ? `${p.pingMs}ms` : '-'
        lines.push(`${idx + 1}. <code>${escapeHtml(p.host)}:${p.port}</code> — <b>${escapeHtml(p.status)}</b> (${ms})`)
      })
    }
    return {
      text: lines.join('\n'),
      markup: {
        inline_keyboard: [
          [{ text: '🔄 Tes Semua Proxy', callback_data: 'proxy:testall' }],
          [{ text: 'Kembali ke Menu Utama', callback_data: 'menu:main' }]
        ]
      }
    }
  }

  _buildMainMenuMarkup () {
    return {
      inline_keyboard: [
        [{ text: 'Menu Utama', callback_data: 'menu:main' }]
      ]
    }
  }
}

module.exports = { TelegramController }
