'use strict'

const { describe, it } = require('node:test')
const assert = require('node:assert/strict')
const dns = require('dns')
const fs = require('fs')
const net = require('net')
const os = require('os')
const path = require('path')

const {
  isAuthHost,
  isRetryableFetchError,
  formatFetchError,
  resolveAuthFolder,
  computeReconnectPolicy,
  installJsRaknetSafetyPatch,
  installAuthNetworkResilience
} = require('../lib/netResilience')

describe('netResilience', () => {
  it('detects Xbox/PlayFab/Minecraft auth hosts accurately', () => {
    assert.equal(isAuthHost('https://20ca2.playfabapi.com/Client/LoginWithXbox'), true)
    assert.equal(isAuthHost('https://authorization.franchise.minecraft-services.net/api/v1.0/session/start'), true)
    assert.equal(isAuthHost('https://multiplayer.minecraft.net/authentication'), true)
    assert.equal(isAuthHost('https://sisu.xboxlive.com/authorize'), true)
    assert.equal(isAuthHost('https://example.com/api'), false)
    assert.equal(isAuthHost('not-a-url'), false)
  })

  it('extracts detailed cause when fetch terminates', () => {
    const err = new TypeError('terminated', {
      cause: Object.assign(new Error('Client network socket disconnected before secure TLS connection was established'), {
        code: 'ECONNRESET'
      })
    })
    assert.equal(isRetryableFetchError(err, null), true)
    const msg = formatFetchError(err)
    assert.match(msg, /terminated/)
    assert.match(msg, /ECONNRESET/)
  })

  it('retries transient terminated auth fetch errors and leaves non-auth URLs untouched', async () => {
    let authCalls = 0
    let otherCalls = 0
    const fakeFetch = async (url) => {
      if (url.includes('playfabapi.com')) {
        authCalls++
        if (authCalls < 3) {
          throw new TypeError('terminated', { cause: { code: 'ECONNRESET', message: 'socket reset' } })
        }
        return { ok: true, status: 200 }
      }
      otherCalls++
      throw new TypeError('terminated')
    }

    const wrapped = installAuthNetworkResilience({ fetchImpl: fakeFetch, maxRetries: 3, retryBaseMs: 5, timeoutMs: 2000 })
    const res = await wrapped('https://20ca2.playfabapi.com/Client/LoginWithXbox', { method: 'POST', body: '{}' })
    assert.equal(res.status, 200)
    assert.equal(authCalls, 3)

    await assert.rejects(() => wrapped('https://example.com/ping'), /terminated/)
    assert.equal(otherCalls, 1)

    assert.equal(dns.getDefaultResultOrder(), 'ipv4first')
    assert.equal(net.getDefaultAutoSelectFamily(), false)
  })

  it('injects Accept-Encoding: identity on auth hosts and retries Z_DATA_ERROR', async () => {
    let seenAuthAe = null
    let seenOtherHeaders = null
    let attempts = 0
    const zErr = new TypeError('terminated', {
      cause: Object.assign(new Error('incorrect header check'), { code: 'Z_DATA_ERROR' })
    })
    assert.equal(isRetryableFetchError(zErr, null), true)

    const fakeFetch = async (url, init) => {
      if (url.includes('playfabapi.com')) {
        attempts++
        seenAuthAe = init?.headers?.['Accept-Encoding'] || init?.headers?.['accept-encoding']
        if (attempts === 1) throw zErr
        return { ok: true, status: 200 }
      }
      seenOtherHeaders = init?.headers
      return { ok: true, status: 200 }
    }

    const wrapped = installAuthNetworkResilience({ fetchImpl: fakeFetch, maxRetries: 2, retryBaseMs: 5, timeoutMs: 2000 })
    const res = await wrapped('https://20ca2.playfabapi.com/Client/LoginWithXbox', {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: '{}'
    })
    assert.equal(res.status, 200)
    assert.equal(attempts, 2)
    assert.equal(seenAuthAe, 'identity')

    await wrapped('https://example.com/api', { method: 'GET', headers: { 'X-Test': '1' } })
    assert.deepEqual(seenOtherHeaders, { 'X-Test': '1' })
  })

  it('resolves populated case-insensitive auth folders instead of empty {} folders', () => {
    const tmpBase = fs.mkdtempSync(path.join(os.tmpdir(), 'isanc-auth-test-'))
    try {
      const upperDir = path.join(tmpBase, 'Isan3')
      const lowerDir = path.join(tmpBase, 'isan3')
      fs.mkdirSync(upperDir)
      fs.mkdirSync(lowerDir)
      fs.writeFileSync(path.join(upperDir, 'abc_xbl-cache.json'), JSON.stringify({ token: 'valid-token-data' }))
      fs.writeFileSync(path.join(lowerDir, 'def_xbl-cache.json'), '{}')

      assert.equal(resolveAuthFolder('isan3', tmpBase), upperDir)
      assert.equal(resolveAuthFolder('ISAN3', tmpBase), upperDir)
      assert.equal(resolveAuthFolder('NewUser', tmpBase), path.join(tmpBase, 'NewUser'))
    } finally {
      fs.rmSync(tmpBase, { recursive: true, force: true })
    }
  })

  it('applies exponential backoff pre-spawn and stops auto-reconnect after 8 failures or ban', () => {
    const p1 = computeReconnectPolicy({ reasonStr: 'terminated', aliveMs: 0, consecutiveDisconnects: 1, baseDelayMs: 10000 })
    const p3 = computeReconnectPolicy({ reasonStr: 'terminated', aliveMs: 0, consecutiveDisconnects: 3, baseDelayMs: 10000 })
    const p8 = computeReconnectPolicy({ reasonStr: 'terminated', aliveMs: 0, consecutiveDisconnects: 8, baseDelayMs: 10000 })
    const pBan = computeReconnectPolicy({ reasonStr: 'You are permanently banned', aliveMs: 0, consecutiveDisconnects: 1, baseDelayMs: 10000 })

    assert.equal(p1.shouldReconnect, true)
    assert.equal(p1.delayMs, 15000)
    assert.equal(p3.shouldReconnect, true)
    assert.equal(p3.delayMs, 60000)
    assert.equal(p8.shouldReconnect, false)
    assert.equal(p8.stopReason, 'too_many_prespawn_failures')
    assert.equal(pBan.shouldReconnect, false)
    assert.equal(pBan.stopReason, 'banned')
  })

  it('patches jsp-raknet safely so closing mid-connect never throws ERR_SOCKET_DGRAM_NOT_RUNNING', async () => {
    assert.equal(installJsRaknetSafetyPatch(), true)
    const { Client: JsRakClient } = require('jsp-raknet')
    const client = new JsRakClient('127.0.0.1', 19199)
    const connPromise = client.connect()
    await new Promise((r) => setTimeout(r, 40))
    client.close('test abort')
    client.close('duplicate close')
    assert.doesNotThrow(() => client.sendBuffer(Buffer.from([0x01])))
    await connPromise
    await new Promise((r) => setTimeout(r, 150))
  })

  it('drains more than 4 queued datagrams per update tick on jsp-raknet Connection', () => {
    assert.equal(installJsRaknetSafetyPatch(), true)
    const { Connection } = require('jsp-raknet/js/Connection')
    const dummyListener = { sendBuffer: () => {} }
    const conn = new Connection(dummyListener, 1400, { address: '127.0.0.1', port: 19132 })
    conn.running = false
    for (let i = 0; i < 20; i++) {
      // Invalid header bit (0x00) cleanly hits receiveOnline's early return without needing full datagram decode
      conn.recieve(Buffer.from([0x00]))
    }
    assert.equal(conn.recvQueue.length, 20)
    conn.update(Date.now())
    assert.equal(conn.recvQueue.length, 0)
  })

  it('delivers split ReliableOrdered packets strictly by orderIndex even when later orderIndex has lower messageIndex', () => {
    assert.equal(installJsRaknetSafetyPatch(), true)
    const { EventEmitter } = require('node:events')
    const { Connection } = require('jsp-raknet/js/Connection')
    const epMod = require('jsp-raknet/js/protocol/EncapsulatedPacket')
    const EncapsulatedPacket = epMod?.default || epMod
    const Reliability = require('jsp-raknet/js/protocol/reliability')

    const delivered = []
    const listener = Object.assign(new EventEmitter(), { sendBuffer: () => {}, client: true })
    listener.on('encapsulated', (pak) => delivered.push(pak.buffer.toString('latin1')))

    const conn = new Connection(listener, 1400, { address: '127.0.0.1', port: 19132 })
    conn.state = 1 // Connected

    const mkSplit = (mi, oi, splitID, splitIndex, splitCount, text) => {
      const p = new EncapsulatedPacket()
      p.reliability = Reliability.ReliableOrdered
      p.messageIndex = mi
      p.orderIndex = oi
      p.orderChannel = 0
      p.split = true
      p.splitID = splitID
      p.splitIndex = splitIndex
      p.splitCount = splitCount
      p.buffer = Buffer.from(text, 'latin1')
      return p
    }

    // oi=1 arrives first (splitID=15, lower messageIndex 0..1) BEFORE oi=0 (splitID=14, messageIndex 2..3)
    conn.recievePacket(mkSplit(0, 1, 15, 0, 2, '\xfeSECOND-A'))
    conn.recievePacket(mkSplit(1, 1, 15, 1, 2, '_SECOND-B'))
    assert.deepEqual(delivered, []) // Held because oi=0 has not completed yet

    // Unreliable packet (ConnectedPong-like) bypasses ordering gate immediately
    const unrel = new EncapsulatedPacket()
    unrel.reliability = Reliability.Unreliable
    unrel.buffer = Buffer.from([0xfe, 0x4f, 0x4b])
    conn.recievePacket(unrel)
    assert.equal(delivered.length, 1)

    // Duplicate messageIndex fragment is ignored safely
    conn.recievePacket(mkSplit(1, 1, 15, 1, 2, '_SECOND-B'))

    // Now oi=0 arrives (out-of-order fragments 1 then 0, mi=3 then 2)
    conn.recievePacket(mkSplit(3, 0, 14, 1, 2, '_FIRST-B'))
    assert.equal(delivered.length, 1)
    conn.recievePacket(mkSplit(2, 0, 14, 0, 2, '\xfeFIRST-A'))

    assert.deepEqual(delivered, [
      '\xfeOK',
      '\xfeFIRST-A_FIRST-B',
      '\xfeSECOND-A_SECOND-B'
    ])
  })

  it('emits clear error immediately on RakNet 0x17 ConnectionBanned and retries stale NACKs', () => {
    assert.equal(installJsRaknetSafetyPatch(), true)
    const { Client: JsRakClient } = require('jsp-raknet')
    const { Connection } = require('jsp-raknet/js/Connection')

    const c = new JsRakClient('127.0.0.1', 19198)
    let errMsg = ''
    c.on('error', (e) => { errMsg = e.message })
    c.handle(Buffer.from([0x17, 0x00]), { address: '127.0.0.1', port: 19198 })
    c.close()
    assert.match(errMsg, /ConnectionBanned \(0x17\)/)

    const conn = new Connection({ sendBuffer: () => {} }, 1400, { address: '127.0.0.1', port: 19132 })
    conn.running = false
    conn.receiveWindow.newest = 5
    conn.nacking.add(2)
    conn.update(Date.now())
    assert.equal(conn.nacking.has(2), true)
    assert.equal(conn._nackRetries.get(2), 1)
    assert.equal(conn.nackQueue.size, 0)
  })

  it('resends unACKed outbound datagrams on timeout and expires them after max retries', () => {
    assert.equal(installJsRaknetSafetyPatch(), true)
    const { Connection } = require('jsp-raknet/js/Connection')

    let resentCount = 0
    const conn = new Connection({ sendBuffer: () => { resentCount++ } }, 1400, { address: '127.0.0.1', port: 19132 })
    conn.running = true
    conn.state = 1
    conn.lastUpdate = Date.now() + 5000

    conn.recoveryList.set(7, { buffer: Buffer.from([0x84, 0x07]), _sentAt: 1000, _firstSentAt: 1000, _resends: 0 })
    conn.update(1400) // >= 350ms -> resend #1
    assert.equal(resentCount, 1)
    assert.equal(conn.recoveryList.get(7)._resends, 1)

    conn.recoveryList.get(7)._resends = 6
    conn.recoveryList.get(7)._sentAt = 1500
    conn.update(2000) // >= 6 resends -> pruned to prevent unbounded memory leak
    assert.equal(conn.recoveryList.has(7), false)
  })
})
