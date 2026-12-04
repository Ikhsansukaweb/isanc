'use strict'

const fs = require('fs')
const path = require('path')
const net = require('net')
const dgram = require('dgram')
const dns = require('dns')
const crypto = require('crypto')
const EventEmitter = require('events')

const PROXIES_PATH = path.join(__dirname, '..', 'data', 'proxies.json')

const RAKNET_OFFLINE_MAGIC = Buffer.from([
  0x00, 0xff, 0xff, 0x00, 0xfe, 0xfe, 0xfe, 0xfe,
  0xfd, 0xfd, 0xfd, 0xfd, 0x12, 0x34, 0x56, 0x78
])

/**
 * Resolve host ke IPv4 jika masih berupa hostname.
 * @param {string} host
 * @returns {Promise<string>}
 */
async function resolveIpv4 (host) {
  if (net.isIPv4(host)) return host
  return new Promise((resolve, reject) => {
    dns.lookup(host, { family: 4 }, (err, address) => {
      if (err || !address) return reject(err || new Error(`DNS gagal untuk ${host}`))
      resolve(address)
    })
  })
}

/**
 * Parse format proxy:
 * - host:port
 * - host:port:user:pass
 * - user:pass@host:port
 * - socks5://user:pass@host:port
 * @param {string} rawSpec
 */
function parseProxySpec (rawSpec) {
  const s = String(rawSpec || '').trim().replace(/^socks5h?:\/\//i, '')
  if (!s) throw new Error('Proxy kosong')

  let host = ''
  let port = 0
  let username = ''
  let password = ''

  const atIdx = s.lastIndexOf('@')
  if (atIdx !== -1) {
    const auth = s.slice(0, atIdx)
    const hp = s.slice(atIdx + 1)
    const colonAuth = auth.indexOf(':')
    if (colonAuth !== -1) {
      username = auth.slice(0, colonAuth)
      password = auth.slice(colonAuth + 1)
    } else {
      username = auth
    }
    const colonHp = hp.lastIndexOf(':')
    if (colonHp === -1) throw new Error('Format harus ...@host:port')
    host = hp.slice(0, colonHp).trim()
    port = Number(hp.slice(colonHp + 1).trim())
  } else {
    const parts = s.split(':')
    if (parts.length === 2) {
      host = parts[0].trim()
      port = Number(parts[1].trim())
    } else if (parts.length === 4) {
      host = parts[0].trim()
      port = Number(parts[1].trim())
      username = parts[2].trim()
      password = parts[3].trim()
    } else if (parts.length > 4) {
      // Handle password mengandung ':' pada host:port:user:pass
      host = parts[0].trim()
      port = Number(parts[1].trim())
      username = parts[2].trim()
      password = parts.slice(3).join(':').trim()
    } else {
      throw new Error('Format harus host:port, host:port:user:pass, atau user:pass@host:port')
    }
  }

  if (!host) throw new Error('Host proxy kosong')
  if (!Number.isInteger(port) || port < 1 || port > 65535) {
    throw new Error('Port proxy tidak valid (1-65535)')
  }

  return { host, port, username, password }
}

/**
 * Helper baca tepat N byte dari TCP stream dengan buffer sisa yang aman.
 */
class SocketReader {
  constructor (socket) {
    this.socket = socket
    this.buf = Buffer.alloc(0)
    this.waiter = null
    this.closed = false
    this.err = null

    this._onData = (chunk) => {
      this.buf = this.buf.length ? Buffer.concat([this.buf, chunk]) : chunk
      this._flush()
    }
    this._onError = (e) => {
      this.err = e || new Error('TCP error')
      this._flush()
    }
    this._onClose = () => {
      this.closed = true
      this._flush()
    }

    socket.on('data', this._onData)
    socket.on('error', this._onError)
    socket.on('close', this._onClose)
  }

  _flush () {
    if (!this.waiter) return
    const { n, resolve, reject, timer } = this.waiter
    if (this.buf.length >= n) {
      this.waiter = null
      clearTimeout(timer)
      const out = this.buf.subarray(0, n)
      this.buf = this.buf.subarray(n)
      resolve(out)
    } else if (this.err) {
      this.waiter = null
      clearTimeout(timer)
      reject(this.err)
    } else if (this.closed) {
      this.waiter = null
      clearTimeout(timer)
      reject(new Error('Koneksi SOCKS5 ditutup saat handshake'))
    }
  }

  readExact (n, timeoutMs = 6000) {
    if (this.buf.length >= n) {
      const out = this.buf.subarray(0, n)
      this.buf = this.buf.subarray(n)
      return Promise.resolve(out)
    }
    if (this.err) return Promise.reject(this.err)
    if (this.closed) return Promise.reject(new Error('Koneksi SOCKS5 sudah tertutup'))

    return new Promise((resolve, reject) => {
      const timer = setTimeout(() => {
        if (this.waiter) {
          this.waiter = null
          reject(new Error('SOCKS5 handshake timeout'))
        }
      }, timeoutMs)
      this.waiter = { n, resolve, reject, timer }
    })
  }

  detach () {
    this.socket.off('data', this._onData)
    this.socket.off('error', this._onError)
    this.socket.off('close', this._onClose)
    if (this.waiter) {
      clearTimeout(this.waiter.timer)
      this.waiter = null
    }
  }
}

/**
 * Jalankan TCP SOCKS5 Handshake + RFC 1929 Auth + CMD=0x03 (UDP ASSOCIATE).
 */
async function socks5HandshakeAndUdpAssociate (proxy, timeoutMs = 6000) {
  const proxyIp = await resolveIpv4(proxy.host)
  const socket = await new Promise((resolve, reject) => {
    const s = net.createConnection({ host: proxyIp, port: Number(proxy.port) })
    const t = setTimeout(() => {
      s.destroy()
      reject(new Error(`TCP connect timeout (${proxy.host}:${proxy.port})`))
    }, timeoutMs)
    s.once('connect', () => {
      clearTimeout(t)
      s.setKeepAlive(true, 15000)
      resolve(s)
    })
    s.once('error', (err) => {
      clearTimeout(t)
      reject(new Error(`TCP connect gagal: ${err.message}`))
    })
  })

  const reader = new SocketReader(socket)
  try {
    const hasAuth = Boolean(proxy.username)
    const greeting = hasAuth
      ? Buffer.from([0x05, 0x02, 0x00, 0x02])
      : Buffer.from([0x05, 0x01, 0x00])
    socket.write(greeting)

    const methodRep = await reader.readExact(2, timeoutMs)
    if (methodRep[0] !== 0x05) {
      throw new Error(`Bukan server SOCKS5 (ver=${methodRep[0]})`)
    }

    if (methodRep[1] === 0x02) {
      if (!hasAuth) throw new Error('Proxy membutuhkan username & password')
      const uBuf = Buffer.from(String(proxy.username), 'utf8').subarray(0, 255)
      const pBuf = Buffer.from(String(proxy.password || ''), 'utf8').subarray(0, 255)
      const authPkt = Buffer.concat([
        Buffer.from([0x01, uBuf.length]),
        uBuf,
        Buffer.from([pBuf.length]),
        pBuf
      ])
      socket.write(authPkt)
      const authRep = await reader.readExact(2, timeoutMs)
      if (authRep[1] !== 0x00) {
        throw new Error('Username/password SOCKS5 ditolak server')
      }
    } else if (methodRep[1] === 0xff) {
      throw new Error('Metode auth SOCKS5 tidak diterima')
    } else if (methodRep[1] !== 0x00) {
      throw new Error(`Metode auth SOCKS5 tidak didukung (${methodRep[1]})`)
    }

    // VER=5, CMD=3 (UDP ASSOCIATE), RSV=0, ATYP=1 (IPv4), 0.0.0.0:0
    socket.write(Buffer.from([0x05, 0x03, 0x00, 0x01, 0, 0, 0, 0, 0, 0]))
    const head = await reader.readExact(4, timeoutMs)
    if (head[0] !== 0x05 || head[1] !== 0x00) {
      throw new Error(`UDP ASSOCIATE ditolak proxy (rep=0x${head[1].toString(16)})`)
    }

    let relayIp = proxyIp
    if (head[3] === 0x01) {
      const addrBuf = await reader.readExact(4, timeoutMs)
      const parsedIp = `${addrBuf[0]}.${addrBuf[1]}.${addrBuf[2]}.${addrBuf[3]}`
      if (parsedIp !== '0.0.0.0') relayIp = parsedIp
    } else if (head[3] === 0x03) {
      const lenBuf = await reader.readExact(1, timeoutMs)
      const domBuf = await reader.readExact(lenBuf[0], timeoutMs)
      const domStr = domBuf.toString('utf8')
      if (domStr) {
        relayIp = await resolveIpv4(domStr).catch(() => proxyIp)
      }
    } else if (head[3] === 0x04) {
      await reader.readExact(16, timeoutMs)
      throw new Error('Relay IPv6 SOCKS5 belum didukung')
    } else {
      throw new Error(`ATYP SOCKS5 tidak dikenal (${head[3]})`)
    }

    const portBuf = await reader.readExact(2, timeoutMs)
    const relayPort = portBuf.readUInt16BE(0)
    if (!relayPort) throw new Error('Proxy mengembalikan port UDP relay 0')

    reader.detach()
    return { ctlSocket: socket, relayIp, relayPort, proxyIp }
  } catch (err) {
    reader.detach()
    try { socket.destroy() } catch (_) {}
    throw err
  }
}

/**
 * Bangun header SOCKS5 UDP IPv4 (10 byte) untuk target host:port.
 */
function buildSocks5UdpIpv4Header (targetIp, targetPort) {
  const parts = targetIp.split('.').map(n => Number(n) & 0xff)
  if (parts.length !== 4) throw new Error(`Target bukan IPv4 valid: ${targetIp}`)
  const hdr = Buffer.allocUnsafe(10)
  hdr[0] = 0x00 // RSV
  hdr[1] = 0x00 // RSV
  hdr[2] = 0x00 // FRAG
  hdr[3] = 0x01 // ATYP IPv4
  hdr[4] = parts[0]
  hdr[5] = parts[1]
  hdr[6] = parts[2]
  hdr[7] = parts[3]
  hdr.writeUInt16BE(Number(targetPort) & 0xffff, 8)
  return hdr
}

/**
 * Strip header paket UDP SOCKS5 masuk. Mengembalikan payload Buffer atau null bila invalid/fragmented.
 */
function unwrapSocks5UdpPacket (buf) {
  if (!Buffer.isBuffer(buf) || buf.length < 10 || buf[2] !== 0x00) return null
  let hdrLen = -1
  switch (buf[3]) {
    case 0x01:
      hdrLen = 10
      break
    case 0x03:
      hdrLen = 7 + buf[4]
      break
    case 0x04:
      hdrLen = 22
      break
    default:
      return null
  }
  if (hdrLen < 0 || hdrLen > buf.length) return null
  return buf.subarray(hdrLen)
}

/**
 * Tunnel UDP loopback lokal untuk meneruskan datagram RakNet melalui SOCKS5 UDP ASSOCIATE.
 */
class Socks5UdpRelay extends EventEmitter {
  constructor (proxy, targetHost, targetPort) {
    super()
    this.proxy = proxy
    this.targetHost = targetHost
    this.targetPort = Number(targetPort) || 19132
    this.localPort = 0
    this.relayIp = null
    this.relayPort = 0
    this._ctlSocket = null
    this._localSock = null
    this._remoteSock = null
    this._clientAddr = null
    this._closed = false
    this.stats = { txPackets: 0, rxPackets: 0, txBytes: 0, rxBytes: 0 }
  }

  async start () {
    const targetIp = await resolveIpv4(this.targetHost)
    const { ctlSocket, relayIp, relayPort } = await socks5HandshakeAndUdpAssociate(this.proxy, 8000)

    this._ctlSocket = ctlSocket
    this.relayIp = relayIp
    this.relayPort = relayPort

    const header = buildSocks5UdpIpv4Header(targetIp, this.targetPort)
    const localSock = dgram.createSocket('udp4')
    const remoteSock = dgram.createSocket('udp4')
    this._localSock = localSock
    this._remoteSock = remoteSock

    const onControlLost = (reason) => {
      if (this._closed) return
      this.close()
      this.emit('error', reason instanceof Error ? reason : new Error(String(reason || 'SOCKS5 control connection closed')))
    }
    ctlSocket.on('close', () => onControlLost('SOCKS5 TCP control tunnel terputus'))
    ctlSocket.on('error', (err) => onControlLost(err))

    localSock.on('message', (msg, rinfo) => {
      if (this._closed) return
      this._clientAddr = { address: rinfo.address, port: rinfo.port }
      const wrapped = Buffer.concat([header, msg])
      this.stats.txPackets++
      this.stats.txBytes += msg.length
      try {
        remoteSock.send(wrapped, relayPort, relayIp)
      } catch (_) {}
    })

    remoteSock.on('message', (msg) => {
      if (this._closed || !this._clientAddr) return
      const payload = unwrapSocks5UdpPacket(msg)
      if (!payload) return
      this.stats.rxPackets++
      this.stats.rxBytes += payload.length
      try {
        localSock.send(payload, this._clientAddr.port, this._clientAddr.address)
      } catch (_) {}
    })

    localSock.on('error', (err) => onControlLost(err))
    remoteSock.on('error', (err) => onControlLost(err))

    await Promise.all([
      new Promise((resolve, reject) => {
        localSock.once('error', reject)
        localSock.bind(0, '127.0.0.1', () => {
          localSock.off('error', reject)
          resolve()
        })
      }),
      new Promise((resolve, reject) => {
        remoteSock.once('error', reject)
        remoteSock.bind(0, '0.0.0.0', () => {
          remoteSock.off('error', reject)
          resolve()
        })
      })
    ])

    this.localPort = localSock.address().port
    return this.localPort
  }

  close () {
    if (this._closed) return
    this._closed = true
    try { this._localSock?.close() } catch (_) {}
    try { this._remoteSock?.close() } catch (_) {}
    try { this._ctlSocket?.destroy() } catch (_) {}
    this._localSock = null
    this._remoteSock = null
    this._ctlSocket = null
  }
}

/**
 * Uji proxy SOCKS5: cek TCP auth + UDP ASSOCIATE + opsional RakNet Unconnected Ping ke probeHost:probePort.
 */
async function testSocks5UdpProxy (proxy, { probeHost = '', probePort = 19132, timeoutMs = 6000 } = {}) {
  const t0 = Date.now()
  let ctlSocket = null
  let udpSock = null
  try {
    const res = await socks5HandshakeAndUdpAssociate(proxy, timeoutMs)
    ctlSocket = res.ctlSocket
    const handshakeMs = Date.now() - t0

    if (!probeHost) {
      return {
        ok: true,
        udpVerified: true,
        status: 'UDP_ASSOC_OK',
        pingMs: handshakeMs,
        handshakeMs,
        relayIp: res.relayIp,
        relayPort: res.relayPort
      }
    }

    const targetIp = await resolveIpv4(probeHost)
    const header = buildSocks5UdpIpv4Header(targetIp, probePort)
    const pingPkt = Buffer.allocUnsafe(1 + 8 + RAKNET_OFFLINE_MAGIC.length + 8)
    pingPkt[0] = 0x01 // ID_UNCONNECTED_PING
    pingPkt.writeBigInt64BE(BigInt(Date.now()), 1)
    RAKNET_OFFLINE_MAGIC.copy(pingPkt, 9)
    pingPkt.writeBigInt64BE(0x1337beef01020304n, 25)

    udpSock = dgram.createSocket('udp4')
    await new Promise((resolve, reject) => {
      udpSock.once('error', reject)
      udpSock.bind(0, '0.0.0.0', () => {
        udpSock.off('error', reject)
        resolve()
      })
    })

    const sendAt = Date.now()
    const raknetPong = await new Promise((resolve) => {
      const timer = setTimeout(() => resolve(null), 2500)
      udpSock.on('message', (msg) => {
        const inner = unwrapSocks5UdpPacket(msg)
        if (inner && inner.length > 0 && inner[0] === 0x1c) {
          clearTimeout(timer)
          resolve({ rttMs: Date.now() - sendAt, bytes: inner.length })
        }
      })
      const wrapped = Buffer.concat([header, pingPkt])
      udpSock.send(wrapped, res.relayPort, res.relayIp)
    })

    if (raknetPong) {
      return {
        ok: true,
        udpVerified: true,
        status: 'RAKNET_UDP_OK',
        pingMs: raknetPong.rttMs,
        handshakeMs,
        relayIp: res.relayIp,
        relayPort: res.relayPort
      }
    }

    return {
      ok: true,
      udpVerified: false,
      status: 'ASSOC_OK_NO_PONG',
      pingMs: handshakeMs,
      handshakeMs,
      relayIp: res.relayIp,
      relayPort: res.relayPort
    }
  } catch (err) {
    return {
      ok: false,
      udpVerified: false,
      status: 'ERROR',
      pingMs: -1,
      error: err.message || String(err)
    }
  } finally {
    try { udpSock?.close() } catch (_) {}
    try { ctlSocket?.destroy() } catch (_) {}
  }
}

class ProxyPool {
  constructor (filePath = PROXIES_PATH) {
    this.filePath = filePath
    this.proxies = []
    this._load()
  }

  _load () {
    try {
      const raw = JSON.parse(fs.readFileSync(this.filePath, 'utf8'))
      if (Array.isArray(raw?.proxies)) {
        this.proxies = raw.proxies
      }
    } catch (_) {
      this.proxies = []
    }
  }

  _save () {
    try {
      fs.mkdirSync(path.dirname(this.filePath), { recursive: true })
      fs.writeFileSync(this.filePath, JSON.stringify({ updatedAt: Date.now(), proxies: this.proxies }, null, 2))
    } catch (err) {
      console.error('[ProxyPool] Gagal simpan:', err.message)
    }
  }

  list (activeBots = []) {
    const counts = new Map()
    for (const b of activeBots) {
      const pid = b?.config?.proxyId || b?.proxyId
      if (pid) counts.set(pid, (counts.get(pid) || 0) + 1)
    }
    return this.proxies.map(p => ({
      ...p,
      assignedCount: counts.get(p.id) || 0
    }))
  }

  get (id) {
    if (!id) return null
    return this.proxies.find(p => p.id === id) || null
  }

  add (specOrObj) {
    const parsed = typeof specOrObj === 'string'
      ? parseProxySpec(specOrObj)
      : {
          host: String(specOrObj.host || '').trim(),
          port: Number(specOrObj.port),
          username: String(specOrObj.username || '').trim(),
          password: String(specOrObj.password || '').trim()
        }

    if (!parsed.host || !Number.isInteger(parsed.port) || parsed.port < 1 || parsed.port > 65535) {
      throw new Error('Host atau port proxy tidak valid')
    }

    const existing = this.proxies.find(
      p => p.host === parsed.host && p.port === parsed.port && p.username === parsed.username
    )
    if (existing) {
      if (parsed.password) existing.password = parsed.password
      this._save()
      return existing
    }

    const entry = {
      id: 'px_' + crypto.randomBytes(5).toString('hex'),
      host: parsed.host,
      port: parsed.port,
      username: parsed.username || '',
      password: parsed.password || '',
      enabled: true,
      status: 'Untested',
      pingMs: -1,
      udpVerified: false,
      lastError: null,
      lastTestedAt: null
    }
    this.proxies.push(entry)
    this._save()
    return entry
  }

  addBulk (multilineText) {
    const lines = String(multilineText || '')
      .split(/[\r\n,;]+/)
      .map(l => l.trim())
      .filter(Boolean)
    const added = []
    const errors = []
    for (const line of lines) {
      try {
        added.push(this.add(line))
      } catch (err) {
        errors.push({ line, error: err.message })
      }
    }
    return { addedCount: added.length, added, errors }
  }

  remove (id) {
    const before = this.proxies.length
    this.proxies = this.proxies.filter(p => p.id !== id)
    if (this.proxies.length !== before) {
      this._save()
      return true
    }
    return false
  }

  removeDead () {
    const before = this.proxies.length
    this.proxies = this.proxies.filter(p => p.status !== 'ERROR')
    const removed = before - this.proxies.length
    if (removed > 0) this._save()
    return removed
  }

  async test (id, probeOpts = {}) {
    const p = this.get(id)
    if (!p) throw new Error('Proxy tidak ditemukan')
    p.status = 'Testing...'
    const result = await testSocks5UdpProxy(p, probeOpts)
    p.lastTestedAt = Date.now()
    p.pingMs = result.pingMs
    p.udpVerified = !!result.udpVerified
    p.status = result.status
    p.lastError = result.error || null
    this._save()
    return { ...p }
  }

  async testAll (probeOpts = {}) {
    const results = []
    for (const p of this.proxies) {
      results.push(await this.test(p.id, probeOpts))
    }
    return results
  }

  /**
   * Pilih proxy yang paling sedikit bebannya dan tidak error, dengan batas maxPerIp.
   */
  pickLeastLoaded (activeBots = [], maxPerIp = 2) {
    const counts = new Map()
    for (const b of activeBots) {
      const pid = b?.config?.proxyId || b?.proxyId
      if (pid) counts.set(pid, (counts.get(pid) || 0) + 1)
    }
    const candidates = this.proxies
      .filter(p => p.enabled !== false && p.status !== 'ERROR')
      .map(p => ({ p, load: counts.get(p.id) || 0 }))
      .filter(x => x.load < maxPerIp)
      .sort((a, b) => {
        if (a.load !== b.load) return a.load - b.load
        const pa = a.p.pingMs >= 0 ? a.p.pingMs : 9999
        const pb = b.p.pingMs >= 0 ? b.p.pingMs : 9999
        return pa - pb
      })
    return candidates.length ? candidates[0].p : null
  }
}

module.exports = {
  parseProxySpec,
  resolveIpv4,
  socks5HandshakeAndUdpAssociate,
  buildSocks5UdpIpv4Header,
  unwrapSocks5UdpPacket,
  Socks5UdpRelay,
  testSocks5UdpProxy,
  ProxyPool
}
