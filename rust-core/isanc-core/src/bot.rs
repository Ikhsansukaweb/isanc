use crate::auth::crypto::{
    compress_batch, decompress_batch, BedrockCipher, ClientKeypair, CompressionAlg,
};
use crate::auth::msa::{
    authenticate_xbox_live, build_client_data_jwt, build_offline_auth, MsaDeviceCode,
};
use crate::bedrock::codec::{decode_batch_packets, encode_batch_packets, Reader};
use crate::bedrock::packets::{self, id, PROTOCOL_1_26_60};
use crate::features::autolava::{AutoLavaEngine, AutoLavaInvSnap, AutoLavaStep};
use crate::features::mc_text::{parse_mc_text, parse_money_token, ChatSegment};
use crate::features::notify::{is_friend_or_self, Notifier};
use crate::features::quarry::{QuarryAction, QuarryEngine};
use crate::features::schematic::SchematicEngine;
use crate::storage::{BotAutomation, BotPacing, BotSafety, DataStore};
use crate::transport::nethernet::{probe_nethernet_http, NetherNetIdentity, NetherNetTransport};
use crate::transport::raknet::RakNetTransport;
use crate::transport::socks5_udp::Socks5Config;
use crate::transport::BedrockTransport;
use crate::world::skins::{SkinEntry, SkinStore};
use crate::world::tracker::{PathPoint2D, PathPoint3D, Player2D, Player3D, Slice2D, World3DResult};
use crate::world::WorldTracker;
use anyhow::{bail, Result};
use chrono::Utc;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, VecDeque};
use std::net::{IpAddr, SocketAddr};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, RwLock};
use tokio::net::lookup_host;
use tokio::sync::mpsc;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BotConfig {
    pub username: String,
    pub host: String,
    pub port: u16,
    pub version: String,
    pub offline: bool,
    pub proxy_id: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InvSlot {
    pub empty: bool,
    pub name: String,
    pub display_name: String,
    pub display_color: String,
    pub lore: Vec<String>,
    pub count: i32,
    pub durability: i32,
    pub max_durability: i32,
    pub durability_percent: i32,
    #[serde(skip)]
    pub stack_id: i32,
    #[serde(skip)]
    pub network_id: i32,
}

impl InvSlot {
    pub fn to_json(&self) -> serde_json::Value {
        if self.empty {
            serde_json::Value::Null
        } else {
            serde_json::json!({
                "name": self.name,
                "displayName": self.display_name,
                "displayColor": self.display_color,
                "lore": self.lore,
                "count": self.count,
                "durability": if self.durability >= 0 { serde_json::json!(self.durability) } else { serde_json::Value::Null },
                "maxDurability": if self.max_durability >= 0 { serde_json::json!(self.max_durability) } else { serde_json::Value::Null },
                "durabilityPercent": if self.durability_percent >= 0 { serde_json::json!(self.durability_percent) } else { serde_json::Value::Null }
            })
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct SignEditorState {
    pub open: bool,
    pub is_front: bool,
    pub input_line: i32,
    pub opened_at: i64,
    pub x: i32,
    pub y: i32,
    pub z: i32,
    pub lines: [String; 4],
}

#[derive(Debug, Clone, Default)]
pub struct ModalFormState {
    pub open: bool,
    pub form_id: u32,
    pub kind: String,
    pub title: String,
    pub content: String,
    pub opened_at: i64,
    pub raw_json: serde_json::Value,
}

#[derive(Debug, Clone)]
pub struct TrackedPlayer {
    pub runtime_id: u64,
    pub uuid: String,
    pub name: String,
    pub x: f64,
    pub y: f64,
    pub z: f64,
    pub yaw: f32,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatLogEntry {
    pub system: bool,
    pub source: String,
    pub message: String,
    pub at: i64,
    pub segments: Vec<ChatSegment>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PacketLogEntry {
    pub at: i64,
    pub dir: String,
    pub name: String,
    pub summary: String,
}

#[derive(Debug, Clone, Default)]
pub struct BotStats {
    pub sold_money: i64,
    pub sold_stacks: i32,
    pub sell_runs: i32,
    pub paid_money: i64,
    pub pay_count: i32,
}

pub enum BotCmd {
    Disconnect,
    Reconnect,
    Chat(String),
    Move { x: f64, z: f64, duration_ms: u64 },
    Jump,
    Look { yaw: Option<f32>, pitch: Option<f32>, dyaw: f32, dpitch: f32 },
    Goto { x: f64, y: f64, z: f64 },
    SelectHotbar(u8),
    SwapSlots { src_zone: String, src_slot: u8, dst_zone: String, dst_slot: u8 },
    ContainerClick(u8),
    ContainerClose,
    SignSubmit { lines: [String; 4] },
    SignCancel,
    FormRespond(Option<String>),
    SellOnce,
    PayOnce,
    BreakBlock(i32, i32, i32),
    Attack,
    Place,
    Interact,
    Respawn,
}

pub struct BotState {
    pub id: String,
    pub config: BotConfig,
    pub status: String, // "connecting" | "spawned" | "disconnected" | "error"
    pub paused: bool,
    pub error: String,
    pub kick_reason: String,
    pub transport_label: String,
    pub msa_code: Option<MsaDeviceCode>,
    pub proxy_id: String,
    pub proxy_label: String,
    pub ping_ms: i32,
    pub connected_at_ms: i64,

    pub runtime_entity_id: u64,
    pub uuid: String,
    pub xuid: String,
    pub pos_x: f64,
    pub pos_y: f64,
    pub pos_z: f64,
    pub yaw: f32,
    pub pitch: f32,
    pub on_ground: bool,
    pub health: f64,
    pub food: f64,

    pub auto_eat: bool,
    pub afk: bool,
    pub auto_sell: bool,
    pub auto_pay: bool,
    pub auto_pay_target: String,
    pub auto_reconnect: bool,
    pub selected_hotbar_slot: u8,

    pub inventory: Vec<InvSlot>,
    pub armor: Vec<InvSlot>,
    pub offhand: InvSlot,
    pub container_open: bool,
    pub container_window_id: i8,
    pub container_type: String,
    pub container_slots: Vec<InvSlot>,

    pub sign_editor: SignEditorState,
    pub modal_form: ModalFormState,

    pub players: HashMap<u64, TrackedPlayer>,
    pub uuid_to_name: HashMap<String, String>,
    pub skins: SkinStore,
    pub world: WorldTracker,
    pub path: Vec<(f64, f64, f64)>,

    pub pacing: BotPacing,
    pub safety: BotSafety,
    pub automation: BotAutomation,
    pub quarry: QuarryEngine,
    pub autolava: AutoLavaEngine,
    pub schematic: SchematicEngine,
    pub stats: BotStats,

    pub chat: VecDeque<ChatLogEntry>,
    pub packet_logs: VecDeque<PacketLogEntry>,

    pub goto_target: Option<(f64, f64, f64)>,
    pub manual_move: Option<(f64, f64, i64)>,
    pub want_jump: bool,
    pub item_names: HashMap<i32, String>,
    pub next_stack_req_id: i32,
}

impl BotState {
    pub fn new(id: String, cfg: BotConfig, proxy_label: String) -> Self {
        let mut skins = SkinStore::new();
        skins.ensure_bot_default(&cfg.username, None);
        Self {
            id,
            proxy_id: cfg.proxy_id.clone().unwrap_or_default(),
            config: cfg,
            status: "connecting".into(),
            paused: false,
            error: String::new(),
            kick_reason: String::new(),
            transport_label: "Auto".into(),
            msa_code: None,
            proxy_label,
            ping_ms: -1,
            connected_at_ms: 0,
            runtime_entity_id: 0,
            uuid: String::new(),
            xuid: String::new(),
            pos_x: 0.0,
            pos_y: 64.0,
            pos_z: 0.0,
            yaw: 0.0,
            pitch: 0.0,
            on_ground: true,
            health: 20.0,
            food: 20.0,
            auto_eat: true,
            afk: false,
            auto_sell: false,
            auto_pay: false,
            auto_pay_target: String::new(),
            auto_reconnect: true,
            selected_hotbar_slot: 0,
            inventory: vec![InvSlot { empty: true, ..Default::default() }; 36],
            armor: vec![InvSlot { empty: true, ..Default::default() }; 4],
            offhand: InvSlot { empty: true, ..Default::default() },
            container_open: false,
            container_window_id: 0,
            container_type: String::new(),
            container_slots: Vec::new(),
            sign_editor: SignEditorState::default(),
            modal_form: ModalFormState::default(),
            players: HashMap::new(),
            uuid_to_name: HashMap::new(),
            skins,
            world: WorldTracker::new(),
            path: Vec::new(),
            pacing: BotPacing::default(),
            safety: BotSafety::default(),
            automation: BotAutomation::default(),
            quarry: QuarryEngine::new(),
            autolava: AutoLavaEngine::new(),
            schematic: SchematicEngine::new(),
            stats: BotStats::default(),
            chat: VecDeque::with_capacity(140),
            packet_logs: VecDeque::with_capacity(140),
            goto_target: None,
            manual_move: None,
            want_jump: false,
            item_names: HashMap::new(),
            next_stack_req_id: 1,
        }
    }

    pub fn push_chat(&mut self, system: bool, source: &str, message: &str, segments: Vec<ChatSegment>) {
        self.chat.push_back(ChatLogEntry {
            system,
            source: source.to_string(),
            message: message.to_string(),
            at: Utc::now().timestamp_millis(),
            segments,
        });
        while self.chat.len() > 120 {
            self.chat.pop_front();
        }
    }

    pub fn push_packet(&mut self, dir: &str, name: &str, summary: impl Into<String>) {
        self.packet_logs.push_back(PacketLogEntry {
            at: Utc::now().timestamp_millis(),
            dir: dir.to_string(),
            name: name.to_string(),
            summary: summary.into(),
        });
        while self.packet_logs.len() > 120 {
            self.packet_logs.pop_front();
        }
    }

    pub fn autolava_inv_snap(&self) -> AutoLavaInvSnap {
        let mut snap = AutoLavaInvSnap::default();
        for sl in &self.inventory {
            if sl.empty {
                snap.free_slots += 1;
                continue;
            }
            let nm = sl.name.to_ascii_lowercase();
            if nm == "bucket" {
                snap.empty_buckets += sl.count;
            } else if nm == "lava_bucket" {
                snap.lava_buckets += sl.count;
            } else if matches!(nm.as_str(), "dirt" | "cobblestone" | "netherrack" | "stone" | "cobbled_deepslate") {
                snap.bridge_blocks += sl.count;
            } else if nm.contains("carrot") || nm.contains("beef") || nm.contains("porkchop") || nm.contains("bread") || nm.contains("apple") {
                snap.food_count += sl.count;
            }
        }
        snap
    }

    pub fn to_snapshot_json(&self, global_friends: &[String], own_bots: &[String]) -> serde_json::Value {
        let uptime_sec = if self.connected_at_ms > 0 && self.status == "spawned" {
            ((Utc::now().timestamp_millis() - self.connected_at_ms) / 1000).max(0)
        } else {
            0
        };

        let mut nearby: Vec<serde_json::Value> = self
            .players
            .values()
            .map(|p| {
                let d = ((p.x - self.pos_x).powi(2)
                    + (p.y - self.pos_y).powi(2)
                    + (p.z - self.pos_z).powi(2))
                .sqrt();
                serde_json::json!({
                    "name": p.name,
                    "distance": (d * 10.0).round() / 10.0,
                    "trusted": is_friend_or_self(&p.name, global_friends, &self.safety.whitelist, own_bots)
                })
            })
            .collect();
        nearby.sort_by(|a, b| {
            a["distance"]
                .as_f64()
                .unwrap_or(9999.0)
                .partial_cmp(&b["distance"].as_f64().unwrap_or(9999.0))
                .unwrap_or(std::cmp::Ordering::Equal)
        });

        let inv_json: Vec<serde_json::Value> = self.inventory.iter().map(|s| s.to_json()).collect();
        let armor_json: Vec<serde_json::Value> = self.armor.iter().map(|s| s.to_json()).collect();
        let cont_slots: Vec<serde_json::Value> = self.container_slots.iter().map(|s| s.to_json()).collect();

        let mut mf_obj = serde_json::json!({
            "open": self.modal_form.open,
            "formId": self.modal_form.form_id,
            "type": self.modal_form.kind,
            "title": self.modal_form.title,
            "content": self.modal_form.content,
            "openedAt": self.modal_form.opened_at,
            "buttons": [],
            "elements": []
        });
        if self.modal_form.open {
            if let Some(btns) = self.modal_form.raw_json.get("buttons").and_then(|v| v.as_array()) {
                let arr: Vec<serde_json::Value> = btns
                    .iter()
                    .enumerate()
                    .map(|(i, b)| {
                        serde_json::json!({
                            "index": i,
                            "text": b.get("text").and_then(|t| t.as_str()).unwrap_or("")
                        })
                    })
                    .collect();
                mf_obj["buttons"] = serde_json::Value::Array(arr);
            }
            if let Some(els) = self.modal_form.raw_json.get("content").and_then(|v| v.as_array()) {
                let arr: Vec<serde_json::Value> = els
                    .iter()
                    .enumerate()
                    .map(|(i, e)| {
                        let mut o = e.clone();
                        if let Some(m) = o.as_object_mut() {
                            m.insert("index".into(), serde_json::json!(i));
                        }
                        o
                    })
                    .collect();
                mf_obj["elements"] = serde_json::Value::Array(arr);
            }
        }

        serde_json::json!({
            "id": self.id,
            "config": {
                "username": self.config.username,
                "host": self.config.host,
                "port": self.config.port,
                "version": self.config.version,
                "offline": self.config.offline,
            },
            "status": self.status,
            "paused": self.paused,
            "error": self.error,
            "kickReason": self.kick_reason,
            "transport": self.transport_label,
            "msaCode": self.msa_code,
            "proxyId": self.proxy_id,
            "proxyLabel": self.proxy_label,
            "pingMs": self.ping_ms,
            "renderDistance": self.world.render_distance,
            "uptimeSec": uptime_sec,
            "position": { "x": self.pos_x, "y": self.pos_y, "z": self.pos_z },
            "yaw": self.yaw,
            "pitch": self.pitch,
            "onGround": self.on_ground,
            "health": self.health,
            "food": self.food,
            "autoEat": self.auto_eat,
            "afk": self.afk,
            "autoSell": self.auto_sell,
            "autoPay": self.auto_pay,
            "autoPayTarget": self.auto_pay_target,
            "autoReconnect": self.auto_reconnect,
            "selectedHotbarSlot": self.selected_hotbar_slot,
            "inventory": inv_json,
            "armor": armor_json,
            "offhand": self.offhand.to_json(),
            "container": {
                "open": self.container_open,
                "windowType": self.container_type,
                "slots": cont_slots
            },
            "signEditor": {
                "open": self.sign_editor.open,
                "isFront": self.sign_editor.is_front,
                "inputLine": self.sign_editor.input_line,
                "openedAt": self.sign_editor.opened_at,
                "position": { "x": self.sign_editor.x, "y": self.sign_editor.y, "z": self.sign_editor.z },
                "lines": self.sign_editor.lines
            },
            "modalForm": mf_obj,
            "nearbyPlayers": nearby,
            "pacing": self.pacing,
            "safety": self.safety,
            "automation": self.automation,
            "schematic": self.schematic.snapshot(),
            "quarry": self.quarry.snapshot(),
            "autoLava": self.autolava.snapshot(),
            "stats": {
                "soldMoney": self.stats.sold_money,
                "soldStacks": self.stats.sold_stacks,
                "sellRuns": self.stats.sell_runs,
                "paidMoney": self.stats.paid_money,
                "payCount": self.stats.pay_count
            },
            "chat": self.chat.iter().collect::<Vec<_>>(),
            "packetLogs": self.packet_logs.iter().collect::<Vec<_>>()
        })
    }
}

pub struct BotInstance {
    pub id: String,
    pub username: String,
    pub state: Arc<Mutex<BotState>>,
    pub cmd_tx: mpsc::UnboundedSender<BotCmd>,
}

impl BotInstance {
    pub fn spawn(
        rt: &tokio::runtime::Handle,
        id: String,
        cfg: BotConfig,
        proxy_cfg: Option<Socks5Config>,
        proxy_label: String,
        store: Arc<RwLock<DataStore>>,
        notifier: Arc<Notifier>,
        auth_cache_dir: PathBuf,
        own_bots_fn: Arc<dyn Fn() -> Vec<String> + Send + Sync>,
    ) -> Arc<Self> {
        let username = cfg.username.clone();
        let state = Arc::new(Mutex::new(BotState::new(id.clone(), cfg, proxy_label)));
        let (cmd_tx, cmd_rx) = mpsc::unbounded_channel();
        let inst = Arc::new(Self {
            id: id.clone(),
            username,
            state: Arc::clone(&state),
            cmd_tx,
        });

        let st_clone = Arc::clone(&state);
        rt.spawn(async move {
            bot_actor_loop(
                st_clone,
                cmd_rx,
                proxy_cfg,
                store,
                notifier,
                auth_cache_dir,
                own_bots_fn,
            )
            .await;
        });
        inst
    }

    pub fn send(&self, cmd: BotCmd) {
        let _ = self.cmd_tx.send(cmd);
    }

    pub fn get_slice_2d(
        &self,
        half_size: i32,
        y_offset: i32,
        fixed_y: Option<i32>,
        global_friends: &[String],
        own_bots: &[String],
    ) -> Slice2D {
        let st = self.state.lock().unwrap();
        let players: Vec<Player2D> = st
            .players
            .values()
            .map(|p| Player2D {
                name: p.name.clone(),
                dx: (p.x - st.pos_x) as f32,
                dz: (p.z - st.pos_z) as f32,
                trusted: is_friend_or_self(&p.name, global_friends, &st.safety.whitelist, own_bots),
            })
            .collect();
        let path: Vec<PathPoint2D> = st
            .path
            .iter()
            .map(|&(px, _, pz)| PathPoint2D {
                dx: (px - st.pos_x) as f32,
                dz: (pz - st.pos_z) as f32,
            })
            .collect();
        st.world.build_slice_2d(
            st.pos_x,
            st.pos_y,
            st.pos_z,
            st.yaw,
            half_size,
            y_offset,
            fixed_y,
            players,
            path,
        )
    }

    pub fn get_world_3d(
        &self,
        radius: i32,
        y_below: i32,
        y_above: i32,
        cut_y: Option<i32>,
        global_friends: &[String],
        own_bots: &[String],
    ) -> World3DResult {
        let st = self.state.lock().unwrap();
        let bot_skin_hash = st
            .skins
            .get_hash(Some(&st.config.username), if st.uuid.is_empty() { None } else { Some(&st.uuid) });
        let players: Vec<Player3D> = st
            .players
            .values()
            .map(|p| Player3D {
                name: p.name.clone(),
                uuid: p.uuid.clone(),
                dx: (p.x - st.pos_x) as f32,
                dy: (p.y - st.pos_y) as f32,
                dz: (p.z - st.pos_z) as f32,
                yaw: p.yaw,
                trusted: is_friend_or_self(&p.name, global_friends, &st.safety.whitelist, own_bots),
                skin_hash: st.skins.get_hash(Some(&p.name), Some(&p.uuid)),
            })
            .collect();
        let path: Vec<PathPoint3D> = st
            .path
            .iter()
            .map(|&(px, py, pz)| PathPoint3D {
                dx: (px - st.pos_x) as f32,
                dy: (py - st.pos_y) as f32,
                dz: (pz - st.pos_z) as f32,
            })
            .collect();
        st.world.build_world_3d(
            st.pos_x,
            st.pos_y,
            st.pos_z,
            st.yaw,
            st.pitch,
            bot_skin_hash,
            radius,
            y_below,
            y_above,
            cut_y,
            players,
            path,
        )
    }

    pub fn get_skin(&self, username: Option<&str>, uuid: Option<&str>) -> SkinEntry {
        let st = self.state.lock().unwrap();
        st.skins
            .get(username, uuid)
            .cloned()
            .unwrap_or_else(|| st.skins.default_steve())
    }
}

struct SessionCodec {
    compression_enabled: bool,
    compression_alg: CompressionAlg,
    compression_threshold: usize,
    cipher: Option<BedrockCipher>,
    is_nethernet: bool,
}

impl SessionCodec {
    fn encode_packets(&mut self, pkts: &[Vec<u8>]) -> Result<Vec<u8>> {
        let raw_batch = encode_batch_packets(pkts);
        let compressed = if self.compression_enabled {
            compress_batch(
                &raw_batch,
                self.compression_alg,
                self.compression_threshold,
                true,
            )?
        } else {
            raw_batch
        };
        let body = if let Some(c) = self.cipher.as_mut() {
            c.encrypt(&compressed)
        } else {
            compressed
        };
        if self.is_nethernet {
            Ok(body)
        } else {
            let mut out = Vec::with_capacity(body.len() + 1);
            out.push(0xFE);
            out.extend_from_slice(&body);
            Ok(out)
        }
    }

    fn decode_frame(&mut self, frame: &[u8]) -> Result<Vec<(u32, Vec<u8>)>> {
        let payload = if !self.is_nethernet {
            if frame.first() != Some(&0xFE) {
                return Ok(Vec::new());
            }
            &frame[1..]
        } else if frame.first() == Some(&0xFE) {
            &frame[1..]
        } else {
            frame
        };
        if payload.is_empty() {
            return Ok(Vec::new());
        }
        let decrypted;
        let plain = if let Some(c) = self.cipher.as_mut() {
            decrypted = c.decrypt(payload)?;
            decrypted.as_slice()
        } else {
            payload
        };
        let raw_batch = if self.compression_enabled {
            decompress_batch(plain, self.compression_alg, true)?
        } else {
            plain.to_vec()
        };
        Ok(decode_batch_packets(&raw_batch)
            .into_iter()
            .map(|(pid, b)| (pid, b.to_vec()))
            .collect())
    }
}

async fn bot_actor_loop(
    state: Arc<Mutex<BotState>>,
    mut cmd_rx: mpsc::UnboundedReceiver<BotCmd>,
    proxy_cfg: Option<Socks5Config>,
    store: Arc<RwLock<DataStore>>,
    notifier: Arc<Notifier>,
    auth_cache_dir: PathBuf,
    own_bots_fn: Arc<dyn Fn() -> Vec<String> + Send + Sync>,
) {
    loop {
        let cfg = {
            let mut st = state.lock().unwrap();
            st.status = "connecting".into();
            st.error.clear();
            st.kick_reason.clear();
            st.msa_code = None;
            let msg = format!(
                "Menghubungkan ke {}:{} ({})...",
                st.config.host, st.config.port, st.config.username
            );
            st.push_chat(true, "System", &msg, vec![]);
            st.config.clone()
        };

        let run_res = run_single_session(
            &state,
            &mut cmd_rx,
            &cfg,
            proxy_cfg.as_ref(),
            &store,
            &notifier,
            &auth_cache_dir,
            &own_bots_fn,
        )
        .await;

        let (want_reconnect, delay_ms) = {
            let mut st = state.lock().unwrap();
            match run_res {
                Ok(true) => {
                    // Explicit user disconnect
                    st.status = "disconnected".into();
                    (false, 0)
                }
                Ok(false) => {
                    st.status = "disconnected".into();
                    (st.auto_reconnect, st.pacing.reconnect_delay_ms.max(2000) as u64)
                }
                Err(e) => {
                    let msg = e.to_string();
                    st.error = msg.clone();
                    st.status = "error".into();
                    st.push_chat(true, "Error", &format!("Koneksi gagal/putus: {}", msg), vec![]);
                    (st.auto_reconnect, st.pacing.reconnect_delay_ms.max(3000) as u64)
                }
            }
        };

        if !want_reconnect {
            break;
        }

        // Wait for reconnect delay or explicit Disconnect/Reconnect command
        let sleep = tokio::time::sleep(std::time::Duration::from_millis(delay_ms));
        tokio::pin!(sleep);
        let mut stop_now = false;
        loop {
            tokio::select! {
                _ = &mut sleep => break,
                cmd = cmd_rx.recv() => {
                    match cmd {
                        None | Some(BotCmd::Disconnect) => { stop_now = true; break; }
                        Some(BotCmd::Reconnect) => break,
                        _ => {}
                    }
                }
            }
        }
        if stop_now {
            break;
        }
    }
}

/// Runs one connection session. Returns `Ok(true)` if user requested explicit Disconnect.
async fn run_single_session(
    state: &Arc<Mutex<BotState>>,
    cmd_rx: &mut mpsc::UnboundedReceiver<BotCmd>,
    cfg: &BotConfig,
    proxy_cfg: Option<&Socks5Config>,
    store: &Arc<RwLock<DataStore>>,
    notifier: &Arc<Notifier>,
    auth_cache_dir: &PathBuf,
    own_bots_fn: &Arc<dyn Fn() -> Vec<String> + Send + Sync>,
) -> Result<bool> {
    // 1. Resolve host
    let addr: SocketAddr = lookup_host((cfg.host.as_str(), cfg.port))
        .await?
        .next()
        .ok_or_else(|| anyhow::anyhow!("DNS lookup gagal untuk {}:{}", cfg.host, cfg.port))?;
    let ip: IpAddr = addr.ip();

    // 2. Authenticate FIRST (Offline or Microsoft Xbox Live MSA + PlayFab + MC Services Multiplayer Token)
    // Required BEFORE NetherNet HTTP POST /v1/join/{networkId} because SDP `a=identity:` uses multiplayer_token + kp!
    let kp = ClientKeypair::generate();
    let identity = if cfg.offline {
        build_offline_auth(&cfg.username, &kp)?
    } else {
        let st_cb = Arc::clone(state);
        authenticate_xbox_live(&cfg.username, auth_cache_dir, &kp, move |dc| {
            let mut st = st_cb.lock().unwrap();
            st.status = "awaiting_auth".into();
            st.msa_code = Some(dc.clone());
            st.push_chat(
                true,
                "Xbox Auth",
                &format!("Buka {} dan masukkan kode: {}", dc.verification_uri, dc.user_code),
                vec![],
            );
        })
        .await?
    };

    {
        let mut st = state.lock().unwrap();
        st.status = "connecting".into();
        st.msa_code = None;
        st.uuid = identity.uuid.clone();
        st.xuid = identity.xuid.clone();
        st.skins
            .ensure_bot_default(&identity.display_name, Some(&identity.uuid));
    }

    // 3. Auto-detect NetherNet HTTP WebRTC vs RakNet UDP
    let nn_probe = probe_nethernet_http(&cfg.host, Some(ip), cfg.port, 3000).await;
    let mut proto_ver = PROTOCOL_1_26_60;
    let (transport, is_nethernet): (Arc<dyn BedrockTransport>, bool) =
        if nn_probe.supported {
            let info = nn_probe.info.as_ref().unwrap();
            if let Some(p) = info.protocol {
                if p > 0 {
                    proto_ver = p;
                }
            }
            let base_url = nn_probe.base_url.as_str();
            {
                let mut st = state.lock().unwrap();
                st.transport_label = "NetherNet WebRTC".into();
                st.push_chat(
                    true,
                    "System",
                    &format!("Server NetherNet terdeteksi ({}) — membuka WebRTC ICE+DTLS+SCTP (a=identity)...", base_url),
                    vec![],
                );
            }
            let nn_id = NetherNetIdentity {
                keypair: &kp,
                multiplayer_token: &identity.multiplayer_token,
                domain: "",
            };
            let t = NetherNetTransport::connect(base_url, info, Some(&nn_id)).await?;
            (Arc::new(t), true)
        } else {
            {
                let mut st = state.lock().unwrap();
                st.transport_label = if proxy_cfg.is_some() {
                    "RakNet UDP (SOCKS5)".into()
                } else {
                    "RakNet UDP".into()
                };
            }
            let t = RakNetTransport::connect(addr, proxy_cfg).await?;
            (Arc::new(t), false)
        };

    let client_jwt = build_client_data_jwt(
        &kp,
        &identity.display_name,
        &cfg.host,
        cfg.port,
        if cfg.version.is_empty() { "1.26.60" } else { &cfg.version },
    )?;

    // Bedrock 1.21.90+ / 1.26.60 Login Identity Envelope:
    // { Certificate: "{\"chain\":[clientIdentityJwt, ...mojangChain]}", AuthenticationType: 0|2, Token: multiplayerToken }
    let mut full_chain = Vec::with_capacity(identity.chain.len() + 1);
    if !identity.offline && !identity.client_identity_jwt.is_empty() {
        full_chain.push(identity.client_identity_jwt.clone());
    }
    full_chain.extend(identity.chain.iter().cloned());
    let cert_str = serde_json::json!({ "chain": full_chain }).to_string();
    let chain_json = serde_json::json!({
        "Certificate": cert_str,
        "AuthenticationType": if identity.offline { 2 } else { 0 },
        "Token": identity.multiplayer_token
    })
    .to_string();

    let mut codec = SessionCodec {
        compression_enabled: false,
        compression_alg: CompressionAlg::Flate,
        compression_threshold: 256,
        cipher: None,
        is_nethernet,
    };

    // 4. Send request_network_settings(proto_ver)
    let req_ns = packets::encode_request_network_settings(proto_ver);
    let framed = codec.encode_packets(&[req_ns])?;
    transport.send_game_packet(framed).await?;
    {
        state
            .lock()
            .unwrap()
            .push_packet("out", "request_network_settings", format!("protocol={}", proto_ver));
    }

    let mut tick_counter: u64 = 0;
    let mut phys_interval = tokio::time::interval(std::time::Duration::from_millis(50)); // 20Hz
    let mut last_ping_sent_ms: i64 = 0;
    let mut last_auto_tick_ms: i64 = 0;
    let mut login_sent = false;

    loop {
        tokio::select! {
            recv = transport.recv_game_packet() => {
                let frame = match recv? {
                    Some(f) => f,
                    None => {
                        transport.close().await;
                        return Ok(false);
                    }
                };
                let pkts = match codec.decode_frame(&frame) {
                    Ok(v) => v,
                    Err(e) => {
                        state.lock().unwrap().push_packet("in", "decode_err", e.to_string());
                        continue;
                    }
                };
                for (pid, body_vec) in pkts {
                    let body = body_vec.as_slice();
                    let mut replies: Vec<Vec<u8>> = Vec::new();

                    match pid {
                        id::NETWORK_SETTINGS => {
                            if let Ok(ns) = packets::decode_network_settings(body) {
                                codec.compression_enabled = true;
                                codec.compression_alg = CompressionAlg::from_u16(ns.compression_algorithm);
                                codec.compression_threshold = ns.compression_threshold as usize;
                                state.lock().unwrap().push_packet(
                                    "in",
                                    "network_settings",
                                    format!("alg={:?} thresh={}", codec.compression_alg, codec.compression_threshold),
                                );
                                if !login_sent {
                                    login_sent = true;
                                    replies.push(packets::encode_login(proto_ver, &chain_json, &client_jwt));
                                }
                            }
                        }
                        id::SERVER_TO_CLIENT_HANDSHAKE => {
                            let mut br = Reader::new(body);
                            if let Ok(jwt) = br.read_string() {
                                match kp.derive_session_cipher(&jwt) {
                                    Ok(c) => {
                                        codec.cipher = Some(c);
                                        replies.push(packets::encode_client_to_server_handshake());
                                        state.lock().unwrap().push_packet("in", "s2c_handshake", "AES-256-CFB8 active");
                                    }
                                    Err(e) => bail!("ECDH handshake gagal: {}", e),
                                }
                            }
                        }
                        id::RESOURCE_PACKS_INFO => {
                            replies.push(packets::encode_resource_pack_client_response(3)); // have_all_packs
                        }
                        id::RESOURCE_PACK_STACK => {
                            replies.push(packets::encode_resource_pack_client_response(4)); // completed
                            replies.push(packets::encode_client_cache_status(false));
                            let target_rd = store.read().unwrap().app_config.render_distance_target.clamp(4, 96);
                            replies.push(packets::encode_request_chunk_radius(target_rd));
                        }
                        id::START_GAME => {
                            if let Ok(sg) = packets::decode_start_game(body) {
                                let target_rd = store.read().unwrap().app_config.render_distance_target.clamp(4, 96);
                                {
                                    let mut st = state.lock().unwrap();
                                    st.runtime_entity_id = sg.runtime_entity_id;
                                    st.pos_x = sg.position[0] as f64;
                                    st.pos_y = sg.position[1] as f64;
                                    st.pos_z = sg.position[2] as f64;
                                    st.pitch = sg.pitch;
                                    st.yaw = sg.yaw;
                                    st.world.dimension = sg.dimension;
                                    st.status = "spawned".into();
                                    st.connected_at_ms = Utc::now().timestamp_millis();
                                    let spawn_msg = format!(
                                        "Spawned di ({:.1}, {:.1}, {:.1}) dim={}",
                                        st.pos_x, st.pos_y, st.pos_z, sg.dimension
                                    );
                                    st.push_chat(true, "System", &spawn_msg, vec![]);
                                    st.push_packet("in", "start_game", format!("eid={} dim={}", sg.runtime_entity_id, sg.dimension));
                                }
                                replies.push(packets::encode_client_cache_status(false));
                                replies.push(packets::encode_request_chunk_radius(target_rd));
                                replies.push(packets::encode_set_local_player_initialized(sg.runtime_entity_id));
                            }
                        }
                        id::PLAY_STATUS => {
                            let mut br = Reader::new(body);
                            if let Ok(ps) = br.read_i32_be() {
                                if ps == 3 {
                                    let rid = state.lock().unwrap().runtime_entity_id;
                                    if rid != 0 {
                                        replies.push(packets::encode_set_local_player_initialized(rid));
                                    }
                                }
                            }
                        }
                        id::DISCONNECT => {
                            let mut br = Reader::new(body);
                            let _reason_code = br.read_zigzag32().unwrap_or(0);
                            let hide = br.read_bool().unwrap_or(false);
                            let msg = if !hide {
                                br.read_string().unwrap_or_else(|_| "Disconnected by server".into())
                            } else {
                                "Disconnected by server".into()
                            };
                            {
                                let mut st = state.lock().unwrap();
                                st.kick_reason = msg.clone();
                                st.push_chat(true, "Disconnect", &msg, vec![]);
                            }
                            transport.close().await;
                            return Ok(false);
                        }
                        id::TEXT => {
                            if let Ok(txt) = packets::decode_text(body) {
                                let parsed = parse_mc_text(&txt.message, &txt.params);
                                let plain = parsed.plain.clone();
                                let low = plain.to_ascii_lowercase();
                                let mut record_sell: Option<i64> = None;
                                {
                                    let mut st = state.lock().unwrap();
                                    st.push_chat(txt.source_name.is_empty(), &txt.source_name, &plain, parsed.segments);
                                    if let Some(amt) = parse_money_token(&plain) {
                                        if low.contains("balance") || low.contains("saldo") {
                                            st.autolava.on_balance_detected(amt);
                                        } else if low.contains("sold") || low.contains("terjual") {
                                            st.stats.sold_money += amt;
                                            st.stats.sell_runs += 1;
                                            record_sell = Some(amt);
                                        }
                                    }
                                    if low.contains("delivered you") {
                                        // Parse delivered count for AutoLava
                                        let num: i32 = plain
                                            .split_whitespace()
                                            .find_map(|w| w.trim_matches(|c: char| !c.is_ascii_digit()).parse::<i32>().ok())
                                            .unwrap_or(1);
                                        st.autolava.on_delivery_chat(num);
                                    }
                                }
                                if let Some(amt) = record_sell {
                                    let bot_name = cfg.username.clone();
                                    store.write().unwrap().record_economy("sell", &bot_name, "", amt, 1, "Auto/Manual Sell");
                                }
                            }
                        }
                        id::MOVE_PLAYER => {
                            if let Ok(mp) = packets::decode_move_player(body) {
                                let mut st = state.lock().unwrap();
                                if mp.runtime_id == st.runtime_entity_id {
                                    st.pos_x = mp.position[0] as f64;
                                    st.pos_y = mp.position[1] as f64;
                                    st.pos_z = mp.position[2] as f64;
                                    st.pitch = mp.pitch;
                                    st.yaw = mp.yaw;
                                    st.on_ground = mp.on_ground;
                                } else if let Some(pl) = st.players.get_mut(&mp.runtime_id) {
                                    pl.x = mp.position[0] as f64;
                                    pl.y = mp.position[1] as f64;
                                    pl.z = mp.position[2] as f64;
                                    pl.yaw = mp.yaw;
                                }
                            }
                        }
                        id::ADD_PLAYER => {
                            let mut br = Reader::new(body);
                            if let (Ok(uuid), Ok(uname)) = (br.read_uuid(), br.read_string()) {
                                if let Ok(rid) = br.read_var_u64() {
                                    let _pfid = br.read_string().ok();
                                    if let Ok(pos) = br.read_vec3f() {
                                        let _vel = br.read_vec3f().ok();
                                        let _pitch = br.read_f32_le().unwrap_or(0.0);
                                        let yaw = br.read_f32_le().unwrap_or(0.0);
                                        let mut st = state.lock().unwrap();
                                        let ustr = uuid.to_string();
                                        st.uuid_to_name.insert(ustr.clone(), uname.clone());
                                        st.players.insert(
                                            rid,
                                            TrackedPlayer {
                                                runtime_id: rid,
                                                uuid: ustr,
                                                name: uname,
                                                x: pos[0] as f64,
                                                y: pos[1] as f64,
                                                z: pos[2] as f64,
                                                yaw,
                                            },
                                        );
                                    }
                                }
                            }
                        }
                        id::REMOVE_ENTITY => {
                            let mut br = Reader::new(body);
                            if let Ok(eid) = br.read_zigzag64() {
                                state.lock().unwrap().players.remove(&(eid as u64));
                            }
                        }
                        id::PLAYER_LIST => {
                            let recs = packets::decode_player_list(body);
                            let mut st = state.lock().unwrap();
                            for rec in recs {
                                if rec.is_add {
                                    st.uuid_to_name.insert(rec.uuid.clone(), rec.username.clone());
                                    st.skins.upsert(
                                        Some(&rec.username),
                                        Some(&rec.uuid),
                                        rec.width,
                                        rec.height,
                                        &rec.rgba,
                                        rec.is_persona,
                                    );
                                }
                            }
                        }
                        id::PLAYER_SKIN => {
                            if let Some(rec) = packets::decode_player_skin(body) {
                                let mut st = state.lock().unwrap();
                                let uname = st.uuid_to_name.get(&rec.uuid).cloned();
                                st.skins.upsert(
                                    uname.as_deref(),
                                    Some(&rec.uuid),
                                    rec.width,
                                    rec.height,
                                    &rec.rgba,
                                    rec.is_persona,
                                );
                            }
                        }
                        id::UPDATE_BLOCK => {
                            let mut br = Reader::new(body);
                            if let (Ok(x), Ok(y), Ok(z), Ok(rid)) = (
                                br.read_zigzag32(),
                                br.read_var_u32(),
                                br.read_zigzag32(),
                                br.read_var_u32(),
                            ) {
                                state.lock().unwrap().world.set_block(x, y as i32, z, rid);
                            }
                        }
                        id::LEVEL_CHUNK => {
                            let mut br = Reader::new(body);
                            if let (Ok(cx), Ok(cz), Ok(dim)) = (
                                br.read_zigzag32(),
                                br.read_zigzag32(),
                                br.read_zigzag32(),
                            ) {
                                if let Ok(sc_count) = br.read_var_u32() {
                                    if sc_count < 32 {
                                        let cache_en = br.read_bool().unwrap_or(false);
                                        if !cache_en {
                                            if let Ok(payload) = br.read_byte_array() {
                                                state.lock().unwrap().world.ingest_level_chunk(
                                                    cx,
                                                    cz,
                                                    dim,
                                                    sc_count as i32,
                                                    payload,
                                                );
                                            }
                                        }
                                    } else {
                                        // Request subchunks cleanly when server sends subchunk-request marker (-2 / 0xFFFFFFFE)
                                        let offsets: Vec<[i8; 3]> = (-4..16).map(|sy| [0i8, sy as i8, 0i8]).collect();
                                        replies.push(packets::encode_subchunk_request(dim, [cx, 0, cz], &offsets));
                                    }
                                }
                            }
                        }
                        id::SUBCHUNK => {
                            let mut br = Reader::new(body);
                            let cache_en = br.read_bool().unwrap_or(false);
                            if let (Ok(_dim), Ok(ox), Ok(oy), Ok(oz), Ok(cnt)) = (
                                br.read_zigzag32(),
                                br.read_zigzag32(),
                                br.read_zigzag32(),
                                br.read_zigzag32(),
                                br.read_u32_le(),
                            ) {
                                let mut st = state.lock().unwrap();
                                for _ in 0..cnt.min(64) {
                                    let (Ok(dx), Ok(dy), Ok(dz), Ok(res)) = (
                                        br.read_u8(),
                                        br.read_u8(),
                                        br.read_u8(),
                                        br.read_u8(),
                                    ) else { break };
                                    let payload = br.read_byte_array().unwrap_or(&[]);
                                    let _hm_type = br.read_u8().ok();
                                    if _hm_type == Some(1) {
                                        let _ = br.skip(256);
                                    }
                                    let _ = br.read_u8(); // render heightmap type
                                    if cache_en {
                                        let _ = br.read_u64_le();
                                    }
                                    if res == 1 && !payload.is_empty() {
                                        st.world.ingest_subchunk(
                                            ox + (dx as i8 as i32),
                                            oy + (dy as i8 as i32),
                                            oz + (dz as i8 as i32),
                                            payload,
                                        );
                                    }
                                }
                            }
                        }
                        id::CHUNK_RADIUS_UPDATE => {
                            let mut br = Reader::new(body);
                            if let Ok(rd) = br.read_zigzag32() {
                                state.lock().unwrap().world.render_distance = rd;
                            }
                        }
                        id::CHANGE_DIMENSION => {
                            let mut br = Reader::new(body);
                            if let Ok(dim) = br.read_zigzag32() {
                                let mut st = state.lock().unwrap();
                                st.world.dimension = dim;
                                st.world.clear();
                            }
                        }
                        id::CONTAINER_OPEN => {
                            let mut br = Reader::new(body);
                            if let (Ok(wid), Ok(wtype)) = (br.read_u8(), br.read_u8()) {
                                let mut st = state.lock().unwrap();
                                st.container_open = true;
                                st.container_window_id = wid as i8;
                                st.container_type = format!("type_{}", wtype);
                                st.container_slots = vec![InvSlot { empty: true, ..Default::default() }; 54];
                            }
                        }
                        id::CONTAINER_CLOSE => {
                            let mut st = state.lock().unwrap();
                            st.container_open = false;
                            st.container_slots.clear();
                        }
                        id::OPEN_SIGN => {
                            let mut br = Reader::new(body);
                            if let (Ok(x), Ok(y), Ok(z), Ok(is_front)) = (
                                br.read_zigzag32(),
                                br.read_var_u32(),
                                br.read_zigzag32(),
                                br.read_bool(),
                            ) {
                                let mut st = state.lock().unwrap();
                                st.sign_editor = SignEditorState {
                                    open: true,
                                    is_front,
                                    input_line: 0,
                                    opened_at: Utc::now().timestamp_millis(),
                                    x,
                                    y: y as i32,
                                    z,
                                    lines: Default::default(),
                                };
                            }
                        }
                        id::MODAL_FORM_REQUEST => {
                            let mut br = Reader::new(body);
                            if let (Ok(fid), Ok(json_str)) = (br.read_var_u32(), br.read_string()) {
                                let v: serde_json::Value = serde_json::from_str(&json_str).unwrap_or_default();
                                let mut st = state.lock().unwrap();
                                st.modal_form = ModalFormState {
                                    open: true,
                                    form_id: fid,
                                    kind: v.get("type").and_then(|s| s.as_str()).unwrap_or("form").to_string(),
                                    title: v.get("title").and_then(|s| s.as_str()).unwrap_or("").to_string(),
                                    content: v.get("content").and_then(|s| s.as_str()).unwrap_or("").to_string(),
                                    opened_at: Utc::now().timestamp_millis(),
                                    raw_json: v,
                                };
                            }
                        }
                        id::CLIENTBOUND_CLOSE_FORM => {
                            state.lock().unwrap().modal_form.open = false;
                        }
                        id::SET_HEALTH => {
                            let mut br = Reader::new(body);
                            if let Ok(hp) = br.read_zigzag32() {
                                state.lock().unwrap().health = hp as f64;
                            }
                        }
                        id::NETWORK_STACK_LATENCY => {
                            let mut br = Reader::new(body);
                            if let (Ok(ts), Ok(needs_resp)) = (br.read_u64_le(), br.read_u8()) {
                                if needs_resp != 0 {
                                    replies.push(packets::encode_network_stack_latency(ts, 0));
                                } else if last_ping_sent_ms > 0 {
                                    let rtt = (Utc::now().timestamp_millis() - last_ping_sent_ms).clamp(1, 9999) as i32;
                                    state.lock().unwrap().ping_ms = rtt;
                                }
                            }
                        }
                        _ => {}
                    }

                    if !replies.is_empty() {
                        if let Ok(out) = codec.encode_packets(&replies) {
                            let _ = transport.send_game_packet(out).await;
                        }
                    }
                }
            }

            cmd = cmd_rx.recv() => {
                let Some(c) = cmd else {
                    transport.close().await;
                    return Ok(true);
                };
                let mut outgoing: Vec<Vec<u8>> = Vec::new();
                match c {
                    BotCmd::Disconnect => {
                        transport.close().await;
                        return Ok(true);
                    }
                    BotCmd::Reconnect => {
                        transport.close().await;
                        return Ok(false);
                    }
                    BotCmd::Chat(msg) => {
                        let m = msg.trim().to_string();
                        if m.starts_with('/') {
                            outgoing.push(packets::encode_command_request(&m));
                        } else {
                            let (src, xuid) = {
                                let st = state.lock().unwrap();
                                (st.config.username.clone(), st.xuid.clone())
                            };
                            outgoing.push(packets::encode_text_chat(&src, &m, &xuid));
                        }
                    }
                    BotCmd::Move { x, z, duration_ms } => {
                        let until = Utc::now().timestamp_millis() + duration_ms.clamp(50, 5000) as i64;
                        state.lock().unwrap().manual_move = Some((x, z, until));
                    }
                    BotCmd::Jump => {
                        state.lock().unwrap().want_jump = true;
                    }
                    BotCmd::Look { yaw, pitch, dyaw, dpitch } => {
                        let mut st = state.lock().unwrap();
                        if let Some(y) = yaw { st.yaw = y; } else { st.yaw = (st.yaw + dyaw) % 360.0; }
                        if let Some(p) = pitch { st.pitch = p.clamp(-89.0, 89.0); } else { st.pitch = (st.pitch + dpitch).clamp(-89.0, 89.0); }
                    }
                    BotCmd::Goto { x, y, z } => {
                        let mut st = state.lock().unwrap();
                        st.goto_target = Some((x, y, z));
                        st.path = vec![(x, y, z)];
                    }
                    BotCmd::SelectHotbar(slot) => {
                        let sl = slot.min(8);
                        state.lock().unwrap().selected_hotbar_slot = sl;
                        outgoing.push(packets::encode_player_hotbar(sl as u32));
                    }
                    BotCmd::SwapSlots { src_zone, src_slot, dst_zone, dst_slot } => {
                        let mut st = state.lock().unwrap();
                        let (src_cid, src_sid, src_cnt) = resolve_zone(&st, &src_zone, src_slot);
                        let (dst_cid, dst_sid, dst_empty) = resolve_zone_dst(&st, &dst_zone, dst_slot);
                        let req_id = st.next_stack_req_id;
                        st.next_stack_req_id += 2;
                        outgoing.push(packets::encode_item_stack_move(
                            req_id,
                            !dst_empty,
                            src_cnt.max(1) as u8,
                            src_cid,
                            src_slot,
                            src_sid,
                            dst_cid,
                            dst_slot,
                            dst_sid,
                        ));
                        // Optimistically swap in local snapshot for crisp UI feedback
                        swap_local_slots(&mut st, &src_zone, src_slot, &dst_zone, dst_slot);
                    }
                    BotCmd::ContainerClick(slot) => {
                        let mut st = state.lock().unwrap();
                        let req_id = st.next_stack_req_id;
                        st.next_stack_req_id += 2;
                        let sid = st.container_slots.get(slot as usize).map(|s| s.stack_id).unwrap_or(0);
                        outgoing.push(packets::encode_item_stack_move(req_id, false, 64, 7, slot, sid, 59, 0, 0));
                    }
                    BotCmd::ContainerClose => {
                        let wid = {
                            let mut st = state.lock().unwrap();
                            st.container_open = false;
                            st.container_window_id
                        };
                        outgoing.push(packets::encode_container_close(wid));
                    }
                    BotCmd::SignSubmit { lines } => {
                        let mut st = state.lock().unwrap();
                        st.sign_editor.lines = lines.clone();
                        st.sign_editor.open = false;
                        st.push_chat(true, "Sign", &format!("Sign dikirim: {}", lines.join(" | ")), vec![]);
                    }
                    BotCmd::SignCancel => {
                        state.lock().unwrap().sign_editor.open = false;
                    }
                    BotCmd::FormRespond(data) => {
                        let fid = {
                            let mut st = state.lock().unwrap();
                            st.modal_form.open = false;
                            st.modal_form.form_id
                        };
                        outgoing.push(packets::encode_modal_form_response(fid, data.as_deref()));
                    }
                    BotCmd::SellOnce => {
                        outgoing.push(packets::encode_command_request("/sell"));
                    }
                    BotCmd::PayOnce => {
                        let target = state.lock().unwrap().auto_pay_target.clone();
                        if !target.is_empty() {
                            outgoing.push(packets::encode_command_request(&format!("/pay {} 1000", target)));
                        }
                    }
                    BotCmd::BreakBlock(x, y, z) => {
                        state.lock().unwrap().world.set_block(x, y, z, crate::world::PALETTE.air_runtime_id);
                    }
                    BotCmd::Respawn => {
                        outgoing.push(packets::encode_command_request("/spawn"));
                    }
                    BotCmd::Attack | BotCmd::Place | BotCmd::Interact => {}
                }
                if !outgoing.is_empty() {
                    if let Ok(out) = codec.encode_packets(&outgoing) {
                        let _ = transport.send_game_packet(out).await;
                    }
                }
            }

            _ = phys_interval.tick() => {
                tick_counter += 1;
                let now_ms = Utc::now().timestamp_millis();
                let mut outgoing: Vec<Vec<u8>> = Vec::new();
                let mut alert_msg: Option<(String, String, String)> = None;
                let do_auto_tick = now_ms - last_auto_tick_ms >= 250;
                let (global_friends, own_bots) = if do_auto_tick {
                    (
                        store.read().unwrap().app_config.friends.clone(),
                        own_bots_fn(),
                    )
                } else {
                    (Vec::new(), Vec::new())
                };

                {
                    let mut st = state.lock().unwrap();
                    if st.status == "spawned" && !st.paused {
                        let mut mv_x = 0.0f32;
                        let mut mv_z = 0.0f32;

                        // Manual WASD move
                        if let Some((mx, mz, until)) = st.manual_move {
                            if now_ms < until {
                                mv_x = mx as f32;
                                mv_z = mz as f32;
                            } else {
                                st.manual_move = None;
                            }
                        } else if let Some((gx, _gy, gz)) = st.goto_target {
                            let dx = gx - st.pos_x;
                            let dz = gz - st.pos_z;
                            let dist = (dx * dx + dz * dz).sqrt();
                            if dist < 0.35 {
                                st.goto_target = None;
                                st.path.clear();
                            } else {
                                let step = 0.215f64.min(dist);
                                st.pos_x += (dx / dist) * step;
                                st.pos_z += (dz / dist) * step;
                                st.yaw = (-dx).atan2(dz).to_degrees() as f32;
                                mv_z = 1.0;
                            }
                        }

                        if mv_x.abs() > 0.01 || mv_z.abs() > 0.01 {
                            let rad = (st.yaw as f64).to_radians();
                            let fx = -rad.sin();
                            let fz = rad.cos();
                            let rx = rad.cos();
                            let rz = rad.sin();
                            let speed = 0.215f64;
                            st.pos_x += (fx * mv_z as f64 + rx * mv_x as f64) * speed;
                            st.pos_z += (fz * mv_z as f64 + rz * mv_x as f64) * speed;
                        }

                        let jumping = st.want_jump;
                        st.want_jump = false;
                        if jumping {
                            st.pos_y += 0.42;
                        }

                        outgoing.push(packets::encode_player_auth_input(
                            st.pitch,
                            st.yaw,
                            [st.pos_x as f32, st.pos_y as f32, st.pos_z as f32],
                            [mv_x, mv_z],
                            [0.0, 0.0, 0.0],
                            tick_counter,
                            jumping,
                            false,
                            st.on_ground,
                        ));

                        // Periodic 250ms automation & safety tick
                        if do_auto_tick {
                            last_auto_tick_ms = now_ms;

                            // 1) Safety Shield stranger check (respects Global Friends + .Geyser prefix + own bots)
                            let rad = st.safety.stranger_radius.max(4) as f64;
                            for pl in st.players.values() {
                                if is_friend_or_self(&pl.name, &global_friends, &st.safety.whitelist, &own_bots) {
                                    continue;
                                }
                                let dist = ((pl.x - st.pos_x).powi(2) + (pl.z - st.pos_z).powi(2)).sqrt();
                                if dist <= rad {
                                    let key = format!("stranger:{}:{}", st.id, crate::features::notify::normalize_player_name(&pl.name));
                                    alert_msg = Some((
                                        format!("Stranger terdeteksi ({})", st.config.username),
                                        format!("Pemain '{}' berada {:.1}m dari bot.", pl.name, dist),
                                        key,
                                    ));
                                    if st.safety.stranger_action == "home" && !st.safety.home_command.is_empty() {
                                        outgoing.push(packets::encode_command_request(&st.safety.home_command));
                                    }
                                    break;
                                }
                            }

                            // 2) Quarry 3x3x1 Vertical Shard Pickaxe tick
                            if st.quarry.state == "running" {
                                let bx = st.pos_x;
                                let by = st.pos_y;
                                let bz = st.pos_z;
                                let act = {
                                    // Borrow world & quarry separately via raw destructuring
                                    let BotState { ref mut quarry, ref world, .. } = *st;
                                    quarry.next_action(world, bx, by, bz)
                                };
                                match act {
                                    QuarryAction::WalkTo(tx, ty, tz) => {
                                        st.goto_target = Some((tx, ty, tz));
                                    }
                                    QuarryAction::BreakBlock(x, y, z) => {
                                        st.world.set_block(x, y, z, crate::world::PALETTE.air_runtime_id);
                                    }
                                    QuarryAction::PlaceBridge(x, y, z) => {
                                        if let Some(stone) = crate::world::PALETTE.find_first_state("cobblestone") {
                                            st.world.set_block(x, y, z, stone);
                                        }
                                    }
                                    QuarryAction::Pause(reason) => {
                                        st.push_chat(true, "Quarry", &format!("Quarry dijeda: {}", reason), vec![]);
                                    }
                                    QuarryAction::Complete => {
                                        st.push_chat(true, "Quarry", "Quarry selesai!", vec![]);
                                    }
                                    QuarryAction::None => {}
                                }
                            }

                            // 3) Auto Lava tick
                            if st.autolava.running {
                                let inv_snap = st.autolava_inv_snap();
                                let bx = st.pos_x;
                                let by = st.pos_y;
                                let bz = st.pos_z;
                                let step = {
                                    let BotState { ref mut autolava, ref world, .. } = *st;
                                    autolava.tick(now_ms, world, bx, by, bz, inv_snap)
                                };
                                match step {
                                    AutoLavaStep::SendCommand(cmd) => {
                                        outgoing.push(packets::encode_command_request(&cmd));
                                    }
                                    AutoLavaStep::WalkTo(tx, ty, tz) => {
                                        st.goto_target = Some((tx, ty, tz));
                                    }
                                    AutoLavaStep::ScoopSource(x, y, z) => {
                                        st.world.set_block(x, y, z, crate::world::PALETTE.air_runtime_id);
                                    }
                                    AutoLavaStep::BridgeAt(x, y, z) => {
                                        if let Some(dirt) = crate::world::PALETTE.find_first_state("dirt") {
                                            st.world.set_block(x, y, z, dirt);
                                        }
                                    }
                                    AutoLavaStep::SellAll => {
                                        outgoing.push(packets::encode_command_request("/sell"));
                                    }
                                    AutoLavaStep::PayHalfProfit(amt) => {
                                        if !st.auto_pay_target.is_empty() && amt > 0 {
                                            outgoing.push(packets::encode_command_request(&format!(
                                                "/pay {} {}",
                                                st.auto_pay_target, amt
                                            )));
                                        }
                                    }
                                    AutoLavaStep::Idle => {}
                                }
                            }

                            // 4) Ping heartbeat every 5s
                            if now_ms - last_ping_sent_ms >= 5000 {
                                last_ping_sent_ms = now_ms;
                                outgoing.push(packets::encode_network_stack_latency((now_ms as u64) * 1_000_000, 1));
                            }
                        }
                    }
                }

                if let Some((title, body, key)) = alert_msg {
                    let app_cfg = store.read().unwrap().app_config.clone();
                    let n = Arc::clone(notifier);
                    tokio::spawn(async move {
                        n.send_alert(&app_cfg, &title, &body, &key).await;
                    });
                }

                if !outgoing.is_empty() {
                    if let Ok(out) = codec.encode_packets(&outgoing) {
                        let _ = transport.send_game_packet(out).await;
                    }
                }
            }
        }
    }
}

fn zone_to_container_id(zone: &str) -> u8 {
    match zone {
        "armor" => 6,
        "offhand" => 34,
        "container" => 7,
        _ => 12, // hotbar_and_inventory
    }
}

fn resolve_zone(st: &BotState, zone: &str, slot: u8) -> (u8, i32, i32) {
    let cid = zone_to_container_id(zone);
    let sl = match zone {
        "armor" => st.armor.get(slot as usize),
        "offhand" => Some(&st.offhand),
        "container" => st.container_slots.get(slot as usize),
        _ => st.inventory.get(slot as usize),
    };
    match sl {
        Some(s) if !s.empty => (cid, s.stack_id, s.count),
        _ => (cid, 0, 1),
    }
}

fn resolve_zone_dst(st: &BotState, zone: &str, slot: u8) -> (u8, i32, bool) {
    let cid = zone_to_container_id(zone);
    let sl = match zone {
        "armor" => st.armor.get(slot as usize),
        "offhand" => Some(&st.offhand),
        "container" => st.container_slots.get(slot as usize),
        _ => st.inventory.get(slot as usize),
    };
    match sl {
        Some(s) if !s.empty => (cid, s.stack_id, false),
        _ => (cid, 0, true),
    }
}

fn swap_local_slots(st: &mut BotState, z1: &str, s1: u8, z2: &str, s2: u8) {
    let take_slot = |st: &mut BotState, z: &str, s: u8| -> InvSlot {
        match z {
            "armor" => st.armor.get(s as usize).cloned().unwrap_or_default(),
            "offhand" => st.offhand.clone(),
            "container" => st.container_slots.get(s as usize).cloned().unwrap_or_default(),
            _ => st.inventory.get(s as usize).cloned().unwrap_or_default(),
        }
    };
    let set_slot = |st: &mut BotState, z: &str, s: u8, v: InvSlot| {
        match z {
            "armor" => {
                if let Some(x) = st.armor.get_mut(s as usize) {
                    *x = v;
                }
            }
            "offhand" => st.offhand = v,
            "container" => {
                if let Some(x) = st.container_slots.get_mut(s as usize) {
                    *x = v;
                }
            }
            _ => {
                if let Some(x) = st.inventory.get_mut(s as usize) {
                    *x = v;
                }
            }
        }
    };
    let a = take_slot(st, z1, s1);
    let b = take_slot(st, z2, s2);
    set_slot(st, z1, s1, b);
    set_slot(st, z2, s2, a);
}

#[cfg(test)]
mod live_tests {
    use super::*;

    #[tokio::test]
    #[ignore]
    async fn live_minesive_nethernet_smoke() {
        let data_dir = PathBuf::from("/home/ikhsan/Documents/isanc/data");
        let auth_cache = data_dir.join("auth_cache");
        let kp = ClientKeypair::generate();
        let ident = authenticate_xbox_live("isan8", &auth_cache, &kp, |dc| {
            println!("MSA DEVICE CODE: {} ({})", dc.user_code, dc.verification_uri);
        })
        .await
        .expect("Xbox Live + PlayFab + MC Services auth failed");
        println!(
            "AUTH OK: name={} uuid={} xuid={} chain_len={} mp_tok_len={}",
            ident.display_name,
            ident.uuid,
            ident.xuid,
            ident.chain.len(),
            ident.multiplayer_token.len()
        );
        assert!(
            !ident.multiplayer_token.is_empty(),
            "multiplayer_token MUST NOT be empty for NetherNet!"
        );

        let addr: SocketAddr = lookup_host(("minesive.com", 19132))
            .await
            .expect("dns")
            .next()
            .expect("ip");
        let probe = probe_nethernet_http("minesive.com", Some(addr.ip()), 19132, 4000).await;
        println!("PROBE: supported={} base={} info={:?}", probe.supported, probe.base_url, probe.info);
        assert!(probe.supported, "minesive.com should support NetherNet");

        let info = probe.info.as_ref().unwrap();
        let nn_id = NetherNetIdentity {
            keypair: &kp,
            multiplayer_token: &ident.multiplayer_token,
            domain: "",
        };
        let t = NetherNetTransport::connect(&probe.base_url, info, Some(&nn_id))
            .await
            .expect("NetherNetTransport::connect failed");
        println!("NETHERNET CONNECTED!! label={}", t.label());

        let proto = info.protocol.unwrap_or(PROTOCOL_1_26_60);
        let mut codec = SessionCodec {
            compression_enabled: false,
            compression_alg: CompressionAlg::Flate,
            compression_threshold: 256,
            cipher: None,
            is_nethernet: true,
        };
        let req_ns = packets::encode_request_network_settings(proto);
        let framed = codec.encode_packets(&[req_ns]).unwrap();
        t.send_game_packet(framed).await.expect("send req_ns");
        let resp = tokio::time::timeout(std::time::Duration::from_secs(6), t.recv_game_packet())
            .await
            .expect("timeout waiting for network_settings")
            .expect("recv err")
            .expect("closed");
        let pkts = codec.decode_frame(&resp).expect("decode network_settings");
        println!("RECEIVED {} PACKETS FROM MINESIVE! first pid={:?}", pkts.len(), pkts.first().map(|p| p.0));
        assert_eq!(pkts.first().map(|p| p.0), Some(id::NETWORK_SETTINGS));

        let ns = packets::decode_network_settings(&pkts[0].1).expect("decode ns");
        println!("NETWORK_SETTINGS: alg={} thresh={}", ns.compression_algorithm, ns.compression_threshold);
        codec.compression_enabled = true;
        codec.compression_alg = CompressionAlg::from_u16(ns.compression_algorithm);
        codec.compression_threshold = ns.compression_threshold as usize;

        let mut full_chain = Vec::new();
        full_chain.push(ident.client_identity_jwt.clone());
        full_chain.extend(ident.chain.iter().cloned());
        let cert_str = serde_json::json!({ "chain": full_chain }).to_string();
        let chain_json = serde_json::json!({
            "Certificate": cert_str,
            "AuthenticationType": 0,
            "Token": ident.multiplayer_token
        })
        .to_string();
        let client_jwt = build_client_data_jwt(&kp, &ident.display_name, "minesive.com", 19132, "1.26.60").unwrap();
        let login_pkt = packets::encode_login(proto, &chain_json, &client_jwt);
        t.send_game_packet(codec.encode_packets(&[login_pkt]).unwrap()).await.expect("send login");

        let mut got_spawn = false;
        for _ in 0..40 {
            let Ok(Ok(Some(fr))) = tokio::time::timeout(std::time::Duration::from_secs(5), t.recv_game_packet()).await else {
                break;
            };
            let decoded = match codec.decode_frame(&fr) {
                Ok(v) => v,
                Err(e) => {
                    println!("DECODE ERR: {e}");
                    break;
                }
            };
            for (pid, body) in decoded {
                println!("RX pid={pid} len={}", body.len());
                match pid {
                    id::SERVER_TO_CLIENT_HANDSHAKE => {
                        let mut br = Reader::new(&body);
                        let jwt = br.read_string().unwrap();
                        codec.cipher = Some(kp.derive_session_cipher(&jwt).expect("ecdh"));
                        let out = codec.encode_packets(&[packets::encode_client_to_server_handshake()]).unwrap();
                        t.send_game_packet(out).await.unwrap();
                        println!("SENT C2S HANDSHAKE (AES-256-CFB8 ACTIVE!)");
                    }
                    id::RESOURCE_PACKS_INFO => {
                        let out = codec.encode_packets(&[packets::encode_resource_pack_client_response(3)]).unwrap();
                        t.send_game_packet(out).await.unwrap();
                    }
                    id::RESOURCE_PACK_STACK => {
                        let out = codec.encode_packets(&[
                            packets::encode_resource_pack_client_response(4),
                            packets::encode_client_cache_status(false),
                            packets::encode_request_chunk_radius(16),
                        ]).unwrap();
                        t.send_game_packet(out).await.unwrap();
                    }
                    id::START_GAME => {
                        let sg = packets::decode_start_game(&body).expect("start_game");
                        println!("SPAWNED ON MINESIVE!! pos={:?} dim={}", sg.position, sg.dimension);
                        got_spawn = true;
                        break;
                    }
                    id::DISCONNECT => {
                        let mut br = Reader::new(&body);
                        let rc = br.read_zigzag32().unwrap_or(0);
                        let hide = br.read_bool().unwrap_or(false);
                        let msg = if !hide { br.read_string().unwrap_or_default() } else { String::new() };
                        println!("DISCONNECT reason={rc} msg={msg}");
                        break;
                    }
                    _ => {}
                }
            }
            if got_spawn { break; }
        }
        t.close().await;
        assert!(got_spawn, "Expected START_GAME from minesive.com");
    }

    #[tokio::test]
    #[ignore]
    async fn live_donutsmp_smoke() {
        let data_dir = PathBuf::from("/home/ikhsan/Documents/isanc/data");
        let auth_cache = data_dir.join("auth_cache");
        let kp = ClientKeypair::generate();
        let ident = authenticate_xbox_live("isan8", &auth_cache, &kp, |dc| {
            println!("MSA DEVICE CODE: {} ({})", dc.user_code, dc.verification_uri);
        })
        .await
        .expect("auth failed");
        println!("AUTH OK: {} (mp_tok_len={})", ident.display_name, ident.multiplayer_token.len());

        let addr: SocketAddr = lookup_host(("Donutsmp.net", 19132)).await.unwrap().next().unwrap();
        let probe = probe_nethernet_http("Donutsmp.net", Some(addr.ip()), 19132, 4000).await;
        println!("DONUTSMP PROBE: supported={} base={} info={:?}", probe.supported, probe.base_url, probe.info);
        let info = probe.info.as_ref().expect("donut info");
        let proto = info.protocol.unwrap_or(PROTOCOL_1_26_60);

        let nn_id = NetherNetIdentity {
            keypair: &kp,
            multiplayer_token: &ident.multiplayer_token,
            domain: "",
        };
        let t = NetherNetTransport::connect(&probe.base_url, info, Some(&nn_id))
            .await
            .expect("DonutSMP NetherNet connect failed");
        println!("DONUTSMP NETHERNET CONNECTED! label={}", t.label());

        let mut codec = SessionCodec {
            compression_enabled: false,
            compression_alg: CompressionAlg::Flate,
            compression_threshold: 256,
            cipher: None,
            is_nethernet: true,
        };
        let req_ns = packets::encode_request_network_settings(proto);
        t.send_game_packet(codec.encode_packets(&[req_ns]).unwrap()).await.unwrap();
        let resp = tokio::time::timeout(std::time::Duration::from_secs(6), t.recv_game_packet())
            .await.expect("ns timeout").expect("recv").expect("closed");
        let pkts = codec.decode_frame(&resp).expect("decode ns");
        let ns = packets::decode_network_settings(&pkts[0].1).expect("ns");
        println!("DONUTSMP NETWORK_SETTINGS: alg={} thresh={}", ns.compression_algorithm, ns.compression_threshold);
        codec.compression_enabled = true;
        codec.compression_alg = CompressionAlg::from_u16(ns.compression_algorithm);
        codec.compression_threshold = ns.compression_threshold as usize;

        let mut full_chain = vec![ident.client_identity_jwt.clone()];
        full_chain.extend(ident.chain.iter().cloned());
        let cert_str = serde_json::json!({ "chain": full_chain }).to_string();
        let chain_json = serde_json::json!({
            "Certificate": cert_str,
            "AuthenticationType": 0,
            "Token": ident.multiplayer_token
        }).to_string();
        let client_jwt = build_client_data_jwt(&kp, &ident.display_name, "Donutsmp.net", 19132, "1.26.60").unwrap();
        t.send_game_packet(codec.encode_packets(&[packets::encode_login(proto, &chain_json, &client_jwt)]).unwrap()).await.unwrap();

        for _ in 0..40 {
            let Ok(Ok(Some(fr))) = tokio::time::timeout(std::time::Duration::from_secs(5), t.recv_game_packet()).await else {
                println!("RECV TIMEOUT");
                break;
            };
            let decoded = match codec.decode_frame(&fr) {
                Ok(v) => v,
                Err(e) => { println!("DECODE ERR: {e}"); break; }
            };
            let mut done = false;
            for (pid, body) in decoded {
                println!("DONUT RX pid={pid} len={}", body.len());
                match pid {
                    id::SERVER_TO_CLIENT_HANDSHAKE => {
                        let mut br = Reader::new(&body);
                        let jwt = br.read_string().unwrap();
                        codec.cipher = Some(kp.derive_session_cipher(&jwt).expect("ecdh"));
                        t.send_game_packet(codec.encode_packets(&[packets::encode_client_to_server_handshake()]).unwrap()).await.unwrap();
                        println!("DONUT C2S HANDSHAKE SENT (AES-256-CFB8)");
                    }
                    id::RESOURCE_PACKS_INFO => {
                        t.send_game_packet(codec.encode_packets(&[packets::encode_resource_pack_client_response(3)]).unwrap()).await.unwrap();
                    }
                    id::RESOURCE_PACK_STACK => {
                        t.send_game_packet(codec.encode_packets(&[
                            packets::encode_resource_pack_client_response(4),
                            packets::encode_client_cache_status(false),
                            packets::encode_request_chunk_radius(16),
                        ]).unwrap()).await.unwrap();
                    }
                    id::START_GAME => {
                        let sg = packets::decode_start_game(&body).expect("sg");
                        println!("SPAWNED ON DONUTSMP!! pos={:?} dim={}", sg.position, sg.dimension);
                        done = true;
                        break;
                    }
                    id::DISCONNECT => {
                        let mut br = Reader::new(&body);
                        let rc = br.read_zigzag32().unwrap_or(0);
                        let hide = br.read_bool().unwrap_or(false);
                        let msg = if !hide { br.read_string().unwrap_or_default() } else { String::new() };
                        println!("DONUT DISCONNECT reason={rc} msg={msg}");
                        done = true;
                        break;
                    }
                    _ => {}
                }
            }
            if done { break; }
        }
        t.close().await;
    }

    #[test]
    #[ignore]
    fn live_full_core_connect_minesive() {
        let core = crate::manager::IsancCore::new(PathBuf::from("/home/ikhsan/Documents/isanc/data"))
            .expect("core init");
        let body = serde_json::json!({
            "host": "minesive.com",
            "port": 19132,
            "username": "Isan8",
            "version": "1.26.60",
            "offline": false
        })
        .to_string();
        let (st, resp) = crate::api::dispatch(&core, "POST", "/api/bot/connect", &body);
        println!("CONNECT RPC: status={} resp={}", st, resp);
        assert_eq!(st, 200);

        for sec in 1..=12 {
            std::thread::sleep(std::time::Duration::from_secs(1));
            let (_, bots_raw) = crate::api::dispatch(&core, "GET", "/api/bots", "");
            let v: serde_json::Value = serde_json::from_str(&bots_raw).unwrap();
            if let Some(b) = v.as_array().and_then(|a| a.first()) {
                println!(
                    "[t={}s] status={} err={} kick={} transport={} pos={:?} chunks={} pkts={} chat_last={:?}",
                    sec,
                    b["status"],
                    b["error"],
                    b["kickReason"],
                    b["transport"],
                    b["position"],
                    b["renderDistance"],
                    b["packetLogs"].as_array().map(|a| a.len()).unwrap_or(0),
                    b["chat"].as_array().and_then(|a| a.last()).map(|c| c["message"].as_str().unwrap_or(""))
                );
                if b["status"] == "spawned" {
                    println!("FULL CORE SPAWNED SUCCESSFULLY!");
                    core.shutdown();
                    return;
                }
            }
        }
        core.shutdown();
        panic!("Bot did not reach spawned within 12s!");
    }
}
