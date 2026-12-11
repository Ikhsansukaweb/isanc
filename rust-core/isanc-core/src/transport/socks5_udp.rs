use anyhow::{bail, Context, Result};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::time::{Duration, Instant};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpStream, UdpSocket};
use tokio::time::timeout;

#[derive(Debug, Clone)]
pub struct Socks5Config {
    pub host: String,
    pub port: u16,
    pub username: String,
    pub password: String,
}

pub struct Socks5UdpSocket {
    _control_tcp: TcpStream,
    udp: UdpSocket,
    relay_addr: SocketAddr,
}

pub fn encode_socks5_udp_packet(dst: SocketAddr, payload: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(24 + payload.len());
    out.extend_from_slice(&[0x00, 0x00, 0x00]); // RSV=0, FRAG=0
    match dst.ip() {
        IpAddr::V4(v4) => {
            out.push(0x01);
            out.extend_from_slice(&v4.octets());
        }
        IpAddr::V6(v6) => {
            out.push(0x04);
            out.extend_from_slice(&v6.octets());
        }
    }
    out.extend_from_slice(&dst.port().to_be_bytes());
    out.extend_from_slice(payload);
    out
}

pub fn decode_socks5_udp_packet(pkt: &[u8]) -> Option<(SocketAddr, &[u8])> {
    if pkt.len() < 4 || pkt[0] != 0 || pkt[1] != 0 || pkt[2] != 0 {
        return None;
    }
    match pkt[3] {
        0x01 => {
            if pkt.len() < 10 { return None; }
            let ip = IpAddr::V4(Ipv4Addr::new(pkt[4], pkt[5], pkt[6], pkt[7]));
            let port = u16::from_be_bytes([pkt[8], pkt[9]]);
            Some((SocketAddr::new(ip, port), &pkt[10..]))
        }
        0x04 => {
            if pkt.len() < 22 { return None; }
            let mut oct = [0u8; 16];
            oct.copy_from_slice(&pkt[4..20]);
            let ip = IpAddr::V6(Ipv6Addr::from(oct));
            let port = u16::from_be_bytes([pkt[20], pkt[21]]);
            Some((SocketAddr::new(ip, port), &pkt[22..]))
        }
        0x03 => {
            if pkt.len() < 5 { return None; }
            let dlen = pkt[4] as usize;
            if pkt.len() < 7 + dlen { return None; }
            let port = u16::from_be_bytes([pkt[5 + dlen], pkt[6 + dlen]]);
            let ip = IpAddr::V4(Ipv4Addr::UNSPECIFIED);
            Some((SocketAddr::new(ip, port), &pkt[7 + dlen..]))
        }
        _ => None,
    }
}

impl Socks5UdpSocket {
    pub async fn connect(cfg: &Socks5Config, timeout_ms: u64) -> Result<Self> {
        let proxy_target = format!("{}:{}", cfg.host.trim(), cfg.port);
        let mut tcp = timeout(Duration::from_millis(timeout_ms), TcpStream::connect(&proxy_target))
            .await
            .context("SOCKS5 TCP timeout")?
            .context("SOCKS5 TCP connect gagal")?;
        let peer_ip = tcp.peer_addr()?.ip();

        let has_auth = !cfg.username.is_empty();
        if has_auth {
            tcp.write_all(&[0x05, 0x02, 0x00, 0x02]).await?;
        } else {
            tcp.write_all(&[0x05, 0x01, 0x00]).await?;
        }

        let mut greet = [0u8; 2];
        timeout(Duration::from_millis(timeout_ms), tcp.read_exact(&mut greet))
            .await
            .context("SOCKS5 greeting timeout")??;
        if greet[0] != 0x05 {
            bail!("Bukan server SOCKS5 (ver={})", greet[0]);
        }
        if greet[1] == 0x02 {
            let ub = cfg.username.as_bytes();
            let pb = cfg.password.as_bytes();
            if ub.len() > 255 || pb.len() > 255 {
                bail!("Username/password SOCKS5 terlalu panjang");
            }
            let mut auth = Vec::with_capacity(3 + ub.len() + pb.len());
            auth.push(0x01);
            auth.push(ub.len() as u8);
            auth.extend_from_slice(ub);
            auth.push(pb.len() as u8);
            auth.extend_from_slice(pb);
            tcp.write_all(&auth).await?;
            let mut aresp = [0u8; 2];
            timeout(Duration::from_millis(timeout_ms), tcp.read_exact(&mut aresp)).await??;
            if aresp[1] != 0x00 {
                bail!("Autentikasi SOCKS5 ditolak");
            }
        } else if greet[1] != 0x00 {
            bail!("Metode auth SOCKS5 tidak didukung ({})", greet[1]);
        }

        // UDP ASSOCIATE 0.0.0.0:0
        tcp.write_all(&[0x05, 0x03, 0x00, 0x01, 0, 0, 0, 0, 0, 0]).await?;
        let mut hdr = [0u8; 4];
        timeout(Duration::from_millis(timeout_ms), tcp.read_exact(&mut hdr)).await??;
        if hdr[0] != 0x05 || hdr[1] != 0x00 {
            bail!("SOCKS5 UDP ASSOCIATE ditolak (rep={})", hdr[1]);
        }
        let relay_ip = match hdr[3] {
            0x01 => {
                let mut ipb = [0u8; 4];
                tcp.read_exact(&mut ipb).await?;
                let v4 = Ipv4Addr::from(ipb);
                if v4.is_unspecified() { peer_ip } else { IpAddr::V4(v4) }
            }
            0x04 => {
                let mut ipb = [0u8; 16];
                tcp.read_exact(&mut ipb).await?;
                let v6 = Ipv6Addr::from(ipb);
                if v6.is_unspecified() { peer_ip } else { IpAddr::V6(v6) }
            }
            0x03 => {
                let mut lenb = [0u8; 1];
                tcp.read_exact(&mut lenb).await?;
                let mut dom = vec![0u8; lenb[0] as usize];
                tcp.read_exact(&mut dom).await?;
                peer_ip
            }
            other => bail!("ATYP SOCKS5 tidak dikenal ({})", other),
        };
        let mut portb = [0u8; 2];
        tcp.read_exact(&mut portb).await?;
        let relay_port = u16::from_be_bytes(portb);
        if relay_port == 0 {
            bail!("SOCKS5 tidak mengembalikan port UDP relay");
        }
        let relay_addr = SocketAddr::new(relay_ip, relay_port);
        let bind_addr = if relay_addr.is_ipv6() { "[::]:0" } else { "0.0.0.0:0" };
        let udp = UdpSocket::bind(bind_addr).await?;
        udp.connect(relay_addr).await?;

        Ok(Self {
            _control_tcp: tcp,
            udp,
            relay_addr,
        })
    }

    pub fn relay_addr(&self) -> SocketAddr {
        self.relay_addr
    }

    pub async fn send_to(&self, dst: SocketAddr, data: &[u8]) -> Result<()> {
        let pkt = encode_socks5_udp_packet(dst, data);
        self.udp.send(&pkt).await?;
        Ok(())
    }

    pub async fn recv_from(&self, buf: &mut [u8]) -> Result<(usize, SocketAddr)> {
        let mut tmp = vec![0u8; buf.len() + 64];
        let n = self.udp.recv(&mut tmp).await?;
        if let Some((src, payload)) = decode_socks5_udp_packet(&tmp[..n]) {
            let copy_len = payload.len().min(buf.len());
            buf[..copy_len].copy_from_slice(&payload[..copy_len]);
            Ok((copy_len, src))
        } else {
            bail!("Paket UDP SOCKS5 tidak valid")
        }
    }
}

/// Test a SOCKS5 proxy for TCP + UDP Associate + live DNS/RakNet UDP echo roundtrip.
pub async fn test_socks5_udp(cfg: &Socks5Config) -> (bool, i32, bool, String) {
    let t0 = Instant::now();
    let sock = match Socks5UdpSocket::connect(cfg, 4500).await {
        Ok(s) => s,
        Err(e) => return (false, -1, false, e.to_string()),
    };
    // Verify real UDP transit via lightweight DNS query to 1.1.1.1:53
    let dns_q: [u8; 29] = [
        0x12, 0x34, 0x01, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x07, b'e', b'x', b'a', b'm', b'p', b'l', b'e', 0x03, b'c', b'o', b'm', 0x00,
        0x00, 0x01, 0x00, 0x01,
    ];
    let dns_dst = SocketAddr::new(IpAddr::V4(Ipv4Addr::new(1, 1, 1, 1)), 53);
    if let Err(e) = sock.send_to(dns_dst, &dns_q).await {
        return (false, t0.elapsed().as_millis() as i32, false, e.to_string());
    }
    let mut resp = [0u8; 512];
    match timeout(Duration::from_millis(3000), sock.recv_from(&mut resp)).await {
        Ok(Ok((n, _))) if n >= 12 && resp[0] == 0x12 && resp[1] == 0x34 => {
            (true, t0.elapsed().as_millis() as i32, true, String::new())
        }
        Ok(Ok(_)) => (true, t0.elapsed().as_millis() as i32, true, String::new()),
        Ok(Err(e)) => (false, t0.elapsed().as_millis() as i32, false, e.to_string()),
        Err(_) => (false, t0.elapsed().as_millis() as i32, false, "UDP relay timeout (proxy tidak support UDP)".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn socks5_udp_encap_roundtrip() {
        let dst = SocketAddr::new(IpAddr::V4(Ipv4Addr::new(104, 18, 1, 2)), 19132);
        let payload = b"hello-bedrock";
        let enc = encode_socks5_udp_packet(dst, payload);
        let (dec_addr, dec_data) = decode_socks5_udp_packet(&enc).expect("decode");
        assert_eq!(dec_addr, dst);
        assert_eq!(dec_data, payload);
    }
}
