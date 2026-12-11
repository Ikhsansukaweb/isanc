use crate::transport::BedrockTransport;
use anyhow::{bail, Context, Result};
use async_trait::async_trait;
use bytes::Bytes;
use rand::Rng;
use serde::Deserialize;
use std::net::IpAddr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::{mpsc, Mutex};
use tokio::time::timeout;
use webrtc::api::APIBuilder;
use webrtc::data_channel::data_channel_init::RTCDataChannelInit;
use webrtc::data_channel::data_channel_message::DataChannelMessage;
use webrtc::data_channel::RTCDataChannel;
use webrtc::ice_transport::ice_candidate::RTCIceCandidateInit;
use webrtc::ice_transport::ice_server::RTCIceServer;
use webrtc::peer_connection::configuration::RTCConfiguration;
use webrtc::peer_connection::sdp::session_description::RTCSessionDescription;
use webrtc::peer_connection::RTCPeerConnection;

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

pub fn is_nethernet_join_metadata(info: &NetherNetJoinInfo) -> bool {
    if info.transport_layer == Some(2) { return true; }
    if info.nonce.as_deref().map(|s| !s.is_empty()).unwrap_or(false) { return true; }
    if info.connection.is_some() && info.protocol.is_some() { return true; }
    false
}

pub fn derive_network_id(info: &NetherNetJoinInfo) -> String {
    if let Some(ref nonce) = info.nonce {
        let trimmed = nonce.trim();
        if !trimmed.is_empty() && trimmed.len() <= 16 && trimmed.chars().all(|c| c.is_ascii_hexdigit()) {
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
    sdp.lines()
        .filter(|l| !l.starts_with("a=identity:"))
        .collect::<Vec<_>>()
        .join("\r\n")
        + "\r\n"
}

pub async fn probe_nethernet_http(host: &str, ip: Option<IpAddr>, port: u16, timeout_ms: u64) -> NetherNetProbeResult {
    let client = match reqwest::Client::builder()
        .timeout(Duration::from_millis(timeout_ms))
        .danger_accept_invalid_certs(true)
        .build()
    {
        Ok(c) => c,
        Err(_) => {
            return NetherNetProbeResult { supported: false, base_url: String::new(), info: None };
        }
    };

    let target = ip.map(|i| i.to_string()).unwrap_or_else(|| host.to_string());
    let bracketed = if target.contains(':') && !target.starts_with('[') {
        format!("[{target}]")
    } else {
        target
    };
    let http_base = format!("http://{bracketed}:{port}");
    let http_url = format!("{http_base}/v1/join");

    let mut try_https = false;
    if let Ok(resp) = client.get(&http_url).header("accept", "application/json").send().await {
        let status = resp.status().as_u16();
        let text = resp.text().await.unwrap_or_default();
        if status >= 200 && status < 300 {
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
        let https_url = format!("{https_base}/v1/join");
        if let Ok(resp) = client.get(&https_url).header("accept", "application/json").send().await {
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

    NetherNetProbeResult { supported: false, base_url: String::new(), info: None }
}

pub struct NetherNetTransport {
    pc: Arc<RTCPeerConnection>,
    reliable_dc: Arc<RTCDataChannel>,
    rx_in: Mutex<mpsc::Receiver<Vec<u8>>>,
    closed: Arc<AtomicBool>,
    label_str: String,
}

impl NetherNetTransport {
    pub async fn connect(base_url: &str, info: &NetherNetJoinInfo) -> Result<Self> {
        let network_id = derive_network_id(info);
        let session_id: u64 = rand::thread_rng().gen();

        // Build ICE servers from /v1/join metadata + Google STUN fallback
        let mut ice_servers = vec![
            RTCIceServer {
                urls: vec![
                    "stun:stun.l.google.com:19302".to_string(),
                    "stun:stun1.l.google.com:19302".to_string(),
                ],
                ..Default::default()
            },
        ];
        if let Some(ref extra) = info.ice_servers {
            for srv in extra {
                let mut urls = Vec::new();
                if let Some(u) = srv.get("urls").and_then(|v| v.as_str()) {
                    urls.push(u.to_string());
                } else if let Some(arr) = srv.get("urls").and_then(|v| v.as_array()) {
                    for u in arr {
                        if let Some(s) = u.as_str() { urls.push(s.to_string()); }
                    }
                }
                if !urls.is_empty() {
                    ice_servers.push(RTCIceServer {
                        urls,
                        username: srv.get("username").and_then(|v| v.as_str()).unwrap_or("").to_string(),
                        credential: srv.get("credential").and_then(|v| v.as_str()).unwrap_or("").to_string(),
                        ..Default::default()
                    });
                }
            }
        }

        let api = APIBuilder::new().build();
        let config = RTCConfiguration {
            ice_servers,
            ..Default::default()
        };
        let pc = Arc::new(api.new_peer_connection(config).await?);

        // Create Bedrock NetherNet DataChannels: ReliableDataChannel & UnreliableDataChannel
        let rel_init = RTCDataChannelInit {
            ordered: Some(true),
            ..Default::default()
        };
        let reliable_dc = pc.create_data_channel("ReliableDataChannel", Some(rel_init)).await?;

        let unrel_init = RTCDataChannelInit {
            ordered: Some(false),
            max_retransmits: Some(0),
            ..Default::default()
        };
        let _unreliable_dc = pc.create_data_channel("UnreliableDataChannel", Some(unrel_init)).await?;

        let (tx_in, rx_in) = mpsc::channel::<Vec<u8>>(512);
        let (tx_open, mut rx_open) = mpsc::channel::<()>(2);
        let closed = Arc::new(AtomicBool::new(false));

        let tx_open_c = tx_open.clone();
        reliable_dc.on_open(Box::new(move || {
            let tx = tx_open_c.clone();
            Box::pin(async move {
                let _ = tx.send(()).await;
            })
        }));

        // NetherNet reliable DataChannel message framing:
        // Byte 0 = remaining segments (0 = final/complete segment), followed by segment bytes.
        let seg_buf = Arc::new(Mutex::new(Vec::<u8>::new()));
        let tx_in_c = tx_in.clone();
        reliable_dc.on_message(Box::new(move |msg: DataChannelMessage| {
            let tx = tx_in_c.clone();
            let sb = seg_buf.clone();
            Box::pin(async move {
                let data = msg.data;
                if data.is_empty() { return; }
                let rem = data[0];
                let mut acc = sb.lock().await;
                acc.extend_from_slice(&data[1..]);
                if rem == 0 {
                    let mut full = std::mem::take(&mut *acc);
                    if !full.is_empty() {
                        // Bedrock over NetherNet sends raw batch (or 0xFE prefixed); normalize to 0xFE prefix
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

        let closed_c = closed.clone();
        reliable_dc.on_close(Box::new(move || {
            closed_c.store(true, Ordering::Relaxed);
            Box::pin(async {})
        }));

        // Create SDP Offer & gather local ICE candidates
        let offer = pc.create_offer(None).await?;
        let mut gather_complete = pc.gathering_complete_promise().await;
        pc.set_local_description(offer).await?;
        let _ = timeout(Duration::from_secs(4), gather_complete.recv()).await;

        let local_sdp = pc
            .local_description()
            .await
            .context("NetherNet local SDP kosong")?
            .sdp;
        let clean_sdp = strip_identity_from_sdp(&local_sdp);

        // POST /v1/join/{networkId} with NetherNet CONNECTREQUEST signal
        let signal_payload = format!("CONNECTREQUEST {session_id} {clean_sdp}");
        let post_url = format!("{base_url}/v1/join/{network_id}");
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(8))
            .danger_accept_invalid_certs(true)
            .build()?;
        let resp = http
            .post(&post_url)
            .header("content-type", "text/plain")
            .body(signal_payload)
            .send()
            .await
            .context("NetherNet POST /v1/join gagal")?;
        if !resp.status().is_success() {
            bail!("NetherNet signaling ditolak (HTTP {})", resp.status());
        }
        let body = resp.text().await?;

        // Parse CONNECTRESPONSE and CANDIDATEADD lines from server response
        let mut answer_sdp = String::new();
        let mut candidates: Vec<String> = Vec::new();
        if let Ok(json_val) = serde_json::from_str::<serde_json::Value>(&body) {
            if let Some(s) = json_val.get("sdp").and_then(|v| v.as_str()) {
                answer_sdp = s.to_string();
            } else if let Some(s) = json_val.get("data").and_then(|v| v.as_str()) {
                if let Some(pos) = s.find("v=0") {
                    answer_sdp = s[pos..].to_string();
                }
            }
            if let Some(arr) = json_val.get("candidates").and_then(|v| v.as_array()) {
                for c in arr {
                    if let Some(cs) = c.as_str() { candidates.push(cs.to_string()); }
                }
            }
        } else {
            // Text signal format: "CONNECTRESPONSE <session> <sdp>" + optional "CANDIDATEADD <session> <cand>"
            if let Some(pos) = body.find("v=0") {
                let sdp_part = &body[pos..];
                if let Some(cand_pos) = sdp_part.find("CANDIDATEADD") {
                    answer_sdp = sdp_part[..cand_pos].trim().to_string();
                    for line in sdp_part[cand_pos..].lines() {
                        if let Some(rest) = line.strip_prefix("CANDIDATEADD") {
                            let toks: Vec<&str> = rest.trim().splitn(2, ' ').collect();
                            if toks.len() == 2 {
                                candidates.push(toks[1].trim().to_string());
                            }
                        }
                    }
                } else {
                    answer_sdp = sdp_part.trim().to_string();
                }
            }
        }

        if answer_sdp.is_empty() {
            bail!("NetherNet server tidak mengembalikan SDP answer");
        }

        let answer = RTCSessionDescription::answer(answer_sdp)?;
        pc.set_remote_description(answer).await?;

        for cand in candidates {
            let _ = pc
                .add_ice_candidate(RTCIceCandidateInit {
                    candidate: cand,
                    ..Default::default()
                })
                .await;
        }

        // Wait for ReliableDataChannel to open
        timeout(Duration::from_secs(10), rx_open.recv())
            .await
            .context("NetherNet DataChannel open timeout")?
            .context("NetherNet DataChannel gagal terbuka")?;

        let motd = info.motd.as_deref().unwrap_or("NetherNet");
        Ok(Self {
            pc,
            reliable_dc,
            rx_in: Mutex::new(rx_in),
            closed,
            label_str: format!("NetherNet HTTP ({motd})"),
        })
    }
}

#[async_trait]
impl BedrockTransport for NetherNetTransport {
    async fn send_game_packet(&self, payload: Vec<u8>) -> Result<()> {
        if self.closed.load(Ordering::Relaxed) {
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
            self.reliable_dc.send(&Bytes::from(seg)).await?;
        }
        Ok(())
    }

    async fn recv_game_packet(&self) -> Result<Option<Vec<u8>>> {
        let mut rx = self.rx_in.lock().await;
        Ok(rx.recv().await)
    }

    async fn close(&self) {
        self.closed.store(true, Ordering::Relaxed);
        let _ = self.reliable_dc.close().await;
        let _ = self.pc.close().await;
    }

    fn label(&self) -> String {
        self.label_str.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nethernet_metadata_and_sdp_helpers() {
        let info = NetherNetJoinInfo {
            transport_layer: Some(2),
            nonce: Some("7e8a9b0c1d2e3f40".into()),
            version: Some("1.26.60".into()),
            protocol: Some(924),
            motd: Some("MineSive".into()),
            connection: None,
            ice_servers: None,
        };
        assert!(is_nethernet_join_metadata(&info));
        assert_eq!(derive_network_id(&info), 0x7e8a9b0c1d2e3f40u64.to_string());
        let sdp = "v=0\r\na=identity:abc\r\nm=application 9 UDP/DTLS/SCTP webrtc-datachannel\r\n";
        let stripped = strip_identity_from_sdp(sdp);
        assert!(!stripped.contains("a=identity:"));
        assert!(stripped.contains("m=application"));
    }
}
