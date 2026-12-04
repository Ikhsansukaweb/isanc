'use strict'

const { ProxyPool } = require('./socks5Udp')
const { ProfileStore } = require('./profileStore')
const { EconomyLedger } = require('./economyLedger')
const { ScriptRunner } = require('./scriptRunner')

const proxyPool = new ProxyPool()
const profileStore = new ProfileStore()
const economyLedger = new EconomyLedger()
const scriptRunner = new ScriptRunner()

module.exports = {
  proxyPool,
  profileStore,
  economyLedger,
  scriptRunner
}
