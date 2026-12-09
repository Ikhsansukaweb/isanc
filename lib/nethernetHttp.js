const crypto = require('crypto')
const dgram = require('dgram')
const net = require('net')
const { SignalStructure, SignalType } = require('nethernet')
const { attachIdentity } = require('nethernet/src/identity')

const RAKNET_MAGIC = Buffer.from('00ffff00fefefefefdfdfdfd12345678', 'hex')
const DEFAULT_ICE_SERVERS = [
  { urls: 'stun:stun.l.google.com:19302' },
  { urls: 'stun:stun1.l.google.com:19302' }
]

/**
 * Determine whether a JSON payload from GET /v1/join represents a NetherNet HTTP signaling endpoint.
 * Some RakNet servers (e.g. Hive) expose JSON metadata on /v1/join without NetherNet transport fields.
 */
function isNetherNetJoinMetadata (data) {
  if (!data || typeof data !== 'object' || Array.isArray(data)) return false
  if (data.transportLayer === 2) return true
  if (typeof data.nonce === 'string' && data.nonce.length > 0) return true
  if (data.connection !== undefined && data.connection !== null && typeof data.protocol === 'number') return true
  return false
}

function buildJoinUrl (scheme, hostOrIp, port, pathSuffix = '') {
  const cleanHost = String(hostOrIp || '').trim()
  const bracketed = net.isIPv6(cleanHost) && !cleanHost.startsWith('[') ? `[${cleanHost}]` : cleanHost
  return `${scheme}://${bracketed}:${port}/v1/join${pathSuffix}`
}

async function fetchJoinMetadata (url, timeoutMs, signal, fetchImpl = fetch) {
  const ac = new AbortController()
  const timer = setTimeout(() => ac.abort(new Error(`NetherNet probe timeout (${timeoutMs}ms)`)), timeoutMs)
  const onParentAbort = () => ac.abort(signal.reason)
  if (signal) {
    if (signal.aborted) {
      clearTimeout(timer)
      throw signal.reason || new Error('Aborted')
    }
    signal.addEventListener('abort', onParentAbort, { once: true })
  }

  try {
    const res = await fetchImpl(url, {
      method: 'GET',
      headers: { accept: 'application/json' },
      signal: ac.signal
    })
    const text = await res.text()
    let data = null
    try {
      data = text ? JSON.parse(text) : null
    } catch (_) {
      data = null
    }
    return { status: res.status, ok: res.ok, text, data }
  } finally {
    clearTimeout(timer)
    if (signal) signal.removeEventListener('abort', onParentAbort)
  }
}

/**
 * Probe GET /v1/join on plain HTTP (using resolved IP for speed) and HTTPS fallback when signaled.
 */
async function probeNethernetHttp ({ host, ip, port = 19132, timeoutMs = 1800, signal, fetchImpl = fetch } = {}) {
  const startedAt = Date.now()
  const httpTarget = ip || host
  if (!httpTarget) return { supported: false, reason: 'missing_host', rttMs: 0 }

  const httpBase = `http://${net.isIPv6(httpTarget) ? `[${httpTarget}]` : httpTarget}:${port}`
  const httpUrl = buildJoinUrl('http', httpTarget, port)

  let lastReason = 'unreachable'
  let lastStatus = null

  try {
    const res = await fetchJoinMetadata(httpUrl, timeoutMs, signal, fetchImpl)
    const rttMs = Date.now() - startedAt
    lastStatus = res.status

    if (res.ok && isNetherNetJoinMetadata(res.data)) {
      return {
        supported: true,
        scheme: 'http',
        baseUrl: httpBase,
        info: res.data,
        rttMs
      }
    }

    const hintsHttps = res.status === 400 && /https/i.test(res.text || '')
    if (!hintsHttps) {
      return {
        supported: false,
        status: res.status,
        reason: res.ok ? 'non_nethernet_json' : `http_${res.status}`,
        rttMs
      }
    }
    lastReason = 'http_requires_https'
  } catch (err) {
    if (signal?.aborted) {
      return { supported: false, reason: 'aborted', rttMs: Date.now() - startedAt }
    }
    const code = err?.cause?.code || err?.code || ''
    // Do not spend a second full timeout trying HTTPS if plain TCP/HTTP already timed out.
    const timedOut = err?.name === 'AbortError' || err?.name === 'TimeoutError' || /timeout/i.test(err?.message || '')
    if (timedOut) {
      return { supported: false, reason: 'timeout', rttMs: Date.now() - startedAt }
    }
    lastReason = code || err?.message || 'http_error'
  }

  // Only attempt HTTPS when we have a domain hostname (for SNI) and HTTP failed fast or requested HTTPS.
  if (host && !net.isIP(host) && !signal?.aborted) {
    const httpsBase = `https://${host}:${port}`
    const httpsUrl = buildJoinUrl('https', host, port)
    try {
      const res = await fetchJoinMetadata(httpsUrl, timeoutMs, signal, fetchImpl)
      const rttMs = Date.now() - startedAt
      if (res.ok && isNetherNetJoinMetadata(res.data)) {
        return {
          supported: true,
          scheme: 'https',
          baseUrl: httpsBase,
          info: res.data,
          rttMs
        }
      }
      return {
        supported: false,
        status: res.status,
        reason: res.ok ? 'non_nethernet_json' : `https_${res.status}`,
        rttMs
      }
    } catch (err) {
      return {
        supported: false,
        status: lastStatus,
        reason: err?.cause?.code || err?.code || lastReason,
        rttMs: Date.now() - startedAt
      }
    }
  }

  return {
    supported: false,
    status: lastStatus,
    reason: lastReason,
    rttMs: Date.now() - startedAt
  }
}

/**
 * Send a lightweight RakNet Unconnected Ping (0x01) over UDP without raknet-native bugs.
 */
function probeUdpRaknetPing (ip, port = 19132, { timeoutMs = 850, signal } = {}) {
  if (!ip) return Promise.resolve({ ok: false, reason: 'missing_ip', rttMs: 0 })

  return new Promise((resolve) => {
    const startedAt = Date.now()
    const sock = dgram.createSocket(net.isIPv6(ip) ? 'udp6' : 'udp4')
    let settled = false

    const finish = (result) => {
      if (settled) return
      settled = true
      clearTimeout(timer)
      if (signal) signal.removeEventListener('abort', onAbort)
      try { sock.close() } catch (_) {}
      resolve({ ...result, rttMs: Date.now() - startedAt })
    }

    const onAbort = () => finish({ ok: false, reason: 'aborted' })
    if (signal?.aborted) {
      finish({ ok: false, reason: 'aborted' })
      return
    }
    if (signal) signal.addEventListener('abort', onAbort, { once: true })

    const timer = setTimeout(() => finish({ ok: false, reason: 'timeout' }), timeoutMs)

    sock.on('error', (err) => {
      finish({ ok: false, reason: err?.code || err?.message || 'udp_error' })
    })

    sock.on('message', (msg) => {
      if (!Buffer.isBuffer(msg) || msg.length < 35 || msg[0] !== 0x1c) return
      let motd = ''
      try {
        const strLen = msg.readUInt16BE(33)
        motd = msg.subarray(35, 35 + strLen).toString('utf8')
      } catch (_) {}
      finish({ ok: true, motd })
    })

    const ping = Buffer.alloc(33)
    ping[0] = 0x01
    ping.writeBigInt64BE(BigInt(Date.now()), 1)
    RAKNET_MAGIC.copy(ping, 9)
    crypto.randomBytes(8).copy(ping, 25)

    try {
      sock.send(ping, Number(port) || 19132, ip, (err) => {
        if (err) finish({ ok: false, reason: err?.code || err?.message || 'udp_send_error' })
      })
    } catch (err) {
      finish({ ok: false, reason: err?.code || err?.message || 'udp_send_error' })
    }
  })
}

/**
 * Detect whether the destination server uses RakNet UDP or NetherNet HTTP signaling.
 * If UDP RakNet responds cleanly, RakNet wins immediately so existing servers (and SOCKS5 relays)
 * keep using the low-overhead RakNet path without waiting for HTTP timeouts.
 */
async function detectServerTransport ({
  host,
  ip,
  port = 19132,
  explicitTransport = '',
  raknetTimeoutMs = 900,
  httpTimeoutMs = 1800,
  signal,
  udpProbeImpl = probeUdpRaknetPing,
  httpProbeImpl = probeNethernetHttp
} = {}) {
  const mode = String(explicitTransport || '').trim().toLowerCase()
  if (mode === 'raknet') {
    return { transport: 'raknet', reason: 'explicit' }
  }
  if (mode === 'nethernet') {
    const httpProbe = await httpProbeImpl({ host, ip, port, timeoutMs: httpTimeoutMs, signal })
    return {
      transport: 'nethernet',
      reason: 'explicit',
      nethernetProbe: httpProbe
    }
  }

  const probeController = new AbortController()
  const onParentAbort = () => probeController.abort(signal.reason)
  if (signal) {
    if (signal.aborted) {
      return { transport: 'raknet', reason: 'aborted' }
    }
    signal.addEventListener('abort', onParentAbort, { once: true })
  }

  try {
    const udpPromise = udpProbeImpl(ip || host, port, {
      timeoutMs: raknetTimeoutMs,
      signal: probeController.signal
    })
    const httpPromise = httpProbeImpl({
      host,
      ip,
      port,
      timeoutMs: httpTimeoutMs,
      signal: probeController.signal
    })

    const udpResult = await udpPromise
    if (udpResult?.ok) {
      probeController.abort()
      return {
        transport: 'raknet',
        reason: 'raknet_pong',
        raknetProbe: udpResult,
        nethernetProbe: null
      }
    }

    const httpResult = await httpPromise
    if (httpResult?.supported) {
      return {
        transport: 'nethernet',
        reason: 'http_v1_join',
        raknetProbe: udpResult,
        nethernetProbe: httpResult
      }
    }

    return {
      transport: 'raknet',
      reason: 'fallback',
      raknetProbe: udpResult,
      nethernetProbe: httpResult
    }
  } finally {
    if (signal) signal.removeEventListener('abort', onParentAbort)
    probeController.abort()
  }
}

/**
 * Derive a non-zero uint64 string for POST /v1/join/{networkId}.
 */
function deriveNetherNetNetworkId (info) {
  const raw = typeof info?.nonce === 'string' ? info.nonce.trim() : ''
  if (/^[0-9a-f]{1,16}$/i.test(raw)) {
    const parsed = BigInt(`0x${raw}`)
    if (parsed > 0n) return parsed.toString()
  }
  const rnd = BigInt(`0x${crypto.randomBytes(8).toString('hex')}`)
  return (rnd === 0n ? 1n : rnd).toString()
}

/**
 * Resolve bedrock-protocol version key from /v1/join metadata (e.g. version "26.65", protocol 2225 -> "1.26.60").
 */
function resolveNetherNetVersion (info, configuredVersion, supportedVersions) {
  let versions = supportedVersions
  if (!versions) {
    try {
      versions = require('bedrock-protocol/src/options').Versions
    } catch (_) {
      versions = null
    }
  }
  if (!versions || typeof versions !== 'object') {
    return configuredVersion || undefined
  }
  const ver = typeof info?.version === 'string' ? info.version.trim() : ''
  if (ver && Object.prototype.hasOwnProperty.call(versions, ver)) return ver
  if (ver && Object.prototype.hasOwnProperty.call(versions, `1.${ver}`)) return `1.${ver}`

  if (typeof info?.protocol === 'number' && Number.isFinite(info.protocol)) {
    for (const [key, proto] of Object.entries(versions)) {
      if (proto === info.protocol) return key
    }
  }

  return configuredVersion && Object.prototype.hasOwnProperty.call(versions, configuredVersion)
    ? configuredVersion
    : undefined
}

function stripIdentityFromSdp (sdp) {
  return String(sdp || '')
    .split(/\r?\n/)
    .filter((line) => !line.startsWith('a=identity:'))
    .join('\r\n')
}

async function waitForIceGathering (rtcConnection, timeoutMs, signal) {
  if (!rtcConnection || rtcConnection.iceGatheringState === 'complete') return
  await new Promise((resolve) => {
    let done = false
    const origHandler = rtcConnection.onicegatheringstatechange

    const finish = () => {
      if (done) return
      done = true
      clearTimeout(timer)
      if (signal) signal.removeEventListener('abort', finish)
      resolve()
    }

    const timer = setTimeout(finish, timeoutMs)
    if (signal) {
      if (signal.aborted) {
        finish()
        return
      }
      signal.addEventListener('abort', finish, { once: true })
    }

    rtcConnection.onicegatheringstatechange = (...args) => {
      if (typeof origHandler === 'function') origHandler.apply(rtcConnection, args)
      if (rtcConnection.iceGatheringState === 'complete') {
        finish()
      }
    }
  })
}

/**
 * Wire Full-ICE HTTP signaling (POST /v1/join/{networkId}) onto a bedrock-protocol NetherNet client.
 */
function attachNethernetHttpSignaling (client, {
  baseUrl,
  iceServers,
  iceGatherTimeoutMs = 3000,
  postTimeoutMs = 10000,
  fetchImpl = fetch,
  onDebug
} = {}) {
  const nn = client?.connection?.nethernet
  if (!nn) {
    throw new Error('NetherNet client connection tidak tersedia pada bedrock client')
  }
  if (!baseUrl) {
    throw new Error('baseUrl NetherNet HTTP signaling wajib diisi')
  }

  nn.credentials = Array.isArray(iceServers) && iceServers.length > 0
    ? iceServers
    : DEFAULT_ICE_SERVERS.map((s) => ({ ...s }))

  const ac = new AbortController()
  let requestInFlight = false
  let handledConnectionId = null

  const log = typeof onDebug === 'function' ? onDebug : () => {}

  const fail = (message) => {
    const err = new Error(message)
    log(`signaling error: ${message}`)
    if (!client._closed && !ac.signal.aborted) {
      client.onConnectionError(err)
    }
  }

  nn.signalHandler = async (signal) => {
    if (ac.signal.aborted || client._closed || nn._closed) return

    if (signal.type === SignalType.CandidateAdd) {
      // HTTP /v1/join expects Full ICE embedded in the single POST offer SDP.
      return
    }

    if (signal.type === SignalType.ConnectError) {
      fail(`NetherNet ConnectError: ${signal.data || 'unknown'}`)
      return
    }

    if (signal.type !== SignalType.ConnectRequest) return

    const connId = signal.connectionId?.toString() || ''
    if (requestInFlight && handledConnectionId === connId) return
    requestInFlight = true
    handledConnectionId = connId

    try {
      const pc = nn.rtcConnection
      await waitForIceGathering(pc, iceGatherTimeoutMs, ac.signal)
      if (ac.signal.aborted || client._closed || nn._closed) return

      const rawSdp = pc?.localDescription?.sdp || signal.data || ''
      const offerSdp = nn.identity
        ? attachIdentity(stripIdentityFromSdp(rawSdp), nn.identity)
        : rawSdp

      const joinPostUrl = `${String(baseUrl).replace(/\/+$/, '')}/v1/join/${nn.networkId.toString()}`
      const candCount = (offerSdp.match(/a=candidate:/g) || []).length
      log(`POST ${joinPostUrl} (ice=${candCount})`)

      const postTimer = setTimeout(
        () => ac.abort(new Error(`POST /v1/join timeout (${postTimeoutMs}ms)`)),
        postTimeoutMs
      )

      let res
      let answerText = ''
      try {
        res = await fetchImpl(joinPostUrl, {
          method: 'POST',
          headers: {
            'content-type': 'application/sdp',
            accept: 'application/sdp'
          },
          body: offerSdp,
          signal: ac.signal
        })
        answerText = await res.text()
      } finally {
        clearTimeout(postTimer)
      }

      if (ac.signal.aborted || client._closed || nn._closed) return

      if (!res.ok) {
        const snippet = String(answerText || '').replace(/\s+/g, ' ').trim().slice(0, 160)
        fail(`NetherNet HTTP ${res.status}${snippet ? `: ${snippet}` : ''}`)
        return
      }

      if (!answerText || !answerText.includes('v=0')) {
        fail('NetherNet server tidak mengembalikan SDP answer yang valid')
        return
      }

      nn.handleSignal(
        new SignalStructure(
          SignalType.ConnectResponse,
          signal.connectionId,
          answerText,
          nn.serverNetworkId
        )
      )
    } catch (err) {
      if (ac.signal.aborted || client._closed || nn._closed) return
      fail(err?.message || 'NetherNet HTTP POST gagal')
    } finally {
      requestInFlight = false
    }
  }

  return {
    abort: () => {
      if (!ac.signal.aborted) ac.abort(new Error('NetherNet HTTP signaling aborted'))
    }
  }
}

module.exports = {
  DEFAULT_ICE_SERVERS,
  isNetherNetJoinMetadata,
  probeNethernetHttp,
  probeUdpRaknetPing,
  detectServerTransport,
  deriveNetherNetNetworkId,
  resolveNetherNetVersion,
  stripIdentityFromSdp,
  attachNethernetHttpSignaling
}
