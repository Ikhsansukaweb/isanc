use crate::transport::socks5_udp::{Socks5Config, Socks5UdpSocket};
use crate::transport::BedrockTransport;
use anyhow::{bail, Result};
use async_trait::async_trait;
use rand::Rng;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicI64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tokio::net::UdpSocket;
use tokio::sync::{mpsc, Mutex, Notify};
use tokio::time::timeout;

pub const RAKNET_MAGIC: [u8; 16] = [
    0x00, 0xff, 0xff, 0x00, 0xfe, 0xfe, 0xfe, 0xfe, 0xfd, 0xfd, 0xfd, 0xfd, 0x12, 0x34, 0x56, 0x78,
];

enum UdpBackend {
    Direct(UdpSocket, SocketAddr),
    Socks5(Socks5UdpSocket, SocketAddr),
}

impl UdpBackend {
    async fn send(&self, data: &[u8]) -> Result<()> {
        match self {
            UdpBackend::Direct(s, dst) => {
                s.send_to(data, dst).await?;
                Ok(())
            }
            UdpBackend::Socks5(s, dst) => s.send_to(*dst, data).await,
        }
    }

    async fn recv(&self, buf: &mut [u8]) -> Result<usize> {
        match self {
            UdpBackend::Direct(s, _) => {
                let (n, _) = s.recv_from(buf).await?;
                Ok(n)
            }
            UdpBackend::Socks5(s, _) => {
                let (n, _) = s.recv_from(buf).await?;
                Ok(n)
            }
        }
    }
}

fn now_ms_i64() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

fn put_u24_le(out: &mut Vec<u8>, v: u32) {
    out.push((v & 0xFF) as u8);
    out.push(((v >> 8) & 0xFF) as u8);
    out.push(((v >> 16) & 0xFF) as u8);
}

fn get_u24_le(b: &[u8]) -> u32 {
    (b[0] as u32) | ((b[1] as u32) << 8) | ((b[2] as u32) << 16)
}

fn put_raknet_addr(out: &mut Vec<u8>, addr: SocketAddr) {
    match addr.ip() {
        IpAddr::V4(v4) => {
            out.push(4);
            for oct in v4.octets() {
                out.push(!oct);
            }
            out.extend_from_slice(&addr.port().to_be_bytes());
        }
        IpAddr::V6(v6) => {
            out.push(6);
            out.extend_from_slice(&23u16.to_le_bytes()); // AF_INET6
            out.extend_from_slice(&addr.port().to_be_bytes());
            out.extend_from_slice(&0u32.to_be_bytes());
            out.extend_from_slice(&v6.octets());
            out.extend_from_slice(&0u32.to_be_bytes());
        }
    }
}

fn skip_raknet_addr(b: &[u8], off: usize) -> Option<usize> {
    if off >= b.len() { return None; }
    match b[off] {
        4 => Some(off + 7),
        6 => Some(off + 29),
        _ => None,
    }
}

/// Fast RakNet Unconnected Ping (0x01 -> 0x1c) probe for transport auto-detection.
pub async fn probe_raknet_ping(addr: SocketAddr, timeout_ms: u64) -> Option<String> {
    let bind = if addr.is_ipv6() { "[::]:0" } else { "0.0.0.0:0" };
    let sock = UdpSocket::bind(bind).await.ok()?;
    let mut ping = Vec::with_capacity(33);
    ping.push(0x01);
    ping.extend_from_slice(&now_ms_i64().to_be_bytes());
    ping.extend_from_slice(&RAKNET_MAGIC);
    let guid: u64 = rand::thread_rng().gen();
    ping.extend_from_slice(&guid.to_be_bytes());
    sock.send_to(&ping, addr).await.ok()?;

    let mut buf = [0u8; 1500];
    let res = timeout(Duration::from_millis(timeout_ms), sock.recv_from(&mut buf)).await.ok()?.ok()?;
    let n = res.0;
    if n < 35 || buf[0] != 0x1c {
        return None;
    }
    let slen = u16::from_be_bytes([buf[33], buf[34]]) as usize;
    let end = (35 + slen).min(n);
    Some(String::from_utf8_lossy(&buf[35..end]).to_string())
}

struct SendState {
    next_seq: u32,
    next_reliable: u32,
    next_order: u32,
    next_split_id: u16,
    mtu: usize,
    sent_cache: BTreeMap<u32, (Instant, Vec<u8>)>,
}

struct SplitEntry {
    count: usize,
    parts: HashMap<usize, Vec<u8>>,
    created: Instant,
}

pub struct RakNetTransport {
    tx_out: mpsc::Sender<Vec<u8>>,
    rx_in: Mutex<mpsc::Receiver<Vec<u8>>>,
    closed: Arc<AtomicBool>,
    close_notify: Arc<Notify>,
    last_rx_ms: Arc<AtomicI64>,
    rtt_ms_atomic: Arc<AtomicI32>,
    label_str: String,
}

impl RakNetTransport {
    pub async fn connect(addr: SocketAddr, socks5: Option<&Socks5Config>) -> Result<Self> {
        let backend = if let Some(sc) = socks5 {
            let s = Socks5UdpSocket::connect(sc, 5000).await?;
            Arc::new(UdpBackend::Socks5(s, addr))
        } else {
            let bind = if addr.is_ipv6() { "[::]:0" } else { "0.0.0.0:0" };
            let s = UdpSocket::bind(bind).await?;
            Arc::new(UdpBackend::Direct(s, addr))
        };

        let client_guid: u64 = rand::thread_rng().gen();
        let mut negotiated_mtu: u16 = 1400;
        let mut server_has_cookie = false;
        let mut cookie: u32 = 0;

        // 1) OpenConnectionRequest1 -> OpenConnectionReply1 (MTU negotiation 1492 -> 1400 -> 1200)
        let mut got_r1 = false;
        let mut buf = [0u8; 2048];
        for &mtu in &[1492u16, 1400u16, 1200u16] {
            let pad = (mtu as usize).saturating_sub(28 + 18);
            let mut req1 = Vec::with_capacity(18 + pad);
            req1.push(0x05);
            req1.extend_from_slice(&RAKNET_MAGIC);
            req1.push(11); // RakNet protocol version 11
            req1.resize(18 + pad, 0);

            for _ in 0..2 {
                backend.send(&req1).await?;
                if let Ok(Ok(n)) = timeout(Duration::from_millis(900), backend.recv(&mut buf)).await {
                    if n >= 28 && buf[0] == 0x06 {
                        server_has_cookie = buf[25] != 0;
                        if server_has_cookie && n >= 32 {
                            cookie = u32::from_be_bytes([buf[26], buf[27], buf[28], buf[29]]);
                            negotiated_mtu = u16::from_be_bytes([buf[30], buf[31]]);
                        } else {
                            negotiated_mtu = u16::from_be_bytes([buf[26], buf[27]]);
                        }
                        negotiated_mtu = negotiated_mtu.clamp(600, 1492);
                        got_r1 = true;
                        break;
                    }
                }
            }
            if got_r1 { break; }
        }
        if !got_r1 {
            bail!("RakNet OpenConnectionReply1 timeout ({})", addr);
        }

        // 2) OpenConnectionRequest2 -> OpenConnectionReply2
        let mut req2 = Vec::with_capacity(48);
        req2.push(0x07);
        req2.extend_from_slice(&RAKNET_MAGIC);
        if server_has_cookie {
            req2.extend_from_slice(&cookie.to_be_bytes());
            req2.push(0); // client wrote challenge = false
        }
        put_raknet_addr(&mut req2, addr);
        req2.extend_from_slice(&negotiated_mtu.to_be_bytes());
        req2.extend_from_slice(&client_guid.to_be_bytes());

        let mut got_r2 = false;
        for _ in 0..4 {
            backend.send(&req2).await?;
            if let Ok(Ok(n)) = timeout(Duration::from_millis(900), backend.recv(&mut buf)).await {
                if n >= 30 && buf[0] == 0x08 {
                    // Extract final MTU from end of Reply2
                    if let Some(after_addr) = skip_raknet_addr(&buf[..n], 25) {
                        if after_addr + 2 <= n {
                            let m2 = u16::from_be_bytes([buf[after_addr], buf[after_addr + 1]]);
                            if m2 >= 600 && m2 <= 1492 { negotiated_mtu = m2; }
                        }
                    }
                    got_r2 = true;
                    break;
                }
            }
        }
        if !got_r2 {
            bail!("RakNet OpenConnectionReply2 timeout ({})", addr);
        }

        let send_state = Arc::new(Mutex::new(SendState {
            next_seq: 0,
            next_reliable: 0,
            next_order: 0,
            next_split_id: 0,
            mtu: negotiated_mtu as usize,
            sent_cache: BTreeMap::new(),
        }));

        // 3) Send ConnectionRequest (0x09) reliably
        {
            let mut cr = Vec::with_capacity(18);
            cr.push(0x09);
            cr.extend_from_slice(&client_guid.to_be_bytes());
            cr.extend_from_slice(&now_ms_i64().to_be_bytes());
            cr.push(0); // use_security = false
            Self::send_reliable_frame(&backend, &send_state, &cr).await?;
        }

        // Wait for ConnectionRequestAccepted (0x10) -> send NewIncomingConnection (0x13)
        let (tx_in, rx_in) = mpsc::channel::<Vec<u8>>(512);
        let (tx_out, mut rx_out) = mpsc::channel::<Vec<u8>>(512);
        let closed = Arc::new(AtomicBool::new(false));
        let rtt_ms_atomic = Arc::new(AtomicI32::new(-1));
        let mut splits: HashMap<u16, SplitEntry> = HashMap::new();
        let mut accepted = false;
        let accept_deadline = Instant::now() + Duration::from_secs(6);

        while !accepted && Instant::now() < accept_deadline {
            let rem = accept_deadline.saturating_duration_since(Instant::now());
            let Ok(Ok(n)) = timeout(rem, backend.recv(&mut buf)).await else {
                break;
            };
            if n < 4 { continue; }
            let pid = buf[0];
            if (0x80..=0x8f).contains(&pid) {
                let seq = get_u24_le(&buf[1..4]);
                Self::send_ack(&backend, seq).await.ok();
                let frames = Self::parse_frameset(&buf[4..n], &mut splits);
                for f in frames {
                    if f.is_empty() { continue; }
                    match f[0] {
                        0x10 => {
                            // ConnectionRequestAccepted -> reply NewIncomingConnection (0x13)
                            let mut nic = Vec::with_capacity(128);
                            nic.push(0x13);
                            put_raknet_addr(&mut nic, addr);
                            let zero = SocketAddr::new(IpAddr::V4(Ipv4Addr::new(0, 0, 0, 0)), 0);
                            for _ in 0..20 {
                                put_raknet_addr(&mut nic, zero);
                            }
                            let req_time = if f.len() >= 16 {
                                i64::from_be_bytes(f[f.len() - 16..f.len() - 8].try_into().unwrap_or([0; 8]))
                            } else {
                                now_ms_i64()
                            };
                            nic.extend_from_slice(&req_time.to_be_bytes());
                            nic.extend_from_slice(&now_ms_i64().to_be_bytes());
                            Self::send_reliable_frame(&backend, &send_state, &nic).await?;
                            accepted = true;
                        }
                        0xfe => {
                            let _ = tx_in.try_send(f);
                        }
                        _ => {}
                    }
                }
            }
        }
        if !accepted {
            bail!("RakNet ConnectionRequestAccepted timeout");
        }

        // Spawn background RX/TX/keepalive/resend loop
        let close_notify = Arc::new(Notify::new());
        let last_rx_ms = Arc::new(AtomicI64::new(now_ms_i64()));
        let b_rx = backend.clone();
        let ss_rx = send_state.clone();
        let closed_rx = closed.clone();
        let notify_rx = close_notify.clone();
        let last_rx_bg = last_rx_ms.clone();
        let rtt_rx = rtt_ms_atomic.clone();
        let tx_in_bg = tx_in.clone();
        tokio::spawn(async move {
            let mut rx_buf = [0u8; 4096];
            let mut split_map: HashMap<u16, SplitEntry> = HashMap::new();
            let mut last_ping = Instant::now();
            let mut last_resend = Instant::now();
            let mut last_rx = Instant::now();
            let mut ack_batch: Vec<u32> = Vec::new();
            let mut expected_in_seq: Option<u32> = None;
            let mut missing_in_seqs: BTreeSet<u32> = BTreeSet::new();

            loop {
                if closed_rx.load(Ordering::Acquire) {
                    break;
                }
                tokio::select! {
                    recv_res = timeout(Duration::from_millis(50), b_rx.recv(&mut rx_buf)) => {
                        match recv_res {
                            Ok(Ok(n)) => {
                                if n == 0 { continue; }
                                last_rx = Instant::now();
                                last_rx_bg.store(now_ms_i64(), Ordering::Relaxed);
                                let pid = rx_buf[0];
                                if (0x80..=0x8f).contains(&pid) && n >= 4 {
                                    let seq = get_u24_le(&rx_buf[1..4]);
                                    ack_batch.push(seq);
                                    if ack_batch.len() >= 8 {
                                        let _ = Self::send_ack_list(&b_rx, &ack_batch).await;
                                        ack_batch.clear();
                                    }
                                    // Track missing incoming datagram sequences and NACK gaps promptly
                                    match expected_in_seq {
                                        None => {
                                            expected_in_seq = Some(seq.wrapping_add(1) & 0x00ff_ffff);
                                        }
                                        Some(exp) => {
                                            missing_in_seqs.remove(&seq);
                                            let diff = seq.wrapping_sub(exp) & 0x00ff_ffff;
                                            if diff == 0 {
                                                expected_in_seq = Some(seq.wrapping_add(1) & 0x00ff_ffff);
                                            } else if diff < 128 {
                                                let mut newly_missing = Vec::new();
                                                for step in 0..diff.min(64) {
                                                    let m = exp.wrapping_add(step) & 0x00ff_ffff;
                                                    missing_in_seqs.insert(m);
                                                    newly_missing.push(m);
                                                }
                                                if !newly_missing.is_empty() {
                                                    let _ = Self::send_nack_list(&b_rx, &newly_missing).await;
                                                }
                                                expected_in_seq = Some(seq.wrapping_add(1) & 0x00ff_ffff);
                                                while missing_in_seqs.len() > 128 {
                                                    if let Some(&first) = missing_in_seqs.iter().next() {
                                                        missing_in_seqs.remove(&first);
                                                    }
                                                }
                                            }
                                        }
                                    }
                                    let frames = Self::parse_frameset(&rx_buf[4..n], &mut split_map);
                                    for f in frames {
                                        if f.is_empty() { continue; }
                                        match f[0] {
                                            0x00 if f.len() >= 9 => {
                                                // ConnectedPing -> ConnectedPong (0x03)
                                                let mut pong = Vec::with_capacity(17);
                                                pong.push(0x03);
                                                pong.extend_from_slice(&f[1..9]);
                                                pong.extend_from_slice(&now_ms_i64().to_be_bytes());
                                                let _ = Self::send_reliable_frame(&b_rx, &ss_rx, &pong).await;
                                            }
                                            0x03 if f.len() >= 9 => {
                                                // ConnectedPong -> compute clean RakNet RTT without fake Bedrock latency packets
                                                let ping_ts = i64::from_be_bytes(f[1..9].try_into().unwrap_or([0; 8]));
                                                let rtt = (now_ms_i64() - ping_ts).clamp(1, 9999) as i32;
                                                rtt_rx.store(rtt, Ordering::Relaxed);
                                            }
                                            0x03 => {}
                                            0x15 => {
                                                // DisconnectNotification
                                                closed_rx.store(true, Ordering::Release);
                                                break;
                                            }
                                            0xfe => {
                                                if tx_in_bg.send(f).await.is_err() {
                                                    closed_rx.store(true, Ordering::Release);
                                                    break;
                                                }
                                            }
                                            _ => {}
                                        }
                                    }
                                } else if pid == 0xc0 && n >= 3 {
                                    // ACK: remove acknowledged seqs from resend cache
                                    let acks = Self::parse_ack_nack(&rx_buf[1..n]);
                                    let mut st = ss_rx.lock().await;
                                    for seq in acks {
                                        st.sent_cache.remove(&seq);
                                    }
                                } else if pid == 0xa0 && n >= 3 {
                                    // NACK: retransmit requested seqs immediately
                                    let nacks = Self::parse_ack_nack(&rx_buf[1..n]);
                                    let to_resend: Vec<Vec<u8>> = {
                                        let st = ss_rx.lock().await;
                                        nacks.into_iter().filter_map(|s| st.sent_cache.get(&s).map(|v| v.1.clone())).collect()
                                    };
                                    for pkt in to_resend {
                                        let _ = b_rx.send(&pkt).await;
                                    }
                                }
                            }
                            Ok(Err(_)) => {
                                // Fatal UDP socket error -> server/network link dropped
                                closed_rx.store(true, Ordering::Release);
                                break;
                            }
                            Err(_) => {}
                        }
                    }
                    Some(out_pkt) = rx_out.recv() => {
                        if let Err(_) = Self::send_reliable_frame(&b_rx, &ss_rx, &out_pkt).await {
                            closed_rx.store(true, Ordering::Release);
                            break;
                        }
                    }
                }

                // Dead-link watchdog: if server sends zero datagrams/pongs for 18s -> disconnect!
                if last_rx.elapsed() >= Duration::from_secs(18) {
                    closed_rx.store(true, Ordering::Release);
                    break;
                }

                if !ack_batch.is_empty() {
                    let _ = Self::send_ack_list(&b_rx, &ack_batch).await;
                    ack_batch.clear();
                }

                // Keepalive ConnectedPing every 4s
                if last_ping.elapsed() >= Duration::from_secs(4) {
                    last_ping = Instant::now();
                    let mut cp = Vec::with_capacity(9);
                    cp.push(0x00);
                    cp.extend_from_slice(&now_ms_i64().to_be_bytes());
                    if Self::send_reliable_frame(&b_rx, &ss_rx, &cp).await.is_err() {
                        closed_rx.store(true, Ordering::Release);
                        break;
                    }
                }

                // Periodic resend of unacked frames > 350ms + prune stale splits
                if last_resend.elapsed() >= Duration::from_millis(250) {
                    last_resend = Instant::now();
                    let now = Instant::now();
                    split_map.retain(|_, v| now.duration_since(v.created) < Duration::from_secs(12));
                    let resend: Vec<Vec<u8>> = {
                        let mut st = ss_rx.lock().await;
                        let mut list = Vec::new();
                        let mut drop_old = Vec::new();
                        for (&seq, (ts, pkt)) in st.sent_cache.iter_mut() {
                            if now.duration_since(*ts) > Duration::from_secs(15) {
                                drop_old.push(seq);
                            } else if now.duration_since(*ts) > Duration::from_millis(350) {
                                *ts = now;
                                list.push(pkt.clone());
                            }
                        }
                        for seq in drop_old { st.sent_cache.remove(&seq); }
                        list
                    };
                    for pkt in resend {
                        let _ = b_rx.send(&pkt).await;
                    }
                }
            }
            closed_rx.store(true, Ordering::Release);
            notify_rx.notify_waiters();
        });

        let label_str = if socks5.is_some() {
            format!("RakNet UDP (SOCKS5) -> {addr}")
        } else {
            format!("RakNet UDP -> {addr}")
        };
        Ok(Self {
            tx_out,
            rx_in: Mutex::new(rx_in),
            closed,
            close_notify,
            last_rx_ms,
            rtt_ms_atomic,
            label_str,
        })
    }

    async fn send_ack(backend: &UdpBackend, seq: u32) -> Result<()> {
        let mut p = Vec::with_capacity(7);
        p.push(0xc0);
        p.extend_from_slice(&1u16.to_be_bytes());
        p.push(1); // single
        put_u24_le(&mut p, seq);
        backend.send(&p).await
    }

    async fn send_nack_list(backend: &UdpBackend, seqs: &[u32]) -> Result<()> {
        Self::send_ack_or_nack_list(backend, 0xa0, seqs).await
    }

    async fn send_ack_list(backend: &UdpBackend, seqs: &[u32]) -> Result<()> {
        Self::send_ack_or_nack_list(backend, 0xc0, seqs).await
    }

    async fn send_ack_or_nack_list(backend: &UdpBackend, pkt_id: u8, seqs: &[u32]) -> Result<()> {
        if seqs.is_empty() { return Ok(()); }
        let mut sorted = seqs.to_vec();
        sorted.sort_unstable();
        sorted.dedup();
        let mut records: Vec<(u32, u32)> = Vec::new();
        let mut start = sorted[0];
        let mut end = sorted[0];
        for &s in &sorted[1..] {
            if s == end + 1 {
                end = s;
            } else {
                records.push((start, end));
                start = s;
                end = s;
            }
        }
        records.push((start, end));
        let mut p = Vec::with_capacity(3 + records.len() * 7);
        p.push(pkt_id);
        p.extend_from_slice(&(records.len() as u16).to_be_bytes());
        for (a, b) in records {
            if a == b {
                p.push(1);
                put_u24_le(&mut p, a);
            } else {
                p.push(0);
                put_u24_le(&mut p, a);
                put_u24_le(&mut p, b);
            }
        }
        backend.send(&p).await
    }

    fn parse_ack_nack(data: &[u8]) -> Vec<u32> {
        let mut out = Vec::new();
        if data.len() < 2 { return out; }
        let count = u16::from_be_bytes([data[0], data[1]]) as usize;
        let mut off = 2;
        for _ in 0..count {
            if off >= data.len() { break; }
            let single = data[off] != 0;
            off += 1;
            if single {
                if off + 3 > data.len() { break; }
                out.push(get_u24_le(&data[off..off + 3]));
                off += 3;
            } else {
                if off + 6 > data.len() { break; }
                let a = get_u24_le(&data[off..off + 3]);
                let b = get_u24_le(&data[off + 3..off + 6]);
                off += 6;
                let span = b.saturating_sub(a).min(256);
                for s in a..=a + span {
                    out.push(s);
                }
            }
        }
        out
    }

    async fn send_reliable_frame(backend: &UdpBackend, state: &Arc<Mutex<SendState>>, payload: &[u8]) -> Result<()> {
        let packets: Vec<Vec<u8>> = {
            let mut st = state.lock().await;
            let max_chunk = st.mtu.saturating_sub(80).max(400);
            let mut built = Vec::new();
            let order_idx = st.next_order;
            st.next_order = st.next_order.wrapping_add(1);

            if payload.len() <= max_chunk {
                let seq = st.next_seq;
                st.next_seq = st.next_seq.wrapping_add(1);
                let rel = st.next_reliable;
                st.next_reliable = st.next_reliable.wrapping_add(1);

                let mut pkt = Vec::with_capacity(20 + payload.len());
                pkt.push(0x84);
                put_u24_le(&mut pkt, seq);
                pkt.push(0x60); // reliability=3 (ReliableOrdered), not split
                pkt.extend_from_slice(&((payload.len() * 8) as u16).to_be_bytes());
                put_u24_le(&mut pkt, rel);
                put_u24_le(&mut pkt, order_idx);
                pkt.push(0); // order channel 0
                pkt.extend_from_slice(payload);
                st.sent_cache.insert(seq, (Instant::now(), pkt.clone()));
                built.push(pkt);
            } else {
                let split_id = st.next_split_id;
                st.next_split_id = st.next_split_id.wrapping_add(1);
                let chunks: Vec<&[u8]> = payload.chunks(max_chunk).collect();
                let split_count = chunks.len() as u32;
                for (idx, chunk) in chunks.into_iter().enumerate() {
                    let seq = st.next_seq;
                    st.next_seq = st.next_seq.wrapping_add(1);
                    let rel = st.next_reliable;
                    st.next_reliable = st.next_reliable.wrapping_add(1);

                    let mut pkt = Vec::with_capacity(32 + chunk.len());
                    pkt.push(0x84);
                    put_u24_le(&mut pkt, seq);
                    pkt.push(0x60 | 0x10); // ReliableOrdered + split
                    pkt.extend_from_slice(&((chunk.len() * 8) as u16).to_be_bytes());
                    put_u24_le(&mut pkt, rel);
                    put_u24_le(&mut pkt, order_idx);
                    pkt.push(0);
                    pkt.extend_from_slice(&split_count.to_be_bytes());
                    pkt.extend_from_slice(&split_id.to_be_bytes());
                    pkt.extend_from_slice(&(idx as u32).to_be_bytes());
                    pkt.extend_from_slice(chunk);
                    st.sent_cache.insert(seq, (Instant::now(), pkt.clone()));
                    built.push(pkt);
                }
            }
            built
        };

        for p in packets {
            backend.send(&p).await?;
        }
        Ok(())
    }

    fn parse_frameset(data: &[u8], splits: &mut HashMap<u16, SplitEntry>) -> Vec<Vec<u8>> {
        let mut out = Vec::new();
        let mut off = 0;
        while off + 3 <= data.len() {
            let flags = data[off];
            let rel = (flags >> 5) & 0x07;
            let is_split = (flags & 0x10) != 0;
            let bit_len = u16::from_be_bytes([data[off + 1], data[off + 2]]) as usize;
            let byte_len = (bit_len + 7) / 8;
            off += 3;

            // Reliable message index
            if matches!(rel, 2 | 3 | 4 | 6 | 7) {
                if off + 3 > data.len() { break; }
                off += 3;
            }
            // Sequenced index
            if matches!(rel, 1 | 4) {
                if off + 3 > data.len() { break; }
                off += 3;
            }
            // Ordered index + channel
            if matches!(rel, 1 | 3 | 4 | 7) {
                if off + 4 > data.len() { break; }
                off += 4;
            }

            let split_meta = if is_split {
                if off + 10 > data.len() { break; }
                let count = u32::from_be_bytes([data[off], data[off + 1], data[off + 2], data[off + 3]]) as usize;
                let id = u16::from_be_bytes([data[off + 4], data[off + 5]]);
                let index = u32::from_be_bytes([data[off + 6], data[off + 7], data[off + 8], data[off + 9]]) as usize;
                off += 10;
                Some((count, id, index))
            } else {
                None
            };

            if off + byte_len > data.len() { break; }
            let body = data[off..off + byte_len].to_vec();
            off += byte_len;

            if let Some((count, id, index)) = split_meta {
                if count == 0 || count > 2048 || index >= count { continue; }
                let entry = splits.entry(id).or_insert_with(|| SplitEntry {
                    count,
                    parts: HashMap::new(),
                    created: Instant::now(),
                });
                entry.parts.insert(index, body);
                if entry.parts.len() == entry.count {
                    let full_entry = splits.remove(&id).unwrap();
                    let mut assembled = Vec::new();
                    for i in 0..full_entry.count {
                        if let Some(p) = full_entry.parts.get(&i) {
                            assembled.extend_from_slice(p);
                        }
                    }
                    out.push(assembled);
                }
            } else {
                out.push(body);
            }
        }
        out
    }
}

#[async_trait]
impl BedrockTransport for RakNetTransport {
    async fn send_game_packet(&self, payload: Vec<u8>) -> Result<()> {
        if self.closed.load(Ordering::Acquire) {
            bail!("RakNet transport tertutup");
        }
        if let Err(e) = self.tx_out.send(payload).await {
            self.closed.store(true, Ordering::Release);
            self.close_notify.notify_waiters();
            return Err(anyhow::anyhow!("RakNet send channel closed: {}", e));
        }
        Ok(())
    }

    async fn recv_game_packet(&self) -> Result<Option<Vec<u8>>> {
        if self.closed.load(Ordering::Acquire) {
            return Ok(None);
        }
        let mut rx = self.rx_in.lock().await;
        if let Ok(pkt) = rx.try_recv() {
            return Ok(Some(pkt));
        }
        if self.closed.load(Ordering::Acquire) {
            return Ok(None);
        }
        tokio::select! {
            biased;
            _ = self.close_notify.notified() => Ok(None),
            res = rx.recv() => Ok(res),
        }
    }

    async fn close(&self) {
        self.closed.store(true, Ordering::Release);
        self.close_notify.notify_waiters();
        let _ = self.tx_out.try_send(vec![0x15]);
    }

    fn label(&self) -> String {
        self.label_str.clone()
    }

    fn rtt_ms(&self) -> Option<i32> {
        let v = self.rtt_ms_atomic.load(Ordering::Relaxed);
        if v > 0 { Some(v) } else { None }
    }

    fn is_closed(&self) -> bool {
        self.closed.load(Ordering::Acquire)
    }

    fn last_rx_ms(&self) -> i64 {
        self.last_rx_ms.load(Ordering::Relaxed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn raknet_ack_parse_ranges() {
        // 2 records: single 5, range 10..12
        let mut buf = Vec::new();
        buf.extend_from_slice(&2u16.to_be_bytes());
        buf.push(1);
        put_u24_le(&mut buf, 5);
        buf.push(0);
        put_u24_le(&mut buf, 10);
        put_u24_le(&mut buf, 12);
        let seqs = RakNetTransport::parse_ack_nack(&buf);
        assert_eq!(seqs, vec![5, 10, 11, 12]);
    }

    #[test]
    fn raknet_split_reassembly() {
        let mut splits = HashMap::new();
        let make_part = |idx: u32, data: &[u8]| {
            let mut f = Vec::new();
            f.push(0x60 | 0x10);
            f.extend_from_slice(&((data.len() * 8) as u16).to_be_bytes());
            put_u24_le(&mut f, idx);
            put_u24_le(&mut f, 0);
            f.push(0);
            f.extend_from_slice(&2u32.to_be_bytes());
            f.extend_from_slice(&7u16.to_be_bytes());
            f.extend_from_slice(&idx.to_be_bytes());
            f.extend_from_slice(data);
            f
        };
        let p0 = make_part(0, b"AAA");
        let p1 = make_part(1, b"BBB");
        assert!(RakNetTransport::parse_frameset(&p0, &mut splits).is_empty());
        let done = RakNetTransport::parse_frameset(&p1, &mut splits);
        assert_eq!(done.len(), 1);
        assert_eq!(done[0], b"AAABBB");
    }
}
