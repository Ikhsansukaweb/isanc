'use strict'

const assert = require('assert')
const net = require('net')
const dgram = require('dgram')
const fs = require('fs')
const os = require('os')
const path = require('path')
const {
  parseProxySpec,
  Socks5UdpRelay,
  testSocks5UdpProxy,
  ProxyPool
} = require('../lib/socks5Udp')

const RAKNET_MAGIC = Buffer.from([
  0x00, 0xff, 0xff, 0x00, 0xfe, 0xfe, 0xfe, 0xfe,
  0xfd, 0xfd, 0xfd, 0xfd, 0x12, 0x34, 0x56, 0x78
])

async function startMockRaknetTarget () {
  const sock = dgram.createSocket('udp4')
  sock.on('message', (msg, rinfo) => {
    if (msg[0] === 0x01) {
      const pong = Buffer.concat([
        Buffer.from([0x1c]),
        msg.subarray(1, 9),
        Buffer.alloc(8),
        RAKNET_MAGIC,
        Buffer.from('MCPE;DonutMock;944;1.26.60;1;100;0;Mock;Survival;')
      ])
      sock.send(pong, rinfo.port, rinfo.address)
    } else {
      sock.send(Buffer.concat([Buffer.from('ECHO:'), msg]), rinfo.port, rinfo.address)
    }
  })
  await new Promise(r => sock.bind(0, '127.0.0.1', r))
  return { sock, port: sock.address().port }
}

async function startMockSocks5Server ({ reqUser = 'ikhsan', reqPass = 'secret123' } = {}) {
  const relayUdp = dgram.createSocket('udp4')
  let clientUdpAddr = null
  relayUdp.on('message', (pkt, rinfo) => {
    // Cek packet datang dari client localhost vs target localhost
    if (pkt.length >= 10 && pkt[0] === 0 && pkt[1] === 0 && pkt[2] === 0 && pkt[3] === 1) {
      clientUdpAddr = { address: rinfo.address, port: rinfo.port }
      const dstIp = `${pkt[4]}.${pkt[5]}.${pkt[6]}.${pkt[7]}`
      const dstPort = pkt.readUInt16BE(8)
      const payload = pkt.subarray(10)
      relayUdp.send(payload, dstPort, dstIp)
    } else if (clientUdpAddr) {
      // Bungkus balasan target ke client pakai header SOCKS5 UDP IPv4
      const ipParts = rinfo.address.split('.').map(Number)
      const hdr = Buffer.from([0, 0, 0, 1, ipParts[0], ipParts[1], ipParts[2], ipParts[3], (rinfo.port >> 8) & 0xff, rinfo.port & 0xff])
      relayUdp.send(Buffer.concat([hdr, pkt]), clientUdpAddr.port, clientUdpAddr.address)
    }
  })
  await new Promise(r => relayUdp.bind(0, '127.0.0.1', r))
  const relayPort = relayUdp.address().port

  const tcp = net.createServer((socket) => {
    let stage = 'greeting'
    let buf = Buffer.alloc(0)
    socket.on('data', (chunk) => {
      buf = Buffer.concat([buf, chunk])
      while (true) {
        if (stage === 'greeting') {
          if (buf.length < 2) return
          const nMethods = buf[1]
          if (buf.length < 2 + nMethods) return
          const methods = buf.subarray(2, 2 + nMethods)
          buf = buf.subarray(2 + nMethods)
          if (methods.includes(0x02)) {
            socket.write(Buffer.from([0x05, 0x02]))
            stage = 'auth'
          } else {
            socket.write(Buffer.from([0x05, 0xff]))
            socket.end()
            return
          }
        } else if (stage === 'auth') {
          if (buf.length < 2) return
          const ulen = buf[1]
          if (buf.length < 3 + ulen) return
          const plen = buf[2 + ulen]
          if (buf.length < 3 + ulen + plen) return
          const u = buf.subarray(2, 2 + ulen).toString('utf8')
          const p = buf.subarray(3 + ulen, 3 + ulen + plen).toString('utf8')
          buf = buf.subarray(3 + ulen + plen)
          if (u === reqUser && p === reqPass) {
            socket.write(Buffer.from([0x01, 0x00]))
            stage = 'request'
          } else {
            socket.write(Buffer.from([0x01, 0x01]))
            socket.end()
            return
          }
        } else if (stage === 'request') {
          if (buf.length < 10) return
          const cmd = buf[1]
          buf = buf.subarray(10)
          if (cmd === 0x03) {
            const rep = Buffer.from([0x05, 0x00, 0x00, 0x01, 127, 0, 0, 1, (relayPort >> 8) & 0xff, relayPort & 0xff])
            socket.write(rep)
            stage = 'done'
          } else {
            socket.write(Buffer.from([0x05, 0x07, 0x00, 0x01, 0, 0, 0, 0, 0, 0]))
            socket.end()
            return
          }
        } else {
          return
        }
      }
    })
  })
  await new Promise(r => tcp.listen(0, '127.0.0.1', r))
  return {
    tcp,
    relayUdp,
    port: tcp.address().port,
    close: () => {
      try { tcp.close() } catch (_) {}
      try { relayUdp.close() } catch (_) {}
    }
  }
}

async function run () {
  // 1. Parser specs
  assert.deepStrictEqual(parseProxySpec('1.2.3.4:1080'), { host: '1.2.3.4', port: 1080, username: '', password: '' })
  assert.deepStrictEqual(parseProxySpec('1.2.3.4:1080:ali:pass'), { host: '1.2.3.4', port: 1080, username: 'ali', password: 'pass' })
  assert.deepStrictEqual(parseProxySpec('socks5://ali:p:w@5.6.7.8:9050'), { host: '5.6.7.8', port: 9050, username: 'ali', password: 'p:w' })
  assert.throws(() => parseProxySpec('badformat'))

  // 2. Live local SOCKS5 UDP + RakNet Pong probe
  const target = await startMockRaknetTarget()
  const mockProxy = await startMockSocks5Server({ reqUser: 'ikhsan', reqPass: 'secret123' })

  try {
    const okRes = await testSocks5UdpProxy(
      { host: '127.0.0.1', port: mockProxy.port, username: 'ikhsan', password: 'secret123' },
      { probeHost: '127.0.0.1', probePort: target.port }
    )
    assert.strictEqual(okRes.ok, true)
    assert.strictEqual(okRes.udpVerified, true)
    assert.strictEqual(okRes.status, 'RAKNET_UDP_OK')

    const badAuth = await testSocks5UdpProxy(
      { host: '127.0.0.1', port: mockProxy.port, username: 'ikhsan', password: 'wrong' },
      { probeHost: '127.0.0.1', probePort: target.port }
    )
    assert.strictEqual(badAuth.ok, false)
    assert.strictEqual(badAuth.status, 'ERROR')

    // 3. Full Socks5UdpRelay round-trip
    const relay = new Socks5UdpRelay(
      { host: '127.0.0.1', port: mockProxy.port, username: 'ikhsan', password: 'secret123' },
      '127.0.0.1',
      target.port
    )
    const localPort = await relay.start()
    assert(localPort > 0)

    const clientSock = dgram.createSocket('udp4')
    await new Promise(r => clientSock.bind(0, '127.0.0.1', r))
    const reply = await new Promise((resolve, reject) => {
      const t = setTimeout(() => reject(new Error('UDP relay echo timeout')), 2000)
      clientSock.once('message', (msg) => {
        clearTimeout(t)
        resolve(msg.toString('utf8'))
      })
      clientSock.send(Buffer.from('HELLO_BEDROCK'), localPort, '127.0.0.1')
    })
    assert.strictEqual(reply, 'ECHO:HELLO_BEDROCK')
    assert.strictEqual(relay.stats.txPackets, 1)
    assert.strictEqual(relay.stats.rxPackets, 1)
    clientSock.close()
    relay.close()

    // 4. ProxyPool persistence + least-loaded pick
    const tmpFile = path.join(os.tmpdir(), `isanc_px_test_${Date.now()}.json`)
    const pool = new ProxyPool(tmpFile)
    const p1 = pool.add(`127.0.0.1:${mockProxy.port}:ikhsan:secret123`)
    const p2 = pool.add('127.0.0.2:1080')
    await pool.test(p1.id, { probeHost: '127.0.0.1', probePort: target.port })
    assert.strictEqual(pool.get(p1.id).status, 'RAKNET_UDP_OK')
    const picked = pool.pickLeastLoaded([{ config: { proxyId: p2.id } }, { config: { proxyId: p2.id } }], 2)
    assert.strictEqual(picked.id, p1.id)
    fs.unlinkSync(tmpFile)
    console.log('TEST_SOCKS5_UDP_OK')
  } finally {
    mockProxy.close()
    target.sock.close()
  }
}

run().catch(err => {
  console.error(err)
  process.exit(1)
})
