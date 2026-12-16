pub mod nethernet;
pub mod raknet;
pub mod socks5_udp;

use anyhow::Result;
use async_trait::async_trait;

#[async_trait]
pub trait BedrockTransport: Send + Sync {
    /// Send a Bedrock game batch packet (starting with 0xFE or raw framed payload for NetherNet).
    async fn send_game_packet(&self, payload: Vec<u8>) -> Result<()>;
    /// Receive the next Bedrock game batch packet (None = closed cleanly).
    async fn recv_game_packet(&self) -> Result<Option<Vec<u8>>>;
    /// Close the transport cleanly.
    async fn close(&self);
    /// Transport description (e.g. "RakNet UDP" or "NetherNet HTTP").
    fn label(&self) -> String;
    /// Optional transport-level RTT in milliseconds (e.g. RakNet ConnectedPong).
    fn rtt_ms(&self) -> Option<i32> {
        None
    }
    /// Whether the underlying transport link (WebRTC DataChannel/PC or RakNet UDP) is closed/dead.
    fn is_closed(&self) -> bool {
        false
    }
    /// Timestamp (UTC ms) of the most recent frame/keepalive received from the remote peer.
    fn last_rx_ms(&self) -> i64 {
        0
    }
}
