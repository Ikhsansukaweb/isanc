'use strict'

const assert = require('assert')
const fs = require('fs')
const os = require('os')
const path = require('path')
const { ProfileStore } = require('../lib/profileStore')
const { EconomyLedger, parseMoneyToken } = require('../lib/economyLedger')
const { ScriptRunner } = require('../lib/scriptRunner')

async function run () {
  const tmpDir = fs.mkdtempSync(path.join(os.tmpdir(), 'isanc_core_test_'))
  try {
    // 1. ProfileStore
    const profPath = path.join(tmpDir, 'profiles.json')
    const cfgPath = path.join(tmpDir, 'app_config.json')
    const store = new ProfileStore({ profilesPath: profPath, appConfigPath: cfgPath, legacyServersPath: path.join(tmpDir, 'none.json') })
    const saved = store.upsertProfile({
      username: 'Isan3',
      host: 'Donutsmp.net',
      port: 19132,
      autoSell: true,
      autoPay: true,
      autoPayTarget: 'Sannbets',
      pacing: { sellMoveMinMs: 200, sellMoveMaxMs: 320 },
      safety: { strangerAction: 'pause', whitelist: ['Isan1', 'Sannbets'] }
    })
    assert.strictEqual(saved.username, 'Isan3')
    assert.strictEqual(saved.pacing.sellMoveMinMs, 200)
    const reloaded = new ProfileStore({ profilesPath: profPath, appConfigPath: cfgPath, legacyServersPath: path.join(tmpDir, 'none.json') })
    assert.strictEqual(reloaded.listProfiles().length, 1)
    assert.strictEqual(reloaded.findProfileByAccount('isan3', 'donutsmp.net').autoPayTarget, 'Sannbets')

    const appCfg = store.updateAppConfig({ themePreset: 2, hideNonSchematicCoords: true, maxBotsPerProxy: 2 })
    assert.strictEqual(appCfg.themePreset, 2)
    assert.strictEqual(appCfg.hideNonSchematicCoords, true)

    // 2. EconomyLedger
    assert.strictEqual(parseMoneyToken('§r§2$ §r§f6.8K'), 6800)
    assert.strictEqual(parseMoneyToken('$ 10.1K'), 10100)
    assert.strictEqual(parseMoneyToken('$ 1.25M'), 1250000)
    assert.strictEqual(parseMoneyToken('$ 1,859,312'), 1859312)

    const ecoPath = path.join(tmpDir, 'economy.json')
    const ledger = new EconomyLedger(ecoPath)
    ledger.recordEvent({ type: 'sell', bot: 'Isan3', amount: 6800, stacks: 53 })
    ledger.recordEvent({ type: 'sell', bot: 'Isan3', amount: 10100, stacks: 53 })
    ledger.recordEvent({ type: 'pay', bot: 'Isan3', target: 'Sannbets', amount: 16500 })
    ledger.flush()
    const sum = ledger.getSummary(24)
    assert.strictEqual(sum.totals.sellTotal, 16900)
    assert.strictEqual(sum.totals.sellStacks, 106)
    assert.strictEqual(sum.totals.payTotal, 16500)

    // 3. ScriptRunner
    const runner = new ScriptRunner(path.join(tmpDir, 'scripts'))
    const sent = []
    const fakeBot = {
      id: 'bot_test',
      config: { username: 'IsanTest' },
      status: 'spawned',
      health: 20,
      food: 20,
      autoSell: false,
      _fullInventoryJSON: () => [],
      getNearbyPlayers: () => [],
      chatSend: (m) => sent.push(m)
    }
    const sName = runner.saveScript('my_test', 'log("hi", bot.name); await bot.chat("/bal"); while (!isAborted()) { await sleep(50); }')
    assert.strictEqual(sName, 'my_test.js')
    await runner.run(fakeBot, runner.listScripts().find(s => s.name === sName).content, sName)
    await new Promise(r => setTimeout(r, 80))
    assert.deepStrictEqual(sent, ['/bal'])
    assert(runner.getState().running !== null)
    runner.stop()
    assert.strictEqual(runner.getState().running, null)

    console.log('TEST_CORE_MODULES_OK')
  } finally {
    fs.rmSync(tmpDir, { recursive: true, force: true })
  }
}

run().catch(err => {
  console.error(err)
  process.exit(1)
})
