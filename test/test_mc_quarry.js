'use strict'

const assert = require('assert')
const { parseMcText, stripMcFormatting, extractItemDisplay, normalizeBedrockItemName } = require('../lib/mcText')
const { QuarryMiner, resolveTunnelAxis, planTunnelSlices, planAreaWallPanels } = require('../lib/quarryMiner')
const { WorldTracker } = require('../lib/worldTracker')
const { Bot } = require('../lib/botManager')

console.log('=== Offline Test Suite: mcText + QuarryMiner 3x2 + Player Dedup + WorldSlice ===')

// 1. parseMcText formatting, PUA cleanup & translation params
{
  const p = parseMcText('§r§fYou earned §r§d★ §r§f1 shard \uE123for playing')
  assert.strictEqual(p.plain, 'You earned ★ 1 shard for playing')
  assert.ok(p.segments.some(s => s.text.includes('★') && s.color === '#f472b6'))
  assert.ok(p.segments.some(s => s.text.includes('You earned') && s.color === '#f8fafc'))

  const tr = parseMcText('chat.type.text', ['Steve', 'halo §eDonutSMP'])
  assert.strictEqual(tr.plain, '<Steve> halo DonutSMP')

  const rawJson = parseMcText(JSON.stringify({
    rawtext: [
      { text: '§b[Shop] ' },
      { text: 'Terjual ', color: 'green' },
      { text: 'x64' }
    ]
  }))
  assert.strictEqual(rawJson.plain, '[Shop] Terjual x64')
  console.log('✓ parseMcText (codes, PUA cleanup, rawtext, translation)')
}

// 2. Custom server NBT displayName + metadata Bedrock sprite key
{
  const fakeBot = new Bot('t1', { username: 'TestBot', host: 'localhost', port: 19132 })
  fakeBot._itemNames.set(101, 'minecraft:lime_stained_glass_pane')
  fakeBot._itemNames.set(102, 'minecraft:stained_glass')
  fakeBot._itemNames.set(103, 'item.straw_bed')

  const acceptItem = {
    network_id: 101,
    count: 1,
    metadata: 0,
    extra: {
      has_nbt: 'true',
      nbt: {
        version: 1,
        nbt: {
          type: 'compound',
          name: '',
          value: {
            display: {
              type: 'compound',
              value: {
                Name: { type: 'string', value: '§a§lAccept' },
                Lore: {
                  type: 'list',
                  value: { type: 'string', value: ['§7Klik untuk konfirmasi'] }
                }
              }
            }
          }
        }
      }
    }
  }

  const s1 = fakeBot._simplifySlot(acceptItem)
  assert.strictEqual(s1.name, 'lime_stained_glass_pane')
  assert.strictEqual(s1.displayName, 'Accept')
  assert.strictEqual(s1.displayColor, '#4ade80')
  assert.deepStrictEqual(s1.lore, ['Klik untuk konfirmasi'])

  assert.strictEqual(normalizeBedrockItemName('minecraft:stained_glass', 13), 'green_stained_glass')
  assert.strictEqual(normalizeBedrockItemName('item.straw_bed', 0), 'straw_bed')
  console.log('✓ _simplifySlot custom NBT displayName ("Accept") & Bedrock color normalization')
}

// 3. Player dedup, remove_entity & out-of-render pruning
{
  const b = new Bot('t-bot', { username: 'Isan3', host: 'localhost', port: 19132 })
  b.renderDistance = 8 // max track = 8 * 16 + 24 = 152 blocks
  b.runtimeId = 1n
  b.position = { x: 0, y: 64, z: 0 }

  // Duplicate username across different runtime IDs -> deduped to nearest/latest
  b._trackEntity(b._ridKey(10n), {
    runtimeId: 10n, uniqueId: '100', uuid: 'u-1',
    position: { x: 10, y: 64, z: 10 }, name: 'Steve', kind: 'player', updatedAt: Date.now()
  })
  b._trackEntity(b._ridKey(11n), {
    runtimeId: 11n, uniqueId: '101', uuid: 'u-1',
    position: { x: 5, y: 64, z: 5 }, name: 'steve', kind: 'player', updatedAt: Date.now()
  })
  // Player out of render range (250 blocks away > 152) -> must be pruned!
  b._trackEntity(b._ridKey(12n), {
    runtimeId: 12n, uniqueId: '102', uuid: 'u-2',
    position: { x: 250, y: 64, z: 0 }, name: 'FarAway', kind: 'player', updatedAt: Date.now()
  })

  const nearby = b.getNearbyPlayers()
  assert.strictEqual(nearby.length, 1)
  assert.strictEqual(nearby[0].name.toLowerCase(), 'steve')
  assert.strictEqual(b.entities.has('12'), false, 'Out-of-range player must be deleted from map')
  console.log('✓ Player deduplication & out-of-render pruning')
}

// 4. WorldSlice dynamic renderDistance sizing & unlimited Y offset + WorldTracker eviction
{
  const b = new Bot('t-bot', { username: 'Isan3', host: 'localhost', port: 19132 })
  b.position = { x: 0, y: 64, z: 0 }
  b.renderDistance = 12 // auto halfSize = 12*8 = 96 -> size = 193
  const sliceAuto = b.getWorldSlice(0, -100)
  assert.strictEqual(sliceAuto.halfSize, 96)
  assert.strictEqual(sliceAuto.size, 193)
  assert.strictEqual(sliceAuto.centerY, Math.floor(64 - 1.62) - 100)

  const slice160 = b.getWorldSlice(160, 120)
  assert.strictEqual(slice160.halfSize, 160)
  assert.strictEqual(slice160.size, 321)
  assert.strictEqual(slice160.centerY, Math.floor(64 - 1.62) + 120)

  const wt = new WorldTracker()
  assert.strictEqual(wt._maxChunks, 2500)
  wt.setBotChunkCenter(0, 0)
  wt._getOrCreateChunk(0, 0)
  for (let i = 1; i <= 2505; i++) wt._getOrCreateChunk(i, 0)
  assert.strictEqual(wt.chunks.size, 2500)
  assert.ok(wt.chunks.has('0,0'), 'Nearest chunk (0,0) preserved during eviction')
  console.log('✓ Dynamic WorldSlice (up to 321x321), unlimited Y offset, 2500-chunk WorldTracker eviction')
}

// 5. QuarryMiner offline 3x3x1 Vertical Wall (Shard Pickaxe) Tunnel & Area planning + 3D aiming
{
  assert.deepStrictEqual(resolveTunnelAxis('facing', 180), { dir: 'north', fx: 0, fz: -1 })
  assert.deepStrictEqual(resolveTunnelAxis('facing', -90), { dir: 'east', fx: 1, fz: 0 })

  const slices = planTunnelSlices({
    startX: 10, startY: -40, startZ: 20,
    fx: 0, fz: -1, length: 3, width: 3, height: 3, shardPickaxe: true
  })
  assert.strictEqual(slices.length, 3)
  assert.deepStrictEqual(slices[0].center, { x: 10, y: -40, z: 19 })
  assert.strictEqual(slices[0].blocks.length, 9, '3x3x1 vertical wall must have 9 blocks')
  assert.strictEqual(slices[0].panelCenters.length, 1, '3x3x1 wall needs only 1 Shard Pickaxe center break')
  // First block in slice must be exact center of 3x3x1 wall (dy=1, lat=0)
  assert.deepStrictEqual({ x: slices[0].blocks[0].x, y: slices[0].blocks[0].y, z: slices[0].blocks[0].z }, { x: 10, y: -39, z: 19 })

  // Area Box 6x6x6 (216 blocks) -> 2 Y-bands (3 tall) x 2 lanes (3 wide) x 6 depth = 24 vertical 3x3x1 wall panels
  const areaPanels = planAreaWallPanels({ minX: 0, maxX: 5, minY: 10, maxY: 15, minZ: 0, maxZ: 5 })
  assert.strictEqual(areaPanels.length, 24, '6x6x6 area should plan into 24 vertical 3x3x1 wall panels')
  assert.strictEqual(areaPanels[0].blocks.length, 9)

  // Check _aimAtBlock sets non-zero pitch when aiming above eye level
  const mockBot = {
    position: { x: 10.5, y: -40 + 1.62, z: 20.5 },
    yaw: 180,
    pitch: 0,
    inventory: [],
    selectedHotbarSlot: 0
  }
  const qm = new QuarryMiner(mockBot, null)
  qm._aimAtBlock(10, -38, 19)
  assert.ok(mockBot.pitch < -25, `Expected upward pitch < -25 deg when mining overhead block, got ${mockBot.pitch}`)
  console.log('✓ QuarryMiner 3x3x1 vertical Shard Pickaxe tunnel & area planning + 3D aiming')
}

// 6. Farm entity index O(1) lookup, untrack & cap
{
  const b = new Bot('t-farm', { username: 'Isan4', host: 'localhost', port: 19132 })
  b.position = { x: 0, y: 64, z: 0 }
  b._trackEntity('100', { runtimeId: 100n, uniqueId: 'u100', position: { x: 2, y: 64, z: 2 }, name: 'Friend', kind: 'player', updatedAt: Date.now() })
  for (let i = 1000; i < 1500; i++) {
    b._trackEntity(String(i), { runtimeId: BigInt(i), uniqueId: 'm' + i, position: { x: 1, y: 64, z: 1 }, name: 'zombie', kind: 'mob', updatedAt: Date.now() })
  }
  assert.strictEqual(b._playerEntities.size, 1)
  assert.strictEqual(b._entitiesByUniqueId.get('m1250'), '1250')
  const removed = b._untrackEntity(b._entitiesByUniqueId.get('m1250'))
  assert.strictEqual(removed.name, 'zombie')
  assert.strictEqual(b.entities.has('1250'), false)
  assert.strictEqual(b._entitiesByUniqueId.has('m1250'), false)
  assert.strictEqual(b.getNearbyPlayers().length, 1)
  console.log('✓ Farm entity index O(1) lookup & player isolation')
}

// 7. WorldTracker 3D Factorio Voxel Volume (occlusion culling, face masks, glass transparency, cluster badges)
{
  const { loadBedrockPalette } = require('../lib/worldTracker')
  const wt = new WorldTracker('1.26.60')
  wt.palette = loadBedrockPalette('1.26.60')
  const findRid = (name) => {
    for (const [id, nm] of wt.palette.indexToName.entries()) {
      if (nm === name) return id
    }
    return 1
  }
  const grassRid = findRid('grass_block')
  const glassRid = findRid('glass')
  const chestRid = findRid('chest')
  const lavaRid = findRid('lava')
  const stoneRid = findRid('stone')

  // Build a 3x3x3 solid stone cube (center block 0,61,0 is completely buried -> must be culled!)
  for (let x = -1; x <= 1; x++) {
    for (let y = 60; y <= 62; y++) {
      for (let z = -1; z <= 1; z++) {
        wt.blockOverrides.set(`${x},${y},${z}`, stoneRid)
      }
    }
  }
  // Place grass, glass pod, lava inside glass, and 2 chests on top
  wt.blockOverrides.set('3,62,0', grassRid)
  wt.blockOverrides.set('4,62,0', glassRid)
  wt.blockOverrides.set('5,62,0', glassRid)
  wt.blockOverrides.set('4,61,0', lavaRid)
  wt.blockOverrides.set('6,62,0', chestRid)
  wt.blockOverrides.set('7,62,0', chestRid)

  const vol = wt.getBlockVolume3D(0, 62, 0, 10, 4, 4, null)
  assert.ok(vol.count > 0, 'Expected exposed 3D voxels')
  assert.strictEqual(vol.stats.chests, 2, 'Expected 2 chests in stats')
  assert.strictEqual(vol.stats.lava, 1, 'Expected 1 lava in stats')
  assert.ok(vol.badges.some(b => b.kind === 'chest' && b.count === 2), 'Expected clustered 2x Chest badge')

  const raw = Buffer.from(vol.voxelsB64, 'base64')
  assert.strictEqual(vol.format, 'i16_v2', 'Expected i16_v2 format')
  assert.strictEqual(raw.length, vol.count * 8, 'Expected 8 bytes per voxel')
  let foundBuriedCenter = false
  let foundGlassWithCulledSharedFace = false
  for (let i = 0; i < raw.length; i += 8) {
    const dx = raw.readInt16LE(i)
    const dy = raw.readInt16LE(i + 2)
    const dz = raw.readInt16LE(i + 4)
    const mat = raw[i + 6]
    const mask = raw[i + 7]
    if (dx === 0 && dy === -1 && dz === 0) foundBuriedCenter = true
    if (dx === 4 && dy === 0 && dz === 0 && mat === 14) {
      // +X neighbor (5,62,0) is also glass -> bit 2 (+X = 4) must be culled!
      assert.strictEqual(mask & 4, 0, 'Shared face between adjacent glass blocks should be culled')
      foundGlassWithCulledSharedFace = true
    }
  }
  assert.strictEqual(foundBuriedCenter, false, 'Buried center block (0,61,0) must be occlusion-culled')
  assert.strictEqual(foundGlassWithCulledSharedFace, true, 'Glass voxel with shared-face culling should exist')
  console.log('✓ WorldTracker.getBlockVolume3D occlusion culling, glass face merge & Factorio badges')
}

// 8. Non-occluding slabs (zero see-through holes) + smooth_stone full cube + Real-Time Player Skin Store
{
  const { loadBedrockPalette } = require('../lib/worldTracker')
  const wt = new WorldTracker('1.26.60')
  wt.palette = loadBedrockPalette('1.26.60')
  const findRid = (name) => {
    for (const [id, nm] of wt.palette.indexToName.entries()) {
      if (nm === name) return id
    }
    return null
  }
  const stoneRid = findRid('stone')
  const smoothStoneRid = findRid('smooth_stone')
  const slabRid = findRid('stone_block_slab') || findRid('smooth_stone_slab') || findRid('oak_slab')
  assert.ok(stoneRid != null && smoothStoneRid != null && slabRid != null, 'Expected palette entries for stone/smooth_stone/slab')

  // Stone block at (0,61,0) with slab directly on top at (0,62,0), and smooth_stone at (2,62,0)
  wt.blockOverrides.set('0,61,0', stoneRid)
  wt.blockOverrides.set('0,62,0', slabRid)
  wt.blockOverrides.set('2,62,0', smoothStoneRid)

  const vol = wt.getBlockVolume3D(0, 62, 0, 6, 4, 4, null)
  const raw = Buffer.from(vol.voxelsB64, 'base64')
  let stoneUnderSlabTopVisible = false
  let smoothStoneMat = -1
  for (let i = 0; i < raw.length; i += 8) {
    const dx = raw.readInt16LE(i)
    const dy = raw.readInt16LE(i + 2)
    const dz = raw.readInt16LE(i + 4)
    const mat = raw[i + 6]
    const mask = raw[i + 7]
    if (dx === 0 && dy === -1 && dz === 0 && (mask & 1) !== 0) stoneUnderSlabTopVisible = true
    if (dx === 2 && dy === 0 && dz === 0) smoothStoneMat = mat
  }
  assert.strictEqual(stoneUnderSlabTopVisible, true, 'Solid block under half-slab MUST keep its +Y face (no see-through gap!)')
  assert.strictEqual(smoothStoneMat, 6, 'smooth_stone must be full cube matId=6, not half-slab matId=39')

  // Real-time skin storage, 128x128 downsample -> 64x64, and live hash update via UUID
  const bot = new Bot('t_skin', { host: '127.0.0.1', port: 19132, username: 'SkinTester', version: '1.26.60', offline: true })
  const hdBuf = Buffer.alloc(128 * 128 * 4, 0xCC)
  bot._storePlayerSkin('Alice', '1111-2222-3333', { skin_data: { width: 128, height: 128, data: hdBuf } })
  const s1 = bot.getPlayerSkin('alice')
  assert.ok(s1, 'Expected stored skin for Alice')
  assert.strictEqual(s1.width, 64, '128x128 HD skin must downsample to 64x64')
  assert.strictEqual(s1.height, 64)
  assert.strictEqual(Buffer.from(s1.rgbaB64, 'base64').length, 64 * 64 * 4)

  // Live skin change via UUID only (player_skin packet)
  const updatedBuf = Buffer.alloc(64 * 64 * 4, 0xFF)
  bot._storePlayerSkin('', '1111-2222-3333', { skin_data: { width: 64, height: 64, data: updatedBuf } })
  const s2 = bot.getPlayerSkin('Alice')
  assert.ok(s2 && s2.hash !== s1.hash, 'Real-time skin change via UUID must update hash for username lookup')

  // Persona 256x256 custom-geometry skin must fall back cleanly to Classic Steve 64x64 (not garbled face!)
  const personaBuf = Buffer.alloc(256 * 256 * 4, 0x00)
  bot._storePlayerSkin('PersonaBot', '9999-8888', { persona: true, skin_data: { width: 256, height: 256, data: personaBuf } })
  const sP = bot.getPlayerSkin('PersonaBot')
  assert.ok(sP && sP.hash.startsWith('steve_'), 'Persona 256x256 skin must use clean Classic Steve 64x64 fallback')
  const steveRaw = Buffer.from(sP.rgbaB64, 'base64')
  let faceAlpha = 0
  for (let y = 8; y < 16; y++) for (let x = 8; x < 16; x++) if (steveRaw[(y * 64 + x) * 4 + 3] === 255) faceAlpha++
  assert.strictEqual(faceAlpha, 64, 'Classic Steve fallback must have full 64/64 opaque face pixels')
  console.log('✓ Non-occluding slabs (zero see-through) + smooth_stone full cube + Real-Time Player Skin Store')
}

// 9. Friend List matching (case-insensitive + Geyser dot prefix) & 128-block tall 3D volume
{
  const b = new Bot('t_fr', { username: 'Isan8', host: 'localhost', port: 19132 })
  b.safety.whitelist = ['TemanGeyser']
  assert.strictEqual(b.isFriend('temangeyser'), true)
  assert.strictEqual(b.isFriend('.TemanGeyser'), true, 'Geyser dot-prefixed friend name must be recognized as friend')
  assert.strictEqual(b.isFriend('RandomStranger99'), false)

  const wt = new WorldTracker('1.26.60')
  const vol128 = wt.getBlockVolume3D(0, 64, 0, 16, 64, 64, null)
  assert.strictEqual(vol128.minY, 0)
  assert.strictEqual(vol128.maxY, 128)
  assert.strictEqual(vol128.maxY - vol128.minY, 128, '3D map vertical span must be 64 below + 64 above = 128 blocks')
  console.log('✓ Friend List (.Geyser prefix matching) + 128-block tall 3D map span')
}

console.log('ALL OFFLINE ASSERTIONS PASSED!')
