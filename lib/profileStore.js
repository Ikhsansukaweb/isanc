'use strict'

const fs = require('fs')
const path = require('path')
const crypto = require('crypto')

const DATA_DIR = path.join(__dirname, '..', 'data')
const PROFILES_PATH = path.join(DATA_DIR, 'profiles.json')
const APP_CONFIG_PATH = path.join(DATA_DIR, 'app_config.json')
const LEGACY_SERVERS_PATH = path.join(DATA_DIR, 'servers.json')

const DEFAULT_APP_CONFIG = {
  themePreset: 1, // 0: Crimson Red, 1: Ocean Cyan, 2: Bubblegum Pink, 3: Emerald Mint, 4: Royal Violet, 5: Sunset Gold, 6: Electric Blue, 7: Custom
  customAccent: '#06b6d4',
  rounding: 11,
  frameLimit: 60,
  compactRows: false,
  autoStartFleet: false,
  hideNonSchematicCoords: true,
  maxBotsPerProxy: 2,
  renderDistanceTarget: 96,
  discordWebhookUrl: '',
  friends: ['Isan1', 'Isan3', 'Sannbets']
}

function normalizeFriendList (arr) {
  const out = []
  const seen = new Set()
  for (const raw of (Array.isArray(arr) ? arr : [])) {
    const clean = String(raw || '').trim()
    if (!clean) continue
    const key = clean.replace(/^\.+/, '').toLowerCase()
    if (!key || seen.has(key)) continue
    seen.add(key)
    out.push(clean)
  }
  return out
}

function defaultBotPacing () {
  return {
    sellMoveMinMs: 65,
    sellMoveMaxMs: 115,
    sellMicroPauseProb: 0.05,
    sellMicroPauseMinMs: 80,
    sellMicroPauseMaxMs: 140,
    sellPreConfirmMinMs: 250,
    sellPreConfirmMaxMs: 450,
    sellPostConfirmMinMs: 500,
    sellPostConfirmMaxMs: 900,
    attackMinMs: 550,
    attackMaxMs: 900,
    commandCooldownMs: 1750,
    reconnectDelayMs: 10000
  }
}

function defaultBotSafety () {
  return {
    whitelist: ['Isan1', 'Isan3', 'Sannbets'],
    strangerAction: 'alert', // 'none' | 'alert' | 'pause' | 'sneak' | 'home' | 'disconnect'
    strangerRadius: 24,
    homeCommand: '/home',
    minDurabilityStop: 15,
    autoSwitchPickaxe: true,
    alertLowDurability: true
  }
}

function defaultBotAutomation () {
  return {
    afkMiner: { enabled: false, intervalMs: 260, yaw: null, pitch: null },
    mobGrinder: { enabled: false, range: 4.0, minIntervalMs: 650, maxIntervalMs: 1100 },
    commandScheduler: { enabled: false, command: '/bal', intervalSec: 300, jitterSec: 30 },
    autoPlace: { enabled: false, intervalMs: 1200, hotbarSlot: 0 },
    autoDrop: {
      enabled: false,
      intervalMs: 2500,
      blacklist: [
        'cobblestone', 'cobbled_deepslate', 'dirt', 'gravel',
        'andesite', 'diorite', 'granite', 'tuff', 'netherrack',
        'rotten_flesh', 'bone', 'arrow'
      ]
    },
    autoTotem: { enabled: false, intervalMs: 1200, keepHotbarSlot: false },
    antiAfkPro: { enabled: false, mode: 'strafe_jump', intervalSec: 45, jump: true, sneak: false, swing: true }
  }
}

class ProfileStore {
  constructor ({ profilesPath = PROFILES_PATH, appConfigPath = APP_CONFIG_PATH, legacyServersPath = LEGACY_SERVERS_PATH } = {}) {
    this.profilesPath = profilesPath
    this.appConfigPath = appConfigPath
    this.legacyServersPath = legacyServersPath
    this.profiles = []
    this.appConfig = { ...DEFAULT_APP_CONFIG }
    this._loadAppConfig()
    this._loadProfiles()
  }

  _loadAppConfig () {
    try {
      const raw = JSON.parse(fs.readFileSync(this.appConfigPath, 'utf8'))
      this.appConfig = { ...DEFAULT_APP_CONFIG, ...raw }
    } catch (_) {
      this.appConfig = { ...DEFAULT_APP_CONFIG }
    }
  }

  _saveAppConfig () {
    try {
      fs.mkdirSync(path.dirname(this.appConfigPath), { recursive: true })
      fs.writeFileSync(this.appConfigPath, JSON.stringify(this.appConfig, null, 2))
    } catch (err) {
      console.error('[ProfileStore] Gagal simpan app_config:', err.message)
    }
  }

  getAppConfig () {
    return { ...this.appConfig }
  }

  updateAppConfig (patch = {}) {
    if (patch.themePreset != null) {
      const tp = Number(patch.themePreset)
      if (Number.isFinite(tp)) this.appConfig.themePreset = Math.max(0, Math.min(7, Math.round(tp)))
    }
    if (typeof patch.customAccent === 'string' && /^#[0-9a-fA-F]{6}$/.test(patch.customAccent.trim())) {
      this.appConfig.customAccent = patch.customAccent.trim().toLowerCase()
    }
    if (patch.rounding != null) {
      const rd = Number(patch.rounding)
      if (Number.isFinite(rd)) this.appConfig.rounding = Math.max(0, Math.min(16, rd))
    }
    if (patch.frameLimit != null) this.appConfig.frameLimit = Math.max(24, Math.min(144, Number(patch.frameLimit) || 60))
    if (patch.compactRows != null) this.appConfig.compactRows = !!patch.compactRows
    if (patch.autoStartFleet != null) this.appConfig.autoStartFleet = !!patch.autoStartFleet
    if (patch.hideNonSchematicCoords != null) this.appConfig.hideNonSchematicCoords = !!patch.hideNonSchematicCoords
    if (patch.maxBotsPerProxy != null) this.appConfig.maxBotsPerProxy = Math.max(1, Math.min(20, Number(patch.maxBotsPerProxy) || 2))
    if (patch.renderDistanceTarget != null) this.appConfig.renderDistanceTarget = Math.max(4, Math.min(96, Number(patch.renderDistanceTarget) || 96))
    if (patch.discordWebhookUrl != null) this.appConfig.discordWebhookUrl = String(patch.discordWebhookUrl || '').trim()
    if (Array.isArray(patch.friends)) this.appConfig.friends = normalizeFriendList(patch.friends)
    this._saveAppConfig()
    return this.getAppConfig()
  }

  getFriends () {
    return normalizeFriendList(this.appConfig.friends || DEFAULT_APP_CONFIG.friends)
  }

  setFriends (list) {
    this.appConfig.friends = normalizeFriendList(list)
    this._saveAppConfig()
    return this.getFriends()
  }

  addFriend (username) {
    const clean = String(username || '').trim()
    if (!clean) return this.getFriends()
    return this.setFriends([...this.getFriends(), clean])
  }

  removeFriend (username) {
    const key = String(username || '').trim().replace(/^\.+/, '').toLowerCase()
    if (!key) return this.getFriends()
    return this.setFriends(this.getFriends().filter(f => f.replace(/^\.+/, '').toLowerCase() !== key))
  }

  _normalizeProfile (raw = {}) {
    return {
      id: raw.id || ('prof_' + crypto.randomBytes(4).toString('hex')),
      name: String(raw.name || raw.host || 'ISANC'),
      host: String(raw.host || 'Donutsmp.net').trim(),
      port: Number(raw.port) || 19132,
      version: String(raw.version || '1.26.60').trim(),
      username: String(raw.username || '').trim(),
      offline: !!raw.offline,
      proxyId: raw.proxyId ? String(raw.proxyId) : null,
      autoStart: !!raw.autoStart,
      autoReconnect: raw.autoReconnect !== undefined ? !!raw.autoReconnect : true,
      autoEat: raw.autoEat !== undefined ? !!raw.autoEat : true,
      afk: !!raw.afk,
      autoSell: !!raw.autoSell,
      autoPay: !!raw.autoPay,
      autoPayTarget: String(raw.autoPayTarget || '').trim(),
      autoPayIntervalMin: Math.max(1, Number(raw.autoPayIntervalMin) || 10),
      pacing: { ...defaultBotPacing(), ...(raw.pacing || {}) },
      safety: {
        ...defaultBotSafety(),
        ...(raw.safety || {}),
        whitelist: Array.isArray(raw.safety?.whitelist) ? raw.safety.whitelist : defaultBotSafety().whitelist
      },
      automation: {
        afkMiner: { ...defaultBotAutomation().afkMiner, ...(raw.automation?.afkMiner || {}) },
        mobGrinder: { ...defaultBotAutomation().mobGrinder, ...(raw.automation?.mobGrinder || {}) },
        commandScheduler: { ...defaultBotAutomation().commandScheduler, ...(raw.automation?.commandScheduler || {}) },
        autoPlace: { ...defaultBotAutomation().autoPlace, ...(raw.automation?.autoPlace || {}) }
      },
      updatedAt: Number(raw.updatedAt) || Date.now()
    }
  }

  _loadProfiles () {
    try {
      const raw = JSON.parse(fs.readFileSync(this.profilesPath, 'utf8'))
      if (Array.isArray(raw?.profiles)) {
        this.profiles = raw.profiles.map(p => this._normalizeProfile(p))
        return
      }
    } catch (_) {}

    // Bootstrap awal dari data/servers.json jika ada
    try {
      const srv = JSON.parse(fs.readFileSync(this.legacyServersPath, 'utf8'))
      if (Array.isArray(srv?.servers) && srv.servers.length > 0) {
        this.profiles = srv.servers
          .filter(s => s.host && s.username)
          .map(s => this._normalizeProfile({
            id: s.id,
            name: s.name || s.host,
            host: s.host,
            port: s.port,
            version: s.version,
            username: s.username,
            offline: s.offline,
            autoSell: false,
            autoPay: false
          }))
        this._saveProfiles()
        return
      }
    } catch (_) {}

    this.profiles = []
  }

  _saveProfiles () {
    try {
      fs.mkdirSync(path.dirname(this.profilesPath), { recursive: true })
      fs.writeFileSync(this.profilesPath, JSON.stringify({ updatedAt: Date.now(), profiles: this.profiles }, null, 2))
    } catch (err) {
      console.error('[ProfileStore] Gagal simpan profiles:', err.message)
    }
  }

  listProfiles () {
    return this.profiles.map(p => this._normalizeProfile(p))
  }

  getProfileById (id) {
    const found = this.profiles.find(p => p.id === id)
    return found ? this._normalizeProfile(found) : null
  }

  findProfileByAccount (username, host) {
    const u = String(username || '').toLowerCase()
    const h = String(host || '').toLowerCase()
    const found = this.profiles.find(p => p.username.toLowerCase() === u && (!h || p.host.toLowerCase() === h))
    return found ? this._normalizeProfile(found) : null
  }

  upsertProfile (data) {
    if (!data?.username || !data?.host) throw new Error('username dan host wajib diisi')
    const existingIdx = this.profiles.findIndex(p =>
      (data.id && p.id === data.id) ||
      (p.username.toLowerCase() === String(data.username).toLowerCase() &&
        p.host.toLowerCase() === String(data.host).toLowerCase())
    )
    const base = existingIdx >= 0 ? this.profiles[existingIdx] : {}
    const merged = this._normalizeProfile({
      ...base,
      ...data,
      pacing: { ...(base.pacing || {}), ...(data.pacing || {}) },
      safety: { ...(base.safety || {}), ...(data.safety || {}) },
      automation: {
        afkMiner: { ...(base.automation?.afkMiner || {}), ...(data.automation?.afkMiner || {}) },
        mobGrinder: { ...(base.automation?.mobGrinder || {}), ...(data.automation?.mobGrinder || {}) },
        commandScheduler: { ...(base.automation?.commandScheduler || {}), ...(data.automation?.commandScheduler || {}) },
        autoPlace: { ...(base.automation?.autoPlace || {}), ...(data.automation?.autoPlace || {}) }
      },
      updatedAt: Date.now()
    })
    if (existingIdx >= 0) {
      this.profiles[existingIdx] = merged
    } else {
      this.profiles.push(merged)
    }
    this._saveProfiles()
    return merged
  }

  removeProfile (id) {
    const before = this.profiles.length
    this.profiles = this.profiles.filter(p => p.id !== id)
    if (this.profiles.length !== before) {
      this._saveProfiles()
      return true
    }
    return false
  }
}

module.exports = {
  ProfileStore,
  defaultBotPacing,
  defaultBotSafety,
  defaultBotAutomation,
  DEFAULT_APP_CONFIG
}
