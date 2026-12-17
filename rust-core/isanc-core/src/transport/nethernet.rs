use crate::auth::crypto::ClientKeypair;
use crate::transport::BedrockTransport;
use anyhow::{bail, Context, Result};
use async_trait::async_trait;
use base64::engine::general_purpose::STANDARD;
use base64::Engine;
use bytes::Bytes;
use obfstr::obfstr;
use rand::Rng;
use serde::Deserialize;
use std::net::IpAddr;
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tokio::sync::{mpsc, Mutex, Notify};
use tokio::time::timeout;
use webrtc::api::setting_engine::SettingEngine;
use webrtc::api::APIBuilder;
use webrtc::dtls::extension::extension_use_srtp::SrtpProtectionProfile;
use webrtc::data_channel::data_channel_init::RTCDataChannelInit;
use webrtc::data_channel::data_channel_message::DataChannelMessage;
use webrtc::data_channel::data_channel_state::RTCDataChannelState;
use webrtc::data_channel::RTCDataChannel;
use webrtc::ice_transport::ice_connection_state::RTCIceConnectionState;
use webrtc::ice_transport::ice_server::RTCIceServer;
use webrtc::peer_connection::configuration::RTCConfiguration;
use webrtc::peer_connection::peer_connection_state::RTCPeerConnectionState;
use webrtc::peer_connection::sdp::session_description::RTCSessionDescription;
use webrtc::peer_connection::RTCPeerConnection;

fn now_utc_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NetherNetJoinInfo {
    #[serde(default)]
    pub transport_layer: Option<i32>,
    #[serde(default)]
    pub nonce: Option<String>,
    #[serde(default)]
    pub version: Option<String>,
    #[serde(default)]
    pub protocol: Option<i32>,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub motd: Option<String>,
    #[serde(default)]
    pub connection: Option<serde_json::Value>,
    #[serde(default)]
    pub ice_servers: Option<Vec<serde_json::Value>>,
}

#[derive(Debug, Clone)]
pub struct NetherNetProbeResult {
    pub supported: bool,
    pub base_url: String,
    pub info: Option<NetherNetJoinInfo>,
}

pub struct NetherNetIdentity<'a> {
    pub keypair: &'a ClientKeypair,
    pub multiplayer_token: &'a str,
    pub domain: &'a str,
}

pub fn is_nethernet_join_metadata(info: &NetherNetJoinInfo) -> bool {
    if info.transport_layer == Some(2) {
        return true;
    }
    if info.nonce.as_deref().map(|s| !s.is_empty()).unwrap_or(false) {
        return true;
    }
    if info.connection.is_some() && info.protocol.is_some() {
        return true;
    }
    false
}

pub fn derive_network_id(info: &NetherNetJoinInfo) -> String {
    if let Some(ref nonce) = info.nonce {
        let trimmed = nonce.trim();
        if !trimmed.is_empty()
            && trimmed.len() <= 16
            && trimmed.chars().all(|c| c.is_ascii_hexdigit())
        {
            if let Ok(v) = u64::from_str_radix(trimmed, 16) {
                if v > 0 {
                    return v.to_string();
                }
            }
        }
    }
    let rnd: u64 = rand::thread_rng().gen();
    (if rnd == 0 { 1 } else { rnd }).to_string()
}

pub fn strip_identity_from_sdp(sdp: &str) -> String {
    let prefix = obfstr!("a=identity:").to_string();
    sdp.lines()
        .filter(|l| !l.starts_with(prefix.as_str()))
        .collect::<Vec<_>>()
        .join("\r\n")
        + "\r\n"
}

/// Extract `a=fingerprint:<alg> <digest>` lines in order and build the canonical Mojang/go-nethernet
/// `a=identity:<base64>` attribute signed with the client's P-384 private key + multiplayerToken.
pub fn build_identity_attribute(sdp: &str, identity: &NetherNetIdentity<'_>) -> Result<String> {
    let fp_prefix = obfstr!("a=fingerprint:").to_string();
    let mut fps = Vec::new();
    for line in sdp.lines() {
        if let Some(rest) = line.strip_prefix(fp_prefix.as_str()) {
            let mut parts = rest.split_whitespace();
            if let (Some(alg), Some(digest)) = (parts.next(), parts.next()) {
                fps.push(serde_json::json!({
                    "algorithm": alg,
                    "digest": digest
                }));
            }
        }
    }
    if fps.is_empty() {
        bail!("NetherNet identity: offer SDP tidak memiliki a=fingerprint");
    }
    let fp_payload = serde_json::json!({ "fingerprint": fps }).to_string();
    let jws = identity
        .keypair
        .sign_detached_es384(fp_payload.as_bytes())?;
    let assertion = serde_json::json!({
        "fingerprints": jws,
        "token": identity.multiplayer_token
    })
    .to_string();
    let identity_data = serde_json::json!({
        "assertion": assertion,
        "idp": {
            "domain": identity.domain,
            "protocol": "default"
        }
    })
    .to_string();
    Ok(STANDARD.encode(identity_data.as_bytes()))
}

/// Attach `a=identity:<value>` into the SDP session section right before the first `m=` line.
pub fn attach_identity_to_sdp(sdp: &str, identity: &NetherNetIdentity<'_>) -> Result<String> {
    let val = build_identity_attribute(sdp, identity)?;
    let eol = if sdp.contains("\r\n") { "\r\n" } else { "\n" };
    let id_prefix = obfstr!("a=identity:").to_string();
    let mut lines: Vec<String> = sdp
        .lines()
        .filter(|l| !l.starts_with(id_prefix.as_str()))
        .map(String::from)
        .collect();
    let id_line = format!("{id_prefix}{val}");
    if let Some(mi) = lines.iter().position(|l| l.starts_with("m=")) {
        lines.insert(mi, id_line);
    } else {
        lines.push(id_line);
    }
    let mut out = lines.join(eol);
    if !out.ends_with(eol) {
        out.push_str(eol);
    }
    Ok(out)
}

pub async fn probe_nethernet_http(
    host: &str,
    ip: Option<IpAddr>,
    port: u16,
    timeout_ms: u64,
) -> NetherNetProbeResult {
    let client = match reqwest::Client::builder()
        .timeout(Duration::from_millis(timeout_ms))
        .danger_accept_invalid_certs(true)
        .build()
    {
        Ok(c) => c,
        Err(_) => {
            return NetherNetProbeResult {
                supported: false,
                base_url: String::new(),
                info: None,
            };
        }
    };

    let target = ip
        .map(|i| i.to_string())
        .unwrap_or_else(|| host.to_string());
    let bracketed = if target.contains(':') && !target.starts_with('[') {
        format!("[{target}]")
    } else {
        target
    };
    let join_path = obfstr!("/v1/join").to_string();
    let http_base = format!("http://{bracketed}:{port}");
    let http_url = format!("{http_base}{join_path}");

    let mut try_https = false;
    if let Ok(resp) = client
        .get(&http_url)
        .header("accept", "application/json")
        .send()
        .await
    {
        let status = resp.status().as_u16();
        let text = resp.text().await.unwrap_or_default();
        if (200..300).contains(&status) {
            if let Ok(info) = serde_json::from_str::<NetherNetJoinInfo>(&text) {
                if is_nethernet_join_metadata(&info) {
                    return NetherNetProbeResult {
                        supported: true,
                        base_url: http_base,
                        info: Some(info),
                    };
                }
            }
        } else if status == 400 && text.to_ascii_lowercase().contains("https") {
            try_https = true;
        }
    } else {
        try_https = host.parse::<IpAddr>().is_err();
    }

    if try_https && host.parse::<IpAddr>().is_err() {
        let https_base = format!("https://{host}:{port}");
        let https_url = format!("{https_base}{join_path}");
        if let Ok(resp) = client
            .get(&https_url)
            .header("accept", "application/json")
            .send()
            .await
        {
            if resp.status().is_success() {
                if let Ok(info) = resp.json::<NetherNetJoinInfo>().await {
                    if is_nethernet_join_metadata(&info) {
                        return NetherNetProbeResult {
                            supported: true,
                            base_url: https_base,
                            info: Some(info),
                        };
                    }
                }
            }
        }
    }

    NetherNetProbeResult {
        supported: false,
        base_url: String::new(),
        info: None,
    }
}

pub struct NetherNetTransport {
    pc: Arc<RTCPeerConnection>,
    reliable_dc: Arc<RTCDataChannel>,
    rx_in: Mutex<mpsc::Receiver<Vec<u8>>>,
    closed: Arc<AtomicBool>,
    close_notify: Arc<Notify>,
    last_rx_ms: Arc<AtomicI64>,
    label_str: String,
}

impl NetherNetTransport {
    pub async fn connect(
        base_url: &str,
        info: &NetherNetJoinInfo,
        identity: Option<&NetherNetIdentity<'_>>,
    ) -> Result<Self> {
        let network_id = derive_network_id(info);

        // Build ICE servers from /v1/join metadata + Google STUN fallback
        let mut ice_servers = vec![RTCIceServer {
            urls: vec![
                obfstr!("stun:stun.l.google.com:19302").to_string(),
                obfstr!("stun:stun1.l.google.com:19302").to_string(),
            ],
            ..Default::default()
        }];
        if let Some(ref extra) = info.ice_servers {
            for srv in extra {
                let mut urls = Vec::new();
                if let Some(u) = srv.get("urls").and_then(|v| v.as_str()) {
                    urls.push(u.to_string());
                } else if let Some(arr) = srv.get("urls").and_then(|v| v.as_array()) {
                    for u in arr {
                        if let Some(s) = u.as_str() {
                            urls.push(s.to_string());
                        }
                    }
                }
                if !urls.is_empty() {
                    ice_servers.push(RTCIceServer {
                        urls,
                        username: srv
                            .get("username")
                            .and_then(|v| v.as_str())
                            .unwrap_or("")
                            .to_string(),
                        credential: srv
                            .get("credential")
                            .and_then(|v| v.as_str())
                            .unwrap_or("")
                            .to_string(),
                        ..Default::default()
                    });
                }
            }
        }

        let mut se = SettingEngine::default();
        // Disable mDNS so webrtc-rs does not bind/leak 224.0.0.251:5353 UDP sockets per session
        se.set_ice_multicast_dns_mode(webrtc::ice::mdns::MulticastDnsMode::Disabled);
        se.set_srtp_protection_profiles(vec![
            SrtpProtectionProfile::Srtp_Aead_Aes_128_Gcm,
            SrtpProtectionProfile::Srtp_Aes128_Cm_Hmac_Sha1_80,
        ]);
        let api = APIBuilder::new().with_setting_engine(se).build();
        let config = RTCConfiguration {
            ice_servers,
            ..Default::default()
        };
        let pc = Arc::new(api.new_peer_connection(config).await?);

        match Self::connect_with_pc(Arc::clone(&pc), base_url, info, &network_id, identity).await {
            Ok(t) => Ok(t),
            Err(e) => {
                let _ = pc.close().await;
                Err(e)
            }
        }
    }

    async fn connect_with_pc(
        pc: Arc<RTCPeerConnection>,
        base_url: &str,
        info: &NetherNetJoinInfo,
        network_id: &str,
        identity: Option<&NetherNetIdentity<'_>>,
    ) -> Result<Self> {

        // Create Bedrock NetherNet DataChannels: ReliableDataChannel & UnreliableDataChannel
        let rel_init = RTCDataChannelInit {
            ordered: Some(true),
            ..Default::default()
        };
        let reliable_dc = pc
            .create_data_channel(obfstr!("ReliableDataChannel"), Some(rel_init))
            .await?;

        let unrel_init = RTCDataChannelInit {
            ordered: Some(false),
            max_retransmits: Some(0),
            ..Default::default()
        };
        let _unreliable_dc = pc
            .create_data_channel(obfstr!("UnreliableDataChannel"), Some(unrel_init))
            .await?;

        let (tx_in, rx_in) = mpsc::channel::<Vec<u8>>(512);
        let (tx_open, mut rx_open) = mpsc::channel::<()>(2);
        let closed = Arc::new(AtomicBool::new(false));
        let close_notify = Arc::new(Notify::new());
        let last_rx_ms = Arc::new(AtomicI64::new(now_utc_ms()));

        let tx_open_c = tx_open.clone();
        let last_rx_open = last_rx_ms.clone();
        reliable_dc.on_open(Box::new(move || {
            last_rx_open.store(now_utc_ms(), Ordering::Relaxed);
            let tx = tx_open_c.clone();
            Box::pin(async move {
                let _ = tx.send(()).await;
            })
        }));

        // NetherNet reliable DataChannel message framing:
        // Byte 0 = remaining segments (0 = final/complete segment), followed by segment bytes.
        let seg_buf = Arc::new(Mutex::new(Vec::<u8>::new()));
        let tx_in_c = tx_in.clone();
        let last_rx_msg = last_rx_ms.clone();
        reliable_dc.on_message(Box::new(move |msg: DataChannelMessage| {
            last_rx_msg.store(now_utc_ms(), Ordering::Relaxed);
            let tx = tx_in_c.clone();
            let sb = seg_buf.clone();
            Box::pin(async move {
                let data = msg.data;
                if data.is_empty() {
                    return;
                }
                let rem = data[0];
                let mut acc = sb.lock().await;
                acc.extend_from_slice(&data[1..]);
                if rem == 0 {
                    let mut full = std::mem::take(&mut *acc);
                    if !full.is_empty() {
                        if full[0] != 0xfe {
                            let mut prefixed = Vec::with_capacity(full.len() + 1);
                            prefixed.push(0xfe);
                            prefixed.extend_from_slice(&full);
                            full = prefixed;
                        }
                        let _ = tx.send(full).await;
                    }
                }
            })
        }));

        // Wake up recv_game_packet IMMEDIATELY when WebRTC DataChannel, PeerConnection, or ICE drops!
        let closed_dc = closed.clone();
        let notify_dc = close_notify.clone();
        reliable_dc.on_close(Box::new(move || {
            closed_dc.store(true, Ordering::Release);
            notify_dc.notify_waiters();
            Box::pin(async {})
        }));

        let closed_err = closed.clone();
        let notify_err = close_notify.clone();
        reliable_dc.on_error(Box::new(move |_err| {
            closed_err.store(true, Ordering::Release);
            notify_err.notify_waiters();
            Box::pin(async {})
        }));

        let closed_pc = closed.clone();
        let notify_pc = close_notify.clone();
        pc.on_peer_connection_state_change(Box::new(move |st: RTCPeerConnectionState| {
            if matches!(
                st,
                RTCPeerConnectionState::Disconnected
                    | RTCPeerConnectionState::Failed
                    | RTCPeerConnectionState::Closed
            ) {
                closed_pc.store(true, Ordering::Release);
                notify_pc.notify_waiters();
            }
            Box::pin(async {})
        }));

        let closed_ice = closed.clone();
        let notify_ice = close_notify.clone();
        pc.on_ice_connection_state_change(Box::new(move |st: RTCIceConnectionState| {
            if matches!(
                st,
                RTCIceConnectionState::Disconnected
                    | RTCIceConnectionState::Failed
                    | RTCIceConnectionState::Closed
            ) {
                closed_ice.store(true, Ordering::Release);
                notify_ice.notify_waiters();
            }
            Box::pin(async {})
        }));

        // Create SDP Offer & gather Full-ICE candidates (required by NetherNet HTTP /v1/join)
        let offer = pc.create_offer(None).await?;
        let mut gather_complete = pc.gathering_complete_promise().await;
        pc.set_local_description(offer).await?;
        let _ = timeout(Duration::from_millis(3500), gather_complete.recv()).await;

        let local_sdp = pc
            .local_description()
            .await
            .context("NetherNet local SDP kosong")?
            .sdp;

        // Attach signed `a=identity:<base64>` attribute (REQUIRED to avoid HTTP 401!)
        let offer_sdp = if let Some(id) = identity {
            if !id.multiplayer_token.is_empty() {
                attach_identity_to_sdp(&strip_identity_from_sdp(&local_sdp), id)?
            } else {
                strip_identity_from_sdp(&local_sdp)
            }
        } else {
            strip_identity_from_sdp(&local_sdp)
        };

        // Official NetherNet HTTP Full-ICE signaling:
        // POST {base_url}/v1/join/{network_id} with Content-Type: application/sdp, Accept: application/sdp
        let post_url = format!(
            "{}{}/{}",
            base_url.trim_end_matches('/'),
            obfstr!("/v1/join"),
            network_id
        );
        let sdp_mime = obfstr!("application/sdp").to_string();
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(10))
            .danger_accept_invalid_certs(true)
            .build()?;
        let resp = http
            .post(&post_url)
            .header("content-type", sdp_mime.as_str())
            .header("accept", sdp_mime.as_str())
            .body(offer_sdp)
            .send()
            .await
            .context("NetherNet POST /v1/join gagal")?;
        let status = resp.status();
        let body = resp.text().await.unwrap_or_default();
        if !status.is_success() {
            let snippet: String = body
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
                .chars()
                .take(160)
                .collect();
            if snippet.is_empty() {
                bail!("NetherNet HTTP {} ditolak", status);
            } else {
                bail!("NetherNet HTTP {}: {}", status, snippet);
            }
        }

        if !body.contains("v=0") {
            bail!("NetherNet server tidak mengembalikan SDP answer yang valid");
        }

        let answer = RTCSessionDescription::answer(body)?;
        pc.set_remote_description(answer).await?;

        // Wait for ReliableDataChannel to open
        timeout(Duration::from_secs(12), rx_open.recv())
            .await
            .context("NetherNet DataChannel open timeout")?
            .context("NetherNet DataChannel gagal terbuka")?;

        let motd = info
            .motd
            .as_deref()
            .or(info.name.as_deref())
            .unwrap_or("NetherNet");
        Ok(Self {
            pc,
            reliable_dc,
            rx_in: Mutex::new(rx_in),
            closed,
            close_notify,
            last_rx_ms,
            label_str: format!("NetherNet HTTP ({motd})"),
        })
    }
}

#[async_trait]
impl BedrockTransport for NetherNetTransport {
    async fn send_game_packet(&self, payload: Vec<u8>) -> Result<()> {
        if self.is_closed() {
            bail!("NetherNet transport tertutup");
        }
        // Strip leading 0xFE if present (NetherNet wraps batch directly in DataChannel segments)
        let body = if payload.first() == Some(&0xfe) {
            &payload[1..]
        } else {
            &payload[..]
        };
        const MAX_SEG: usize = 10_000;
        let chunks: Vec<&[u8]> = if body.is_empty() {
            vec![&[]]
        } else {
            body.chunks(MAX_SEG).collect()
        };
        let total = chunks.len();
        for (i, ch) in chunks.into_iter().enumerate() {
            let rem = (total - 1 - i).min(255) as u8;
            let mut seg = Vec::with_capacity(1 + ch.len());
            seg.push(rem);
            seg.extend_from_slice(ch);
            if let Err(e) = self.reliable_dc.send(&Bytes::from(seg)).await {
                self.closed.store(true, Ordering::Release);
                self.close_notify.notify_waiters();
                return Err(e.into());
            }
        }
        Ok(())
    }

    async fn recv_game_packet(&self) -> Result<Option<Vec<u8>>> {
        if self.is_closed() {
            return Ok(None);
        }
        let mut rx = self.rx_in.lock().await;
        if let Ok(pkt) = rx.try_recv() {
            return Ok(Some(pkt));
        }
        if self.is_closed() {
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
        let _ = self.reliable_dc.close().await;
        let _ = self.pc.close().await;
    }

    fn label(&self) -> String {
        self.label_str.clone()
    }

    fn is_closed(&self) -> bool {
        if self.closed.load(Ordering::Acquire) {
            return true;
        }
        if matches!(
            self.reliable_dc.ready_state(),
            RTCDataChannelState::Closing | RTCDataChannelState::Closed
        ) || matches!(
            self.pc.connection_state(),
            RTCPeerConnectionState::Disconnected
                | RTCPeerConnectionState::Failed
                | RTCPeerConnectionState::Closed
        ) {
            self.closed.store(true, Ordering::Release);
            self.close_notify.notify_waiters();
            return true;
        }
        false
    }

    fn last_rx_ms(&self) -> i64 {
        self.last_rx_ms.load(Ordering::Relaxed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nethernet_metadata_and_sdp_identity_helpers() {
        let info = NetherNetJoinInfo {
            transport_layer: Some(2),
            nonce: Some("7e8a9b0c1d2e3f40".into()),
            version: Some("1.26.60".into()),
            protocol: Some(2259),
            name: Some("MineSive".into()),
            motd: Some("MineSive".into()),
            connection: None,
            ice_servers: None,
        };
        assert!(is_nethernet_join_metadata(&info));
        assert_eq!(derive_network_id(&info), 0x7e8a9b0c1d2e3f40u64.to_string());

        let kp = ClientKeypair::generate();
        let sdp = "v=0\r\no=- 1 2 IN IP4 127.0.0.1\r\na=fingerprint:sha-256 AA:BB:CC:DD\r\nm=application 9 UDP/DTLS/SCTP webrtc-datachannel\r\n";
        let id = NetherNetIdentity {
            keypair: &kp,
            multiplayer_token: "eyJhbGciOiJFUzM4NCJ9.eyJzdWIiOiJ0ZXN0In0.sig",
            domain: "",
        };
        let signed = attach_identity_to_sdp(sdp, &id).unwrap();
        assert!(signed.contains("a=identity:"));
        // Must appear before m=application
        assert!(signed.find("a=identity:").unwrap() < signed.find("m=application").unwrap());

        // Decode base64 value and verify JSON structure
        let id_line = signed.lines().find(|l| l.starts_with("a=identity:")).unwrap();
        let raw = STANDARD.decode(id_line.strip_prefix("a=identity:").unwrap()).unwrap();
        let val: serde_json::Value = serde_json::from_slice(&raw).unwrap();
        assert_eq!(val["idp"]["protocol"], "default");
        let assertion: serde_json::Value =
            serde_json::from_str(val["assertion"].as_str().unwrap()).unwrap();
        assert_eq!(assertion["token"], id.multiplayer_token);
        assert!(assertion["fingerprints"].as_str().unwrap().contains(".."));
    }
}
