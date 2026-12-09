'use strict'

/**
 * Parser & normalizer untuk teks Minecraft Bedrock (kode §, rawtext JSON,
 * translation parameters, Private Use Area glyph cleanup) serta ekstraksi NBT
 * `display.Name` / `display.Lore` pada slot item.
 */

const MC_COLOR_HEX = {
  '0': '#000000', // black
  '1': '#1d4ed8', // dark_blue
  '2': '#15803d', // dark_green
  '3': '#0e7490', // dark_aqua
  '4': '#b91c1c', // dark_red
  '5': '#9333ea', // dark_purple
  '6': '#d97706', // gold
  '7': '#9ca3af', // gray
  '8': '#4b5563', // dark_gray
  '9': '#60a5fa', // blue
  a: '#4ade80',   // green
  b: '#22d3ee',   // aqua
  c: '#f87171',   // red
  d: '#f472b6',   // light_purple
  e: '#facc15',   // yellow
  f: '#f8fafc',   // white
  g: '#fbbf24'    // minecoin_gold
}

const MC_NAMED_COLORS = {
  black: '#000000',
  dark_blue: '#1d4ed8',
  dark_green: '#15803d',
  dark_aqua: '#0e7490',
  dark_red: '#b91c1c',
  dark_purple: '#9333ea',
  gold: '#d97706',
  gray: '#9ca3af',
  dark_gray: '#4b5563',
  blue: '#60a5fa',
  green: '#4ade80',
  aqua: '#22d3ee',
  red: '#f87171',
  light_purple: '#f472b6',
  yellow: '#facc15',
  white: '#f8fafc',
  minecoin_gold: '#fbbf24'
}

// Urutan warna metadata Bedrock (0..15) untuk glass, wool, carpet, concrete, terracotta, bed
const BEDROCK_COLORS = [
  'white', 'orange', 'magenta', 'light_blue',
  'yellow', 'lime', 'pink', 'gray',
  'light_gray', 'cyan', 'purple', 'blue',
  'brown', 'green', 'red', 'black'
]

// Urutan dye metadata Bedrock (0..15 -> modern item name)
const BEDROCK_DYES = [
  'ink_sac', 'red_dye', 'green_dye', 'cocoa_beans',
  'lapis_lazuli', 'purple_dye', 'cyan_dye', 'light_gray_dye',
  'gray_dye', 'pink_dye', 'lime_dye', 'yellow_dye',
  'light_blue_dye', 'magenta_dye', 'orange_dye', 'bone_meal'
]

const TRANSLATION_TEMPLATES = {
  'chat.type.text': '<%1$s> %2$s',
  'chat.type.announcement': '[%1$s] %2$s',
  'chat.type.emote': '* %1$s %2$s',
  'multiplayer.player.joined': '%s joined the game',
  'multiplayer.player.left': '%s left the game',
  'death.attack.player': '%1$s was slain by %2$s',
  'death.attack.mob': '%1$s was slain by %2$s',
  'death.attack.lava': '%s tried to swim in lava',
  'death.attack.drown': '%s drowned',
  'death.attack.fall': '%s hit the ground too hard',
  'death.attack.generic': '%s died'
}

function cleanGlyphs (str) {
  if (!str) return ''
  // Ganti karakter Private Use Area font custom server (U+E000..U+F8FF) agar tidak tampil kotak/tanda tanya
  return String(str)
    .replace(/[\uE000-\uF8FF]+/g, ' ')
    .replace(/\uFFFD/g, '')
    .replace(/[ \t]{2,}/g, ' ')
}

function applyTranslation (keyOrText, params = []) {
  let tpl = TRANSLATION_TEMPLATES[keyOrText] || String(keyOrText || '')
  if (!Array.isArray(params) || params.length === 0) {
    // Jika masih berbentuk key translation tak dikenal, rapikan supaya terbaca
    if (/^[a-z0-9_.]+$/i.test(tpl) && tpl.includes('.')) {
      return tpl.split('.').slice(-2).join(' ')
    }
    return tpl
  }
  const vals = params.map(p => (typeof p === 'object' && p !== null ? resolveRawValue(p, []) : String(p ?? '')))
  tpl = tpl.replace(/%(\d+)\$s/g, (_, idx) => vals[Number(idx) - 1] ?? '')
  let seq = 0
  tpl = tpl.replace(/%s/g, () => vals[seq++] ?? '')
  if (tpl === keyOrText && vals.length > 0 && !String(keyOrText).includes('%')) {
    return vals.join(' ')
  }
  return tpl
}

function resolveRawValue (val, params = []) {
  if (val == null) return ''
  if (typeof val === 'string') {
    const trimmed = val.trim()
    if (trimmed.startsWith('{') && trimmed.endsWith('}')) {
      try {
        return resolveRawValue(JSON.parse(trimmed), params)
      } catch (_) {}
    }
    return applyTranslation(val, params)
  }
  if (Array.isArray(val)) {
    return val.map(v => resolveRawValue(v, [])).join('')
  }
  if (typeof val === 'object') {
    if (Array.isArray(val.rawtext)) {
      return val.rawtext.map(v => resolveRawValue(v, params)).join('')
    }
    let out = ''
    if (val.translate) {
      out += applyTranslation(val.translate, val.with || params)
    } else if (val.text != null) {
      out += String(val.text)
    }
    if (Array.isArray(val.extra)) {
      out += val.extra.map(e => resolveRawValue(e, [])).join('')
    }
    return out
  }
  return String(val)
}

function parseJsonRawSegments (obj, inherited = { color: null, bold: false, italic: false }, out = []) {
  if (obj == null) return out
  if (typeof obj === 'string') {
    const segs = parseLegacySectionSegments(obj, inherited)
    out.push(...segs)
    return out
  }
  if (Array.isArray(obj)) {
    for (const item of obj) parseJsonRawSegments(item, inherited, out)
    return out
  }
  if (typeof obj === 'object') {
    const cur = {
      color: obj.color
        ? (MC_NAMED_COLORS[String(obj.color).toLowerCase()] || (String(obj.color).startsWith('#') ? obj.color : inherited.color))
        : inherited.color,
      bold: obj.bold !== undefined ? !!obj.bold : inherited.bold,
      italic: obj.italic !== undefined ? !!obj.italic : inherited.italic
    }
    if (Array.isArray(obj.rawtext)) {
      for (const r of obj.rawtext) parseJsonRawSegments(r, cur, out)
      return out
    }
    if (obj.translate) {
      const resolved = applyTranslation(obj.translate, obj.with || [])
      out.push(...parseLegacySectionSegments(resolved, cur))
    } else if (obj.text != null) {
      out.push(...parseLegacySectionSegments(String(obj.text), cur))
    }
    if (Array.isArray(obj.extra)) {
      for (const e of obj.extra) parseJsonRawSegments(e, cur, out)
    }
  }
  return out
}

function parseLegacySectionSegments (text, initStyle = { color: null, bold: false, italic: false }) {
  const s = String(text || '')
  const segments = []
  let color = initStyle.color || null
  let bold = !!initStyle.bold
  let italic = !!initStyle.italic
  let buf = ''

  const flush = () => {
    const cleaned = cleanGlyphs(buf)
    buf = ''
    if (!cleaned) return
    const prev = segments[segments.length - 1]
    if (prev && prev.color === color && prev.bold === bold && prev.italic === italic) {
      prev.text += cleaned
    } else {
      segments.push({ text: cleaned, color, bold, italic })
    }
  }

  for (let i = 0; i < s.length; i++) {
    const ch = s[i]
    if (ch === '§' && i + 1 < s.length) {
      const code = s[i + 1].toLowerCase()
      if (MC_COLOR_HEX[code] || code === 'r' || code === 'l' || code === 'o' || code === 'k' || code === 'm' || code === 'n') {
        flush()
        if (MC_COLOR_HEX[code]) {
          color = MC_COLOR_HEX[code]
          bold = false
          italic = false
        } else if (code === 'l') {
          bold = true
        } else if (code === 'o') {
          italic = true
        } else if (code === 'r') {
          color = null
          bold = false
          italic = false
        }
        i++
        continue
      }
    }
    buf += ch
  }
  flush()
  return segments
}

/**
 * Parse teks server (bisa berupa string berkode §, JSON rawtext, atau translation + parameters).
 * Mengembalikan { plain, segments, firstColor }.
 */
function parseMcText (input, parameters = []) {
  if (input == null) return { plain: '', segments: [], firstColor: null }
  let rawSegs = []
  if (typeof input === 'string') {
    const trimmed = input.trim()
    if (trimmed.startsWith('{') && trimmed.endsWith('}')) {
      try {
        const parsed = JSON.parse(trimmed)
        rawSegs = parseJsonRawSegments(parsed)
      } catch (_) {
        rawSegs = parseLegacySectionSegments(applyTranslation(input, parameters))
      }
    } else {
      rawSegs = parseLegacySectionSegments(applyTranslation(input, parameters))
    }
  } else if (typeof input === 'object') {
    rawSegs = parseJsonRawSegments(input)
  } else {
    rawSegs = parseLegacySectionSegments(String(input))
  }

  // Merge consecutive identical segments & build plain text
  const segments = []
  for (const seg of rawSegs) {
    if (!seg.text) continue
    const prev = segments[segments.length - 1]
    if (prev && prev.color === seg.color && prev.bold === seg.bold && prev.italic === seg.italic) {
      prev.text += seg.text
    } else {
      segments.push({ text: seg.text, color: seg.color || null, bold: !!seg.bold, italic: !!seg.italic })
    }
  }
  const plain = segments.map(s => s.text).join('').trim()
  const firstColored = segments.find(s => s.color && s.text.trim())
  return {
    plain,
    segments,
    firstColor: firstColored ? firstColored.color : null
  }
}

function stripMcFormatting (input, parameters = []) {
  return parseMcText(input, parameters).plain
}

function unwrapNbtTag (tag) {
  if (tag == null) return null
  if (typeof tag === 'string' || typeof tag === 'number' || typeof tag === 'boolean') return tag
  if (Array.isArray(tag)) return tag.map(unwrapNbtTag)
  if (typeof tag === 'object') {
    if ('type' in tag && 'value' in tag) {
      if (tag.type === 'list' && tag.value && Array.isArray(tag.value.value)) {
        return tag.value.value.map(unwrapNbtTag)
      }
      return unwrapNbtTag(tag.value)
    }
    const out = {}
    for (const [k, v] of Object.entries(tag)) {
      out[k] = unwrapNbtTag(v)
    }
    return out
  }
  return tag
}

/**
 * Ekstrak nama kustom server (display.Name) dan lore (display.Lore) dari NBT slot Bedrock.
 */
function extractItemDisplay (item) {
  if (!item || !item.extra) return { displayName: null, displayColor: null, lore: [] }
  const rawRoot = item.extra?.nbt?.nbt || item.extra?.nbt
  if (!rawRoot) return { displayName: null, displayColor: null, lore: [] }
  const root = unwrapNbtTag(rawRoot)
  const display = root?.display || root?.tag?.display || null
  if (!display || typeof display !== 'object') {
    return { displayName: null, displayColor: null, lore: [] }
  }

  let displayName = null
  let displayColor = null
  if (display.Name != null) {
    const parsed = parseMcText(display.Name)
    if (parsed.plain) {
      displayName = parsed.plain
      displayColor = parsed.firstColor
    }
  }

  const lore = []
  if (Array.isArray(display.Lore)) {
    for (const line of display.Lore) {
      const p = parseMcText(line)
      if (p.plain) lore.push(p.plain)
    }
  }
  return { displayName, displayColor, lore }
}

/**
 * Normalisasi nama item Bedrock (hapus prefix minecraft: & item., konversi metadata warna).
 */
function normalizeBedrockItemName (rawName, metadata = 0) {
  let name = String(rawName || '').trim().toLowerCase()
  if (name.startsWith('minecraft:')) name = name.slice('minecraft:'.length)
  if (name.startsWith('item.')) name = name.slice('item.'.length)

  const meta = Number(metadata) || 0
  if (meta >= 0 && meta < 16) {
    if (name === 'wool') return `${BEDROCK_COLORS[meta]}_wool`
    if (name === 'carpet') return `${BEDROCK_COLORS[meta]}_carpet`
    if (name === 'stained_glass') return `${BEDROCK_COLORS[meta]}_stained_glass`
    if (name === 'stained_glass_pane') return `${BEDROCK_COLORS[meta]}_stained_glass_pane`
    if (name === 'concrete') return `${BEDROCK_COLORS[meta]}_concrete`
    if (name === 'concrete_powder') return `${BEDROCK_COLORS[meta]}_concrete_powder`
    if (name === 'stained_hardened_clay' || name === 'terracotta' && meta > 0) return `${BEDROCK_COLORS[meta]}_terracotta`
    if (name === 'bed') return `${BEDROCK_COLORS[meta]}_bed`
    if (name === 'banner') return `${BEDROCK_COLORS[meta]}_banner`
    if (name === 'shulker_box') return `${BEDROCK_COLORS[meta]}_shulker_box`
    if (name === 'dye') return BEDROCK_DYES[meta] || 'ink_sac'
  }
  if (name === 'hard_stained_glass' && meta >= 0 && meta < 16) return `${BEDROCK_COLORS[meta]}_stained_glass`
  if (name === 'hard_stained_glass_pane' && meta >= 0 && meta < 16) return `${BEDROCK_COLORS[meta]}_stained_glass_pane`
  return name
}

module.exports = {
  MC_COLOR_HEX,
  BEDROCK_COLORS,
  parseMcText,
  stripMcFormatting,
  extractItemDisplay,
  normalizeBedrockItemName,
  unwrapNbtTag
}
