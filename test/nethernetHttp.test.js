const test = require('node:test')
const assert = require('node:assert/strict')
const dgram = require('node:dgram')
const http = require('node:http')
const { EventEmitter } = require('node:events')
const { SignalStructure, SignalType } = require('nethernet')

const {
  DEFAULT_ICE_SERVERS,
  isNetherNetJoinMetadata,
  probeNethernetHttp,
  probeUdpRaknetPing,
  detectServerTransport,
  deriveNetherNetNetworkId,
  resolveNetherNetVersion,
  stripIdentityFromSdp,
  attachNethernetHttpSignaling
} = require('../lib/nethernetHttp')

test('isNetherNetJoinMetadata distinguishes NetherNet vs plain REST MOTD JSON', () => {
  assert.equal(isNetherNetJoinMetadata(null), false)
  assert.equal(isNetherNetJoinMetadata([]), false)
  assert.equal(isNetherNetJoinMetadata({ name: 'Hive', protocol: 944, version: '1.26.14.1' }), false)
  assert.equal(isNetherNetJoinMetadata({ transportLayer: 2 }), true)
  assert.equal(isNetherNetJoinMetadata({ nonce: '2f839aa7284dcb8e' }), true)
  assert.equal(isNetherNetJoinMetadata({ connection: 4, protocol: 2225 }), true)
})

test('probeNethernetHttp parses valid GET /v1/join server metadata and rejects non-NetherNet JSON', async (t) => {
  let mode = 'nethernet'
  const srv = http.createServer((req, res) => {
    if (req.url === '/v1/join' && req.method === 'GET') {
      if (mode === 'nethernet') {
        res.writeHead(200, { 'content-type': 'application/json' })
        res.end(JSON.stringify({
          dataVersion: 7,
          name: 'MINESIVE',
          protocol: 2225,
          version: '26.60',
          nonce: 'df98d16f6dbdb92c',
          transportLayer: 2,
          connection: 4
        }))
        return
      }
      if (mode === 'plainJson') {
        res.writeHead(200, { 'content-type': 'application/json' })
        res.end(JSON.stringify({ name: 'SomeServer', protocol: 944 }))
        return
      }
      res.writeHead(426)
      res.end()
      return
    }
    res.writeHead(404)
    res.end()
  })

  await new Promise((resolve) => srv.listen(0, '127.0.0.1', resolve))
  t.after(() => srv.close())
  const { port } = srv.address()

  const okRes = await probeNethernetHttp({ host: '127.0.0.1', ip: '127.0.0.1', port, timeoutMs: 1000 })
  assert.equal(okRes.supported, true)
  assert.equal(okRes.scheme, 'http')
  assert.equal(okRes.baseUrl, `http://127.0.0.1:${port}`)
  assert.equal(okRes.info.nonce, 'df98d16f6dbdb92c')

  mode = 'plainJson'
  const nonNn = await probeNethernetHttp({ host: '127.0.0.1', ip: '127.0.0.1', port, timeoutMs: 1000 })
  assert.equal(nonNn.supported, false)
  assert.equal(nonNn.reason, 'non_nethernet_json')

  mode = 'upgrade'
  const http426 = await probeNethernetHttp({ host: '127.0.0.1', ip: '127.0.0.1', port, timeoutMs: 1000 })
  assert.equal(http426.supported, false)
  assert.equal(http426.reason, 'http_426')
})

test('probeUdpRaknetPing resolves ok on 0x1c UnconnectedPong and times out cleanly otherwise', async (t) => {
  const udp = dgram.createSocket('udp4')
  await new Promise((resolve) => udp.bind(0, '127.0.0.1', resolve))
  t.after(() => { try { udp.close() } catch (_) {} })
  const { port } = udp.address()

  udp.on('message', (msg, rinfo) => {
    if (msg[0] !== 0x01) return
    const motdBuf = Buffer.from('MCPE;Test;2225;26.60;', 'utf8')
    const pong = Buffer.alloc(35 + motdBuf.length)
    pong[0] = 0x1c
    pong.writeUInt16BE(motdBuf.length, 33)
    motdBuf.copy(pong, 35)
    udp.send(pong, rinfo.port, rinfo.address)
  })

  const pongRes = await probeUdpRaknetPing('127.0.0.1', port, { timeoutMs: 600 })
  assert.equal(pongRes.ok, true)
  assert.match(pongRes.motd, /^MCPE;Test;/)

  const unused = dgram.createSocket('udp4')
  await new Promise((resolve) => unused.bind(0, '127.0.0.1', resolve))
  t.after(() => { try { unused.close() } catch (_) {} })
  const silentPort = unused.address().port
  const miss = await probeUdpRaknetPing('127.0.0.1', silentPort, { timeoutMs: 120 })
  assert.equal(miss.ok, false)
  assert.equal(miss.reason, 'timeout')
})

test('detectServerTransport chooses raknet on UDP pong, nethernet on /v1/join when UDP silent, or respects explicit override', async () => {
  const rak = await detectServerTransport({
    host: 'example.com',
    ip: '1.2.3.4',
    port: 19132,
    udpProbeImpl: async () => ({ ok: true, rttMs: 42, motd: 'MCPE' }),
    httpProbeImpl: async () => ({ supported: true, baseUrl: 'http://1.2.3.4:19132', info: { nonce: 'abc' } })
  })
  assert.equal(rak.transport, 'raknet')
  assert.equal(rak.reason, 'raknet_pong')

  const nn = await detectServerTransport({
    host: 'minesive.com',
    ip: '216.163.186.22',
    port: 19132,
    udpProbeImpl: async () => ({ ok: false, reason: 'timeout' }),
    httpProbeImpl: async () => ({ supported: true, baseUrl: 'http://216.163.186.22:19132', info: { nonce: '1234', transportLayer: 2 } })
  })
  assert.equal(nn.transport, 'nethernet')
  assert.equal(nn.reason, 'http_v1_join')
  assert.equal(nn.nethernetProbe.info.nonce, '1234')

  const explicitRak = await detectServerTransport({ explicitTransport: 'raknet' })
  assert.equal(explicitRak.transport, 'raknet')
  assert.equal(explicitRak.reason, 'explicit')
})

test('resolveNetherNetVersion and deriveNetherNetNetworkId map Geyser metadata accurately', () => {
  const supported = { '1.26.60': 2225, '1.26.51': 2193, '1.21.130': 898 }
  assert.equal(resolveNetherNetVersion({ version: '26.60', protocol: 2225 }, '1.26.60', supported), '1.26.60')
  assert.equal(resolveNetherNetVersion({ version: '26.65', protocol: 2225 }, '', supported), '1.26.60')
  assert.equal(resolveNetherNetVersion({ version: '99.99', protocol: 9999 }, '1.26.51', supported), '1.26.51')
  assert.equal(resolveNetherNetVersion({ version: '99.99', protocol: 9999 }, 'unsupported', supported), undefined)

  assert.equal(deriveNetherNetNetworkId({ nonce: '0a' }), '10')
  assert.notEqual(deriveNetherNetNetworkId({ nonce: '0000' }), '0')
  assert.match(deriveNetherNetNetworkId({}), /^\d+$/)
})

test('stripIdentityFromSdp removes old a=identity lines cleanly', () => {
  const sdp = 'v=0\r\no=- 1 2 IN IP4 127.0.0.1\r\na=identity:oldtoken\r\nm=application 9 UDP/DTLS/SCTP'
  const stripped = stripIdentityFromSdp(sdp)
  assert.equal(stripped.includes('a=identity:'), false)
  assert.equal(stripped, 'v=0\r\no=- 1 2 IN IP4 127.0.0.1\r\nm=application 9 UDP/DTLS/SCTP')
})

test('attachNethernetHttpSignaling posts full-ICE offer SDP and feeds ConnectResponse back into nethernet', async (t) => {
  const posted = []
  const answerSdp = 'v=0\r\no=rtc 1 0 IN IP4 127.0.0.1\r\ns=-\r\nt=0 0\r\nm=application 18552 UDP/DTLS/SCTP webrtc-datachannel'

  const srv = http.createServer((req, res) => {
    const chunks = []
    req.on('data', (c) => chunks.push(c))
    req.on('end', () => {
      posted.push({ method: req.method, url: req.url, ct: req.headers['content-type'], body: Buffer.concat(chunks).toString('utf8') })
      res.writeHead(200, { 'content-type': 'application/sdp' })
      res.end(answerSdp)
    })
  })
  await new Promise((resolve) => srv.listen(0, '127.0.0.1', resolve))
  t.after(() => srv.close())
  const { port } = srv.address()

  const receivedSignals = []
  const errors = []
  const fakeRtc = {
    iceGatheringState: 'gathering',
    localDescription: { sdp: 'v=0\r\no=- 1 2 IN IP4 127.0.0.1\r\na=candidate:1 1 udp 1 127.0.0.1 9999 typ host' },
    onicegatheringstatechange: null
  }
  const fakeNn = {
    _closed: false,
    networkId: 987654321n,
    serverNetworkId: 987654321n,
    rtcConnection: fakeRtc,
    identity: null,
    credentials: [],
    signalHandler: null,
    handleSignal (sig) { receivedSignals.push(sig) }
  }
  const fakeClient = Object.assign(new EventEmitter(), {
    _closed: false,
    connection: { nethernet: fakeNn },
    onConnectionError (err) { errors.push(err) }
  })

  const handle = attachNethernetHttpSignaling(fakeClient, {
    baseUrl: `http://127.0.0.1:${port}`,
    iceGatherTimeoutMs: 500,
    postTimeoutMs: 2000
  })
  t.after(() => handle.abort())

  assert.equal(fakeNn.credentials.length, DEFAULT_ICE_SERVERS.length)

  // CandidateAdd should be ignored in Full-ICE HTTP mode.
  await fakeNn.signalHandler(new SignalStructure(SignalType.CandidateAdd, 42n, 'candidate:ignored', 987654321n))
  assert.equal(posted.length, 0)

  const pendingPost = fakeNn.signalHandler(new SignalStructure(SignalType.ConnectRequest, 42n, 'v=0\r\nearly', 987654321n))
  setTimeout(() => {
    fakeRtc.iceGatheringState = 'complete'
    fakeRtc.onicegatheringstatechange?.()
  }, 20)
  await pendingPost

  assert.equal(errors.length, 0)
  assert.equal(posted.length, 1)
  assert.equal(posted[0].method, 'POST')
  assert.equal(posted[0].url, '/v1/join/987654321')
  assert.equal(posted[0].ct, 'application/sdp')
  assert.match(posted[0].body, /a=candidate:1 1 udp/)

  assert.equal(receivedSignals.length, 1)
  assert.equal(receivedSignals[0].type, SignalType.ConnectResponse)
  assert.equal(receivedSignals[0].connectionId, 42n)
  assert.equal(receivedSignals[0].data, answerSdp)
})

test('attachNethernetHttpSignaling surfaces HTTP 401/500 errors to client.onConnectionError', async (t) => {
  const srv = http.createServer((req, res) => {
    res.writeHead(401, { 'content-type': 'text/plain' })
    res.end('Unauthorized identity')
  })
  await new Promise((resolve) => srv.listen(0, '127.0.0.1', resolve))
  t.after(() => srv.close())
  const { port } = srv.address()

  const errors = []
  const fakeNn = {
    _closed: false,
    networkId: 123n,
    serverNetworkId: 123n,
    rtcConnection: { iceGatheringState: 'complete', localDescription: { sdp: 'v=0\r\n' } },
    handleSignal () {}
  }
  const fakeClient = {
    _closed: false,
    connection: { nethernet: fakeNn },
    onConnectionError (err) { errors.push(err) }
  }

  attachNethernetHttpSignaling(fakeClient, { baseUrl: `http://127.0.0.1:${port}`, postTimeoutMs: 2000 })
  await fakeNn.signalHandler(new SignalStructure(SignalType.ConnectRequest, 7n, 'v=0\r\n', 123n))

  assert.equal(errors.length, 1)
  assert.match(errors[0].message, /NetherNet HTTP 401: Unauthorized identity/)
})
