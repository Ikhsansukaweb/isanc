'use strict'

const fs = require('fs')
const path = require('path')
const zlib = require('zlib')
const nbt = require('prismarine-nbt')

const SCHEMATICS_DIR = path.join(__dirname, '..', 'data', 'schematics')

function ensureSchematicsDir () {
  if (!fs.existsSync(SCHEMATICS_DIR)) {
    fs.mkdirSync(SCHEMATICS_DIR, { recursive: true })
  }
  return SCHEMATICS_DIR
}

const SUPPORTED_EXTENSIONS = ['.litematic', '.schem', '.schematic', '.mcstructure']

// Normalisasi nama block Java -> Bedrock agar cocok dengan item_registry & blockStates Bedrock
const JAVA_TO_BEDROCK_BLOCK = {
  short_grass: 'tallgrass',
  grass: 'tallgrass',
  spawner: 'mob_spawner',
  bricks: 'brick_block',
  nether_bricks: 'nether_brick',
  red_nether_bricks: 'red_nether_brick',
  powered_rail: 'golden_rail',
  sugar_cane: 'reeds',
  terracotta: 'hardened_clay',
  snow_block: 'snow',
  snow: 'snow_layer',
  oak_sign: 'standing_sign',
  oak_wall_sign: 'wall_sign',
  note_block: 'noteblock',
  cobweb: 'web',
  lily_pad: 'waterlily',
  end_stone_bricks: 'end_bricks',
  infested_stone: 'monster_egg',
  slime_block: 'slime',
  magma_block: 'magma',
  quartz_bricks: 'quartz_bricks',
  smooth_quartz: 'quartz_block',
  jack_o_lantern: 'lit_pumpkin',
  carved_pumpkin: 'carved_pumpkin',
  melon: 'melon_block',
  hay_block: 'hay_block',
  red_sandstone: 'red_sandstone',
  mycelium: 'mycelium',
  repeater: 'unpowered_repeater',
  comparator: 'unpowered_comparator',
  redstone_wire: 'redstone_wire',
  tripwire: 'trip_wire',
  oak_trapdoor: 'trapdoor',
  oak_fence_gate: 'fence_gate',
  oak_button: 'wooden_button',
  oak_pressure_plate: 'wooden_pressure_plate',
  oak_door: 'wooden_door',
  chipped_anvil: 'anvil',
  damaged_anvil: 'anvil'
}

// Block yang TIDAK perlu item terpisah (bagian kedua dari block 2-tinggi/2-lebar, atau teknis)
const NON_PLACEABLE_BLOCKS = new Set([
  'air',
  'cave_air',
  'void_air',
  'structure_void',
  'piston_head',
  'piston_arm_collision',
  'sticky_piston_arm_collision',
  'moving_piston',
  'moving_block',
  'bubble_column',
  'fire',
  'soul_fire',
  'portal',
  'nether_portal',
  'end_portal',
  'light',
  'barrier'
])

// Mapping nama block -> nama item inventory (yang perlu didrop player ke bot)
const BLOCK_TO_ITEM = {
  wall_torch: 'torch',
  redstone_wall_torch: 'redstone_torch',
  unlit_redstone_torch: 'redstone_torch',
  soul_wall_torch: 'soul_torch',
  redstone_wire: 'redstone',
  unpowered_repeater: 'repeater',
  powered_repeater: 'repeater',
  unpowered_comparator: 'comparator',
  powered_comparator: 'comparator',
  lit_redstone_lamp: 'redstone_lamp',
  lit_furnace: 'furnace',
  lit_blast_furnace: 'blast_furnace',
  lit_smoker: 'smoker',
  lit_redstone_ore: 'redstone_ore',
  lit_deepslate_redstone_ore: 'deepslate_redstone_ore',
  standing_sign: 'oak_sign',
  wall_sign: 'oak_sign',
  oak_wall_sign: 'oak_sign',
  spruce_wall_sign: 'spruce_sign',
  birch_wall_sign: 'birch_sign',
  jungle_wall_sign: 'jungle_sign',
  acacia_wall_sign: 'acacia_sign',
  dark_oak_wall_sign: 'dark_oak_sign',
  mangrove_wall_sign: 'mangrove_sign',
  cherry_wall_sign: 'cherry_sign',
  bamboo_wall_sign: 'bamboo_sign',
  crimson_wall_sign: 'crimson_sign',
  warped_wall_sign: 'warped_sign',
  oak_wall_hanging_sign: 'oak_hanging_sign',
  spruce_wall_hanging_sign: 'spruce_hanging_sign',
  birch_wall_hanging_sign: 'birch_hanging_sign',
  jungle_wall_hanging_sign: 'jungle_hanging_sign',
  acacia_wall_hanging_sign: 'acacia_hanging_sign',
  dark_oak_wall_hanging_sign: 'dark_oak_hanging_sign',
  mangrove_wall_hanging_sign: 'mangrove_hanging_sign',
  cherry_wall_hanging_sign: 'cherry_hanging_sign',
  bamboo_wall_hanging_sign: 'bamboo_hanging_sign',
  crimson_wall_hanging_sign: 'crimson_hanging_sign',
  warped_wall_hanging_sign: 'warped_hanging_sign',
  water: 'water_bucket',
  flowing_water: 'water_bucket',
  lava: 'lava_bucket',
  flowing_lava: 'lava_bucket',
  trip_wire: 'string',
  tripwire: 'string',
  wheat: 'wheat_seeds',
  carrots: 'carrot',
  potatoes: 'potato',
  beetroots: 'beetroot_seeds',
  melon_stem: 'melon_seeds',
  pumpkin_stem: 'pumpkin_seeds',
  attached_melon_stem: 'melon_seeds',
  attached_pumpkin_stem: 'pumpkin_seeds',
  cocoa: 'cocoa_beans',
  sweet_berry_bush: 'sweet_berries',
  bamboo_sapling: 'bamboo',
  reeds: 'sugar_cane',
  wooden_door: 'oak_door',
  iron_door: 'iron_door',
  flower_pot: 'flower_pot',
  cauldron: 'cauldron',
  water_cauldron: 'cauldron',
  lava_cauldron: 'cauldron',
  powder_snow_cauldron: 'cauldron',
  cake: 'cake',
  brewing_stand: 'brewing_stand',
  item_frame: 'item_frame',
  glow_item_frame: 'glow_item_frame',
  skeleton_wall_skull: 'skeleton_skull',
  wither_skeleton_wall_skull: 'wither_skeleton_skull',
  zombie_wall_head: 'zombie_head',
  player_wall_head: 'player_head',
  creeper_wall_head: 'creeper_head',
  dragon_wall_head: 'dragon_head',
  piglin_wall_head: 'piglin_head',
  white_wall_banner: 'white_banner',
  standing_banner: 'banner',
  wall_banner: 'banner',
  farmland: 'dirt',
  dirt_path: 'dirt',
  grass_path: 'dirt',
  kelp_plant: 'kelp',
  tall_seagrass: 'seagrass',
  twisting_vines_plant: 'twisting_vines',
  weeping_vines_plant: 'weeping_vines',
  cave_vines_plant: 'glow_berries',
  cave_vines: 'glow_berries',
  big_dripleaf_stem: 'big_dripleaf',
  powder_snow: 'powder_snow_bucket'
}

// Stack size khusus untuk item yang bukan 64
const STACK_SIZE_1 = new Set([
  'water_bucket',
  'lava_bucket',
  'powder_snow_bucket',
  'bucket',
  'milk_bucket',
  'minecart',
  'chest_minecart',
  'hopper_minecart',
  'tnt_minecart',
  'furnace_minecart',
  'boat',
  'oak_boat',
  'spruce_boat',
  'birch_boat',
  'jungle_boat',
  'acacia_boat',
  'dark_oak_boat',
  'mangrove_boat',
  'cherry_boat',
  'bamboo_raft',
  'bed',
  'white_bed',
  'red_bed',
  'blue_bed',
  'green_bed',
  'yellow_bed',
  'black_bed',
  'gray_bed',
  'light_gray_bed',
  'orange_bed',
  'magenta_bed',
  'light_blue_bed',
  'lime_bed',
  'pink_bed',
  'cyan_bed',
  'purple_bed',
  'brown_bed',
  'cake',
  'shulker_box',
  'white_shulker_box',
  'orange_shulker_box',
  'magenta_shulker_box',
  'light_blue_shulker_box',
  'yellow_shulker_box',
  'lime_shulker_box',
  'pink_shulker_box',
  'gray_shulker_box',
  'light_gray_shulker_box',
  'cyan_shulker_box',
  'purple_shulker_box',
  'blue_shulker_box',
  'brown_shulker_box',
  'green_shulker_box',
  'red_shulker_box',
  'black_shulker_box'
])

const STACK_SIZE_16 = new Set([
  'ender_pearl',
  'snowball',
  'egg',
  'armor_stand',
  'banner',
  'white_banner',
  'oak_sign',
  'spruce_sign',
  'birch_sign',
  'jungle_sign',
  'acacia_sign',
  'dark_oak_sign',
  'mangrove_sign',
  'cherry_sign',
  'bamboo_sign',
  'crimson_sign',
  'warped_sign',
  'oak_hanging_sign',
  'spruce_hanging_sign',
  'birch_hanging_sign',
  'jungle_hanging_sign',
  'acacia_hanging_sign',
  'dark_oak_hanging_sign',
  'mangrove_hanging_sign',
  'cherry_hanging_sign',
  'bamboo_hanging_sign',
  'crimson_hanging_sign',
  'warped_hanging_sign'
])

// Legacy MCEdit numeric block ID -> nama block modern
const LEGACY_BLOCK_IDS = {
  0: 'air',
  1: 'stone',
  2: 'grass_block',
  3: 'dirt',
  4: 'cobblestone',
  5: 'oak_planks',
  6: 'oak_sapling',
  7: 'bedrock',
  8: 'water',
  9: 'water',
  10: 'lava',
  11: 'lava',
  12: 'sand',
  13: 'gravel',
  14: 'gold_ore',
  15: 'iron_ore',
  16: 'coal_ore',
  17: 'oak_log',
  18: 'oak_leaves',
  19: 'sponge',
  20: 'glass',
  21: 'lapis_ore',
  22: 'lapis_block',
  23: 'dispenser',
  24: 'sandstone',
  25: 'noteblock',
  26: 'bed',
  27: 'golden_rail',
  28: 'detector_rail',
  29: 'sticky_piston',
  30: 'web',
  33: 'piston',
  35: 'white_wool',
  41: 'gold_block',
  42: 'iron_block',
  43: 'double_stone_slab',
  44: 'stone_slab',
  45: 'brick_block',
  46: 'tnt',
  47: 'bookshelf',
  48: 'mossy_cobblestone',
  49: 'obsidian',
  50: 'torch',
  53: 'oak_stairs',
  54: 'chest',
  55: 'redstone_wire',
  56: 'diamond_ore',
  57: 'diamond_block',
  58: 'crafting_table',
  60: 'farmland',
  61: 'furnace',
  62: 'furnace',
  64: 'oak_door',
  65: 'ladder',
  66: 'rail',
  67: 'stone_stairs',
  69: 'lever',
  70: 'stone_pressure_plate',
  71: 'iron_door',
  72: 'wooden_pressure_plate',
  76: 'redstone_torch',
  77: 'stone_button',
  79: 'ice',
  80: 'snow',
  81: 'cactus',
  82: 'clay',
  83: 'sugar_cane',
  84: 'jukebox',
  85: 'oak_fence',
  86: 'pumpkin',
  87: 'netherrack',
  88: 'soul_sand',
  89: 'glowstone',
  95: 'white_stained_glass',
  96: 'trapdoor',
  98: 'stone_bricks',
  101: 'iron_bars',
  102: 'glass_pane',
  103: 'melon_block',
  107: 'fence_gate',
  108: 'brick_stairs',
  109: 'stone_brick_stairs',
  112: 'nether_brick',
  113: 'nether_brick_fence',
  114: 'nether_brick_stairs',
  116: 'enchanting_table',
  117: 'brewing_stand',
  118: 'cauldron',
  121: 'end_stone',
  123: 'redstone_lamp',
  124: 'redstone_lamp',
  126: 'oak_slab',
  130: 'ender_chest',
  131: 'tripwire_hook',
  133: 'emerald_block',
  134: 'spruce_stairs',
  135: 'birch_stairs',
  136: 'jungle_stairs',
  138: 'beacon',
  139: 'cobblestone_wall',
  143: 'wooden_button',
  145: 'anvil',
  146: 'trapped_chest',
  147: 'light_weighted_pressure_plate',
  148: 'heavy_weighted_pressure_plate',
  149: 'comparator',
  150: 'comparator',
  151: 'daylight_detector',
  152: 'redstone_block',
  154: 'hopper',
  155: 'quartz_block',
  156: 'quartz_stairs',
  157: 'activator_rail',
  158: 'dropper',
  159: 'white_terracotta',
  160: 'white_stained_glass_pane',
  165: 'slime',
  167: 'iron_trapdoor',
  168: 'prismarine',
  169: 'sea_lantern',
  170: 'hay_block',
  171: 'white_carpet',
  172: 'terracotta',
  173: 'coal_block',
  174: 'packed_ice',
  179: 'red_sandstone',
  201: 'purpur_block',
  206: 'end_bricks',
  213: 'magma',
  214: 'nether_wart_block',
  215: 'red_nether_brick',
  216: 'bone_block',
  218: 'observer',
  251: 'white_concrete',
  252: 'white_concrete_powder'
}

function stripNamespace (name) {
  return String(name || 'air').toLowerCase().replace(/^minecraft:/, '').trim()
}

function normalizeBlockName (rawName) {
  const clean = stripNamespace(rawName)
  return clean || 'air'
}

function isAirBlock (name) {
  const clean = stripNamespace(name)
  return !clean || clean === 'air' || clean === 'cave_air' || clean === 'void_air' || clean === 'structure_void'
}

/**
 * Apakah block ini sama secara fungsional antara schematic (Java/Bedrock) dan dunia Bedrock.
 */
function canonicalBlockKey (rawName) {
  let clean = stripNamespace(rawName)
  if (clean.endsWith('_wall_sign')) return clean
  if (JAVA_TO_BEDROCK_BLOCK[clean]) clean = JAVA_TO_BEDROCK_BLOCK[clean]
  // Samakan varian umum Java vs Bedrock
  if (clean === 'oak_planks' || clean === 'spruce_planks' || clean === 'birch_planks') return clean
  if (clean === 'stone_brick') return 'stone_bricks'
  if (clean === 'brick_block') return 'bricks'
  if (clean === 'nether_brick') return 'nether_bricks'
  if (clean === 'slime') return 'slime_block'
  if (clean === 'magma') return 'magma_block'
  if (clean === 'web') return 'cobweb'
  if (clean === 'noteblock') return 'note_block'
  if (clean === 'golden_rail') return 'powered_rail'
  if (clean === 'reeds') return 'sugar_cane'
  if (clean === 'lit_redstone_lamp') return 'redstone_lamp'
  if (clean === 'unpowered_repeater' || clean === 'powered_repeater') return 'repeater'
  if (clean === 'unpowered_comparator' || clean === 'powered_comparator') return 'comparator'
  if (clean === 'lit_furnace') return 'furnace'
  if (clean === 'lit_blast_furnace') return 'blast_furnace'
  if (clean === 'lit_smoker') return 'smoker'
  if (clean === 'flowing_water') return 'water'
  if (clean === 'flowing_lava') return 'lava'
  if (clean === 'wooden_door') return 'oak_door'
  if (clean === 'trapdoor') return 'oak_trapdoor'
  if (clean === 'fence_gate') return 'oak_fence_gate'
  if (clean === 'wooden_button') return 'oak_button'
  if (clean === 'wooden_pressure_plate') return 'oak_pressure_plate'
  if (clean === 'standing_sign') return 'oak_sign'
  if (clean === 'wall_sign') return 'oak_wall_sign'
  if (clean === 'unlit_redstone_torch') return 'redstone_torch'
  return clean
}

function blocksMatch (worldBlockName, schemBlockName) {
  const a = canonicalBlockKey(worldBlockName)
  const b = canonicalBlockKey(schemBlockName)
  if (a === b) return true
  if (isAirBlock(a) && isAirBlock(b)) return true
  // Wall vs standing torch/sign/banner dianggap cocok jika sama jenisnya
  if (a.replace('_wall_', '_') === b.replace('_wall_', '_')) return true
  // Grass / dirt path / farmland sering berganti saat block ditaruh di atasnya
  if ((a === 'dirt' && b === 'grass_block') || (a === 'grass_block' && b === 'dirt')) return true
  return false
}

/**
 * Konversi block schematic -> { itemName, count } yang dibutuhkan di inventory bot.
 * Mengembalikan null jika block tidak perlu ditaruh / bagian kedua (upper door, head bed, dll).
 */
function blockToRequiredItem (blockName, props = {}) {
  const clean = stripNamespace(blockName)
  if (NON_PLACEABLE_BLOCKS.has(clean)) return null

  // Bagian atas pintu / tanaman 2-blok / kepala kasur tidak butuh item kedua
  if (props.half === 'upper' && (clean.endsWith('_door') || clean.includes('tall') || clean.includes('sunflower') || clean.includes('lilac') || clean.includes('rose_bush') || clean.includes('peony') || clean.includes('pitcher'))) {
    return null
  }
  if (props.upper_block_bit === 1 || props.upper_block_bit === true) return null
  if (props.part === 'head' && clean.endsWith('_bed')) return null
  if (props.head_piece_bit === 1 || props.head_piece_bit === true) return null

  // Flowing water/lava level > 0 tidak butuh ember tambahan (hanya source block level 0)
  if ((clean === 'water' || clean === 'lava' || clean === 'flowing_water' || clean === 'flowing_lava')) {
    const lvl = Number(props.level ?? props.liquid_depth ?? 0)
    if (lvl > 0) return null
  }

  // Double slab butuh 2 slab
  if (props.type === 'double' && clean.endsWith('_slab')) {
    return { itemName: canonicalItemKey(clean), count: 2 }
  }
  if (clean.startsWith('double_') && clean.endsWith('_slab')) {
    return { itemName: canonicalItemKey(clean.replace(/^double_/, '')), count: 2 }
  }

  // Candle / sea pickle / turtle egg / pink petals stack count
  let count = 1
  if (clean.endsWith('_candle') && props.candles) count = Math.max(1, Number(props.candles) || 1)
  if (clean === 'sea_pickle' && props.pickles) count = Math.max(1, Number(props.pickles) || 1)
  if (clean === 'turtle_egg' && props.eggs) count = Math.max(1, Number(props.eggs) || 1)

  const mapped = BLOCK_TO_ITEM[clean] || clean
  return { itemName: canonicalItemKey(mapped), count }
}

function canonicalItemKey (rawName) {
  let clean = stripNamespace(rawName)
  if (BLOCK_TO_ITEM[clean]) clean = BLOCK_TO_ITEM[clean]
  // Samakan nama item Bedrock vs Java
  if (clean === 'brick_block') return 'bricks'
  if (clean === 'nether_brick_block') return 'nether_bricks'
  if (clean === 'slime') return 'slime_block'
  if (clean === 'magma') return 'magma_block'
  if (clean === 'web') return 'cobweb'
  if (clean === 'noteblock') return 'note_block'
  if (clean === 'golden_rail') return 'powered_rail'
  if (clean === 'reeds') return 'sugar_cane'
  if (clean === 'wooden_door') return 'oak_door'
  if (clean === 'trapdoor') return 'oak_trapdoor'
  if (clean === 'fence_gate') return 'oak_fence_gate'
  if (clean === 'wooden_button') return 'oak_button'
  if (clean === 'wooden_pressure_plate') return 'oak_pressure_plate'
  if (clean === 'standing_sign' || clean === 'wall_sign') return 'oak_sign'
  if (clean === 'redstone_dust') return 'redstone'
  return clean
}

function itemsMatch (inventoryItemName, requiredItemName) {
  const a = canonicalItemKey(inventoryItemName)
  const b = canonicalItemKey(requiredItemName)
  if (a === b) return true
  // Beberapa server Bedrock pakai alias sedikit beda (mis. "bricks" vs "brick_block", "planks" vs "oak_planks")
  if (a.replace(/_block$/, '') === b.replace(/_block$/, '') && (a.endsWith('_block') || b.endsWith('_block'))) {
    // Hati-hati: jangan samakan iron_ingot vs iron_block, hanya kasus brick/nether_brick/snow/melon
    const safePairs = new Set(['brick', 'bricks', 'nether_brick', 'nether_bricks', 'snow', 'melon', 'slime', 'magma'])
    if (safePairs.has(a.replace(/_block$/, ''))) return true
  }
  return false
}

function getItemStackSize (itemName) {
  const key = canonicalItemKey(itemName)
  if (STACK_SIZE_1.has(key) || key.endsWith('_bucket') || key.endsWith('_bed') || key.endsWith('_shulker_box') || key.endsWith('_boat') || key.endsWith('_minecart')) {
    return 1
  }
  if (STACK_SIZE_16.has(key) || key.endsWith('_sign') || key.endsWith('_banner')) {
    return 16
  }
  return 64
}

/**
 * Parse string blockstate Sponge seperti "minecraft:oak_stairs[facing=north,half=bottom]"
 */
function parseBlockStateString (str) {
  const s = String(str || 'minecraft:air').trim()
  const bracketIdx = s.indexOf('[')
  if (bracketIdx === -1) {
    return { name: normalizeBlockName(s), properties: {} }
  }
  const name = normalizeBlockName(s.slice(0, bracketIdx))
  const propStr = s.slice(bracketIdx + 1, s.endsWith(']') ? -1 : s.length)
  const properties = {}
  if (propStr) {
    for (const pair of propStr.split(',')) {
      const eq = pair.indexOf('=')
      if (eq !== -1) {
        const k = pair.slice(0, eq).trim()
        const v = pair.slice(eq + 1).trim()
        properties[k] = v
      }
    }
  }
  return { name, properties }
}

function unwrapNbtTag (tag) {
  if (tag == null) return null
  if (typeof tag !== 'object') return tag
  if ('type' in tag && 'value' in tag) {
    if (tag.type === 'compound') {
      const out = {}
      for (const [k, v] of Object.entries(tag.value || {})) {
        out[k] = unwrapNbtTag(v)
      }
      return out
    }
    if (tag.type === 'list') {
      return (tag.value?.value || []).map(v => unwrapNbtTag({ type: tag.value?.type, value: v }))
    }
    return tag.value
  }
  return tag
}

function getCompoundField (comp, key) {
  if (!comp) return undefined
  if (comp.value && key in comp.value) return comp.value[key]
  if (key in comp) return comp[key]
  return undefined
}

/**
 * Baca varint dari Buffer (dipakai Sponge .schem BlockData)
 */
function readVarIntArray (buf, expectedCount) {
  const out = new Int32Array(expectedCount)
  let offset = 0
  let idx = 0
  while (offset < buf.length && idx < expectedCount) {
    let val = 0
    let shift = 0
    while (offset < buf.length) {
      const b = buf[offset++] & 0xff
      val |= (b & 0x7f) << shift
      if ((b & 0x80) === 0) break
      shift += 7
    }
    out[idx++] = val
  }
  return out
}

/**
 * Parse .litematic (Litematica NBT gzip)
 */
function parseLitematic (root, fileName) {
  const regionsTag = getCompoundField(root, 'Regions')
  if (!regionsTag || !regionsTag.value) {
    throw new Error('File .litematic tidak memiliki tag Regions')
  }

  const rawBlocks = []
  let minX = Infinity
  let minY = Infinity
  let minZ = Infinity
  let maxX = -Infinity
  let maxY = -Infinity
  let maxZ = -Infinity

  for (const [, regionTag] of Object.entries(regionsTag.value)) {
    const pos = unwrapNbtTag(getCompoundField(regionTag, 'Position')) || { x: 0, y: 0, z: 0 }
    const size = unwrapNbtTag(getCompoundField(regionTag, 'Size')) || { x: 0, y: 0, z: 0 }
    const paletteTag = getCompoundField(regionTag, 'BlockStatePalette')
    const statesTag = getCompoundField(regionTag, 'BlockStates')

    if (!paletteTag || !statesTag) continue

    const paletteList = (paletteTag.value?.value || []).map(entry => {
      const name = normalizeBlockName(entry.Name?.value || 'air')
      const props = {}
      if (entry.Properties && entry.Properties.value) {
        for (const [k, v] of Object.entries(entry.Properties.value)) {
          props[k] = v.value
        }
      }
      return { name, properties: props }
    })

    const sx = Math.abs(Number(size.x) || 0)
    const sy = Math.abs(Number(size.y) || 0)
    const sz = Math.abs(Number(size.z) || 0)
    if (sx === 0 || sy === 0 || sz === 0) continue

    // Di Litematica, jika Size negatif, posisi efektif bergeser
    const baseX = (Number(size.x) < 0) ? (Number(pos.x) + Number(size.x) + 1) : Number(pos.x)
    const baseY = (Number(size.y) < 0) ? (Number(pos.y) + Number(size.y) + 1) : Number(pos.y)
    const baseZ = (Number(size.z) < 0) ? (Number(pos.z) + Number(size.z) + 1) : Number(pos.z)

    const bitsPerEntry = Math.max(2, Math.ceil(Math.log2(Math.max(2, paletteList.length))))
    const mask = (1n << BigInt(bitsPerEntry)) - 1n

    // prismarine-nbt longArray berisi array [high32, low32] atau BigInt
    const rawLongs = statesTag.value || []
    const longs = rawLongs.map(v => {
      if (typeof v === 'bigint') return BigInt.asUintN(64, v)
      if (Array.isArray(v) && v.length === 2) {
        const hi = BigInt(v[0] >>> 0)
        const lo = BigInt(v[1] >>> 0)
        return (hi << 32n) | lo
      }
      return BigInt.asUintN(64, BigInt(v || 0))
    })

    const totalVolume = sx * sy * sz
    for (let y = 0; y < sy; y++) {
      for (let z = 0; z < sz; z++) {
        for (let x = 0; x < sx; x++) {
          const index = (y * sz + z) * sx + x
          if (index >= totalVolume) continue

          const startBit = BigInt(index) * BigInt(bitsPerEntry)
          const startLong = Number(startBit >> 6n)
          const bitOffset = startBit & 63n
          const endLong = Number((startBit + BigInt(bitsPerEntry) - 1n) >> 6n)

          let paletteIdx = 0
          if (startLong < longs.length) {
            if (startLong === endLong) {
              paletteIdx = Number((longs[startLong] >> bitOffset) & mask)
            } else {
              const lower = longs[startLong] >> bitOffset
              const upper = (endLong < longs.length ? longs[endLong] : 0n) << (64n - bitOffset)
              paletteIdx = Number((lower | upper) & mask)
            }
          }

          const entry = paletteList[paletteIdx]
          if (!entry || isAirBlock(entry.name)) continue

          const rx = baseX + x
          const ry = baseY + y
          const rz = baseZ + z
          if (rx < minX) minX = rx
          if (ry < minY) minY = ry
          if (rz < minZ) minZ = rz
          if (rx > maxX) maxX = rx
          if (ry > maxY) maxY = ry
          if (rz > maxZ) maxZ = rz

          rawBlocks.push({ x: rx, y: ry, z: rz, name: entry.name, properties: entry.properties })
        }
      }
    }
  }

  return normalizeParsedBlocks(rawBlocks, fileName, 'litematic', minX, minY, minZ, maxX, maxY, maxZ)
}

/**
 * Parse .schem (Sponge Schematic v2 & v3)
 */
function parseSpongeSchem (root, fileName) {
  // v3 kadang dibungkus di dalam tag 'Schematic'
  const base = getCompoundField(root, 'Schematic') || root

  const width = Number(unwrapNbtTag(getCompoundField(base, 'Width')) || 0)
  const height = Number(unwrapNbtTag(getCompoundField(base, 'Height')) || 0)
  const length = Number(unwrapNbtTag(getCompoundField(base, 'Length')) || 0)
  if (!width || !height || !length) {
    throw new Error('Dimensi Width/Height/Length pada file .schem tidak valid')
  }

  // v3 menyimpan Palette & Data di dalam compound 'Blocks'
  const blocksComp = getCompoundField(base, 'Blocks')
  const paletteTag = blocksComp ? getCompoundField(blocksComp, 'Palette') : getCompoundField(base, 'Palette')
  const dataTag = blocksComp ? getCompoundField(blocksComp, 'Data') : getCompoundField(base, 'BlockData')

  if (!paletteTag || !dataTag) {
    throw new Error('File .schem tidak memiliki Palette atau BlockData')
  }

  const idToState = new Map()
  for (const [stateStr, idTag] of Object.entries(paletteTag.value || {})) {
    const id = Number(unwrapNbtTag(idTag))
    idToState.set(id, parseBlockStateString(stateStr))
  }

  const rawBytes = Buffer.from(dataTag.value || [])
  const total = width * height * length
  const indices = readVarIntArray(rawBytes, total)

  const rawBlocks = []
  let minX = Infinity
  let minY = Infinity
  let minZ = Infinity
  let maxX = -Infinity
  let maxY = -Infinity
  let maxZ = -Infinity

  for (let y = 0; y < height; y++) {
    for (let z = 0; z < length; z++) {
      for (let x = 0; x < width; x++) {
        const idx = (y * length + z) * width + x
        const state = idToState.get(indices[idx])
        if (!state || isAirBlock(state.name)) continue

        if (x < minX) minX = x
        if (y < minY) minY = y
        if (z < minZ) minZ = z
        if (x > maxX) maxX = x
        if (y > maxY) maxY = y
        if (z > maxZ) maxZ = z
        rawBlocks.push({ x, y, z, name: state.name, properties: state.properties })
      }
    }
  }

  return normalizeParsedBlocks(rawBlocks, fileName, 'schem', minX, minY, minZ, maxX, maxY, maxZ)
}

/**
 * Parse .schematic (Legacy MCEdit)
 */
function parseLegacySchematic (root, fileName) {
  const width = Number(unwrapNbtTag(getCompoundField(root, 'Width')) || 0)
  const height = Number(unwrapNbtTag(getCompoundField(root, 'Height')) || 0)
  const length = Number(unwrapNbtTag(getCompoundField(root, 'Length')) || 0)
  const blocksArr = unwrapNbtTag(getCompoundField(root, 'Blocks')) || []
  const addBlocksArr = unwrapNbtTag(getCompoundField(root, 'AddBlocks')) || null

  if (!width || !height || !length || !blocksArr.length) {
    throw new Error('File .schematic legacy tidak memiliki Width/Height/Length/Blocks yang valid')
  }

  const rawBlocks = []
  let minX = Infinity
  let minY = Infinity
  let minZ = Infinity
  let maxX = -Infinity
  let maxY = -Infinity
  let maxZ = -Infinity

  for (let y = 0; y < height; y++) {
    for (let z = 0; z < length; z++) {
      for (let x = 0; x < width; x++) {
        const idx = (y * length + z) * width + x
        let blockId = (blocksArr[idx] ?? 0) & 0xff
        if (addBlocksArr) {
          const nibbleByte = addBlocksArr[idx >> 1] ?? 0
          const add = (idx & 1) === 0 ? ((nibbleByte >> 4) & 0x0f) : (nibbleByte & 0x0f)
          blockId |= (add << 8)
        }
        if (blockId === 0) continue
        const name = LEGACY_BLOCK_IDS[blockId] || `legacy_block_${blockId}`
        if (isAirBlock(name)) continue

        if (x < minX) minX = x
        if (y < minY) minY = y
        if (z < minZ) minZ = z
        if (x > maxX) maxX = x
        if (y > maxY) maxY = y
        if (z > maxZ) maxZ = z
        rawBlocks.push({ x, y, z, name, properties: {} })
      }
    }
  }

  return normalizeParsedBlocks(rawBlocks, fileName, 'schematic', minX, minY, minZ, maxX, maxY, maxZ)
}

/**
 * Parse .mcstructure (Minecraft Bedrock Structure Block NBT)
 */
function parseMcStructure (root, fileName) {
  const size = unwrapNbtTag(getCompoundField(root, 'size'))
  const structure = getCompoundField(root, 'structure')
  if (!Array.isArray(size) || size.length < 3 || !structure) {
    throw new Error('File .mcstructure tidak memiliki tag size/structure yang valid')
  }

  const sx = Number(size[0]) || 0
  const sy = Number(size[1]) || 0
  const sz = Number(size[2]) || 0

  const blockIndicesList = unwrapNbtTag(getCompoundField(structure, 'block_indices'))
  const layer0 = Array.isArray(blockIndicesList) ? blockIndicesList[0] : []

  const paletteComp = getCompoundField(structure, 'palette')
  const defaultPalette = getCompoundField(paletteComp, 'default')
  const blockPaletteTag = getCompoundField(defaultPalette, 'block_palette')
  const paletteEntries = (blockPaletteTag?.value?.value || []).map(entry => {
    const name = normalizeBlockName(entry.name?.value || 'air')
    const props = {}
    if (entry.states && entry.states.value) {
      for (const [k, v] of Object.entries(entry.states.value)) {
        props[k] = v.value
      }
    }
    return { name, properties: props }
  })

  const rawBlocks = []
  let minX = Infinity
  let minY = Infinity
  let minZ = Infinity
  let maxX = -Infinity
  let maxY = -Infinity
  let maxZ = -Infinity

  // .mcstructure menggunakan urutan X -> Y -> Z: index = (x * sy + y) * sz + z
  for (let x = 0; x < sx; x++) {
    for (let y = 0; y < sy; y++) {
      for (let z = 0; z < sz; z++) {
        const idx = (x * sy + y) * sz + z
        const palIdx = layer0[idx]
        if (palIdx == null || palIdx < 0) continue
        const entry = paletteEntries[palIdx]
        if (!entry || isAirBlock(entry.name)) continue

        if (x < minX) minX = x
        if (y < minY) minY = y
        if (z < minZ) minZ = z
        if (x > maxX) maxX = x
        if (y > maxY) maxY = y
        if (z > maxZ) maxZ = z
        rawBlocks.push({ x, y, z, name: entry.name, properties: entry.properties })
      }
    }
  }

  return normalizeParsedBlocks(rawBlocks, fileName, 'mcstructure', minX, minY, minZ, maxX, maxY, maxZ)
}

function normalizeParsedBlocks (rawBlocks, fileName, format, minX, minY, minZ, maxX, maxY, maxZ) {
  if (rawBlocks.length === 0) {
    return {
      fileName,
      format,
      width: 0,
      height: 0,
      length: 0,
      blocks: []
    }
  }

  // Geser semua block supaya pojok paling bawah (minX, minY, minZ) tepat di (0, 0, 0)
  const blocks = rawBlocks.map(b => ({
    x: b.x - minX,
    y: b.y - minY,
    z: b.z - minZ,
    name: b.name,
    properties: b.properties || {}
  }))

  return {
    fileName,
    format,
    width: (maxX - minX) + 1,
    height: (maxY - minY) + 1,
    length: (maxZ - minZ) + 1,
    blocks
  }
}

/**
 * Parse buffer schematic (auto-detect .litematic / .schem / .schematic / .mcstructure)
 */
async function parseSchematicBuffer (buffer, fileName = 'schematic.litematic') {
  const ext = path.extname(fileName).toLowerCase()
  let parsed = null

  // Cek apakah gzipped
  const isGzip = buffer.length >= 2 && buffer[0] === 0x1f && buffer[1] === 0x8b
  const rawBuf = isGzip ? zlib.gunzipSync(buffer) : buffer

  if (ext === '.mcstructure') {
    const res = await nbt.parse(rawBuf, 'little')
    parsed = res.parsed
  } else {
    try {
      const res = await nbt.parse(rawBuf)
      parsed = res.parsed
    } catch (_) {
      const res = await nbt.parse(rawBuf, 'little')
      parsed = res.parsed
    }
  }

  if (!parsed) throw new Error('Gagal mem-parsing NBT schematic')

  if (ext === '.litematic' || getCompoundField(parsed, 'Regions')) {
    return parseLitematic(parsed, fileName)
  }
  if (ext === '.mcstructure' || getCompoundField(parsed, 'structure')) {
    return parseMcStructure(parsed, fileName)
  }
  if (ext === '.schem' || getCompoundField(parsed, 'Palette') || getCompoundField(parsed, 'Schematic') || getCompoundField(parsed, 'Blocks')?.type === 'compound') {
    return parseSpongeSchem(parsed, fileName)
  }
  if (ext === '.schematic' || getCompoundField(parsed, 'Blocks')) {
    return parseLegacySchematic(parsed, fileName)
  }

  throw new Error(`Format schematic tidak dikenali (${ext || 'unknown'}). Gunakan .litematic, .schem, .schematic, atau .mcstructure.`)
}

async function parseSchematicFile (filePath) {
  const buf = fs.readFileSync(filePath)
  return parseSchematicBuffer(buf, path.basename(filePath))
}

/**
 * Putar arah/properties block saat schematic diputar searah jarum jam (0, 90, 180, 270 derajat)
 */
const FACING_CW = ['north', 'east', 'south', 'west']

function rotateProperties (props, rotationDeg) {
  const steps = (((Number(rotationDeg) || 0) % 360) + 360) % 360 / 90
  if (steps === 0 || !props) return { ...(props || {}) }
  const out = { ...props }

  if (typeof out.facing === 'string') {
    const idx = FACING_CW.indexOf(out.facing.toLowerCase())
    if (idx !== -1) out.facing = FACING_CW[(idx + steps) % 4]
  }
  if (typeof out.axis === 'string' && (steps === 1 || steps === 3)) {
    if (out.axis === 'x') out.axis = 'z'
    else if (out.axis === 'z') out.axis = 'x'
  }
  if (out.rotation !== undefined && !isNaN(Number(out.rotation))) {
    out.rotation = String((Number(out.rotation) + steps * 4) % 16)
  }
  if (typeof out.minecraft_cardinal_direction === 'string') {
    const idx = FACING_CW.indexOf(out.minecraft_cardinal_direction.toLowerCase())
    if (idx !== -1) out.minecraft_cardinal_direction = FACING_CW[(idx + steps) % 4]
  }
  return out
}

/**
 * Transformasi semua block schematic ke koordinat dunia dengan:
 * - origin: { x, y, z } = pojok paling bawah (minX, minY, minZ) dari schematic setelah rotasi
 * - rotation: 0 | 90 | 180 | 270 (derajat searah jarum jam / clockwise dari atas)
 */
function transformSchematic (schematic, origin, rotation = 0) {
  const rot = (((Math.round(Number(rotation) / 90) * 90) % 360) + 360) % 360
  const ox = Math.floor(Number(origin.x) || 0)
  const oy = Math.floor(Number(origin.y) || 0)
  const oz = Math.floor(Number(origin.z) || 0)

  const W = schematic.width
  const H = schematic.height
  const L = schematic.length

  const outWidth = (rot === 90 || rot === 270) ? L : W
  const outLength = (rot === 90 || rot === 270) ? W : L
  const outHeight = H

  const worldBlocks = []
  for (const b of schematic.blocks) {
    let rx, rz
    if (rot === 0) {
      rx = b.x
      rz = b.z
    } else if (rot === 90) {
      rx = (L - 1) - b.z
      rz = b.x
    } else if (rot === 180) {
      rx = (W - 1) - b.x
      rz = (L - 1) - b.z
    } else { // 270
      rx = b.z
      rz = (W - 1) - b.x
    }

    const props = rotateProperties(b.properties, rot)
    const req = blockToRequiredItem(b.name, props)
    worldBlocks.push({
      x: ox + rx,
      y: oy + b.y,
      z: oz + rz,
      lx: rx,
      ly: b.y,
      lz: rz,
      name: b.name,
      properties: props,
      itemName: req ? req.itemName : null,
      itemCount: req ? req.count : 0
    })
  }

  return {
    origin: { x: ox, y: oy, z: oz },
    rotation: rot,
    width: outWidth,
    height: outHeight,
    length: outLength,
    bounds: {
      minX: ox,
      minY: oy,
      minZ: oz,
      maxX: ox + Math.max(0, outWidth - 1),
      maxY: oy + Math.max(0, outHeight - 1),
      maxZ: oz + Math.max(0, outLength - 1)
    },
    blocks: worldBlocks
  }
}

function isWaterloggedBlock (block) {
  if (!block || !block.properties) return false
  const wl = block.properties.waterlogged
  return wl === 'true' || wl === true || wl === 1 || wl === '1'
}

/**
 * Hitung total bahan & total slot inventory yang dibutuhkan untuk daftar worldBlocks
 * (termasuk water_bucket tambahan untuk block waterlogged seperti leaves/stairs/slab berair).
 */
function calculateMaterialRequirements (worldBlocks, waterloggedAlreadyDoneKeys = null) {
  const counts = new Map()
  for (const b of worldBlocks) {
    if (b.itemName && b.itemCount) {
      counts.set(b.itemName, (counts.get(b.itemName) || 0) + b.itemCount)
    }
    if (isWaterloggedBlock(b)) {
      const k = `${b.x},${b.y},${b.z}`
      if (!waterloggedAlreadyDoneKeys || !waterloggedAlreadyDoneKeys.has(k)) {
        counts.set('water_bucket', (counts.get('water_bucket') || 0) + 1)
      }
    }
  }

  const items = []
  let totalSlots = 0
  let totalBlocks = 0

  for (const [itemName, count] of counts.entries()) {
    const stackSize = getItemStackSize(itemName)
    const slots = Math.ceil(count / stackSize)
    totalSlots += slots
    totalBlocks += count
    items.push({ itemName, count, stackSize, slots })
  }

  items.sort((a, b) => b.count - a.count)
  return { items, totalSlots, totalBlocks }
}

function listSavedSchematics () {
  ensureSchematicsDir()
  const files = fs.readdirSync(SCHEMATICS_DIR)
  return files
    .filter(f => SUPPORTED_EXTENSIONS.includes(path.extname(f).toLowerCase()))
    .map(f => {
      const fullPath = path.join(SCHEMATICS_DIR, f)
      const stat = fs.statSync(fullPath)
      return {
        fileName: f,
        path: fullPath,
        sizeBytes: stat.size,
        modifiedAt: stat.mtimeMs
      }
    })
    .sort((a, b) => b.modifiedAt - a.modifiedAt)
}

function saveSchematicBuffer (fileName, buffer) {
  ensureSchematicsDir()
  const safeName = path.basename(fileName).replace(/[^a-zA-Z0-9._-]/g, '_')
  const ext = path.extname(safeName).toLowerCase()
  if (!SUPPORTED_EXTENSIONS.includes(ext)) {
    throw new Error(`Ekstensi file tidak didukung (${ext}). Gunakan: ${SUPPORTED_EXTENSIONS.join(', ')}`)
  }
  const dest = path.join(SCHEMATICS_DIR, safeName)
  fs.writeFileSync(dest, buffer)
  return { fileName: safeName, path: dest }
}

function getSchematicPath (fileName) {
  ensureSchematicsDir()
  const safeName = path.basename(fileName)
  const fullPath = path.join(SCHEMATICS_DIR, safeName)
  return fs.existsSync(fullPath) ? fullPath : null
}

function rotationLabel (rot) {
  const r = (((Number(rot) || 0) % 360) + 360) % 360
  switch (r) {
    case 0: return '0° (Utara / Default)'
    case 90: return '90° (Timur / CW)'
    case 180: return '180° (Selatan)'
    case 270: return '270° (Barat / CCW)'
    default: return `${r}°`
  }
}

module.exports = {
  SCHEMATICS_DIR,
  SUPPORTED_EXTENSIONS,
  ensureSchematicsDir,
  parseSchematicBuffer,
  parseSchematicFile,
  transformSchematic,
  calculateMaterialRequirements,
  listSavedSchematics,
  saveSchematicBuffer,
  getSchematicPath,
  normalizeBlockName,
  canonicalBlockKey,
  canonicalItemKey,
  blocksMatch,
  itemsMatch,
  isAirBlock,
  isWaterloggedBlock,
  getItemStackSize,
  rotationLabel
}
