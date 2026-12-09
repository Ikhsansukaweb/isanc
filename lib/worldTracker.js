'use strict'

const EventEmitter = require('events')
const nbt = require('prismarine-nbt')
const mcDataLoader = require('minecraft-data')
const { isAirBlock } = require('./schematicParser')

// Cache tabel blockStates per versi Bedrock agar tidak dibangun ulang untuk tiap bot
const paletteCache = new Map()

/**
 * Hitung FNV-1a 32-bit hash untuk Bedrock block state NBT (standar BDS/Geyser modern
 * ketika start_game.block_network_ids_are_hashes === true).
 */
function fnv1a32 (buffer) {
  let hash = 0x811c9dc5
  for (let i = 0; i < buffer.length; i++) {
    hash ^= buffer[i]
    hash = Math.imul(hash, 0x01000193)
  }
  return hash | 0
}

function serializeBlockStateNbtLE (blockName, statesObj) {
  const fullName = blockName.startsWith('minecraft:') ? blockName : ('minecraft:' + blockName)
  const sortedKeys = Object.keys(statesObj || {}).sort()
  const statesValue = {}
  for (const key of sortedKeys) {
    const raw = statesObj[key]
    if (raw && typeof raw === 'object' && 'type' in raw && 'value' in raw) {
      statesValue[key] = raw
    } else if (typeof raw === 'boolean') {
      statesValue[key] = { type: 'byte', value: raw ? 1 : 0 }
    } else if (typeof raw === 'number') {
      statesValue[key] = { type: 'int', value: raw }
    } else {
      statesValue[key] = { type: 'string', value: String(raw) }
    }
  }

  const compound = {
    type: 'compound',
    name: '',
    value: {
      name: { type: 'string', value: fullName },
      states: { type: 'compound', value: statesValue }
    }
  }
  return nbt.writeUncompressed(compound, 'little')
}

function fnv1_64 (str) {
  let h = 0xcbf29ce484222325n
  const prime = 0x100000001b3n
  const mask = 0xffffffffffffffffn
  for (let i = 0; i < str.length; i++) {
    h = (h * prime) & mask
    h ^= BigInt(str.charCodeAt(i))
  }
  return h
}

function countCustomBlockStates (propEntry) {
  try {
    const stateNbt = propEntry?.state?.value
    const props = stateNbt?.properties?.value?.value
    if (!Array.isArray(props) || props.length === 0) return 1
    let total = 1
    for (const p of props) {
      const vals = p?.enum?.value?.value
      if (Array.isArray(vals) && vals.length > 0) total *= vals.length
    }
    return Math.max(1, total)
  } catch (_) {
    return 1
  }
}

function loadBedrockPalette (versionHint, customBlockProperties = null) {
  const hasCustom = Array.isArray(customBlockProperties) && customBlockProperties.length > 0
  const key = (versionHint || 'latest') + (hasCustom ? `_custom_${customBlockProperties.length}` : '')
  if (!hasCustom && paletteCache.has(key)) return paletteCache.get(key)

  let mcData = null
  if (versionHint) {
    try { mcData = mcDataLoader('bedrock_' + versionHint) } catch (_) {}
  }
  if (!mcData) {
    const latestVer = mcDataLoader.versions.bedrock[0]?.minecraftVersion || '1.26.60'
    mcData = mcDataLoader('bedrock_' + latestVer)
  }

  const indexToName = new Map()
  const hashToName = new Map()
  const airIds = new Set()
  const lavaSourceIds = new Set()
  let airIndex = 0
  let airHash = 0

  const isLavaSourceState = (shortName, st) => {
    // Hanya blok 'lava' diam (liquid_depth === 0), JANGAN pernah 'flowing_lava'!
    if (shortName !== 'lava') return false
    const ld = st?.states?.liquid_depth
    const val = (ld && typeof ld === 'object') ? ld.value : ld
    return Number(val) === 0
  }

  const states = mcData.blockStates || []
  if (hasCustom) {
    // Kelompokkan block vanilla per nama + gabungkan custom block dari start_game.block_properties,
    // lalu urutkan persis seperti Bedrock 1.18.30+ menggunakan FNV-1 64-bit hash nama block!
    const groups = []
    let curGroup = null
    for (let i = 0; i < states.length; i++) {
      const st = states[i]
      const rawName = String(st.name || 'air')
      const fullName = rawName.includes(':') ? rawName : ('minecraft:' + rawName)
      const shortName = rawName.replace(/^minecraft:/, '')
      if (!curGroup || curGroup.fullName !== fullName) {
        curGroup = { fullName, shortName, hash64: fnv1_64(fullName), count: 0, states: [] }
        groups.push(curGroup)
      }
      curGroup.count++
      curGroup.states.push(st)
    }

    const existingNames = new Set(groups.map(g => g.fullName))
    for (const cp of customBlockProperties) {
      const rawName = String(cp?.name || '')
      if (!rawName) continue
      const fullName = rawName.includes(':') ? rawName : ('minecraft:' + rawName)
      if (existingNames.has(fullName)) continue
      existingNames.add(fullName)
      const shortName = rawName.replace(/^minecraft:/, '')
      const count = countCustomBlockStates(cp)
      groups.push({ fullName, shortName, hash64: fnv1_64(fullName), count, states: null })
    }

    groups.sort((a, b) => (a.hash64 < b.hash64 ? -1 : a.hash64 > b.hash64 ? 1 : 0))

    let runtimeIdx = 0
    for (const g of groups) {
      for (let k = 0; k < g.count; k++) {
        indexToName.set(runtimeIdx, g.shortName)
        if (isAirBlock(g.shortName)) {
          airIds.add(runtimeIdx)
          if (g.shortName === 'air') airIndex = runtimeIdx
        }
        if (g.states && g.states[k]) {
          try {
            const st = g.states[k]
            const isLavaSrc = isLavaSourceState(g.shortName, st)
            if (isLavaSrc) lavaSourceIds.add(runtimeIdx)
            if (g.shortName === 'unknown') {
              hashToName.set(-2, g.shortName)
              hashToName.set((-2) >>> 0, g.shortName)
            } else {
              const buf = serializeBlockStateNbtLE(g.shortName, st.states)
              const hSigned = fnv1a32(buf)
              const hUnsigned = hSigned >>> 0
              hashToName.set(hSigned, g.shortName)
              hashToName.set(hUnsigned, g.shortName)
              if (isLavaSrc) {
                lavaSourceIds.add(hSigned)
                lavaSourceIds.add(hUnsigned)
              }
              if (isAirBlock(g.shortName)) {
                airIds.add(hSigned)
                airIds.add(hUnsigned)
                if (g.shortName === 'air') airHash = hSigned
              }
            }
          } catch (_) {}
        }
        runtimeIdx++
      }
    }
  } else {
    for (let i = 0; i < states.length; i++) {
      const st = states[i]
      const name = String(st.name || 'air').replace(/^minecraft:/, '')
      indexToName.set(i, name)
      if (isAirBlock(name)) {
        airIds.add(i)
        if (name === 'air') airIndex = i
      }
      const isLavaSrc = isLavaSourceState(name, st)
      if (isLavaSrc) lavaSourceIds.add(i)

      try {
        if (name === 'unknown') {
          hashToName.set(-2, name)
          hashToName.set((-2) >>> 0, name)
        } else {
          const buf = serializeBlockStateNbtLE(name, st.states)
          const hSigned = fnv1a32(buf)
          const hUnsigned = hSigned >>> 0
          hashToName.set(hSigned, name)
          hashToName.set(hUnsigned, name)
          if (isLavaSrc) {
            lavaSourceIds.add(hSigned)
            lavaSourceIds.add(hUnsigned)
          }
          if (isAirBlock(name)) {
            airIds.add(hSigned)
            airIds.add(hUnsigned)
            if (name === 'air') airHash = hSigned
          }
        }
      } catch (_) {}
    }
  }

  const result = {
    version: mcData.version?.minecraftVersion || key,
    indexToName,
    hashToName,
    airIds,
    lavaSourceIds,
    airIndex,
    airHash
  }
  if (!hasCustom) paletteCache.set(key, result)
  return result
}

// ---------- Binary Reader untuk Bedrock SubChunk Network Format ----------
class BufReader {
  constructor (buf, offset = 0) {
    this.buf = buf
    this.offset = offset
  }

  get remaining () {
    return this.buf.length - this.offset
  }

  readUInt8 () {
    const v = this.buf[this.offset]
    this.offset += 1
    return v
  }

  readInt8 () {
    const v = this.buf.readInt8(this.offset)
    this.offset += 1
    return v
  }

  readUInt32LE () {
    const v = this.buf.readUInt32LE(this.offset)
    this.offset += 4
    return v
  }

  readInt32LE () {
    const v = this.buf.readInt32LE(this.offset)
    this.offset += 4
    return v
  }

  readVarInt () {
    let result = 0
    let shift = 0
    while (this.offset < this.buf.length) {
      const b = this.buf[this.offset++]
      result |= (b & 0x7f) << shift
      if ((b & 0x80) === 0) break
      shift += 7
      if (shift > 35) break
    }
    return result >>> 0
  }

  readZigZag32 () {
    const u = this.readVarInt()
    return (u >>> 1) ^ -(u & 1)
  }
}

const NON_SOLID_BLOCKS = new Set([
  'air', 'cave_air', 'void_air', 'structure_void',
  'water', 'flowing_water', 'lava', 'flowing_lava',
  'tallgrass', 'tall_grass', 'short_grass', 'grass', 'fern', 'large_fern', 'deadbush', 'dead_bush',
  'short_dry_grass', 'tall_dry_grass', 'bush', 'firefly_bush', 'sweet_berry_bush', 'double_plant',
  'leaf_litter', 'pink_petals', 'wildflowers', 'cactus_flower',
  'torch', 'wall_torch', 'redstone_torch', 'redstone_wall_torch', 'soul_torch', 'soul_wall_torch',
  'redstone_wire', 'lever', 'stone_button', 'wooden_button', 'oak_button', 'tripwire_hook', 'string',
  'rail', 'golden_rail', 'powered_rail', 'detector_rail', 'activator_rail',
  'snow_layer', 'vine', 'glow_lichen', 'sculk_vein', 'hanging_roots', 'pale_hanging_moss',
  'sugar_cane', 'reeds', 'kelp', 'seagrass', 'tall_seagrass',
  'dandelion', 'poppy', 'yellow_flower', 'red_flower', 'allium', 'azure_bluet', 'blue_orchid',
  'cornflower', 'lily_of_the_valley', 'orange_tulip', 'oxeye_daisy', 'pink_tulip', 'red_tulip',
  'white_tulip', 'wither_rose', 'torchflower', 'pitcher_plant', 'open_eyeblossom', 'closed_eyeblossom',
  'sunflower', 'lilac', 'rose_bush', 'peony', 'spore_blossom', 'crimson_roots', 'warped_roots', 'nether_sprouts',
  'brown_mushroom', 'red_mushroom', 'crimson_fungus', 'warped_fungus',
  'wheat', 'carrots', 'potatoes', 'beetroots', 'nether_wart', 'trip_wire', 'tripwire',
  'oak_sapling', 'spruce_sapling', 'birch_sapling', 'jungle_sapling', 'acacia_sapling',
  'dark_oak_sapling', 'cherry_sapling', 'pale_oak_sapling', 'mangrove_propagule', 'bamboo_sapling'
])

/**
 * WorldTracker — melacak block dunia secara realtime dari paket Bedrock:
 * start_game, level_chunk, subchunk, update_block, update_subchunk_blocks.
 */
class WorldTracker extends EventEmitter {
  constructor (versionHint) {
    super()
    this.versionHint = versionHint || null
    this.palette = null
    this.useHashes = false
    this.dimension = 0 // 0=Overworld, 1=Nether, 2=End
    this.minSubY = -4 // Overworld: Y = -64..-49 adalah subchunk -4
    this.maxSubY = 19 // Overworld: Y = 304..319 adalah subchunk 19

    // Map "cx,cz" -> Map<subY, { allAir?: boolean, singleId?: number, blocks?: Int32Array }>
    this.chunks = new Map()
    // Override dari update_block / update_subchunk_blocks untuk subchunk yg belum sempat terdecode
    this.blockOverrides = new Map() // "x,y,z" -> runtimeId
    this.waterloggedOverrides = new Map() // "x,y,z" -> boolean
    // Block entities (Chest, ShulkerBox, Barrel, dll) dari block_entity_data & level_chunk payload
    this.blockEntities = new Map() // "x,y,z" -> { x, y, z, id, kind, pairX, pairZ }
    // Subchunk yang sudah di-request via subchunk_request (agar tidak spam)
    this._requestedSubChunks = new Set()
    this.usesSubChunkRequests = false
    this.calibratedAirIds = new Set()
    this._client = null
    this._maxChunks = 2500 // mendukung render distance 96+ chunk tanpa cepat terhapus
    this._botChunkX = 0
    this._botChunkZ = 0
  }

  _ensurePalette () {
    if (!this.palette) {
      this.palette = loadBedrockPalette(this.versionHint)
    }
    return this.palette
  }

  reset () {
    this.chunks.clear()
    this.blockOverrides.clear()
    this.waterloggedOverrides.clear()
    this.blockEntities.clear()
    this._requestedSubChunks.clear()
    this.usesSubChunkRequests = false
  }

  attach (client, versionHint) {
    this._client = client
    if (versionHint) this.versionHint = versionHint
    this.calibratedAirIds.clear()
    this.reset()

    client.on('start_game', (packet) => {
      try {
        this.useHashes = Boolean(packet.block_network_ids_are_hashes)
        this._setDimension(packet.dimension)
        const customProps = Array.isArray(packet.block_properties) && packet.block_properties.length > 0
          ? packet.block_properties
          : null
        this.palette = loadBedrockPalette(this.versionHint, customProps)
      } catch (_) {}
    })

    client.on('change_dimension', (packet) => {
      try {
        this._setDimension(packet.dimension)
        this.reset()
      } catch (_) {}
    })

    client.on('level_chunk', (packet) => {
      try {
        this._handleLevelChunk(packet)
      } catch (_) {}
    })

    client.on('subchunk', (packet) => {
      try {
        this._handleSubChunkPacket(packet)
      } catch (_) {}
    })

    client.on('update_block', (packet) => {
      try {
        if (!packet.position) return
        if (packet.layer === 1) {
          const wName = this.resolveBlockName(packet.block_runtime_id)
          const isW = wName === 'water' || wName === 'flowing_water'
          this.waterloggedOverrides.set(`${Math.floor(packet.position.x)},${Math.floor(packet.position.y)},${Math.floor(packet.position.z)}`, isW)
          return
        }
        if (packet.layer != null && packet.layer !== 0) return
        this._setBlockRuntimeId(packet.position.x, packet.position.y, packet.position.z, packet.block_runtime_id, true)
      } catch (_) {}
    })

    client.on('update_subchunk_blocks', (packet) => {
      try {
        const list = packet.blocks || []
        for (const u of list) {
          if (!u || !u.position) continue
          this._setBlockRuntimeId(u.position.x, u.position.y, u.position.z, u.runtime_id, true)
        }
      } catch (_) {}
    })

    client.on('block_entity_data', (packet) => {
      try {
        this._recordBlockEntityNbt(packet.nbt, packet.position)
      } catch (_) {}
    })
  }

  _setDimension (dim) {
    if (dim === 1 || dim === 'nether') {
      this.dimension = 1
      this.minSubY = 0
      this.maxSubY = 7
    } else if (dim === 2 || dim === 'end') {
      this.dimension = 2
      this.minSubY = 0
      this.maxSubY = 15
    } else {
      this.dimension = 0
      this.minSubY = -4
      this.maxSubY = 19
    }
  }

  _chunkKey (cx, cz) {
    return `${cx},${cz}`
  }

  setBotChunkCenter (cx, cz) {
    this._botChunkX = Number(cx) || 0
    this._botChunkZ = Number(cz) || 0
  }

  _getOrCreateChunk (cx, cz) {
    const key = this._chunkKey(cx, cz)
    let col = this.chunks.get(key)
    if (!col) {
      if (this.chunks.size >= this._maxChunks) {
        // Buang chunk terjauh dari posisi bot (bukan FIFO) agar map render distance tetap lengkap
        let evictKey = null
        let maxD2 = -1
        for (const k of this.chunks.keys()) {
          const comma = k.indexOf(',')
          if (comma > 0) {
            const kx = Number(k.slice(0, comma))
            const kz = Number(k.slice(comma + 1))
            const dx = kx - this._botChunkX
            const dz = kz - this._botChunkZ
            const d2 = dx * dx + dz * dz
            if (d2 > maxD2) {
              maxD2 = d2
              evictKey = k
            }
          }
        }
        if (!evictKey) evictKey = this.chunks.keys().next().value
        if (evictKey) this.chunks.delete(evictKey)
      }
      col = new Map()
      this.chunks.set(key, col)
    }
    return col
  }

  _handleLevelChunk (packet) {
    const cx = Number(packet.x)
    const cz = Number(packet.z)
    const subCount = Number(packet.sub_chunk_count)
    const col = this._getOrCreateChunk(cx, cz)

    const payloadBuf = (packet.payload && packet.payload.length > 0) ? Buffer.from(packet.payload) : null

    // Modern Bedrock: sub_chunk_count === -2 (0xfffffffe / 4294967294) berarti server pakai subchunk_request,
    // namun payload masih memuat biomes + trailing Block Entities (Chest, ShulkerBox, Barrel)!
    if (subCount === -2 || subCount === 4294967294 || subCount === -1 || subCount === 4294967295) {
      this.usesSubChunkRequests = true
      if (payloadBuf) this._extractBlockEntitiesFromPayload(payloadBuf, 0)
      return
    }

    if (subCount > 0 && subCount <= 32 && payloadBuf) {
      const reader = new BufReader(payloadBuf)
      let decodedCount = 0
      for (let i = 0; i < subCount; i++) {
        if (reader.remaining < 2) break
        const decoded = this._decodeSubChunk(reader, this.minSubY + i)
        if (!decoded) break
        col.set(decoded.subY, decoded.section)
        decodedCount++
      }
      // Server mengirim chunk penuh (bukan mode subchunk_request): subchunk di atas subCount adalah udara
      if (!this.usesSubChunkRequests && decodedCount > 0) {
        for (let sy = this.minSubY + decodedCount; sy <= this.maxSubY; sy++) {
          if (!col.has(sy)) col.set(sy, { allAir: true })
        }
      }
      this._extractBlockEntitiesFromPayload(payloadBuf, reader.offset)
    }
  }

  _extractBlockEntitiesFromPayload (buf, startOffset = 0) {
    if (!buf || buf.length < 8) return
    // Cari compound NBT littleVarint milik Block Entity (dimulai 0x0a 0x00) di bagian ekor payload chunk
    // Hanya cocokkan tag yang punya string "id" + koordinat int x/y/z yang valid
    const idNeedle = Buffer.from([0x08, 0x02, 0x69, 0x64]) // TAG_String, len 2, "id"
    let searchFrom = Math.max(0, startOffset)
    let found = 0

    while (searchFrom < buf.length - 10 && found < 200) {
      const idIdx = buf.indexOf(idNeedle, searchFrom)
      if (idIdx === -1) break
      // Mundur cari header compound 0x0a 0x00 tepat sebelumnya (jarak dekat, maks 64 byte)
      let compStart = -1
      for (let p = idIdx - 2; p >= Math.max(startOffset, idIdx - 64); p--) {
        if (buf[p] === 0x0a && buf[p + 1] === 0x00) {
          compStart = p
          break
        }
      }
      if (compStart !== -1) {
        try {
          const parsed = nbt.protos.littleVarint.read(buf, compStart, 'nbt')
          if (parsed && parsed.value && parsed.size > 4) {
            this._recordBlockEntityNbt(parsed.value, null)
            searchFrom = compStart + parsed.size
            found++
            continue
          }
        } catch (_) {}
      }
      searchFrom = idIdx + 4
    }
  }

  _recordBlockEntityNbt (nbtTag, fallbackPos = null) {
    if (!nbtTag) return
    const val = nbtTag.value || nbtTag
    if (!val || typeof val !== 'object') return

    const rawId = val.id?.value ?? val.id
    if (!rawId || typeof rawId !== 'string') return

    const idLower = rawId.toLowerCase().replace(/^minecraft:/, '')
    let kind = null
    if (idLower === 'shulkerbox' || idLower.includes('shulker')) kind = 'shulker_box'
    else if (idLower === 'chest' || idLower === 'trappedchest' || idLower === 'trapped_chest') kind = 'chest'
    else if (idLower === 'barrel') kind = 'barrel'
    if (!kind) return

    const x = Number(val.x?.value ?? fallbackPos?.x)
    const y = Number(val.y?.value ?? fallbackPos?.y)
    const z = Number(val.z?.value ?? fallbackPos?.z)
    if (Number.isNaN(x) || Number.isNaN(y) || Number.isNaN(z)) return

    const pairX = val.pairx?.value != null ? Number(val.pairx.value) : null
    const pairZ = val.pairz?.value != null ? Number(val.pairz.value) : null
    if (kind === 'chest' && pairX != null && pairZ != null) {
      kind = 'large_chest'
    }

    const bx = Math.floor(x)
    const by = Math.floor(y)
    const bz = Math.floor(z)
    this.blockEntities.set(`${bx},${by},${bz}`, {
      x: bx,
      y: by,
      z: bz,
      id: rawId,
      kind,
      pairX,
      pairZ
    })
  }

  _handleSubChunkPacket (packet) {
    const origin = packet.origin || { x: 0, y: 0, z: 0 }
    const entries = packet.entries || []
    for (const entry of entries) {
      const off = entry.offset || entry
      const cx = Number(origin.x) + Number(off.dx ?? off.x ?? 0)
      const subY = Number(origin.y) + Number(off.dy ?? off.y ?? 0)
      const cz = Number(origin.z) + Number(off.dz ?? off.z ?? 0)
      const col = this._getOrCreateChunk(cx, cz)

      if (entry.result === 'success_all_air' || entry.result === 6) {
        col.set(subY, { allAir: true })
        continue
      }
      if ((entry.result === 'success' || entry.result === 1) && entry.payload && entry.payload.length > 0) {
        const reader = new BufReader(Buffer.from(entry.payload))
        const decoded = this._decodeSubChunk(reader, subY)
        if (decoded) {
          col.set(subY, decoded.section)
        }
      }
    }
  }

  /**
   * Decode 1 subchunk Bedrock v8 atau v9 (PalettedStorage) dari BufReader
   */
  _decodeSubChunk (reader, fallbackSubY) {
    if (reader.remaining < 2) return null
    const version = reader.readUInt8()
    let storageCount = 1
    let subY = fallbackSubY

    if (version === 8) {
      storageCount = reader.readUInt8()
    } else if (version === 9) {
      storageCount = reader.readUInt8()
      subY = reader.readInt8()
    } else if (version === 1) {
      storageCount = 1
    } else {
      return null
    }

    let layer0Section = { allAir: true }
    let waterMask = null

    for (let layer = 0; layer < storageCount; layer++) {
      if (reader.remaining < 1) break
      const header = reader.readUInt8()
      const isRuntime = (header & 1) === 1
      const bitsPerBlock = header >> 1

      // bitsPerBlock === 127 (0x7f) berarti copy dari storage sebelumnya / kosong
      if (bitsPerBlock === 127) {
        continue
      }

      if (bitsPerBlock === 0) {
        // Single-valued palette: semua 4096 block bernilai sama (tanpa array words!)
        let singleId = 0
        if (isRuntime) {
          singleId = reader.readZigZag32()
        } else {
          const parsed = this._skipOrParseNbtPaletteEntry(reader)
          singleId = parsed.runtimeId
        }
        if (layer === 0) {
          const isAir = this.isRuntimeIdAir(singleId)
          layer0Section = isAir ? { allAir: true } : { singleId }
        } else if (layer === 1) {
          const wName = this.resolveBlockName(singleId)
          if (wName === 'water' || wName === 'flowing_water') {
            waterMask = new Uint8Array(512).fill(0xff)
          }
        }
        continue
      }

      const blocksPerWord = Math.floor(32 / bitsPerBlock)
      if (blocksPerWord <= 0) return null
      const wordCount = Math.ceil(4096 / blocksPerWord)
      if (reader.remaining < wordCount * 4) return null

      const wordsStart = reader.offset
      reader.offset += wordCount * 4

      // Baca palette
      let paletteLen = 0
      const localPalette = []
      if (isRuntime) {
        paletteLen = reader.readZigZag32()
        if (paletteLen < 0 || paletteLen > 4096) return null
        for (let p = 0; p < paletteLen; p++) {
          localPalette.push(reader.readZigZag32())
        }
      } else {
        paletteLen = reader.readInt32LE()
        if (paletteLen < 0 || paletteLen > 4096) return null
        for (let p = 0; p < paletteLen; p++) {
          const parsed = this._skipOrParseNbtPaletteEntry(reader)
          localPalette.push(parsed.runtimeId)
        }
      }

      if (layer === 0) {
        const blocks = new Int32Array(4096)
        const mask = (1 << bitsPerBlock) - 1
        let blockIdx = 0
        for (let w = 0; w < wordCount && blockIdx < 4096; w++) {
          const word = reader.buf.readUInt32LE(wordsStart + w * 4)
          for (let b = 0; b < blocksPerWord && blockIdx < 4096; b++) {
            const pIdx = (word >>> (b * bitsPerBlock)) & mask
            blocks[blockIdx++] = localPalette[pIdx] ?? 0
          }
        }
        layer0Section = { blocks }
      } else if (layer === 1) {
        const isPaletteWater = localPalette.map(rid => {
          const n = this.resolveBlockName(rid)
          return n === 'water' || n === 'flowing_water'
        })
        if (isPaletteWater.some(Boolean)) {
          const wMask = new Uint8Array(512)
          const mask = (1 << bitsPerBlock) - 1
          let blockIdx = 0
          for (let w = 0; w < wordCount && blockIdx < 4096; w++) {
            const word = reader.buf.readUInt32LE(wordsStart + w * 4)
            for (let b = 0; b < blocksPerWord && blockIdx < 4096; b++) {
              const pIdx = (word >>> (b * bitsPerBlock)) & mask
              if (isPaletteWater[pIdx]) {
                wMask[blockIdx >> 3] |= (1 << (blockIdx & 7))
              }
              blockIdx++
            }
          }
          waterMask = wMask
        }
      }
    }

    if (waterMask) layer0Section.waterMask = waterMask
    return { subY, section: layer0Section }
  }

  _skipOrParseNbtPaletteEntry (reader) {
    // Fallback untuk persistent NBT palette (jarang di network, tapi aman ditangani)
    try {
      const slice = reader.buf.subarray(reader.offset)
      const res = nbt.parseUncompressed(slice, 'little')
      if (res && res.metadata && typeof res.metadata.size === 'number') {
        reader.offset += res.metadata.size
      }
      const name = String(res?.parsed?.value?.name?.value || 'air').replace(/^minecraft:/, '')
      return { name, runtimeId: 0 }
    } catch (_) {
      reader.offset = reader.buf.length
      return { name: 'air', runtimeId: 0 }
    }
  }

  /**
   * Minta server mengirimkan subchunk untuk area koordinat dunia tertentu
   * (penting di Bedrock 1.18 - 1.26+ dimana server pakai subchunk_request).
   */
  requestAreaSubChunks (minX, minY, minZ, maxX, maxY, maxZ, force = false) {
    if (!this._client || !this.usesSubChunkRequests) return 0
    const minCx = Math.floor(minX / 16)
    const maxCx = Math.floor(maxX / 16)
    const minCz = Math.floor(minZ / 16)
    const maxCz = Math.floor(maxZ / 16)
    const minSy = Math.max(this.minSubY, Math.floor(minY / 16))
    const maxSy = Math.min(this.maxSubY, Math.floor(maxY / 16))

    const originCx = Math.floor((minCx + maxCx) / 2)
    const originSy = Math.floor((minSy + maxSy) / 2)
    const originCz = Math.floor((minCz + maxCz) / 2)

    const requests = []
    for (let cx = minCx; cx <= maxCx; cx++) {
      for (let cz = minCz; cz <= maxCz; cz++) {
        // Hanya minta subchunk untuk kolom chunk yang memang sudah dikirim/terdaftar oleh server!
        // Mencegah kirim subchunk_request ke koordinat jauh (misal schematic akun lama atau (0,0) saat baru pindah world).
        const col = this.chunks.get(this._chunkKey(cx, cz))
        if (!col) continue
        for (let sy = minSy; sy <= maxSy; sy++) {
          const reqKey = `${cx},${sy},${cz}`
          if (!force && col.has(sy)) continue
          if (!force && this._requestedSubChunks.has(reqKey)) continue

          const dx = cx - originCx
          const dy = sy - originSy
          const dz = cz - originCz
          if (dx < -127 || dx > 127 || dy < -127 || dy > 127 || dz < -127 || dz > 127) continue

          this._requestedSubChunks.add(reqKey)
          // Bedrock 1.26.45+ memakai vec3i8 ({ x, y, z }), versi lama memakai { dx, dy, dz }
          requests.push({ x: dx, y: dy, z: dz, dx, dy, dz })
        }
      }
    }

    if (requests.length === 0) return 0

    // Kirim dalam batch kecil (maks 64 subchunk per paket)
    const BATCH = 64
    for (let i = 0; i < requests.length; i += BATCH) {
      const slice = requests.slice(i, i + BATCH)
      try {
        this._client.queue('subchunk_request', {
          dimension: this.dimension,
          origin: { x: originCx, y: originSy, z: originCz },
          requests: slice
        })
      } catch (_) {}
    }

    // Izinkan re-request lagi setelah 8 detik jika belum datang
    setTimeout(() => {
      for (const r of requests) {
        this._requestedSubChunks.delete(`${originCx + (r.x ?? r.dx)},${originSy + (r.y ?? r.dy)},${originCz + (r.z ?? r.dz)}`)
      }
    }, 8000)

    return requests.length
  }

  _setBlockRuntimeId (x, y, z, runtimeId, emitEvent = false) {
    const bx = Math.floor(x)
    const by = Math.floor(y)
    const bz = Math.floor(z)
    const cx = Math.floor(bx / 16)
    const sy = Math.floor(by / 16)
    const cz = Math.floor(bz / 16)

    const col = this.chunks.get(this._chunkKey(cx, cz))
    const section = col && col.get(sy)
    if (section) {
      const lx = ((bx % 16) + 16) % 16
      const ly = ((by % 16) + 16) % 16
      const lz = ((bz % 16) + 16) % 16
      const idx = (lx << 8) | (lz << 4) | ly

      if (section.allAir || section.singleId !== undefined) {
        const fillId = section.allAir ? this.getAirRuntimeId() : section.singleId
        const blocks = new Int32Array(4096)
        blocks.fill(fillId)
        blocks[idx] = runtimeId
        col.set(sy, { blocks })
      } else if (section.blocks) {
        section.blocks[idx] = runtimeId
      }
    }

    const key = (!section || (emitEvent && (this.blockEntities.size > 0 || this.waterloggedOverrides.size > 0)))
      ? `${bx},${by},${bz}`
      : null

    if (!section) {
      this.blockOverrides.set(key, runtimeId)
      if (this.blockOverrides.size > 20000) {
        const firstKey = this.blockOverrides.keys().next().value
        if (firstKey) this.blockOverrides.delete(firstKey)
      }
    } else if (this.blockOverrides.size > 0) {
      this.blockOverrides.delete(`${bx},${by},${bz}`)
    }

    if (emitEvent) {
      const hasListeners = this.listenerCount('block_change') > 0
      const hasAux = this.blockEntities.size > 0 || this.waterloggedOverrides.size > 0
      if (!hasListeners && !hasAux) return
      const name = this.resolveBlockName(runtimeId)
      const airNow = isAirBlock(name)
      if (airNow && key) {
        this.blockEntities.delete(key)
        this.waterloggedOverrides.delete(key)
      }
      if (hasListeners) {
        this.emit('block_change', {
          x: bx,
          y: by,
          z: bz,
          runtimeId,
          name,
          isAir: airNow
        })
      }
    }
  }

  /**
   * Kalibrasi runtime ID udara (air) dari posisi tubuh/kepala bot di server nyata.
   * Berguna untuk server Geyser/custom-block yang urutan runtime ID-nya bergeser dari minecraft-data.
   */
  calibrateAirAtPosition (x, y, z) {
    const bx = Math.floor(x)
    const by = Math.floor(y)
    const bz = Math.floor(z)
    const rFeet = this._getRawRuntimeId(bx, by, bz)
    const rHead = this._getRawRuntimeId(bx, by + 1, bz)
    if (rFeet != null && rHead != null && rFeet === rHead) {
      this.calibratedAirIds.add(rFeet)
      return rFeet
    }
    return null
  }

  _getRawRuntimeId (bx, by, bz) {
    const overrideKey = `${bx},${by},${bz}`
    if (this.blockOverrides.has(overrideKey)) return this.blockOverrides.get(overrideKey)
    const cx = Math.floor(bx / 16)
    const sy = Math.floor(by / 16)
    const cz = Math.floor(bz / 16)
    const col = this.chunks.get(this._chunkKey(cx, cz))
    const section = col && col.get(sy)
    if (!section) return null
    if (section.allAir) return this.getAirRuntimeId()
    if (section.singleId !== undefined) return section.singleId
    if (section.blocks) {
      const lx = ((bx % 16) + 16) % 16
      const ly = ((by % 16) + 16) % 16
      const lz = ((bz % 16) + 16) % 16
      return section.blocks[(lx << 8) | (lz << 4) | ly] ?? null
    }
    return null
  }

  getAirRuntimeId () {
    if (this.calibratedAirIds.size > 0) {
      return this.calibratedAirIds.values().next().value
    }
    const pal = this._ensurePalette()
    return this.useHashes ? pal.airHash : pal.airIndex
  }

  isRuntimeIdAir (runtimeId) {
    if (this.calibratedAirIds.has(runtimeId)) return true
    const pal = this._ensurePalette()
    if (pal.airIds.has(runtimeId) || pal.airIds.has(runtimeId >>> 0)) return true
    const name = this.resolveBlockName(runtimeId)
    return isAirBlock(name)
  }

  resolveBlockName (runtimeId) {
    if (runtimeId == null) return 'air'
    if (this.calibratedAirIds.has(runtimeId)) return 'air'
    const pal = this._ensurePalette()
    if (this.useHashes) {
      const byHash = pal.hashToName.get(runtimeId) || pal.hashToName.get(runtimeId >>> 0)
      if (byHash) return byHash
      const byIdx = pal.indexToName.get(runtimeId)
      if (byIdx) return byIdx
    } else {
      const byIdx = pal.indexToName.get(runtimeId)
      if (byIdx) return byIdx
      const byHash = pal.hashToName.get(runtimeId) || pal.hashToName.get(runtimeId >>> 0)
      if (byHash) return byHash
    }
    return `block_${runtimeId >>> 0}`
  }

  isSubChunkLoaded (x, y, z) {
    const cx = Math.floor(Math.floor(x) / 16)
    const sy = Math.floor(Math.floor(y) / 16)
    const cz = Math.floor(Math.floor(z) / 16)
    const col = this.chunks.get(this._chunkKey(cx, cz))
    return Boolean(col && col.has(sy))
  }

  /**
   * Ambil info block di koordinat dunia (x, y, z)
   */
  getBlock (x, y, z) {
    const bx = Math.floor(x)
    const by = Math.floor(y)
    const bz = Math.floor(z)

    const overrideKey = `${bx},${by},${bz}`
    let isWaterlogged = this.waterloggedOverrides.get(overrideKey)
    const cx = Math.floor(bx / 16)
    const sy = Math.floor(by / 16)
    const cz = Math.floor(bz / 16)
    const col = this.chunks.get(this._chunkKey(cx, cz))
    const section = col && col.get(sy)
    if (isWaterlogged === undefined && section && section.waterMask) {
      const lx = ((bx % 16) + 16) % 16
      const ly = ((by % 16) + 16) % 16
      const lz = ((bz % 16) + 16) % 16
      const idx = (lx << 8) | (lz << 4) | ly
      isWaterlogged = Boolean((section.waterMask[idx >> 3] >> (idx & 7)) & 1)
    }

    if (this.blockOverrides.has(overrideKey)) {
      const rid = this.blockOverrides.get(overrideKey)
      const name = this.resolveBlockName(rid)
      const air = isAirBlock(name)
      return {
        x: bx,
        y: by,
        z: bz,
        loaded: true,
        runtimeId: rid,
        name,
        isAir: air,
        isSolid: !air && !NON_SOLID_BLOCKS.has(name),
        isWaterlogged: Boolean(!air && (isWaterlogged || name === 'water' || name === 'flowing_water'))
      }
    }

    if (!section) {
      return {
        x: bx,
        y: by,
        z: bz,
        loaded: false,
        runtimeId: null,
        name: 'unknown',
        isAir: false,
        isSolid: false,
        isWaterlogged: false
      }
    }

    let rid = 0
    if (section.allAir) {
      return {
        x: bx,
        y: by,
        z: bz,
        loaded: true,
        runtimeId: 0,
        name: 'air',
        isAir: true,
        isSolid: false,
        isWaterlogged: false
      }
    } else if (section.singleId !== undefined) {
      rid = section.singleId
    } else if (section.blocks) {
      const lx = ((bx % 16) + 16) % 16
      const ly = ((by % 16) + 16) % 16
      const lz = ((bz % 16) + 16) % 16
      const idx = (lx << 8) | (lz << 4) | ly
      rid = section.blocks[idx] ?? 0
    }

    const name = this.resolveBlockName(rid)
    const air = isAirBlock(name)
    return {
      x: bx,
      y: by,
      z: bz,
      loaded: true,
      runtimeId: rid,
      name,
      isAir: air,
      isSolid: !air && !NON_SOLID_BLOCKS.has(name),
      isWaterlogged: Boolean(!air && (isWaterlogged || name === 'water' || name === 'flowing_water'))
    }
  }

  /**
   * True jika koordinat (x,y,z) adalah blok sumber lava diam (name === 'lava' & liquid_depth === 0) yang bisa disedot bucket.
   * Menolak tegas flowing_lava maupun lava dengan liquid_depth > 0.
   */
  isLavaSource (x, y, z) {
    const blk = this.getBlock(x, y, z)
    if (!blk || !blk.loaded) return false
    if (blk.name !== 'lava') return false
    if (this.palette?.lavaSourceIds && this.palette.lavaSourceIds.size > 0 && blk.runtimeId != null) {
      return this.palette.lavaSourceIds.has(blk.runtimeId) || this.palette.lavaSourceIds.has(blk.runtimeId >>> 0)
    }
    return true
  }

  /**
   * Scan semua Chest, Large Chest, Shulker Box, dan Barrel yang ter-render di sekitar posisi bot.
   * Menggabungkan data Block Entity NBT (paling akurat di DonutSMP/Geyser!) + scan block chunk.
   */
  findNearbyContainers (centerPos, radius = 24, yRadius = 12) {
    if (!centerPos) return []
    const cx = Math.floor(centerPos.x)
    const cy = Math.floor(centerPos.y - 1.5)
    const cz = Math.floor(centerPos.z)

    const foundMap = new Map() // "x,y,z" -> { x, y, z, kind, blockName, pairX, pairZ, source }

    // 1. Dari Block Entity NBT (level_chunk + block_entity_data) — kebal terhadap pergeseran runtime ID!
    for (const be of this.blockEntities.values()) {
      if (Math.abs(be.x - cx) > radius || Math.abs(be.z - cz) > radius || Math.abs(be.y - cy) > yRadius) continue
      // Pastikan block tidak berubah jadi udara
      const wb = this.getBlock(be.x, be.y, be.z)
      if (wb.loaded && wb.isAir) continue
      foundMap.set(`${be.x},${be.y},${be.z}`, {
        x: be.x,
        y: be.y,
        z: be.z,
        kind: be.kind,
        blockName: be.id,
        pairX: be.pairX,
        pairZ: be.pairZ,
        source: 'block_entity'
      })
    }

    // 2. Dari scan langsung block chunk yang sudah termuat (radius maks 24)
    const scanR = Math.min(radius, 24)
    for (let y = cy - yRadius; y <= cy + yRadius; y++) {
      for (let z = cz - scanR; z <= cz + scanR; z++) {
        for (let x = cx - scanR; x <= cx + scanR; x++) {
          const key = `${x},${y},${z}`
          if (foundMap.has(key)) continue
          const wb = this.getBlock(x, y, z)
          if (!wb.loaded || wb.isAir) continue
          const name = String(wb.name || '').toLowerCase()
          if (name.includes('ender_chest')) continue
          let kind = null
          if (name.includes('shulker_box')) kind = 'shulker_box'
          else if (name === 'chest' || name === 'trapped_chest') kind = 'chest'
          else if (name === 'barrel') kind = 'barrel'
          if (!kind) continue
          foundMap.set(key, {
            x,
            y,
            z,
            kind,
            blockName: name,
            pairX: null,
            pairZ: null,
            source: 'block_scan'
          })
        }
      }
    }

    // 3. Gabungkan pasangan Double/Large Chest agar tidak muncul dobel
    const visited = new Set()
    const results = []
    for (const item of foundMap.values()) {
      const key = `${item.x},${item.y},${item.z}`
      if (visited.has(key)) continue
      visited.add(key)

      let kind = item.kind
      if (item.pairX != null && item.pairZ != null) {
        visited.add(`${item.pairX},${item.y},${item.pairZ}`)
        kind = 'large_chest'
      } else if (kind === 'chest' || kind === 'large_chest') {
        // Cek tetangga kiri/kanan/depan/belakang di Y yang sama
        const adj = [[1, 0], [-1, 0], [0, 1], [0, -1]]
        for (const [dx, dz] of adj) {
          const nKey = `${item.x + dx},${item.y},${item.z + dz}`
          const neighbor = foundMap.get(nKey)
          if (neighbor && !visited.has(nKey) && (neighbor.kind === 'chest' || neighbor.kind === 'large_chest')) {
            visited.add(nKey)
            kind = 'large_chest'
            break
          }
        }
      }

      const dist = Math.hypot(item.x + 0.5 - centerPos.x, item.y + 0.5 - (centerPos.y - 1.0), item.z + 0.5 - centerPos.z)
      const label = kind === 'shulker_box'
        ? 'Shulker Box'
        : (kind === 'large_chest' ? 'Large Chest' : (kind === 'barrel' ? 'Barrel' : 'Chest'))

      results.push({
        x: item.x,
        y: item.y,
        z: item.z,
        kind,
        label,
        distance: Number(dist.toFixed(1)),
        source: item.source
      })
    }

    results.sort((a, b) => a.distance - b.distance)
    return results
  }
}

module.exports = {
  WorldTracker,
  loadBedrockPalette,
  fnv1a32,
  serializeBlockStateNbtLE
}
