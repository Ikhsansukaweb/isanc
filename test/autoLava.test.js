const test = require('node:test')
const assert = require('node:assert/strict')
const {
  AutoLava,
  parseMoneyText,
  parseDeliveredLore,
  parseOrderEachPrice,
  isPlainBucketSlot,
  isLavaBucketSlot,
  isBridgeBlockSlot,
  findCheapestDirtListing,
  findCheapestFoodListing,
  calculateOrderAmount,
  calculateCycleProfitPayout
} = require('../lib/autoLava')
const { WorldTracker } = require('../lib/worldTracker')
const { Bot } = require('../lib/botManager')

test('AutoLava parsers: money, delivered lore, and plain bucket filtering', () => {
  assert.equal(parseMoneyText('$ 10K each'), 10000)
  assert.equal(parseMoneyText('$ 11.6K each'), 11600)
  assert.equal(parseMoneyText('$ 3.5M'), 3500000)
  assert.equal(parseMoneyText('$ 5,000'), 5000)
  assert.equal(parseMoneyText('30'), 30)

  assert.deepEqual(
    parseDeliveredLore(['$ 5K each', '30/100 Delivered', 'Click to deliver items']),
    { delivered: 30, total: 100 }
  )
  assert.deepEqual(
    parseDeliveredLore(['$ 9.3K each', '3.2k/4k Delivered']),
    { delivered: 3200, total: 4000 }
  )
  assert.equal(parseOrderEachPrice(['Blue', '$ 126K each', '235/1k Delivered']), 126000)

  assert.equal(isPlainBucketSlot({ name: 'bucket', displayName: 'Buckets' }), true)
  assert.equal(isPlainBucketSlot({ name: 'bucket', displayName: '' }), true)
  assert.equal(isPlainBucketSlot({ name: 'lava_bucket', displayName: 'Lava Buckets' }), false)
  assert.equal(isPlainBucketSlot({ name: 'axolotl_bucket', displayName: 'Buckets of Axolotl' }), false)
  assert.equal(isPlainBucketSlot({ name: 'water_bucket', displayName: 'Water Buckets' }), false)
  assert.equal(isLavaBucketSlot({ name: 'lava_bucket' }), true)
  assert.equal(isLavaBucketSlot({ name: 'bucket' }), false)
})

test('AutoLava calculateOrderAmount enforces DonutSMP 2% tax & reserve balance', () => {
  // Balance $102,001, price $1,000 -> with 2% tax each costs $1,020 -> max 100 buckets ($102,000)
  const r1 = calculateOrderAmount({ balance: 102001, pricePerBucket: 1000 })
  assert.equal(r1.amount, 100)
  assert.ok(r1.estimatedTotal <= 102001)

  // Reserve $50,000 from $100,000 -> $50,000 usable -> at $5,000 (+2% = $5,100) -> 9 buckets
  const r2 = calculateOrderAmount({ balance: 100000, pricePerBucket: 5000, reserveBalance: 50000 })
  assert.equal(r2.amount, 9)
  assert.equal(r2.amount * 5000 * 1.02 <= 50000, true)

  // maxOrderAmount cap
  const r3 = calculateOrderAmount({ balance: 5000000, pricePerBucket: 1000, maxOrderAmount: 64 })
  assert.equal(r3.amount, 64)

  // +5% markup on highest market bucket price ($5,000 -> $5,250)
  const bot = new Bot('test_al_markup', { host: 'Donutsmp.net', port: 19132, version: '1.26.60', username: 'MarkupTest', offline: true })
  assert.equal(bot.autoLava.config.priceMarkupPct, 5)
  assert.equal(Math.ceil(5000 * (1 + bot.autoLava.config.priceMarkupPct / 100)), 5250)

  // 50% profit payout calculation: modal $4M -> end balance $9.5M -> profit $5.5M -> 50% ($2.75M incl. 2% pay tax) sent, ~$6.75M stays as modal!
  const p1 = calculateCycleProfitPayout({ balanceNow: 9500000, cycleCapitalBefore: 4000000, profitPayPct: 50 })
  assert.equal(p1.profit, 5500000)
  assert.equal(p1.grossShare, 2750000)
  assert.equal(p1.payAmount, Math.floor((2750000 - 1) / 1.02))
  assert.ok(p1.remainingCapital >= 6750000 && p1.remainingCapital <= 6750010)

  // Mid-cycle start (cycleCapitalBefore = 0): uses cycleSellRevenue - cycleDirtSpent
  const p2 = calculateCycleProfitPayout({ balanceNow: 1200000, cycleCapitalBefore: 0, cycleSellRevenue: 1000000, cycleDirtSpent: 5000, profitPayPct: 50 })
  assert.equal(p2.profit, 995000)
  assert.equal(p2.grossShare, 497500)
  assert.ok(p2.payAmount > 0 && p2.remainingCapital > 700000)

  // No profit -> payAmount = 0 (modal untouched)
  const p3 = calculateCycleProfitPayout({ balanceNow: 3900000, cycleCapitalBefore: 4000000, profitPayPct: 50 })
  assert.equal(p3.profit, 0)
  assert.equal(p3.payAmount, 0)
})

test('AutoLava chat listeners track delivery notifications, order confirm, and RTP cooldown', () => {
  const bot = new Bot('test_al_chat', {
    host: 'Donutsmp.net',
    port: 19132,
    version: '1.26.60',
    username: 'AutoLavaTest',
    offline: true
  })
  const al = bot.autoLava
  al.stats.orderedAmount = 100

  al.onServerChat('Players delivered you 30')
  assert.equal(al.stats.deliveredCount, 30)
  al.onServerChat('Players delivered you 70')
  assert.equal(al.stats.deliveredCount, 100)

  let confirmRes = null
  al._pendingOrderConfirm = (r) => { confirmRes = r }
  al.onServerChat('You ordered 30 Buckets')
  assert.equal(confirmRes?.ok, true)

  al.onServerChat('You must wait 14 seconds before using /rtp again.')
  assert.equal(al._pendingRtpCooldownSec, 14)
})

test('WorldTracker.isLavaSource distinguishes source lava (liquid_depth=0) vs flowing lava and finds safe stand pos', () => {
  const wt = new WorldTracker('1.26.60')
  const md = require('minecraft-data')('bedrock_1.26.60')
  const lavaSrcId = md.blockStates.findIndex(s => s.name === 'lava' && s.states?.liquid_depth?.value === 0)
  const lavaFlowId = md.blockStates.findIndex(s => s.name === 'lava' && s.states?.liquid_depth?.value === 4)
  const netherrackId = md.blockStates.findIndex(s => s.name === 'netherrack')
  const airId = md.blockStates.findIndex(s => s.name === 'air')
  assert.ok(lavaSrcId > 0 && lavaFlowId > 0 && netherrackId > 0)

  wt.blockNetworkIdsAreHashes = false
  // Floor of netherrack at y=30, air at y=31,32; bot stands at y=31 (1 block ABOVE lava at y=30!)
  // Lava source at (2,30,0), flowing lava at (3,30,0) -> safe to scoop from (0,31,0)
  for (let x = -2; x <= 4; x++) {
    for (let z = -2; z <= 2; z++) {
      wt.blockOverrides.set(`${x},29,${z}`, netherrackId)
      wt.blockOverrides.set(`${x},30,${z}`, x <= 1 ? netherrackId : airId)
      wt.blockOverrides.set(`${x},31,${z}`, airId)
      wt.blockOverrides.set(`${x},32,${z}`, airId)
    }
  }
  wt.blockOverrides.set('2,30,0', lavaSrcId)
  wt.blockOverrides.set('3,30,0', lavaFlowId)

  assert.equal(wt.isLavaSource(2, 30, 0), true)
  assert.equal(wt.isLavaSource(3, 30, 0), false)
  assert.equal(wt.isLavaSource(0, 30, 0), false)

  const bot = new Bot('test_al_nav', {
    host: 'Donutsmp.net',
    port: 19132,
    version: '1.26.60',
    username: 'AutoLavaNav',
    offline: true
  })
  bot.worldTracker = wt
  bot.position = { x: 0.5, y: 31 + 1.62, z: 0.5 }
  const target = bot.autoLava._findReachableLavaTarget()
  assert.ok(target, 'should find reachable source lava at (2,30,0)')
  assert.deepEqual(target.lava, { x: 2, y: 30, z: 0 })
  assert.equal(target.walkDist, 0) // already within safe reach from (0,31,0)!

  // Cell at same Y as flowing lava (1,30,0) next to (2,30,0) lava MUST be rejected as unsafe!
  wt.blockOverrides.set('1,30,0', airId)
  assert.equal(bot.autoLava._isSafeStandCell(1, 30, 0), false, 'standing adjacent to same-Y lava must be forbidden')
  assert.equal(bot.autoLava._isSafeStandCell(0, 31, 0), true, 'standing 1 block above lava level must be safe')

  // Stress test: giant lava ocean (40x40) with no reachable shore must complete in <100ms without freezing event loop
  const wtOcean = new WorldTracker('1.26.60')
  wtOcean.blockNetworkIdsAreHashes = false
  for (let x = -20; x <= 20; x++) {
    for (let z = -20; z <= 20; z++) {
      wtOcean.blockOverrides.set(`${x},30,${z}`, Math.abs(x) <= 5 && Math.abs(z) <= 5 ? netherrackId : lavaSrcId)
      wtOcean.blockOverrides.set(`${x},31,${z}`, airId)
      wtOcean.blockOverrides.set(`${x},32,${z}`, airId)
    }
  }
  bot.worldTracker = wtOcean
  bot.position = { x: 0.5, y: 31 + 1.62, z: 0.5 }
  const t0 = Date.now()
  const oceanTarget = bot.autoLava._findReachableLavaTarget()
  const elapsedMs = Date.now() - t0
  assert.ok(oceanTarget, 'should find shore lava at edge of 5x5 island')
  assert.ok(elapsedMs < 100, `BFS lava scan took too long: ${elapsedMs}ms`)
})

test('WorldTracker rejects flowing_lava (even depth=0) & AutoLava finds cheapest dirt stack and bridge candidate', () => {
  const wt = new WorldTracker('1.26.60')
  const md = require('minecraft-data')('bedrock_1.26.60')
  const lavaSrcId = md.blockStates.findIndex(s => s.name === 'lava' && s.states?.liquid_depth?.value === 0)
  const flowingDepth0Id = md.blockStates.findIndex(s => s.name === 'flowing_lava' && s.states?.liquid_depth?.value === 0)
  const netherrackId = md.blockStates.findIndex(s => s.name === 'netherrack')
  const airId = md.blockStates.findIndex(s => s.name === 'air')
  wt.blockNetworkIdsAreHashes = false

  wt.blockOverrides.set('0,30,0', flowingDepth0Id)
  assert.equal(wt.isLavaSource(0, 30, 0), false, 'flowing_lava must NEVER be treated as scoopable source lava')
  wt.blockOverrides.set('1,30,0', lavaSrcId)
  assert.equal(wt.isLavaSource(1, 30, 0), true)

  // Cheapest dirt stack picker from /ah dirt
  const cheapest = findCheapestDirtListing([
    { slot: 0, name: 'dirt', count: 16, lore: ['Price: $ 200'] },
    { slot: 1, name: 'dirt', count: 64, lore: ['Price: $ 2.5K'] },
    { slot: 2, name: 'dirt', count: 64, lore: ['Price: $ 1.2K'] },
    { slot: 3, name: 'coarse_dirt', count: 64, lore: ['Price: $ 100'] },
    { slot: 4, name: 'dirt', count: 64, lore: ['Price: $ 99K'] }
  ], 50000)
  assert.ok(cheapest)
  assert.equal(cheapest.slot, 2)
  assert.equal(cheapest.price, 1200)
  assert.equal(cheapest.count, 64)

  // Bridge candidate across air gap toward lava lake at x = 8..12, y = 30
  const wtBr = new WorldTracker('1.26.60')
  wtBr.blockNetworkIdsAreHashes = false
  for (let x = -2; x <= 12; x++) {
    for (let z = -2; z <= 2; z++) {
      wtBr.blockOverrides.set(`${x},30,${z}`, x <= 2 ? netherrackId : (x >= 8 ? lavaSrcId : airId))
      wtBr.blockOverrides.set(`${x},31,${z}`, airId)
      wtBr.blockOverrides.set(`${x},32,${z}`, airId)
    }
  }
  const bot = new Bot('test_al_bridge', {
    host: 'Donutsmp.net',
    port: 19132,
    version: '1.26.60',
    username: 'BridgeTest',
    offline: true
  })
  bot.worldTracker = wtBr
  bot.position = { x: 0.5, y: 31 + 1.62, z: 0.5 }
  assert.equal(bot.autoLava._findReachableLavaTarget(), null)
  const cand = bot.autoLava._findBridgeCandidate()
  assert.ok(cand, 'should find a bridge edge candidate toward lava lake')
  assert.deepEqual(cand.stand, { x: 2, y: 31, z: 0 })
  assert.deepEqual(cand.placePos, { x: 3, y: 30, z: 0 })
  assert.equal(cand.face, 5) // +X face
  assert.equal(isBridgeBlockSlot({ name: 'dirt' }), true)

  // Full-render lava ocean cluster detection (60 blocks away, beyond old 24-block cap!)
  const wtFar = new WorldTracker('1.26.60')
  wtFar.blockNetworkIdsAreHashes = false
  for (let x = 52; x <= 68; x += 2) {
    for (let z = -8; z <= 8; z += 2) {
      wtFar.blockOverrides.set(`${x},30,${z}`, lavaSrcId)
      wtFar.blockOverrides.set(`${x},31,${z}`, airId)
    }
  }
  bot.worldTracker = wtFar
  bot.renderDistance = 16
  bot.position = { x: 0.5, y: 31 + 1.62, z: 0.5 }
  const tOcean = Date.now()
  const ocean = bot.autoLava._findLavaOceanCluster()
  assert.ok(ocean, 'should detect dense lava ocean 60 blocks away within full render distance')
  assert.ok(ocean.x >= 52 && ocean.x <= 68)
  assert.ok(ocean.density >= 3)
  assert.ok(Date.now() - tOcean < 100, 'full-render lava ocean scan must stay fast (<100ms)')

  // Cheapest golden_carrot stack picker from /ah golden carrot (ignores x1 singles when minStackCount=32!)
  const bestFood = findCheapestFoodListing([
    { slot: 0, name: 'carrot', count: 64, lore: ['Price: $ 500'] },
    { slot: 1, name: 'golden_carrot', count: 64, lore: ['Price: $ 35K'] },
    { slot: 2, name: 'golden_carrot', count: 64, lore: ['Price: $ 18.5K'] },
    { slot: 3, name: 'golden_carrot', count: 1, lore: ['Price: $ 5K'] }
  ], 120000)
  assert.ok(bestFood)
  assert.equal(bestFood.slot, 2)
  assert.equal(bestFood.price, 18500)

  // Bot high up on Y=66 cliff MUST NOT target lava ocean 35 blocks below at Y=31 (triggers /rtp nether instead of pacing!)
  bot.position = { x: 0.5, y: 66.62, z: 0.5 }
  assert.equal(bot.autoLava._findLavaOceanCluster(), null)

  // Line-of-Sight raycast blocks obscured lava behind a solid wall (zero "kehalang block"!)
  const wtLos = new WorldTracker('1.26.60')
  wtLos.blockNetworkIdsAreHashes = false
  for (let x = -1; x <= 4; x++) {
    for (let y = 29; y <= 33; y++) {
      wtLos.blockOverrides.set(`${x},${y},0`, y === 30 && x <= 1 ? netherrackId : airId)
    }
  }
  wtLos.blockOverrides.set('3,30,0', lavaSrcId)
  bot.worldTracker = wtLos
  assert.equal(bot.autoLava._hasClearLineOfSight(0.5, 32.62, 0.5, 3.5, 30.85, 0.5, { x: 3, y: 30, z: 0 }), true)
  // Place solid wall between bot and lava at (1,31,0) & (1,32,0)
  wtLos.blockOverrides.set('1,31,0', netherrackId)
  wtLos.blockOverrides.set('1,32,0', netherrackId)
  assert.equal(bot.autoLava._hasClearLineOfSight(0.5, 32.62, 0.5, 3.5, 30.85, 0.5, { x: 3, y: 30, z: 0 }), false)
})

test('AutoLava async ocean scan supports downhill slopes (Y=48 -> Y=31) & fleet spread repulsion', async () => {
  const wt = new WorldTracker('1.26.60')
  const md = require('minecraft-data')('bedrock_1.26.60')
  const lavaSrcId = md.blockStates.findIndex(s => s.name === 'lava' && s.states?.liquid_depth?.value === 0)
  const airId = md.blockStates.findIndex(s => s.name === 'air')
  wt.blockNetworkIdsAreHashes = false

  // Two symmetric lava oceans: West (-32..-20, y=31) and East (+20..+32, y=31)
  for (let x = -32; x <= -20; x += 2) {
    for (let z = -6; z <= 6; z += 2) {
      wt.blockOverrides.set(`${x},31,${z}`, lavaSrcId)
      wt.blockOverrides.set(`${x},32,${z}`, airId)
    }
  }
  for (let x = 20; x <= 32; x += 2) {
    for (let z = -6; z <= 6; z += 2) {
      wt.blockOverrides.set(`${x},31,${z}`, lavaSrcId)
      wt.blockOverrides.set(`${x},32,${z}`, airId)
    }
  }

  const botA = new Bot('spread_a', { host: 'Donutsmp.net', port: 19132, version: '1.26.60', username: 'SpreadA', offline: true })
  const botB = new Bot('spread_b', { host: 'Donutsmp.net', port: 19132, version: '1.26.60', username: 'SpreadB', offline: true })
  botA.worldTracker = wt
  botB.worldTracker = wt
  botA.renderDistance = 12
  botB.renderDistance = 12
  // Bot A on gentle downhill slope Y=48 -> must detect Y=31 ocean (no wasted RTP!)
  botA.position = { x: -2, y: 48 + 1.62, z: 0 }
  const downhillOcean = await botA.autoLava._findLavaOceanClusterAsync()
  assert.ok(downhillOcean, 'Y=48 slope should detect Y=31 lava ocean')
  assert.equal(downhillOcean.y, 31)

  // Peer repulsion: Bot B is right to the East of Bot A (+4, 32, 0) -> Bot A should spread WEST (< 0)!
  botA.position = { x: 0, y: 32 + 1.62, z: 0 }
  botB.position = { x: 4, y: 32 + 1.62, z: 0 }
  botA.autoLava._getPeerBots = () => [{ id: botB.id, x: 4, y: 33.62, z: 0 }]
  const spreadOceanA = await botA.autoLava._findLavaOceanClusterAsync()
  assert.ok(spreadOceanA && spreadOceanA.x < 0, `Bot A should spread West away from Bot B, got x=${spreadOceanA?.x}`)
})

test('AutoLava _ensureLavaSubChunksLoaded waits for level_chunk & prioritizes subY=1 (Y=16..31)', async () => {
  const wt = new WorldTracker('1.26.60')
  wt.usesSubChunkRequests = true
  wt._client = { queue () {} }
  wt.dimension = 1
  wt.minSubY = 0
  wt.maxSubY = 7

  const requestedRanges = []
  wt.requestAreaSubChunks = (minX, minY, minZ, maxX, maxY, maxZ) => {
    requestedRanges.push({ minX, minY, minZ, maxX, maxY, maxZ })
    // Simulate server decoding subY=1 for all registered chunk columns
    for (const col of wt.chunks.values()) {
      col.set(1, { allAir: false })
    }
    return wt.chunks.size
  }

  const bot = new Bot('subchunk_wait', { host: 'Donutsmp.net', port: 19132, version: '1.26.60', username: 'SubWait', offline: true })
  bot.status = 'spawned'
  bot.client = wt._client
  bot.worldTracker = wt
  bot.position = { x: 8.5, y: 50.62, z: 8.5 }
  bot.autoLava._running = true
  bot.autoLava._runGen = 1

  // Initially 0 chunk columns exist (just teleported via /rtp nether!)
  // Simulate level_chunk packets arriving 200ms after teleport
  setTimeout(() => {
    for (let cx = -2; cx <= 2; cx++) {
      for (let cz = -2; cz <= 2; cz++) {
        wt.chunks.set(`${cx},${cz}`, new Map())
      }
    }
  }, 200)

  const decoded = await bot.autoLava._ensureLavaSubChunksLoaded(1, 3000)
  assert.ok(decoded >= 14, `Expected >= 14 decoded subY=1 chunks, got ${decoded}`)
  assert.ok(requestedRanges.length >= 1, 'Should request subchunks once level_chunk arrives')
  assert.equal(requestedRanges[0].minY, 16)
  assert.equal(requestedRanges[0].maxY, 31)
})

test('AutoLava _walkCloserToLavaOcean crosses plateau toward slope without infinite pacing', async () => {
  const wt = new WorldTracker('1.26.60')
  const md = require('minecraft-data')('bedrock_1.26.60')
  const netherrackId = md.blockStates.findIndex(s => s.name === 'netherrack')
  const airId = md.blockStates.findIndex(s => s.name === 'air')
  wt.blockNetworkIdsAreHashes = false

  // Flat Nether plateau at Y=48 (solid floor at Y=47) extending from x=0..18, z=-1..1
  for (let x = -2; x <= 18; x++) {
    for (let z = -1; z <= 1; z++) {
      wt.blockOverrides.set(`${x},47,${z}`, netherrackId)
      wt.blockOverrides.set(`${x},48,${z}`, airId)
      wt.blockOverrides.set(`${x},49,${z}`, airId)
    }
  }

  const bot = new Bot('plateau_walk', { host: 'Donutsmp.net', port: 19132, version: '1.26.60', username: 'Plateau', offline: true })
  bot.status = 'spawned'
  bot.client = { queue () {} }
  bot.worldTracker = wt
  bot.position = { x: 0.5, y: 48 + 1.62, z: 0.5 }
  bot.autoLava._running = true
  bot.autoLava._runGen = 1
  bot.walkToAsync = async (tx, ty, tz) => {
    bot.position = { x: tx, y: ty + 1.62, z: tz }
    return true
  }

  // Ocean at (40, 31, 0): bot is on Y=48 plateau -> should allow crossing plateau toward x=18 (hop 1)
  const ocean = { x: 40, y: 31, z: 0, density: 8, dist: 40 }
  const hop1 = await bot.autoLava._walkCloserToLavaOcean(ocean, 1)
  assert.equal(hop1, true)
  assert.ok(bot.position.x > 10, `Should walk across plateau toward ocean, got x=${bot.position.x}`)
  assert.equal(bot.autoLava._flatDownhillHops, 1)

  // If plateau still has no slope after 2 flat hops, stop returning true (prevents pacing forever!)
  bot.autoLava._flatDownhillHops = 2
  bot.position = { x: 0.5, y: 48 + 1.62, z: 0.5 }
  const hop3 = await bot.autoLava._walkCloserToLavaOcean(ocean, 1)
  assert.equal(hop3, false)
})

test('Watchdog auto-reconnects on zombie silent connection, stuck movement, and resumes AutoLava', () => {
  // 1) Zombie silent server (>35s no inbound packets) -> triggers forceReconnectAndResume & marks autoLava resume
  const bot1 = new Bot('wd_zombie', { host: 'Donutsmp.net', port: 19132, version: '1.26.60', username: 'WdZombie', offline: true, autoReconnect: false })
  bot1.status = 'spawned'
  bot1.client = { close () { this.closed = true } }
  bot1.position = { x: 10, y: 33.62, z: 10 }
  bot1.autoLava._running = true
  bot1._lastInboundPacketAt = Date.now() - 40000
  bot1._checkHealthWatchdog()
  assert.equal(bot1._resumeAutoLavaAfterReconnect, true, 'Should mark autoLava for auto-resume after reconnect')
  assert.ok(bot1._reconnectTimer, 'Should schedule one-shot reconnect even when autoReconnect=false')
  bot1.disconnect()

  // 2) Bot frozen completely (<0.15 blocks) for >60s while actively trying to walk -> triggers forceReconnectAndResume
  const bot2 = new Bot('wd_stuck', { host: 'Donutsmp.net', port: 19132, version: '1.26.60', username: 'WdStuck', offline: true, autoReconnect: false })
  bot2.status = 'spawned'
  bot2.client = { close () {} }
  bot2.position = { x: 10, y: 33.62, z: 10 }
  bot2._lastInboundPacketAt = Date.now()
  bot2._lastMoveIntentAt = Date.now()
  bot2._moveWatchPos = { x: 10.02, y: 33.62, z: 10.02 }
  bot2._moveStuckSince = Date.now() - 65000
  let forcedReason = null
  bot2.forceReconnectAndResume = (r) => { forcedReason = r; return true }
  bot2._checkHealthWatchdog()
  assert.ok(forcedReason && /membeku|tidak bergeser/i.test(forcedReason), `Expected frozen server reconnect, got: ${forcedReason}`)

  // 3) Healthy idle bot (receiving packets, not trying to move) -> must NOT trigger reconnect
  const bot3 = new Bot('wd_healthy', { host: 'Donutsmp.net', port: 19132, version: '1.26.60', username: 'WdHealthy', offline: true })
  bot3.status = 'spawned'
  bot3.client = { close () {} }
  bot3.position = { x: 10, y: 33.62, z: 10 }
  bot3._lastInboundPacketAt = Date.now() - 2000
  bot3._lastMoveIntentAt = 0
  let falseTrigger = false
  bot3.forceReconnectAndResume = () => { falseTrigger = true; return true }
  bot3._checkHealthWatchdog()
  assert.equal(falseTrigger, false, 'Healthy idle bot must not falsely reconnect')

  // 4) Substring "ban" inside words like "rubberband" must NOT be mistaken for a server ban
  const { computeReconnectPolicy } = require('../lib/netResilience')
  const polRubber = computeReconnectPolicy({ reasonStr: 'Bot terkunci setback/rubberband', aliveMs: 25000, consecutiveDisconnects: 1, baseDelayMs: 10000 })
  assert.equal(polRubber.shouldReconnect, true)
  const polBan = computeReconnectPolicy({ reasonStr: 'You are banned from this server', aliveMs: 25000, consecutiveDisconnects: 1, baseDelayMs: 10000 })
  assert.equal(polBan.shouldReconnect, false)
})
