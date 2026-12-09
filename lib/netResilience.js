'use strict'

const dns = require('dns')
const fs = require('fs')
const net = require('net')
const path = require('path')

const AUTH_HOST_SUFFIXES = [
  'login.live.com',
  'xboxlive.com',
  'playfabapi.com',
  'minecraft.net',
  'minecraft-services.net',
  'minecraftonline.com',
  'microsoftonline.com',
  'sisu.xboxlive.com'
]

const TRANSIENT_CAUSE_CODES = new Set([
  'ECONNRESET',
  'ECONNREFUSED',
  'ETIMEDOUT',
  'EPIPE',
  'EAI_AGAIN',
  'ENETUNREACH',
  'EHOSTUNREACH',
  'UND_ERR_SOCKET',
  'UND_ERR_CONNECT_TIMEOUT',
  'UND_ERR_HEADERS_TIMEOUT',
  'UND_ERR_BODY_TIMEOUT',
  'UND_ERR_ABORTED'
])

let _installed = false

function extractUrlString(input) {
  if (typeof input === 'string') return input
  if (input && typeof input.url === 'string') return input.url
  return ''
}

function isAuthHost(urlStr) {
  if (!urlStr) return false
  try {
    const host = new URL(urlStr).hostname.toLowerCase()
    return AUTH_HOST_SUFFIXES.some((s) => host === s || host.endsWith('.' + s))
  } catch (_) {
    return false
  }
}

function isRetryableFetchError(err, externalSignal) {
  if (externalSignal && externalSignal.aborted) return false
  if (!err) return false
  const msg = String(err.message || err).toLowerCase()
  const causeCode = err.cause && err.cause.code ? String(err.cause.code).toUpperCase() : ''
  const code = err.code ? String(err.code).toUpperCase() : ''
  if (TRANSIENT_CAUSE_CODES.has(causeCode) || TRANSIENT_CAUSE_CODES.has(code)) return true
  if (causeCode === 'Z_DATA_ERROR' || causeCode === 'Z_BUF_ERROR' || code === 'Z_DATA_ERROR' || code === 'Z_BUF_ERROR') {
    return true
  }
  if (msg === 'terminated' || msg.includes('fetch failed') || msg.includes('socket') || msg.includes('timed out') || msg.includes('incorrect header check')) {
    return true
  }
  return false
}

function formatFetchError(err) {
  if (!err) return 'Unknown error'
  const msg = err.message || String(err)
  const parts = []
  if (err.cause) {
    const cCode = err.cause.code ? String(err.cause.code) : ''
    const cMsg = err.cause.message ? String(err.cause.message) : ''
    const detail = [cCode, cMsg].filter(Boolean).join(': ')
    if (detail && !msg.includes(detail)) parts.push(detail)
  }
  return parts.length ? `${msg} (${parts.join('; ')})` : msg
}

function sleep(ms) {
  return new Promise((resolve) => setTimeout(resolve, ms))
}

function withIdentityAcceptEncoding(headers) {
  if (typeof Headers !== 'undefined' && headers instanceof Headers) {
    const cloned = new Headers(headers)
    if (!cloned.has('accept-encoding')) cloned.set('accept-encoding', 'identity')
    return cloned
  }
  if (Array.isArray(headers)) {
    const hasAe = headers.some((pair) => Array.isArray(pair) && String(pair[0] || '').toLowerCase() === 'accept-encoding')
    return hasAe ? headers : [...headers, ['Accept-Encoding', 'identity']]
  }
  const obj = headers && typeof headers === 'object' ? { ...headers } : {}
  const hasAe = Object.keys(obj).some((k) => k.toLowerCase() === 'accept-encoding')
  if (!hasAe) obj['Accept-Encoding'] = 'identity'
  return obj
}

/**
 * Configures IPv4-first DNS + disables IPv6 Happy Eyeballs racing on systems without global IPv6,
 * and wraps globalThis.fetch with bounded retry for Microsoft/Xbox/PlayFab/Minecraft auth endpoints
 * so transient socket resets ("terminated") do not abort bot logins prematurely.
 */
function installAuthNetworkResilience({ fetchImpl, maxRetries = 3, retryBaseMs = 450, timeoutMs = 20000 } = {}) {
  if (!_installed) {
    try {
      dns.setDefaultResultOrder('ipv4first')
    } catch (_) {}
    try {
      if (typeof net.setDefaultAutoSelectFamily === 'function') {
        net.setDefaultAutoSelectFamily(false)
      }
    } catch (_) {}
    _installed = true
  }

  const baseFetch = fetchImpl || globalThis.fetch
  if (typeof baseFetch !== 'function' || baseFetch._isancWrapped) {
    return baseFetch
  }

  const wrappedFetch = async function isancResilientFetch(input, init) {
    const urlStr = extractUrlString(input)
    if (!isAuthHost(urlStr)) {
      return baseFetch.call(this, input, init)
    }

    // Cannot safely replay an already-constructed Request or streaming body after consumption.
    const canReplay = !(input instanceof Request) && !(init && init.body && typeof init.body.getReader === 'function')
    const attempts = canReplay ? maxRetries + 1 : 1
    let lastErr = null

    for (let attempt = 0; attempt < attempts; attempt++) {
      const externalSignal = init && init.signal ? init.signal : null
      // Hindari undici Z_DATA_ERROR (incorrect header check) dari response deflate PlayFab/Xbox CDN
      const safeHeaders = withIdentityAcceptEncoding(init && init.headers)
      let callInit = { ...(init || {}), headers: safeHeaders }
      if (typeof AbortSignal !== 'undefined' && typeof AbortSignal.timeout === 'function') {
        const tSignal = AbortSignal.timeout(timeoutMs)
        const combined = externalSignal && typeof AbortSignal.any === 'function'
          ? AbortSignal.any([externalSignal, tSignal])
          : (externalSignal || tSignal)
        callInit.signal = combined
      }

      try {
        return await baseFetch.call(this, input, callInit)
      } catch (err) {
        lastErr = err
        const shouldRetry = attempt < attempts - 1 && isRetryableFetchError(err, externalSignal)
        if (!shouldRetry) {
          throw new Error(formatFetchError(err), { cause: err })
        }
        const waitMs = retryBaseMs * (attempt + 1)
        console.warn(`[ISANC AuthRetry] attempt=${attempt + 1}/${attempts - 1} host=${new URL(urlStr).hostname} err=${formatFetchError(err)} waitMs=${waitMs}`)
        await sleep(waitMs)
      }
    }
    throw new Error(formatFetchError(lastErr), { cause: lastErr })
  }

  wrappedFetch._isancWrapped = true
  if (!fetchImpl) {
    globalThis.fetch = wrappedFetch
  }
  return wrappedFetch
}

function hasPopulatedAuthCache(dirPath) {
  try {
    const entries = fs.readdirSync(dirPath, { withFileTypes: true })
    for (const entry of entries) {
      if (!entry.isFile() || !entry.name.endsWith('.json')) continue
      const fullPath = path.join(dirPath, entry.name)
      const st = fs.statSync(fullPath)
      if (st.size > 4) return true
    }
  } catch (_) {}
  return false
}

/**
 * Resolves the Microsoft/Xbox auth cache folder for a Minecraft username case-insensitively on Linux,
 * preferring any existing directory that already holds populated token files over empty `{}` caches.
 */
function resolveAuthFolder(username, baseDir = path.join(__dirname, '..', 'data', 'auth')) {
  const rawName = String(username || 'default').trim() || 'default'
  const exactDir = path.join(baseDir, rawName)
  if (hasPopulatedAuthCache(exactDir)) return exactDir

  let firstCaseMatch = null
  try {
    const targetLower = rawName.toLowerCase()
    const entries = fs.readdirSync(baseDir, { withFileTypes: true })
    for (const entry of entries) {
      if (!entry.isDirectory()) continue
      if (entry.name.toLowerCase() !== targetLower) continue
      const candidate = path.join(baseDir, entry.name)
      if (hasPopulatedAuthCache(candidate)) return candidate
      if (!firstCaseMatch) firstCaseMatch = candidate
    }
  } catch (_) {}

  if (!fs.existsSync(exactDir) && firstCaseMatch) return firstCaseMatch
  return exactDir
}

/**
 * Computes auto-reconnect eligibility and backoff delay, halting repeated pre-spawn auth/network
 * failure loops before they hammer Xbox/PlayFab endpoints or trigger server rate limits.
 */
function computeReconnectPolicy({ reasonStr, aliveMs, consecutiveDisconnects, baseDelayMs }) {
  const str = String(reasonStr || '')
  const lowerReason = str.toLowerCase()
  const isBanned = /\b(banned|ban|blacklisted)\b/i.test(str)
  if (isBanned) {
    return { shouldReconnect: false, delayMs: 0, stopReason: 'banned' }
  }

  const streak = Math.max(1, Number(consecutiveDisconnects) || 1)
  const isPreSpawn = !aliveMs || aliveMs <= 0
  if (isPreSpawn && streak >= 8) {
    return { shouldReconnect: false, delayMs: 0, stopReason: 'too_many_prespawn_failures' }
  }

  const base = Math.max(Number(baseDelayMs) || 10000, 10000)
  const isAlreadyOnline = lowerReason.includes('already online') ||
    lowerReason.includes('already connected') ||
    lowerReason.includes('two account per ip') ||
    str.includes('429')
  const isTransientAuthOrNet = lowerReason.includes('terminated') ||
    lowerReason.includes('econnreset') ||
    lowerReason.includes('und_err_') ||
    lowerReason.includes('fetch') ||
    lowerReason.includes('timed out') ||
    lowerReason.includes('auth')

  let delayMs = base
  if (isAlreadyOnline) {
    delayMs = Math.min(180000, Math.max(40000, base * Math.pow(2, Math.max(0, streak - 1))))
  } else if (isPreSpawn || isTransientAuthOrNet) {
    delayMs = Math.max(base, Math.min(300000, Math.round(15000 * Math.pow(2, Math.max(0, streak - 1)))))
  } else if (streak >= 3) {
    delayMs = Math.max(40000, base)
  } else if (streak === 2) {
    delayMs = Math.max(25000, base)
  }

  return { shouldReconnect: true, delayMs, stopReason: null }
}

function seqDiff24(a, b) {
  let d = (a - b) & 0xffffff
  if (d >= 0x800000) d -= 0x1000000
  return d
}

function initRaknetRxState(conn) {
  if (conn._isancRxStateInit) return
  conn._isancRxStateInit = true
  conn._msgBase = 0
  conn._msgSeen = new Set()
  conn._orderedExpected = new Map()
  conn._orderedBuffers = new Map()
  conn._sequencedHighest = new Map()
  conn._nackSentAt = new Map()
  conn._nackRetries = new Map()
}

function markReliableMessageReceived(conn, messageIndex) {
  const mi = (Number(messageIndex) || 0) & 0xffffff
  const diff = seqDiff24(mi, conn._msgBase)
  if (diff < 0 || conn._msgSeen.has(mi)) {
    return false
  }
  if (diff === 0) {
    let base = (conn._msgBase + 1) & 0xffffff
    while (conn._msgSeen.has(base)) {
      conn._msgSeen.delete(base)
      base = (base + 1) & 0xffffff
    }
    conn._msgBase = base
  } else {
    conn._msgSeen.add(mi)
    // Bound seen set if an upstream server leaves an orphaned messageIndex gap.
    if (conn._msgSeen.size > 8192) {
      let base = (conn._msgBase + 1) & 0xffffff
      while (conn._msgSeen.size > 4096) {
        conn._msgSeen.delete(base)
        base = (base + 1) & 0xffffff
      }
      while (conn._msgSeen.has(base)) {
        conn._msgSeen.delete(base)
        base = (base + 1) & 0xffffff
      }
      conn._msgBase = base
    }
  }
  return true
}

function deliverOrderedOrDirect(conn, packet, Reliability) {
  if (!packet?.buffer?.length) return
  const rel = packet.reliability
  if (rel === Reliability.ReliableOrdered || rel === Reliability.ReliableOrderedWithAckReceipt) {
    const ch = packet.orderChannel || 0
    const oi = (Number(packet.orderIndex) || 0) & 0xffffff
    let expected = conn._orderedExpected.get(ch) ?? 0
    const diff = seqDiff24(oi, expected)
    if (diff < 0) return

    let queue = conn._orderedBuffers.get(ch)
    if (!queue) {
      queue = new Map()
      conn._orderedBuffers.set(ch, queue)
    }
    if (diff > 0) {
      if (!queue.has(oi)) queue.set(oi, packet)
      return
    }

    conn.handlePacket(packet)
    expected = (expected + 1) & 0xffffff
    while (queue.has(expected)) {
      const next = queue.get(expected)
      queue.delete(expected)
      conn.handlePacket(next)
      expected = (expected + 1) & 0xffffff
    }
    conn._orderedExpected.set(ch, expected)
    return
  }

  if (rel === Reliability.UnreliableSequenced || rel === Reliability.ReliableSequenced) {
    const ch = packet.orderChannel || 0
    const si = (Number(packet.sequenceIndex) || 0) & 0xffffff
    const highest = conn._sequencedHighest.get(ch)
    if (highest !== undefined && seqDiff24(si, highest) < 0) return
    conn._sequencedHighest.set(ch, (si + 1) & 0xffffff)
  }

  conn.handlePacket(packet)
}

function retryStaleNacks(conn, now) {
  if (!conn.receiveWindow || !conn.nacking || conn.nacking.size === 0) return
  for (const seq of conn.nacking) {
    if (seq < conn.receiveWindow.windowStart || conn.receiveWindow.get(seq) !== undefined) {
      conn.nacking.delete(seq)
      conn._nackSentAt.delete(seq)
      conn._nackRetries.delete(seq)
      continue
    }
    const lastSent = conn._nackSentAt.get(seq) || 0
    const retries = conn._nackRetries.get(seq) || 0
    if (retries >= 12) continue
    if (now - lastSent >= 200) {
      conn.nacking.delete(seq)
      conn.nackQueue.add(seq)
      conn._nackRetries.set(seq, retries + 1)
    }
  }
}

function retryStaleRecovery(conn, now) {
  if (!conn.recoveryList || conn.recoveryList.size === 0) return
  if (conn.running === false || conn.state !== 1 || typeof conn.listener?.sendBuffer !== 'function') return
  let sentThisTick = 0
  for (const [seq, pk] of conn.recoveryList) {
    if (!pk) {
      conn.recoveryList.delete(seq)
      continue
    }
    if (!pk._sentAt) {
      pk._sentAt = now
      pk._firstSentAt = now
      pk._resends = pk._resends || 0
      continue
    }
    if (now - pk._firstSentAt >= 15000 || (pk._resends || 0) >= 6) {
      conn.recoveryList.delete(seq)
      continue
    }
    if (now - pk._sentAt >= 350 && sentThisTick < 16) {
      pk._sentAt = now
      pk._resends = (pk._resends || 0) + 1
      sentThisTick++
      if (pk.buffer) conn.listener.sendBuffer(pk.buffer, conn.address)
    }
  }
}

/**
 * Patches jsp-raknet Client/Connection to eliminate uncaught ERR_SOCKET_DGRAM_NOT_RUNNING crashes
 * during early/repeated close, fix ReliableOrdered ordering across split packets (preventing
 * Bedrock AES-GCM Checksum mismatch during chunk bursts), retry lost NACKs, and emit clear
 * errors on 0x17 ConnectionBanned.
 */
function installJsRaknetSafetyPatch() {
  let JsRakClient
  let JsConnection
  let SlidingReceiveWindow
  let SlidingOrderedWindow
  let EncapsulatedPacketCtor
  let Reliability
  try {
    ({ Client: JsRakClient } = require('jsp-raknet'))
    ;({ Connection: JsConnection } = require('jsp-raknet/js/Connection'))
    ;({ SlidingReceiveWindow, SlidingOrderedWindow } = require('jsp-raknet/js/SlidingWindow'))
    const epMod = require('jsp-raknet/js/protocol/EncapsulatedPacket')
    EncapsulatedPacketCtor = epMod?.default || epMod
    Reliability = require('jsp-raknet/js/protocol/reliability')
  } catch (_) {
    return false
  }
  if (!JsRakClient || JsRakClient.prototype._isancPatched) return true

  const origHandle = JsRakClient.prototype.handle
  if (typeof origHandle === 'function') {
    JsRakClient.prototype.handle = function safeHandle(buffer, rinfo) {
      if (!this.connection || buffer[0] <= 0x20) {
        if (buffer[0] === 0x17) {
          if (this.listenerCount('error') > 0) {
            this.emit('error', new Error('RakNet ConnectionBanned (0x17): IP diblokir sementara / rate-limit oleh server'))
          }
          return
        }
      }
      return origHandle.call(this, buffer, rinfo)
    }
  }

  const origSendBuffer = JsRakClient.prototype.sendBuffer
  JsRakClient.prototype.sendBuffer = function safeSendBuffer(buffer, to = this.address) {
    if (!this.running || !this.socket) return
    if (!this.socket._isancErrGuarded) {
      this.socket._isancErrGuarded = true
      this.socket.on('error', (err) => {
        if (this.listenerCount('error') > 0) this.emit('error', err)
      })
    }
    try {
      return origSendBuffer.call(this, buffer, to)
    } catch (err) {
      if (err && err.code === 'ERR_SOCKET_DGRAM_NOT_RUNNING') return
      throw err
    }
  }

  JsRakClient.prototype.close = function safeClose(reason) {
    if (!this.running) return
    try {
      this.connection?.close()
    } catch (_) {}
    this.running = false
    clearInterval(this.int)
    setTimeout(() => {
      try {
        this.socket?.close()
      } catch (_) {}
    }, 100)
    this.connection = null
    this.outLog?.('[client] closing', reason)
    try {
      this.emit('disconnect', reason)
    } catch (_) {}
    this.removeAllListeners()
  }

  JsRakClient.prototype.connect = async function safeFastConnect() {
    if (!this.running) return
    this.sendUnconnectedPing()
    await sleep(120)
    if (!this.running) return

    const mtus = [1400, 1200, 1300, 1100, 1000]
    for (const mtu of mtus) {
      if (!this.running || this.state !== 0) break
      this.mtuSize = mtu
      this.outLog?.('Connecting with mtu', this.mtuSize)
      this.sendConnectionRequest()
      // Poll briefly for OpenConnectionReply1 (state=1) and OpenConnectionReply2 (state=2)
      // instead of blocking a fixed 1500ms per attempt, while still calling startTicking() at exit
      // so RakJsClient.plainConnect attaches the 'connected' listener before Connection emits it.
      for (let elapsed = 0; elapsed < 750; elapsed += 25) {
        if (!this.running || this.state === 2) break
        await sleep(25)
      }
      if (this.state !== 0) break
    }
    if (this.running) {
      this.startTicking()
    }
  }

  const origReply2 = JsRakClient.prototype.handleOpenConnectionReply2
  if (typeof origReply2 === 'function') {
    JsRakClient.prototype.handleOpenConnectionReply2 = async function patchedReply2(buffer) {
      const ret = await origReply2.call(this, buffer)
      if (this.connection && SlidingReceiveWindow && SlidingOrderedWindow) {
        this.connection.receiveWindow = new SlidingReceiveWindow(8192)
        this.connection.reliableReceiveWindow = new SlidingOrderedWindow(8192)
        initRaknetRxState(this.connection)
      }
      return ret
    }
  }

  if (JsConnection && !JsConnection.prototype._isancPatched) {
    if (Reliability && EncapsulatedPacketCtor) {
      JsConnection.prototype.recievePacket = function orderedRecievePacket(packet) {
        initRaknetRxState(this)
        if (packet.isReliable() && !markReliableMessageReceived(this, packet.messageIndex)) {
          return
        }
        if (packet.split) {
          this.handleSplit(packet)
          return
        }
        deliverOrderedOrDirect(this, packet, Reliability)
      }

      JsConnection.prototype.handleSplit = function orderedHandleSplit(packet) {
        initRaknetRxState(this)
        if (!packet.splitCount || packet.splitIndex < 0 || packet.splitIndex >= packet.splitCount) {
          return
        }
        let splitPacket = this.splitPackets.get(packet.splitID)
        if (!splitPacket) {
          splitPacket = new Map()
          this.splitPackets.set(packet.splitID, splitPacket)
        }
        if (!splitPacket.has(packet.splitIndex)) {
          splitPacket.set(packet.splitIndex, packet)
        }
        if (splitPacket.size === packet.splitCount) {
          const bufs = []
          for (let i = 0; i < packet.splitCount; i++) {
            const frag = splitPacket.get(i)
            if (!frag) return
            bufs.push(frag.buffer)
          }
          const first = splitPacket.get(0) || packet
          const reassembled = new EncapsulatedPacketCtor()
          reassembled.buffer = Buffer.concat(bufs)
          reassembled.reliability = first.reliability
          reassembled.orderChannel = first.orderChannel || 0
          reassembled.orderIndex = first.orderIndex || 0
          reassembled.sequenceIndex = first.sequenceIndex || 0
          reassembled.messageIndex = first.messageIndex || 0
          this.splitPackets.delete(packet.splitID)
          deliverOrderedOrDirect(this, reassembled, Reliability)
        }
      }
    }

    const origHandleNack = JsConnection.prototype.handleNACK
    if (typeof origHandleNack === 'function') {
      JsConnection.prototype.handleNACK = function safeHandleNACK(buffer) {
        // Keep NACKed datagrams in recoveryList (with retry cap) so a double-dropped resend
        // still recovers via retryStaleRecovery until ACKed by the server.
        const before = new Map(this.recoveryList || [])
        const ret = origHandleNack.call(this, buffer)
        const now = Date.now()
        for (const [seq, pk] of before) {
          if (!this.recoveryList.has(seq) && pk && (pk._resends || 0) < 5) {
            pk._firstSentAt = pk._firstSentAt || now
            pk._sentAt = now
            pk._resends = (pk._resends || 0) + 1
            this.recoveryList.set(seq, pk)
          }
        }
        return ret
      }
    }

    const origUpdate = JsConnection.prototype.update
    if (typeof origUpdate === 'function') {
      JsConnection.prototype.update = function fastDrainUpdate(timestamp) {
        initRaknetRxState(this)
        const now = timestamp || Date.now()
        // Pre-drain up to 256 queued UDP datagrams before origUpdate flushes ACKs/NACKs/sendQueue
        // (jsp-raknet defaults to 4 datagrams/10ms, which bottlenecks chunk/resource-pack heavy servers).
        if (this.recvQueue && this.recvQueue.length > 4) {
          const extra = this.recvQueue.splice(0, 256)
          for (const msg of extra) {
            this.receiveOnline(msg)
          }
        }
        retryStaleNacks(this, now)
        if (this.nackQueue && this.nackQueue.size > 0) {
          for (const seq of this.nackQueue) {
            this._nackSentAt.set(seq, now)
          }
        }
        retryStaleRecovery(this, now)
        return origUpdate.call(this, timestamp)
      }
    }
    const origConnClose = JsConnection.prototype.close
    JsConnection.prototype.close = function safeConnClose() {
      try {
        return origConnClose.call(this)
      } catch (err) {
        if (err && err.code === 'ERR_SOCKET_DGRAM_NOT_RUNNING') return
      }
    }
    JsConnection.prototype._isancPatched = true
  }

  JsRakClient.prototype._isancPatched = true
  return true
}

module.exports = {
  AUTH_HOST_SUFFIXES,
  isAuthHost,
  isRetryableFetchError,
  formatFetchError,
  hasPopulatedAuthCache,
  resolveAuthFolder,
  computeReconnectPolicy,
  installJsRaknetSafetyPatch,
  installAuthNetworkResilience
}
