'use strict'

const fs = require('fs')
const path = require('path')

const SETTINGS_FILE = path.join(__dirname, '..', 'data', 'settings.json')

function getDiscordWebhook () {
  if (process.env.DISCORD_WEBHOOK_URL) {
    return process.env.DISCORD_WEBHOOK_URL.trim()
  }
  try {
    if (fs.existsSync(SETTINGS_FILE)) {
      const data = JSON.parse(fs.readFileSync(SETTINGS_FILE, 'utf8'))
      return (data.discordWebhookUrl || '').trim()
    }
  } catch (_) {}
  return ''
}

function setDiscordWebhook (url) {
  const cleanUrl = String(url || '').trim()
  try {
    let data = {}
    if (fs.existsSync(SETTINGS_FILE)) {
      data = JSON.parse(fs.readFileSync(SETTINGS_FILE, 'utf8'))
    }
    data.discordWebhookUrl = cleanUrl
    fs.writeFileSync(SETTINGS_FILE, JSON.stringify(data, null, 2), 'utf8')
    process.env.DISCORD_WEBHOOK_URL = cleanUrl
    return true
  } catch (err) {
    console.error('[DiscordNotifier] Gagal simpan webhook URL:', err)
    return false
  }
}

// Anti-spam debounce per player: jangan kirim notif berulang jika player yang sama masih di sekitar
const lastNotifiedMap = new Map() // `${botId}:${username}` -> timestamp
const NOTIFY_COOLDOWN_MS = 60000 // 1 menit per player

async function sendPlayerAlert (data) {
  const webhookUrl = getDiscordWebhook()
  if (!webhookUrl) return false

  const { bot, player, totalRendered, allPlayers } = data
  if (!player || !player.username) return false

  const key = `${bot.id}:${player.username.toLowerCase()}`
  const now = Date.now()
  const lastTime = lastNotifiedMap.get(key) || 0
  if (now - lastTime < NOTIFY_COOLDOWN_MS) {
    return false // cooldown
  }
  lastNotifiedMap.set(key, now)

  const distText = player.distance != null ? `${player.distance.toFixed(1)} blok` : 'Tidak diketahui'
  const playerPosText = player.position
    ? `X: ${player.position.x.toFixed(1)}, Y: ${player.position.y.toFixed(1)}, Z: ${player.position.z.toFixed(1)}`
    : 'Tidak diketahui'
  const botPosText = bot.position
    ? `X: ${bot.position.x.toFixed(1)}, Y: ${bot.position.y.toFixed(1)}, Z: ${bot.position.z.toFixed(1)}`
    : 'Tidak diketahui'

  const embed = {
    title: '🚨 PLAYER TERDETEKSI DI SEKITAR BOT!',
    description: `Player **${player.username}** masuk dalam jarak render bot **${bot.config.username}**!`,
    color: 0xED4245, // Discord Red
    fields: [
      { name: '👤 Nama Player', value: `\`${player.username}\``, inline: true },
      { name: '📏 Jarak', value: `\`${distText}\``, inline: true },
      { name: '👥 Total Rendered', value: `\`${totalRendered} player\``, inline: true },
      { name: '📍 Posisi Player', value: `\`${playerPosText}\``, inline: false },
      { name: '🤖 Posisi Bot', value: `\`${botPosText}\``, inline: false },
      { name: '🌐 Server', value: `\`${bot.config.host}:${bot.config.port}\``, inline: true },
      { name: '❤️ HP Bot', value: `\`${bot.health}/20\``, inline: true }
    ],
    footer: {
      text: 'ISANC Bedrock Radar • ' + new Date().toLocaleString('id-ID', { timeZone: 'Asia/Jakarta' }) + ' WIB'
    },
    timestamp: new Date().toISOString()
  }

  // Jika ada player lain yang juga sedang ter-render
  if (Array.isArray(allPlayers) && allPlayers.length > 1) {
    const others = allPlayers
      .filter(p => p.name && p.name.toLowerCase() !== player.username.toLowerCase())
      .map(p => `• **${p.name}** (${p.distance != null ? p.distance.toFixed(1) + ' blok' : '?'})`)
      .slice(0, 6)
      .join('\n')
    if (others) {
      embed.fields.push({ name: '📋 Player Lain di Area Render', value: others, inline: false })
    }
  }

  try {
    const res = await fetch(webhookUrl, {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({
        content: `⚠️ **Warning:** Player lain (\`${player.username}\`) terdeteksi di sekitar bot **${bot.config.username}**!`,
        embeds: [embed]
      }),
      signal: AbortSignal.timeout(8000)
    })
    return res.ok
  } catch (err) {
    console.error('[DiscordNotifier] Gagal kirim webhook Discord:', err.message)
    return false
  }
}

module.exports = {
  getDiscordWebhook,
  setDiscordWebhook,
  sendPlayerAlert
}
