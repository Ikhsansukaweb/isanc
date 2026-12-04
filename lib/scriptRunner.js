'use strict'

const fs = require('fs')
const path = require('path')
const vm = require('vm')

const SCRIPTS_DIR = path.join(__dirname, '..', 'data', 'scripts')

const DEFAULT_SCRIPT_SAMPLES = {
  'cobble_afk_guard.js': `// Contoh script ISANC Executor (per bot)
// Jalankan chat /bal tiap 2 menit & pastikan tetap di posisi aman
log('Script aktif untuk', bot.name);
while (!isAborted()) {
  log('Status:', bot.status, 'HP:', bot.health, 'Tas terisi:', bot.inventory().filter(Boolean).length, '/ 36');
  await sleep(15000);
}
`,
  'check_bal_and_sell.js': `// Cek saldo lalu kirim pesan singkat
log('Cek /bal untuk', bot.name);
await bot.chat('/bal');
await sleep(2000);
log('Selesai.');
`
}

class ScriptRunner {
  constructor (scriptsDir = SCRIPTS_DIR) {
    this.scriptsDir = scriptsDir
    this.running = null // { botId, botName, scriptName, abortCtrl, startedAt }
    this.logs = [] // [{ at, level, message }]
    this._ensureSamples()
  }

  _ensureSamples () {
    try {
      fs.mkdirSync(this.scriptsDir, { recursive: true })
      const files = fs.readdirSync(this.scriptsDir).filter(f => f.endsWith('.js'))
      if (files.length === 0) {
        for (const [name, content] of Object.entries(DEFAULT_SCRIPT_SAMPLES)) {
          fs.writeFileSync(path.join(this.scriptsDir, name), content)
        }
      }
    } catch (_) {}
  }

  _sanitizeName (fileName) {
    const clean = path.basename(String(fileName || '').trim()).replace(/[^a-zA-Z0-9._-]/g, '_')
    if (!clean) throw new Error('Nama script tidak valid')
    return clean.endsWith('.js') ? clean : (clean + '.js')
  }

  _pushLog (level, msg) {
    this.logs.push({ at: Date.now(), level, message: String(msg).slice(0, 500) })
    if (this.logs.length > 300) this.logs.splice(0, this.logs.length - 300)
  }

  listScripts () {
    this._ensureSamples()
    try {
      return fs.readdirSync(this.scriptsDir)
        .filter(f => f.endsWith('.js'))
        .sort()
        .map(name => ({
          name,
          content: fs.readFileSync(path.join(this.scriptsDir, name), 'utf8')
        }))
    } catch (_) {
      return []
    }
  }

  saveScript (fileName, content) {
    const safeName = this._sanitizeName(fileName)
    fs.mkdirSync(this.scriptsDir, { recursive: true })
    fs.writeFileSync(path.join(this.scriptsDir, safeName), String(content || ''))
    return safeName
  }

  deleteScript (fileName) {
    const safeName = this._sanitizeName(fileName)
    const p = path.join(this.scriptsDir, safeName)
    if (fs.existsSync(p)) {
      fs.unlinkSync(p)
      return true
    }
    return false
  }

  getState () {
    return {
      running: this.running
        ? {
            botId: this.running.botId,
            botName: this.running.botName,
            scriptName: this.running.scriptName,
            startedAt: this.running.startedAt
          }
        : null,
      logs: this.logs.slice(-150)
    }
  }

  stop () {
    if (!this.running) return false
    try {
      this.running.abortCtrl.abort()
    } catch (_) {}
    this._pushLog('INFO', `Script dihentikan (${this.running.scriptName || 'inline'})`)
    this.running = null
    return true
  }

  async run (bot, code, scriptName = 'inline.js') {
    if (!bot) throw new Error('Bot tidak ditemukan')
    if (this.running) this.stop()

    const abortCtrl = new AbortController()
    const sig = abortCtrl.signal
    const state = {
      botId: bot.id,
      botName: bot.config?.username || bot.id,
      scriptName,
      abortCtrl,
      startedAt: Date.now()
    }
    this.running = state
    this._pushLog('INFO', `Menjalankan ${scriptName} pada ${state.botName}...`)

    const checkAbort = () => {
      if (sig.aborted) throw new Error('SCRIPT_ABORTED')
    }

    const sleep = (ms) => new Promise((resolve, reject) => {
      if (sig.aborted) return reject(new Error('SCRIPT_ABORTED'))
      const t = setTimeout(() => {
        sig.removeEventListener('abort', onAbort)
        resolve()
      }, Math.max(10, Number(ms) || 100))
      const onAbort = () => {
        clearTimeout(t)
        reject(new Error('SCRIPT_ABORTED'))
      }
      sig.addEventListener('abort', onAbort, { once: true })
    })

    const botApi = {
      get id () { return bot.id },
      get name () { return bot.config?.username || bot.id },
      get status () { return bot.status },
      get health () { return bot.health },
      get food () { return bot.food },
      get autoSell () { return bot.autoSell },
      inventory: () => bot._fullInventoryJSON(),
      nearbyPlayers: () => bot.getNearbyPlayers(),
      chat: async (msg) => { checkAbort(); bot.chatSend(String(msg)) },
      walkTo: async (x, y, z) => { checkAbort(); return bot.walkToAsync(x, y, z) },
      breakBlock: async (x, y, z, face = 1) => { checkAbort(); return bot.breakBlockAt(x, y, z, face) },
      placeBlock: async (pos, face = 1) => { checkAbort(); return bot.placeBlockAt(pos, face) },
      openChest: async (x, y, z) => { checkAbort(); return bot.openContainer(x, y, z) },
      closeChest: async () => { checkAbort(); return bot.closeContainerAsync() },
      clickSlot: async (slot) => { checkAbort(); return bot.clickContainerSlotAsync(slot) },
      jump: () => { checkAbort(); bot.jump() },
      sneak: (on) => { checkAbort(); bot.toggleSneak(!!on) },
      turn: (dy, dp = 0) => { checkAbort(); bot.turn(dy, dp) },
      setAutoSell: (on) => { checkAbort(); return bot.setAutoSell(!!on) }
    }

    const sandbox = {
      bot: botApi,
      sleep,
      isAborted: () => sig.aborted,
      log: (...args) => this._pushLog('OUT', args.map(a => typeof a === 'object' ? JSON.stringify(a) : String(a)).join(' ')),
      warn: (...args) => this._pushLog('WARN', args.map(a => String(a)).join(' '))
    }

    const wrapped = `(async () => {\n${code}\n})()`
    const runnerPromise = (async () => {
      try {
        const fn = vm.runInNewContext(wrapped, sandbox, { timeout: 2000, displayErrors: true })
        await fn
        if (!sig.aborted) {
          this._pushLog('INFO', `Script ${scriptName} selesai.`)
        }
      } catch (err) {
        if (err && err.message === 'SCRIPT_ABORTED') {
          // stopped cleanly
        } else {
          this._pushLog('ERROR', err?.message || String(err))
        }
      } finally {
        if (this.running === state) this.running = null
      }
    })()

    runnerPromise.catch(() => {})
    return { ok: true, botId: bot.id, scriptName }
  }
}

module.exports = {
  ScriptRunner
}
