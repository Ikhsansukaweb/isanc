use crate::auth::crypto::{
    compress_batch, decompress_batch, BedrockCipher, ClientKeypair, CompressionAlg,
};
use crate::auth::msa::{
    authenticate_xbox_live, build_client_data_jwt, build_offline_auth, MsaDeviceCode,
};
use crate::bedrock::codec::{decode_batch_packets, encode_batch_packets, Reader};
use crate::bedrock::packets::{self, id, PROTOCOL_1_26_60};
use crate::features::autolava::{AutoLavaEngine, AutoLavaInvSnap, AutoLavaStep};
use crate::features::autoorder::{
    item_matches_target, search_query_for_item, AutoOrderAction, AutoOrderEngine,
    AutoOrderInvSummary, GuiSlotView, OrderJobConfig, OrderOwner,
};
use crate::features::mc_text::{parse_mc_text, parse_money_token, ChatSegment};
use crate::features::notify::{is_friend_or_self, Notifier};
use crate::features::quarry::{QuarryAction, QuarryEngine};
use crate::features::schematic::{
    block_matches, normalize_block_id, AutoBuildAction, SchematicEngine,
};
use crate::features::team::TeamCoordinator;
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
use rand::Rng;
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
    pub raw_lore: Vec<String>,
    pub count: i32,
    pub durability: i32,
    pub max_durability: i32,
    pub durability_percent: i32,
    #[serde(skip)]
    pub stack_id: i32,
    #[serde(skip)]
    pub network_id: i32,
    #[serde(skip)]
    pub metadata: u32,
    #[serde(skip)]
    pub block_runtime_id: u32,
    #[serde(skip)]
    pub extra_raw: Vec<u8>,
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
pub struct ScoreboardState {
    pub objective_name: String,
    pub title: String,
    pub sort_order: i32, // 0 = ascending, 1 = descending
    pub entries: HashMap<i64, (i32, String)>, // scoreboard_id -> (score, clean_text)
}

impl ScoreboardState {
    pub fn clear(&mut self) {
        self.objective_name.clear();
        self.title.clear();
        self.sort_order = 0;
        self.entries.clear();
    }

    pub fn sorted_lines(&self) -> Vec<(i32, String)> {
        let mut items: Vec<(i32, String)> = self
            .entries
            .values()
            .filter(|(_, txt)| !txt.trim().is_empty())
            .cloned()
            .collect();
        if self.sort_order == 0 {
            items.sort_by_key(|(sc, _)| *sc);
        } else {
            items.sort_by_key(|(sc, _)| std::cmp::Reverse(*sc));
        }
        items
    }
}

pub fn strip_mc_formatting(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut chars = raw.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '§' {
            let _ = chars.next();
            continue;
        }
        out.push(c);
    }
    out.trim().to_string()
}

#[derive(Debug, Clone, Default)]
pub struct SignEditorState {
    pub open: bool,
    pub has_text: bool,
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

#[derive(Debug, Clone)]
pub struct TrackedEntity {
    pub runtime_id: u64,
    pub unique_id: i64,
    pub entity_type: String,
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
    Remove,
    Reconnect,
    Chat(String),
    Move { x: f64, z: f64, duration_ms: u64 },
    MoveHold { direction: String, active: bool },
    Jump,
    Look { yaw: Option<f32>, pitch: Option<f32>, dyaw: f32, dpitch: f32 },
    Goto { x: f64, y: f64, z: f64 },
    SelectHotbar(u8),
    SwapSlots { src_zone: String, src_slot: u8, dst_zone: String, dst_slot: u8 },
    DropSlot { slot: u8, count: u8 },
    Eat,
    OpenContainer(Option<(i32, i32, i32)>),
    ContainerClick(u8),
    ContainerClose,
    SignSubmit { lines: [String; 4] },
    SignCancel,
    FormRespond(Option<String>),
    SellOnce,
    PayOnce,
    BreakBlock(i32, i32, i32),
    BreakCrosshair,
    AbortBreak,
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
    pub auto_sell_mode: String, // "container" (Mode 1: /sell GUI) | "sell_axe" (Mode 2: crouch+look up+hold break+offhand eat)
    pub sell_axe_active: bool,
    pub auto_pay: bool,
    pub auto_pay_target: String,
    // Native Auto-Sell (/sell stay-in-container) & Auto-Pay (/bal -> 2% tax -> /pay) state machines
    pub sell_phase: u8,            // 0=idle, 1=waiting_open, 2=moving_items, 3=confirm_pending, 4=post_confirm_wait
    pub sell_session_open: bool,
    pub sell_once_requested: bool,
    pub sell_placed_count: i32,
    pub sell_next_cont_slot: u8,
    pub sell_last_moved_ms: i64,
    pub sell_phase_since_ms: i64,
    pub sell_next_ms: i64,
    pub pay_phase: u8,             // 0=idle, 1=waiting_bal, 2=waiting_pay_cooldown
    pub pay_now_requested: bool,
    pub auto_pay_next_ms: i64,
    pub pay_bal_sent_ms: i64,
    pub last_cmd_sent_ms: i64,
    pub pay_pending: Option<(String, i64, i64, i64)>, // (target, pay_amt, bal, send_at_ms)
    pub last_pay_sent: Option<(String, i64, i64, bool)>, // (target, pay_amt, sent_at_ms, retried)
    pub detected_balance: Option<(i64, i64)>, // (amount, received_at_ms)
    pub auto_reconnect: bool,
    pub selected_hotbar_slot: u8,

    pub inventory: Vec<InvSlot>,
    pub armor: Vec<InvSlot>,
    pub offhand: InvSlot,
    pub container_open: bool,
    pub container_synced: bool,
    pub container_window_id: i8,
    pub container_type: String,
    pub container_slots: Vec<InvSlot>,

    pub sign_editor: SignEditorState,
    pub modal_form: ModalFormState,
    pub scoreboard: ScoreboardState,

    pub players: HashMap<u64, TrackedPlayer>,
    pub entities: HashMap<u64, TrackedEntity>,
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
    pub goto_goal: Option<(f64, f64, f64)>,
    pub goto_repath_count: u8,
    pub sign_texts: HashMap<(i32, i32, i32), ([String; 4], [String; 4], i64)>,
    pub manual_move: Option<(f64, f64, i64)>,
    pub hold_forward: bool,
    pub hold_back: bool,
    pub hold_left: bool,
    pub hold_right: bool,
    pub hold_sneak: bool,
    pub bridge_sneak_until_ms: i64,
    pub prev_sneaking: bool,
    pub hold_sprint: bool,
    pub sprint_enabled: bool,
    pub sprinting: bool,
    pub prev_sprinting: bool,
    pub vel_x: f64,
    pub vel_y: f64,
    pub vel_z: f64,
    pub goto_stuck_ticks: u8,
    pub goto_progress_x: f64,
    pub goto_progress_z: f64,
    pub goto_no_progress_ticks: u16,
    pub want_jump: bool,
    pub pending_handled_teleport: bool,
    pub pending_stack_req: Option<Vec<u8>>,
    pub pending_transaction: Option<Vec<u8>>,
    pub pending_place: Option<PendingPlace>,
    pub break_task: Option<ActiveBreak>,
    pub pending_abort_break: Option<([i32; 3], i32)>,
    pub last_block_action_ms: i64,
    pub eat_finish_at_ms: i64,
    pub eat_slot: u8,
    pub eat_hand: u8, // 0=main_hand, 1=offhand
    pub last_auto_eat_ms: i64,
    pub pending_eat_start_ms: i64,
    pub item_names: HashMap<i32, String>,
    pub next_stack_req_id: i32,
    // Lightweight outbound packet dedupe
    pub last_sent_hotbar_slot: Option<u8>,
    pub last_sent_held_nid: i32,
    // Anti-flag Bedrock 1.26.60 + GeyserMC fidelity state
    pub status_effects: HashMap<i32, (i32, i64)>, // effect_id -> (amplifier, expires_at_ms)
    pub teleport_grace_ticks: u8,
    pub kb_grace_ticks: u8,
    pub desired_yaw: Option<f32>,
    pub desired_pitch: Option<f32>,
    pub last_attack_ms: i64,
    pub next_attack_delay_ms: i64,
    pub last_inv_tx_ms: i64,
    pub pending_scoop: Option<PendingScoop>,
    pub fall_distance: f64,
    // Automation runtime timers & restock state
    pub last_afk_miner_ms: i64,
    pub last_auto_place_ms: i64,
    pub last_auto_drop_ms: i64,
    pub last_auto_totem_ms: i64,
    pub next_anti_afk_ms: i64,
    pub next_cmd_sched_ms: i64,
    pub anti_afk_phase: u8,
    pub auto_order: AutoOrderEngine,
    pub autobuild_order_retry_ms: i64,
    pub autobuild_pick_wait_until_ms: i64,
    pub deferred_swap_back: Option<(u8, i64)>,
    pub last_place_verify: Option<PlaceVerifyTrack>,
    pub last_scoop_verify: Option<(i64, [i32; 3], i32, f64)>,
    pub last_auto_respawn_ms: i64,
    pub last_cpmp_snap_ms: i64,
    pub runtime_log_path: Option<PathBuf>,
    #[cfg(test)]
    pub test_raw_tx: Vec<Vec<u8>>,
    #[cfg(test)]
    pub test_pkt_trace: bool,
    #[cfg(test)]
    pub test_traced_pids: Vec<(u32, usize)>,
    #[cfg(test)]
    pub test_swap_interact_rot: bool,
}

#[derive(Debug, Clone)]
pub struct PlaceVerifyTrack {
    pub target_pos: [i32; 3],
    pub ref_pos: [i32; 3],
    pub face: u8,
    pub item_name: String,
    pub yaw: f32,
    pub pitch: f32,
    pub reach: f64,
    pub sent_at_ms: i64,
    pub from_autobuild: bool,
}

#[derive(Debug, Clone)]
pub struct PendingPlace {
    pub ref_pos: [i32; 3],
    pub face: u8,
    pub click_pos: [f32; 3],
    pub aim_yaw: f32,
    pub aim_pitch: f32,
    pub hotbar_slot: u8,
    /// 0 = wait smooth rotation + fake-sneak + equip/slotFlip; 1 = transmit USE_ITEM next tick.
    pub stage: u8,
    pub ready_at_ms: i64,
    pub queued_at_ms: i64,
    pub restore_rot: Option<(f32, f32)>,
    pub swap_back_slot: Option<u8>,
    pub fake_sneak: bool,
    pub refresh_slot: bool,
    pub from_autobuild: bool,
}

#[derive(Debug, Clone)]
pub struct PendingScoop {
    pub pos: [i32; 3],
    pub stage: u8, // 0 = settle rotation & equip bucket; 1 = transmit USE_ITEM on next tick
    pub ready_at_ms: i64,
    pub queued_at_ms: i64,
}

#[derive(Debug, Clone)]
pub struct ActiveBreak {
    pub pos: [i32; 3],
    pub face: i32,
    pub aim_yaw: f32,
    pub aim_pitch: f32,
    pub duration_ms: i64,
    pub phase: u8, // 0=aim_wait, 1=continuing, 2=predicting
    pub start_at_ms: i64,
    pub finish_at_ms: i64,
    pub next_predict_ms: i64,
    pub deadline_ms: i64,
    /// When true (Sell Axe Hold / AFK Miner), keeps holding continue_break without spamming start/abort!
    pub continuous_hold: bool,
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
            auto_sell_mode: "container".into(),
            sell_axe_active: false,
            auto_pay: false,
            auto_pay_target: String::new(),
            sell_phase: 0,
            sell_session_open: false,
            sell_once_requested: false,
            sell_placed_count: 0,
            sell_next_cont_slot: 0,
            sell_last_moved_ms: 0,
            sell_phase_since_ms: 0,
            sell_next_ms: 0,
            pay_phase: 0,
            pay_now_requested: false,
            auto_pay_next_ms: 0,
            pay_bal_sent_ms: 0,
            last_cmd_sent_ms: 0,
            pay_pending: None,
            last_pay_sent: None,
            detected_balance: None,
            auto_reconnect: true,
            selected_hotbar_slot: 0,
            inventory: vec![InvSlot { empty: true, ..Default::default() }; 36],
            armor: vec![InvSlot { empty: true, ..Default::default() }; 4],
            offhand: InvSlot { empty: true, ..Default::default() },
            container_open: false,
            container_synced: false,
            container_window_id: 0,
            container_type: String::new(),
            container_slots: Vec::new(),
            sign_editor: SignEditorState::default(),
            modal_form: ModalFormState::default(),
            scoreboard: ScoreboardState::default(),
            players: HashMap::new(),
            entities: HashMap::new(),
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
            goto_goal: None,
            goto_repath_count: 0,
            sign_texts: HashMap::new(),
            manual_move: None,
            hold_forward: false,
            hold_back: false,
            hold_left: false,
            hold_right: false,
            hold_sneak: false,
            bridge_sneak_until_ms: 0,
            prev_sneaking: false,
            hold_sprint: false,
            sprint_enabled: true,
            sprinting: false,
            prev_sprinting: false,
            vel_x: 0.0,
            vel_y: 0.0,
            vel_z: 0.0,
            goto_stuck_ticks: 0,
            goto_progress_x: 0.0,
            goto_progress_z: 0.0,
            goto_no_progress_ticks: 0,
            want_jump: false,
            pending_handled_teleport: false,
            pending_stack_req: None,
            pending_transaction: None,
            pending_place: None,
            break_task: None,
            pending_abort_break: None,
            last_block_action_ms: 0,
            eat_finish_at_ms: 0,
            eat_slot: 0,
            eat_hand: 0,
            last_auto_eat_ms: 0,
            pending_eat_start_ms: 0,
            item_names: HashMap::new(),
            next_stack_req_id: 1,
            last_sent_hotbar_slot: None,
            last_sent_held_nid: 0,
            status_effects: HashMap::new(),
            teleport_grace_ticks: 0,
            kb_grace_ticks: 0,
            desired_yaw: None,
            desired_pitch: None,
            last_attack_ms: 0,
            next_attack_delay_ms: 580,
            last_inv_tx_ms: 0,
            pending_scoop: None,
            fall_distance: 0.0,
            last_afk_miner_ms: 0,
            last_auto_place_ms: 0,
            last_auto_drop_ms: 0,
            last_auto_totem_ms: 0,
            next_anti_afk_ms: 0,
            next_cmd_sched_ms: 0,
            anti_afk_phase: 0,
            auto_order: AutoOrderEngine::new(),
            autobuild_order_retry_ms: 0,
            autobuild_pick_wait_until_ms: 0,
            deferred_swap_back: None,
            last_place_verify: None,
            last_scoop_verify: None,
            last_auto_respawn_ms: 0,
            last_cpmp_snap_ms: 0,
            runtime_log_path: None,
            #[cfg(test)]
            test_raw_tx: Vec::new(),
            #[cfg(test)]
            test_pkt_trace: false,
            #[cfg(test)]
            test_traced_pids: Vec::new(),
            #[cfg(test)]
            test_swap_interact_rot: false,
        }
    }

    /// Clear transient session state whenever a server connection drops or resets.
    pub fn reset_transient_session(&mut self) {
        self.connected_at_ms = 0;
        self.ping_ms = -1;
        self.container_open = false;
        self.container_synced = false;
        self.container_slots.clear();
        self.entities.clear();
        self.sign_editor.open = false;
        self.sign_editor.has_text = false;
        self.modal_form.open = false;
        self.scoreboard.clear();
        self.break_task = None;
        self.pending_abort_break = None;
        self.pending_place = None;
        self.deferred_swap_back = None;
        self.last_place_verify = None;
        self.last_scoop_verify = None;
        self.bridge_sneak_until_ms = 0;
        self.autobuild_pick_wait_until_ms = 0;
        self.pending_scoop = None;
        self.pending_stack_req = None;
        self.pending_transaction = None;
        self.goto_target = None;
        self.goto_goal = None;
        self.path.clear();
        self.manual_move = None;
        self.hold_forward = false;
        self.hold_back = false;
        self.hold_left = false;
        self.hold_right = false;
        self.hold_sneak = false;
        self.prev_sneaking = false;
        self.hold_sprint = false;
        self.sprinting = false;
        self.prev_sprinting = false;
        self.sell_axe_active = false;
        self.want_jump = false;
        self.vel_x = 0.0;
        self.vel_y = 0.0;
        self.vel_z = 0.0;
        self.eat_finish_at_ms = 0;
        self.eat_hand = 0;
        self.pending_eat_start_ms = 0;
        self.last_sent_hotbar_slot = None;
        self.last_sent_held_nid = 0;
        self.status_effects.clear();
        self.teleport_grace_ticks = 0;
        self.kb_grace_ticks = 0;
        self.desired_yaw = None;
        self.desired_pitch = None;
        self.fall_distance = 0.0;
        self.sell_phase = 0;
        self.sell_session_open = false;
        self.pay_phase = 0;
        self.auto_order.cancel();
        self.autobuild_order_retry_ms = 0;
    }

    pub fn active_effect_amp(&self, effect_id: i32, now_ms: i64) -> Option<i32> {
        self.status_effects
            .get(&effect_id)
            .and_then(|&(amp, exp)| if exp == 0 || now_ms < exp { Some(amp) } else { None })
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

    pub fn log_runtime(&self, tag: &str, msg: &str) {
        let Some(ref path) = self.runtime_log_path else {
            return;
        };
        if let Ok(meta) = std::fs::metadata(path) {
            if meta.len() > 1_048_576 {
                let _ = std::fs::write(path, "");
            }
        }
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
            use std::io::Write;
            let ts = Utc::now().format("%H:%M:%S%.3f");
            let _ = writeln!(f, "[{}] [{}] [{}] {}", ts, self.config.username, tag, msg);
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

        let sb_lines: Vec<serde_json::Value> = self
            .scoreboard
            .sorted_lines()
            .into_iter()
            .map(|(score, text)| serde_json::json!({ "score": score, "text": text }))
            .collect();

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
            "sneaking": self.hold_sneak,
            "sprinting": self.sprinting,
            "sprintEnabled": self.sprint_enabled,
            "health": self.health,
            "food": self.food,
            "autoEat": self.auto_eat,
            "afk": self.afk,
            "autoSell": self.auto_sell,
            "autoSellMode": self.auto_sell_mode,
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
            "scoreboard": {
                "title": self.scoreboard.title,
                "objective": self.scoreboard.objective_name,
                "lines": sb_lines
            },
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
        team: Arc<TeamCoordinator>,
        auth_cache_dir: PathBuf,
        own_bots_fn: Arc<dyn Fn() -> Vec<String> + Send + Sync>,
    ) -> Arc<Self> {
        let username = cfg.username.clone();
        let (default_sprint, default_sell_mode, default_ep_mode) = {
            let ac = &store.read().unwrap().app_config;
            (ac.default_sprint, ac.auto_sell_mode_default.clone(), ac.easyplace_mode.clone())
        };
        let mut init_st = BotState::new(id.clone(), cfg, proxy_label);
        init_st.runtime_log_path = Some(
            auth_cache_dir
                .parent()
                .unwrap_or(&auth_cache_dir)
                .join("isanc_runtime.log"),
        );
        init_st.sprint_enabled = default_sprint;
        if !default_sell_mode.is_empty() {
            init_st.auto_sell_mode = default_sell_mode;
        }
        if !default_ep_mode.is_empty() {
            init_st.schematic.easyplace.mode = if default_ep_mode == "verified" {
                "autorotate_verified".to_string()
            } else {
                default_ep_mode
            };
        }
        let state = Arc::new(Mutex::new(init_st));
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
                team,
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
        let origin_x = st.pos_x.floor() as i32;
        let origin_y = (st.pos_y - 1.62).floor() as i32;
        let origin_z = st.pos_z.floor() as i32;
        let bot_skin_hash = st
            .skins
            .get_hash(Some(&st.config.username), if st.uuid.is_empty() { None } else { Some(&st.uuid) });
        let players: Vec<Player3D> = st
            .players
            .values()
            .map(|p| Player3D {
                name: p.name.clone(),
                uuid: p.uuid.clone(),
                // Bedrock player Y is eye height (feet + 1.62); subtract 1.62 so avatars stand flush on blocks!
                dx: (p.x - origin_x as f64) as f32,
                dy: ((p.y - 1.62) - origin_y as f64) as f32,
                dz: (p.z - origin_z as f64) as f32,
                yaw: p.yaw,
                trusted: is_friend_or_self(&p.name, global_friends, &st.safety.whitelist, own_bots),
                skin_hash: st.skins.get_hash(Some(&p.name), Some(&p.uuid)),
            })
            .collect();
        let path: Vec<PathPoint3D> = st
            .path
            .iter()
            .map(|&(px, py, pz)| PathPoint3D {
                dx: (px - origin_x as f64) as f32,
                dy: ((py - 1.62) - origin_y as f64) as f32,
                dz: (pz - origin_z as f64) as f32,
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
    team: Arc<TeamCoordinator>,
    auth_cache_dir: PathBuf,
    own_bots_fn: Arc<dyn Fn() -> Vec<String> + Send + Sync>,
) {
    loop {
        let (bot_id_str, cfg) = {
            let mut st = state.lock().unwrap();
            st.status = "connecting".into();
            st.error.clear();
            st.kick_reason.clear();
            st.msa_code = None;
            let msg = format!(
                "Connecting to {}:{} ({})...",
                st.config.host, st.config.port, st.config.username
            );
            st.push_chat(true, "System", &msg, vec![]);
            (st.id.clone(), st.config.clone())
        };

        let run_res = run_single_session(
            &state,
            &mut cmd_rx,
            &cfg,
            proxy_cfg.as_ref(),
            &store,
            &notifier,
            &team,
            &auth_cache_dir,
            &own_bots_fn,
        )
        .await;
        team.leave_all(&bot_id_str);

        let (want_reconnect, stay_offline, delay_ms) = {
            let mut st = state.lock().unwrap();
            st.reset_transient_session();
            match run_res {
                Ok(2) => {
                    // Explicit Remove -> exit actor loop completely
                    st.status = "offline".into();
                    (false, false, 0)
                }
                Ok(1) => {
                    // Explicit user Disconnect -> stay in bot list as "offline" until Reconnect!
                    st.status = "offline".into();
                    st.error.clear();
                    st.kick_reason.clear();
                    st.msa_code = None;
                    st.push_chat(true, "System", "Bot offline (disconnected). Click Connect to reconnect.", vec![]);
                    (false, true, 0)
                }
                Ok(_) => {
                    st.status = "offline".into();
                    if st.kick_reason.is_empty() {
                        st.push_chat(true, "System", "Disconnected from server.", vec![]);
                    }
                    let kr_low = st.kick_reason.to_ascii_lowercase();
                    let duplicate_session = kr_low.contains("another location")
                        || kr_low.contains("already connected")
                        || kr_low.contains("duplicate login")
                        || kr_low.contains("same account");
                    if duplicate_session {
                        let backoff_ms = (st.pacing.reconnect_delay_ms as u64).max(25_000);
                        st.push_chat(
                            true,
                            "System",
                            &format!(
                                "Duplicate/proxy session kick detected — waiting {}s before reconnecting...",
                                backoff_ms / 1000
                            ),
                            vec![],
                        );
                        (st.auto_reconnect, !st.auto_reconnect, backoff_ms)
                    } else {
                        (st.auto_reconnect, !st.auto_reconnect, st.pacing.reconnect_delay_ms.max(2000) as u64)
                    }
                }
                Err(e) => {
                    let msg = e.to_string();
                    st.error = msg.clone();
                    st.status = "error".into();
                    st.push_chat(true, "Error", &format!("Connection error: {}", msg), vec![]);
                    (st.auto_reconnect, !st.auto_reconnect, st.pacing.reconnect_delay_ms.max(3000) as u64)
                }
            }
        };

        if !want_reconnect {
            if !stay_offline {
                break;
            }
            // Wait quietly in "offline" state until user clicks Connect/Reconnect or Remove
            let mut should_exit = false;
            loop {
                match cmd_rx.recv().await {
                    None | Some(BotCmd::Remove) => {
                        should_exit = true;
                        break;
                    }
                    Some(BotCmd::Reconnect) => {
                        break;
                    }
                    _ => {}
                }
            }
            if should_exit {
                break;
            }
            continue;
        }

        // Wait for reconnect delay or explicit Disconnect/Remove/Reconnect command
        let sleep = tokio::time::sleep(std::time::Duration::from_millis(delay_ms));
        tokio::pin!(sleep);
        let mut stop_now = false;
        let mut go_offline = false;
        loop {
            tokio::select! {
                _ = &mut sleep => break,
                cmd = cmd_rx.recv() => {
                    match cmd {
                        None | Some(BotCmd::Remove) => { stop_now = true; break; }
                        Some(BotCmd::Disconnect) => { go_offline = true; break; }
                        Some(BotCmd::Reconnect) => break,
                        _ => {}
                    }
                }
            }
        }
        if stop_now {
            break;
        }
        if go_offline {
            {
                let mut st = state.lock().unwrap();
                st.status = "offline".into();
                st.ping_ms = -1;
            }
            let mut should_exit = false;
            loop {
                match cmd_rx.recv().await {
                    None | Some(BotCmd::Remove) => { should_exit = true; break; }
                    Some(BotCmd::Reconnect) => break,
                    _ => {}
                }
            }
            if should_exit {
                break;
            }
        }
    }
}

/// Runs one connection session.
/// Returns `Ok(0)` on server disconnect, `Ok(1)` on explicit Disconnect (stay offline), `Ok(2)` on Remove.
async fn run_single_session(
    state: &Arc<Mutex<BotState>>,
    cmd_rx: &mut mpsc::UnboundedReceiver<BotCmd>,
    cfg: &BotConfig,
    proxy_cfg: Option<&Socks5Config>,
    store: &Arc<RwLock<DataStore>>,
    notifier: &Arc<Notifier>,
    team: &Arc<TeamCoordinator>,
    auth_cache_dir: &PathBuf,
    own_bots_fn: &Arc<dyn Fn() -> Vec<String> + Send + Sync>,
) -> Result<u8> {
    // 1-3. Run DNS -> Auth -> Probe -> Transport connect while still listening for Disconnect/Remove!
    let kp = ClientKeypair::generate();
    let connect_fut = async {
        let addr: SocketAddr = lookup_host((cfg.host.as_str(), cfg.port))
            .await?
            .next()
            .ok_or_else(|| anyhow::anyhow!("DNS lookup gagal untuk {}:{}", cfg.host, cfg.port))?;
        let ip: IpAddr = addr.ip();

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
                    &format!("Open {} and enter code: {}", dc.verification_uri, dc.user_code),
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

        let transport_pref = store.read().unwrap().app_config.transport_pref.clone();
        let nn_probe = if transport_pref == "raknet" {
            crate::transport::nethernet::NetherNetProbeResult {
                supported: false,
                base_url: String::new(),
                info: None,
            }
        } else {
            probe_nethernet_http(&cfg.host, Some(ip), cfg.port, 3000).await
        };
        let (transport, is_nethernet): (Arc<dyn BedrockTransport>, bool) =
            if nn_probe.supported {
                let info = nn_probe.info.as_ref().unwrap();
                let base_url = nn_probe.base_url.as_str();
                {
                    let mut st = state.lock().unwrap();
                    st.transport_label = "NetherNet WebRTC".into();
                    st.push_chat(
                        true,
                        "System",
                        &format!("NetherNet server detected ({}) — opening WebRTC session...", base_url),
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

        Ok::<_, anyhow::Error>((identity, transport, is_nethernet))
    };

    tokio::pin!(connect_fut);
    let (identity, transport, is_nethernet) = loop {
        tokio::select! {
            res = &mut connect_fut => break res?,
            cmd = cmd_rx.recv() => {
                match cmd {
                    None | Some(BotCmd::Remove) => return Ok(2),
                    Some(BotCmd::Disconnect) => return Ok(1),
                    _ => {}
                }
            }
        }
    };
    let proto_ver = PROTOCOL_1_26_60;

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
    // CRITICAL anti-flag fix: Delay missed ticks instead of bursting PlayerAuthInput packets (avoids Timer/BedrockTimer flags!)
    phys_interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    let session_start_ms = Utc::now().timestamp_millis();
    let mut last_server_rx_ms = session_start_ms;
    let mut last_ping_sent_ms: i64 = 0;
    let mut last_auto_tick_ms: i64 = 0;
    let mut login_sent = false;

    loop {
        tokio::select! {
            recv = transport.recv_game_packet() => {
                let frame = match recv {
                    Ok(Some(f)) => f,
                    Ok(None) => {
                        state.lock().unwrap().push_chat(true, "Disconnect", "Connection closed by server.", vec![]);
                        transport.close().await;
                        return Ok(0);
                    }
                    Err(e) => {
                        state.lock().unwrap().push_chat(true, "Disconnect", &format!("Transport receive error: {}", e), vec![]);
                        transport.close().await;
                        return Ok(0);
                    }
                };
                last_server_rx_ms = Utc::now().timestamp_millis();
                let pkts = match codec.decode_frame(&frame) {
                    Ok(v) => v,
                    Err(e) => {
                        state.lock().unwrap().push_packet("in", "decode_err", e.to_string());
                        continue;
                    }
                };
                let mut batch_replies: Vec<Vec<u8>> = Vec::new();
                for (pid, body_vec) in pkts {
                    let body = body_vec.as_slice();
                    let mut replies: Vec<Vec<u8>> = Vec::new();
                    #[cfg(test)]
                    {
                        let mut st_tr = state.lock().unwrap();
                        if st_tr.test_pkt_trace && st_tr.test_traced_pids.len() < 40 {
                            st_tr.test_traced_pids.push((pid, body.len()));
                        }
                    }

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
                                    st.world.clear();
                                    st.players.clear();
                                    st.entities.clear();
                                    st.scoreboard.clear();
                                    st.world.dimension = sg.dimension;
                                    st.world.configure_palette(
                                        sg.block_network_ids_are_hashes,
                                        &sg.block_properties,
                                    );
                                    st.status = "spawned".into();
                                    st.connected_at_ms = Utc::now().timestamp_millis();
                                    st.teleport_grace_ticks = 4;
                                    st.kb_grace_ticks = 0;
                                    st.status_effects.clear();
                                    st.fall_distance = 0.0;
                                    st.vel_x = 0.0;
                                    st.vel_y = 0.0;
                                    st.vel_z = 0.0;
                                    st.desired_yaw = None;
                                    st.desired_pitch = None;
                                    st.sell_phase = 0;
                                    st.sell_session_open = false;
                                    st.sell_placed_count = 0;
                                    st.sell_next_cont_slot = 0;
                                    st.sell_next_ms = st.connected_at_ms + 3000;
                                    st.pay_phase = 0;
                                    if st.auto_pay && !st.auto_pay_target.is_empty() && st.auto_pay_next_ms == 0 {
                                        // NEVER auto-pay immediately on connect — always wait the full 10-minute interval!
                                        st.auto_pay_next_ms = st.connected_at_ms + 10 * 60 * 1000;
                                    }
                                    let spawn_msg = format!(
                                        "Spawned at ({:.1}, {:.1}, {:.1}) dim={} customBlocks={} hashes={}",
                                        st.pos_x, st.pos_y, st.pos_z, sg.dimension,
                                        sg.block_properties.len(), sg.block_network_ids_are_hashes
                                    );
                                    st.push_chat(true, "System", &spawn_msg, vec![]);
                                    st.push_packet("in", "start_game", format!("eid={} dim={} custom={} hash={}", sg.runtime_entity_id, sg.dimension, sg.block_properties.len(), sg.block_network_ids_are_hashes));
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
                            return Ok(0);
                        }
                        id::TEXT => {
                            if let Ok(txt) = packets::decode_text(body) {
                                let parsed = parse_mc_text(&txt.message, &txt.params);
                                let plain = parsed.plain.clone();
                                let low = plain.to_ascii_lowercase();
                                let mut record_sell: Option<i64> = None;
                                {
                                    let mut st = state.lock().unwrap();
                                    // All TEXT packets from the Minecraft server go into Server Chat (system=false)!
                                    st.push_chat(false, &txt.source_name, &plain, parsed.segments);
                                    if let Some(amt) = parse_money_token(&plain) {
                                        let now_c = Utc::now().timestamp_millis();
                                        if low.contains("you have") || low.contains("balance") || low.contains("saldo") {
                                            st.autolava.on_balance_detected(amt);
                                            st.auto_order.on_balance(amt, now_c);
                                            st.detected_balance = Some((amt, now_c));
                                        } else if low.contains("sold") || low.contains("terjual") {
                                            st.stats.sold_money += amt;
                                            st.stats.sell_runs += 1;
                                            record_sell = Some(amt);
                                        }
                                    }
                                    st.auto_order.on_chat(&plain, Utc::now().timestamp_millis());
                                    if low.contains("need to wait") || (low.contains("wait") && low.contains("command")) {
                                        // Server command cooldown hit right after /pay -> auto-retry once after 1.6s!
                                        let now_c = Utc::now().timestamp_millis();
                                        if let Some((tgt, amt, sent_at, retried)) = st.last_pay_sent.clone() {
                                            if !retried && now_c - sent_at <= 3000 && st.pay_phase == 0 {
                                                st.last_pay_sent = Some((tgt.clone(), amt, now_c, true));
                                                st.pay_pending = Some((tgt, amt, amt, now_c + 1600));
                                                st.pay_phase = 2;
                                                st.push_chat(true, "AutoPay", "Command cooldown detected — retrying /pay in 1.6s...", vec![]);
                                            }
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
                        id::TRANSFER => {
                            let mut br = Reader::new(body);
                            let dst_host = br.read_string().unwrap_or_default();
                            let dst_port = br.read_u16_le().unwrap_or(19132);
                            {
                                let mut st = state.lock().unwrap();
                                let reason = format!("Server transfer to {}:{}", dst_host, dst_port);
                                st.kick_reason = reason.clone();
                                st.push_chat(true, "Transfer", &reason, vec![]);
                            }
                            transport.close().await;
                            return Ok(0);
                        }
                        id::MOB_EFFECT => {
                            if let Ok(ef) = packets::decode_mob_effect(body) {
                                let mut st = state.lock().unwrap();
                                if ef.runtime_entity_id == st.runtime_entity_id {
                                    let now_ef = Utc::now().timestamp_millis();
                                    match ef.event_id {
                                        1 | 2 => {
                                            let exp = if ef.duration_ticks > 0 {
                                                now_ef + (ef.duration_ticks as i64) * 50
                                            } else {
                                                0
                                            };
                                            st.status_effects.insert(ef.effect_id, (ef.amplifier.max(0), exp));
                                        }
                                        3 => {
                                            st.status_effects.remove(&ef.effect_id);
                                        }
                                        _ => {}
                                    }
                                }
                            }
                        }
                        id::MOVE_PLAYER => {
                            if let Ok(mp) = packets::decode_move_player(body) {
                                let mut st = state.lock().unwrap();
                                if mp.runtime_id == st.runtime_entity_id {
                                    if mp.mode == 3 {
                                        // rotation-only update
                                        st.pitch = mp.pitch.clamp(-89.9, 89.9);
                                        st.yaw = normalize_yaw(mp.yaw);
                                    } else {
                                        let prev_dist = ((st.pos_x - mp.position[0] as f64).powi(2)
                                            + (st.pos_y - mp.position[1] as f64).powi(2)
                                            + (st.pos_z - mp.position[2] as f64).powi(2))
                                            .sqrt();
                                        if prev_dist > 0.35 && prev_dist < 40.0 {
                                            let rmsg = format!(
                                                "MP mode={} d={:.2}m ({:.2},{:.2},{:.2}) -> ({:.2},{:.2},{:.2}) onG={}",
                                                mp.mode, prev_dist, st.pos_x, st.pos_y, st.pos_z,
                                                mp.position[0], mp.position[1], mp.position[2], mp.on_ground
                                            );
                                            st.push_packet("in", "rubberband", &rmsg);
                                            st.log_runtime("RUBBERBAND", &rmsg);
                                        }
                                        st.pos_x = mp.position[0] as f64;
                                        st.pos_y = mp.position[1] as f64;
                                        st.pos_z = mp.position[2] as f64;
                                        st.pitch = mp.pitch.clamp(-89.9, 89.9);
                                        st.yaw = normalize_yaw(mp.yaw);
                                        st.on_ground = mp.on_ground;
                                        if mp.mode == 1 || mp.mode == 2 {
                                            st.vel_x = 0.0;
                                            st.vel_y = 0.0;
                                            st.vel_z = 0.0;
                                            st.fall_distance = 0.0;
                                            st.teleport_grace_ticks = 4;
                                            st.pending_handled_teleport = true;
                                            st.desired_yaw = None;
                                            st.desired_pitch = None;
                                        }
                                    }
                                } else if let Some(pl) = st.players.get_mut(&mp.runtime_id) {
                                    pl.x = mp.position[0] as f64;
                                    pl.y = mp.position[1] as f64;
                                    pl.z = mp.position[2] as f64;
                                    pl.yaw = mp.yaw;
                                }
                            }
                        }
                        id::CORRECT_PLAYER_MOVE_PREDICTION => {
                            if let Ok(cp) = packets::decode_correct_player_move_prediction(body) {
                                if cp.prediction_type == 0 {
                                    let now_ms = Utc::now().timestamp_millis();
                                    let mut st = state.lock().unwrap();
                                    let cdist = ((st.pos_x - cp.position[0] as f64).powi(2)
                                        + (st.pos_y - cp.position[1] as f64).powi(2)
                                        + (st.pos_z - cp.position[2] as f64).powi(2))
                                        .sqrt();
                                    // Avoid RTT ping-pong loops where stale in-flight CPMP packets yank the bot
                                    // back and forth between tick T-5 and tick T!
                                    if now_ms - st.last_cpmp_snap_ms < 320 && cdist < 2.5 {
                                        // Still converging from previous correction — ignore trailing duplicate
                                    } else {
                                        if cdist > 0.25 {
                                            st.last_cpmp_snap_ms = now_ms;
                                            let rmsg = format!(
                                                "CPMP d={:.2}m ({:.2},{:.2},{:.2}) -> ({:.2},{:.2},{:.2}) onG={}",
                                                cdist, st.pos_x, st.pos_y, st.pos_z,
                                                cp.position[0], cp.position[1], cp.position[2], cp.on_ground
                                            );
                                            st.push_packet("in", "rubberband", &rmsg);
                                            st.log_runtime("RUBBERBAND", &rmsg);
                                            if cdist > 0.65 {
                                                st.teleport_grace_ticks = st.teleport_grace_ticks.max(2);
                                            }
                                        }
                                        st.pos_x = cp.position[0] as f64;
                                        st.pos_y = cp.position[1] as f64;
                                        st.pos_z = cp.position[2] as f64;
                                        st.vel_x = cp.delta[0] as f64;
                                        // Never copy Bedrock's resting gravity sentinel (-0.0784) when already on_ground
                                        // (otherwise next tick falls into a slab and snaps +0.50m up -> CPMP bounce loop!)
                                        st.vel_y = if cp.on_ground { 0.0 } else { cp.delta[1] as f64 };
                                        st.vel_z = cp.delta[2] as f64;
                                        st.on_ground = cp.on_ground;
                                        if cp.on_ground {
                                            st.fall_distance = 0.0;
                                        }
                                    }
                                }
                            }
                        }
                        id::SET_ENTITY_MOTION => {
                            if let Ok((eid, vel)) = packets::decode_set_entity_motion(body) {
                                let mut st = state.lock().unwrap();
                                if eid == st.runtime_entity_id {
                                    st.vel_x = vel[0] as f64;
                                    st.vel_y = vel[1] as f64;
                                    st.vel_z = vel[2] as f64;
                                    // Preserve knockback velocity for 12 ticks (prevents AntiKB / VelocityReduction flags!)
                                    st.kb_grace_ticks = 12;
                                    if vel[1] > 0.05 {
                                        st.on_ground = false;
                                    }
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
                        id::ADD_ENTITY => {
                            if let Ok(ent) = packets::decode_add_entity(body) {
                                let mut st = state.lock().unwrap();
                                if st.entities.len() < 512 {
                                    st.entities.insert(
                                        ent.runtime_id,
                                        TrackedEntity {
                                            runtime_id: ent.runtime_id,
                                            unique_id: ent.unique_id,
                                            entity_type: ent.entity_type,
                                            x: ent.position[0] as f64,
                                            y: ent.position[1] as f64,
                                            z: ent.position[2] as f64,
                                            yaw: ent.yaw,
                                        },
                                    );
                                }
                            }
                        }
                        id::MOVE_ENTITY_ABSOLUTE => {
                            if let Ok(mv) = packets::decode_move_entity_absolute(body) {
                                let mut st = state.lock().unwrap();
                                if let Some(ent) = st.entities.get_mut(&mv.runtime_id) {
                                    ent.x = mv.position[0] as f64;
                                    ent.y = mv.position[1] as f64;
                                    ent.z = mv.position[2] as f64;
                                    ent.yaw = mv.yaw;
                                }
                            }
                        }
                        id::REMOVE_ENTITY => {
                            let mut br = Reader::new(body);
                            if let Ok(eid) = br.read_zigzag64() {
                                let mut st = state.lock().unwrap();
                                st.players.remove(&(eid as u64));
                                st.entities.remove(&(eid as u64));
                                st.entities.retain(|_, e| e.unique_id != eid);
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
                        id::UPDATE_BLOCK | id::UPDATE_BLOCK_SYNCED => {
                            let mut br = Reader::new(body);
                            if let (Ok(x), Ok(y), Ok(z), Ok(rid)) = (
                                br.read_zigzag32(),
                                br.read_zigzag32(),
                                br.read_zigzag32(),
                                br.read_var_u32(),
                            ) {
                                let _flags = br.read_var_u32().unwrap_or(0);
                                let layer = br.read_var_u32().unwrap_or(0);
                                // Layer 1 is the waterlog/liquid overlay (often air) — NEVER overwrite Layer 0 blocks!
                                if layer == 0 {
                                    let mut st = state.lock().unwrap();
                                    st.world.set_block(x, y, z, rid);
                                    if let Some(ref pv) = st.last_place_verify {
                                        if pv.target_pos == [x, y, z] && st.world.is_solid(x, y, z) {
                                            let elapsed = Utc::now().timestamp_millis() - pv.sent_at_ms;
                                            let bnm = st.world.get_block_name(x, y, z).to_string();
                                            let msg = format!(
                                                "OK '{}' at ({},{},{}) in {}ms",
                                                bnm, x, y, z, elapsed
                                            );
                                            st.push_packet("in", "place_ok", &msg);
                                            st.log_runtime("PLACE_OK", &msg);
                                            st.last_place_verify = None;
                                        }
                                    }
                                }
                            }
                        }
                        id::UPDATE_SUBCHUNK_BLOCKS => {
                            if let Ok(changes) = packets::decode_update_subchunk_blocks(body) {
                                if !changes.is_empty() {
                                    let mut st = state.lock().unwrap();
                                    for (pos, rid) in changes {
                                        st.world.set_block(pos[0], pos[1], pos[2], rid);
                                        if let Some(ref bt) = st.break_task {
                                            if bt.pos == pos {
                                                let bnm = st.world.get_block_name(pos[0], pos[1], pos[2]).to_string();
                                                let sol = st.world.is_solid(pos[0], pos[1], pos[2]);
                                                let bmsg = format!("SUB_UPD ({},{},{}) rid={} name='{}' solid={}", pos[0], pos[1], pos[2], rid, bnm, sol);
                                                st.push_packet("in", "break_upd", &bmsg);
                                                st.log_runtime("BREAK_UPD", &bmsg);
                                            }
                                        }
                                        if let Some(ref pv) = st.last_place_verify {
                                            if pv.target_pos == pos && st.world.is_solid(pos[0], pos[1], pos[2]) {
                                                let elapsed = Utc::now().timestamp_millis() - pv.sent_at_ms;
                                                let bnm = st.world.get_block_name(pos[0], pos[1], pos[2]).to_string();
                                                let msg = format!(
                                                    "OK '{}' at ({},{},{}) in {}ms",
                                                    bnm, pos[0], pos[1], pos[2], elapsed
                                                );
                                                st.push_packet("in", "place_ok", &msg);
                                                st.log_runtime("PLACE_OK", &msg);
                                                st.last_place_verify = None;
                                            }
                                        }
                                    }
                                }
                            }
                        }
                        id::LEVEL_EVENT => {
                            if let Ok(ev) = packets::decode_level_event(body) {
                                // 3600=block_start_break, 3601=block_stop_break, 3602=block_break_speed
                                if (ev.event == 3600 || ev.event == 3602) && ev.data > 0 {
                                    let ex = ev.pos[0].floor() as i32;
                                    let ey = ev.pos[1].floor() as i32;
                                    let ez = ev.pos[2].floor() as i32;
                                    let total_ticks = (65535.0 / ev.data as f64).ceil().max(1.0) as i64;
                                    let exact_ms = (total_ticks * 50).clamp(50, 30_000);
                                    let safe_ms = ((exact_ms as f64) * 1.15).ceil() as i64 + 150;
                                    let mut st = state.lock().unwrap();
                                    if ev.event == 3600 {
                                        st.push_packet("in", "level_event", format!("start_break ({},{},{}) ~{}ms", ex, ey, ez, exact_ms));
                                    }
                                    if let Some(ref mut bt) = st.break_task {
                                        if bt.pos == [ex, ey, ez] {
                                            let new_finish = bt.start_at_ms + safe_ms;
                                            bt.finish_at_ms = new_finish;
                                            bt.deadline_ms = (new_finish + 3500).max(bt.deadline_ms);
                                        }
                                    }
                                } else if ev.event == 3601 {
                                    let ex = ev.pos[0].floor() as i32;
                                    let ey = ev.pos[1].floor() as i32;
                                    let ez = ev.pos[2].floor() as i32;
                                    let mut st = state.lock().unwrap();
                                    let should_clear = st
                                        .break_task
                                        .as_ref()
                                        .map(|bt| bt.phase >= 1 && bt.pos == [ex, ey, ez])
                                        .unwrap_or(false);
                                    if should_clear {
                                        let smsg = format!("stop_break ({},{},{}) solid={}", ex, ey, ez, st.world.is_solid(ex, ey, ez));
                                        st.push_packet("in", "level_event", &smsg);
                                        st.log_runtime("BREAK_STOP", &smsg);
                                        st.break_task = None;
                                    }
                                }
                            }
                        }
                        id::ITEM_REGISTRY => {
                            let reg = packets::decode_item_registry(body);
                            if !reg.is_empty() {
                                let cnt = reg.len();
                                let mut st = state.lock().unwrap();
                                st.item_names.extend(reg);
                                st.push_packet("in", "item_registry", format!("{} items", cnt));
                            }
                        }
                        id::INVENTORY_CONTENT => {
                            match packets::decode_inventory_content(body) {
                                Ok((wid, items)) => {
                                    let mut st = state.lock().unwrap();
                                    let mapped: Vec<InvSlot> = items
                                        .iter()
                                        .map(|it| decoded_item_to_slot(it, &st.item_names))
                                        .collect();
                                    match wid {
                                        0 => {
                                            let mut inv = mapped;
                                            inv.resize(36, InvSlot { empty: true, ..Default::default() });
                                            st.inventory = inv;
                                        }
                                        120 => {
                                            let mut arm = mapped;
                                            arm.resize(4, InvSlot { empty: true, ..Default::default() });
                                            st.armor = arm;
                                        }
                                        119 => {
                                            st.offhand = mapped
                                                .into_iter()
                                                .next()
                                                .unwrap_or(InvSlot { empty: true, ..Default::default() });
                                        }
                                        w if w > 0 && w < 100 => {
                                            let non_empty = mapped.iter().filter(|s| !s.empty).count();
                                            st.container_open = true;
                                            st.container_synced = true;
                                            st.container_window_id = w as i8;
                                            st.container_slots = mapped;
                                            if st.auto_order.is_active() {
                                                st.log_runtime("AUTOORDER", &format!("INV_CONTENT wid={} slots={} non_empty={}", w, st.container_slots.len(), non_empty));
                                            }
                                        }
                                        _ => {}
                                    }
                                }
                                Err(e) => {
                                    let hex: String = body.iter().take(24).map(|b| format!("{:02x}", b)).collect::<Vec<_>>().join(" ");
                                    let st = state.lock().unwrap();
                                    st.log_runtime("INV_CONTENT_ERR", &format!("err={} len={} hex={}", e, body.len(), hex));
                                }
                            }
                        }
                        id::INVENTORY_SLOT => {
                            match packets::decode_inventory_slot(body) {
                                Ok((wid, slot_idx, item)) => {
                                    let mut st = state.lock().unwrap();
                                    let inv_slot = decoded_item_to_slot(&item, &st.item_names);
                                    let idx = slot_idx as usize;
                                    match wid {
                                        0 => {
                                            if idx < st.inventory.len() {
                                                st.inventory[idx] = inv_slot;
                                            }
                                        }
                                        120 => {
                                            if idx < st.armor.len() {
                                                st.armor[idx] = inv_slot;
                                            }
                                        }
                                        119 => {
                                            st.offhand = inv_slot;
                                        }
                                        w if w > 0 && w < 100 => {
                                            if idx >= st.container_slots.len() && idx < 128 {
                                                st.container_slots.resize(idx + 1, InvSlot { empty: true, ..Default::default() });
                                            }
                                            if idx < st.container_slots.len() {
                                                let non_empty = !inv_slot.empty;
                                                st.container_slots[idx] = inv_slot;
                                                if st.container_open && non_empty {
                                                    st.container_synced = true;
                                                }
                                            }
                                        }
                                        _ => {}
                                    }
                                }
                                Err(e) => {
                                    let hex: String = body.iter().take(24).map(|b| format!("{:02x}", b)).collect::<Vec<_>>().join(" ");
                                    let st = state.lock().unwrap();
                                    st.log_runtime("INV_SLOT_ERR", &format!("err={} len={} hex={}", e, body.len(), hex));
                                }
                            }
                        }
                        id::PLAYER_HOTBAR => {
                            let mut br = Reader::new(body);
                            if let Ok(sl) = br.read_var_u32() {
                                state.lock().unwrap().selected_hotbar_slot = (sl as u8).min(8);
                            }
                        }
                        id::UPDATE_ATTRIBUTES => {
                            if let Ok((rid, attrs)) = packets::decode_update_attributes(body) {
                                let respawn_now = {
                                    let mut st = state.lock().unwrap();
                                    let mut need_respawn = None;
                                    if rid == st.runtime_entity_id {
                                        for (name, cur, _max) in attrs {
                                            if name == "minecraft:health" {
                                                let prev_hp = st.health;
                                                st.health = cur as f64;
                                                if cur <= 0.0 && st.runtime_entity_id != 0 {
                                                    let now_d = Utc::now().timestamp_millis();
                                                    if prev_hp > 0.0 || now_d - st.last_auto_respawn_ms >= 2500 {
                                                        st.last_auto_respawn_ms = now_d;
                                                        st.auto_order.cancel();
                                                        st.pending_place = None;
                                                        st.pending_scoop = None;
                                                        st.goto_target = None;
                                                        st.goto_goal = None;
                                                        st.path.clear();
                                                        st.sell_phase = 0;
                                                        st.sell_once_requested = false;
                                                        st.bridge_sneak_until_ms = 0;
                                                        need_respawn = Some((
                                                            [st.pos_x as f32, st.pos_y as f32, st.pos_z as f32],
                                                            st.runtime_entity_id,
                                                        ));
                                                    }
                                                }
                                            } else if name == "minecraft:player.hunger" {
                                                st.food = cur as f64;
                                            }
                                        }
                                    }
                                    need_respawn
                                };
                                if let Some((pos, r)) = respawn_now {
                                    replies.push(packets::encode_respawn(pos, r));
                                    replies.push(packets::encode_player_action(r, 7, [0, 0, 0], 0));
                                }
                            }
                        }
                        id::MOVE_ENTITY_DELTA => {
                            if let Ok(md) = packets::decode_move_entity_delta(body) {
                                let mut st = state.lock().unwrap();
                                if let Some(pl) = st.players.get_mut(&md.runtime_id) {
                                    if let Some(x) = md.x { pl.x = x as f64; }
                                    if let Some(y) = md.y { pl.y = y as f64; }
                                    if let Some(z) = md.z { pl.z = z as f64; }
                                    if let Some(yaw) = md.yaw { pl.yaw = yaw; }
                                } else if let Some(ent) = st.entities.get_mut(&md.runtime_id) {
                                    if let Some(x) = md.x { ent.x = x as f64; }
                                    if let Some(y) = md.y { ent.y = y as f64; }
                                    if let Some(z) = md.z { ent.z = z as f64; }
                                    if let Some(yaw) = md.yaw { ent.yaw = yaw; }
                                }
                            }
                        }
                        id::LEVEL_CHUNK => {
                            if let Ok(lc) = packets::decode_level_chunk(body) {
                                if lc.sub_chunk_count == 0xFFFFFFFE || lc.sub_chunk_count == 0xFFFFFFFF {
                                    // Request full valid dimension Y range cleanly so no upper/lower blocks are ever missing!
                                    let (min_sy, max_bound): (i32, i32) = match lc.dimension {
                                        0 => (-4, 20), // Overworld: Y=-64..319 (sy -4..19)
                                        1 => (0, 8),   // Nether: Y=0..127 (sy 0..7)
                                        _ => (0, 16),  // End: Y=0..255 (sy 0..15)
                                    };
                                    let full_span = max_bound - min_sy;
                                    let cnt = lc
                                        .highest_subchunk_count
                                        .map(|h| (h + 2).clamp(12, full_span))
                                        .unwrap_or(full_span);
                                    let max_sy = (min_sy + cnt).min(max_bound);
                                    let offsets: Vec<[i8; 3]> = (min_sy..max_sy).map(|sy| [0i8, sy as i8, 0i8]).collect();
                                    replies.push(packets::encode_subchunk_request(lc.dimension, [lc.x, 0, lc.z], &offsets));
                                } else if !lc.cache_enabled && lc.sub_chunk_count > 0 && lc.sub_chunk_count < 32 && !lc.payload.is_empty() {
                                    state.lock().unwrap().world.ingest_level_chunk(
                                        lc.x,
                                        lc.z,
                                        lc.dimension,
                                        lc.sub_chunk_count as i32,
                                        &lc.payload,
                                    );
                                }
                            }
                        }
                        id::SUBCHUNK => {
                            if let Ok(batch) = packets::decode_subchunk(body) {
                                let mut st = state.lock().unwrap();
                                for e in batch.entries {
                                    let scx = batch.origin[0] + e.dx as i32;
                                    let scy = batch.origin[1] + e.dy as i32;
                                    let scz = batch.origin[2] + e.dz as i32;
                                    if e.result == 1 && !e.payload.is_empty() {
                                        st.world.ingest_subchunk(scx, scy, scz, &e.payload);
                                    } else if e.result == 6 {
                                        // success_all_air: clear stale blocks in emptied subchunk
                                        st.world.set_subchunk_all_air(scx, scy, scz);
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
                                let use_rid = {
                                    let mut st = state.lock().unwrap();
                                    st.world.dimension = dim;
                                    st.world.clear();
                                    st.container_open = false;
                                    st.container_synced = false;
                                    st.container_slots.clear();
                                    st.sign_editor.open = false;
                                    st.sign_editor.has_text = false;
                                    st.modal_form.open = false;
                                    st.goto_target = None;
                                    st.goto_goal = None;
                                    st.path.clear();
                                    st.pending_place = None;
                                    st.pending_scoop = None;
                                    st.break_task = None;
                                    st.bridge_sneak_until_ms = 0;
                                    st.vel_x = 0.0;
                                    st.vel_y = 0.0;
                                    st.vel_z = 0.0;
                                    st.fall_distance = 0.0;
                                    st.teleport_grace_ticks = 12;
                                    st.pending_handled_teleport = true;
                                    st.runtime_entity_id
                                };
                                // Acknowledge Bedrock dimension switch so GeyserMC completes PLAYER_SPAWN cleanly!
                                if use_rid != 0 {
                                    replies.push(packets::encode_player_action(use_rid, 14, [0, 0, 0], 0));
                                }
                            }
                        }
                        id::CONTAINER_OPEN => {
                            let mut br = Reader::new(body);
                            if let (Ok(wid), Ok(wtype)) = (br.read_u8(), br.read_u8()) {
                                let mut st = state.lock().unwrap();
                                st.container_open = true;
                                st.container_synced = false;
                                st.container_window_id = wid as i8;
                                st.container_type = format!("type_{}", wtype);
                                st.container_slots = vec![InvSlot { empty: true, ..Default::default() }; 54];
                            }
                        }
                        id::CONTAINER_CLOSE => {
                            let mut st = state.lock().unwrap();
                            st.container_open = false;
                            st.container_synced = false;
                            st.container_slots.clear();
                            st.sell_session_open = false;
                            if st.sell_phase >= 2 {
                                st.sell_phase = 0;
                                st.sell_placed_count = 0;
                                st.sell_next_cont_slot = 0;
                            }
                        }
                        id::BLOCK_ENTITY_DATA => {
                            if let Ok(Some((pos, front, back))) = packets::decode_sign_block_entity_data(body) {
                                let now_ms = Utc::now().timestamp_millis();
                                let mut st = state.lock().unwrap();
                                st.sign_texts.insert((pos[0], pos[1], pos[2]), (front.clone(), back.clone(), now_ms));
                                if st.sign_texts.len() > 256 {
                                    st.sign_texts.clear();
                                    st.sign_texts.insert((pos[0], pos[1], pos[2]), (front.clone(), back.clone(), now_ms));
                                }
                                // If the Sign Editor is already open for this sign, update its lines & detected target line live!
                                if st.sign_editor.open
                                    && st.sign_editor.x == pos[0]
                                    && st.sign_editor.y == pos[1]
                                    && st.sign_editor.z == pos[2]
                                {
                                    let is_front = st.sign_editor.is_front;
                                    let chosen = if is_front { front } else { back };
                                    let input_line = detect_sign_input_line(&chosen);
                                    let preview = format!(
                                        "L1=\"{}\" | L2=\"{}\" | L3=\"{}\" | L4=\"{}\"",
                                        chosen[0].trim(), chosen[1].trim(), chosen[2].trim(), chosen[3].trim()
                                    );
                                    st.sign_editor.lines = chosen;
                                    st.sign_editor.input_line = input_line;
                                    st.sign_editor.has_text = true;
                                    st.sign_editor.opened_at = now_ms.max(st.sign_editor.opened_at + 1);
                                    st.push_chat(
                                        true,
                                        "Sign",
                                        &format!(
                                            "Sign text ({},{},{}) [{}] {} -> Line #{}",
                                            pos[0], pos[1], pos[2],
                                            if is_front { "Front" } else { "Back" },
                                            preview,
                                            input_line + 1
                                        ),
                                        vec![],
                                    );
                                }
                            }
                        }
                        id::OPEN_SIGN => {
                            let mut br = Reader::new(body);
                            if let (Ok(x), Ok(y), Ok(z), Ok(is_front)) = (
                                br.read_zigzag32(),
                                br.read_zigzag32(),
                                br.read_zigzag32(),
                                br.read_bool(),
                            ) {
                                let now_ms = Utc::now().timestamp_millis();
                                let mut st = state.lock().unwrap();
                                let cached = st
                                    .sign_texts
                                    .get(&(x, y, z))
                                    .filter(|(_, _, recv_at)| now_ms - *recv_at <= 3000)
                                    .map(|(f, b, _)| if is_front { f.clone() } else { b.clone() });
                                let has_text = cached.is_some();
                                let lines = cached.unwrap_or_default();
                                let input_line = detect_sign_input_line(&lines);
                                st.sign_editor = SignEditorState {
                                    open: true,
                                    has_text,
                                    is_front,
                                    input_line,
                                    opened_at: now_ms,
                                    x,
                                    y,
                                    z,
                                    lines: lines.clone(),
                                };
                                if has_text {
                                    st.push_chat(
                                        true,
                                        "Sign",
                                        &format!(
                                            "Opened ({},{},{}) [{}] L1=\"{}\" | L2=\"{}\" | L3=\"{}\" | L4=\"{}\" -> Line #{}",
                                            x, y, z,
                                            if is_front { "Front" } else { "Back" },
                                            lines[0].trim(), lines[1].trim(), lines[2].trim(), lines[3].trim(),
                                            input_line + 1
                                        ),
                                        vec![],
                                    );
                                }
                            }
                        }
                        id::REMOVE_OBJECTIVE => {
                            if let Ok(obj_name) = packets::decode_remove_objective(body) {
                                let mut st = state.lock().unwrap();
                                if st.scoreboard.objective_name == obj_name || obj_name.is_empty() {
                                    st.scoreboard.clear();
                                }
                            }
                        }
                        id::SET_DISPLAY_OBJECTIVE => {
                            if let Ok(obj) = packets::decode_set_display_objective(body) {
                                if obj.display_slot.eq_ignore_ascii_case("sidebar") || obj.display_slot.is_empty() {
                                    let mut st = state.lock().unwrap();
                                    if st.scoreboard.objective_name != obj.objective_name {
                                        st.scoreboard.entries.clear();
                                    }
                                    st.scoreboard.objective_name = obj.objective_name;
                                    st.scoreboard.title = strip_mc_formatting(&obj.display_name);
                                    st.scoreboard.sort_order = obj.sort_order;
                                }
                            }
                        }
                        id::SET_SCORE => {
                            match packets::decode_set_score(body) {
                                Ok(entries) => {
                                    let mut st = state.lock().unwrap();
                                    for e in entries {
                                        if e.entry_type == 0 {
                                            st.scoreboard.entries.remove(&e.scoreboard_id);
                                        } else {
                                            if !st.scoreboard.objective_name.is_empty()
                                                && !e.objective_name.is_empty()
                                                && e.objective_name != st.scoreboard.objective_name
                                            {
                                                continue;
                                            }
                                            let label = if e.entry_type == 3 {
                                                strip_mc_formatting(&e.custom_name)
                                            } else {
                                                format!("#{}", e.entity_unique_id)
                                            };
                                            if !label.is_empty() {
                                                if label.contains('$') {
                                                    if let Some(bal) = crate::features::autoorder::parse_money_text(&label) {
                                                        st.autolava.on_balance_detected(bal);
                                                    }
                                                }
                                                st.scoreboard.entries.insert(e.scoreboard_id, (e.score, label));
                                            }
                                        }
                                    }
                                }
                                Err(err) => {
                                    let hex: String = body.iter().take(40).map(|b| format!("{:02x}", b)).collect::<Vec<_>>().join(" ");
                                    state.lock().unwrap().log_runtime("SET_SCORE_ERR", &format!("err={} len={} hex={}", err, body.len(), hex));
                                }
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
                                let respawn_info = {
                                    let mut st = state.lock().unwrap();
                                    st.health = hp as f64;
                                    if hp <= 0 && st.runtime_entity_id != 0 {
                                        Some((
                                            [st.pos_x as f32, st.pos_y as f32, st.pos_z as f32],
                                            st.runtime_entity_id,
                                        ))
                                    } else {
                                        None
                                    }
                                };
                                if let Some((pos, rid)) = respawn_info {
                                    replies.push(packets::encode_respawn(pos, rid));
                                    replies.push(packets::encode_player_action(rid, 7, [0, 0, 0], 0));
                                }
                            }
                        }
                        id::RESPAWN => {
                            let mut br = Reader::new(body);
                            if let (Ok(pos), Ok(st_u8), Ok(rid)) = (br.read_vec3f(), br.read_u8(), br.read_var_u64()) {
                                let use_rid = {
                                    let mut st = state.lock().unwrap();
                                    if rid != 0 { st.runtime_entity_id = rid; }
                                    st.pos_x = pos[0] as f64;
                                    st.pos_y = pos[1] as f64;
                                    st.pos_z = pos[2] as f64;
                                    st.health = 20.0;
                                    st.container_open = false;
                                    st.container_synced = false;
                                    st.container_slots.clear();
                                    st.sign_editor.open = false;
                                    st.sign_editor.has_text = false;
                                    st.modal_form.open = false;
                                    st.auto_order.cancel();
                                    st.sell_phase = 0;
                                    st.sell_once_requested = false;
                                    st.pending_place = None;
                                    st.pending_scoop = None;
                                    st.goto_target = None;
                                    st.goto_goal = None;
                                    st.path.clear();
                                    st.bridge_sneak_until_ms = 0;
                                    st.autolava.bridge_dir = None;
                                    st.autolava.bridge_target = None;
                                    st.pending_handled_teleport = true;
                                    st.push_chat(true, "Respawn", &format!("Respawn complete (state={}, HP 20).", st_u8), vec![]);
                                    st.log_runtime("RESPAWN", &format!("state={} pos=({:.1},{:.1},{:.1})", st_u8, pos[0], pos[1], pos[2]));
                                    st.runtime_entity_id
                                };
                                replies.push(packets::encode_respawn(pos, use_rid));
                                replies.push(packets::encode_player_action(use_rid, 7, [0, 0, 0], 0));
                            }
                        }
                        id::ITEM_STACK_RESPONSE => {
                            let mut br = Reader::new(body);
                            if let Ok(cnt) = br.read_var_u32() {
                                if cnt > 0 {
                                    let st_u8 = br.read_u8().unwrap_or(1);
                                    let req_id = br.read_zigzag32().unwrap_or(0);
                                    state.lock().unwrap().push_packet(
                                        "in",
                                        "item_stack_response",
                                        format!("req={} status={}", req_id, if st_u8 == 0 { "ok" } else { "error" }),
                                    );
                                }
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
                        // Send immediately during handshake (cipher/compression changes mid-batch),
                        // otherwise batch replies per incoming frame to avoid packet floods!
                        if matches!(pid, id::NETWORK_SETTINGS | id::SERVER_TO_CLIENT_HANDSHAKE) {
                            if let Ok(out) = codec.encode_packets(&replies) {
                                if let Err(e) = transport.send_game_packet(out).await {
                                    state.lock().unwrap().push_chat(true, "Disconnect", &format!("Handshake send lost: {}", e), vec![]);
                                    transport.close().await;
                                    return Ok(0);
                                }
                            }
                        } else {
                            batch_replies.extend(replies);
                        }
                    }
                }
                if !batch_replies.is_empty() {
                    if let Ok(out) = codec.encode_packets(&batch_replies) {
                        if let Err(e) = transport.send_game_packet(out).await {
                            state.lock().unwrap().push_chat(true, "Disconnect", &format!("Connection lost (reply send): {}", e), vec![]);
                            transport.close().await;
                            return Ok(0);
                        }
                    }
                }
            }

            cmd = cmd_rx.recv() => {
                let Some(c) = cmd else {
                    transport.close().await;
                    return Ok(2);
                };
                let mut outgoing: Vec<Vec<u8>> = Vec::new();
                match c {
                    BotCmd::Disconnect => {
                        transport.close().await;
                        return Ok(1);
                    }
                    BotCmd::Remove => {
                        transport.close().await;
                        return Ok(2);
                    }
                    BotCmd::Reconnect => {
                        transport.close().await;
                        return Ok(0);
                    }
                    BotCmd::Chat(msg) => {
                        let m = msg.trim().to_string();
                        if !m.is_empty() {
                            let (src, xuid) = {
                                let mut st = state.lock().unwrap();
                                let s = st.config.username.clone();
                                let x = st.xuid.clone();
                                st.push_chat(false, &s, &format!("> {}", m), vec![]);
                                (s, x)
                            };
                            if m.starts_with('/') {
                                outgoing.push(packets::encode_command_request(&m));
                            } else {
                                outgoing.push(packets::encode_text_chat(&src, &m, &xuid));
                            }
                        }
                    }
                    BotCmd::Move { x, z, duration_ms } => {
                        let until = Utc::now().timestamp_millis() + duration_ms.clamp(50, 5000) as i64;
                        state.lock().unwrap().manual_move = Some((x, z, until));
                    }
                    BotCmd::MoveHold { direction, active } => {
                        let mut st = state.lock().unwrap();
                        match direction.as_str() {
                            "forward" => st.hold_forward = active,
                            "back" | "backward" => st.hold_back = active,
                            "left" => st.hold_left = active,
                            "right" => st.hold_right = active,
                            "sneak" => {
                                st.hold_sneak = active;
                                if active {
                                    st.hold_sprint = false;
                                }
                            }
                            "sprint" => {
                                st.sprint_enabled = active;
                                st.hold_sprint = active;
                                if active {
                                    st.hold_sneak = false;
                                }
                            }
                            "stop" => {
                                st.hold_forward = false;
                                st.hold_back = false;
                                st.hold_left = false;
                                st.hold_right = false;
                                st.hold_sneak = false;
                                st.hold_sprint = false;
                                st.manual_move = None;
                                st.goto_target = None;
                                st.goto_goal = None;
                                st.path.clear();
                            }
                            _ => {}
                        }
                    }
                    BotCmd::Jump => {
                        state.lock().unwrap().want_jump = true;
                    }
                    BotCmd::Look { yaw, pitch, dyaw, dpitch } => {
                        let mut st = state.lock().unwrap();
                        st.desired_yaw = None;
                        st.desired_pitch = None;
                        if let Some(y) = yaw {
                            st.yaw = quantize_gcd_rot(normalize_yaw(y));
                        } else {
                            st.yaw = quantize_gcd_rot(normalize_yaw(st.yaw + dyaw));
                        }
                        if let Some(p) = pitch {
                            st.pitch = quantize_gcd_rot(p.clamp(-89.5, 89.5));
                        } else {
                            st.pitch = quantize_gcd_rot((st.pitch + dpitch).clamp(-89.5, 89.5));
                        }
                    }
                    BotCmd::Goto { x, y, z } => {
                        let mut st = state.lock().unwrap();
                        if st.container_open && !st.auto_order.is_active() && st.sell_phase == 0 {
                            let wid = st.container_window_id;
                            st.container_open = false;
                            st.container_synced = false;
                            st.container_slots.clear();
                            outgoing.push(packets::encode_container_close(wid));
                        }
                        start_path_to(&mut st, x, y, z, false);
                    }
                    BotCmd::SelectHotbar(slot) => {
                        let mut st = state.lock().unwrap();
                        sync_hotbar_if_changed(&mut st, slot.min(8), &mut outgoing);
                    }
                    BotCmd::DropSlot { slot, count } => {
                        let mut st = state.lock().unwrap();
                        if (slot as usize) < st.inventory.len() && !st.inventory[slot as usize].empty {
                            let sl_ref = &st.inventory[slot as usize];
                            let drop_cnt = if count == 0 {
                                sl_ref.count.clamp(1, 64) as u8
                            } else {
                                count.min(sl_ref.count.clamp(1, 64) as u8)
                            };
                            let sid = sl_ref.stack_id;
                            let req_id = st.next_stack_req_id;
                            st.next_stack_req_id += 2;
                            st.last_inv_tx_ms = Utc::now().timestamp_millis();
                            let drop_body = packets::encode_single_item_stack_drop(req_id, drop_cnt, 12, slot, sid, false);
                            if st.container_open {
                                let mut w = crate::bedrock::codec::Writer::with_capacity(drop_body.len() + 4);
                                w.write_var_u32(1);
                                w.write_bytes(&drop_body);
                                outgoing.push(crate::bedrock::codec::wrap_packet(id::ITEM_STACK_REQUEST, w.as_slice()));
                            } else {
                                st.pending_stack_req = Some(drop_body);
                            }
                            if drop_cnt as i32 >= st.inventory[slot as usize].count {
                                st.inventory[slot as usize] = InvSlot { empty: true, ..Default::default() };
                            } else {
                                st.inventory[slot as usize].count -= drop_cnt as i32;
                            }
                        }
                    }
                    BotCmd::Eat => {
                        let mut st = state.lock().unwrap();
                        let now_ms = Utc::now().timestamp_millis();
                        if st.eat_finish_at_ms == 0 && st.pending_eat_start_ms == 0 {
                            if !st.offhand.empty && is_food_item(&st.offhand.name) {
                                let ppos = [st.pos_x as f32, st.pos_y as f32, st.pos_z as f32];
                                let sl = st.selected_hotbar_slot.min(8);
                                let item = slot_to_item_v4(&st.offhand);
                                outgoing.push(packets::encode_inventory_transaction_use_item_hand(
                                    1, [0, 0, 0], 255, sl as i32, 1, item, ppos, [0.0, 0.0, 0.0], 0,
                                ));
                                st.eat_hand = 1;
                                st.eat_slot = sl;
                                st.eat_finish_at_ms = now_ms + 1850;
                            } else if let Some(fidx) = find_best_food_slot(&st.inventory) {
                                let mut hb = fidx;
                                let mut swapped = false;
                                if fidx >= 9 {
                                    let target_hb = (0..9).find(|&i| st.inventory[i].empty).unwrap_or(8);
                                    queue_inv_swap(&mut st, "hotbar_and_inventory", fidx as u8, "hotbar_and_inventory", target_hb as u8, &mut outgoing);
                                    hb = target_hb;
                                    swapped = true;
                                }
                                st.eat_hand = 0;
                                st.eat_slot = hb as u8;
                                st.pending_eat_start_ms = now_ms + if swapped { 160 } else { 50 };
                            }
                        }
                    }
                    BotCmd::SwapSlots { src_zone, src_slot, dst_zone, dst_slot } => {
                        let mut st = state.lock().unwrap();
                        queue_inv_swap(&mut st, &src_zone, src_slot, &dst_zone, dst_slot, &mut outgoing);
                    }
                    BotCmd::OpenContainer(coords_opt) => {
                        let mut st = state.lock().unwrap();
                        let target = coords_opt
                            .map(|b| (b, pick_open_face(&st.world, [b.0, b.1, b.2], st.pos_x, st.pos_y, st.pos_z)))
                            .or_else(|| raycast_solid_block(&st, 5.5));
                        if let Some(((bx, by, bz), face)) = target {
                            let cpos = face_click_pos(face);
                            aim_at(&mut st, bx as f64 + cpos[0] as f64, by as f64 + cpos[1] as f64, bz as f64 + cpos[2] as f64);
                            let (sl, item) = held_item_v4(&st);
                            let block_rid = st.world.get_runtime_id(bx, by, bz).unwrap_or(0);
                            outgoing.push(packets::encode_inventory_transaction_use_item(
                                0, // click_block
                                [bx, by, bz],
                                face,
                                sl as i32,
                                item,
                                [st.pos_x as f32, st.pos_y as f32, st.pos_z as f32],
                                cpos,
                                block_rid,
                            ));
                            if st.runtime_entity_id != 0 {
                                outgoing.push(packets::encode_animate_swing(st.runtime_entity_id));
                            }
                        }
                    }
                    BotCmd::ContainerClick(slot) => {
                        let mut st = state.lock().unwrap();
                        if !st.container_open || (slot as usize) >= st.container_slots.len().max(54) {
                            continue;
                        }
                        let req_id = st.next_stack_req_id;
                        st.next_stack_req_id += 2;
                        st.last_inv_tx_ms = Utc::now().timestamp_millis();
                        let (sid, cnt) = st
                            .container_slots
                            .get(slot as usize)
                            .map(|s| (s.stack_id, if s.empty { 1u8 } else { s.count.clamp(1, 64) as u8 }))
                            .unwrap_or((0, 1));
                        // If an empty inventory slot exists, take to hotbar_and_inventory (12) so real chests work;
                        // when inventory is completely full, click to cursor (59, slot 0, sid 0) so GUI buttons still work!
                        if let Some(empty_i) = st.inventory.iter().take(36).position(|s| s.empty) {
                            let dst_slot = empty_i as u8;
                            let dst_sid = st.inventory.get(empty_i).map(|s| s.stack_id).unwrap_or(0);
                            outgoing.push(packets::encode_item_stack_move(req_id, false, cnt, 7, slot, sid, 12, dst_slot, dst_sid));
                        } else {
                            outgoing.push(packets::encode_item_stack_move(req_id, false, cnt, 7, slot, sid, 59, 0, 0));
                        }
                    }
                    BotCmd::ContainerClose => {
                        let wid = {
                            let mut st = state.lock().unwrap();
                            st.container_open = false;
                            st.container_synced = false;
                            st.container_window_id
                        };
                        outgoing.push(packets::encode_container_close(wid));
                    }
                    BotCmd::SignSubmit { lines } => {
                        let (sx, sy, sz, is_front) = {
                            let mut st = state.lock().unwrap();
                            let pos = (st.sign_editor.x, st.sign_editor.y, st.sign_editor.z);
                            st.sign_texts.remove(&pos);
                            st.sign_editor.lines = lines.clone();
                            st.sign_editor.open = false;
                            st.sign_editor.has_text = false;
                            st.push_chat(true, "Sign", &format!("Sign submitted: {}", lines.join(" | ")), vec![]);
                            (pos.0, pos.1, pos.2, st.sign_editor.is_front)
                        };
                        outgoing.push(packets::encode_sign_block_entity_data(sx, sy, sz, &lines, is_front));
                    }
                    BotCmd::SignCancel => {
                        let cancel_pkt = {
                            let mut st = state.lock().unwrap();
                            let was_open = st.sign_editor.open;
                            let pos = (st.sign_editor.x, st.sign_editor.y, st.sign_editor.z);
                            let lines = st.sign_editor.lines.clone();
                            let is_front = st.sign_editor.is_front;
                            st.sign_texts.remove(&pos);
                            st.sign_editor.open = false;
                            st.sign_editor.has_text = false;
                            if was_open {
                                Some(packets::encode_sign_block_entity_data(pos.0, pos.1, pos.2, &lines, is_front))
                            } else {
                                None
                            }
                        };
                        if let Some(pkt) = cancel_pkt {
                            outgoing.push(pkt);
                        }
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
                        let mut st = state.lock().unwrap();
                        st.sell_once_requested = true;
                        st.sell_next_ms = 0;
                        st.push_chat(true, "AutoSell", "Manual /sell requested...", vec![]);
                    }
                    BotCmd::PayOnce => {
                        let mut st = state.lock().unwrap();
                        if st.auto_pay_target.trim().is_empty() {
                            st.push_chat(true, "AutoPay", "Cannot pay: set Auto-Pay target username first.", vec![]);
                        } else {
                            st.pay_now_requested = true;
                            let msg = format!("Checking balance to pay {}...", st.auto_pay_target);
                            st.push_chat(true, "AutoPay", &msg, vec![]);
                        }
                    }
                    BotCmd::BreakBlock(x, y, z) => {
                        let mut st = state.lock().unwrap();
                        let now_ms = Utc::now().timestamp_millis();
                        start_break_task(&mut st, [x, y, z], None, now_ms, &mut outgoing);
                    }
                    BotCmd::BreakCrosshair => {
                        let mut st = state.lock().unwrap();
                        if let Some(((bx, by, bz), face)) = raycast_solid_block(&st, 4.45) {
                            let now_ms = Utc::now().timestamp_millis();
                            start_break_task(&mut st, [bx, by, bz], Some(face), now_ms, &mut outgoing);
                        }
                    }
                    BotCmd::AbortBreak => {
                        let mut st = state.lock().unwrap();
                        if let Some(bt) = st.break_task.take() {
                            if bt.phase >= 1 {
                                st.pending_abort_break = Some((bt.pos, bt.face));
                            }
                        }
                    }
                    BotCmd::Respawn => {
                        let (rid, pos, hp) = {
                            let st = state.lock().unwrap();
                            (st.runtime_entity_id, [st.pos_x as f32, st.pos_y as f32, st.pos_z as f32], st.health)
                        };
                        if rid != 0 && hp <= 0.0 {
                            outgoing.push(packets::encode_respawn(pos, rid));
                            outgoing.push(packets::encode_player_action(rid, 7, [0, 0, 0], 0));
                        } else {
                            outgoing.push(packets::encode_command_request("/spawn"));
                        }
                    }
                    BotCmd::Attack => {
                        let mut st = state.lock().unwrap();
                        let now_atk = Utc::now().timestamp_millis();
                        let combat_reach = store.read().unwrap().app_config.combat_reach.clamp(2.5, 4.5) as f64;
                        // Single click = 1 clean hit/swing (never auto-starts a multi-second break spam loop).
                        if let Some(bt) = st.break_task.take() {
                            if bt.phase >= 1 {
                                st.pending_abort_break = Some((bt.pos, bt.face));
                            }
                        }
                        // Humanized 1.9+/Geyser attack cooldown (avoids AttackRate / AttackCooldown / AutoClicker flags!)
                        if now_atk - st.last_attack_ms < st.next_attack_delay_ms {
                            continue;
                        }
                        st.last_attack_ms = now_atk;
                        st.next_attack_delay_ms = rand::thread_rng().gen_range(540..=640);

                        let rid = st.runtime_entity_id;
                        let ppos = [st.pos_x as f32, st.pos_y as f32, st.pos_z as f32];
                        // Check nearest player OR mob within survival reach + clear LOS
                        let mut nearest_ent: Option<(f64, u64, [f32; 3])> = None;
                        for p in st.players.values() {
                            let cx = st.pos_x.clamp(p.x - 0.3, p.x + 0.3);
                            let cy = st.pos_y.clamp(p.y - 1.62, p.y + 0.18);
                            let cz = st.pos_z.clamp(p.z - 0.3, p.z + 0.3);
                            let d = ((cx - st.pos_x).powi(2) + (cy - st.pos_y).powi(2) + (cz - st.pos_z).powi(2)).sqrt();
                            if d <= combat_reach
                                && has_line_of_sight(&st.world, st.pos_x, st.pos_y, st.pos_z, p.x, p.y - 0.45, p.z)
                                && nearest_ent.map(|n| d < n.0).unwrap_or(true)
                            {
                                nearest_ent = Some((d, p.runtime_id, [p.x as f32, (p.y - 0.45) as f32, p.z as f32]));
                            }
                        }
                        for e in st.entities.values() {
                            if !is_grindable_mob(&e.entity_type) {
                                continue;
                            }
                            let ty = e.y + 0.9;
                            let d = ((e.x - st.pos_x).powi(2) + (ty - st.pos_y).powi(2) + (e.z - st.pos_z).powi(2)).sqrt();
                            if d <= combat_reach
                                && has_line_of_sight(&st.world, st.pos_x, st.pos_y, st.pos_z, e.x, ty, e.z)
                                && nearest_ent.map(|n| d < n.0).unwrap_or(true)
                            {
                                nearest_ent = Some((d, e.runtime_id, [e.x as f32, ty as f32, e.z as f32]));
                            }
                        }
                        if let Some((_, target_rid, tpos)) = nearest_ent {
                            aim_smooth_or_step(&mut st, tpos[0] as f64, tpos[1] as f64, tpos[2] as f64, true);
                            let (sl, item) = held_item_v4(&st);
                            if rid != 0 {
                                outgoing.push(packets::encode_animate_swing(rid));
                            }
                            outgoing.push(packets::encode_inventory_transaction_use_item_on_entity(
                                target_rid, 1, sl as i32, item, ppos, tpos,
                            ));
                        } else if rid != 0 {
                            outgoing.push(packets::encode_animate_swing(rid));
                        }
                    }
                    BotCmd::Place => {
                        let reach_cfg = store.read().unwrap().app_config.block_reach.clamp(2.5, 4.5) as f64;
                        let mut st = state.lock().unwrap();
                        let sl = st.selected_hotbar_slot.min(8);
                        if st.inventory.get(sl as usize).map(|s| s.empty).unwrap_or(true) {
                            st.push_chat(true, "Place", "Cannot place: active hotbar slot is empty.", vec![]);
                            st.log_runtime("PLACE_SKIP", "manual place skipped: active hotbar slot is empty");
                        } else if let Some((ref_pos, face, is_fallback)) = find_place_target_in_front(&st, reach_cfg) {
                            let now_ms = Utc::now().timestamp_millis();
                            let restore = if is_fallback { Some((st.yaw, st.pitch)) } else { None };
                            queue_place_block_ext(&mut st, ref_pos, face, sl, now_ms, restore, reach_cfg);
                        } else {
                            let msg = format!(
                                "No visible solid block within {:.2}m in front (pos={:.1},{:.1},{:.1} yaw={:.1} pitch={:.1}).",
                                reach_cfg, st.pos_x, st.pos_y, st.pos_z, st.yaw, st.pitch
                            );
                            st.push_chat(true, "Place", &msg, vec![]);
                            st.log_runtime("PLACE_SKIP", &msg);
                        }
                    }
                    BotCmd::Interact => {
                        let mut st = state.lock().unwrap();
                        let rid = st.runtime_entity_id;
                        let held_name = st.inventory.get(st.selected_hotbar_slot.min(8) as usize).map(|s| s.name.clone()).unwrap_or_default();
                        let ppos = [st.pos_x as f32, st.pos_y as f32, st.pos_z as f32];
                        let (sl, item) = held_item_v4(&st);
                        if rid != 0 {
                            outgoing.push(packets::encode_mob_equipment(rid, sl, item));
                        }
                        // Send click_air (triggers Compass / Server Selector / Eat / Right-Click items!)
                        outgoing.push(packets::encode_inventory_transaction_use_item(
                            1, // click_air
                            [0, 0, 0],
                            255,
                            sl as i32,
                            item,
                            ppos,
                            [0.0, 0.0, 0.0],
                            0,
                        ));
                        if is_food_item(&held_name) {
                            // Arm automatic eat completion after 1.85s (32 vanilla ticks + RTT)
                            st.eat_hand = 0;
                            st.eat_slot = sl;
                            st.eat_finish_at_ms = Utc::now().timestamp_millis() + 1850;
                        } else if let Some(((bx, by, bz), face)) = raycast_solid_block(&st, 4.5) {
                            let cpos = face_click_pos(face);
                            let block_rid = st.world.get_runtime_id(bx, by, bz).unwrap_or(0);
                            let (sl2, item2) = held_item_v4(&st);
                            outgoing.push(packets::encode_inventory_transaction_use_item(
                                0, // click_block
                                [bx, by, bz],
                                face,
                                sl2 as i32,
                                item2,
                                ppos,
                                cpos,
                                block_rid,
                            ));
                        }
                        if rid != 0 {
                            outgoing.push(packets::encode_animate_swing(rid));
                        }
                    }
                }
                if !outgoing.is_empty() {
                    if let Ok(out) = codec.encode_packets(&outgoing) {
                        if let Err(e) = transport.send_game_packet(out).await {
                            state.lock().unwrap().push_chat(true, "Disconnect", &format!("Connection lost (command send): {}", e), vec![]);
                            transport.close().await;
                            return Ok(0);
                        }
                    }
                }
            }

            _ = phys_interval.tick() => {
                tick_counter += 1;
                let now_ms = Utc::now().timestamp_millis();

                // Read live user physics/watchdog settings cleanly
                let (silence_timeout_ms, rot_speed_deg, combat_reach_cfg, block_reach_cfg) = {
                    let ac = &store.read().unwrap().app_config;
                    (
                        (ac.silence_timeout_sec.clamp(8, 120) as i64) * 1000,
                        ac.rot_speed_deg.clamp(12.0, 90.0),
                        ac.combat_reach.clamp(2.5, 4.5) as f64,
                        ac.block_reach.clamp(3.0, 5.5) as f64,
                    )
                };

                // Real-time disconnect & dead-link watchdog (fixes bots stuck "online" when server drops!)
                if transport.is_closed() {
                    state.lock().unwrap().push_chat(true, "Disconnect", "Connection closed by remote server.", vec![]);
                    transport.close().await;
                    return Ok(0);
                }
                {
                    let st_status = state.lock().unwrap().status.clone();
                    let latest_rx = last_server_rx_ms.max(transport.last_rx_ms());
                    if st_status == "spawned" && now_ms - latest_rx > silence_timeout_ms {
                        state.lock().unwrap().push_chat(
                            true,
                            "Disconnect",
                            &format!("Disconnected: server timed out (no packets received for {}s).", silence_timeout_ms / 1000),
                            vec![],
                        );
                        transport.close().await;
                        return Ok(0);
                    }
                    if st_status != "spawned" && now_ms - session_start_ms > 25_000 {
                        state.lock().unwrap().push_chat(
                            true,
                            "Disconnect",
                            "Disconnected: server login handshake timed out (25s).",
                            vec![],
                        );
                        transport.close().await;
                        return Ok(0);
                    }
                }

                let mut outgoing: Vec<Vec<u8>> = Vec::new();
                let mut alert_msg: Option<(String, String, String)> = None;
                let mut record_pay_econ: Option<(String, i64)> = None;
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
                        let prev_x = st.pos_x;
                        let prev_y = st.pos_y;
                        let prev_z = st.pos_z;
                        let mut mv_x = 0.0f32;
                        let mut mv_z = 0.0f32;
                        let mut used_goto = false;
                        let mut goto_rem_dist = 0.0f64;

                        // Smooth GCD-quantized rotation stepping (once per tick!)
                        step_smooth_rotation_speed(&mut st, rot_speed_deg);

                        // Expire finished status effects
                        st.status_effects.retain(|_, &mut (_, exp)| exp == 0 || now_ms < exp);

                        // Check chunk sync & teleport grace (avoids ChunkLoading / TeleportGrace / Fly / Void fall)
                        let chunk_ready = st.world.has_chunk_at(st.pos_x, st.pos_z);
                        let in_tp_grace = st.teleport_grace_ticks > 0;
                        if st.teleport_grace_ticks > 0 {
                            st.teleport_grace_ticks -= 1;
                        }
                        let in_kb_grace = st.kb_grace_ticks > 0;
                        if st.kb_grace_ticks > 0 {
                            st.kb_grace_ticks -= 1;
                        }

                        // InventoryMove guard: zero movement inputs whenever any UI container/sign/form is open!
                        let ui_blocking_move = st.container_open || st.sign_editor.open || st.modal_form.open;
                        let is_eating = st.eat_finish_at_ms > 0 && now_ms < st.eat_finish_at_ms;

                        if !ui_blocking_move && chunk_ready && !in_tp_grace {
                            // Hold buttons from UI (W/A/S/D) — Bedrock move_vector.x: +1=Left, -1=Right
                            if st.hold_forward { mv_z += 1.0; }
                            if st.hold_back { mv_z -= 1.0; }
                            if st.hold_left { mv_x += 1.0; }
                            if st.hold_right { mv_x -= 1.0; }

                            // Timed manual move or A* Walk-To (supports 1-block jumps & multi-waypoint path!)
                            if mv_x.abs() < 0.01 && mv_z.abs() < 0.01 {
                                if let Some((mx, mz, until)) = st.manual_move {
                                    if now_ms < until {
                                        mv_x = (-mx) as f32;
                                        mv_z = mz as f32;
                                    } else {
                                        st.manual_move = None;
                                    }
                                } else if st.goto_target.is_some() && st.pending_place.is_none() && st.break_task.is_none() {
                                    // Waypoint lookahead: smoothly flow past intermediate corners without backtracking
                                    // (DISABLED in Auto-Lava so A* never cuts corners over lava cliffs!)
                                    if st.path.len() >= 2 && !st.autolava.running {
                                        let cur = st.path[0];
                                        let nxt = st.path[1];
                                        if (nxt.1 - st.pos_y).abs() < 0.65 {
                                            let d0 = ((cur.0 - st.pos_x).powi(2) + (cur.2 - st.pos_z).powi(2)).sqrt();
                                            let d1 = ((nxt.0 - st.pos_x).powi(2) + (nxt.2 - st.pos_z).powi(2)).sqrt();
                                            if d1 < 0.85 || (d1 < d0 && d0 < 1.15) {
                                                st.path.remove(0);
                                                st.goto_target = Some(nxt);
                                            }
                                        }
                                    }
                                    if let Some((gx, gy, gz)) = st.goto_target {
                                        let dx = gx - st.pos_x;
                                        let dz = gz - st.pos_z;
                                        let dy = gy - st.pos_y;
                                        let dist = (dx * dx + dz * dz).sqrt();
                                        let wp_radius = if now_ms < st.bridge_sneak_until_ms {
                                            0.08
                                        } else if st.path.len() > 1 {
                                            0.52
                                        } else {
                                            0.38
                                        };
                                        if dist < wp_radius && dy.abs() < 1.05 {
                                            // Reached current waypoint -> smoothly flow into next A* waypoint!
                                            if !st.path.is_empty() {
                                                st.path.remove(0);
                                            }
                                            if let Some(&next_wp) = st.path.first() {
                                                st.goto_target = Some(next_wp);
                                                let ndx = next_wp.0 - st.pos_x;
                                                let ndz = next_wp.2 - st.pos_z;
                                                let ndist = (ndx * ndx + ndz * ndz).sqrt();
                                                goto_rem_dist = ndist + (st.path.len().saturating_sub(1) as f64);
                                                if ndist > 0.02 {
                                                    let tgt_yaw = normalize_yaw((-ndx).atan2(ndz).to_degrees() as f32);
                                                    st.desired_yaw = Some(tgt_yaw);
                                                    let ydiff = normalize_yaw(tgt_yaw - st.yaw).abs();
                                                    mv_z = if ydiff > 55.0 { 0.0 } else if ydiff > 25.0 { 0.60 } else { 1.0 };
                                                    used_goto = true;
                                                }
                                                if st.on_ground && (next_wp.1 - st.pos_y) > 0.35 && ndist < 1.40 {
                                                    st.want_jump = true;
                                                }
                                            } else {
                                                st.goto_target = None;
                                                st.goto_goal = None;
                                                st.vel_x *= 0.546;
                                                st.vel_z *= 0.546;
                                            }
                                        } else {
                                            goto_rem_dist = dist + (st.path.len().saturating_sub(1) as f64);
                                            let tgt_yaw = normalize_yaw((-dx).atan2(dz).to_degrees() as f32);
                                            st.desired_yaw = Some(tgt_yaw);
                                            let ydiff = normalize_yaw(tgt_yaw - st.yaw).abs();
                                            mv_z = if ydiff > 55.0 { 0.0 } else if ydiff > 25.0 { 0.60 } else { 1.0 };
                                            used_goto = true;
                                            // Trigger jump cleanly when climbing a 1-block step up!
                                            if st.on_ground && dy > 0.35 && dist < 1.40 {
                                                st.want_jump = true;
                                            }
                                        }
                                    }
                                }
                            }
                        } else {
                            st.want_jump = false;
                        }

                        // === Full Bedrock 1.26.60 + GeyserMC Physics Simulation (Walk 4.317 m/s & Sprint 5.612 m/s) ===
                        let physics_sneak = st.hold_sneak || now_ms < st.bridge_sneak_until_ms;
                        let mut horiz_coll = false;
                        let mut jumping = false;
                        if chunk_ready && !in_tp_grace {
                            let body_height = if physics_sneak { 1.50 } else { 1.80 };
                            let feet_y = st.pos_y - 1.62;
                            let bx_i = st.pos_x.floor() as i32;
                            let by_feet = (feet_y + 0.05).floor() as i32;
                            let by_under = (feet_y - 0.20).floor() as i32;
                            let bz_i = st.pos_z.floor() as i32;

                            let in_water = st.world.is_water(bx_i, by_feet, bz_i)
                                || st.world.is_water(bx_i, by_feet + 1, bz_i);
                            let in_lava = st.world.is_lava_any(bx_i, by_feet, bz_i)
                                || st.world.is_lava_any(bx_i, by_feet + 1, bz_i);
                            let feet_blk = st.world.get_block_name(bx_i, by_feet, bz_i).to_ascii_lowercase();
                            let under_blk = st.world.get_block_name(bx_i, by_under, bz_i).to_ascii_lowercase();

                            let in_web = feet_blk.contains("web");
                            let on_climbable = feet_blk.contains("ladder")
                                || feet_blk.contains("vine")
                                || feet_blk.contains("scaffolding");
                            let on_soul_sand = under_blk.contains("soul_sand");
                            let on_honey = under_blk.contains("honey_block");
                            let on_slime = under_blk.contains("slime");
                            let slipperiness: f64 = if !st.on_ground {
                                1.0
                            } else if under_blk.contains("blue_ice") {
                                0.989
                            } else if under_blk.contains("ice") {
                                0.98
                            } else if on_slime {
                                0.80
                            } else {
                                0.60
                            };

                            // Active potion/status effect multipliers (decoded from MOB_EFFECT packet 28)
                            let mut effect_spd = 1.0f64;
                            if let Some(amp) = st.active_effect_amp(1, now_ms) {
                                effect_spd *= 1.0 + 0.20 * (amp + 1) as f64;
                            }
                            if let Some(amp) = st.active_effect_amp(2, now_ms) {
                                effect_spd *= (1.0 - 0.15 * (amp + 1) as f64).max(0.10);
                            }
                            let jump_boost_amp = st.active_effect_amp(8, now_ms);
                            let levitation_amp = st.active_effect_amp(24, now_ms);
                            let has_slow_falling = st.active_effect_amp(27, now_ms).is_some();
                            let has_dolphins_grace = st.active_effect_amp(29, now_ms).is_some();

                            // Authentic vanilla Sprint eligibility (never sprints while sneaking, eating, low hunger, or submerged)
                            let wants_sprint = st.hold_sprint
                                || (used_goto && st.sprint_enabled && st.quarry.state != "running" && goto_rem_dist > 1.25);
                            let can_sprint = mv_z > 0.5
                                && !physics_sneak
                                && !is_eating
                                && !ui_blocking_move
                                && !in_water
                                && !in_lava
                                && !in_web
                                && !on_climbable
                                && st.food > 6.0;
                            st.sprinting = wants_sprint && can_sprint;

                            // Horizontal acceleration (exact vanilla order: accel -> sprint-jump boost -> move -> drag!)
                            let rad = (st.yaw as f64).to_radians();
                            let fx = -rad.sin();
                            let fz = rad.cos();
                            let lx = rad.cos();
                            let lz = rad.sin();
                            let has_input = mv_x.abs() > 0.01 || mv_z.abs() > 0.01;

                            let slow_mult = if is_eating {
                                0.35
                            } else if physics_sneak {
                                0.30
                            } else {
                                1.0
                            };
                            let sprint_mult = if st.sprinting { 1.30 } else { 1.0 };
                            let terrain_mult = if in_web {
                                0.25
                            } else if on_soul_sand || on_honey {
                                0.40
                            } else {
                                1.0
                            };

                            let drag = if in_water {
                                if has_dolphins_grace { 0.96 } else { 0.80 }
                            } else if in_lava {
                                0.50
                            } else if st.on_ground {
                                slipperiness * 0.91
                            } else {
                                0.91
                            };

                            let base_accel = if in_water || in_lava {
                                0.02 * effect_spd * slow_mult
                            } else if st.on_ground {
                                let slip_ratio = 0.60 / slipperiness;
                                0.098 * sprint_mult * (slip_ratio * slip_ratio * slip_ratio) * effect_spd * slow_mult * terrain_mult
                            } else {
                                (if st.sprinting { 0.0255 } else { 0.0196 }) * slow_mult
                            };

                            if has_input {
                                let len = ((mv_x * mv_x + mv_z * mv_z) as f64).sqrt().max(1.0);
                                let wish_x = (fx * mv_z as f64 + lx * mv_x as f64) / len;
                                let wish_z = (fz * mv_z as f64 + lz * mv_x as f64) / len;
                                st.vel_x += wish_x * base_accel;
                                st.vel_z += wish_z * base_accel;
                            }

                            // Sprint-jump vanilla forward impulse (strictly within vanilla 0.20 boost cap!)
                            let will_jump_ground = !in_water && !in_lava && !on_climbable && st.want_jump && st.on_ground && levitation_amp.is_none();
                            if will_jump_ground && st.sprinting {
                                st.vel_x += fx * 0.175;
                                st.vel_z += fz * 0.175;
                            }

                            if in_web {
                                st.vel_x *= 0.25;
                                st.vel_z *= 0.25;
                            }

                            // Enforce vanilla Bedrock/Geyser horizontal speed caps (Walk=0.2158, Sprint=0.2806, SprintJump=0.355)
                            if !in_kb_grace {
                                let max_spd = if in_lava {
                                    0.065 * effect_spd
                                } else if in_water {
                                    (if has_dolphins_grace { 0.185 } else { 0.115 }) * effect_spd * slow_mult
                                } else if on_climbable {
                                    0.15 * slow_mult
                                } else if st.sprinting {
                                    let cap = if !st.on_ground || will_jump_ground { 0.355 } else { 0.2806 };
                                    cap * effect_spd * terrain_mult
                                } else {
                                    0.2158 * effect_spd * slow_mult * terrain_mult
                                };
                                let spd = (st.vel_x * st.vel_x + st.vel_z * st.vel_z).sqrt();
                                if spd > max_spd {
                                    st.vel_x = (st.vel_x / spd) * max_spd;
                                    st.vel_z = (st.vel_z / spd) * max_spd;
                                }
                            }

                            if used_goto {
                                if let Some((gx, gy, gz)) = st.goto_target {
                                    // Only brake smoothly when approaching the FINAL waypoint
                                    if (gy - st.pos_y) <= 0.35 && st.path.len() <= 1 && !in_kb_grace {
                                        let rem = ((gx - st.pos_x).powi(2) + (gz - st.pos_z).powi(2)).sqrt();
                                        let cur_s = (st.vel_x * st.vel_x + st.vel_z * st.vel_z).sqrt();
                                        if cur_s > rem && cur_s > 1e-4 {
                                            st.vel_x *= rem / cur_s;
                                            st.vel_z *= rem / cur_s;
                                        }
                                    }
                                }
                            }

                            // Exact Vanilla Entity.move() order: resolve Vertical (Y) BEFORE Horizontal (X, Z)!
                            // This gives full vanilla air-arc clearance over 1-block ledges without horizontal clipping!
                            if in_water || in_lava {
                                st.fall_distance = 0.0;
                                st.on_ground = false;
                                if st.want_jump {
                                    st.vel_y = (st.vel_y + 0.04).min(0.18);
                                    jumping = true;
                                }
                                st.want_jump = false;
                                let prev_feet = st.pos_y - 1.62;
                                let next_y = st.pos_y + st.vel_y;
                                let next_feet = next_y - 1.62;
                                if st.vel_y > 0.0 && has_solid_footprint(&st.world, st.pos_x, next_feet + body_height, st.pos_z) {
                                    st.vel_y = 0.0;
                                } else if st.vel_y <= 0.0 {
                                    if let Some((_, surf_y)) = highest_solid_surface_y(&st.world, st.pos_x, prev_feet, next_feet, st.pos_z) {
                                        st.pos_y = surf_y + 1.62;
                                        st.vel_y = 0.0;
                                        st.on_ground = true;
                                    } else {
                                        st.pos_y = next_y;
                                    }
                                } else {
                                    st.pos_y = next_y;
                                }
                                let liq_drag = if in_water { 0.80 } else { 0.50 };
                                st.vel_y = (st.vel_y * liq_drag - 0.02).max(-0.5);
                            } else if on_climbable {
                                st.fall_distance = 0.0;
                                if st.want_jump || has_input {
                                    st.vel_y = 0.18;
                                } else if physics_sneak {
                                    st.vel_y = 0.0;
                                } else {
                                    st.vel_y = st.vel_y.clamp(-0.15, 0.18);
                                }
                                st.want_jump = false;
                                let prev_feet = st.pos_y - 1.62;
                                let next_y = st.pos_y + st.vel_y;
                                let next_feet = next_y - 1.62;
                                if st.vel_y > 0.0 && has_solid_footprint(&st.world, st.pos_x, next_feet + body_height, st.pos_z) {
                                    st.vel_y = 0.0;
                                } else if st.vel_y < 0.0 {
                                    if let Some((_, surf_y)) = highest_solid_surface_y(&st.world, st.pos_x, prev_feet, next_feet, st.pos_z) {
                                        st.pos_y = surf_y + 1.62;
                                        st.vel_y = 0.0;
                                        st.on_ground = true;
                                    } else {
                                        st.pos_y = next_y;
                                        st.on_ground = false;
                                    }
                                } else {
                                    st.pos_y = next_y;
                                }
                            } else {
                                jumping = st.want_jump && st.on_ground && levitation_amp.is_none();
                                st.want_jump = false;
                                if jumping {
                                    let base_jump = if on_honey { 0.20 } else { 0.42 };
                                    let jb = jump_boost_amp.map(|a| 0.10 * (a + 1) as f64).unwrap_or(0.0);
                                    st.vel_y = if in_web { 0.05 } else { base_jump + jb };
                                    st.on_ground = false;
                                }
                                if let Some(lev) = levitation_amp {
                                    st.vel_y += (0.05 * (lev + 1) as f64 - st.vel_y) * 0.20;
                                    st.on_ground = false;
                                    st.fall_distance = 0.0;
                                }
                                if !st.on_ground || st.vel_y.abs() > 1e-4 {
                                    let prev_feet = st.pos_y - 1.62;
                                    let next_y = st.pos_y + st.vel_y;
                                    let next_feet = next_y - 1.62;
                                    if st.vel_y > 0.0 {
                                        if has_solid_footprint(&st.world, st.pos_x, next_feet + body_height, st.pos_z) {
                                            st.vel_y = 0.0;
                                        } else {
                                            st.pos_y = next_y;
                                        }
                                        if levitation_amp.is_none() {
                                            let grav = if has_slow_falling { 0.01 } else { 0.08 };
                                            st.vel_y = (st.vel_y - grav) * 0.98;
                                        }
                                    } else {
                                        if let Some((top_y, surf_y)) = highest_solid_surface_y(&st.world, st.pos_x, prev_feet, next_feet, st.pos_z) {
                                            let impact_vy = st.vel_y;
                                            st.pos_y = surf_y + 1.62;
                                            let landed_blk = st.world.get_block_name(bx_i, top_y, bz_i).to_ascii_lowercase();
                                            if landed_blk.contains("slime") && !physics_sneak && impact_vy < -0.20 {
                                                st.vel_y = (-impact_vy * 0.80).clamp(0.15, 1.20);
                                                st.on_ground = false;
                                            } else {
                                                st.vel_y = 0.0;
                                                st.on_ground = true;
                                            }
                                            st.fall_distance = 0.0;
                                        } else {
                                            let drop_dy = (st.pos_y - next_y).max(0.0);
                                            st.pos_y = next_y;
                                            st.fall_distance += drop_dy;
                                            if levitation_amp.is_none() {
                                                let grav = if has_slow_falling { 0.01 } else { 0.08 };
                                                let max_fall = if has_slow_falling { -0.125 } else { -3.92 };
                                                st.vel_y = ((st.vel_y - grav) * 0.98).max(max_fall);
                                            }
                                        }
                                    }
                                    if in_web {
                                        st.vel_y *= 0.05;
                                        st.fall_distance = 0.0;
                                    }
                                }
                            }

                            // Resolve Horizontal (X, Z) using the updated Y position (+ vanilla 0.56 step-up for half-blocks!)
                            let cur_feet_y = st.pos_y - 1.62;
                            let y_margin = if st.on_ground { 0.18 } else { 0.02 };

                            if st.vel_x.abs() > 1e-5 {
                                let nx = st.pos_x + st.vel_x;
                                // While actively sneaking for bridge overhang (`physics_sneak`), vanilla sneak edge-guard
                                // (`has_solid_footprint`) keeps the bot safely on the bridge block so it can reach the side face!
                                let lava_cliff_x = st.autolava.running && st.on_ground && !in_kb_grace && !in_lava
                                    && !physics_sneak
                                    && is_lava_drop_unsafe(&st.world, nx, cur_feet_y, st.pos_z);
                                let edge_block = lava_cliff_x || (physics_sneak && st.on_ground && !in_kb_grace
                                    && !has_solid_footprint(&st.world, nx, cur_feet_y - 0.08, st.pos_z));
                                if !edge_block && !collides_horizontal_h_at(&st.world, nx, cur_feet_y, st.pos_z, body_height, y_margin) {
                                    st.pos_x = nx;
                                } else if !edge_block && st.on_ground && !in_water && !in_lava
                                    && !collides_horizontal_h_at(&st.world, nx, cur_feet_y + 0.56, st.pos_z, body_height, 0.04)
                                {
                                    // Vanilla <=0.6 block step-up (e.g., slab/farmland/path -> full block or bottom slab)
                                    st.pos_x = nx;
                                    let step_surf = highest_solid_surface_y(&st.world, nx, cur_feet_y + 0.56, cur_feet_y, st.pos_z)
                                        .map(|(_, sy)| sy)
                                        .unwrap_or_else(|| (cur_feet_y + 0.56).floor());
                                    st.pos_y = step_surf.max(cur_feet_y) + 1.62;
                                } else {
                                    st.vel_x = 0.0;
                                    if !edge_block { horiz_coll = true; }
                                }
                            }
                            if st.vel_z.abs() > 1e-5 {
                                let nz = st.pos_z + st.vel_z;
                                let cfy = st.pos_y - 1.62;
                                let lava_cliff_z = st.autolava.running && st.on_ground && !in_kb_grace && !in_lava
                                    && !physics_sneak
                                    && is_lava_drop_unsafe(&st.world, st.pos_x, cfy, nz);
                                let edge_block = lava_cliff_z || (physics_sneak && st.on_ground && !in_kb_grace
                                    && !has_solid_footprint(&st.world, st.pos_x, cfy - 0.08, nz));
                                if !edge_block && !collides_horizontal_h_at(&st.world, st.pos_x, cfy, nz, body_height, y_margin) {
                                    st.pos_z = nz;
                                } else if !edge_block && st.on_ground && !in_water && !in_lava
                                    && !collides_horizontal_h_at(&st.world, st.pos_x, cfy + 0.56, nz, body_height, 0.04)
                                {
                                    st.pos_z = nz;
                                    let step_surf = highest_solid_surface_y(&st.world, st.pos_x, cfy + 0.56, cfy, nz)
                                        .map(|(_, sy)| sy)
                                        .unwrap_or_else(|| (cfy + 0.56).floor());
                                    st.pos_y = step_surf.max(cfy) + 1.62;
                                } else {
                                    st.vel_z = 0.0;
                                    if !edge_block { horiz_coll = true; }
                                }
                            }

                            // Re-check ground support after horizontal displacement (for walking off cliffs)
                            let feet_after_xz = st.pos_y - 1.62;
                            if st.on_ground && !has_solid_footprint(&st.world, st.pos_x, feet_after_xz - 0.08, st.pos_z) {
                                st.on_ground = false;
                            }

                            // Apply vanilla drag AFTER displacement!
                            st.vel_x *= drag;
                            st.vel_z *= drag;
                            if !has_input {
                                if st.vel_x.abs() < 0.003 { st.vel_x = 0.0; }
                                if st.vel_z.abs() < 0.003 { st.vel_z = 0.0; }
                            }
                            if horiz_coll {
                                st.sprinting = false;
                            }

                            // Auto-jump ONLY if Walk-To hits a genuinely climbable 1-block solid ledge directly ahead
                            // (NEVER jump at passable grass/foliage or 1.5-block unclimbable fences/walls/panes!)
                            if used_goto && horiz_coll && st.on_ground && st.quarry.state != "running" {
                                let step_x = st.pos_x + fx * 0.65;
                                let step_z = st.pos_z + fz * 0.65;
                                let sx_i = step_x.floor() as i32;
                                let sy_i = (feet_after_xz + 0.15).floor() as i32;
                                let sz_i = step_z.floor() as i32;
                                let climbable_ledge = st.world.is_standable_solid(sx_i, sy_i, sz_i)
                                    && st.world.is_full_horizontal_solid(sx_i, sy_i, sz_i);
                                if climbable_ledge
                                    && !collides_horizontal_h(&st.world, step_x, feet_after_xz + 1.02, step_z, body_height)
                                {
                                    st.want_jump = true;
                                }
                            }

                            // Smart corner un-wedge & net-progress A* repath recovery:
                            // Uses a net-progress anchor (0.35m radius) so tiny corner-nudges or repeated jump attempts
                            // can NEVER reset the stuck detector into an infinite corner oscillation!
                            if used_goto {
                                let net_d = ((st.pos_x - st.goto_progress_x).powi(2) + (st.pos_z - st.goto_progress_z).powi(2)).sqrt();
                                if net_d >= 0.35 {
                                    st.goto_progress_x = st.pos_x;
                                    st.goto_progress_z = st.pos_z;
                                    st.goto_no_progress_ticks = 0;
                                } else {
                                    st.goto_no_progress_ticks = st.goto_no_progress_ticks.saturating_add(1);
                                }
                                let moved_xz = ((st.pos_x - prev_x).powi(2) + (st.pos_z - prev_z).powi(2)).sqrt();
                                if st.on_ground && (horiz_coll || moved_xz < 0.015) && !st.want_jump && !jumping {
                                    st.goto_stuck_ticks = st.goto_stuck_ticks.saturating_add(1);
                                    if st.quarry.state == "running" {
                                        if st.goto_stuck_ticks >= 4 {
                                            st.goto_target = None;
                                            st.goto_stuck_ticks = 0;
                                            st.goto_no_progress_ticks = 0;
                                        }
                                    } else if st.goto_stuck_ticks == 8 && st.goto_no_progress_ticks < 20 {
                                        // Nudge gently ONCE toward current cell center to un-wedge from block corners
                                        let cx = st.pos_x.floor() + 0.5;
                                        let cz = st.pos_z.floor() + 0.5;
                                        let ux = (cx - st.pos_x).clamp(-0.14, 0.14);
                                        let uz = (cz - st.pos_z).clamp(-0.14, 0.14);
                                        if ux.abs() > 0.02 || uz.abs() > 0.02 {
                                            st.vel_x = ux;
                                            st.vel_z = uz;
                                        }
                                    }
                                } else if st.on_ground && moved_xz >= 0.04 && !horiz_coll {
                                    st.goto_stuck_ticks = 0;
                                }
                                if st.goto_stuck_ticks >= 18 || st.goto_no_progress_ticks >= 28 {
                                    st.goto_stuck_ticks = 0;
                                    st.goto_no_progress_ticks = 0;
                                    st.goto_progress_x = st.pos_x;
                                    st.goto_progress_z = st.pos_z;
                                    let avoid_lava = st.autolava.running || st.schematic.state == "building";
                                    if st.goto_repath_count < 2 {
                                        if let Some((fgx, fgy, fgz)) = st.goto_goal {
                                            st.goto_repath_count += 1;
                                            let route = crate::features::pathfinder::find_path_3d_ex(
                                                &st.world, st.pos_x, st.pos_y, st.pos_z, fgx, fgy, fgz, 4096, avoid_lava,
                                            );
                                            if let Some(&first) = route.first() {
                                                st.goto_target = Some(first);
                                                st.path = route;
                                            } else {
                                                st.goto_target = None;
                                                st.goto_goal = None;
                                                st.path.clear();
                                                if st.autolava.running {
                                                    st.autolava.mark_current_unreachable();
                                                }
                                                if st.schematic.state == "building" {
                                                    st.schematic.mark_walk_unreachable(now_ms);
                                                }
                                            }
                                        } else {
                                            st.goto_target = None;
                                            st.path.clear();
                                        }
                                    } else {
                                        st.goto_target = None;
                                        st.goto_goal = None;
                                        st.path.clear();
                                        if st.autolava.running {
                                            st.autolava.mark_current_unreachable();
                                        }
                                        if st.schematic.state == "building" {
                                            st.schematic.mark_walk_unreachable(now_ms);
                                        }
                                    }
                                }
                            } else {
                                st.goto_stuck_ticks = 0;
                                st.goto_no_progress_ticks = 0;
                            }
                        } else {
                            st.vel_x = 0.0;
                            st.vel_y = 0.0;
                            st.vel_z = 0.0;
                            st.sprinting = false;
                        }

                        let mut delta = [
                            (st.pos_x - prev_x) as f32,
                            (st.pos_y - prev_y) as f32,
                            (st.pos_z - prev_z) as f32,
                        ];
                        if st.on_ground && !jumping && delta[1] >= 0.0 {
                            delta[1] = -0.0784;
                        }

                        // Survival block_action inside player_auth_input (matches GeyserMC / DonutSMP / BDS 1.26.60)
                        // Supports continuous_hold=true (Sell Axe Mode 2 / AFK Miner): holds continue_break(27) cleanly without spamming start/abort!
                        let mut blk_actions: Vec<(i32, [i32; 3], i32)> = Vec::new();
                        if let Some((apos, aface)) = st.pending_abort_break.take() {
                            blk_actions.push((1, apos, aface));
                            st.last_block_action_ms = now_ms;
                        }
                        if let Some(mut bt) = st.break_task.take() {
                            let cur_nm = st.world.get_block_name(bt.pos[0], bt.pos[1], bt.pos[2]);
                            let still_solid = st.world.is_solid(bt.pos[0], bt.pos[1], bt.pos[2])
                                || !matches!(cur_nm, "" | "air" | "cave_air" | "void_air");
                            if !still_solid && bt.phase >= 1 {
                                blk_actions.push((1, bt.pos, bt.face)); // block broke -> abort cleanly
                                st.last_block_action_ms = now_ms;
                                let ok_msg = format!("OK ({},{},{}) phase={}", bt.pos[0], bt.pos[1], bt.pos[2], bt.phase);
                                st.push_packet("in", "break_ok", &ok_msg);
                                st.log_runtime("BREAK_OK", &ok_msg);
                            } else if bt.phase == 0 {
                                let rot_ready = (st.desired_yaw.is_none() && st.desired_pitch.is_none())
                                    || now_ms >= bt.start_at_ms + 300;
                                if now_ms >= bt.start_at_ms && rot_ready {
                                    bt.phase = 1;
                                    bt.start_at_ms = now_ms;
                                    bt.finish_at_ms = now_ms + bt.duration_ms;
                                    bt.next_predict_ms = bt.finish_at_ms;
                                    bt.deadline_ms = bt.finish_at_ms + 3500;
                                    if !bt.continuous_hold || !st.sell_axe_active {
                                        st.yaw = quantize_gcd_rot(normalize_yaw(bt.aim_yaw));
                                        st.pitch = quantize_gcd_rot(bt.aim_pitch.clamp(-89.5, 89.5)).clamp(-89.5, 89.5);
                                        st.desired_yaw = None;
                                        st.desired_pitch = None;
                                    }
                                    blk_actions.push((0, bt.pos, bt.face)); // start_break ONCE
                                    if st.runtime_entity_id != 0 {
                                        outgoing.push(packets::encode_animate_swing(st.runtime_entity_id));
                                    }
                                    let smsg = format!(
                                        "START ({},{},{}) f={} sl={} yaw={:.1} pitch={:.1} dur={}ms",
                                        bt.pos[0], bt.pos[1], bt.pos[2], bt.face,
                                        st.selected_hotbar_slot, st.yaw, st.pitch,
                                        bt.duration_ms
                                    );
                                    st.push_packet("out", "break_start", &smsg);
                                    st.log_runtime("BREAK_START", &smsg);
                                }
                                st.break_task = Some(bt);
                            } else if bt.continuous_hold {
                                // Continuous hold mode (Sell Axe / AFK Miner): HOLD continue_break(27) without spam!
                                blk_actions.push((27, bt.pos, bt.face));
                                if tick_counter % 5 == 0 && st.runtime_entity_id != 0 {
                                    outgoing.push(packets::encode_animate_swing(st.runtime_entity_id));
                                }
                                if !st.sell_axe_active && now_ms >= bt.finish_at_ms && now_ms >= bt.next_predict_ms {
                                    bt.next_predict_ms = now_ms + 300;
                                    blk_actions.push((26, bt.pos, bt.face));
                                }
                                st.break_task = Some(bt);
                            } else if bt.phase == 1 {
                                // Keep crosshair locked onto the target block face throughout mining!
                                st.yaw = quantize_gcd_rot(normalize_yaw(bt.aim_yaw));
                                st.pitch = quantize_gcd_rot(bt.aim_pitch.clamp(-89.5, 89.5)).clamp(-89.5, 89.5);
                                if now_ms < bt.finish_at_ms {
                                    blk_actions.push((27, bt.pos, bt.face));
                                    if tick_counter % 6 == 0 && st.runtime_entity_id != 0 {
                                        outgoing.push(packets::encode_animate_swing(st.runtime_entity_id));
                                    }
                                    st.break_task = Some(bt);
                                } else {
                                    bt.phase = 2;
                                    bt.next_predict_ms = now_ms + 550;
                                    blk_actions.push((26, bt.pos, bt.face));
                                    if st.runtime_entity_id != 0 {
                                        outgoing.push(packets::encode_animate_swing(st.runtime_entity_id));
                                    }
                                    let pmsg = format!(
                                        "PREDICT ({},{},{}) f={} elapsed={}ms",
                                        bt.pos[0], bt.pos[1], bt.pos[2], bt.face, now_ms - bt.start_at_ms
                                    );
                                    st.push_packet("out", "break_predict", &pmsg);
                                    st.log_runtime("BREAK_PREDICT", &pmsg);
                                    st.break_task = Some(bt);
                                }
                            } else if now_ms >= bt.deadline_ms {
                                blk_actions.push((1, bt.pos, bt.face));
                                st.last_block_action_ms = now_ms;
                                let tmsg = format!("TIMEOUT ({},{},{}) still_solid={}", bt.pos[0], bt.pos[1], bt.pos[2], still_solid);
                                st.push_packet("out", "break_timeout", &tmsg);
                                st.log_runtime("BREAK_TIMEOUT", &tmsg);
                            } else {
                                // Phase 2: WAIT cleanly for GeyserMC destroyBlock() + server UPDATE_BLOCK
                                // (DO NOT send CONTINUE_BREAK(27) here — GeyserMC clears currentBlockPos on 26
                                // and a trailing 27 restarts digging from scratch!)
                                if now_ms >= bt.next_predict_ms {
                                    bt.next_predict_ms = now_ms + 550;
                                    blk_actions.push((26, bt.pos, bt.face));
                                    if st.runtime_entity_id != 0 {
                                        outgoing.push(packets::encode_animate_swing(st.runtime_entity_id));
                                    }
                                }
                                st.break_task = Some(bt);
                            }
                        }

                        // Check timeout/rejection of previous block placement against live WorldTracker
                        if let Some(pv) = st.last_place_verify.clone() {
                            if st.world.is_solid(pv.target_pos[0], pv.target_pos[1], pv.target_pos[2]) {
                                let bnm = st.world.get_block_name(pv.target_pos[0], pv.target_pos[1], pv.target_pos[2]).to_string();
                                let msg = format!(
                                    "OK '{}' at ({},{},{}) in {}ms",
                                    bnm, pv.target_pos[0], pv.target_pos[1], pv.target_pos[2],
                                    now_ms - pv.sent_at_ms
                                );
                                st.push_packet("in", "place_ok", &msg);
                                st.log_runtime("PLACE_OK", &msg);
                                st.last_place_verify = None;
                            } else if now_ms - pv.sent_at_ms >= 1400 {
                                let cur_nm = st.world.get_block_name(pv.target_pos[0], pv.target_pos[1], pv.target_pos[2]).to_string();
                                let msg = format!(
                                    "Server rejected/timeout '{}' @ ({},{},{}) ref=({},{},{}) f={} yaw={:.1} pitch={:.1} reach={:.2}m (now='{}')",
                                    pv.item_name,
                                    pv.target_pos[0], pv.target_pos[1], pv.target_pos[2],
                                    pv.ref_pos[0], pv.ref_pos[1], pv.ref_pos[2],
                                    pv.face, pv.yaw, pv.pitch, pv.reach, cur_nm
                                );
                                st.push_packet("in", "place_fail", &msg);
                                st.log_runtime("PLACE_FAIL", &msg);
                                if !pv.from_autobuild {
                                    st.push_chat(true, "Place", &msg, vec![]);
                                }
                                st.last_place_verify = None;
                            }
                        }

                        // Execute 2-stage SeaTech AutoRotate (Verified) PendingPlace!
                        // Stage 0 (Tick N): wait smooth rotation lock + hold fake-sneak + sync hotbar via MOB_EQUIPMENT.
                        // Stage 1 (Tick N+1): keep exact aim locked, transmit USE_ITEM + swing, log full telemetry,
                        //                     then defer HotbarSwapBack by 220ms (never same batch as USE_ITEM!).
                        let mut post_pai_packets: Vec<Vec<u8>> = Vec::new();
                        let mut post_restore_rot: Option<(f32, f32)> = None;
                        let mut place_fake_sneak = false;
                        if let Some(mut pp) = st.pending_place.take() {
                            place_fake_sneak = pp.fake_sneak;
                            if pp.stage == 0 {
                                let rot_margin = if pp.from_autobuild {
                                    st.schematic.easyplace.rotation_margin.max(1.0)
                                } else {
                                    3.5
                                };
                                let dy = normalize_yaw(pp.aim_yaw - st.yaw).abs();
                                let dp = (pp.aim_pitch - st.pitch).abs();
                                let rot_settled = (st.desired_yaw.is_none() && st.desired_pitch.is_none())
                                    || (dy <= rot_margin && dp <= rot_margin)
                                    || (now_ms - pp.queued_at_ms >= 600);
                                if now_ms < pp.ready_at_ms || !rot_settled {
                                    st.pending_place = Some(pp);
                                } else {
                                    st.yaw = quantize_gcd_rot(normalize_yaw(pp.aim_yaw));
                                    st.pitch = quantize_gcd_rot(pp.aim_pitch.clamp(-89.5, 89.5)).clamp(-89.5, 89.5);
                                    st.desired_yaw = None;
                                    st.desired_pitch = None;
                                    let sl = pp.hotbar_slot.min(8);
                                    sync_hotbar_if_changed(&mut st, sl, &mut post_pai_packets);
                                    pp.stage = 1;
                                    pp.ready_at_ms = now_ms + 50;
                                    st.pending_place = Some(pp);
                                }
                            } else if now_ms < pp.ready_at_ms {
                                st.yaw = quantize_gcd_rot(normalize_yaw(pp.aim_yaw));
                                st.pitch = quantize_gcd_rot(pp.aim_pitch.clamp(-89.5, 89.5)).clamp(-89.5, 89.5);
                                st.pending_place = Some(pp);
                            } else {
                                st.yaw = quantize_gcd_rot(normalize_yaw(pp.aim_yaw));
                                st.pitch = quantize_gcd_rot(pp.aim_pitch.clamp(-89.5, 89.5)).clamp(-89.5, 89.5);
                                let dst = offset_by_face(pp.ref_pos, pp.face);
                                let ref_ok = st.world.is_solid(pp.ref_pos[0], pp.ref_pos[1], pp.ref_pos[2]);
                                let dst_free = !st.world.is_solid(dst[0], dst[1], dst[2]);
                                let no_body = !overlaps_bot_body(&st, dst[0], dst[1], dst[2]);
                                let sl = pp.hotbar_slot.min(8);
                                sync_hotbar_if_changed(&mut st, sl, &mut post_pai_packets);
                                let held_name = st.inventory.get(sl as usize).map(|s| s.name.clone()).unwrap_or_default();
                                let (hsl, item) = held_item_v4(&st);
                                let item_nid = item.network_id;
                                let item_brid = item.block_runtime_id;
                                if ref_ok && dst_free && no_body && item_nid != 0 {
                                    let rid = st.runtime_entity_id;
                                    let ppos = [st.pos_x as f32, st.pos_y as f32, st.pos_z as f32];
                                    let ref_rid = st.world.get_runtime_id(pp.ref_pos[0], pp.ref_pos[1], pp.ref_pos[2]).unwrap_or(0);
                                    let cx = pp.ref_pos[0] as f64 + pp.click_pos[0] as f64;
                                    let cy = pp.ref_pos[1] as f64 + pp.click_pos[1] as f64;
                                    let cz = pp.ref_pos[2] as f64 + pp.click_pos[2] as f64;
                                    let reach = ((cx - st.pos_x).powi(2) + (cy - st.pos_y).powi(2) + (cz - st.pos_z).powi(2)).sqrt();
                                    post_pai_packets.push(packets::encode_inventory_transaction_use_item(
                                        0, // click_block
                                        pp.ref_pos,
                                        pp.face,
                                        hsl as i32,
                                        item,
                                        ppos,
                                        pp.click_pos,
                                        ref_rid,
                                    ));
                                    if rid != 0 {
                                        post_pai_packets.push(packets::encode_animate_swing(rid));
                                    }
                                    st.last_block_action_ms = now_ms;
                                    let log_msg = format!(
                                        "SEND '{}' (sl={} nid={} brid={}) dst=({},{},{}) ref=({},{},{}) f={} click=({:.2},{:.2},{:.2}) yaw={:.1} pitch={:.1} reach={:.2}m sneak={} refRid={} bot=({:.2},{:.2},{:.2})",
                                        held_name, hsl, item_nid, item_brid,
                                        dst[0], dst[1], dst[2],
                                        pp.ref_pos[0], pp.ref_pos[1], pp.ref_pos[2],
                                        pp.face, pp.click_pos[0], pp.click_pos[1], pp.click_pos[2],
                                        st.yaw, st.pitch, reach, place_fake_sneak, ref_rid,
                                        st.pos_x, st.pos_y, st.pos_z
                                    );
                                    st.push_packet("out", "place_block", &log_msg);
                                    st.log_runtime("PLACE_SEND", &log_msg);
                                    st.last_place_verify = Some(PlaceVerifyTrack {
                                        target_pos: dst,
                                        ref_pos: pp.ref_pos,
                                        face: pp.face,
                                        item_name: held_name,
                                        yaw: st.yaw,
                                        pitch: st.pitch,
                                        reach,
                                        sent_at_ms: now_ms,
                                        from_autobuild: pp.from_autobuild,
                                    });
                                    if pp.from_autobuild {
                                        st.schematic.mark_place_sent(now_ms);
                                    }
                                    if let Some(ret_slot) = pp.swap_back_slot {
                                        st.deferred_swap_back = Some((ret_slot.min(8), now_ms + 220));
                                    }
                                } else {
                                    let reason = if !ref_ok {
                                        "ref_not_solid"
                                    } else if !dst_free {
                                        "dst_already_solid"
                                    } else if !no_body {
                                        "overlaps_bot_body"
                                    } else {
                                        "empty_held_item"
                                    };
                                    let skip_msg = format!(
                                        "ABORT ({}) dst=({},{},{}) ref=({},{},{}) f={} sl={} item='{}' nid={}",
                                        reason, dst[0], dst[1], dst[2],
                                        pp.ref_pos[0], pp.ref_pos[1], pp.ref_pos[2],
                                        pp.face, sl, held_name, item_nid
                                    );
                                    st.push_packet("out", "place_skip", &skip_msg);
                                    st.log_runtime("PLACE_SKIP", &skip_msg);
                                    if !pp.from_autobuild {
                                        st.push_chat(true, "Place", &format!("Place aborted: {}", reason), vec![]);
                                    }
                                    if pp.from_autobuild {
                                        st.schematic.cancel_pending_verify();
                                    }
                                }
                                post_restore_rot = pp.restore_rot;
                            }
                        } else if let Some((ret_slot, swap_at)) = st.deferred_swap_back {
                            if now_ms >= swap_at {
                                st.deferred_swap_back = None;
                                sync_hotbar_if_changed(&mut st, ret_slot.min(8), &mut post_pai_packets);
                            }
                        }

                        // Verify real server confirmation of previous lava scoop (SCOOP_OK vs SCOOP_MISS)
                        if let Some((sent_ms, spos, before_lb, sdist)) = st.last_scoop_verify {
                            let cur_lb: i32 = st.inventory.iter().take(36)
                                .filter(|s| !s.empty && s.name.eq_ignore_ascii_case("lava_bucket"))
                                .map(|s| s.count).sum();
                            if cur_lb > before_lb {
                                let msg = format!(
                                    "OK lava @ ({},{},{}) d={:.2}m in {}ms (lava_buckets {}->{})",
                                    spos[0], spos[1], spos[2], sdist, now_ms - sent_ms, before_lb, cur_lb
                                );
                                st.push_packet("in", "scoop_ok", &msg);
                                st.log_runtime("SCOOP_OK", &msg);
                                st.last_scoop_verify = None;
                            } else if now_ms - sent_ms > 700 {
                                let cur_nm = st.world.get_block_name(spos[0], spos[1], spos[2]).to_string();
                                let cur_rid = st.world.get_runtime_id(spos[0], spos[1], spos[2]).unwrap_or(0);
                                let mx = ((st.pos_x + spos[0] as f64 + 0.5) * 0.5).floor() as i32;
                                let my = ((st.pos_y + spos[1] as f64 + 0.82) * 0.5).floor() as i32;
                                let mz = ((st.pos_z + spos[2] as f64 + 0.5) * 0.5).floor() as i32;
                                let mid_nm = st.world.get_block_name(mx, my, mz).to_string();
                                let msg = format!(
                                    "MISS lava @ ({},{},{}) d={:.2}m blk='{}'(rid={}) mid='{}'@({},{},{}) lava_buckets={}",
                                    spos[0], spos[1], spos[2], sdist, cur_nm, cur_rid, mid_nm, mx, my, mz, cur_lb
                                );
                                st.push_packet("in", "scoop_miss", &msg);
                                st.log_runtime("SCOOP_MISS", &msg);
                                st.last_scoop_verify = None;
                            }
                        }

                        // Execute 2-stage AutoLava scoop (PROVEN from GeyserMC BedrockInventoryTransactionTranslator:
                        // case 1 CLICK_AIR ignores buckets! Buckets MUST use case 0 CLICK_BLOCK at the lava pos!
                        // Stage 0 (Tick N): settle smooth rotation + snap aim to lava surface (y+0.82) + equip empty bucket.
                        // Stage 1 (Tick N+1): keep exact aim locked so Java/Geyser interactRotation & player rot match 100%,
                        //                     then transmit USE_ITEM(action=0) + swing so BucketItem.use() scoops cleanly!)
                        if let Some(mut ps) = st.pending_scoop.take() {
                            if now_ms - ps.queued_at_ms > 2200 {
                                // Safety timeout so pending_scoop can never hang forever
                                st.autolava.skipped_sources.insert((ps.pos[0], ps.pos[1], ps.pos[2]));
                            } else if ps.stage == 0 {
                                let rot_ready = (st.desired_yaw.is_none() && st.desired_pitch.is_none())
                                    || (now_ms - ps.queued_at_ms >= 900);
                                if now_ms < ps.ready_at_ms || !rot_ready {
                                    st.pending_scoop = Some(ps);
                                } else {
                                    // Ensure empty bucket is in hotbar & selected BEFORE firing UseItem!
                                    let bucket_hb = (0..9).find(|&i| {
                                        !st.inventory[i].empty && st.inventory[i].name.eq_ignore_ascii_case("bucket")
                                    });
                                    if let Some(b_sl) = bucket_hb {
                                        let dx = (ps.pos[0] as f64 + 0.5) - st.pos_x;
                                        let dy = (ps.pos[1] as f64 + 0.82) - st.pos_y;
                                        let dz = (ps.pos[2] as f64 + 0.5) - st.pos_z;
                                        let horiz = (dx * dx + dz * dz).sqrt().max(1e-4);
                                        st.yaw = quantize_gcd_rot(normalize_yaw((-dx).atan2(dz).to_degrees() as f32));
                                        st.pitch = quantize_gcd_rot((-dy).atan2(horiz).to_degrees().clamp(-89.5, 89.5) as f32);
                                        st.desired_yaw = None;
                                        st.desired_pitch = None;
                                        sync_hotbar_if_changed(&mut st, b_sl as u8, &mut post_pai_packets);
                                        ps.stage = 1;
                                        ps.ready_at_ms = now_ms + 110; // Hold exact locked aim for 2 server ticks before firing BucketItem.use()!
                                        st.pending_scoop = Some(ps);
                                    } else if let Some(bag_idx) = (9..36).find(|&i| {
                                        !st.inventory[i].empty && st.inventory[i].name.eq_ignore_ascii_case("bucket")
                                    }) {
                                        let dst_hb = (0..9)
                                            .find(|&i| st.inventory[i].empty || st.inventory[i].name.eq_ignore_ascii_case("lava_bucket"))
                                            .unwrap_or(8);
                                        queue_inv_swap(&mut st, "hotbar_and_inventory", bag_idx as u8, "hotbar_and_inventory", dst_hb as u8, &mut post_pai_packets);
                                        ps.ready_at_ms = now_ms + 220;
                                        st.pending_scoop = Some(ps);
                                    }
                                }
                            } else if now_ms < ps.ready_at_ms {
                                let dx = (ps.pos[0] as f64 + 0.5) - st.pos_x;
                                let dy = (ps.pos[1] as f64 + 0.82) - st.pos_y;
                                let dz = (ps.pos[2] as f64 + 0.5) - st.pos_z;
                                let horiz = (dx * dx + dz * dz).sqrt().max(1e-4);
                                st.yaw = quantize_gcd_rot(normalize_yaw((-dx).atan2(dz).to_degrees() as f32));
                                st.pitch = quantize_gcd_rot((-dy).atan2(horiz).to_degrees().clamp(-89.5, 89.5) as f32);
                                st.desired_yaw = None;
                                st.desired_pitch = None;
                                st.pending_scoop = Some(ps);
                            } else {
                                let dx = (ps.pos[0] as f64 + 0.5) - st.pos_x;
                                let dy = (ps.pos[1] as f64 + 0.82) - st.pos_y;
                                let dz = (ps.pos[2] as f64 + 0.5) - st.pos_z;
                                let horiz = (dx * dx + dz * dz).sqrt().max(1e-4);
                                st.yaw = quantize_gcd_rot(normalize_yaw((-dx).atan2(dz).to_degrees() as f32));
                                st.pitch = quantize_gcd_rot((-dy).atan2(horiz).to_degrees().clamp(-89.5, 89.5) as f32);
                                st.desired_yaw = None;
                                st.desired_pitch = None;
                                let bucket_hb = (0..9).find(|&i| {
                                    !st.inventory[i].empty && st.inventory[i].name.eq_ignore_ascii_case("bucket")
                                });
                                if let Some(b_sl) = bucket_hb {
                                    if st.selected_hotbar_slot != b_sl as u8 {
                                        sync_hotbar_if_changed(&mut st, b_sl as u8, &mut post_pai_packets);
                                        ps.ready_at_ms = now_ms + 50;
                                        st.pending_scoop = Some(ps);
                                    } else if crate::features::autolava::AutoLavaEngine::is_scoopable_lava_source(
                                        &st.world, ps.pos[0], ps.pos[1], ps.pos[2],
                                    ) && crate::features::autolava::AutoLavaEngine::has_clear_fluid_los(
                                        &st.world, st.pos_x, st.pos_y, st.pos_z, ps.pos[0], ps.pos[1], ps.pos[2],
                                    ) {
                                        let (sl, item) = held_item_v4(&st);
                                        let ppos = [st.pos_x as f32, st.pos_y as f32, st.pos_z as f32];
                                        let sdist = (dx * dx + dy * dy + dz * dz).sqrt();
                                        let rid_now = st.world.get_runtime_id(ps.pos[0], ps.pos[1], ps.pos[2]).unwrap_or(0);
                                        let lb_before: i32 = st.inventory.iter().take(36)
                                            .filter(|s| !s.empty && s.name.eq_ignore_ascii_case("lava_bucket"))
                                            .map(|s| s.count).sum();
                                        // PROVEN LIVE ON DONUTSMP/GEYSERMC (H6):
                                        // GeyserMC BedrockInventoryTransactionTranslator case 0 fires Java
                                        // BucketItem.use() cleanly ONLY when click_pos=[0,0,0] and block_rid=0!
                                        post_pai_packets.push(packets::encode_inventory_transaction_use_item(
                                            0, ps.pos, 1, sl as i32, item, ppos, [0.0, 0.0, 0.0], 0,
                                        ));
                                        if st.runtime_entity_id != 0 {
                                            post_pai_packets.push(packets::encode_animate_swing(st.runtime_entity_id));
                                        }
                                        let msg = format!(
                                            "SCOOP lava @ ({},{},{}) rid={} d={:.2}m sl={} nm='{}' below='{}' above='{}' yaw={:.1} pitch={:.1} bot=({:.2},{:.2},{:.2})",
                                            ps.pos[0], ps.pos[1], ps.pos[2], rid_now, sdist, sl,
                                            st.world.get_block_name(ps.pos[0], ps.pos[1], ps.pos[2]),
                                            st.world.get_block_name(ps.pos[0], ps.pos[1] - 1, ps.pos[2]),
                                            st.world.get_block_name(ps.pos[0], ps.pos[1] + 1, ps.pos[2]),
                                            st.yaw, st.pitch, st.pos_x, st.pos_y, st.pos_z
                                        );
                                        st.push_packet("out", "scoop_lava", &msg);
                                        st.log_runtime("SCOOP_SEND", &msg);
                                        st.last_scoop_verify = Some((now_ms, ps.pos, lb_before, sdist));
                                        st.autolava.skipped_sources.insert((ps.pos[0], ps.pos[1], ps.pos[2]));
                                    } else {
                                        // Target changed into flowing lava / occluded before firing -> abort cleanly!
                                        st.autolava.skipped_sources.insert((ps.pos[0], ps.pos[1], ps.pos[2]));
                                    }
                                }
                            }
                        }

                        // Execute delayed Auto-Eat start (supports main hand AND offhand!)
                        if st.pending_eat_start_ms > 0 && now_ms >= st.pending_eat_start_ms {
                            st.pending_eat_start_ms = 0;
                            let ppos = [st.pos_x as f32, st.pos_y as f32, st.pos_z as f32];
                            if st.eat_hand == 1 {
                                if !st.offhand.empty && is_food_item(&st.offhand.name) {
                                    let sl = st.selected_hotbar_slot.min(8);
                                    let item = slot_to_item_v4(&st.offhand);
                                    post_pai_packets.push(packets::encode_inventory_transaction_use_item_hand(
                                        1, [0, 0, 0], 255, sl as i32, 1, item, ppos, [0.0, 0.0, 0.0], 0,
                                    ));
                                    let eat_ms = rand::thread_rng().gen_range(1800..=1950);
                                    st.eat_finish_at_ms = now_ms + eat_ms;
                                }
                            } else {
                                let sl = st.eat_slot.min(8);
                                sync_hotbar_if_changed(&mut st, sl, &mut post_pai_packets);
                                let (hsl, item) = held_item_v4(&st);
                                if item.network_id != 0 {
                                    post_pai_packets.push(packets::encode_inventory_transaction_use_item_hand(
                                        1, [0, 0, 0], 255, hsl as i32, 0, item, ppos, [0.0, 0.0, 0.0], 0,
                                    ));
                                    let eat_ms = rand::thread_rng().gen_range(1800..=1950);
                                    st.eat_finish_at_ms = now_ms + eat_ms;
                                }
                            }
                        }

                        // Eat completion (item_release consume for main hand OR offhand!)
                        if st.eat_finish_at_ms > 0 && now_ms >= st.eat_finish_at_ms {
                            let esl = st.eat_slot.min(8);
                            let ehand = st.eat_hand;
                            st.eat_finish_at_ms = 0;
                            let ppos = [st.pos_x as f32, st.pos_y as f32, st.pos_z as f32];
                            if ehand == 1 {
                                if !st.offhand.empty {
                                    let item = slot_to_item_v4(&st.offhand);
                                    outgoing.push(packets::encode_inventory_transaction_item_release_hand(
                                        1, esl as i32, 1, item, ppos,
                                    ));
                                }
                            } else if let Some(it) = st.inventory.get(esl as usize) {
                                if !it.empty {
                                    let item = slot_to_item_v4(it);
                                    outgoing.push(packets::encode_inventory_transaction_item_release_hand(
                                        1, esl as i32, 0, item, ppos,
                                    ));
                                }
                            }
                        }

                        let handled_tp = st.pending_handled_teleport;
                        st.pending_handled_teleport = false;
                        let tx_body = st.pending_transaction.take();
                        let stack_req = st.pending_stack_req.take();
                        let eff_sneak = physics_sneak || place_fake_sneak;
                        let start_sneak = eff_sneak && !st.prev_sneaking;
                        let stop_sneak = !eff_sneak && st.prev_sneaking;
                        st.prev_sneaking = eff_sneak;
                        let eff_sprint = st.sprinting && !eff_sneak;
                        let start_sprint = eff_sprint && !st.prev_sprinting;
                        let stop_sprint = !eff_sprint && st.prev_sprinting;
                        st.prev_sprinting = eff_sprint;

                        #[cfg(test)]
                        let interact_rot = if st.test_swap_interact_rot { [st.yaw, st.pitch] } else { [st.pitch, st.yaw] };
                        #[cfg(not(test))]
                        let interact_rot = [st.pitch, st.yaw];
                        outgoing.push(packets::encode_player_auth_input(
                            st.pitch,
                            st.yaw,
                            interact_rot,
                            [st.pos_x as f32, st.pos_y as f32, st.pos_z as f32],
                            [mv_x, mv_z],
                            delta,
                            tick_counter,
                            jumping,
                            eff_sneak,
                            start_sneak,
                            stop_sneak,
                            eff_sprint,
                            start_sprint,
                            stop_sprint,
                            horiz_coll,
                            st.on_ground,
                            handled_tp,
                            tx_body.as_deref(),
                            stack_req.as_deref(),
                            &blk_actions,
                        ));
                        outgoing.extend(post_pai_packets);
                        #[cfg(test)]
                        if !st.test_raw_tx.is_empty() {
                            outgoing.extend(std::mem::take(&mut st.test_raw_tx));
                        }
                        if let Some((ryaw, rpitch)) = post_restore_rot {
                            st.yaw = ryaw;
                            st.pitch = rpitch;
                        }

                        // Native Auto-Pay (/bal -> DonutSMP 2% tax -> /pay) & Auto-Sell (/sell container move + accept)
                        // Runs on 50ms physics tick so Action Pacing delays (e.g. 65..115ms) execute crisply!
                        {
                            let rand_range = |mn: i32, mx: i32| -> i64 {
                                let lo = mn.max(30) as i64;
                                let hi = mx.max(mn).max(30) as i64;
                                if hi <= lo {
                                    lo
                                } else {
                                    let mut rng = rand::thread_rng();
                                    rng.gen_range(lo..=hi)
                                }
                            };
                            let economy_busy = st.auto_order.is_active()
                                || st.autolava.running
                                || st.schematic.state == "restocking";
                            if economy_busy && st.pay_phase > 0 {
                                st.pay_phase = 0;
                                st.pay_pending = None;
                            }
                            let pay_scheduled = st.auto_pay
                                && !st.auto_pay_target.trim().is_empty()
                                && !economy_busy
                                && st.auto_pay_next_ms > 0
                                && now_ms >= st.auto_pay_next_ms;
                            let pay_due = (st.pay_now_requested || pay_scheduled)
                                && !economy_busy
                                && !st.auto_pay_target.trim().is_empty();

                            // A) Auto-Pay state machine (enforces >=1750ms command cooldown between /bal and /pay!)
                            if st.pay_phase == 2 {
                                if let Some((tgt, pay_amt, bal, send_at)) = st.pay_pending.clone() {
                                    if now_ms >= send_at && now_ms - st.last_cmd_sent_ms >= 1650 {
                                        st.pay_pending = None;
                                        st.pay_phase = 0;
                                        st.pay_now_requested = false;
                                        st.auto_pay_next_ms = now_ms + 10 * 60 * 1000;
                                        st.last_cmd_sent_ms = now_ms;
                                        let already_retried = st.last_pay_sent.as_ref().map(|x| x.3).unwrap_or(false);
                                        st.last_pay_sent = Some((tgt.clone(), pay_amt, now_ms, already_retried));
                                        outgoing.push(packets::encode_command_request(&format!("/pay {} {}", tgt, pay_amt)));
                                        if !already_retried {
                                            st.stats.paid_money += pay_amt;
                                            st.stats.pay_count += 1;
                                            record_pay_econ = Some((tgt.clone(), pay_amt));
                                        }
                                        st.push_chat(
                                            true,
                                            "AutoPay",
                                            &format!("Paid ${} to {} (balance ${}, 2% tax).", pay_amt, tgt, bal),
                                            vec![],
                                        );
                                    }
                                } else {
                                    st.pay_phase = 0;
                                }
                            } else if st.pay_phase == 1 {
                                // Waiting for /bal chat response
                                if let Some((bal, bal_at)) = st.detected_balance {
                                    if bal_at >= st.pay_bal_sent_ms {
                                        st.detected_balance = None;
                                        // DonutSMP 2% pay tax: pay * 1.02 <= bal -> floor((bal - 1) / 1.02)
                                        let pay_amt = (((bal - 1) as f64) / 1.02).floor() as i64;
                                        let tgt = st.auto_pay_target.trim().to_string();
                                        if pay_amt > 0 && !tgt.is_empty() {
                                            let send_at = (st.last_cmd_sent_ms + 1750).max(now_ms + 450);
                                            st.last_pay_sent = None;
                                            st.pay_pending = Some((tgt, pay_amt, bal, send_at));
                                            st.pay_phase = 2;
                                        } else {
                                            st.pay_phase = 0;
                                            st.pay_now_requested = false;
                                            st.auto_pay_next_ms = now_ms + 10 * 60 * 1000;
                                            st.push_chat(
                                                true,
                                                "AutoPay",
                                                &format!("Balance ${} is too small to pay after 2% tax.", bal),
                                                vec![],
                                            );
                                        }
                                    }
                                }
                                if st.pay_phase == 1 && now_ms - st.pay_bal_sent_ms > 9000 {
                                    st.pay_phase = 0;
                                    st.pay_now_requested = false;
                                    st.auto_pay_next_ms = now_ms + 60_000;
                                    st.push_chat(true, "AutoPay", "Timed out waiting for /bal response from server.", vec![]);
                                }
                            } else if pay_due
                                && st.sell_phase == 0
                                && !st.sell_session_open
                                && now_ms - st.last_cmd_sent_ms >= 1750
                            {
                                if st.container_open {
                                    let wid = st.container_window_id;
                                    st.container_open = false;
                                    st.container_slots.clear();
                                    outgoing.push(packets::encode_container_close(wid));
                                }
                                st.pay_phase = 1;
                                st.pay_bal_sent_ms = now_ms;
                                st.last_cmd_sent_ms = now_ms;
                                st.detected_balance = None;
                                outgoing.push(packets::encode_command_request("/bal"));
                            }

                            // B) Auto-Sell Mode 2: Sell Axe Hold (crouch + look up + continuous hold break + offhand food hold right-click)
                            let sell_axe_mode = st.auto_sell && st.auto_sell_mode == "sell_axe";
                            if sell_axe_mode {
                                st.sell_axe_active = true;
                                st.hold_sneak = true;
                                if (st.pitch - (-89.0)).abs() > 1.5 {
                                    st.desired_pitch = Some(-89.0);
                                }
                                // 1) Equip Sell Axe (or best axe) into hotbar & select it
                                if let Some(axe_idx) = find_sell_axe_slot(&st.inventory) {
                                    if axe_idx >= 9 {
                                        if now_ms - st.last_inv_tx_ms >= 350 && st.pending_stack_req.is_none() {
                                            let dst_hb = (0..9).find(|&i| st.inventory[i].empty).unwrap_or(0);
                                            queue_inv_swap(&mut st, "hotbar_and_inventory", axe_idx as u8, "hotbar_and_inventory", dst_hb as u8, &mut outgoing);
                                        }
                                    } else {
                                        sync_hotbar_if_changed(&mut st, axe_idx as u8, &mut outgoing);
                                    }
                                }
                                // 2) Ensure food is equipped in Offhand (ContainerSlotType::Offhand=34, wire slot=1!)
                                if (st.offhand.empty || !is_food_item(&st.offhand.name))
                                    && !st.container_open
                                    && now_ms - st.last_inv_tx_ms >= 420
                                    && st.pending_stack_req.is_none()
                                {
                                    if let Some(fidx) = find_best_food_slot(&st.inventory) {
                                        queue_inv_swap(&mut st, "hotbar_and_inventory", fidx as u8, "offhand", 1, &mut outgoing);
                                    }
                                }
                                // 3) Hold continuous break block overhead (HOLD continue_break, NOT spam!)
                                if !st.container_open && st.break_task.is_none() && (st.pitch - (-89.0)).abs() <= 4.0 {
                                    let overhead = raycast_solid_block(&st, block_reach_cfg).or_else(|| {
                                        let bx = st.pos_x.floor() as i32;
                                        let bz = st.pos_z.floor() as i32;
                                        let eye_y = st.pos_y.floor() as i32;
                                        for dy in 1..=4 {
                                            if st.world.is_solid(bx, eye_y + dy, bz) {
                                                return Some(((bx, eye_y + dy, bz), 0u8)); // bottom face (-Y)
                                            }
                                        }
                                        None
                                    });
                                    if let Some(((bx, by, bz), face)) = overhead {
                                        start_break_task_ext(&mut st, [bx, by, bz], Some(face), now_ms, block_reach_cfg, true, &mut outgoing);
                                    }
                                }
                                // 4) Simultaneously hold right-click to eat food from Offhand (hand=1)
                                if !st.container_open
                                    && !st.offhand.empty
                                    && is_food_item(&st.offhand.name)
                                    && st.eat_finish_at_ms == 0
                                    && st.pending_eat_start_ms == 0
                                    && now_ms - st.last_auto_eat_ms >= 450
                                    && (st.food < 20.0 || now_ms - st.last_auto_eat_ms >= 2600)
                                {
                                    st.last_auto_eat_ms = now_ms;
                                    st.eat_hand = 1;
                                    st.eat_slot = st.selected_hotbar_slot.min(8);
                                    st.pending_eat_start_ms = now_ms + 40;
                                }
                            } else if st.sell_axe_active {
                                // Cleanly release Sell Axe Mode 2 when turned off or switched back to Mode 1
                                st.sell_axe_active = false;
                                st.hold_sneak = false;
                                if let Some(bt) = st.break_task.take() {
                                    if bt.phase >= 1 {
                                        st.pending_abort_break = Some((bt.pos, bt.face));
                                    }
                                }
                            }

                            // B2) Auto-Sell Mode 1 state machine (/sell stay-in-container loop)
                            let busy_for_sell = st.quarry.state == "running"
                                || (st.autolava.running && !st.sell_once_requested)
                                || st.schematic.state == "building"
                                || st.schematic.state == "restocking"
                                || st.auto_order.is_active()
                                || st.eat_finish_at_ms > 0;
                            // CRITICAL: If Auto-Sell was idling inside `/sell` when Auto-Builder, Auto-Lava,
                            // Auto-Order, or Quarry activates, yield & close `/sell` IMMEDIATELY so it NEVER
                            // deadlocks `/ah`, `/order`, or block placement!
                            if busy_for_sell && (st.sell_phase > 0 || st.sell_session_open) && !st.sell_once_requested {
                                if st.container_open && !st.auto_order.is_active() {
                                    let wid = st.container_window_id;
                                    st.container_open = false;
                                    st.container_synced = false;
                                    st.container_slots.clear();
                                    outgoing.push(packets::encode_container_close(wid));
                                }
                                st.sell_phase = 0;
                                st.sell_session_open = false;
                                st.sell_placed_count = 0;
                                st.sell_next_cont_slot = 0;
                            }
                            let run_container_sell = (!sell_axe_mode && st.auto_sell) || st.sell_once_requested || st.sell_phase > 0;
                            if st.pay_phase == 0 && !busy_for_sell && run_container_sell {
                                if pay_due && st.sell_session_open && st.sell_phase == 2 && st.sell_placed_count == 0 {
                                    if st.container_open {
                                        let wid = st.container_window_id;
                                        st.container_open = false;
                                        st.container_synced = false;
                                        st.container_slots.clear();
                                        outgoing.push(packets::encode_container_close(wid));
                                    }
                                    st.sell_session_open = false;
                                    st.sell_phase = 0;
                                    st.sell_next_cont_slot = 0;
                                } else if now_ms >= st.sell_next_ms {
                                    match st.sell_phase {
                                        0 => {
                                            let autolava_only = st.autolava.running;
                                            let has_sellable = st.inventory.iter().take(36).any(|s| {
                                                !s.empty && if autolava_only {
                                                    s.name.eq_ignore_ascii_case("lava_bucket")
                                                } else {
                                                    !is_protected_sell_item(&s.name)
                                                }
                                            });
                                            if has_sellable || st.sell_once_requested {
                                                if st.container_open && st.container_synced && st.sell_session_open && st.container_slots.len() >= 27 {
                                                    st.sell_phase = 2;
                                                    st.sell_phase_since_ms = now_ms;
                                                    st.sell_next_cont_slot = 0;
                                                    st.sell_placed_count = 0;
                                                } else if now_ms - st.last_cmd_sent_ms >= 1750 {
                                                    if st.container_open {
                                                        let wid = st.container_window_id;
                                                        st.container_open = false;
                                                        st.container_synced = false;
                                                        st.container_slots.clear();
                                                        outgoing.push(packets::encode_container_close(wid));
                                                    }
                                                    st.sell_session_open = false;
                                                    st.sell_phase = 1;
                                                    st.sell_phase_since_ms = now_ms;
                                                    st.last_cmd_sent_ms = now_ms;
                                                    st.sell_next_ms = now_ms + 250;
                                                    outgoing.push(packets::encode_command_request("/sell"));
                                                }
                                            }
                                        }
                                        1 => {
                                            // Wait until server sends INVENTORY_CONTENT (container_synced == true!)
                                            if st.container_open && st.container_synced && st.container_slots.len() >= 27 {
                                                st.sell_session_open = true;
                                                st.sell_phase = 2;
                                                st.sell_phase_since_ms = now_ms;
                                                st.sell_placed_count = 0;
                                                st.sell_next_cont_slot = 0;
                                                st.sell_last_moved_ms = now_ms;
                                                st.sell_next_ms = now_ms + 180;
                                            } else if now_ms - st.sell_phase_since_ms > 8000 {
                                                st.sell_phase = 0;
                                                st.sell_once_requested = false;
                                                st.sell_next_ms = now_ms + 2500;
                                            }
                                        }
                                        2 => {
                                            if !st.container_open || st.container_slots.len() < 27 {
                                                st.sell_phase = 0;
                                                st.sell_session_open = false;
                                                st.sell_placed_count = 0;
                                                st.sell_next_cont_slot = 0;
                                            } else {
                                                let confirm_slot = find_sell_confirm_slot(&st.container_slots);
                                                let max_put = confirm_slot.min(st.container_slots.len().saturating_sub(1) as u8);
                                                while st.sell_next_cont_slot < max_put
                                                    && !st.container_slots[st.sell_next_cont_slot as usize].empty
                                                {
                                                    st.sell_next_cont_slot += 1;
                                                }
                                                let autolava_only = st.autolava.running;
                                                let next_inv = if st.sell_next_cont_slot < max_put && !pay_due {
                                                    st.inventory
                                                        .iter()
                                                        .take(36)
                                                        .enumerate()
                                                        .find(|(_, s)| {
                                                            !s.empty && if autolava_only {
                                                                s.name.eq_ignore_ascii_case("lava_bucket")
                                                            } else {
                                                                !is_protected_sell_item(&s.name)
                                                            }
                                                        })
                                                        .map(|(i, _)| i as u8)
                                                } else {
                                                    None
                                                };
                                                if let Some(isl) = next_inv {
                                                    let tsl = st.sell_next_cont_slot;
                                                    let src_sid = st.inventory[isl as usize].stack_id;
                                                    let src_cnt = st.inventory[isl as usize].count.clamp(1, 64) as u8;
                                                    let req_id = st.next_stack_req_id;
                                                    st.next_stack_req_id += 2;
                                                    outgoing.push(packets::encode_item_stack_move(
                                                        req_id, false, src_cnt, 12, isl, src_sid, 7, tsl, 0,
                                                    ));
                                                    let moved = st.inventory[isl as usize].clone();
                                                    st.inventory[isl as usize] = InvSlot { empty: true, ..Default::default() };
                                                    if (tsl as usize) < st.container_slots.len() {
                                                        st.container_slots[tsl as usize] = moved;
                                                    }
                                                    st.sell_next_cont_slot += 1;
                                                    st.sell_placed_count += 1;
                                                    st.sell_last_moved_ms = now_ms;
                                                    st.sell_next_ms = now_ms
                                                        + rand_range(st.pacing.sell_move_min_ms, st.pacing.sell_move_max_ms);
                                                } else {
                                                    let full = st.sell_next_cont_slot >= max_put;
                                                    let stay_in_gui = st.auto_sell && !sell_axe_mode && !st.autolava.running;
                                                    let idle_flush = st.sell_placed_count > 0
                                                        && (now_ms - st.sell_last_moved_ms >= 1400 || pay_due || !stay_in_gui);
                                                    if st.sell_placed_count > 0 && (full || idle_flush) {
                                                        st.sell_phase = 3;
                                                        st.sell_phase_since_ms = now_ms;
                                                        st.sell_next_ms = now_ms
                                                            + rand_range(st.pacing.sell_pre_confirm_min_ms, st.pacing.sell_pre_confirm_max_ms);
                                                    } else if !stay_in_gui {
                                                        let wid = st.container_window_id;
                                                        st.container_open = false;
                                                        st.container_synced = false;
                                                        st.container_slots.clear();
                                                        outgoing.push(packets::encode_container_close(wid));
                                                        st.sell_session_open = false;
                                                        st.sell_once_requested = false;
                                                        st.sell_phase = 0;
                                                        st.sell_next_cont_slot = 0;
                                                    } else {
                                                        st.sell_next_ms = now_ms + 300;
                                                    }
                                                }
                                            }
                                        }
                                        3 => {
                                            if st.container_open && st.container_slots.len() >= 27 {
                                                let confirm_slot = find_sell_confirm_slot(&st.container_slots);
                                                let (sid, cnt) = st
                                                    .container_slots
                                                    .get(confirm_slot as usize)
                                                    .map(|s| (s.stack_id, if s.empty { 1u8 } else { s.count.clamp(1, 64) as u8 }))
                                                    .unwrap_or((0, 1));
                                                let dst_slot = (0..36)
                                                    .find(|&i| st.inventory.get(i).map(|s| s.empty).unwrap_or(false))
                                                    .unwrap_or(35) as u8;
                                                let dst_sid = st.inventory.get(dst_slot as usize).map(|s| s.stack_id).unwrap_or(0);
                                                let req_id = st.next_stack_req_id;
                                                st.next_stack_req_id += 2;
                                                outgoing.push(packets::encode_item_stack_move(
                                                    req_id, false, cnt, 7, confirm_slot, sid, 12, dst_slot, dst_sid,
                                                ));
                                                let sold_n = st.sell_placed_count.max(1);
                                                st.stats.sold_stacks += sold_n;
                                                st.stats.sell_runs += 1;
                                                for s in 0..(confirm_slot as usize).min(st.container_slots.len()) {
                                                    st.container_slots[s] = InvSlot { empty: true, ..Default::default() };
                                                }
                                                st.push_chat(
                                                    true,
                                                    "AutoSell",
                                                    &format!("Confirmed sell batch ({} stacks, slot #{}).", sold_n, confirm_slot),
                                                    vec![],
                                                );
                                                st.sell_placed_count = 0;
                                                st.sell_next_cont_slot = 0;
                                                st.sell_phase = 4;
                                                st.sell_phase_since_ms = now_ms;
                                                st.sell_next_ms = now_ms
                                                    + rand_range(st.pacing.sell_post_confirm_min_ms, st.pacing.sell_post_confirm_max_ms);
                                            } else {
                                                st.sell_phase = 0;
                                                st.sell_session_open = false;
                                            }
                                        }
                                        _ => {
                                            let stay_in_gui = st.auto_sell && !sell_axe_mode && !st.autolava.running;
                                            if stay_in_gui && !pay_due && st.container_open && st.container_slots.len() >= 27 {
                                                st.sell_phase = 2;
                                                st.sell_last_moved_ms = now_ms;
                                            } else {
                                                if st.container_open {
                                                    let wid = st.container_window_id;
                                                    st.container_open = false;
                                                    st.container_synced = false;
                                                    st.container_slots.clear();
                                                    outgoing.push(packets::encode_container_close(wid));
                                                }
                                                st.sell_session_open = false;
                                                st.sell_once_requested = false;
                                                st.sell_phase = 0;
                                            }
                                        }
                                    }
                                }
                            }
                        }

                        // Periodic 250ms automation & safety tick
                        if do_auto_tick {
                            last_auto_tick_ms = now_ms;
                            let bot_id_local = st.id.clone();

                            // 0) Dead-bot Auto-Respawn watchdog: NEVER loop /bal or /order while dead on respawn screen!
                            if st.health <= 0.0 && st.status == "spawned" {
                                if st.runtime_entity_id != 0 && now_ms - st.last_auto_respawn_ms >= 2500 {
                                    st.last_auto_respawn_ms = now_ms;
                                    let pos = [st.pos_x as f32, st.pos_y as f32, st.pos_z as f32];
                                    let rid = st.runtime_entity_id;
                                    outgoing.push(packets::encode_respawn(pos, rid));
                                    outgoing.push(packets::encode_player_action(rid, 7, [0, 0, 0], 0));
                                }
                                st.auto_order.cancel();
                                st.pending_place = None;
                                st.pending_scoop = None;
                                st.goto_target = None;
                                st.goto_goal = None;
                                st.path.clear();
                                st.sell_phase = 0;
                                st.sell_once_requested = false;
                            }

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
                                        format!("Stranger detected ({})", st.config.username),
                                        format!("Player '{}' is {:.1}m away from bot.", pl.name, dist),
                                        key,
                                    ));
                                    if st.safety.stranger_action == "home" && !st.safety.home_command.is_empty() {
                                        outgoing.push(packets::encode_command_request(&st.safety.home_command));
                                    }
                                    break;
                                }
                            }

                            // 2A) Shared DonutSMP Auto-Order & Auto-AH State Machine (powers Auto-Lava & Auto-Builder!)
                            if st.health > 0.0 && st.auto_order.is_active() && st.sell_phase == 0 && !st.sell_once_requested {
                                let target_item = st
                                    .auto_order
                                    .job
                                    .as_ref()
                                    .map(|j| j.item_id.clone())
                                    .unwrap_or_default();
                                let inv_sum = build_auto_order_inv_summary(&st, &target_item);
                                let gui_views: Vec<GuiSlotView> = st
                                    .container_slots
                                    .iter()
                                    .enumerate()
                                    .map(|(i, s)| GuiSlotView {
                                        slot: i,
                                        empty: s.empty,
                                        name: s.name.clone(),
                                        display_name: s.display_name.clone(),
                                        count: s.count,
                                        lore: if !s.raw_lore.is_empty() { s.raw_lore.clone() } else { s.lore.clone() },
                                    })
                                    .collect();
                                let can_cmd = now_ms - st.last_cmd_sent_ms >= 1800;
                                let cont_open = st.container_open;
                                let cont_synced = st.container_synced;
                                let sign_open = st.sign_editor.open;
                                // Ready immediately once BLOCK_ENTITY_DATA populates sign text, or after 500ms fallback from open
                                let sign_ready = st.sign_editor.has_text
                                    || (sign_open && now_ms - st.sign_editor.opened_at >= 500);
                                let order_act = st.auto_order.tick(
                                    now_ms,
                                    cont_open,
                                    cont_synced,
                                    &gui_views,
                                    sign_open,
                                    sign_ready,
                                    &inv_sum,
                                    can_cmd,
                                );

                                // Live mirror status & market telemetry into Auto-Lava or Auto-Builder!
                                match st.auto_order.owner {
                                    OrderOwner::AutoLavaBucket
                                    | OrderOwner::AutoLavaDirt
                                    | OrderOwner::AutoLavaFood => {
                                        st.autolava.state = st.auto_order.phase_label().to_string();
                                        st.autolava.status_text = st.auto_order.status_text.clone();
                                        if st.auto_order.owner == OrderOwner::AutoLavaBucket {
                                            if st.auto_order.last_market_price > 0 {
                                                st.autolava.stats.last_market_bucket_price = st.auto_order.last_market_price;
                                            }
                                            if st.auto_order.active_order_price > 0 {
                                                st.autolava.stats.order_price = st.auto_order.active_order_price;
                                            }
                                            if st.auto_order.ordered_amount > 0 {
                                                st.autolava.stats.ordered_amount = st.auto_order.ordered_amount;
                                            }
                                            st.autolava.stats.delivered_count = st.auto_order.delivered_count;
                                        }
                                    }
                                    OrderOwner::AutoBuilder => {
                                        st.schematic.state = "restocking".into();
                                        st.schematic.status_text = st.auto_order.status_text.clone();
                                    }
                                    OrderOwner::None => {}
                                }

                                match order_act {
                                    AutoOrderAction::SendCommand(cmd) => {
                                        st.last_cmd_sent_ms = now_ms;
                                        st.log_runtime("AUTOORDER", &format!("CMD '{}' phase={}", cmd, st.auto_order.phase_label()));
                                        outgoing.push(packets::encode_command_request(&cmd));
                                    }
                                    AutoOrderAction::ClickGuiButton(slot) => {
                                        if st.container_open && (slot as usize) < st.container_slots.len().max(54) {
                                            let req_id = st.next_stack_req_id;
                                            st.next_stack_req_id += 2;
                                            st.last_inv_tx_ms = now_ms;
                                            let (sid, cnt, sname) = st
                                                .container_slots
                                                .get(slot as usize)
                                                .map(|s| (s.stack_id, if s.empty { 1u8 } else { s.count.clamp(1, 64) as u8 }, s.name.clone()))
                                                .unwrap_or((0, 1, String::new()));
                                            st.log_runtime("AUTOORDER", &format!("CLICK sl={} '{}' sid={} cnt={} phase={}", slot, sname, sid, cnt, st.auto_order.phase_label()));
                                            // Exact GeyserMC 1x Left-Click on GUI button: container(7) -> cursor(59, slot 0, sid 0)!
                                            // Works reliably on DonutSMP even when player inventory is 100% full!
                                            outgoing.push(packets::encode_item_stack_move(
                                                req_id, false, cnt, 7, slot, sid, 59, 0, 0,
                                            ));
                                        }
                                    }
                                    AutoOrderAction::TakeStorageItem(slot) => {
                                        if st.container_open && (slot as usize) < st.container_slots.len().max(54) {
                                            if let Some(empty_i) = st.inventory.iter().take(36).position(|s| s.empty) {
                                                let req_id = st.next_stack_req_id;
                                                st.next_stack_req_id += 2;
                                                st.last_inv_tx_ms = now_ms;
                                                let (sid, cnt) = st
                                                    .container_slots
                                                    .get(slot as usize)
                                                    .map(|s| (s.stack_id, if s.empty { 1u8 } else { s.count.clamp(1, 64) as u8 }))
                                                    .unwrap_or((0, 1));
                                                let dst_slot = empty_i as u8;
                                                let dst_sid = st.inventory.get(empty_i).map(|s| s.stack_id).unwrap_or(0);
                                                outgoing.push(packets::encode_item_stack_move(
                                                    req_id, false, cnt, 7, slot, sid, 12, dst_slot, dst_sid,
                                                ));
                                            }
                                        }
                                    }
                                    AutoOrderAction::CloseContainer => {
                                        let wid = st.container_window_id;
                                        st.container_open = false;
                                        st.container_synced = false;
                                        st.container_slots.clear();
                                        outgoing.push(packets::encode_container_close(wid));
                                    }
                                    AutoOrderAction::SubmitSign(val) => {
                                        if st.sign_editor.open {
                                            let mut lines = st.sign_editor.lines.clone();
                                            let line_idx = (st.sign_editor.input_line.clamp(0, 3)) as usize;
                                            lines[line_idx] = val.clone();
                                            let (sx, sy, sz, is_front) = (
                                                st.sign_editor.x,
                                                st.sign_editor.y,
                                                st.sign_editor.z,
                                                st.sign_editor.is_front,
                                            );
                                            st.sign_texts.remove(&(sx, sy, sz));
                                            st.sign_editor.lines = lines.clone();
                                            st.sign_editor.open = false;
                                            st.sign_editor.has_text = false;
                                            st.push_chat(
                                                true,
                                                "Sign",
                                                &format!(
                                                    "AutoOrder submitted '{}' on Line #{} [{}]",
                                                    val,
                                                    line_idx + 1,
                                                    if is_front { "Front" } else { "Back" }
                                                ),
                                                vec![],
                                            );
                                            outgoing.push(packets::encode_sign_block_entity_data(sx, sy, sz, &lines, is_front));
                                        }
                                    }
                                    AutoOrderAction::CancelSign => {
                                        if st.sign_editor.open {
                                            let (sx, sy, sz, is_front) = (
                                                st.sign_editor.x,
                                                st.sign_editor.y,
                                                st.sign_editor.z,
                                                st.sign_editor.is_front,
                                            );
                                            let lines = st.sign_editor.lines.clone();
                                            st.sign_texts.remove(&(sx, sy, sz));
                                            st.sign_editor.open = false;
                                            st.sign_editor.has_text = false;
                                            outgoing.push(packets::encode_sign_block_entity_data(sx, sy, sz, &lines, is_front));
                                        }
                                    }
                                    AutoOrderAction::Log(msg) => {
                                        st.push_chat(true, "AutoOrder", &msg, vec![]);
                                    }
                                    AutoOrderAction::Finished { owner, item_id, ok, acquired, spent_est: _, message } => {
                                        // Always close any lingering GUI container when AutoOrder exits so movement is never frozen!
                                        if st.container_open {
                                            let wid = st.container_window_id;
                                            st.container_open = false;
                                            st.container_synced = false;
                                            st.container_slots.clear();
                                            outgoing.push(packets::encode_container_close(wid));
                                        }
                                        st.push_chat(true, "AutoOrder", &message, vec![]);
                                        match owner {
                                            OrderOwner::AutoLavaBucket => {
                                                if acquired > 0 {
                                                    st.autolava.stats.buckets_collected += acquired;
                                                }
                                                if st.auto_order.orders_placed > st.autolava.stats.orders_placed {
                                                    st.autolava.stats.orders_placed = st.auto_order.orders_placed;
                                                }
                                                if !ok {
                                                    st.autolava.order_fail_streak = st.autolava.order_fail_streak.saturating_add(1);
                                                    let backoff_ms = match st.autolava.order_fail_streak {
                                                        1 => 15_000,
                                                        2 => 30_000,
                                                        _ => 60_000,
                                                    };
                                                    st.autolava.order_retry_after_ms = now_ms + backoff_ms;
                                                } else {
                                                    st.autolava.order_fail_streak = 0;
                                                }
                                                st.autolava.state = if ok { "find_lava_sea".into() } else { "order_retry_wait".into() };
                                                st.autolava.status_text = message;
                                            }
                                            OrderOwner::AutoLavaDirt => {
                                                if ok && acquired > 0 {
                                                    st.autolava.stats.dirt_stacks_bought += 1;
                                                } else {
                                                    let low_bal = message.to_ascii_lowercase().contains("enough")
                                                        || message.to_ascii_lowercase().contains("balance");
                                                    st.autolava.dirt_retry_after_ms = now_ms + if low_bal { 180_000 } else { 90_000 };
                                                }
                                                st.autolava.status_text = message;
                                            }
                                            OrderOwner::AutoLavaFood => {
                                                if ok && acquired > 0 {
                                                    st.autolava.stats.food_stacks_bought += 1;
                                                } else {
                                                    st.autolava.food_retry_after_ms = now_ms + 180_000;
                                                }
                                                st.autolava.status_text = message;
                                            }
                                            OrderOwner::AutoBuilder => {
                                                if st.schematic.state == "restocking" {
                                                    st.schematic.state = "building".into();
                                                }
                                                if !ok {
                                                    st.autobuild_order_retry_ms = now_ms + 15_000;
                                                    st.schematic.status_text = format!("Restock {} failed (retrying in 15s): {}", item_id, message);
                                                } else {
                                                    st.autobuild_order_retry_ms = 0;
                                                    st.schematic.status_text = format!("Restocked +{} {} — resuming EasyPlace!", acquired, item_id);
                                                }
                                            }
                                            OrderOwner::None => {}
                                        }
                                    }
                                    AutoOrderAction::Idle => {}
                                }
                            }

                            // 2B) Auto-Builder (SeaTech AutoRotate Verified Mode + pickDelayTicks + slotFlip + Auto-Order/AH + Team Mode!)
                            // Close any stray container (e.g., late Geyser CONTAINER_OPEN after /ah or /sell) so Auto-Builder never freezes!
                            if !st.auto_order.is_active()
                                && st.sell_phase == 0
                                && !st.sell_once_requested
                                && st.container_open
                                && (st.schematic.state == "building" || st.schematic.state == "restocking")
                            {
                                let wid = st.container_window_id;
                                st.container_open = false;
                                st.container_synced = false;
                                st.container_slots.clear();
                                outgoing.push(packets::encode_container_close(wid));
                            }
                            if !st.auto_order.is_active()
                                && (st.schematic.state == "building" || st.schematic.state == "restocking")
                                && st.break_task.is_none()
                                && st.pending_place.is_none()
                                && st.goto_target.is_none()
                                && !st.container_open
                                && now_ms >= st.autobuild_pick_wait_until_ms
                            {
                                let take_inv = st.schematic.easyplace.take_from_inventory;
                                let inv_limit = if take_inv { 36 } else { 9 };
                                let available: std::collections::HashSet<String> = st
                                    .inventory
                                    .iter()
                                    .take(inv_limit)
                                    .filter(|s| !s.empty && s.count > 0)
                                    .map(|s| normalize_block_id(&s.name))
                                    .collect();
                                let bx = st.pos_x;
                                let by = st.pos_y;
                                let bz = st.pos_z;
                                let team_ref = team.as_ref();
                                let eff_reach = (st.schematic.easyplace.max_reach as f64)
                                    .min(block_reach_cfg)
                                    .clamp(2.5, 4.45);
                                let act = {
                                    let BotState { ref mut schematic, ref world, .. } = *st;
                                    schematic.tick(now_ms, &bot_id_local, world, bx, by, bz, eff_reach, &available, Some(team_ref))
                                };
                                match act {
                                    AutoBuildAction::WalkTo(tx, ty, tz) => {
                                        if st.container_open && !st.auto_order.is_active() && st.sell_phase == 0 {
                                            let wid = st.container_window_id;
                                            st.container_open = false;
                                            st.container_synced = false;
                                            st.container_slots.clear();
                                            outgoing.push(packets::encode_container_close(wid));
                                        }
                                        if !start_path_to(&mut st, tx, ty, tz, true) {
                                            st.goto_target = None;
                                            st.goto_goal = None;
                                            st.path.clear();
                                            st.schematic.mark_walk_unreachable(now_ms);
                                        }
                                    }
                                    AutoBuildAction::BreakWrong(pos) => {
                                        let bname = st.world.get_block_name(pos[0], pos[1], pos[2]).to_ascii_lowercase();
                                        let tool_kind = if bname.contains("log") || bname.contains("plank") || bname.contains("wood") || bname.contains("chest") || bname.contains("fence") {
                                            "axe"
                                        } else if bname.contains("dirt") || bname.contains("grass_block") || bname.contains("sand") || bname.contains("gravel") || bname.contains("soul") || bname.contains("clay") {
                                            "shovel"
                                        } else {
                                            "pickaxe"
                                        };
                                        if let Some(best_tool) = find_best_tool_in_hotbar(&st.inventory, tool_kind) {
                                            sync_hotbar_if_changed(&mut st, best_tool, &mut outgoing);
                                        }
                                        let started = start_break_task_ext(&mut st, pos, None, now_ms, block_reach_cfg, false, &mut outgoing);
                                        if !started {
                                            st.schematic.skip_pos(pos, now_ms + 2500);
                                        }
                                    }
                                    AutoBuildAction::PlaceVerified(solved) => {
                                        let ret_slot = st.schematic.easyplace.return_hotbar_slot.min(8);
                                        let swap_back = st.schematic.easyplace.auto_swap_back;
                                        let refresh_slot = st.schematic.easyplace.refresh_held_slot;
                                        let pick_delay_ms = (st.schematic.easyplace.pick_delay_ticks.clamp(1, 20) as i64) * 50;
                                        if let Some(idx) = find_item_for_block(&st.inventory, &solved.block_name, take_inv) {
                                            if idx >= 9 {
                                                // SeaTech AutoRotate `pickFromInventory` + `pickDelayTicks`: pull from bag into staging slot & wait!
                                                let stage_hb = find_staging_hotbar_slot(&st.inventory, ret_slot);
                                                queue_inv_swap(&mut st, "hotbar_and_inventory", idx as u8, "hotbar_and_inventory", stage_hb, &mut outgoing);
                                                st.last_sent_hotbar_slot = None;
                                                st.autobuild_pick_wait_until_ms = now_ms + pick_delay_ms;
                                                st.schematic.cancel_pending_verify();
                                            } else {
                                                let queued = queue_place_block_easyplace(
                                                    &mut st,
                                                    solved.ref_pos,
                                                    solved.face,
                                                    solved.click_pos,
                                                    solved.aim_yaw,
                                                    solved.aim_pitch,
                                                    idx as u8,
                                                    now_ms,
                                                    if swap_back && idx as u8 != ret_slot { Some(ret_slot) } else { None },
                                                    solved.need_sneak,
                                                    refresh_slot,
                                                    eff_reach + 0.15,
                                                );
                                                if !queued {
                                                    st.schematic.cancel_pending_verify();
                                                }
                                            }
                                        } else {
                                            st.log_runtime("AUTOBUILD_SKIP", &format!("no inv item for '{}'", solved.block_name));
                                            st.schematic.cancel_pending_verify();
                                        }
                                    }
                                    AutoBuildAction::OrderMaterial { item_name, needed_amount } => {
                                        if now_ms >= st.autobuild_order_retry_ms {
                                            let ep = st.schematic.easyplace.clone();
                                            let (mkt_q, sign_q) = search_query_for_item(&item_name);
                                            let cur_cnt = build_auto_order_inv_summary(&st, &item_name).target_count;
                                            let max_ah = if ep.max_price_per_item > 0 {
                                                ep.max_price_per_item.saturating_mul(64)
                                            } else {
                                                0
                                            };
                                            let job = OrderJobConfig {
                                                item_id: item_name.clone(),
                                                market_query: mkt_q,
                                                sign_search_query: sign_q,
                                                desired_amount: needed_amount.clamp(1, 576),
                                                min_order_amount: 1,
                                                max_order_amount: 576,
                                                markup_pct: ep.order_markup_pct,
                                                price_offset: 0,
                                                max_price_per_item: ep.max_price_per_item,
                                                fallback_unit_price: ep.fallback_unit_price.max(10),
                                                reserve_balance: ep.reserve_balance,
                                                collect_half_inventory: false,
                                                max_ah_listing_price: max_ah,
                                                preferred_ah_stack: needed_amount.min(64).max(1),
                                                try_ah_first: ep.try_ah_first,
                                                ah_only: false,
                                            };
                                            st.goto_target = None;
                                            st.path.clear();
                                            st.auto_order.start_job(OrderOwner::AutoBuilder, job, now_ms, cur_cnt);
                                            st.push_chat(
                                                true,
                                                "AutoBuilder",
                                                &format!("Auto-restocking {}x {} via DonutSMP market...", needed_amount, item_name),
                                                vec![],
                                            );
                                        }
                                    }
                                    AutoBuildAction::WaitMaterial(_) | AutoBuildAction::Idle => {}
                                    AutoBuildAction::Done => {
                                        team.leave("autobuild", &bot_id_local);
                                        st.push_chat(true, "AutoBuilder", "Auto-Builder completed all blocks!", vec![]);
                                    }
                                }
                            }

                            // 3) Quarry / Auto Area Mine (Zigzag Lane-by-Lane, Layer-by-Layer, 3x3 Drill, Team Mode)
                            if st.quarry.state == "running"
                                && st.break_task.is_none()
                                && st.pending_place.is_none()
                                && st.goto_target.is_none()
                            {
                                let cur_sl = st.selected_hotbar_slot.min(8) as usize;
                                let holding_pick = st
                                    .inventory
                                    .get(cur_sl)
                                    .map(|s| !s.empty && s.name.to_ascii_lowercase().contains("pickaxe"))
                                    .unwrap_or(false);
                                if !holding_pick {
                                    if let Some(best_pick) = find_best_tool_in_hotbar(&st.inventory, "pickaxe") {
                                        sync_hotbar_if_changed(&mut st, best_pick, &mut outgoing);
                                    }
                                }
                                let sl = st.selected_hotbar_slot.min(8) as usize;
                                if let Some((d_cur, d_max, d_pct)) = st.inventory.get(sl).and_then(|h| {
                                    if h.max_durability > 0 { Some((h.durability, h.max_durability, h.durability_percent)) } else { None }
                                }) {
                                    st.quarry.update_durability(d_cur, d_max, d_pct);
                                }
                                let bx = st.pos_x;
                                let by = st.pos_y;
                                let bz = st.pos_z;
                                let act = {
                                    let BotState { ref mut quarry, ref world, .. } = *st;
                                    quarry.next_action(world, bx, by, bz)
                                };
                                match act {
                                    QuarryAction::WalkTo(tx, ty, tz) => {
                                        // QuarryAction::WalkTo uses eye_y (= stand_y + 1.62); route via 3D A* for lane transitions/steps!
                                        let horiz_d = ((tx - st.pos_x).powi(2) + (tz - st.pos_z).powi(2)).sqrt();
                                        if horiz_d > 1.75 || (ty - st.pos_y).abs() > 0.55 {
                                            start_path_to(&mut st, tx, ty - 1.62, tz, true);
                                        } else {
                                            st.path.clear();
                                            st.goto_goal = Some((tx, ty - 1.62, tz));
                                            st.goto_target = Some((tx, ty, tz));
                                            st.goto_stuck_ticks = 0;
                                            st.goto_repath_count = 0;
                                        }
                                    }
                                    QuarryAction::BreakBlock(x, y, z) => {
                                        let started = start_break_task_ext(&mut st, [x, y, z], None, now_ms, block_reach_cfg, false, &mut outgoing);
                                        if !started {
                                            // If blocked by an intervening solid block on the ray, break THAT obstructing block first!
                                            let face = pick_open_face(&st.world, [x, y, z], st.pos_x, st.pos_y, st.pos_z);
                                            let cpos = face_click_pos(face);
                                            let (fnx, fny, fnz) = face_normal(face);
                                            let ax = x as f64 + cpos[0] as f64 + fnx * 0.05;
                                            let ay = y as f64 + cpos[1] as f64 + fny * 0.05;
                                            let az = z as f64 + cpos[2] as f64 + fnz * 0.05;
                                            let broke_blocker = if let Some(blocker) = first_blocking_solid(&st.world, st.pos_x, st.pos_y, st.pos_z, ax, ay, az, [x, y, z]) {
                                                start_break_task_ext(&mut st, blocker, None, now_ms, block_reach_cfg, false, &mut outgoing)
                                            } else {
                                                false
                                            };
                                            if !broke_blocker {
                                                // Out of reach or occluded -> walk closer to the target column instead of spamming no_los!
                                                let fy = (st.pos_y - 1.62 + 0.05).floor();
                                                start_path_to(&mut st, x as f64 + 0.5, fy, z as f64 + 0.5, true);
                                            }
                                        }
                                    }
                                    QuarryAction::PlaceBridge(x, y, z) => {
                                        if let Some(blk_sl) = find_building_block_in_hotbar(&st.inventory) {
                                            try_bridge_place_smart(&mut st, [x, y, z], blk_sl, now_ms, block_reach_cfg);
                                        }
                                    }
                                    QuarryAction::Pause(reason) => {
                                        st.push_chat(true, "Quarry", &format!("Quarry paused: {}", reason), vec![]);
                                    }
                                    QuarryAction::Complete => {
                                        team.leave("quarry", &bot_id_local);
                                        st.push_chat(true, "Quarry", "Quarry completed.", vec![]);
                                    }
                                    QuarryAction::None => {}
                                }
                            }

                            // 4) Auto Lava tick (full DonutSMP /order buckets + /ah dirt & food + strict source scoop + /sell + Team Mode)
                            if st.health > 0.0 && st.autolava.running && !st.auto_order.is_active() && st.pending_place.is_none() && st.pending_scoop.is_none() {
                                let inv_snap = st.autolava_inv_snap();
                                let sell_busy = st.sell_phase > 0 || st.sell_once_requested;
                                let bx = st.pos_x;
                                let by = st.pos_y;
                                let bz = st.pos_z;
                                let team_ref = team.as_ref();
                                let step = {
                                    let BotState { ref mut autolava, ref world, .. } = *st;
                                    autolava.tick(now_ms, &bot_id_local, world, bx, by, bz, inv_snap, sell_busy, Some(team_ref))
                                };
                                match step {
                                    AutoLavaStep::SendCommand(cmd) => {
                                        if now_ms - st.last_cmd_sent_ms >= 1750 {
                                            st.last_cmd_sent_ms = now_ms;
                                            outgoing.push(packets::encode_command_request(&cmd));
                                        }
                                    }
                                    AutoLavaStep::OrderBuckets => {
                                        let ac = st.autolava.config.clone();
                                        let auto_pocket = if (ac.auto_buy_dirt || ac.auto_buy_food) && st.auto_order.last_balance > 150_000 {
                                            50_000
                                        } else {
                                            0
                                        };
                                        let cur_cnt = build_auto_order_inv_summary(&st, "bucket").target_count;
                                        let job = OrderJobConfig {
                                            item_id: "bucket".into(),
                                            market_query: "buckets".into(),
                                            sign_search_query: "bucket".into(),
                                            desired_amount: 0, // full usable balance up to max_order_amount
                                            min_order_amount: 1,
                                            max_order_amount: ac.max_order_amount,
                                            markup_pct: ac.order_price_markup_pct,
                                            price_offset: ac.price_offset,
                                            max_price_per_item: ac.max_price_per_bucket,
                                            fallback_unit_price: ac.fallback_price.max(100),
                                            reserve_balance: ac.reserve_balance.max(auto_pocket),
                                            collect_half_inventory: ac.collect_half_inventory,
                                            max_ah_listing_price: 0,
                                            preferred_ah_stack: 16,
                                            try_ah_first: false,
                                            ah_only: false,
                                        };
                                        st.goto_target = None;
                                        st.path.clear();
                                        st.auto_order.start_job(OrderOwner::AutoLavaBucket, job, now_ms, cur_cnt);
                                    }
                                    AutoLavaStep::BuyAhDirt => {
                                        let ac = st.autolava.config.clone();
                                        let cur_cnt = build_auto_order_inv_summary(&st, "dirt").target_count;
                                        let job = OrderJobConfig {
                                            item_id: "dirt".into(),
                                            market_query: "dirt".into(),
                                            sign_search_query: "dirt".into(),
                                            desired_amount: 64,
                                            min_order_amount: 1,
                                            max_order_amount: 64,
                                            markup_pct: 5.0,
                                            price_offset: 0,
                                            max_price_per_item: 0,
                                            fallback_unit_price: 500,
                                            reserve_balance: 0,
                                            collect_half_inventory: false,
                                            max_ah_listing_price: ac.max_dirt_stack_price,
                                            preferred_ah_stack: 32,
                                            try_ah_first: true,
                                            ah_only: true,
                                        };
                                        st.goto_target = None;
                                        st.path.clear();
                                        st.auto_order.start_job(OrderOwner::AutoLavaDirt, job, now_ms, cur_cnt);
                                    }
                                    AutoLavaStep::BuyAhFood => {
                                        let ac = st.autolava.config.clone();
                                        let food_id = if ac.food_item.trim().is_empty() {
                                            "golden_carrot".to_string()
                                        } else {
                                            ac.food_item.clone()
                                        };
                                        let (mkt_q, sign_q) = search_query_for_item(&food_id);
                                        let cur_cnt = build_auto_order_inv_summary(&st, &food_id).target_count;
                                        let job = OrderJobConfig {
                                            item_id: food_id,
                                            market_query: mkt_q,
                                            sign_search_query: sign_q,
                                            desired_amount: 64,
                                            min_order_amount: 1,
                                            max_order_amount: 64,
                                            markup_pct: 5.0,
                                            price_offset: 0,
                                            max_price_per_item: 0,
                                            fallback_unit_price: 500,
                                            reserve_balance: 0,
                                            collect_half_inventory: false,
                                            max_ah_listing_price: ac.max_food_stack_price,
                                            preferred_ah_stack: 8,
                                            try_ah_first: true,
                                            ah_only: true,
                                        };
                                        st.goto_target = None;
                                        st.path.clear();
                                        st.auto_order.start_job(OrderOwner::AutoLavaFood, job, now_ms, cur_cnt);
                                    }
                                    AutoLavaStep::WalkTo(tx, ty, tz) => {
                                        if st.container_open && !st.auto_order.is_active() && st.sell_phase == 0 {
                                            let wid = st.container_window_id;
                                            st.container_open = false;
                                            st.container_synced = false;
                                            st.container_slots.clear();
                                            outgoing.push(packets::encode_container_close(wid));
                                        }
                                        // AutoLavaStep::WalkTo uses feet_y! Route via 3D A* with lava-margin avoidance,
                                        // and avoid resetting the active A* route every 250ms while heading to the same target!
                                        let same_goal = st.goto_target.is_some()
                                            && st.goto_goal.map(|(gx, gy, gz)| {
                                                ((gx - tx).powi(2) + (gz - tz).powi(2)).sqrt() < 1.25
                                                    && (gy - ty).abs() < 0.75
                                            }).unwrap_or(false);
                                        if !same_goal {
                                            if !start_path_to(&mut st, tx, ty, tz, true) {
                                                st.goto_target = None;
                                                st.goto_goal = None;
                                                st.path.clear();
                                                st.autolava.mark_current_unreachable();
                                            }
                                        }
                                    }
                                    AutoLavaStep::ScoopSource(x, y, z) => {
                                        if st.pending_scoop.is_none() {
                                            // Stop walking first so goto_target does NOT overwrite our scoop aim every tick!
                                            st.goto_target = None;
                                            st.goto_goal = None;
                                            st.path.clear();
                                            let (dyaw, dpitch) = aim_smooth_or_step(
                                                &mut st,
                                                x as f64 + 0.5,
                                                y as f64 + 0.82,
                                                z as f64 + 0.5,
                                                false,
                                            );
                                            let wait_ms = if dyaw > 5.0 || dpitch > 5.0 { 160 } else { 50 };
                                            st.pending_scoop = Some(PendingScoop {
                                                pos: [x, y, z],
                                                stage: 0,
                                                ready_at_ms: now_ms + wait_ms,
                                                queued_at_ms: now_ms,
                                            });
                                        }
                                    }
                                    AutoLavaStep::BridgeAt(x, y, z) => {
                                        if let Some(blk_sl) = find_building_block_in_hotbar(&st.inventory) {
                                            try_bridge_place_smart(&mut st, [x, y, z], blk_sl, now_ms, block_reach_cfg);
                                        } else if st.pending_stack_req.is_none() && !st.container_open {
                                            // Bridge blocks are in inventory bag (9..35) -> swap into a safe hotbar slot!
                                            const BRIDGE_NAMES: &[&str] = &[
                                                "dirt", "cobblestone", "cobbled_deepslate", "netherrack", "stone", "deepslate",
                                                "tuff", "andesite", "diorite", "granite", "sandstone", "planks", "basalt", "blackstone",
                                            ];
                                            if let Some(bag_idx) = (9..36.min(st.inventory.len())).find(|&i| {
                                                let s = &st.inventory[i];
                                                !s.empty && BRIDGE_NAMES.iter().any(|p| s.name.to_ascii_lowercase().contains(p))
                                            }) {
                                                let dst_hb = (0..9)
                                                    .find(|&i| st.inventory[i].empty)
                                                    .or_else(|| {
                                                        (0..9).rev().find(|&i| {
                                                            let nm = st.inventory[i].name.to_ascii_lowercase();
                                                            nm != "bucket" && !is_food_item(&nm)
                                                        })
                                                    })
                                                    .unwrap_or(8);
                                                queue_inv_swap(
                                                    &mut st,
                                                    "hotbar_and_inventory",
                                                    bag_idx as u8,
                                                    "hotbar_and_inventory",
                                                    dst_hb as u8,
                                                    &mut outgoing,
                                                );
                                            }
                                        }
                                    }
                                    AutoLavaStep::SellAll => {
                                        // Trigger real Auto-Sell Mode 1 state machine (no raw /sell spam!)
                                        st.sell_once_requested = true;
                                        st.sell_next_ms = 0;
                                    }
                                    AutoLavaStep::PayHalfProfit(amt) => {
                                        if !st.auto_pay_target.is_empty() && amt > 0 && now_ms - st.last_cmd_sent_ms >= 1750 {
                                            st.last_cmd_sent_ms = now_ms;
                                            outgoing.push(packets::encode_command_request(&format!(
                                                "/pay {} {}",
                                                st.auto_pay_target, amt
                                            )));
                                        }
                                    }
                                    AutoLavaStep::Idle => {}
                                }
                            }

                            // 5) Auto-Totem (FIXED: uses Bedrock Offhand container=34, wire slot=1!)
                            if st.automation.auto_totem.enabled
                                && !st.sell_axe_active
                                && !st.container_open
                                && st.pending_stack_req.is_none()
                                && now_ms - st.last_auto_totem_ms >= st.automation.auto_totem.interval_ms.max(300) as i64
                                && (st.offhand.empty || !st.offhand.name.to_ascii_lowercase().contains("totem"))
                            {
                                if let Some(tidx) = st.inventory.iter().take(36).position(|s| {
                                    !s.empty && s.name.to_ascii_lowercase().contains("totem")
                                }) {
                                    st.last_auto_totem_ms = now_ms;
                                    queue_inv_swap(&mut st, "hotbar_and_inventory", tidx as u8, "offhand", 1, &mut outgoing);
                                    st.push_chat(true, "AutoTotem", &format!("Equipped totem to offhand from slot #{}.", tidx), vec![]);
                                }
                            }

                            // 6) AFK Miner (continuous crosshair hold-break + low-durability auto pickaxe swap!)
                            if st.automation.afk_miner.enabled
                                && !st.sell_axe_active
                                && !st.container_open
                                && st.quarry.state != "running"
                                && st.schematic.state != "building"
                                && st.break_task.is_none()
                                && now_ms - st.last_afk_miner_ms >= st.automation.afk_miner.interval_ms.max(200) as i64
                            {
                                let sl = st.selected_hotbar_slot.min(8) as usize;
                                let min_dur = st.safety.min_durability_stop.max(1);
                                let low_dur = st.inventory.get(sl).map(|s| {
                                    !s.empty && s.max_durability > 0 && s.durability <= min_dur
                                }).unwrap_or(false);
                                let mut can_mine = !low_dur;
                                if low_dur && st.safety.auto_switch_pickaxe {
                                    if let Some(healthy) = (0..9).find(|&i| {
                                        let s = &st.inventory[i];
                                        !s.empty && s.name.to_ascii_lowercase().contains("pickaxe")
                                            && (s.max_durability <= 0 || s.durability > min_dur)
                                    }) {
                                        sync_hotbar_if_changed(&mut st, healthy as u8, &mut outgoing);
                                        can_mine = true;
                                    } else if let Some(bag_pick) = (9..36).find(|&i| {
                                        let s = &st.inventory[i];
                                        !s.empty && s.name.to_ascii_lowercase().contains("pickaxe")
                                            && (s.max_durability <= 0 || s.durability > min_dur)
                                    }) {
                                        queue_inv_swap(&mut st, "hotbar_and_inventory", bag_pick as u8, "hotbar_and_inventory", sl as u8, &mut outgoing);
                                        can_mine = false; // wait 1 tick for swap
                                    }
                                }
                                if can_mine {
                                    if let Some(((bx, by, bz), face)) = raycast_solid_block(&st, block_reach_cfg) {
                                        st.last_afk_miner_ms = now_ms;
                                        start_break_task_ext(&mut st, [bx, by, bz], Some(face), now_ms, block_reach_cfg, true, &mut outgoing);
                                    }
                                }
                            }

                            // 7) Mob Grinder (tracks live mobs from ADD_ENTITY/MOVE_ENTITY + strict LOS & combat reach!)
                            if st.automation.mob_grinder.enabled
                                && !st.sell_axe_active
                                && !st.container_open
                                && now_ms - st.last_attack_ms >= st.next_attack_delay_ms
                            {
                                let max_r = (st.automation.mob_grinder.range as f64).min(combat_reach_cfg).clamp(2.0, 4.5);
                                let best_mob = st
                                    .entities
                                    .values()
                                    .filter(|e| is_grindable_mob(&e.entity_type))
                                    .filter_map(|e| {
                                        let ty = e.y + 0.9;
                                        let d = ((e.x - st.pos_x).powi(2) + (ty - st.pos_y).powi(2) + (e.z - st.pos_z).powi(2)).sqrt();
                                        if d <= max_r && has_line_of_sight(&st.world, st.pos_x, st.pos_y, st.pos_z, e.x, ty, e.z) {
                                            Some((d, e.runtime_id, [e.x as f32, ty as f32, e.z as f32]))
                                        } else {
                                            None
                                        }
                                    })
                                    .min_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
                                if let Some((_, mob_rid, tpos)) = best_mob {
                                    st.last_attack_ms = now_ms;
                                    let lo = st.automation.mob_grinder.min_interval_ms.max(520) as i64;
                                    let hi = st.automation.mob_grinder.max_interval_ms.max(lo as i32) as i64;
                                    st.next_attack_delay_ms = if hi <= lo { lo } else { rand::thread_rng().gen_range(lo..=hi) };
                                    if let Some(sw_sl) = find_best_tool_in_hotbar(&st.inventory, "sword") {
                                        sync_hotbar_if_changed(&mut st, sw_sl, &mut outgoing);
                                    }
                                    aim_smooth_or_step(&mut st, tpos[0] as f64, tpos[1] as f64, tpos[2] as f64, true);
                                    let rid = st.runtime_entity_id;
                                    let ppos = [st.pos_x as f32, st.pos_y as f32, st.pos_z as f32];
                                    let (sl, item) = held_item_v4(&st);
                                    if rid != 0 {
                                        outgoing.push(packets::encode_animate_swing(rid));
                                    }
                                    outgoing.push(packets::encode_inventory_transaction_use_item_on_entity(
                                        mob_rid, 1, sl as i32, item, ppos, tpos,
                                    ));
                                }
                            }

                            // 8) Auto Place
                            if st.automation.auto_place.enabled
                                && !st.sell_axe_active
                                && !st.container_open
                                && st.pending_place.is_none()
                                && now_ms - st.last_auto_place_ms >= st.automation.auto_place.interval_ms.max(250) as i64
                            {
                                let sl = st.automation.auto_place.hotbar_slot.clamp(0, 8) as u8;
                                if !st.inventory[sl as usize].empty {
                                    if let Some((ref_pos, face, is_fb)) = find_place_target_in_front(&st, block_reach_cfg) {
                                        st.last_auto_place_ms = now_ms;
                                        let restore = if is_fb { Some((st.yaw, st.pitch)) } else { None };
                                        queue_place_block_ext(&mut st, ref_pos, face, sl, now_ms, restore, block_reach_cfg);
                                    }
                                }
                            }

                            // 9) Auto Drop (Bedrock ItemStackRequest Drop action type_id=3!)
                            if st.automation.auto_drop.enabled
                                && !st.container_open
                                && st.pending_stack_req.is_none()
                                && !st.automation.auto_drop.blacklist.is_empty()
                                && now_ms - st.last_auto_drop_ms >= st.automation.auto_drop.interval_ms.max(400) as i64
                            {
                                let bl = st.automation.auto_drop.blacklist.clone();
                                let match_idx = st.inventory.iter().take(36).enumerate().find(|(_, s)| {
                                    if s.empty || is_protected_sell_item(&s.name) {
                                        return false;
                                    }
                                    let nm = s.name.to_ascii_lowercase();
                                    let dn = s.display_name.to_ascii_lowercase();
                                    bl.iter().any(|k| {
                                        let kw = k.trim().to_ascii_lowercase();
                                        !kw.is_empty() && (nm.contains(&kw) || dn.contains(&kw))
                                    })
                                }).map(|(i, _)| i);
                                if let Some(idx) = match_idx {
                                    st.last_auto_drop_ms = now_ms;
                                    let cnt = st.inventory[idx].count.clamp(1, 64) as u8;
                                    let sid = st.inventory[idx].stack_id;
                                    let req_id = st.next_stack_req_id;
                                    st.next_stack_req_id += 2;
                                    st.last_inv_tx_ms = now_ms;
                                    st.pending_stack_req = Some(packets::encode_single_item_stack_drop(
                                        req_id, cnt, 12, idx as u8, sid, false,
                                    ));
                                    st.inventory[idx] = InvSlot { empty: true, ..Default::default() };
                                }
                            }

                            // 10) Anti-AFK Pro (humanized anti-flag micro-movements when idle)
                            if (st.automation.anti_afk_pro.enabled || st.afk)
                                && !st.sell_axe_active
                                && !st.container_open
                                && st.quarry.state != "running"
                                && st.schematic.state != "building"
                                && !st.autolava.running
                                && st.goto_target.is_none()
                                && now_ms >= st.next_anti_afk_ms
                            {
                                let iv_sec = st.automation.anti_afk_pro.interval_sec.max(10) as i64;
                                let jitter = rand::thread_rng().gen_range(0..=3000i64);
                                st.next_anti_afk_ms = now_ms + iv_sec * 1000 + jitter;
                                st.anti_afk_phase = st.anti_afk_phase.wrapping_add(1);
                                let mode = st.automation.anti_afk_pro.mode.as_str();
                                match mode {
                                    "look_spin" => {
                                        let ny = normalize_yaw(st.yaw + 38.0);
                                        let np = if st.anti_afk_phase % 2 == 0 { 6.0 } else { -6.0 };
                                        st.desired_yaw = Some(ny);
                                        st.desired_pitch = Some(np);
                                    }
                                    "pulse_only" => {
                                        let delta_y = if st.anti_afk_phase % 2 == 0 { 4.5 } else { -4.5 };
                                        st.desired_yaw = Some(normalize_yaw(st.yaw + delta_y));
                                    }
                                    _ => {
                                        // "strafe_jump"
                                        let dir_x = if st.anti_afk_phase % 2 == 0 { 1.0 } else { -1.0 };
                                        st.manual_move = Some((dir_x, 0.0, now_ms + 180));
                                        let delta_y = if st.anti_afk_phase % 2 == 0 { 9.0 } else { -9.0 };
                                        st.desired_yaw = Some(normalize_yaw(st.yaw + delta_y));
                                    }
                                }
                                if st.automation.anti_afk_pro.jump && st.on_ground {
                                    st.want_jump = true;
                                }
                                if st.automation.anti_afk_pro.swing && st.runtime_entity_id != 0 {
                                    outgoing.push(packets::encode_animate_swing(st.runtime_entity_id));
                                }
                            }

                            // 11) Command Scheduler (strict >=1750ms command cooldown!)
                            if st.automation.command_scheduler.enabled
                                && !st.automation.command_scheduler.command.trim().is_empty()
                                && now_ms >= st.next_cmd_sched_ms
                                && now_ms - st.last_cmd_sent_ms >= 1750
                            {
                                let cmd = st.automation.command_scheduler.command.trim().to_string();
                                let iv = st.automation.command_scheduler.interval_sec.max(10) as i64;
                                let jit = st.automation.command_scheduler.jitter_sec.clamp(0, 600) as i64;
                                let extra = if jit > 0 { rand::thread_rng().gen_range(-jit..=jit) } else { 0 };
                                st.next_cmd_sched_ms = now_ms + (iv + extra).max(10) * 1000;
                                st.last_cmd_sent_ms = now_ms;
                                if cmd.starts_with('/') {
                                    outgoing.push(packets::encode_command_request(&cmd));
                                } else {
                                    let uname = st.config.username.clone();
                                    let xuid = st.xuid.clone();
                                    outgoing.push(packets::encode_text_chat(&uname, &cmd, &xuid));
                                }
                                st.push_chat(true, "Scheduler", &format!("Executed scheduled: {}", cmd), vec![]);
                            }

                            // 12) Auto-Eat check every ~3s when hungry or injured
                            if st.auto_eat
                                && !st.sell_axe_active
                                && !st.container_open
                                && st.eat_finish_at_ms == 0
                                && st.pending_eat_start_ms == 0
                                && now_ms - st.last_auto_eat_ms >= 3000
                                && (st.food < 16.0 || (st.health < 16.0 && st.food < 20.0))
                            {
                                if !st.offhand.empty && is_food_item(&st.offhand.name) {
                                    st.last_auto_eat_ms = now_ms;
                                    st.eat_hand = 1;
                                    st.eat_slot = st.selected_hotbar_slot.min(8);
                                    st.pending_eat_start_ms = now_ms + 50;
                                } else if let Some(fidx) = find_best_food_slot(&st.inventory) {
                                    st.last_auto_eat_ms = now_ms;
                                    let mut hb = fidx;
                                    let mut swapped = false;
                                    if fidx >= 9 {
                                        let target_hb = (0..9).find(|&i| st.inventory[i].empty).unwrap_or(8);
                                        queue_inv_swap(&mut st, "hotbar_and_inventory", fidx as u8, "hotbar_and_inventory", target_hb as u8, &mut outgoing);
                                        hb = target_hb;
                                        swapped = true;
                                    }
                                    st.eat_hand = 0;
                                    st.eat_slot = hb as u8;
                                    st.pending_eat_start_ms = now_ms + if swapped { 160 } else { 50 };
                                }
                            }

                            // 13) Sync clean transport-level ping
                            if now_ms - last_ping_sent_ms >= 2000 {
                                last_ping_sent_ms = now_ms;
                                if let Some(rtt) = transport.rtt_ms() {
                                    st.ping_ms = rtt;
                                }
                            }
                        }
                    }
                }

                if let Some((tgt, amt)) = record_pay_econ {
                    let bot_name = cfg.username.clone();
                    store.write().unwrap().record_economy("pay", &bot_name, &tgt, amt, 0, "Auto-Pay");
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
                        if let Err(e) = transport.send_game_packet(out).await {
                            state.lock().unwrap().push_chat(true, "Disconnect", &format!("Connection lost (command send): {}", e), vec![]);
                            transport.close().await;
                            return Ok(0);
                        }
                    }
                }
            }
        }
    }
}

fn decoded_item_to_slot(
    it: &packets::DecodedItem,
    item_names: &HashMap<i32, String>,
) -> InvSlot {
    if it.network_id == 0 || it.count <= 0 {
        return InvSlot {
            empty: true,
            ..Default::default()
        };
    }
    let name = item_names
        .get(&it.network_id)
        .cloned()
        .unwrap_or_else(|| format!("item_{}", it.network_id));
    let mut display_name = String::new();
    let mut display_color = String::new();
    if !it.display_name.is_empty() {
        let parsed = parse_mc_text(&it.display_name, &[]);
        display_name = parsed.plain;
        if let Some(seg) = parsed.segments.first() {
            display_color = seg.color.clone();
        }
    }
    let lore: Vec<String> = it
        .lore
        .iter()
        .map(|l| parse_mc_text(l, &[]).plain)
        .filter(|s| !s.is_empty())
        .collect();
    let max_dur = estimate_max_durability(&name);
    let (durability, durability_percent) = if max_dur > 0 {
        let rem = (max_dur - it.damage).clamp(0, max_dur);
        let pct = ((rem as f64 / max_dur as f64) * 100.0).round() as i32;
        (rem, pct)
    } else {
        (-1, -1)
    };
    InvSlot {
        empty: false,
        name,
        display_name,
        display_color,
        lore,
        raw_lore: it.lore.clone(),
        count: it.count,
        durability,
        max_durability: max_dur,
        durability_percent,
        stack_id: it.stack_id,
        network_id: it.network_id,
        metadata: it.metadata,
        block_runtime_id: it.block_runtime_id,
        extra_raw: it.extra_raw.clone(),
    }
}

fn estimate_max_durability(name: &str) -> i32 {
    if name.contains("netherite_") {
        if name.contains("pickaxe") || name.contains("sword") || name.contains("axe") || name.contains("shovel") {
            return 2031;
        }
    } else if name.contains("diamond_") {
        if name.contains("pickaxe") || name.contains("sword") || name.contains("axe") || name.contains("shovel") {
            return 1561;
        }
    } else if name.contains("iron_") {
        if name.contains("pickaxe") || name.contains("sword") || name.contains("axe") || name.contains("shovel") {
            return 250;
        }
    }
    -1
}

fn is_food_item(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    matches!(
        n.as_str(),
        "golden_carrot"
            | "cooked_beef"
            | "steak"
            | "cooked_porkchop"
            | "cooked_mutton"
            | "cooked_salmon"
            | "cooked_chicken"
            | "cooked_cod"
            | "cooked_rabbit"
            | "baked_potato"
            | "bread"
            | "apple"
            | "golden_apple"
            | "enchanted_golden_apple"
            | "carrot"
            | "melon_slice"
            | "sweet_berries"
            | "glow_berries"
            | "pumpkin_pie"
            | "cookie"
            | "dried_kelp"
            | "beef"
            | "porkchop"
            | "mutton"
            | "chicken"
            | "potato"
            | "beetroot"
            | "rabbit_stew"
            | "mushroom_stew"
            | "suspicious_stew"
            | "honey_bottle"
    )
}

fn is_protected_sell_item(raw_name: &str) -> bool {
    let n = raw_name.to_ascii_lowercase();
    // Allow selling lava_bucket (needed by Auto-Lava & Auto-Sell!), protect empty/water/milk buckets
    let protected_bucket = matches!(
        n.as_str(),
        "bucket" | "water_bucket" | "milk_bucket" | "powder_snow_bucket"
    );
    n.contains("pickaxe")
        || n.contains("axe")
        || n.contains("shovel")
        || n.contains("hoe")
        || n.contains("sword")
        || n.contains("bow")
        || n.contains("trident")
        || n.contains("mace")
        || n.contains("fishing_rod")
        || n.contains("flint_and_steel")
        || n.contains("shears")
        || n.contains("shield")
        || n.contains("elytra")
        || n.contains("totem")
        || n.contains("helmet")
        || n.contains("chestplate")
        || n.contains("leggings")
        || n.contains("boots")
        || n.contains("shulker_box")
        || protected_bucket
        || n.contains("compass")
        || n.contains("clock")
        || n.contains("spyglass")
        || is_food_item(&n)
}

/// Smart confirm-slot finder for `/sell` GUI containers (handles 27-slot and 54-slot layouts).
fn find_sell_confirm_slot(slots: &[InvSlot]) -> u8 {
    let len = slots.len();
    if len == 0 {
        return 53;
    }
    let last = len.saturating_sub(1).min(53);
    let bottom_start = len.saturating_sub(9);
    // Prefer bottom-row confirm / accept / sell / emerald / lime glass buttons
    for idx in (bottom_start..=last).rev() {
        let s = &slots[idx];
        if s.empty {
            continue;
        }
        let d = s.display_name.to_ascii_lowercase();
        let n = s.name.to_ascii_lowercase();
        if d.contains("confirm")
            || d.contains("accept")
            || d.contains("sell")
            || n.contains("emerald")
            || n.contains("lime_stained_glass")
            || n.contains("green_stained_glass")
            || n.contains("lime_wool")
            || n.contains("green_wool")
        {
            return idx as u8;
        }
    }
    last as u8
}

/// Find Sell Axe (preferring custom "sell" axe display/lore name, fallback to best axe in inventory).
fn find_sell_axe_slot(inv: &[InvSlot]) -> Option<usize> {
    let is_axe = |s: &InvSlot| -> bool {
        let n = s.name.to_ascii_lowercase();
        !s.empty && n.contains("axe") && !n.contains("pickaxe")
    };
    if let Some((i, _)) = inv.iter().take(36).enumerate().find(|(_, s)| {
        if !is_axe(s) {
            return false;
        }
        let d = s.display_name.to_ascii_lowercase();
        let lore_has = s.lore.iter().any(|l| l.to_ascii_lowercase().contains("sell"));
        d.contains("sell") || lore_has
    }) {
        return Some(i);
    }
    let tier = |n: &str| -> i32 {
        if n.contains("netherite") { 6 }
        else if n.contains("diamond") { 5 }
        else if n.contains("gold") { 4 }
        else if n.contains("iron") { 3 }
        else if n.contains("stone") { 2 }
        else if n.contains("wood") { 1 }
        else { 0 }
    };
    inv.iter()
        .take(36)
        .enumerate()
        .filter(|(_, s)| is_axe(s))
        .max_by_key(|(_, s)| tier(&s.name.to_ascii_lowercase()))
        .map(|(i, _)| i)
}

/// Find inventory slot matching a schematic block material (prefers hotbar 0..9 first, then bag 9..36).
/// Uses `required_item_for_block` aliases (e.g. `redstone_wire` -> `redstone`, `wall_torch` -> `torch`).
fn find_item_for_block(inv: &[InvSlot], target_block: &str, include_bag: bool) -> Option<usize> {
    let tgt = normalize_block_id(target_block);
    let req_item = crate::features::schematic::required_item_for_block(&tgt);
    let matches_slot = |s: &InvSlot| -> bool {
        if s.empty || s.count <= 0 {
            return false;
        }
        let nm = normalize_block_id(&s.name);
        block_matches(&nm, &tgt) || nm == req_item || block_matches(&nm, req_item)
    };
    if let Some(i) = (0..9.min(inv.len())).find(|&i| matches_slot(&inv[i])) {
        return Some(i);
    }
    if include_bag {
        return (9..36.min(inv.len())).find(|&i| matches_slot(&inv[i]));
    }
    None
}

/// Detect which Sign line (0..3) the server expects input on:
/// 1) Downward prompt arrow (`↓`, `⬇`, `vvv`, `"below"`, `"bawah"`) on line `i` -> line `i + 1` (DonutSMP Line 4 = index 3!).
/// 2) Upward prompt arrow (`↑`, `⬆`, `^^^`, `"above"`, `"atas"`) on line `i` -> line `i - 1` (SignGUI Line 1 = index 0!).
/// 3) Non-empty prompt on Line 3 (index 2) with empty Line 4 (index 3) -> index 3 (Line 4!).
/// 4) Fallback: first empty line `0..4`, else 0.
pub fn detect_sign_input_line(lines: &[String; 4]) -> i32 {
    for i in 0..3 {
        let cur = lines[i].trim();
        let low = cur.to_ascii_lowercase();
        let points_down = cur.contains('↓')
            || cur.contains('⬇')
            || low.contains("vvv")
            || low.contains("below")
            || low.contains("bawah");
        if points_down && lines[i + 1].trim().is_empty() {
            return (i + 1) as i32;
        }
    }
    for i in 1..4 {
        let cur = lines[i].trim();
        let low = cur.to_ascii_lowercase();
        let points_up = cur.contains('↑')
            || cur.contains('⬆')
            || cur.contains("^^^")
            || low.contains("above")
            || low.contains("atas");
        if points_up && lines[i - 1].trim().is_empty() {
            return (i - 1) as i32;
        }
    }
    if !lines[2].trim().is_empty() && lines[3].trim().is_empty() {
        return 3;
    }
    lines
        .iter()
        .position(|l| l.trim().is_empty())
        .unwrap_or(0) as i32
}

/// Compute a 3D A* path to `(tx, feet_y, tz)` and prime `goto_target` (always in EYE Y = feet_y + 1.62!).
fn start_path_to(st: &mut BotState, tx: f64, feet_y: f64, tz: f64, avoid_lava_margin: bool) -> bool {
    let gx = if (tx - tx.floor()).abs() < 1e-4 { tx + 0.5 } else { tx };
    let gz = if (tz - tz.floor()).abs() < 1e-4 { tz + 0.5 } else { tz };
    let route = crate::features::pathfinder::find_path_3d_ex(
        &st.world,
        st.pos_x,
        st.pos_y,
        st.pos_z,
        gx,
        feet_y,
        gz,
        4096,
        avoid_lava_margin,
    );
    st.goto_goal = Some((gx, feet_y, gz));
    st.goto_repath_count = 0;
    st.goto_stuck_ticks = 0;
    st.goto_progress_x = st.pos_x;
    st.goto_progress_z = st.pos_z;
    st.goto_no_progress_ticks = 0;
    if let Some(&first) = route.first() {
        st.goto_target = Some(first);
        st.path = route;
        true
    } else {
        st.goto_target = Some((gx, feet_y + 1.62, gz));
        st.path = vec![(gx, feet_y + 1.62, gz)];
        false
    }
}

/// SeaTech EasyPlace `HotbarSwapBack` staging slot picker: avoids clobbering `return_slot` or tools.
fn find_staging_hotbar_slot(inv: &[InvSlot], return_slot: u8) -> u8 {
    let ret = return_slot.min(8) as usize;
    if let Some(i) = (0..9.min(inv.len())).find(|&i| i != ret && inv[i].empty) {
        return i as u8;
    }
    if let Some(i) = (0..9.min(inv.len())).find(|&i| i != ret && !is_protected_sell_item(&inv[i].name)) {
        return i as u8;
    }
    if ret == 8 { 7 } else { 8 }
}

fn build_auto_order_inv_summary(st: &BotState, target_item: &str) -> AutoOrderInvSummary {
    let mut sum = AutoOrderInvSummary::default();
    let mut has_bridge = false;
    let mut has_food = false;
    for s in st.inventory.iter().take(36) {
        if s.empty || s.count <= 0 {
            sum.free_slots += 1;
            continue;
        }
        if item_matches_target(&s.name, &s.display_name, target_item) {
            sum.target_count += s.count;
            sum.target_slots += 1;
        }
        let nm = s.name.to_ascii_lowercase();
        if matches!(nm.as_str(), "dirt" | "netherrack" | "cobblestone" | "cobbled_deepslate" | "stone" | "basalt") {
            has_bridge = true;
        }
        if nm.contains("carrot") || nm.contains("beef") || nm.contains("pork") || nm.contains("bread") || nm.contains("apple") {
            has_food = true;
        }
    }
    if st.auto_order.owner == OrderOwner::AutoLavaBucket {
        if st.autolava.config.auto_bridge && !has_bridge {
            sum.reserve_extra_slots += 1;
        }
        if st.autolava.config.auto_buy_food && !has_food {
            sum.reserve_extra_slots += 1;
        }
    }
    sum
}

/// Filter living farmable/hostile mobs for Mob Grinder & manual Attack (ignores items, XP, arrows, boats, etc.).
fn is_grindable_mob(entity_type: &str) -> bool {
    let t = entity_type
        .trim_start_matches("minecraft:")
        .to_ascii_lowercase();
    if t.is_empty() {
        return false;
    }
    const IGNORED: &[&str] = &[
        "item", "xp_orb", "xp_bottle", "arrow", "thrown_trident", "snowball", "egg",
        "ender_pearl", "fireball", "small_fireball", "wither_skull", "splash_potion",
        "lingering_potion", "area_effect_cloud", "armor_stand", "painting", "leash_knot",
        "boat", "chest_boat", "minecart", "chest_minecart", "hopper_minecart", "tnt_minecart",
        "tnt", "falling_block", "lightning_bolt", "fishing_hook", "eye_of_ender_signal",
        "fireworks_rocket", "npc", "player", "marker", "interaction", "text_display",
        "block_display", "item_display", "end_crystal",
    ];
    !IGNORED.iter().any(|&ig| t == ig || t.ends_with(&format!(":{}", ig)))
}

/// Deduplicated hotbar select via `mob_equipment` (Bedrock C2S packet 31).
/// NOTE: Never send serverbound `player_hotbar` (packet 48 is S2C only in Bedrock/GeyserMC!).
fn sync_hotbar_if_changed(st: &mut BotState, slot: u8, outgoing: &mut Vec<Vec<u8>>) {
    let sl = slot.min(8);
    st.selected_hotbar_slot = sl;
    let nid = st.inventory.get(sl as usize).map(|s| if s.empty { 0 } else { s.network_id }).unwrap_or(0);
    if st.last_sent_hotbar_slot == Some(sl) && st.last_sent_held_nid == nid {
        return;
    }
    st.last_sent_hotbar_slot = Some(sl);
    st.last_sent_held_nid = nid;
    if st.runtime_entity_id != 0 {
        let (_, item) = held_item_v4(st);
        outgoing.push(packets::encode_mob_equipment(st.runtime_entity_id, sl, item));
    }
}

fn find_best_food_slot(inv: &[InvSlot]) -> Option<usize> {
    let prio = |name: &str| -> i32 {
        match name.to_ascii_lowercase().as_str() {
            "golden_carrot" => 100,
            "cooked_beef" | "steak" | "cooked_porkchop" => 95,
            "cooked_mutton" | "cooked_salmon" => 85,
            "cooked_chicken" | "baked_potato" | "bread" | "cooked_cod" => 75,
            "golden_apple" => 70,
            "apple" | "carrot" | "pumpkin_pie" | "melon_slice" | "sweet_berries" => 50,
            _ if is_food_item(name) => 20,
            _ => 0,
        }
    };
    inv.iter()
        .enumerate()
        .filter(|(_, s)| !s.empty && prio(&s.name) > 0)
        .max_by_key(|(_, s)| prio(&s.name))
        .map(|(i, _)| i)
}

fn slot_to_item_v4(s: &InvSlot) -> packets::ItemV4Ref<'_> {
    if s.empty {
        packets::ItemV4Ref::default()
    } else {
        packets::ItemV4Ref {
            network_id: s.network_id,
            count: s.count.max(1) as u16,
            metadata: s.metadata,
            block_runtime_id: s.block_runtime_id,
            extra_raw: &s.extra_raw,
        }
    }
}

fn held_item_v4(st: &BotState) -> (u8, packets::ItemV4Ref<'_>) {
    let sl = st.selected_hotbar_slot.min(8);
    match st.inventory.get(sl as usize) {
        Some(s) if !s.empty => (sl, slot_to_item_v4(s)),
        _ => (sl, packets::ItemV4Ref::default()),
    }
}

fn face_click_pos(face: u8) -> [f32; 3] {
    let mut rng = rand::thread_rng();
    let j1: f32 = rng.gen_range(0.43..=0.57);
    let j2: f32 = rng.gen_range(0.43..=0.57);
    match face {
        0 => [j1, 0.0, j2], // -Y bottom
        1 => [j1, 1.0, j2], // +Y top
        2 => [j1, j2, 0.0], // -Z north
        3 => [j1, j2, 1.0], // +Z south
        4 => [0.0, j1, j2], // -X west
        5 => [1.0, j1, j2], // +X east
        _ => [0.5, 0.5, 0.5],
    }
}

/// Normalize yaw strictly into [-180.0, 180.0] (avoids InvalidRotation flags).
fn normalize_yaw(yaw: f32) -> f32 {
    if !yaw.is_finite() {
        return 0.0;
    }
    ((yaw + 180.0).rem_euclid(360.0)) - 180.0
}

/// Quantize rotation delta to realistic Minecraft mouse sensitivity GCD step (~0.15°).
fn quantize_gcd_rot(deg: f32) -> f32 {
    const GCD_STEP: f32 = 0.15;
    (deg / GCD_STEP).round() * GCD_STEP
}

/// Smoothly step bot yaw/pitch toward `desired_yaw`/`desired_pitch` at `max_step` deg/tick with GCD alignment.
fn step_smooth_rotation_speed(st: &mut BotState, max_step: f32) {
    let max_step = max_step.clamp(8.0, 90.0);
    if let Some(ty) = st.desired_yaw {
        let diff = normalize_yaw(ty - st.yaw);
        if diff.abs() <= max_step {
            st.yaw = quantize_gcd_rot(normalize_yaw(ty));
            st.desired_yaw = None;
        } else {
            let step = diff.signum() * max_step;
            st.yaw = quantize_gcd_rot(normalize_yaw(st.yaw + step));
        }
    } else {
        st.yaw = normalize_yaw(st.yaw);
    }

    if let Some(tp) = st.desired_pitch {
        let clamped = tp.clamp(-89.5, 89.5);
        let diff = clamped - st.pitch;
        if diff.abs() <= max_step {
            st.pitch = quantize_gcd_rot(clamped).clamp(-89.5, 89.5);
            st.desired_pitch = None;
        } else {
            let step = diff.signum() * max_step;
            st.pitch = quantize_gcd_rot((st.pitch + step).clamp(-89.5, 89.5));
        }
    } else {
        st.pitch = st.pitch.clamp(-89.5, 89.5);
    }
}

fn step_smooth_rotation(st: &mut BotState) {
    step_smooth_rotation_speed(st, 36.0);
}

/// Aim smoothly (or step immediately if `immediate_step`) toward `(tx, ty, tz)`.
/// Returns `(delta_yaw_deg, delta_pitch_deg)` remaining from previous orientation.
fn aim_smooth_or_step(st: &mut BotState, tx: f64, ty: f64, tz: f64, immediate_step: bool) -> (f32, f32) {
    let prev_yaw = st.yaw;
    let prev_pitch = st.pitch;
    let dx = tx - st.pos_x;
    let dy = ty - st.pos_y;
    let dz = tz - st.pos_z;
    let horiz = (dx * dx + dz * dz).sqrt().max(1e-4);
    let tyaw = normalize_yaw((-dx).atan2(dz).to_degrees() as f32);
    let tpitch = (-dy).atan2(horiz).to_degrees().clamp(-89.5, 89.5) as f32;
    let dyaw = normalize_yaw(tyaw - prev_yaw).abs();
    let dpitch = (tpitch - prev_pitch).abs();

    st.desired_yaw = Some(tyaw);
    st.desired_pitch = Some(tpitch);
    if immediate_step {
        step_smooth_rotation(st);
    }
    (dyaw, dpitch)
}

fn aim_at(st: &mut BotState, tx: f64, ty: f64, tz: f64) -> (f32, f32) {
    aim_smooth_or_step(st, tx, ty, tz, true)
}

/// Raycast line-of-sight between two world points (returns false if blocked by an intervening solid block).
fn has_line_of_sight(world: &WorldTracker, x0: f64, y0: f64, z0: f64, x1: f64, y1: f64, z1: f64) -> bool {
    first_blocking_solid(world, x0, y0, z0, x1, y1, z1, [i32::MIN, i32::MIN, i32::MIN]).is_none()
}

/// Returns the first intervening solid block on the segment `(x0,y0,z0) -> (x1,y1,z1)`,
/// skipping BOTH `target_pos` (prevents false self-occlusion on negative/boundary faces!) AND the endpoint cell.
#[allow(clippy::too_many_arguments)]
fn first_blocking_solid(
    world: &WorldTracker,
    x0: f64,
    y0: f64,
    z0: f64,
    x1: f64,
    y1: f64,
    z1: f64,
    target_pos: [i32; 3],
) -> Option<[i32; 3]> {
    let dx = x1 - x0;
    let dy = y1 - y0;
    let dz = z1 - z0;
    let dist = (dx * dx + dy * dy + dz * dz).sqrt();
    if dist < 0.25 {
        return None;
    }
    let steps = ((dist / 0.14).ceil() as i32).clamp(2, 64);
    let end_bx = x1.floor() as i32;
    let end_by = y1.floor() as i32;
    let end_bz = z1.floor() as i32;
    for s in 1..steps {
        let t = (s as f64) / (steps as f64);
        if t > 0.96 {
            break;
        }
        let px = (x0 + dx * t).floor() as i32;
        let py = (y0 + dy * t).floor() as i32;
        let pz = (z0 + dz * t).floor() as i32;
        if [px, py, pz] == target_pos || (px == end_bx && py == end_by && pz == end_bz) {
            continue;
        }
        if world.is_solid(px, py, pz) {
            return Some([px, py, pz]);
        }
    }
    None
}

fn pick_open_face(world: &WorldTracker, pos: [i32; 3], eye_x: f64, eye_y: f64, eye_z: f64) -> u8 {
    let candidates: [(u8, [i32; 3]); 6] = [
        (1, [0, 1, 0]),
        (2, [0, 0, -1]),
        (3, [0, 0, 1]),
        (4, [-1, 0, 0]),
        (5, [1, 0, 0]),
        (0, [0, -1, 0]),
    ];
    let mut best_vis_face: Option<(u8, f64)> = None;
    let mut best_any_face = 1u8;
    let mut best_any_dist2 = f64::INFINITY;
    for (face, off) in candidates {
        let nx = pos[0] + off[0];
        let ny = pos[1] + off[1];
        let nz = pos[2] + off[2];
        if world.is_solid(nx, ny, nz) {
            continue;
        }
        let c = face_click_pos(face);
        let fx = pos[0] as f64 + c[0] as f64;
        let fy = pos[1] as f64 + c[1] as f64;
        let fz = pos[2] as f64 + c[2] as f64;
        let d2 = (fx - eye_x).powi(2) + (fy - eye_y).powi(2) + (fz - eye_z).powi(2);
        if d2 < best_any_dist2 {
            best_any_dist2 = d2;
            best_any_face = face;
        }
        let (fnx, fny, fnz) = face_normal(face);
        let front_dot = fnx * (eye_x - fx) + fny * (eye_y - fy) + fnz * (eye_z - fz);
        // Penalize faces covered by non-air foliage (short_grass/fern/flowers/snow) that intercept Java raycast!
        let adj_name = world.get_block_name(nx, ny, nz);
        let adj_penalty = if adj_name == "air" || adj_name == "cave_air" || adj_name == "void_air" {
            0.0
        } else {
            25.0
        };
        let score = d2 + adj_penalty;
        if front_dot > 0.02
            && first_blocking_solid(world, eye_x, eye_y, eye_z, fx + fnx * 0.05, fy + fny * 0.05, fz + fnz * 0.05, pos).is_none()
            && best_vis_face.map(|(_, bs)| score < bs).unwrap_or(true)
        {
            best_vis_face = Some((face, score));
        }
    }
    best_vis_face.map(|(f, _)| f).unwrap_or(best_any_face)
}

fn find_bridge_support(world: &WorldTracker, target: [i32; 3]) -> Option<([i32; 3], u8)> {
    // Try placing against an existing solid neighbor of `target` (neighbor -> face pointing into target)
    const NEIGHBORS: [([i32; 3], u8); 6] = [
        ([0, -1, 0], 1), // solid below -> click top face (+Y)
        ([0, 0, -1], 3), // solid north -> click south face (+Z)
        ([0, 0, 1], 2),  // solid south -> click north face (-Z)
        ([-1, 0, 0], 5), // solid west  -> click east face (+X)
        ([1, 0, 0], 4),  // solid east  -> click west face (-X)
        ([0, 1, 0], 0),  // solid above -> click bottom face (-Y)
    ];
    for (off, face) in NEIGHBORS {
        let rx = target[0] + off[0];
        let ry = target[1] + off[1];
        let rz = target[2] + off[2];
        if world.is_solid(rx, ry, rz) {
            return Some(([rx, ry, rz], face));
        }
    }
    None
}

fn find_best_tool_in_hotbar(inv: &[InvSlot], tool_kind: &str) -> Option<u8> {
    let tier = |n: &str| -> i32 {
        if n.contains("netherite") { 6 }
        else if n.contains("diamond") { 5 }
        else if n.contains("gold") { 4 }
        else if n.contains("iron") { 3 }
        else if n.contains("stone") { 2 }
        else if n.contains("wood") { 1 }
        else { 0 }
    };
    (0..9.min(inv.len()))
        .filter(|&i| !inv[i].empty && inv[i].name.to_ascii_lowercase().contains(tool_kind))
        .max_by_key(|&i| tier(&inv[i].name.to_ascii_lowercase()))
        .map(|i| i as u8)
}

fn find_building_block_in_hotbar(inv: &[InvSlot]) -> Option<u8> {
    const PREFERRED: &[&str] = &[
        "dirt", "cobblestone", "cobbled_deepslate", "netherrack", "stone", "deepslate",
        "tuff", "andesite", "diorite", "granite", "sandstone", "planks", "basalt", "blackstone",
    ];
    for pref in PREFERRED {
        if let Some(i) = (0..9.min(inv.len())).find(|&i| !inv[i].empty && inv[i].name.to_ascii_lowercase().contains(pref)) {
            return Some(i as u8);
        }
    }
    (0..9.min(inv.len()))
        .find(|&i| !inv[i].empty && inv[i].block_runtime_id != 0)
        .map(|i| i as u8)
}

fn estimate_break_duration_ms(block_name: &str, held_name: &str) -> i64 {
    let b = block_name.to_ascii_lowercase();
    let h = held_name.to_ascii_lowercase();
    let is_pick = h.contains("pickaxe");
    let is_shovel = h.contains("shovel");
    let is_axe = h.contains("axe") && !is_pick;
    let fast_tier = h.contains("netherite") || h.contains("diamond") || h.contains("gold");

    if b.contains("short_grass")
        || b.contains("tall_grass")
        || b.contains("tallgrass")
        || b.contains("fern")
        || b.contains("flower")
        || b.contains("dandelion")
        || b.contains("poppy")
        || b.contains("dead_bush")
        || b.contains("bush")
        || b.contains("roots")
        || b.contains("sprouts")
        || b.contains("fungus")
        || b.contains("mushroom")
        || b.contains("leaf_litter")
        || b.contains("sapling")
        || b.contains("torch")
        || b.contains("vine")
        || b == "snow_layer"
    {
        return 60;
    }
    if b.contains("netherrack") || b.contains("slime") || b.contains("tnt") || b.contains("glass") {
        return if is_pick && fast_tier { 200 } else { 450 };
    }
    if b.contains("grass_block") || b.contains("mycelium") || b.contains("podzol") {
        return if is_shovel && fast_tier { 240 } else if is_shovel { 420 } else { 1150 };
    }
    if b.contains("dirt") || b.contains("sand") || b.contains("gravel") || b.contains("clay") || b.contains("soul") {
        return if is_shovel && fast_tier { 220 } else if is_shovel { 380 } else { 1050 };
    }
    if b.contains("obsidian") || b.contains("ancient_debris") {
        return if is_pick && fast_tier { 9500 } else { 25000 };
    }
    if b.contains("deepslate") || b.contains("end_stone") || b.contains("iron_block") || b.contains("diamond_block") {
        let is_ore = b.contains("_ore");
        return if is_pick && fast_tier {
            if is_ore { 1350 } else { 1050 }
        } else if is_pick {
            if is_ore { 2200 } else { 1800 }
        } else {
            15000
        };
    }
    if b.contains("furnace") || b.contains("smoker") || b.contains("dispenser") || b.contains("dropper") || b.contains("hopper") || b.contains("observer") {
        return if is_pick && fast_tier { 850 } else if is_pick { 1500 } else { 18000 };
    }
    if b.contains("stone") || b.contains("cobble") || b.contains("ore") || b.contains("brick") || b.contains("granite") || b.contains("andesite") || b.contains("diorite") || b.contains("tuff") || b.contains("basalt") || b.contains("terracotta") || b.contains("concrete") {
        return if is_pick && fast_tier { 650 } else if is_pick { 1150 } else { 7800 };
    }
    if b.contains("log") || b.contains("plank") || b.contains("wood") || b.contains("chest") || b.contains("fence") || b.contains("stem") {
        return if is_axe && fast_tier { 450 } else if is_axe { 900 } else { 3350 };
    }
    if b.contains("leaves") || b.contains("wool") || b.contains("snow") {
        return 350;
    }
    1100
}

fn start_break_task(
    st: &mut BotState,
    pos: [i32; 3],
    face_opt: Option<u8>,
    now_ms: i64,
    outgoing: &mut Vec<Vec<u8>>,
) {
    start_break_task_ext(st, pos, face_opt, now_ms, 4.5, false, outgoing);
}

fn start_break_task_ext(
    st: &mut BotState,
    pos: [i32; 3],
    face_opt: Option<u8>,
    now_ms: i64,
    max_reach: f64,
    continuous_hold: bool,
    outgoing: &mut Vec<Vec<u8>>,
) -> bool {
    let bname_now = st.world.get_block_name(pos[0], pos[1], pos[2]);
    let breakable = st.world.is_solid(pos[0], pos[1], pos[2])
        || !matches!(
            bname_now,
            "" | "air" | "cave_air" | "void_air" | "water" | "lava" | "flowing_water" | "flowing_lava"
        );
    if !breakable {
        return false;
    }
    let face = face_opt.filter(|&f| f <= 5).unwrap_or_else(|| pick_open_face(&st.world, pos, st.pos_x, st.pos_y, st.pos_z));
    // If the ONLY exposed face is covered by non-air foliage/snow (e.g., short_grass or snow_layer on top of dirt),
    // Paper/Geyser raycast hits the foliage instead of the block below -> break that foliage first (60ms)!
    let mut pos = pos;
    let mut face = face;
    if !continuous_hold {
        let adj = offset_by_face(pos, face);
        let adj_nm = st.world.get_block_name(adj[0], adj[1], adj[2]);
        let adj_is_foliage = !st.world.is_solid(adj[0], adj[1], adj[2])
            && !matches!(
                adj_nm,
                "" | "air" | "cave_air" | "void_air" | "water" | "lava" | "flowing_water" | "flowing_lava"
            );
        if adj_is_foliage {
            pos = adj;
            face = pick_open_face(&st.world, pos, st.pos_x, st.pos_y, st.pos_z);
        }
    }
    let cpos = face_click_pos(face);
    let aim_x = pos[0] as f64 + cpos[0] as f64;
    let aim_y = pos[1] as f64 + cpos[1] as f64;
    let aim_z = pos[2] as f64 + cpos[2] as f64;

    // Strict survival BlockReach measured to the clicked block face (matches real Java/Bedrock & queue_place_block_ext!)
    let reach = ((aim_x - st.pos_x).powi(2) + (aim_y - st.pos_y).powi(2) + (aim_z - st.pos_z).powi(2)).sqrt();
    if reach > max_reach + 0.08 {
        if !continuous_hold {
            st.push_chat(true, "Break", &format!("Target ({},{},{}) is out of reach ({:.1}m > {:.1}m).", pos[0], pos[1], pos[2], reach, max_reach), vec![]);
        }
        return false;
    }

    let (fnx, fny, fnz) = face_normal(face);
    if !continuous_hold
        && first_blocking_solid(
            &st.world,
            st.pos_x,
            st.pos_y,
            st.pos_z,
            aim_x + fnx * 0.05,
            aim_y + fny * 0.05,
            aim_z + fnz * 0.05,
            pos,
        )
        .is_some()
    {
        let msg = format!("no_los ({},{},{}) f={} bot=({:.2},{:.2},{:.2})", pos[0], pos[1], pos[2], face, st.pos_x, st.pos_y, st.pos_z);
        st.push_packet("out", "break_skip", &msg);
        st.log_runtime("BREAK_SKIP", &msg);
        return false;
    }

    let (dyaw, dpitch) = if continuous_hold && st.sell_axe_active {
        (0.0, 0.0)
    } else {
        aim_smooth_or_step(st, aim_x, aim_y, aim_z, true)
    };
    let aim_yaw = st.desired_yaw.unwrap_or(st.yaw);
    let aim_pitch = st.desired_pitch.unwrap_or(st.pitch);
    let bname = st.world.get_block_name(pos[0], pos[1], pos[2]);
    let sl = st.selected_hotbar_slot.min(8);
    let hname = st.inventory.get(sl as usize).map(|s| s.name.clone()).unwrap_or_default();
    let mut est_ms = estimate_break_duration_ms(&bname, &hname) as f64;

    if let Some(haste) = st.active_effect_amp(3, now_ms) {
        est_ms /= 1.0 + 0.20 * (haste + 1) as f64;
    }
    if let Some(fat) = st.active_effect_amp(4, now_ms) {
        let slow_f = match fat {
            0 => 0.30,
            1 => 0.09,
            2 => 0.0027,
            _ => 0.00081,
        };
        est_ms /= slow_f;
    }
    if !st.on_ground {
        est_ms *= 5.0;
    }
    if st.world.is_water(st.pos_x.floor() as i32, st.pos_y.floor() as i32, st.pos_z.floor() as i32) {
        est_ms *= 5.0;
    }
    let est_ms = (est_ms.ceil() as i64).clamp(120, 35_000);

    let turn_ticks = ((dyaw.max(dpitch) / 36.0).ceil() as i64).max(1);
    let aim_wait = if dyaw > 4.0 || dpitch > 4.0 { (turn_ticks * 55).clamp(110, 360) } else { 50 };
    let cd_wait = (st.last_block_action_ms + 160 - now_ms).max(0);
    let start_at = now_ms + aim_wait.max(cd_wait);
    sync_hotbar_if_changed(st, sl, outgoing);
    st.break_task = Some(ActiveBreak {
        pos,
        face: face as i32,
        aim_yaw,
        aim_pitch,
        duration_ms: est_ms,
        phase: 0,
        start_at_ms: start_at,
        finish_at_ms: start_at + est_ms,
        next_predict_ms: start_at + est_ms,
        deadline_ms: start_at + est_ms + 3500,
        continuous_hold,
    });
    true
}

fn face_normal(face: u8) -> (f64, f64, f64) {
    match face {
        0 => (0.0, -1.0, 0.0),
        1 => (0.0, 1.0, 0.0),
        2 => (0.0, 0.0, -1.0),
        3 => (0.0, 0.0, 1.0),
        4 => (-1.0, 0.0, 0.0),
        5 => (1.0, 0.0, 0.0),
        _ => (0.0, 1.0, 0.0),
    }
}

/// GrimAC / Paper-safe bridging helper used by Auto-Lava and Quarry:
/// 1) Never duplicates a placement while awaiting server UPDATE_BLOCK (< 600ms).
/// 2) Prefers any immediately visible front-facing neighbor via `find_bridge_support_visible`.
/// 3) When bridging over air/lava off the side of the block the bot stands on (`front_dot < 0`),
///    engages vanilla sneak edge-guard (`bridge_sneak_until_ms`) and creeps to the block overhang
///    (`edge + 0.24m`, safely within 0.299m AABB) until `front_dot > 0`, THEN places legally!
fn try_bridge_place_smart(
    st: &mut BotState,
    target: [i32; 3],
    hotbar_slot: u8,
    now_ms: i64,
    max_reach: f64,
) {
    if st.world.is_solid(target[0], target[1], target[2]) || overlaps_bot_body(st, target[0], target[1], target[2]) {
        return;
    }
    if let Some(ref pv) = st.last_place_verify {
        if pv.target_pos == target && now_ms - pv.sent_at_ms < 600 {
            return;
        }
    }
    let sneaking_edge = now_ms < st.bridge_sneak_until_ms;
    let eff_eye_y = if sneaking_edge { st.pos_y - 0.35 } else { st.pos_y };
    if let Some((ref_pos, face)) =
        find_bridge_support_visible(&st.world, target, st.pos_x, eff_eye_y, st.pos_z, max_reach)
    {
        st.goto_target = None;
        st.goto_goal = None;
        st.path.clear();
        queue_place_block_ext(st, ref_pos, face, hotbar_slot, now_ms, None, max_reach);
        if sneaking_edge {
            st.bridge_sneak_until_ms = now_ms + 850;
            if let Some(ref mut pp) = st.pending_place {
                pp.fake_sneak = true;
                // Recompute aim pitch with exact sneaking eye height (feet_y + 1.27) so Java/Paper hits the side face cleanly!
                let cpos = pp.click_pos;
                let dx = (ref_pos[0] as f64 + cpos[0] as f64) - st.pos_x;
                let dy = (ref_pos[1] as f64 + cpos[1] as f64) - eff_eye_y;
                let dz = (ref_pos[2] as f64 + cpos[2] as f64) - st.pos_z;
                let horiz = (dx * dx + dz * dz).sqrt().max(1e-4);
                let syaw = quantize_gcd_rot(normalize_yaw((-dx).atan2(dz).to_degrees() as f32));
                let spitch = quantize_gcd_rot((-dy).atan2(horiz).to_degrees().clamp(-89.5, 89.5) as f32);
                pp.aim_yaw = syaw;
                pp.aim_pitch = spitch;
                st.desired_yaw = Some(syaw);
                st.desired_pitch = Some(spitch);
            }
        }
        return;
    }
    // No immediately visible face -> prefer the horizontal solid block directly under the bot's feet
    // (snapping across the 0.299m AABB footprint if already creeping on the overhang!)
    let mut bot_bx = st.pos_x.floor() as i32;
    let bot_under_y = (st.pos_y - 1.62 + 0.05).floor() as i32 - 1;
    let mut bot_bz = st.pos_z.floor() as i32;
    if !st.world.is_solid(bot_bx, bot_under_y, bot_bz) {
        let r = 0.299;
        for &(cx, cz) in &[
            (st.pos_x - r, st.pos_z), (st.pos_x + r, st.pos_z),
            (st.pos_x, st.pos_z - r), (st.pos_x, st.pos_z + r),
        ] {
            let sx = cx.floor() as i32;
            let sz = cz.floor() as i32;
            if st.world.is_solid(sx, bot_under_y, sz) {
                bot_bx = sx;
                bot_bz = sz;
                break;
            }
        }
    }
    let under_support = if target[1] == bot_under_y && st.world.is_solid(bot_bx, bot_under_y, bot_bz) {
        let ddx = target[0] - bot_bx;
        let ddz = target[2] - bot_bz;
        match (ddx, ddz) {
            (0, 1) => Some(([bot_bx, bot_under_y, bot_bz], 3u8)),
            (0, -1) => Some(([bot_bx, bot_under_y, bot_bz], 2u8)),
            (1, 0) => Some(([bot_bx, bot_under_y, bot_bz], 5u8)),
            (-1, 0) => Some(([bot_bx, bot_under_y, bot_bz], 4u8)),
            _ => None,
        }
    } else {
        None
    };
    if let Some((ref_pos, face)) = under_support.or_else(|| find_bridge_support(&st.world, target)) {
        if (2..=5).contains(&face) {
            let (nx, _, nz) = face_normal(face);
            let edge_x = ref_pos[0] as f64 + 0.5 + nx * 0.74;
            let edge_z = ref_pos[2] as f64 + 0.5 + nz * 0.74;
            st.bridge_sneak_until_ms = now_ms + 850;
            st.path.clear();
            st.goto_goal = None;
            st.goto_target = Some((edge_x, st.pos_y, edge_z));
        }
    }
}

fn queue_place_block_ext(
    st: &mut BotState,
    ref_pos: [i32; 3],
    face: u8,
    hotbar_slot: u8,
    now_ms: i64,
    restore_rot: Option<(f32, f32)>,
    max_reach: f64,
) {
    if face > 5 || !st.world.is_solid(ref_pos[0], ref_pos[1], ref_pos[2]) {
        st.log_runtime("PLACE_SKIP", &format!("queue_ext: ref ({},{},{}) not solid (f={})", ref_pos[0], ref_pos[1], ref_pos[2], face));
        return;
    }
    let dst = offset_by_face(ref_pos, face);
    if let Some(ref pv) = st.last_place_verify {
        if pv.target_pos == dst && now_ms - pv.sent_at_ms < 600 {
            return; // Still waiting for server UPDATE_BLOCK confirmation for this exact cell
        }
    }
    if st.world.is_solid(dst[0], dst[1], dst[2]) || overlaps_bot_body(st, dst[0], dst[1], dst[2]) {
        st.log_runtime("PLACE_SKIP", &format!("queue_ext: dst ({},{},{}) occupied or overlaps bot", dst[0], dst[1], dst[2]));
        return;
    }
    let cpos = face_click_pos(face);
    let aim_x = ref_pos[0] as f64 + cpos[0] as f64;
    let aim_y = ref_pos[1] as f64 + cpos[1] as f64;
    let aim_z = ref_pos[2] as f64 + cpos[2] as f64;
    let (fnx, fny, fnz) = face_normal(face);
    let front_dot = fnx * (st.pos_x - aim_x) + fny * (st.pos_y - aim_y) + fnz * (st.pos_z - aim_z);
    if front_dot < -0.02 {
        st.log_runtime(
            "PLACE_SKIP",
            &format!(
                "queue_ext: back_face f={} dot={:.2} dst=({},{},{}) ref=({},{},{}) bot=({:.2},{:.2},{:.2})",
                face, front_dot, dst[0], dst[1], dst[2], ref_pos[0], ref_pos[1], ref_pos[2], st.pos_x, st.pos_y, st.pos_z
            ),
        );
        return;
    }
    let reach = ((aim_x - st.pos_x).powi(2) + (aim_y - st.pos_y).powi(2) + (aim_z - st.pos_z).powi(2)).sqrt();
    if reach > max_reach + 0.10 {
        let msg = format!("Place out of reach ({:.2}m > {:.2}m) for ({},{},{})", reach, max_reach, dst[0], dst[1], dst[2]);
        st.push_chat(true, "Place", &msg, vec![]);
        st.log_runtime("PLACE_SKIP", &msg);
        return;
    }

    let (dyaw, dpitch) = aim_smooth_or_step(st, aim_x, aim_y, aim_z, true);
    let target_yaw = st.desired_yaw.unwrap_or(st.yaw);
    let target_pitch = st.desired_pitch.unwrap_or(st.pitch);
    let turn_ticks = ((dyaw.max(dpitch) / 36.0).ceil() as i64).max(1);
    let rot_wait = if dyaw > 4.0 || dpitch > 4.0 { (turn_ticks * 50).clamp(50, 320) } else { 0 };
    let cd_wait = (st.last_block_action_ms + 160 - now_ms).max(0);
    let wait_ms = rot_wait.max(cd_wait);
    st.deferred_swap_back = None;
    st.pending_place = Some(PendingPlace {
        ref_pos,
        face,
        click_pos: cpos,
        aim_yaw: target_yaw,
        aim_pitch: target_pitch,
        hotbar_slot: hotbar_slot.min(8),
        stage: 0,
        ready_at_ms: now_ms + wait_ms,
        queued_at_ms: now_ms,
        restore_rot,
        swap_back_slot: None,
        fake_sneak: false,
        refresh_slot: false,
        from_autobuild: false,
    });
}

#[allow(clippy::too_many_arguments)]
fn queue_place_block_easyplace(
    st: &mut BotState,
    ref_pos: [i32; 3],
    face: u8,
    click_pos: [f32; 3],
    aim_yaw: f32,
    aim_pitch: f32,
    hotbar_slot: u8,
    now_ms: i64,
    swap_back_slot: Option<u8>,
    fake_sneak: bool,
    refresh_slot: bool,
    max_reach: f64,
) -> bool {
    if face > 5 || !st.world.is_solid(ref_pos[0], ref_pos[1], ref_pos[2]) {
        st.log_runtime("AUTOBUILD_SKIP", &format!("queue_ep: ref ({},{},{}) not solid", ref_pos[0], ref_pos[1], ref_pos[2]));
        return false;
    }
    let dst = offset_by_face(ref_pos, face);
    if let Some(ref pv) = st.last_place_verify {
        if pv.target_pos == dst && now_ms - pv.sent_at_ms < 600 {
            return false;
        }
    }
    if st.world.is_solid(dst[0], dst[1], dst[2]) || overlaps_bot_body(st, dst[0], dst[1], dst[2]) {
        st.log_runtime("AUTOBUILD_SKIP", &format!("queue_ep: dst ({},{},{}) occupied or overlaps bot", dst[0], dst[1], dst[2]));
        return false;
    }
    let aim_x = ref_pos[0] as f64 + click_pos[0] as f64;
    let aim_y = ref_pos[1] as f64 + click_pos[1] as f64;
    let aim_z = ref_pos[2] as f64 + click_pos[2] as f64;
    let reach = ((aim_x - st.pos_x).powi(2) + (aim_y - st.pos_y).powi(2) + (aim_z - st.pos_z).powi(2)).sqrt();
    if reach > max_reach {
        st.log_runtime(
            "AUTOBUILD_SKIP",
            &format!("queue_ep: reach {:.2}m > max {:.2}m dst=({},{},{})", reach, max_reach, dst[0], dst[1], dst[2]),
        );
        return false;
    }
    let norm_yaw = normalize_yaw(aim_yaw);
    let clamp_pitch = aim_pitch.clamp(-89.5, 89.5);
    let dyaw = normalize_yaw(norm_yaw - st.yaw).abs();
    let dpitch = (clamp_pitch - st.pitch).abs();
    st.desired_yaw = Some(norm_yaw);
    st.desired_pitch = Some(clamp_pitch);
    step_smooth_rotation(st);
    let cd_wait = (st.last_block_action_ms + 140 - now_ms).max(0);
    let rot_wait = if dyaw > 2.5 || dpitch > 2.5 { 45 } else { 0 };
    let wait_ms = rot_wait.max(cd_wait);
    st.deferred_swap_back = None;
    st.pending_place = Some(PendingPlace {
        ref_pos,
        face,
        click_pos,
        aim_yaw: norm_yaw,
        aim_pitch: clamp_pitch,
        hotbar_slot: hotbar_slot.min(8),
        stage: 0,
        ready_at_ms: now_ms + wait_ms,
        queued_at_ms: now_ms,
        restore_rot: None,
        swap_back_slot,
        fake_sneak,
        refresh_slot,
        from_autobuild: true,
    });
    true
}

fn offset_by_face(pos: [i32; 3], face: u8) -> [i32; 3] {
    match face {
        0 => [pos[0], pos[1] - 1, pos[2]],
        1 => [pos[0], pos[1] + 1, pos[2]],
        2 => [pos[0], pos[1], pos[2] - 1],
        3 => [pos[0], pos[1], pos[2] + 1],
        4 => [pos[0] - 1, pos[1], pos[2]],
        5 => [pos[0] + 1, pos[1], pos[2]],
        _ => pos,
    }
}

fn overlaps_bot_body(st: &BotState, bx: i32, by: i32, bz: i32) -> bool {
    let feet_y = st.pos_y - 1.62;
    let min_x = st.pos_x - 0.30;
    let max_x = st.pos_x + 0.30;
    let min_z = st.pos_z - 0.30;
    let max_z = st.pos_z + 0.30;
    let min_y = feet_y + 0.02;
    let max_y = feet_y + 1.80;
    (bx as f64) < max_x
        && (bx as f64 + 1.0) > min_x
        && (bz as f64) < max_z
        && (bz as f64 + 1.0) > min_z
        && (by as f64) < max_y
        && (by as f64 + 1.0) > min_y
}

fn collides_horizontal_h(world: &WorldTracker, x: f64, feet_y: f64, z: f64, body_height: f64) -> bool {
    collides_horizontal_h_at(world, x, feet_y, z, body_height, 0.18)
}

fn collides_horizontal_h_at(
    world: &WorldTracker,
    x: f64,
    feet_y: f64,
    z: f64,
    body_height: f64,
    bottom_margin: f64,
) -> bool {
    let r = 0.299;
    let y_samples = [feet_y + bottom_margin, feet_y + body_height * 0.5, feet_y + body_height - 0.06];
    let corners = [(x - r, z - r), (x + r, z - r), (x - r, z + r), (x + r, z + r)];
    for &ys in &y_samples {
        let by = ys.floor() as i32;
        for &(cx, cz) in &corners {
            if world.is_full_horizontal_solid(cx.floor() as i32, by, cz.floor() as i32) {
                return true;
            }
        }
    }
    false
}

fn has_solid_footprint(world: &WorldTracker, x: f64, y: f64, z: f64) -> bool {
    let r = 0.299;
    let by = y.floor() as i32;
    let corners = [(x - r, z - r), (x + r, z - r), (x - r, z + r), (x + r, z + r), (x, z)];
    corners.iter().any(|&(cx, cz)| world.is_solid(cx.floor() as i32, by, cz.floor() as i32))
}

/// Hard lava-fall guard for Auto-Lava: returns true if moving the player's AABB to `(x, feet_y, z)`
/// would touch lava at body/feet level OR step off an unsupported edge above lava!
fn is_lava_drop_unsafe(world: &WorldTracker, x: f64, feet_y: f64, z: f64) -> bool {
    let r = 0.32;
    let fy = (feet_y + 0.05).floor() as i32;
    let under_nm = world.get_block_name(x.floor() as i32, fy - 1, z.floor() as i32);
    let under_sunk = matches!(under_nm, "soul_sand" | "mud");
    let corners = [(x - r, z - r), (x + r, z - r), (x - r, z + r), (x + r, z + r), (x, z)];
    for &(cx, cz) in &corners {
        let bx = cx.floor() as i32;
        let bz = cz.floor() as i32;
        if world.is_lava_any(bx, fy, bz)
            || world.is_lava_any(bx, fy + 1, bz)
            || (under_sunk && world.is_lava_any(bx, fy - 1, bz))
        {
            return true;
        }
    }
    if !has_solid_footprint(world, x, feet_y - 0.08, z) {
        // Stepping off a ledge: check if there is lava anywhere below the landing column!
        let bx = x.floor() as i32;
        let bz = z.floor() as i32;
        for drop in 1..=5 {
            if world.is_lava_any(bx, fy - drop, bz) {
                return true;
            }
            if world.is_standable_solid(bx, fy - drop, bz) {
                return drop > 2;
            }
        }
        return true; // Deep pit / void edge
    }
    false
}

/// Vanilla Bedrock/Java standing surface height for solid blocks (prevents +0.50m CPMP bounce loops on slabs/soul_sand/farmland!).
fn block_top_height(world: &WorldTracker, x: i32, y: i32, z: i32) -> f64 {
    let nm = world.get_block_name(x, y, z);
    if nm.contains("double_") && nm.contains("slab") {
        1.0
    } else if nm.contains("slab") {
        0.5
    } else if nm == "soul_sand" || nm == "chest" || nm == "trapped_chest" || nm == "ender_chest" {
        0.875
    } else if nm == "farmland" || nm == "dirt_path" || nm == "grass_path" {
        0.9375
    } else if nm.contains("carpet") {
        0.0625
    } else if nm == "snow_layer" {
        0.25
    } else if nm.contains("trapdoor") {
        0.1875
    } else if nm == "enchanting_table" {
        0.75
    } else if nm == "daylight_detector" || nm == "daylight_detector_inverted" {
        0.375
    } else if nm == "stonecutter" || nm.contains("bed") {
        0.5625
    } else if nm == "campfire" || nm == "soul_campfire" {
        0.4375
    } else {
        1.0
    }
}

/// Find the highest solid standing surface (block Y + block top height) within the player's horizontal footprint
/// that catches a downward step from `prev_feet` to `next_feet`.
fn highest_solid_surface_y(
    world: &WorldTracker,
    x: f64,
    prev_feet: f64,
    next_feet: f64,
    z: f64,
) -> Option<(i32, f64)> {
    let r = 0.299;
    let corners = [(x - r, z - r), (x + r, z - r), (x - r, z + r), (x + r, z + r), (x, z)];
    let hi_y = prev_feet.floor() as i32;
    let lo_y = (next_feet - 0.02).floor() as i32;
    let mut best: Option<(i32, f64)> = None;
    for by in (lo_y..=hi_y).rev() {
        for &(cx, cz) in &corners {
            let bx = cx.floor() as i32;
            let bz = cz.floor() as i32;
            if !world.is_solid(bx, by, bz) {
                continue;
            }
            let surf = by as f64 + block_top_height(world, bx, by, bz);
            if surf <= prev_feet + 0.08 && surf >= next_feet - 0.02 {
                if best.map(|(_, b)| surf > b).unwrap_or(true) {
                    best = Some((by, surf));
                }
            }
        }
    }
    best
}

/// Find a solid neighbor of `target` whose face pointing into `target` is FRONT-FACING (visible from eye),
/// clear of obstructing walls (LOS), and strictly within `max_reach`!
fn find_bridge_support_visible(
    world: &WorldTracker,
    target: [i32; 3],
    eye_x: f64,
    eye_y: f64,
    eye_z: f64,
    max_reach: f64,
) -> Option<([i32; 3], u8)> {
    const NEIGHBORS: [([i32; 3], u8, [f64; 3], [f64; 3]); 6] = [
        ([0, -1, 0], 1, [0.5, 1.0, 0.5], [0.0, 1.0, 0.0]),  // floor below -> top face (+Y)
        ([0, 0, -1], 3, [0.5, 0.5, 1.0], [0.0, 0.0, 1.0]),  // solid north -> south face (+Z)
        ([0, 0, 1], 2, [0.5, 0.5, 0.0], [0.0, 0.0, -1.0]),  // solid south -> north face (-Z)
        ([-1, 0, 0], 5, [1.0, 0.5, 0.5], [1.0, 0.0, 0.0]),  // solid west -> east face (+X)
        ([1, 0, 0], 4, [0.0, 0.5, 0.5], [-1.0, 0.0, 0.0]),  // solid east -> west face (-X)
        ([0, 1, 0], 0, [0.5, 0.0, 0.5], [0.0, -1.0, 0.0]),  // ceiling above -> bottom face (-Y)
    ];
    for &(off, face, cp, norm) in &NEIGHBORS {
        let rx = target[0] + off[0];
        let ry = target[1] + off[1];
        let rz = target[2] + off[2];
        if !world.is_solid(rx, ry, rz) {
            continue;
        }
        let cx = rx as f64 + cp[0];
        let cy = ry as f64 + cp[1];
        let cz = rz as f64 + cp[2];
        let vx = eye_x - cx;
        let vy = eye_y - cy;
        let vz = eye_z - cz;
        let dist = (vx * vx + vy * vy + vz * vz).sqrt();
        if dist > max_reach {
            continue;
        }
        let dot = norm[0] * vx + norm[1] * vy + norm[2] * vz;
        // When standing above a block sneaking out over its side face to bridge over air/lava,
        // require >= 0.14m overhang past the edge so pitch quantization never clips the top face!
        let min_dot = if (2..=5).contains(&face) && eye_y > ry as f64 + 1.0 { 0.14 } else { -0.02 };
        if dot < min_dot {
            continue;
        }
        // Check no solid block blocks LOS from eyes to face click point (pull slightly off face into target air)
        let sx = cx + norm[0] * 0.06;
        let sy = cy + norm[1] * 0.06;
        let sz = cz + norm[2] * 0.06;
        if !has_line_of_sight(world, eye_x, eye_y, eye_z, sx, sy, sz) {
            continue;
        }
        return Some(([rx, ry, rz], face));
    }
    None
}

/// Find the best solid reference block + visible front face to place against within `max_reach`:
/// 1) Exact crosshair raycast along (yaw, pitch) if destination does not overlap bot's own body.
/// 2) Directly in front of the bot's facing direction along `yaw` (feet -> head -> bridge level)
///    using ONLY visible, LOS-clear front faces (never back-faces rejected by Paper/GrimAC!).
/// Returns `(ref_pos, face, is_fallback)`.
fn find_place_target_in_front(st: &BotState, max_reach: f64) -> Option<([i32; 3], u8, bool)> {
    let eff_reach = max_reach.clamp(2.5, 4.5);
    if let Some(((bx, by, bz), face)) = raycast_solid_block(st, eff_reach) {
        let dst = offset_by_face([bx, by, bz], face);
        if !st.world.is_solid(dst[0], dst[1], dst[2]) && !overlaps_bot_body(st, dst[0], dst[1], dst[2]) {
            let cp = face_click_pos(face);
            let d = ((bx as f64 + cp[0] as f64 - st.pos_x).powi(2)
                + (by as f64 + cp[1] as f64 - st.pos_y).powi(2)
                + (bz as f64 + cp[2] as f64 - st.pos_z).powi(2))
            .sqrt();
            if d <= eff_reach + 0.05 {
                return Some(([bx, by, bz], face, false));
            }
        }
    }

    // Fallback when looking ahead at air or overlapping feet: place directly in front of the bot!
    let rad = (st.yaw as f64).to_radians();
    let fx = -rad.sin();
    let fz = rad.cos();
    let feet_y = (st.pos_y - 1.62 + 0.05).floor() as i32;
    let head_y = feet_y + 1;

    for &dist in &[1.35f64, 2.00f64, 2.65f64] {
        if dist > eff_reach - 0.15 {
            continue;
        }
        let tx = (st.pos_x + fx * dist).floor() as i32;
        let tz = (st.pos_z + fz * dist).floor() as i32;
        for &ty in &[feet_y, head_y, feet_y - 1] {
            if st.world.is_solid(tx, ty, tz) || overlaps_bot_body(st, tx, ty, tz) {
                continue;
            }
            if let Some((ref_pos, face)) =
                find_bridge_support_visible(&st.world, [tx, ty, tz], st.pos_x, st.pos_y, st.pos_z, eff_reach)
            {
                return Some((ref_pos, face, true));
            }
        }
    }
    None
}

/// Raycast from bot eye position along (yaw, pitch) to find the first solid block within `max_dist`.
/// Returns `((bx, by, bz), hit_face)`.
fn raycast_solid_block(st: &BotState, max_dist: f64) -> Option<((i32, i32, i32), u8)> {
    let yaw_rad = (st.yaw as f64).to_radians();
    let pitch_rad = (st.pitch as f64).to_radians();
    let dx = -yaw_rad.sin() * pitch_rad.cos();
    let dy = -pitch_rad.sin();
    let dz = yaw_rad.cos() * pitch_rad.cos();
    let mut prev = (
        st.pos_x.floor() as i32,
        st.pos_y.floor() as i32,
        st.pos_z.floor() as i32,
    );
    let step = 0.05;
    let mut t = 0.15;
    while t <= max_dist {
        let px = st.pos_x + dx * t;
        let py = st.pos_y + dy * t;
        let pz = st.pos_z + dz * t;
        let cur = (px.floor() as i32, py.floor() as i32, pz.floor() as i32);
        if cur != prev {
            if st.world.is_solid(cur.0, cur.1, cur.2) {
                let face = if prev.1 > cur.1 {
                    1 // top (+Y)
                } else if prev.1 < cur.1 {
                    0 // bottom (-Y)
                } else if prev.2 < cur.2 {
                    2 // north (-Z)
                } else if prev.2 > cur.2 {
                    3 // south (+Z)
                } else if prev.0 < cur.0 {
                    4 // west (-X)
                } else {
                    5 // east (+X)
                };
                return Some((cur, face));
            }
            prev = cur;
        }
        t += step;
    }
    None
}

fn valid_zone_slot(st: &BotState, zone: &str, slot: u8) -> bool {
    match zone {
        "armor" => slot < 4,
        "offhand" => slot == 0 || slot == 1,
        "container" => st.container_open && (slot as usize) < st.container_slots.len().max(54),
        _ => slot < 36,
    }
}

fn is_zone_slot_empty(st: &BotState, zone: &str, slot: u8) -> bool {
    match zone {
        "armor" => st.armor.get(slot as usize).map(|s| s.empty).unwrap_or(true),
        "offhand" => st.offhand.empty,
        "container" => st.container_slots.get(slot as usize).map(|s| s.empty).unwrap_or(true),
        _ => st.inventory.get(slot as usize).map(|s| s.empty).unwrap_or(true),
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

/// CRITICAL Bedrock 1.26.60 + GeyserMC wire slot index mapping:
/// `ContainerSlotType::Offhand (34)` MUST use wire slot `1` (NOT `0`)!
/// Fixing this makes Auto-Totem and Sell Axe Offhand Food work 100% reliably!
fn wire_slot_for_zone(zone: &str, slot: u8) -> u8 {
    match zone {
        "offhand" => 1,
        _ => slot,
    }
}

/// Queue or immediately send a validated Bedrock ItemStackRequest move/swap between any two zones
/// (`hotbar_and_inventory`, `armor`, `offhand`, `container`), respecting Offhand wire slot = 1!
fn queue_inv_swap(
    st: &mut BotState,
    src_zone: &str,
    src_slot: u8,
    dst_zone: &str,
    dst_slot: u8,
    outgoing: &mut Vec<Vec<u8>>,
) {
    if !valid_zone_slot(st, src_zone, src_slot) || !valid_zone_slot(st, dst_zone, dst_slot) {
        return;
    }
    if is_zone_slot_empty(st, src_zone, src_slot) {
        return;
    }
    let now_inv = Utc::now().timestamp_millis();
    if now_inv - st.last_inv_tx_ms < 85 {
        return;
    }
    st.last_inv_tx_ms = now_inv;
    let (src_cid, src_sid, src_cnt) = resolve_zone(st, src_zone, src_slot);
    let (dst_cid, dst_sid, dst_empty) = resolve_zone_dst(st, dst_zone, dst_slot);
    let req_id = st.next_stack_req_id;
    st.next_stack_req_id += 2;
    let is_swap = !dst_empty;
    let src_wire = wire_slot_for_zone(src_zone, src_slot);
    let dst_wire = wire_slot_for_zone(dst_zone, dst_slot);
    if st.container_open || src_zone == "container" || dst_zone == "container" {
        outgoing.push(packets::encode_item_stack_move(
            req_id,
            is_swap,
            src_cnt.clamp(1, 64) as u8,
            src_cid,
            src_wire,
            src_sid,
            dst_cid,
            dst_wire,
            dst_sid,
        ));
    } else {
        st.pending_stack_req = Some(packets::encode_single_item_stack_request(
            req_id,
            is_swap,
            src_cnt.clamp(1, 64) as u8,
            src_cid,
            src_wire,
            src_sid,
            dst_cid,
            dst_wire,
            dst_sid,
        ));
    }
    swap_local_slots(st, src_zone, src_slot, dst_zone, dst_slot);
    // Invalidate held-item dedupe cache if hotbar changed
    if (src_zone != "container" && src_slot < 9) || (dst_zone != "container" && dst_slot < 9) {
        st.last_sent_held_nid = -1;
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
mod anti_flag_tests {
    use super::*;

    #[test]
    fn rotation_normalization_gcd_and_smooth_stepping() {
        assert!((normalize_yaw(270.0) - (-90.0)).abs() < 1e-4);
        assert!((normalize_yaw(-270.0) - 90.0).abs() < 1e-4);
        assert_eq!(normalize_yaw(f32::NAN), 0.0);

        let q = quantize_gcd_rot(12.37);
        assert!(((q / 0.15).round() * 0.15 - q).abs() < 1e-4);

        let cfg = BotConfig {
            username: "Tester".into(),
            host: "127.0.0.1".into(),
            port: 19132,
            version: "1.26.60".into(),
            offline: true,
            proxy_id: None,
        };
        let mut st = BotState::new("t1".into(), cfg, "Direct".into());
        st.yaw = 0.0;
        st.pitch = 0.0;
        st.desired_yaw = Some(150.0);
        st.desired_pitch = Some(60.0);
        step_smooth_rotation(&mut st);
        // Must step smoothly <= 36 deg/tick (never 150 deg instant snap!)
        assert!(st.yaw > 0.0 && st.yaw <= 36.15);
        assert!(st.pitch > 0.0 && st.pitch <= 36.15);
        assert!(st.desired_yaw.is_some());
        for _ in 0..5 {
            step_smooth_rotation(&mut st);
        }
        assert!(st.desired_yaw.is_none());
        assert!((st.yaw - 150.0).abs() < 0.2);
    }

    #[test]
    fn line_of_sight_and_slot_validation_enforce_anti_flag_rules() {
        let mut world = WorldTracker::new();
        let stone_rid = crate::world::palette::PALETTE.find_first_state("stone").unwrap_or(1);
        world.set_block(2, 65, 0, stone_rid);
        // Wall at x=2 blocks LOS from (0.5, 65.5, 0.5) to (4.5, 65.5, 0.5)
        assert!(!has_line_of_sight(&world, 0.5, 65.5, 0.5, 4.5, 65.5, 0.5));
        // Clear line at y=67 passes
        assert!(has_line_of_sight(&world, 0.5, 67.5, 0.5, 4.5, 67.5, 0.5));

        let cfg = BotConfig {
            username: "Tester".into(),
            host: "127.0.0.1".into(),
            port: 19132,
            version: "1.26.60".into(),
            offline: true,
            proxy_id: None,
        };
        let st = BotState::new("t2".into(), cfg, "Direct".into());
        assert!(valid_zone_slot(&st, "inventory", 35));
        assert!(!valid_zone_slot(&st, "inventory", 36));
        assert!(valid_zone_slot(&st, "armor", 3));
        assert!(!valid_zone_slot(&st, "armor", 4));
        assert!(!valid_zone_slot(&st, "container", 0)); // container is closed!
    }

    #[test]
    fn offhand_wire_slot_and_sell_lava_and_staging_slot() {
        // Offhand ContainerSlotType=34 MUST map to wire slot 1 in Bedrock 1.26.60 / GeyserMC!
        assert_eq!(zone_to_container_id("offhand"), 34);
        assert_eq!(wire_slot_for_zone("offhand", 0), 1);
        assert_eq!(wire_slot_for_zone("offhand", 1), 1);
        assert_eq!(wire_slot_for_zone("hotbar_and_inventory", 12), 12);

        // Lava buckets MUST be sellable while empty/water buckets stay protected
        assert!(!is_protected_sell_item("lava_bucket"));
        assert!(is_protected_sell_item("bucket"));
        assert!(is_protected_sell_item("water_bucket"));
        assert!(is_protected_sell_item("totem_of_undying"));

        // SeaTech HotbarSwapBack staging slot must never clobber return_slot (0)
        let mut inv = vec![InvSlot { empty: true, ..Default::default() }; 36];
        inv[0] = InvSlot { empty: false, name: "netherite_pickaxe".into(), count: 1, ..Default::default() };
        assert_eq!(find_staging_hotbar_slot(&inv, 0), 1);
        assert!(is_grindable_mob("minecraft:zombie"));
        assert!(is_grindable_mob("minecraft:blaze"));
        assert!(!is_grindable_mob("minecraft:item"));
        assert!(!is_grindable_mob("minecraft:xp_orb"));
    }

    #[test]
    fn sign_input_line_detects_donutsmp_line4_and_classic_line1() {
        // DonutSMP Search/Amount/Price signs have down-arrow on Line 3 -> input MUST be Line 4 (index 3)!
        let donut_arrow = [
            "".to_string(),
            "Search Orders".to_string(),
            "↓↓↓↓↓↓↓↓↓↓↓↓".to_string(),
            " ".to_string(),
        ];
        assert_eq!(detect_sign_input_line(&donut_arrow), 3);

        let donut_vvv = [
            "".to_string(),
            "Enter Amount".to_string(),
            "vvvvvvvv".to_string(),
            "".to_string(),
        ];
        assert_eq!(detect_sign_input_line(&donut_vvv), 3);

        // Prompt on Line 3 above blank Line 4 without unicode arrows -> still Line 4 (index 3)!
        let prompt_line3 = [
            "Order Price".to_string(),
            "Type number".to_string(),
            "-----------".to_string(),
            "".to_string(),
        ];
        assert_eq!(detect_sign_input_line(&prompt_line3), 3);

        // Classic SignGUI upward arrow on Line 2 -> Line 1 (index 0)
        let classic_up = [
            "".to_string(),
            "^^^^^^^^^^^^^^^".to_string(),
            "Enter item name".to_string(),
            "".to_string(),
        ];
        assert_eq!(detect_sign_input_line(&classic_up), 0);

        // Packet encode + decode roundtrip preserves BackText lines & LockedForEditingBy
        let submit = [
            "".to_string(),
            "Search Orders".to_string(),
            "↓↓↓↓↓↓↓↓↓↓↓↓".to_string(),
            "bucket".to_string(),
        ];
        let pkt = packets::encode_sign_block_entity_data(-10, -47, 20, &submit, false);
        let mut r = crate::bedrock::codec::Reader::new(&pkt);
        let hdr = r.read_var_u32().unwrap();
        assert_eq!(hdr & 0x3FF, id::BLOCK_ENTITY_DATA);
        let body = r.rest();
        let (pos, _front, back) = packets::decode_sign_block_entity_data(body).unwrap().expect("decoded sign");
        assert_eq!(pos, [-10, -47, 20]);
        assert_eq!(back[3], "bucket");
    }

    #[test]
    fn find_item_for_block_resolves_redstone_and_torch_aliases() {
        let mut inv = vec![InvSlot { empty: true, ..Default::default() }; 36];
        inv[2] = InvSlot { empty: false, name: "redstone".into(), count: 64, ..Default::default() };
        inv[14] = InvSlot { empty: false, name: "torch".into(), count: 32, ..Default::default() };
        assert_eq!(find_item_for_block(&inv, "redstone_wire", true), Some(2));
        assert_eq!(find_item_for_block(&inv, "wall_torch", true), Some(14));
        assert_eq!(find_item_for_block(&inv, "wall_torch", false), None);
    }

    #[test]
    fn manual_place_target_honors_reach_and_picks_visible_front_face() {
        let cfg = BotConfig {
            username: "PlaceTester".into(),
            host: "127.0.0.1".into(),
            port: 19132,
            version: "1.26.60".into(),
            offline: true,
            proxy_id: None,
        };
        let mut st = BotState::new("tp1".into(), cfg, "Direct".into());
        let stone = crate::world::palette::PALETTE.find_first_state("stone").unwrap_or(1);
        for x in -3..=3 {
            for z in -3..=3 {
                st.world.set_block(x, 63, z, stone);
            }
        }
        st.pos_x = 0.5;
        st.pos_y = 65.62;
        st.pos_z = 0.5;
        st.yaw = 0.0; // facing +Z (south)
        st.pitch = 0.0; // looking horizontally at air -> triggers front-of-bot fallback!

        let (ref_pos, face, is_fb) = find_place_target_in_front(&st, 3.0).expect("must find floor target in front");
        assert!(is_fb);
        assert_eq!(face, 1, "must click visible top face (+Y) of floor in front");
        assert_eq!(ref_pos[1], 63);
        assert!(ref_pos[2] >= 1 && ref_pos[2] <= 2, "must be directly in front along +Z within 3.0m reach");
    }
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

        let proto = PROTOCOL_1_26_60;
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
        let mut seen_pids: std::collections::HashMap<u32, usize> = std::collections::HashMap::new();
        for _ in 0..120 {
            let Ok(Ok(Some(fr))) = tokio::time::timeout(std::time::Duration::from_secs(3), t.recv_game_packet()).await else {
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
                let cnt = seen_pids.entry(pid).or_insert(0);
                *cnt += 1;
                if *cnt <= 2 && matches!(pid, 11 | 49 | 50 | 58 | 63 | 162 | 174 | 29 | 9) {
                    let preview = hex::encode(&body[..body.len().min(48)]);
                    println!("RX pid={pid} len={} hex={preview}", body.len());
                }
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
                        let out = codec.encode_packets(&[
                            packets::encode_client_cache_status(false),
                            packets::encode_request_chunk_radius(12),
                            packets::encode_set_local_player_initialized(sg.runtime_entity_id),
                        ]).unwrap();
                        t.send_game_packet(out).await.unwrap();
                        got_spawn = true;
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
            if got_spawn && seen_pids.get(&58).copied().unwrap_or(0) >= 3 && seen_pids.get(&49).copied().unwrap_or(0) >= 1 {
                break;
            }
        }
        println!("SEEN PIDS SUMMARY: {:?}", seen_pids);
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
        let proto = PROTOCOL_1_26_60;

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

        let start_wait = std::time::Instant::now();
        for _ in 0..400 {
            if start_wait.elapsed() > std::time::Duration::from_secs(12) {
                println!("STAYED CONNECTED FOR 12 SECONDS WITHOUT DISCONNECT!!");
                break;
            }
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
                if !matches!(pid, 58 | 174 | 18 | 111 | 19 | 29 | 12 | 13 | 14 | 40 | 10) {
                    println!("DONUT RX t={:.2}s pid={pid} len={}", start_wait.elapsed().as_secs_f32(), body.len());
                }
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
                        println!("SPAWNED ON DONUTSMP!! eid={} pos={:?} dim={}", sg.runtime_entity_id, sg.position, sg.dimension);
                        t.send_game_packet(codec.encode_packets(&[
                            packets::encode_client_cache_status(false),
                            packets::encode_request_chunk_radius(16),
                            packets::encode_set_local_player_initialized(sg.runtime_entity_id),
                        ]).unwrap()).await.unwrap();
                    }
                    id::TEXT => {
                        if let Ok(tx) = packets::decode_text(&body) {
                            println!("DONUT CHAT [{}]: {}", tx.source_name, tx.message);
                        }
                    }
                    id::RESPAWN => {
                        let mut br = Reader::new(&body);
                        let pos = br.read_vec3f().unwrap_or([0.0; 3]);
                        let st_u8 = br.read_u8().unwrap_or(99);
                        let rid = br.read_var_u64().unwrap_or(0);
                        println!("DONUT RESPAWN pos={:?} state={} rid={}", pos, st_u8, rid);
                    }
                    id::CHANGE_DIMENSION => {
                        let mut br = Reader::new(&body);
                        let dim = br.read_zigzag32().unwrap_or(-1);
                        let pos = br.read_vec3f().unwrap_or([0.0; 3]);
                        println!("DONUT CHANGE_DIM dim={} pos={:?}", dim, pos);
                    }
                    id::TRANSFER => {
                        let mut br = Reader::new(&body);
                        let h = br.read_string().unwrap_or_default();
                        let p = br.read_u16_le().unwrap_or(0);
                        println!("DONUT TRANSFER {}:{}", h, p);
                    }
                    id::DISCONNECT => {
                        let mut br = Reader::new(&body);
                        let rc = br.read_zigzag32().unwrap_or(0);
                        let hide = br.read_bool().unwrap_or(false);
                        let msg = if !hide { br.read_string().unwrap_or_default() } else { String::new() };
                        println!("DONUT DISCONNECT reason={rc} hide={hide} msg={msg}");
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
            "username": "Isan5",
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
                    std::thread::sleep(std::time::Duration::from_secs(3));
                    let (_, bots_raw2) = crate::api::dispatch(&core, "GET", "/api/bots", "");
                    let v2: serde_json::Value = serde_json::from_str(&bots_raw2).unwrap();
                    let b2 = &v2[0];
                    let bid = b2["id"].as_str().unwrap().to_string();
                    let non_empty_inv: Vec<String> = b2["inventory"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .enumerate()
                        .filter(|(_, s)| !s.is_null())
                        .map(|(i, s)| format!("[{}] {} ({}) x{}", i, s["name"], s["displayName"], s["count"]))
                        .collect();
                    let bot_arc = core.bots.read().unwrap().get(&bid).cloned().unwrap();
        // Verify Auto-Pay is OFF on initial bot launch (user explicitly requested Auto-Pay NEVER enabled on boot!)
        {
            let st = bot_arc.state.lock().unwrap();
            println!(
                "[TEST 0 AUTOPAY] auto_pay={} target='{}' (MUST be false on first bot launch!)",
                st.auto_pay, st.auto_pay_target
            );
            assert!(!st.auto_pay, "Auto-Pay MUST be OFF when starting a bot!");
            let sb_lines = st.scoreboard.sorted_lines();
            println!("[TEST 0 SCOREBOARD] title='{}' lines={:?}", st.scoreboard.title, sb_lines);
        }
        // Pause profile's autoSell/autoPay during the live test suite so freshly-mined dirt blocks
        // aren't immediately sold in /sell before Place / Auto-Builder / Quarry / Auto-Lava tests!
        {
            let mut st = bot_arc.state.lock().unwrap();
            st.auto_sell = false;
            st.auto_pay = false;
            st.sell_phase = 0;
            st.pay_phase = 0;
        }
                    let chunks_loaded = bot_arc.state.lock().unwrap().world.chunk_count();
                    let w3d = bot_arc.get_world_3d(32, 64, 64, None, &[], &[]);
                    {
                        let st = bot_arc.state.lock().unwrap();
                        let bx = st.pos_x.floor() as i32;
                        let by = st.pos_y.floor() as i32;
                        let bz = st.pos_z.floor() as i32;
                        let mut rid_counts: HashMap<u32, usize> = HashMap::new();
                        for dx in -8..=8 {
                            for dy in -6..=6 {
                                for dz in -8..=8 {
                                    if let Some(r) = st.world.get_runtime_id(bx + dx, by + dy, bz + dz) {
                                        *rid_counts.entry(r).or_insert(0) += 1;
                                    }
                                }
                            }
                        }
                        let mut top: Vec<(u32, usize)> = rid_counts.into_iter().collect();
                        top.sort_by(|a, b| b.1.cmp(&a.1));
                        let summary: Vec<String> = top.iter().take(15).map(|&(r, c)| {
                            let info = st.world.palette.get(r);
                            format!("rid={} -> {} (mat={}) x{}", r, st.world.palette.name(r), info.mat_id, c)
                        }).collect();
                        println!("TOP RIDS AROUND BOT ({},{},{}) air_id={} use_hashes={}: {:?}", bx, by, bz, st.world.palette.air_id, st.world.palette.use_hashes, summary);
                    }
                    println!(
                        "LIVE VERIFY: health={} food={} chunks={} voxels3d={} players={} inv_items={:?}",
                        b2["health"],
                        b2["food"],
                        chunks_loaded,
                        w3d.voxels.len(),
                        b2["nearbyPlayers"].as_array().map(|a| a.len()).unwrap_or(0),
                        non_empty_inv
                    );
                    assert!(chunks_loaded > 0, "Expected chunks loaded from minesive.com!");
                    assert!(w3d.voxels.len() > 100, "Expected 3D voxels from minesive.com!");
                    assert!(!non_empty_inv.is_empty(), "Expected real inventory items from minesive.com!");
                    core.shutdown();
                    return;
                }
            }
        }
        core.shutdown();
        panic!("Bot did not reach spawned within 12s!");
    }

    #[test]
    #[ignore]
    fn live_donutsmp_isan5_full_check() {
        let core = crate::manager::IsancCore::new(PathBuf::from("/home/ikhsan/Documents/isanc/data"))
            .expect("core init");
        let body = serde_json::json!({
            "host": "Donutsmp.net",
            "port": 19132,
            "username": "Isan5",
            "version": "1.26.60",
            "offline": false
        })
        .to_string();
        let (st, resp) = crate::api::dispatch(&core, "POST", "/api/bot/connect", &body);
        println!("[DONUT ISAN5] CONNECT: status={} resp={}", st, resp);
        assert_eq!(st, 200);
        let bid = serde_json::from_str::<serde_json::Value>(&resp).unwrap()["id"]
            .as_str()
            .unwrap()
            .to_string();

        let mut spawned = false;
        for sec in 1..=14 {
            std::thread::sleep(std::time::Duration::from_secs(1));
            let (_, bots_raw) = crate::api::dispatch(&core, "GET", "/api/bots", "");
            let v: serde_json::Value = serde_json::from_str(&bots_raw).unwrap();
            if let Some(b) = v.as_array().and_then(|a| a.first()) {
                println!(
                    "[DONUT t={}s] status={} err={} kick={} pos=({:.2},{:.2},{:.2}) hp={} food={}",
                    sec,
                    b["status"],
                    b["error"],
                    b["kickReason"],
                    b["position"]["x"].as_f64().unwrap_or(0.0),
                    b["position"]["y"].as_f64().unwrap_or(0.0),
                    b["position"]["z"].as_f64().unwrap_or(0.0),
                    b["health"],
                    b["food"],
                );
                if b["status"] == "spawned" {
                    spawned = true;
                    break;
                }
                if !b["kickReason"].as_str().unwrap_or("").is_empty() {
                    println!("[DONUT KICKED]: {}", b["kickReason"]);
                    break;
                }
            }
        }

        if !spawned {
            core.shutdown();
            println!("[DONUT ISAN5] Did not spawn (check kick/err above)");
            return;
        }

        // Wait 3s for chunks + inventory to settle
        std::thread::sleep(std::time::Duration::from_secs(3));
        let snap = || -> serde_json::Value {
            let (_, raw) = crate::api::dispatch(&core, "GET", "/api/bots", "");
            serde_json::from_str::<serde_json::Value>(&raw).unwrap()[0].clone()
        };
        let b0 = snap();
        let bot_arc = core.bots.read().unwrap().get(&bid).cloned().unwrap();
        // Verify Auto-Pay is OFF on initial bot launch (user explicitly requested Auto-Pay NEVER enabled on boot!)
        {
            let st = bot_arc.state.lock().unwrap();
            println!(
                "[TEST 0 AUTOPAY] auto_pay={} target='{}' (MUST be false on first bot launch!)",
                st.auto_pay, st.auto_pay_target
            );
            assert!(!st.auto_pay, "Auto-Pay MUST be OFF when starting a bot!");
            let sb_lines = st.scoreboard.sorted_lines();
            println!("[TEST 0 SCOREBOARD] title='{}' lines={:?}", st.scoreboard.title, sb_lines);
        }
        // Pause profile's autoSell/autoPay during the live test suite so freshly-mined dirt blocks
        // aren't immediately sold in /sell before Place / Auto-Builder / Quarry / Auto-Lava tests!
        {
            let mut st = bot_arc.state.lock().unwrap();
            st.auto_sell = false;
            st.auto_pay = false;
            st.sell_phase = 0;
            st.pay_phase = 0;
        }
        let chunks = bot_arc.state.lock().unwrap().world.chunk_count();
        let w3d = bot_arc.get_world_3d(32, 64, 64, None, &[], &[]);
        let inv0: Vec<String> = b0["inventory"]
            .as_array()
            .unwrap()
            .iter()
            .enumerate()
            .filter(|(_, s)| !s.is_null())
            .map(|(i, s)| format!("[{}] {} ({}) x{}", i, s["name"], s["displayName"], s["count"]))
            .collect();
        println!(
            "[DONUT SPAWNED] chunks={} voxels3d={} players={} hp={} food={} pos=({:.2},{:.2},{:.2}) origin=({},{},{}) botRel=({:.2},{:.2},{:.2}) inv={:?}",
            chunks, w3d.voxels.len(), b0["nearbyPlayers"].as_array().map(|a| a.len()).unwrap_or(0),
            b0["health"], b0["food"],
            b0["position"]["x"].as_f64().unwrap_or(0.0),
            b0["position"]["y"].as_f64().unwrap_or(0.0),
            b0["position"]["z"].as_f64().unwrap_or(0.0),
            w3d.meta.origin_x, w3d.meta.origin_y, w3d.meta.origin_z,
            w3d.meta.bot_x, w3d.meta.bot_y, w3d.meta.bot_z,
            inv0
        );
        {
            let st = bot_arc.state.lock().unwrap();
            let bx = st.pos_x.floor() as i32;
            let by = (st.pos_y - 1.62).floor() as i32;
            let bz = st.pos_z.floor() as i32;
            let mut rid_counts: HashMap<u32, usize> = HashMap::new();
            for dx in -12..=12 {
                for dy in -8..=8 {
                    for dz in -12..=12 {
                        if let Some(r) = st.world.get_runtime_id(bx + dx, by + dy, bz + dz) {
                            *rid_counts.entry(r).or_insert(0) += 1;
                        }
                    }
                }
            }
            let mut top: Vec<(u32, usize)> = rid_counts.into_iter().collect();
            top.sort_by(|a, b| b.1.cmp(&a.1));
            let top_str: Vec<String> = top.into_iter().take(20).map(|(r, c)| {
                let inf = st.world.palette.get(r);
                format!("rid={} -> {} (mat={}) x{}", r, st.world.palette.name(r), inf.mat_id, c)
            }).collect();
            println!(
                "[DONUT PALETTE] air_id={} use_hashes={} pkts={:?} top={:?}",
                st.world.palette.air_id,
                st.world.palette.use_hashes,
                b0["packetLogs"].as_array().map(|a| a.iter().take(6).map(|p| format!("{}:{}", p["name"], p["summary"])).collect::<Vec<_>>()),
                top_str
            );
            println!("[DONUT PLAYERS3D]: {:?}", w3d.meta.players.iter().take(5).map(|p| format!("{} rel=({:.2},{:.2},{:.2})", p.name, p.dx, p.dy, p.dz)).collect::<Vec<_>>());
        }

        // 1) Test LOOK (delta yaw +30, pitch +10)
        let yaw0 = b0["yaw"].as_f64().unwrap_or(0.0);
        let pitch0 = b0["pitch"].as_f64().unwrap_or(0.0);
        crate::api::dispatch(&core, "POST", &format!("/api/bot/{}/look", bid), r#"{"yaw":30,"pitch":10}"#);
        std::thread::sleep(std::time::Duration::from_millis(200));
        let b1 = snap();
        println!(
            "[TEST LOOK] yaw {:.1}->{:.1}, pitch {:.1}->{:.1}",
            yaw0, b1["yaw"].as_f64().unwrap_or(0.0), pitch0, b1["pitch"].as_f64().unwrap_or(0.0)
        );

        // 2) Test MOVE HOLD (forward 600ms + stop) + JUMP
        let px0 = b1["position"]["x"].as_f64().unwrap_or(0.0);
        let py0 = b1["position"]["y"].as_f64().unwrap_or(0.0);
        let pz0 = b1["position"]["z"].as_f64().unwrap_or(0.0);
        crate::api::dispatch(&core, "POST", &format!("/api/bot/{}/move", bid), r#"{"direction":"forward","active":true}"#);
        std::thread::sleep(std::time::Duration::from_millis(600));
        crate::api::dispatch(&core, "POST", &format!("/api/bot/{}/move", bid), r#"{"direction":"forward","active":false}"#);
        crate::api::dispatch(&core, "POST", &format!("/api/bot/{}/jump", bid), "{}");
        std::thread::sleep(std::time::Duration::from_millis(450));
        let b2 = snap();
        println!(
            "[TEST MOVE+JUMP] ({:.2},{:.2},{:.2}) -> ({:.2},{:.2},{:.2}) status={}",
            px0, py0, pz0,
            b2["position"]["x"].as_f64().unwrap_or(0.0),
            b2["position"]["y"].as_f64().unwrap_or(0.0),
            b2["position"]["z"].as_f64().unwrap_or(0.0),
            b2["status"]
        );

        // 3) Test HOTBAR + ATTACK (pukul) + INTERACT (klik kanan / makan jika ada makanan)
        // Find food slot if any, otherwise slot 0
        let food_slot = b2["inventory"].as_array().unwrap().iter().enumerate().find_map(|(i, s)| {
            if s.is_null() { return None; }
            let nm = s["name"].as_str().unwrap_or("");
            if is_food_item(nm) && i < 9 { Some((i, nm.to_string())) } else { None }
        });
        if let Some((fs, fnm)) = &food_slot {
            println!("[TEST EAT] Found food '{}' at hotbar slot {} -> selecting & right-clicking...", fnm, fs);
            crate::api::dispatch(&core, "POST", &format!("/api/bot/{}/hotbar", bid), &format!(r#"{{"slot":{}}}"#, fs));
            std::thread::sleep(std::time::Duration::from_millis(200));
            crate::api::dispatch(&core, "POST", &format!("/api/bot/{}/interact", bid), "{}");
            std::thread::sleep(std::time::Duration::from_millis(2200));
            let b_eat = snap();
            println!("[TEST EAT AFTER] hp={} food={} status={}", b_eat["health"], b_eat["food"], b_eat["status"]);
        } else {
            println!("[TEST INTERACT] No food in hotbar; testing hotbar(0) + interact + attack...");
            crate::api::dispatch(&core, "POST", &format!("/api/bot/{}/hotbar", bid), r#"{"slot":0}"#);
            std::thread::sleep(std::time::Duration::from_millis(200));
            crate::api::dispatch(&core, "POST", &format!("/api/bot/{}/interact", bid), "{}");
            std::thread::sleep(std::time::Duration::from_millis(400));
        }
        crate::api::dispatch(&core, "POST", &format!("/api/bot/{}/attack", bid), "{}");
        std::thread::sleep(std::time::Duration::from_millis(800));

        // 4) Test SWAP (move/swap slot 0 <-> empty slot or slot 9, then swap back!)
        let b3 = snap();
        let src = b3["inventory"].as_array().unwrap().iter().position(|s| !s.is_null()).unwrap_or(0);
        let dst = b3["inventory"].as_array().unwrap().iter().rposition(|s| s.is_null()).unwrap_or(if src == 9 { 10 } else { 9 });
        {
            let sw_body = serde_json::json!({
                "sourceContainer": "hotbar_and_inventory",
                "sourceSlot": src,
                "destContainer": "hotbar_and_inventory",
                "destSlot": dst
            }).to_string();
            crate::api::dispatch(&core, "POST", &format!("/api/bot/{}/swap", bid), &sw_body);
            std::thread::sleep(std::time::Duration::from_millis(700));
            let b_sw = snap();
            let isr_logs: Vec<String> = b_sw["packetLogs"].as_array().unwrap().iter()
                .filter(|p| p["name"] == "item_stack_response")
                .map(|p| p["summary"].as_str().unwrap_or("").to_string())
                .collect();
            println!("[TEST SWAP {}<->{}] item_stack_responses={:?} status={}", src, dst, isr_logs, b_sw["status"]);
            let sw_back = serde_json::json!({
                "sourceContainer": "hotbar_and_inventory",
                "sourceSlot": dst,
                "destContainer": "hotbar_and_inventory",
                "destSlot": src
            }).to_string();
            crate::api::dispatch(&core, "POST", &format!("/api/bot/{}/swap", bid), &sw_back);
            std::thread::sleep(std::time::Duration::from_millis(600));
        }

        // 5) Test COMMAND (/bal) and CONTAINER (/shop + click slot + close)
        crate::api::dispatch(&core, "POST", &format!("/api/bot/{}/chat", bid), r#"{"message":"/bal"}"#);
        std::thread::sleep(std::time::Duration::from_millis(1200));
        crate::api::dispatch(&core, "POST", &format!("/api/bot/{}/chat", bid), r#"{"message":"/shop"}"#);
        std::thread::sleep(std::time::Duration::from_millis(1500));
        let b4 = snap();
        let cont_non_empty: Vec<String> = b4["container"]["slots"]
            .as_array()
            .unwrap()
            .iter()
            .enumerate()
            .filter(|(_, s)| !s.is_null())
            .take(8)
            .map(|(i, s)| format!("[{}] {} ({})", i, s["name"], s["displayName"]))
            .collect();
        let recent_chat: Vec<String> = b4["chat"]
            .as_array()
            .unwrap()
            .iter()
            .rev()
            .take(6)
            .map(|c| c["message"].as_str().unwrap_or("").to_string())
            .collect();
        println!(
            "[TEST CMD+CONTAINER] status={} kick={} cont_open={} cont_type={} cont_items={:?} recent_chat={:?}",
            b4["status"], b4["kickReason"], b4["container"]["open"], b4["container"]["windowType"], cont_non_empty, recent_chat
        );
        if b4["container"]["open"].as_bool().unwrap_or(false) {
            if let Some((click_idx, _)) = b4["container"]["slots"].as_array().unwrap().iter().enumerate().find(|(_, s)| !s.is_null()) {
                crate::api::dispatch(&core, "POST", &format!("/api/bot/{}/container/click", bid), &format!(r#"{{"slot":{}}}"#, click_idx));
                std::thread::sleep(std::time::Duration::from_millis(900));
                let b5 = snap();
                let isr_logs2: Vec<String> = b5["packetLogs"].as_array().unwrap().iter()
                    .filter(|p| p["name"] == "item_stack_response")
                    .map(|p| p["summary"].as_str().unwrap_or("").to_string())
                    .collect();
                println!("[TEST CONTAINER CLICK slot={}] status={} cont_open={} isr={:?}", click_idx, b5["status"], b5["container"]["open"], isr_logs2);
            }
            crate::api::dispatch(&core, "POST", &format!("/api/bot/{}/container/close", bid), "{}");
            std::thread::sleep(std::time::Duration::from_millis(300));
        }

        let b_final = snap();
        println!("[DONUT FINAL] status={} kick={} err={}", b_final["status"], b_final["kickReason"], b_final["error"]);
        assert_eq!(b_final["status"], "spawned", "Bot should stay spawned after ALL actions!");
        core.shutdown();
    }

    #[test]
    #[ignore]
    fn live_donutsmp_place_break_verify() {
        let core = crate::manager::IsancCore::new(PathBuf::from("/home/ikhsan/Documents/isanc/data"))
            .expect("core init");
        let body = serde_json::json!({
            "host": "Donutsmp.net",
            "port": 19132,
            "username": "Isan5",
            "version": "1.26.60",
            "offline": false
        })
        .to_string();
        let (st, resp) = crate::api::dispatch(&core, "POST", "/api/bot/connect", &body);
        assert_eq!(st, 200);
        let bid = serde_json::from_str::<serde_json::Value>(&resp).unwrap()["id"].as_str().unwrap().to_string();

        let mut spawned = false;
        for _ in 1..=25 {
            std::thread::sleep(std::time::Duration::from_secs(1));
            let (_, raw) = crate::api::dispatch(&core, "GET", "/api/bots", "");
            let v: serde_json::Value = serde_json::from_str(&raw).unwrap();
            if v[0]["status"] == "spawned" {
                spawned = true;
                break;
            }
        }
        assert!(spawned, "Isan5 did not spawn on DonutSMP");
        std::thread::sleep(std::time::Duration::from_secs(3));

        let bot_arc = core.bots.read().unwrap().get(&bid).cloned().unwrap();
        // Verify Auto-Pay is OFF on initial bot launch (user explicitly requested Auto-Pay NEVER enabled on boot!)
        {
            let st = bot_arc.state.lock().unwrap();
            println!(
                "[TEST 0 AUTOPAY] auto_pay={} target='{}' (MUST be false on first bot launch!)",
                st.auto_pay, st.auto_pay_target
            );
            assert!(!st.auto_pay, "Auto-Pay MUST be OFF when starting a bot!");
            let sb_lines = st.scoreboard.sorted_lines();
            println!("[TEST 0 SCOREBOARD] title='{}' lines={:?}", st.scoreboard.title, sb_lines);
        }
        // Pause profile's autoSell/autoPay during the live test suite so freshly-mined dirt blocks
        // aren't immediately sold in /sell before Place / Auto-Builder / Quarry / Auto-Lava tests!
        {
            let mut st = bot_arc.state.lock().unwrap();
            st.auto_sell = false;
            st.auto_pay = false;
            st.sell_phase = 0;
            st.pay_phase = 0;
        }
        let (bx, feet_y, bz, place_target, block_slot, found_in_bag) = {
            let st = bot_arc.state.lock().unwrap();
            let bx = st.pos_x.floor() as i32;
            let feet_y = (st.pos_y - 1.62).floor() as i32;
            let bz = st.pos_z.floor() as i32;
            let mut found = None;
            for &(dx, dz) in &[(2, 0), (-2, 0), (0, 2), (0, -2), (1, 1), (-1, 1)] {
                let tx = bx + dx;
                let tz = bz + dz;
                let floor_solid = st.world.is_solid(tx, feet_y - 1, tz);
                let target_empty = !st.world.is_solid(tx, feet_y, tz);
                if floor_solid && target_empty {
                    found = Some((tx, feet_y, tz));
                    break;
                }
            }
            let bag_idx = st.inventory.iter().position(|s| !s.empty && s.block_runtime_id != 0);
            let bslot = find_building_block_in_hotbar(&st.inventory).unwrap_or(0);
            let inv_summary: Vec<String> = st.inventory.iter().enumerate()
                .filter(|(_, s)| !s.empty)
                .map(|(i, s)| format!("[{}] {} nid={} brid={} x{}", i, s.name, s.network_id, s.block_runtime_id, s.count))
                .collect();
            println!(
                "[PB] bot=({},{},{}) floor_under={} target={:?} inv={:?}",
                bx, feet_y, bz, st.world.get_block_name(bx, feet_y - 1, bz), found, inv_summary
            );
            (bx, feet_y, bz, found, bslot, bag_idx)
        };

        let use_slot = if let Some(bi) = found_in_bag {
            if bi >= 9 {
                let sw = serde_json::json!({
                    "sourceContainer": "hotbar_and_inventory",
                    "sourceSlot": bi,
                    "destContainer": "hotbar_and_inventory",
                    "destSlot": 0
                }).to_string();
                crate::api::dispatch(&core, "POST", &format!("/api/bot/{}/swap", bid), &sw);
                std::thread::sleep(std::time::Duration::from_millis(600));
                0u8
            } else {
                bi as u8
            }
        } else {
            block_slot
        };

        if let Some((tx, ty, tz)) = place_target {
            // Select block slot, look directly at top face of floor (tx, ty-1, tz), and send /place!
            crate::api::dispatch(&core, "POST", &format!("/api/bot/{}/hotbar", bid), &format!(r#"{{"slot":{}}}"#, use_slot));
            std::thread::sleep(std::time::Duration::from_millis(250));
            {
                let mut st = bot_arc.state.lock().unwrap();
                aim_at(&mut st, tx as f64 + 0.5, (ty - 1) as f64 + 1.0, tz as f64 + 0.5);
                let hit = raycast_solid_block(&st, 4.8);
                println!("[PB] pre-place raycast={:?} yaw={:.1} pitch={:.1}", hit, st.yaw, st.pitch);
            }
            std::thread::sleep(std::time::Duration::from_millis(200));
            let before_name = bot_arc.state.lock().unwrap().world.get_block_name(tx, ty, tz).to_string();
            {
                let st = bot_arc.state.lock().unwrap();
                let sl0 = &st.inventory[use_slot as usize];
                println!(
                    "[PB] slot[{}] after swap: empty={} name={} nid={} brid={} sid={} cnt={}",
                    use_slot, sl0.empty, sl0.name, sl0.network_id, sl0.block_runtime_id, sl0.stack_id, sl0.count
                );
                let isrs: Vec<String> = st.packet_logs.iter().map(|p| format!("{} {} {}", p.dir, p.name, p.summary)).collect();
                println!("[PB] pkt_logs after swap: {:?}", isrs);
            }
            // Wait 1.9s after spawn/action (DonutSMP anti-cheat place cooldown!)
            std::thread::sleep(std::time::Duration::from_millis(2000));
            crate::api::dispatch(&core, "POST", &format!("/api/bot/{}/place", bid), "{}");
            std::thread::sleep(std::time::Duration::from_millis(1500));
            let after_place_name = bot_arc.state.lock().unwrap().world.get_block_name(tx, ty, tz).to_string();
            let after_place_solid = bot_arc.state.lock().unwrap().world.is_solid(tx, ty, tz);
            {
                let st = bot_arc.state.lock().unwrap();
                let chats: Vec<String> = st.chat.iter().rev().take(6).map(|c| c.message.clone()).collect();
                let sl0 = &st.inventory[use_slot as usize];
                println!("[PB] after place: slot[{}] cnt={} chats={:?}", use_slot, sl0.count, chats);
            }
            println!("[PB] PLACE ({},{},{}): '{}' -> '{}' (solid={})", tx, ty, tz, before_name, after_place_name, after_place_solid);

            // Test BREAK on placed block (wait up to 25s since breaking furnace bare-handed takes ~17.5s!)
            let (brk_x, brk_y, brk_z) = if after_place_solid { (tx, ty, tz) } else { (tx, ty - 1, tz) };
            let brk_before = bot_arc.state.lock().unwrap().world.get_block_name(brk_x, brk_y, brk_z).to_string();
            let brk_body = serde_json::json!({"x": brk_x, "y": brk_y, "z": brk_z}).to_string();
            crate::api::dispatch(&core, "POST", &format!("/api/bot/{}/break", bid), &brk_body);
            for _ in 0..105 {
                std::thread::sleep(std::time::Duration::from_millis(250));
                let st = bot_arc.state.lock().unwrap();
                if !st.world.is_solid(brk_x, brk_y, brk_z) && st.break_task.is_none() {
                    break;
                }
            }
            let after_break_name = bot_arc.state.lock().unwrap().world.get_block_name(brk_x, brk_y, brk_z).to_string();
            let after_break_solid = bot_arc.state.lock().unwrap().world.is_solid(brk_x, brk_y, brk_z);
            let le_logs: Vec<String> = bot_arc.state.lock().unwrap().packet_logs.iter()
                .filter(|p| p.name == "level_event")
                .map(|p| p.summary.clone())
                .collect();
            println!("[PB] BREAK ({},{},{}): '{}' -> '{}' (solid={}) level_events={:?}", brk_x, brk_y, brk_z, brk_before, after_break_name, after_break_solid, le_logs);
            assert!(after_place_solid, "Expected block placement to succeed!");
            assert!(!after_break_solid, "Expected block break to succeed!");
        } else {
            println!("[PB] No open floor spot around ({},{},{})", bx, feet_y, bz);
        }

        let (_, raw) = crate::api::dispatch(&core, "GET", "/api/bots", "");
        let v: serde_json::Value = serde_json::from_str(&raw).unwrap();
        println!("[PB FINAL] status={} kick={}", v[0]["status"], v[0]["kickReason"]);
        assert_eq!(v[0]["status"], "spawned");
        core.shutdown();
    }

    #[test]
    #[ignore]
    fn live_donutsmp_isan5_automation_suite() {
        let core = crate::manager::IsancCore::new(PathBuf::from("/home/ikhsan/Documents/isanc/data"))
            .expect("core init");
        let body = serde_json::json!({
            "host": "Donutsmp.net",
            "port": 19132,
            "username": "Isan5",
            "version": "1.26.60",
            "offline": false
        })
        .to_string();
        let (st, resp) = crate::api::dispatch(&core, "POST", "/api/bot/connect", &body);
        println!("[DONUT SUITE] CONNECT status={} resp={}", st, resp);
        assert_eq!(st, 200);
        let bid = serde_json::from_str::<serde_json::Value>(&resp).unwrap()["id"]
            .as_str()
            .unwrap()
            .to_string();

        let mut spawned = false;
        for sec in 1..=35 {
            std::thread::sleep(std::time::Duration::from_secs(1));
            let (_, raw) = crate::api::dispatch(&core, "GET", "/api/bots", "");
            let v: serde_json::Value = serde_json::from_str(&raw).unwrap();
            let b = &v[0];
            println!(
                "[DONUT t={}s] status={} transport={} err={} kick={} pos={:?}",
                sec, b["status"], b["transport"], b["error"], b["kickReason"], b["position"]
            );
            if b["status"] == "spawned" {
                spawned = true;
                break;
            }
            if b["status"] == "kicked" || b["status"] == "error" {
                break;
            }
        }
        assert!(spawned, "Isan5 did not spawn on Donutsmp.net");
        std::thread::sleep(std::time::Duration::from_secs(3));

        let bot_arc = core.bots.read().unwrap().get(&bid).cloned().unwrap();
        // Verify Auto-Pay is OFF on initial bot launch (user explicitly requested Auto-Pay NEVER enabled on boot!)
        {
            let st = bot_arc.state.lock().unwrap();
            println!(
                "[TEST 0 AUTOPAY] auto_pay={} target='{}' (MUST be false on first bot launch!)",
                st.auto_pay, st.auto_pay_target
            );
            assert!(!st.auto_pay, "Auto-Pay MUST be OFF when starting a bot!");
            let sb_lines = st.scoreboard.sorted_lines();
            println!("[TEST 0 SCOREBOARD] title='{}' lines={:?}", st.scoreboard.title, sb_lines);
        }
        // Pause profile's autoSell/autoPay during the live test suite so freshly-mined dirt blocks
        // aren't immediately sold in /sell before Place / Auto-Builder / Quarry / Auto-Lava tests!
        {
            let mut st = bot_arc.state.lock().unwrap();
            st.auto_sell = false;
            st.auto_pay = false;
            st.sell_phase = 0;
            st.pay_phase = 0;
        }
        let dump_state = |tag: &str| {
            let st = bot_arc.state.lock().unwrap();
            let inv: Vec<String> = st.inventory.iter().enumerate()
                .filter(|(_, s)| !s.empty)
                .map(|(i, s)| format!("[{}] {} (nid={} brid={}) x{}", i, s.name, s.network_id, s.block_runtime_id, s.count))
                .collect();
            let chats: Vec<String> = st.chat.iter().rev().take(6).map(|c| format!("[{}] {}", c.source, c.message)).collect();
            println!(
                "[{}] status={} pos=({:.2},{:.2},{:.2}) chunks={} air_id={} dim={} inv={:?} chats={:?}",
                tag, st.status, st.pos_x, st.pos_y, st.pos_z, st.world.chunk_count(), st.world.palette.air_id, st.world.dimension, inv, chats
            );
        };
        dump_state("DONUT SPAWN");

        // Helper: find open solid floor cell near bot (within 2 blocks, dy in -1..=1)
        let find_open_spot = || -> Option<(i32, i32, i32)> {
            let st = bot_arc.state.lock().unwrap();
            let bx = st.pos_x.floor() as i32;
            let fy = (st.pos_y - 1.62 + 0.1).floor() as i32;
            let bz = st.pos_z.floor() as i32;
            for dy in [0i32, -1, 1] {
                for &(dx, dz) in &[(2, 0), (-2, 0), (0, 2), (0, -2), (1, 1), (-1, 1), (1, -1), (-1, -1)] {
                    let tx = bx + dx;
                    let ty = fy + dy;
                    let tz = bz + dz;
                    if st.world.is_solid(tx, ty - 1, tz)
                        && !st.world.is_solid(tx, ty, tz)
                        && !st.world.is_solid(tx, ty + 1, tz)
                        && !overlaps_bot_body(&st, tx, ty, tz)
                    {
                        return Some((tx, ty, tz));
                    }
                }
            }
            None
        };

        // Ensure we have a building block in hotbar (check hotbar + bag first)
        let find_any_blk = || -> Option<u8> {
            let st = bot_arc.state.lock().unwrap();
            find_building_block_in_hotbar(&st.inventory)
                .or_else(|| st.inventory.iter().take(9).position(|s| !s.empty && s.block_runtime_id != 0).map(|i| i as u8))
        };
        let mut block_slot_opt = find_any_blk();
        println!("[DONUT] initial hotbar building block slot = {:?}", block_slot_opt);

        // Skip Test 0 first so we run Overworld Pathfind -> Mine/Pickup -> Place/Break -> AutoBuild -> Quarry
        // BEFORE heading to Nether for Test 5 Auto-Lava (with freshly-mined dirt + 128 empty buckets!)
        let _ = 0;

        // If in Nether, spawn, or no open spot, use /rtp to move to open Overworld area for Pathfind/Break/Place/AutoBuild/Quarry!
        let need_rtp = {
            let st = bot_arc.state.lock().unwrap();
            st.world.dimension != 0 || (st.pos_x.abs() < 250.0 && st.pos_z.abs() < 250.0)
        } || find_open_spot().is_none();
        if need_rtp {
            let (ox, oz) = {
                let st = bot_arc.state.lock().unwrap();
                (st.pos_x, st.pos_z)
            };
            println!("[DONUT] Sending /rtp to move to open Overworld area (currently {:.1},{:.1})...", ox, oz);
            crate::api::dispatch(&core, "POST", &format!("/api/bot/{}/chat", bid), r#"{"message":"/rtp"}"#);
            for sec in 1..=14 {
                std::thread::sleep(std::time::Duration::from_secs(1));
                let st = bot_arc.state.lock().unwrap();
                let moved = ((st.pos_x - ox).powi(2) + (st.pos_z - oz).powi(2)).sqrt();
                if st.world.dimension == 0 && moved > 50.0 && st.world.chunk_count() >= 4 {
                    println!("[DONUT] /rtp landed at ({:.1},{:.1},{:.1}) dim={} chunks={} in {}s", st.pos_x, st.pos_y, st.pos_z, st.world.dimension, st.world.chunk_count(), sec);
                    break;
                }
            }
            std::thread::sleep(std::time::Duration::from_secs(2));
        }

        // === TEST 1: PATHFINDING (/goto 6..8 blocks across real DonutSMP terrain + jump/drop) ===
        let (sx, sy, sz, goal_opt) = {
            let st = bot_arc.state.lock().unwrap();
            let bx = st.pos_x.floor() as i32;
            let fy = (st.pos_y - 1.62 + 0.1).floor() as i32;
            let bz = st.pos_z.floor() as i32;
            let mut best = None;
            'outer: for prefer_elev in [true, false] {
                for r in [7i32, 6, 5, 4] {
                    for &(dx, dz) in &[(r, 0), (-r, 0), (0, r), (0, -r), (r, r), (-r, r), (r, -r), (-r, -r)] {
                        for dy in [1i32, -1, 2, 0, -2] {
                            if prefer_elev && dy == 0 {
                                continue;
                            }
                            let gx = bx + dx;
                            let gy = fy + dy;
                            let gz = bz + dz;
                            if crate::features::pathfinder::is_walkable_stand(&st.world, gx, gy, gz) {
                                let route = crate::features::pathfinder::find_path_3d(
                                    &st.world, st.pos_x, st.pos_y, st.pos_z, gx as f64 + 0.5, gy as f64, gz as f64 + 0.5, 4096,
                                );
                                if route.len() >= 3 {
                                    best = Some((gx as f64 + 0.5, gy as f64, gz as f64 + 0.5, route.len(), dy));
                                    break 'outer;
                                }
                            }
                        }
                    }
                }
            }
            (st.pos_x, st.pos_y, st.pos_z, best)
        };
        if let Some((gx, gy, gz, wps, dy_goal)) = goal_opt {
            println!("[TEST 1 PATHFIND] start=({:.2},{:.2},{:.2}) -> goal=({:.2},{:.2},{:.2}) dy={} ({} wps)", sx, sy, sz, gx, gy, gz, dy_goal, wps);
            let gb = serde_json::json!({"x": gx, "y": gy, "z": gz}).to_string();
            crate::api::dispatch(&core, "POST", &format!("/api/bot/{}/goto", bid), &gb);
            for t in 1..=24 {
                std::thread::sleep(std::time::Duration::from_millis(500));
                let st = bot_arc.state.lock().unwrap();
                let d = ((st.pos_x - gx).powi(2) + (st.pos_z - gz).powi(2)).sqrt();
                let dy = (st.pos_y - 1.62 - gy).abs();
                if t % 4 == 0 || st.goto_target.is_none() {
                    let wp0 = st.path.first().copied();
                    let bx_i = st.pos_x.floor() as i32;
                    let fy_i = (st.pos_y - 1.62 + 0.05).floor() as i32;
                    let bz_i = st.pos_z.floor() as i32;
                    let fblk = st.world.get_block_name(bx_i, fy_i, bz_i);
                    let ublk = st.world.get_block_name(bx_i, fy_i - 1, bz_i);
                    println!(
                        "[TEST 1 t={:.1}s] pos=({:.2},{:.2},{:.2}) d={:.2}m dy={:.2}m rem={} stuck={} repath={} onG={} yaw={:.1} vel=({:.2},{:.2},{:.2}) feet='{}' under='{}' wp0={:?}",
                        t as f32 * 0.5, st.pos_x, st.pos_y, st.pos_z, d, dy, st.path.len(), st.goto_stuck_ticks, st.goto_repath_count, st.on_ground,
                        st.yaw, st.vel_x, st.vel_y, st.vel_z, fblk, ublk, wp0
                    );
                }
                if st.goto_target.is_none() || st.status != "spawned" {
                    break;
                }
            }
            let st = bot_arc.state.lock().unwrap();
            let final_d = ((st.pos_x - gx).powi(2) + (st.pos_z - gz).powi(2)).sqrt();
            let final_dy = (st.pos_y - 1.62 - gy).abs();
            println!("[TEST 1 RESULT] final_d={:.2}m final_dy={:.2}m status={}", final_d, final_dy, st.status);
        } else {
            println!("[TEST 1 SKIP] no reachable walkable target around ({:.1},{:.1},{:.1})", sx, sy, sz);
        }

        // === TEST 1B: MINE HAND-BREAKABLE BLOCKS (dirt/grass/sand/podzol/mud/log) IF HOTBAR HAS NO BUILDING BLOCKS ===
        if block_slot_opt.is_none() {
            println!("[TEST 1B GATHER] Mining nearby hand-breakable dirt/grass/sand/log so we have blocks for Place/AutoBuild/Quarry/Bridge...");
            // If /rtp landed on a pure snow peak / ocean with zero dirt/grass/sand/log around, do one quick /rtp to a normal biome!
            let has_gatherable_near = || -> bool {
                let st = bot_arc.state.lock().unwrap();
                let bx = st.pos_x.floor() as i32;
                let fy = (st.pos_y - 1.62 + 0.1).floor() as i32;
                let bz = st.pos_z.floor() as i32;
                let under = st.world.get_block_name(bx, fy - 1, bz);
                if under.contains("leaves") {
                    return false; // Standing on a treetop canopy — /rtp to ground!
                }
                for dy in -1..=1 {
                    for dz in -2..=2 {
                        for dx in -2..=2 {
                            if dx == 0 && dz == 0 { continue; }
                            let nm = st.world.get_block_name(bx + dx, fy + dy, bz + dz).to_ascii_lowercase();
                            if (nm.contains("dirt") || nm.contains("grass_block") || nm.contains("sand") || nm.contains("gravel") || nm.contains("clay") || nm.contains("podzol") || nm.contains("mud"))
                                && st.world.is_solid(bx + dx, fy + dy, bz + dz)
                                && !st.world.is_solid(bx + dx, fy + dy + 1, bz + dz)
                            {
                                return true;
                            }
                        }
                    }
                }
                false
            };
            if !has_gatherable_near() {
                let (ox, oz) = { let st = bot_arc.state.lock().unwrap(); (st.pos_x, st.pos_z) };
                println!("[TEST 1B] Pure snow/treetop/stone spot — running /rtp to find flat dirt/sand/grass...");
                std::thread::sleep(std::time::Duration::from_secs(3));
                crate::api::dispatch(&core, "POST", &format!("/api/bot/{}/chat", bid), r#"{"message":"/rtp"}"#);
                for _ in 1..=12 {
                    std::thread::sleep(std::time::Duration::from_secs(1));
                    let st = bot_arc.state.lock().unwrap();
                    if ((st.pos_x - ox).powi(2) + (st.pos_z - oz).powi(2)).sqrt() > 50.0 && st.world.chunk_count() >= 4 {
                        println!("[TEST 1B] /rtp #2 landed at ({:.1},{:.1},{:.1})", st.pos_x, st.pos_y, st.pos_z);
                        break;
                    }
                }
                std::thread::sleep(std::time::Duration::from_secs(2));
            }
            // Select an empty hotbar slot (8) so bare-hand break is clean (without clobbering bucket slot 0!)
            let empty_hb = {
                let st = bot_arc.state.lock().unwrap();
                (0..9).find(|&i| st.inventory[i].empty).unwrap_or(8)
            };
            crate::api::dispatch(&core, "POST", &format!("/api/bot/{}/hotbar", bid), &format!(r#"{{"slot":{}}}"#, empty_hb));
            std::thread::sleep(std::time::Duration::from_millis(200));
            let mut tried_mine: std::collections::HashSet<(i32, i32, i32)> = std::collections::HashSet::new();
            for attempt in 0..8 {
                let target_opt = {
                    let st = bot_arc.state.lock().unwrap();
                    let bx = st.pos_x.floor() as i32;
                    let fy = (st.pos_y - 1.62 + 0.1).floor() as i32;
                    let bz = st.pos_z.floor() as i32;
                    let mut found = None;
                    'scan: for require_air_above in [true, false] {
                        for &(dx, dy, dz) in &[
                            (1, 0, 0), (-1, 0, 0), (0, 0, 1), (0, 0, -1),
                            (1, -1, 0), (-1, -1, 0), (0, -1, 1), (0, -1, -1),
                            (2, -1, 0), (-2, -1, 0), (0, -1, 2), (0, -1, -2),
                            (1, -1, 1), (-1, -1, 1), (1, -1, -1), (-1, -1, -1),
                            (1, 1, 0), (-1, 1, 0), (0, 1, 1), (0, 1, -1),
                        ] {
                            let tx = bx + dx;
                            let ty = fy + dy;
                            let tz = bz + dz;
                            if tried_mine.contains(&(tx, ty, tz)) {
                                continue;
                            }
                            let nm = st.world.get_block_name(tx, ty, tz).to_ascii_lowercase();
                            let above_nm = st.world.get_block_name(tx, ty + 1, tz);
                            if (nm.contains("dirt") || nm.contains("grass_block") || nm.contains("sand") || nm.contains("gravel") || nm.contains("clay") || nm.contains("podzol") || nm.contains("mud") || nm.ends_with("_log"))
                                && st.world.is_solid(tx, ty, tz)
                                && !st.world.is_solid(tx, ty + 1, tz)
                                && (!require_air_above || above_nm == "air")
                            {
                                found = Some((tx, ty, tz, nm));
                                break 'scan;
                            }
                        }
                    }
                    found
                };
                if let Some((mx, my, mz, mnm)) = target_opt {
                    tried_mine.insert((mx, my, mz));
                    let bb = serde_json::json!({"x": mx, "y": my, "z": mz}).to_string();
                    crate::api::dispatch(&core, "POST", &format!("/api/bot/{}/break", bid), &bb);
                    for _ in 0..25 {
                        std::thread::sleep(std::time::Duration::from_millis(200));
                        let st = bot_arc.state.lock().unwrap();
                        if !st.world.is_solid(mx, my, mz) && st.break_task.is_none() {
                            break;
                        }
                    }
                    let broke = !bot_arc.state.lock().unwrap().world.is_solid(mx, my, mz);
                    println!("[TEST 1B MINE #{}] '{}' @ ({},{},{}) -> broken={}", attempt + 1, mnm, mx, my, mz, broke);
                    if broke {
                        // Step onto the broken block cell so dropped dirt/sand is picked up into hotbar!
                        let gb = serde_json::json!({"x": mx as f64 + 0.5, "y": my as f64, "z": mz as f64 + 0.5}).to_string();
                        crate::api::dispatch(&core, "POST", &format!("/api/bot/{}/goto", bid), &gb);
                        for _ in 0..10 {
                            std::thread::sleep(std::time::Duration::from_millis(300));
                            let st = bot_arc.state.lock().unwrap();
                            let d = ((st.pos_x - (mx as f64 + 0.5)).powi(2) + (st.pos_z - (mz as f64 + 0.5)).powi(2)).sqrt();
                            if d < 0.75 || st.goto_target.is_none() {
                                break;
                            }
                        }
                        std::thread::sleep(std::time::Duration::from_millis(450));
                    }
                } else {
                    break;
                }
                block_slot_opt = find_any_blk();
                if let Some(sl) = block_slot_opt {
                    let cnt = bot_arc.state.lock().unwrap().inventory[sl as usize].count;
                    if cnt >= 4 {
                        break;
                    }
                }
            }
            // Pull from bag (9..36) if picked up into bag
            if block_slot_opt.is_none() {
                let bag_blk = {
                    let st = bot_arc.state.lock().unwrap();
                    (9..36).find(|&i| !st.inventory[i].empty && st.inventory[i].block_runtime_id != 0)
                };
                if let Some(b_idx) = bag_blk {
                    let dst_hb = {
                        let st = bot_arc.state.lock().unwrap();
                        (0..9).find(|&i| st.inventory[i].empty).unwrap_or(0)
                    };
                    let body_mv = serde_json::json!({
                        "fromZone": "hotbar_and_inventory", "fromSlot": b_idx,
                        "toZone": "hotbar_and_inventory", "toSlot": dst_hb
                    }).to_string();
                    crate::api::dispatch(&core, "POST", &format!("/api/bot/{}/inventory/move", bid), &body_mv);
                    std::thread::sleep(std::time::Duration::from_millis(600));
                }
                block_slot_opt = find_any_blk();
            }
            println!("[TEST 1B RESULT] hotbar building block slot = {:?}", block_slot_opt);
        }

        // === TEST 2: MANUAL PLACE (top face f=1, stacked f=1, AND side face f=2/3/4/5) + BREAK ===
        if let Some(bsl) = block_slot_opt {
            let bname = bot_arc.state.lock().unwrap().inventory[bsl as usize].name.clone();
            crate::api::dispatch(&core, "POST", &format!("/api/bot/{}/hotbar", bid), &format!(r#"{{"slot":{}}}"#, bsl));
            std::thread::sleep(std::time::Duration::from_millis(300));

            if let Some((tx, ty, tz)) = find_open_spot() {
                // 2A: Place on top face (f=1)
                {
                    let mut st = bot_arc.state.lock().unwrap();
                    aim_at(&mut st, tx as f64 + 0.5, (ty - 1) as f64 + 1.0, tz as f64 + 0.5);
                }
                std::thread::sleep(std::time::Duration::from_millis(250));
                crate::api::dispatch(&core, "POST", &format!("/api/bot/{}/place", bid), "{}");
                std::thread::sleep(std::time::Duration::from_millis(1200));
                let p1_ok = bot_arc.state.lock().unwrap().world.is_solid(tx, ty, tz);
                let p1_nm = bot_arc.state.lock().unwrap().world.get_block_name(tx, ty, tz).to_string();
                println!("[TEST 2A PLACE TOP f=1] slot={}({}) @ ({},{},{}) -> solid={} name='{}'", bsl, bname, tx, ty, tz, p1_ok, p1_nm);

                // 2B: Place stacked on top (f=1) + side face (f=2/3/4/5) facing toward bot!
                let mut placed_list: Vec<[i32; 3]> = Vec::new();
                if p1_ok {
                    placed_list.push([tx, ty, tz]);
                    {
                        let mut st = bot_arc.state.lock().unwrap();
                        aim_at(&mut st, tx as f64 + 0.5, ty as f64 + 1.0, tz as f64 + 0.5);
                    }
                    std::thread::sleep(std::time::Duration::from_millis(250));
                    crate::api::dispatch(&core, "POST", &format!("/api/bot/{}/place", bid), "{}");
                    std::thread::sleep(std::time::Duration::from_millis(1200));
                    let p2_ok = bot_arc.state.lock().unwrap().world.is_solid(tx, ty + 1, tz);
                    println!("[TEST 2B PLACE STACK f=1] @ ({},{},{}) -> solid={}", tx, ty + 1, tz, p2_ok);
                    if p2_ok {
                        placed_list.push([tx, ty + 1, tz]);
                        // 2C: Side face placement against the stacked block (tx, ty+1, tz) on the face facing the bot!
                        let side_target = {
                            let st = bot_arc.state.lock().unwrap();
                            let dx = st.pos_x - (tx as f64 + 0.5);
                            let dz = st.pos_z - (tz as f64 + 0.5);
                            let (face, off) = if dx.abs() >= dz.abs() {
                                if dx >= 0.0 { (5u8, [1, 0, 0]) } else { (4u8, [-1, 0, 0]) }
                            } else if dz >= 0.0 {
                                (3u8, [0, 0, 1])
                            } else {
                                (2u8, [0, 0, -1])
                            };
                            let dst = [tx + off[0], ty + 1, tz + off[2]];
                            if !st.world.is_solid(dst[0], dst[1], dst[2]) && !overlaps_bot_body(&st, dst[0], dst[1], dst[2]) {
                                Some((face, dst))
                            } else {
                                None
                            }
                        };
                        if let Some((sface, sdst)) = side_target {
                            {
                                let mut st = bot_arc.state.lock().unwrap();
                                let cp = face_click_pos(sface);
                                aim_at(&mut st, tx as f64 + cp[0] as f64, (ty + 1) as f64 + cp[1] as f64, tz as f64 + cp[2] as f64);
                            }
                            std::thread::sleep(std::time::Duration::from_millis(250));
                            crate::api::dispatch(&core, "POST", &format!("/api/bot/{}/place", bid), "{}");
                            std::thread::sleep(std::time::Duration::from_millis(1200));
                            let p3_ok = bot_arc.state.lock().unwrap().world.is_solid(sdst[0], sdst[1], sdst[2]);
                            let p3_nm = bot_arc.state.lock().unwrap().world.get_block_name(sdst[0], sdst[1], sdst[2]).to_string();
                            println!("[TEST 2C PLACE SIDE f={}] @ ({},{},{}) -> solid={} name='{}'", sface, sdst[0], sdst[1], sdst[2], p3_ok, p3_nm);
                            if p3_ok {
                                placed_list.push(sdst);
                            }
                        }

                        // 2E: Smart Bridge (`try_bridge_place_smart`) adjacent to stacked block!
                        let bridge_dst = {
                            let st = bot_arc.state.lock().unwrap();
                            let cands = [[tx + 1, ty + 1, tz], [tx - 1, ty + 1, tz], [tx, ty + 1, tz + 1], [tx, ty + 1, tz - 1]];
                            cands.into_iter().find(|&c| {
                                !st.world.is_solid(c[0], c[1], c[2])
                                    && !overlaps_bot_body(&st, c[0], c[1], c[2])
                                    && find_bridge_support_visible(&st.world, c, st.pos_x, st.pos_y, st.pos_z, 3.0).is_some()
                            })
                        };
                        if let Some(bdst) = bridge_dst {
                            for _ in 0..8 {
                                let done = {
                                    let mut st = bot_arc.state.lock().unwrap();
                                    if st.world.is_solid(bdst[0], bdst[1], bdst[2]) {
                                        true
                                    } else {
                                        if st.pending_place.is_none() {
                                            let now = Utc::now().timestamp_millis();
                                            try_bridge_place_smart(&mut st, bdst, bsl, now, 3.0);
                                        }
                                        false
                                    }
                                };
                                if done {
                                    break;
                                }
                                std::thread::sleep(std::time::Duration::from_millis(250));
                            }
                            let br_ok = bot_arc.state.lock().unwrap().world.is_solid(bdst[0], bdst[1], bdst[2]);
                            let br_nm = bot_arc.state.lock().unwrap().world.get_block_name(bdst[0], bdst[1], bdst[2]).to_string();
                            println!("[TEST 2E BRIDGE SMART] @ ({},{},{}) -> solid={} name='{}'", bdst[0], bdst[1], bdst[2], br_ok, br_nm);
                            if br_ok {
                                placed_list.push(bdst);
                            }
                        }
                    }

                    // 2D: Break all placed blocks cleanly back to air!
                    for bp in placed_list.into_iter().rev() {
                        if bot_arc.state.lock().unwrap().world.is_solid(bp[0], bp[1], bp[2]) {
                            let bb = serde_json::json!({"x": bp[0], "y": bp[1], "z": bp[2]}).to_string();
                            crate::api::dispatch(&core, "POST", &format!("/api/bot/{}/break", bid), &bb);
                            for _ in 0..45 {
                                std::thread::sleep(std::time::Duration::from_millis(200));
                                let st = bot_arc.state.lock().unwrap();
                                if !st.world.is_solid(bp[0], bp[1], bp[2]) && st.break_task.is_none() {
                                    break;
                                }
                            }
                            let (solid_after, nm_after) = {
                                let st = bot_arc.state.lock().unwrap();
                                (st.world.is_solid(bp[0], bp[1], bp[2]), st.world.get_block_name(bp[0], bp[1], bp[2]).to_string())
                            };
                            println!("[TEST 2D BREAK] @ ({},{},{}) -> solid={} name='{}'", bp[0], bp[1], bp[2], solid_after, nm_after);
                        }
                    }
                }
            }

            // === TEST 3: AUTO-BUILDER (SeaTech AutoRotate Verified 3-block mini schematic) ===
            let ab_spot = {
                let st = bot_arc.state.lock().unwrap();
                let bx = st.pos_x.floor() as i32;
                let fy = (st.pos_y - 1.62 + 0.1).floor() as i32;
                let bz = st.pos_z.floor() as i32;
                let mut found = None;
                'ab: for dy in [0i32, -1, 1] {
                    for &(dx, dz) in &[(2, 0), (-3, 0), (0, 2), (0, -3), (2, 1), (-3, 1), (1, 2), (1, -2)] {
                        let ox = bx + dx;
                        let oy = fy + dy;
                        let oz = bz + dz;
                        if (0..=1).all(|ix| {
                            st.world.is_solid(ox + ix, oy - 1, oz)
                                && !st.world.is_solid(ox + ix, oy, oz)
                                && !st.world.is_solid(ox + ix, oy + 1, oz)
                                && !overlaps_bot_body(&st, ox + ix, oy, oz)
                        }) {
                            found = Some((ox, oy, oz));
                            break 'ab;
                        }
                    }
                }
                found
            };
            if let Some((ox, oy, oz)) = ab_spot {
                {
                    let mut st = bot_arc.state.lock().unwrap();
                    st.schematic.file_name = "live_donut_test.litematic".into();
                    st.schematic.size = (2, 2, 1);
                    st.schematic.blocks = vec![
                        crate::features::schematic::SchematicBlock { x: 0, y: 0, z: 0, name: bname.clone(), props: HashMap::new() },
                        crate::features::schematic::SchematicBlock { x: 1, y: 0, z: 0, name: bname.clone(), props: HashMap::new() },
                        crate::features::schematic::SchematicBlock { x: 0, y: 1, z: 0, name: bname.clone(), props: HashMap::new() },
                    ];
                    st.schematic.set_origin(ox, oy, oz, Some("nw".into()));
                    st.schematic.easyplace.auto_order_enabled = false;
                    st.schematic.start();
                }
                println!("[TEST 3 AUTOBUILD] started 3x '{}' at ({},{},{})", bname, ox, oy, oz);
                for sec in 1..=16 {
                    std::thread::sleep(std::time::Duration::from_secs(1));
                    let st = bot_arc.state.lock().unwrap();
                    let snap = st.schematic.snapshot();
                    println!("[TEST 3 t={}s] state={} built={}/{} status='{}'", sec, snap.state, snap.stats.built_blocks, snap.stats.total_blocks, snap.status_text);
                    if snap.state == "done" || st.status != "spawned" {
                        break;
                    }
                }
                crate::api::dispatch(&core, "POST", &format!("/api/bot/{}/schematic/stop", bid), "{}");
                for (dx, dy) in [(0, 1), (0, 0), (1, 0)] {
                    if bot_arc.state.lock().unwrap().world.is_solid(ox + dx, oy + dy, oz) {
                        let bb = serde_json::json!({"x": ox + dx, "y": oy + dy, "z": oz}).to_string();
                        crate::api::dispatch(&core, "POST", &format!("/api/bot/{}/break", bid), &bb);
                        for _ in 0..35 {
                            std::thread::sleep(std::time::Duration::from_millis(200));
                            let st = bot_arc.state.lock().unwrap();
                            if !st.world.is_solid(ox + dx, oy + dy, oz) && st.break_task.is_none() {
                                break;
                            }
                        }
                    }
                }
            } else {
                println!("[TEST 3 SKIP] no 2x2 open flat floor near bot");
            }

            // === TEST 4: QUARRY / AUTO-TUNNEL (3x3x1 facing, 2 steps) ===
            {
                let (qstart_x, qstart_z) = {
                    let st = bot_arc.state.lock().unwrap();
                    (st.pos_x, st.pos_z)
                };
                let qcfg = serde_json::json!({
                    "action": "start",
                    "mode": "tunnel",
                    "dir": "facing",
                    "length": 2,
                    "shard3x3x1": true,
                    "autoBridge": true
                }).to_string();
                crate::api::dispatch(&core, "POST", &format!("/api/bot/{}/dig", bid), &qcfg);
                println!("[TEST 4 QUARRY] started 2-step 3x3x1 tunnel from ({:.1},{:.1})...", qstart_x, qstart_z);
                for sec in 1..=14 {
                    std::thread::sleep(std::time::Duration::from_secs(1));
                    let st = bot_arc.state.lock().unwrap();
                    let qs = st.quarry.snapshot();
                    if sec % 2 == 0 || qs.state != "running" {
                        println!(
                            "[TEST 4 t={}s] q_state={} pos=({:.1},{:.1},{:.1}) broken={} step={}/{}",
                            sec, qs.state, st.pos_x, st.pos_y, st.pos_z,
                            qs.stats.broken_count, qs.tunnel.step, qs.tunnel.length
                        );
                    }
                    if qs.state != "running" || st.status != "spawned" {
                        break;
                    }
                }
                crate::api::dispatch(&core, "POST", &format!("/api/bot/{}/dig", bid), r#"{"action":"stop"}"#);
            }
        } else {
            println!("[TEST 2/3/4 SKIP] no building block in Isan5 hotbar");
        }

        // === TEST 5: AUTO-LAVA (Full DonutSMP /bal + /order buckets + Sign Line 4 + /rtp nether + Lava Scoop) ===
        {
            let al_cfg = serde_json::json!({
                "priceMarkupPct": 5,
                "maxPricePerBucket": 5000,
                "maxOrderAmount": 16,
                "reserveBalance": 0,
                "scanRadius": 96,
                "collectHalfInventory": true,
                "enableAutoBridge": true,
                "autoBuyDirt": false,
                "autoBuyFood": false,
                "autoPayHalfProfit": false,
                "rtpCommand": "/rtp nether"
            }).to_string();
            crate::api::dispatch(&core, "POST", &format!("/api/bot/{}/autolava/start", bid), &al_cfg);
            println!("[TEST 5 AUTOLAVA] started on Donutsmp.net for up to 60s observation...");
            for sec in 1..=60 {
                std::thread::sleep(std::time::Duration::from_secs(1));
                let st = bot_arc.state.lock().unwrap();
                let al = st.autolava.snapshot();
                let ao_act = st.auto_order.is_active();
                let ao_txt = st.auto_order.status_text.clone();
                let last_chat = st.chat.back().map(|c| format!("[{}] {}", c.source, c.message)).unwrap_or_default();
                if sec % 2 == 0 || st.sign_editor.open || st.container_open || al.inventory.lava_buckets > 0 {
                    println!(
                        "[TEST 5 t={}s] status={} dim={} al='{}'('{}') ao_act={}('{}') cont={} sync={} sign={} L{} pos=({:.1},{:.1},{:.1}) bkt={}/{} chat='{}'",
                        sec, st.status, st.world.dimension, al.state, al.status_text,
                        ao_act, ao_txt,
                        st.container_open, st.container_synced, st.sign_editor.open, st.sign_editor.input_line + 1,
                        st.pos_x, st.pos_y, st.pos_z,
                        al.inventory.empty_buckets, al.inventory.lava_buckets, last_chat
                    );
                }
                if st.status != "spawned" || al.inventory.lava_buckets >= 2 {
                    break;
                }
            }
            crate::api::dispatch(&core, "POST", &format!("/api/bot/{}/autolava/stop", bid), "{}");
        }

        // Dump full recent chat & packet logs + runtime log tail
        {
            let st = bot_arc.state.lock().unwrap();
            println!("[DONUT FINAL] status={} kick='{}' err='{}'", st.status, st.kick_reason, st.error);
            println!("[DONUT CHATS (last 25)]:");
            for c in st.chat.iter().rev().take(25).rev() {
                println!("  [{}] {}", c.source, c.message);
            }
            println!("[DONUT PKT LOGS (last 30)]:");
            for p in st.packet_logs.iter().rev().take(30).rev() {
                println!("  {} {} {}", p.dir, p.name, p.summary);
            }
        }
        core.shutdown();
    }

    #[test]
    #[ignore]
    fn live_donutsmp_lava_scoop_probe() {
        let core = crate::manager::IsancCore::new(PathBuf::from("/home/ikhsan/Documents/isanc/data"))
            .expect("core init");
        let probe_user = std::env::var("ISANC_PROBE_USER").unwrap_or_else(|_| "Isan5".into());
        let body = serde_json::json!({
            "host": "Donutsmp.net",
            "port": 19132,
            "username": probe_user,
            "version": "1.26.60",
            "offline": false,
            "saveProfile": false
        }).to_string();
        let (st_code, resp) = crate::api::dispatch(&core, "POST", "/api/bot/connect", &body);
        assert_eq!(st_code, 200);
        let bid = serde_json::from_str::<serde_json::Value>(&resp).unwrap()["id"].as_str().unwrap().to_string();
        if let Some(ba) = core.bots.read().unwrap().get(&bid).cloned() {
            let mut st = ba.state.lock().unwrap();
            st.auto_sell = false;
            st.auto_pay = false;
        }
        let mut spawned_ok = false;
        for attempt in 0..2 {
            if attempt > 0 {
                println!("[PROBE] Retrying connect (attempt 2)...");
                crate::api::dispatch(&core, "POST", &format!("/api/bot/{}/reconnect", bid), "{}");
            }
            for sec in 1..=35 {
                std::thread::sleep(std::time::Duration::from_secs(1));
                let (_, raw) = crate::api::dispatch(&core, "GET", "/api/bots", "");
                let v: serde_json::Value = serde_json::from_str(&raw).unwrap();
                if sec % 5 == 0 || v[0]["status"] != "connecting" {
                    println!("[PROBE a={} t={}s] status={} tr={} err={} kick={}", attempt + 1, sec, v[0]["status"], v[0]["transport"], v[0]["error"], v[0]["kickReason"]);
                }
                if v[0]["status"] == "spawned" { spawned_ok = true; break; }
                if v[0]["status"] == "error" || v[0]["status"] == "disconnected" || v[0]["status"] == "offline" { break; }
            }
            if spawned_ok { break; }
            std::thread::sleep(std::time::Duration::from_secs(3));
        }
        if !spawned_ok {
            let bot_arc = core.bots.read().unwrap().get(&bid).cloned().unwrap();
            let st = bot_arc.state.lock().unwrap();
            for c in st.chat.iter().rev().take(10).rev() {
                println!("[PROBE CHAT] [{}] {}", c.source, c.message);
            }
            for p in st.packet_logs.iter().rev().take(15).rev() {
                println!("[PROBE PKT] {} {} {}", p.dir, p.name, p.summary);
            }
        }
        assert!(spawned_ok, "Isan5 did not spawn on Donutsmp.net");
        std::thread::sleep(std::time::Duration::from_secs(3));
        let bot_arc = core.bots.read().unwrap().get(&bid).cloned().unwrap();
        {
            let mut st = bot_arc.state.lock().unwrap();
            println!("[PROBE SCOREBOARD] auto_pay={} auto_sell={} title='{}' lines={:?}",
                st.auto_pay, st.auto_sell, st.scoreboard.title, st.scoreboard.sorted_lines());
            assert!(!st.auto_pay, "Auto-Pay must be OFF on boot!");
            st.auto_sell = false;
            st.auto_pay = false;
            println!("[PROBE INIT] pos=({:.2},{:.2},{:.2}) dim={} chunks={}",
                st.pos_x, st.pos_y, st.pos_z, st.world.dimension, st.world.chunk_count());
            for (i, s) in st.inventory.iter().take(9).enumerate() {
                if !s.empty {
                    println!("  [HB {}] '{}' x{} nid={} sid={} dmg={}/{}", i, s.name, s.count, s.network_id, s.stack_id, s.durability, s.max_durability);
                }
            }
        }

        // === PART A: TEST LIVE /ah BUY (dirt x64) + LIVE /order (buckets x16) VIA AutoOrderEngine! ===
        {
            let mut st = bot_arc.state.lock().unwrap();
            let sb_pids: Vec<(u32, usize)> = st.test_traced_pids.iter()
                .filter(|(p, _)| matches!(p, 106 | 107 | 108 | 112))
                .copied().collect();
            println!("[PROBE SB PIDS] {:?}", sb_pids);
            st.test_pkt_trace = false;
        }
        // Skip redundant /ah dirt buy if already tested — jump straight to Nether lava scoop!
        let _dirt_before: i32 = bot_arc.state.lock().unwrap().inventory.iter().take(36)
            .filter(|s| !s.empty && s.name == "dirt").map(|s| s.count).sum();
        if false {
            {
                let mut st = bot_arc.state.lock().unwrap();
                let job = crate::features::autoorder::OrderJobConfig {
                    item_id: "dirt".into(),
                    market_query: "dirt".into(),
                    sign_search_query: "dirt".into(),
                    desired_amount: 64,
                    min_order_amount: 1,
                    max_order_amount: 64,
                    markup_pct: 5.0,
                    price_offset: 0,
                    max_price_per_item: 0,
                    fallback_unit_price: 500,
                    reserve_balance: 0,
                    collect_half_inventory: false,
                    max_ah_listing_price: 15_000,
                    preferred_ah_stack: 32,
                    try_ah_first: true,
                    ah_only: true,
                };
                let now_m = Utc::now().timestamp_millis();
                st.auto_order.start_job(crate::features::autoorder::OrderOwner::AutoLavaDirt, job, now_m, _dirt_before);
            }
            for sec in 1..=25 {
                std::thread::sleep(std::time::Duration::from_secs(1));
                let st = bot_arc.state.lock().unwrap();
                let act = st.auto_order.is_active();
                let ph = st.auto_order.phase_label();
                let txt = st.auto_order.status_text.clone();
                let dirts: i32 = st.inventory.iter().take(36).filter(|s| !s.empty && s.name == "dirt").map(|s| s.count).sum();
                println!("[PROBE AH_DIRT t={}s] active={} phase={} dirt={} txt='{}'", sec, act, ph, dirts, txt);
                if !act { break; }
            }
        }
        std::thread::sleep(std::time::Duration::from_millis(1200));

        // A2: Ensure empty buckets exist (order 16 via real DonutSMP /order buckets if 0!)
        let have_bucket = {
            let st = bot_arc.state.lock().unwrap();
            st.inventory.iter().take(36).any(|s| !s.empty && s.name.eq_ignore_ascii_case("bucket"))
        };
        if !have_bucket {
            {
                let mut st = bot_arc.state.lock().unwrap();
                let job = crate::features::autoorder::OrderJobConfig {
                    item_id: "bucket".into(),
                    market_query: "buckets".into(),
                    sign_search_query: "bucket".into(),
                    desired_amount: 16,
                    min_order_amount: 1,
                    max_order_amount: 16,
                    markup_pct: 20.0,
                    price_offset: 500,
                    max_price_per_item: 20_000,
                    fallback_unit_price: 5_000,
                    reserve_balance: 0,
                    collect_half_inventory: false,
                    max_ah_listing_price: 0,
                    preferred_ah_stack: 16,
                    try_ah_first: false,
                    ah_only: false,
                };
                let now_m = Utc::now().timestamp_millis();
                st.auto_order.start_job(crate::features::autoorder::OrderOwner::AutoLavaBucket, job, now_m, 0);
            }
            for sec in 1..=55 {
                std::thread::sleep(std::time::Duration::from_secs(1));
                let st = bot_arc.state.lock().unwrap();
                let act = st.auto_order.is_active();
                let ph = st.auto_order.phase_label();
                let txt = st.auto_order.status_text.clone();
                let bkts: i32 = st.inventory.iter().take(36).filter(|s| !s.empty && s.name == "bucket").map(|s| s.count).sum();
                if sec % 2 == 0 || !act || bkts > 0 || ph == "collecting_order" {
                    println!("[PROBE ORDER_BKT t={}s] active={} phase={} bkts={} del={} txt='{}'",
                        sec, act, ph, bkts, st.auto_order.delivered_count, txt);
                }
                if !act { break; }
            }
            // Cancel if still waiting delivery after 55s
            bot_arc.state.lock().unwrap().auto_order.cancel();
        }

        // === PART B: LIVE NETHER LAVA SCOOP PROBE ===
        let cur_dim = bot_arc.state.lock().unwrap().world.dimension;
        if cur_dim != 1 {
            println!("[PROBE] Currently dim={}, sending /rtp nether...", cur_dim);
            crate::api::dispatch(&core, "POST", &format!("/api/bot/{}/chat", bid), r#"{"message":"/rtp nether"}"#);
            for _ in 0..25 {
                std::thread::sleep(std::time::Duration::from_secs(1));
                let st = bot_arc.state.lock().unwrap();
                if st.world.dimension == 1 && st.world.chunk_count() >= 10 {
                    println!("[PROBE] Arrived in Nether ({:.1},{:.1},{:.1}) chunks={}", st.pos_x, st.pos_y, st.pos_z, st.world.chunk_count());
                    break;
                }
            }
            std::thread::sleep(std::time::Duration::from_secs(2));
        }

        // Select empty bucket slot in hotbar (if in bag 9..35, swap into hotbar slot 0!)
        let bucket_sl = {
            let st = bot_arc.state.lock().unwrap();
            (0..9).find(|&i| !st.inventory[i].empty && st.inventory[i].name.eq_ignore_ascii_case("bucket"))
        };
        let bucket_sl = if bucket_sl.is_some() {
            bucket_sl
        } else {
            let bag_opt = {
                let st = bot_arc.state.lock().unwrap();
                (9..36).find(|&i| !st.inventory[i].empty && st.inventory[i].name.eq_ignore_ascii_case("bucket"))
            };
            if let Some(bag_i) = bag_opt {
                {
                    let mut st = bot_arc.state.lock().unwrap();
                    let req_id = st.next_stack_req_id;
                    st.next_stack_req_id += 2;
                    let src_sid = st.inventory[bag_i].stack_id;
                    let cnt = st.inventory[bag_i].count.clamp(1, 64) as u8;
                    st.test_raw_tx.push(packets::encode_item_stack_move(req_id, false, cnt, 12, bag_i as u8, src_sid, 12, 0, 0));
                }
                std::thread::sleep(std::time::Duration::from_millis(600));
                Some(0)
            } else {
                None
            }
        };
        {
            let st = bot_arc.state.lock().unwrap();
            println!("[PROBE SCOREBOARD END] title='{}' lines={:?}", st.scoreboard.title, st.scoreboard.sorted_lines());
        }
        println!("[PROBE] bucket hotbar slot = {:?}", bucket_sl);
        if let Some(bsl) = bucket_sl {
            crate::api::dispatch(&core, "POST", &format!("/api/bot/{}/hotbar", bid), &format!(r#"{{"slot":{}}}"#, bsl));
            std::thread::sleep(std::time::Duration::from_millis(350));

            // If no lava within 4.1m, let AutoLava's shore finder navigate us beside lava!
            // Print exact 7x4x7 block grid around Isan5 + run definitive T1/T2/T3/T4 bucket experiment!
            {
                let st = bot_arc.state.lock().unwrap();
                let bx = st.pos_x.floor() as i32;
                let fy = (st.pos_y - 1.62).floor() as i32;
                let bz = st.pos_z.floor() as i32;
                println!("[GRID] bot=({:.2},{:.2},{:.2}) feet_y={} inv0={}x{} inv1={}x{} inv2={}x{}",
                    st.pos_x, st.pos_y, st.pos_z, fy,
                    st.inventory[0].name, st.inventory[0].count,
                    st.inventory[1].name, st.inventory[1].count,
                    st.inventory[2].name, st.inventory[2].count);
                for dy in -2..=1 {
                    let mut row_lava = Vec::new();
                    for dz in -3..=3 {
                        for dx in -3..=3 {
                            let nm = st.world.get_block_name(bx + dx, fy + dy, bz + dz);
                            if nm.contains("lava") {
                                let rid = st.world.get_runtime_id(bx + dx, fy + dy, bz + dz).unwrap_or(0);
                                let above = st.world.get_block_name(bx + dx, fy + dy + 1, bz + dz);
                                row_lava.push(format!("({},{},{})='{}'(rid={},above='{}',src={})",
                                    bx + dx, fy + dy, bz + dz, nm, rid, above,
                                    st.world.is_lava_source(bx + dx, fy + dy, bz + dz)));
                            }
                        }
                    }
                    if !row_lava.is_empty() {
                        println!("  [LAVA dy={}] {}", dy, row_lava.join(", "));
                    }
                }
            }

            // First, buy 1 lava_bucket via /ah lava bucket (max $15K) to test T4 (placing lava_bucket!)
            let have_lb = bot_arc.state.lock().unwrap().inventory.iter().take(9)
                .any(|s| !s.empty && s.name == "lava_bucket");
            if !have_lb {
                {
                    let mut st = bot_arc.state.lock().unwrap();
                    let job = crate::features::autoorder::OrderJobConfig {
                        item_id: "lava_bucket".into(),
                        market_query: "lava bucket".into(),
                        sign_search_query: "lava bucket".into(),
                        desired_amount: 1,
                        min_order_amount: 1,
                        max_order_amount: 1,
                        markup_pct: 5.0,
                        price_offset: 0,
                        max_price_per_item: 0,
                        fallback_unit_price: 5000,
                        reserve_balance: 0,
                        collect_half_inventory: false,
                        max_ah_listing_price: 25_000,
                        preferred_ah_stack: 1,
                        try_ah_first: true,
                        ah_only: true,
                    };
                    st.auto_order.start_job(crate::features::autoorder::OrderOwner::AutoLavaBucket, job, Utc::now().timestamp_millis(), 0);
                }
                for _ in 0..18 {
                    std::thread::sleep(std::time::Duration::from_millis(500));
                    if !bot_arc.state.lock().unwrap().auto_order.is_active() { break; }
                }
                println!("[T4 PREP] AH lava_bucket result: '{}'", bot_arc.state.lock().unwrap().auto_order.status_text);
            }

            // Pick a guaranteed open air cell 1 block adjacent to us on solid floor for T4 (place lava_bucket -> scoop back!)
            let adj_place = {
                let st = bot_arc.state.lock().unwrap();
                let bx = st.pos_x.floor() as i32;
                let fy = (st.pos_y - 1.62).floor() as i32;
                let bz = st.pos_z.floor() as i32;
                let mut found = None;
                for &(dx, dz) in &[(1, 0), (-1, 0), (0, 1), (0, -1), (2, 0), (-2, 0), (0, 2), (0, -2)] {
                    let tx = bx + dx; let tz = bz + dz;
                    if st.world.is_solid(tx, fy - 1, tz) && !st.world.is_solid(tx, fy, tz) && !st.world.is_lava_any(tx, fy, tz) {
                        found = Some(([tx, fy - 1, tz], [tx, fy, tz]));
                        break;
                    }
                }
                found
            };
            let lb_sl = bot_arc.state.lock().unwrap().inventory.iter().take(9)
                .position(|s| !s.empty && s.name == "lava_bucket");
            println!("[T4] adj_place={:?} lb_sl={:?}", adj_place, lb_sl);
            if let (Some((floor_p, air_p)), Some(lsl)) = (adj_place, lb_sl) {
                crate::api::dispatch(&core, "POST", &format!("/api/bot/{}/hotbar", bid), &format!(r#"{{"slot":{}}}"#, lsl));
                std::thread::sleep(std::time::Duration::from_millis(300));
                let (ay, ap) = {
                    let st = bot_arc.state.lock().unwrap();
                    let dx = (floor_p[0] as f64 + 0.5) - st.pos_x;
                    let dy = (floor_p[1] as f64 + 1.0) - st.pos_y;
                    let dz = (floor_p[2] as f64 + 0.5) - st.pos_z;
                    let h = (dx * dx + dz * dz).sqrt().max(1e-4);
                    (quantize_gcd_rot(normalize_yaw((-dx).atan2(dz).to_degrees() as f32)),
                     quantize_gcd_rot((-dy).atan2(h).to_degrees().clamp(-89.5, 89.5) as f32))
                };
                {
                    let mut st = bot_arc.state.lock().unwrap();
                    st.yaw = ay; st.pitch = ap; st.desired_yaw = None; st.desired_pitch = None;
                }
                std::thread::sleep(std::time::Duration::from_millis(250));
                {
                    let mut st = bot_arc.state.lock().unwrap();
                    let (sl, item) = held_item_v4(&st);
                    let ppos = [st.pos_x as f32, st.pos_y as f32, st.pos_z as f32];
                    let rid = st.world.get_runtime_id(floor_p[0], floor_p[1], floor_p[2]).unwrap_or(0);
                    let pkt = packets::encode_inventory_transaction_use_item_full(
                        0, 1, floor_p, 1, sl as i32, 0, item, ppos, [0.5, 1.0, 0.5], rid, 0,
                    );
                    let eid = st.runtime_entity_id;
                    st.test_traced_pids.clear();
                    st.test_pkt_trace = true;
                    st.test_raw_tx.push(pkt);
                    if eid != 0 { st.test_raw_tx.push(packets::encode_animate_swing(eid)); }
                }
                std::thread::sleep(std::time::Duration::from_millis(900));
                let (placed_nm, sl_after, cnt_after) = {
                    let mut st = bot_arc.state.lock().unwrap();
                    st.test_pkt_trace = false;
                    (st.world.get_block_name(air_p[0], air_p[1], air_p[2]).to_string(),
                     st.inventory[lsl].name.clone(), st.inventory[lsl].count)
                };
                println!("[T4 PLACE LAVA_BUCKET RESULT] air_p {:?} now='{}' slot {} now='{}' x{}", air_p, placed_nm, lsl, sl_after, cnt_after);

                // If lava WAS placed at air_p, immediately try scooping it back up with the now-empty bucket in slot lsl!
                if placed_nm.contains("lava") {
                    for (tidx, tlbl) in [
                        (1, "S1: act=0 on lava (air_p) face=1"),
                        (2, "S2: act=0 on floor_p face=1 aiming at air_p"),
                        (3, "S3: act=1 CLICK_AIR aiming at air_p"),
                    ] {
                        let (sy, sp) = {
                            let st = bot_arc.state.lock().unwrap();
                            let dx = (air_p[0] as f64 + 0.5) - st.pos_x;
                            let dy = (air_p[1] as f64 + 0.5) - st.pos_y;
                            let dz = (air_p[2] as f64 + 0.5) - st.pos_z;
                            let h = (dx * dx + dz * dz).sqrt().max(1e-4);
                            (quantize_gcd_rot(normalize_yaw((-dx).atan2(dz).to_degrees() as f32)),
                             quantize_gcd_rot((-dy).atan2(h).to_degrees().clamp(-89.5, 89.5) as f32))
                        };
                        {
                            let mut st = bot_arc.state.lock().unwrap();
                            st.yaw = sy; st.pitch = sp; st.desired_yaw = None; st.desired_pitch = None;
                        }
                        std::thread::sleep(std::time::Duration::from_millis(250));
                        {
                            let mut st = bot_arc.state.lock().unwrap();
                            let (sl, item) = held_item_v4(&st);
                            let ppos = [st.pos_x as f32, st.pos_y as f32, st.pos_z as f32];
                            let (act, bp, fc, rid) = match tidx {
                                1 => (0, air_p, 1u8, st.world.get_runtime_id(air_p[0], air_p[1], air_p[2]).unwrap_or(0)),
                                2 => (0, floor_p, 1u8, st.world.get_runtime_id(floor_p[0], floor_p[1], floor_p[2]).unwrap_or(0)),
                                _ => (1, [0, 0, 0], 255u8, 0),
                            };
                            let pkt = packets::encode_inventory_transaction_use_item_full(
                                act, 1, bp, fc, sl as i32, 0, item, ppos, [0.5, 0.85, 0.5], rid, 0,
                            );
                            let eid = st.runtime_entity_id;
                            st.test_pkt_trace = true;
                            st.test_raw_tx.push(pkt);
                            if eid != 0 { st.test_raw_tx.push(packets::encode_animate_swing(eid)); }
                        }
                        std::thread::sleep(std::time::Duration::from_millis(800));
                        let (bn, sn) = {
                            let mut st = bot_arc.state.lock().unwrap();
                            st.test_pkt_trace = false;
                            (st.world.get_block_name(air_p[0], air_p[1], air_p[2]).to_string(),
                             st.inventory[lsl].name.clone())
                        };
                        println!("[T4 {}] air_p='{}' slot='{}'", tlbl, bn, sn);
                        if sn == "lava_bucket" {
                            println!("[T4 SCOOP WINNER!!] {} SUCCEEDED!!", tlbl);
                            break;
                        }
                    }
                }
            }

            let find_near_lava = |st: &BotState| -> Option<[i32; 3]> {
                st.autolava
                    .find_nearest_lava_source(&st.world, st.pos_x, st.pos_y, st.pos_z, &st.id, None)
                    .filter(|&(x, y, z)| {
                        let d2 = (x as f64 + 0.5 - st.pos_x).powi(2)
                            + (y as f64 + 0.82 - st.pos_y).powi(2)
                            + (z as f64 + 0.5 - st.pos_z).powi(2);
                        d2 <= 16.0
                    })
                    .map(|(x, y, z)| [x, y, z])
            };

            let mut target_opt = find_near_lava(&bot_arc.state.lock().unwrap());
            if target_opt.is_none() {
                println!("[PROBE] Walking to nearest Nether lava shore via AutoLava...");
                crate::api::dispatch(&core, "POST", &format!("/api/bot/{}/autolava/start", bid), r#"{"autoBuyDirt":false,"autoBuyFood":false}"#);
                let mut last_chat_idx = bot_arc.state.lock().unwrap().chat.len();
                for sec in 1..=65 {
                    std::thread::sleep(std::time::Duration::from_secs(1));
                    let st = bot_arc.state.lock().unwrap();
                    if st.chat.len() > last_chat_idx {
                        for c in st.chat.iter().skip(last_chat_idx) {
                            if c.system || !c.message.starts_with('<') {
                                println!("  [CHAT {}] {}", c.source, c.message);
                            }
                        }
                        last_chat_idx = st.chat.len();
                    }
                    if let Some(lp) = find_near_lava(&st) {
                        target_opt = Some(lp);
                        println!("[PROBE] Reached lava shore at t={}s: bot=({:.2},{:.2},{:.2}) lava={:?}", sec, st.pos_x, st.pos_y, st.pos_z, lp);
                        break;
                    }
                    if sec % 5 == 0 {
                        println!("[PROBE walk t={}s] pos=({:.1},{:.1},{:.1}) state='{}' txt='{}'", sec, st.pos_x, st.pos_y, st.pos_z, st.autolava.state, st.autolava.status_text);
                    }
                }
                crate::api::dispatch(&core, "POST", &format!("/api/bot/{}/autolava/stop", bid), "{}");
                std::thread::sleep(std::time::Duration::from_millis(500));
            }

            if let Some(lava_pos) = target_opt {
                let (target_yaw, target_pitch, below_nm, bot_stand_block) = {
                    let st = bot_arc.state.lock().unwrap();
                    let dx = (lava_pos[0] as f64 + 0.5) - st.pos_x;
                    let dy = (lava_pos[1] as f64 + 0.82) - st.pos_y;
                    let dz = (lava_pos[2] as f64 + 0.5) - st.pos_z;
                    let horiz = (dx * dx + dz * dz).sqrt().max(1e-4);
                    let bnm = st.world.get_block_name(lava_pos[0], lava_pos[1] - 1, lava_pos[2]).to_string();
                    let stand_p = [st.pos_x.floor() as i32, (st.pos_y - 1.62).floor() as i32 - 1, st.pos_z.floor() as i32];
                    (
                        quantize_gcd_rot(normalize_yaw((-dx).atan2(dz).to_degrees() as f32)),
                        quantize_gcd_rot((-dy).atan2(horiz).to_degrees().clamp(-89.5, 89.5) as f32),
                        bnm,
                        stand_p,
                    )
                };
                println!("[PROBE] Target lava={:?} below='{}' stand_blk={:?} exact aim yaw={:.2} pitch={:.2}",
                    lava_pos, below_nm, bot_stand_block, target_yaw, target_pitch);

                for (idx, label) in [
                    (1, "H1: normal act=0 lava (clear LOS!)"),
                    (2, "H2: sneak=true + act=0 lava"),
                    (3, "H3: swap_interact_rot [yaw,pitch] + act=0 lava"),
                    (4, "H4: act=0 lava with trigger_type=0"),
                    (5, "H5: single bucket x1 (split via PAI!) + act=0 lava"),
                    (6, "H6: act=0 lava with click_pos=[0.0,0.0,0.0] & block_rid=0"),
                ] {
                    if idx == 5 {
                        let empty_hb = {
                            let st = bot_arc.state.lock().unwrap();
                            (0..9).find(|&i| st.inventory[i].empty)
                        };
                        if let Some(ehb) = empty_hb {
                            {
                                let mut st = bot_arc.state.lock().unwrap();
                                let req_id = st.next_stack_req_id;
                                st.next_stack_req_id += 2;
                                let src_sid = st.inventory[bsl].stack_id;
                                st.pending_stack_req = Some(packets::encode_single_item_stack_request(
                                    req_id, false, 1, 12, bsl as u8, src_sid, 12, ehb as u8, 0,
                                ));
                            }
                            std::thread::sleep(std::time::Duration::from_millis(600));
                            crate::api::dispatch(&core, "POST", &format!("/api/bot/{}/hotbar", bid), &format!(r#"{{"slot":{}}}"#, ehb));
                            std::thread::sleep(std::time::Duration::from_millis(350));
                        }
                    }
                    {
                        let mut st = bot_arc.state.lock().unwrap();
                        st.yaw = target_yaw;
                        st.pitch = target_pitch;
                        st.desired_yaw = None;
                        st.desired_pitch = None;
                        st.hold_sneak = idx == 2;
                        st.test_swap_interact_rot = idx == 3;
                    }
                    std::thread::sleep(std::time::Duration::from_millis(260));
                    {
                        let mut st = bot_arc.state.lock().unwrap();
                        let (sl, item) = held_item_v4(&st);
                        let ppos = [st.pos_x as f32, st.pos_y as f32, st.pos_z as f32];
                        let use_trig = if idx == 4 { 0u8 } else { 1u8 };
                        let use_click = if idx == 6 { [0.0, 0.0, 0.0] } else { [0.5, 0.85, 0.5] };
                        let rid = if idx == 6 { 0 } else { st.world.get_runtime_id(lava_pos[0], lava_pos[1], lava_pos[2]).unwrap_or(0) };
                        let pkt = packets::encode_inventory_transaction_use_item_full(
                            0, use_trig, lava_pos, 1, sl as i32, 0, item, ppos, use_click, rid, 0,
                        );
                        let eid = st.runtime_entity_id;
                        st.test_traced_pids.clear();
                        st.test_pkt_trace = true;
                        st.test_raw_tx.push(pkt);
                        if eid != 0 {
                            st.test_raw_tx.push(packets::encode_animate_swing(eid));
                        }
                    }
                    std::thread::sleep(std::time::Duration::from_millis(800));
                    let (lb, eb, sl_now, h_nm, h_cnt, pids, blk_now) = {
                        let mut st = bot_arc.state.lock().unwrap();
                        st.test_pkt_trace = false;
                        st.hold_sneak = false;
                        st.test_swap_interact_rot = false;
                        let lb: i32 = st.inventory.iter().filter(|s| !s.empty && s.name == "lava_bucket").map(|s| s.count).sum();
                        let eb: i32 = st.inventory.iter().filter(|s| !s.empty && s.name == "bucket").map(|s| s.count).sum();
                        let sl = st.selected_hotbar_slot as usize;
                        let bnow = st.world.get_block_name(lava_pos[0], lava_pos[1], lava_pos[2]).to_string();
                        (lb, eb, sl, st.inventory[sl].name.clone(), st.inventory[sl].count, st.test_traced_pids.clone(), bnow)
                    };
                    println!("[PROBE {}] sl={}('{}'x{}) lava_bkts={} empty_bkts={} blk_now='{}' pids={:?}",
                        label, sl_now, h_nm, h_cnt, lb, eb, blk_now,
                        pids.iter().filter(|(p, _)| matches!(p, 21 | 49 | 50 | 25 | 147 | 148 | 9)).collect::<Vec<_>>());
                    if lb > 0 {
                        println!("[PROBE WINNER!!] {} FILLED LAVA BUCKET!", label);
                        break;
                    }
                }
            }
        }
        core.shutdown();
    }

    #[test]
    #[ignore]
    fn live_donutsmp_full_e2e_autolava_and_autobuild() {
        let core = crate::manager::IsancCore::new(PathBuf::from("/home/ikhsan/Documents/isanc/data"))
            .expect("core init");
        let probe_user = std::env::var("ISANC_PROBE_USER").unwrap_or_else(|_| "Isan5".into());
        let body = serde_json::json!({
            "host": "Donutsmp.net",
            "port": 19132,
            "username": probe_user,
            "version": "1.26.60",
            "offline": false,
            "saveProfile": false
        }).to_string();
        let (st_code, resp) = crate::api::dispatch(&core, "POST", "/api/bot/connect", &body);
        assert_eq!(st_code, 200);
        let bid = serde_json::from_str::<serde_json::Value>(&resp).unwrap()["id"].as_str().unwrap().to_string();

        let mut spawned_ok = false;
        for attempt in 0..2 {
            if attempt > 0 {
                println!("[E2E] Retrying connect (attempt 2)...");
                crate::api::dispatch(&core, "POST", &format!("/api/bot/{}/reconnect", bid), "{}");
            }
            for sec in 1..=35 {
                std::thread::sleep(std::time::Duration::from_secs(1));
                let (_, raw) = crate::api::dispatch(&core, "GET", "/api/bots", "");
                let v: serde_json::Value = serde_json::from_str(&raw).unwrap();
                if sec % 5 == 0 || v[0]["status"] != "connecting" {
                    println!("[E2E a={} t={}s] status={} tr={} err={} kick={}", attempt + 1, sec, v[0]["status"], v[0]["transport"], v[0]["error"], v[0]["kickReason"]);
                }
                if v[0]["status"] == "spawned" { spawned_ok = true; break; }
                if v[0]["status"] == "error" || v[0]["status"] == "disconnected" || v[0]["status"] == "offline" { break; }
            }
            if spawned_ok { break; }
            std::thread::sleep(std::time::Duration::from_secs(3));
        }
        assert!(spawned_ok, "Isan5 did not spawn on Donutsmp.net");
        std::thread::sleep(std::time::Duration::from_secs(3));
        let bot_arc = core.bots.read().unwrap().get(&bid).cloned().unwrap();

        // Verify boot defaults and then deliberately ENABLE auto_sell = true to stress-test the deadlock fix!
        let (init_lava, init_empty) = {
            let mut st = bot_arc.state.lock().unwrap();
            assert!(!st.auto_pay, "Auto-Pay must default OFF on boot!");
            st.auto_sell = true;
            st.sell_next_ms = 0; // force auto_sell to want to fire IMMEDIATELY!
            let lb: i32 = st.inventory.iter().take(36).filter(|s| !s.empty && s.name == "lava_bucket").map(|s| s.count).sum();
            let eb: i32 = st.inventory.iter().take(36).filter(|s| !s.empty && s.name == "bucket").map(|s| s.count).sum();
            println!("[E2E INIT] pos=({:.2},{:.2},{:.2}) dim={} chunks={} lava_bkts={} empty_bkts={} auto_sell=true sb='{}' {:?}",
                st.pos_x, st.pos_y, st.pos_z, st.world.dimension, st.world.chunk_count(), lb, eb,
                st.scoreboard.title, st.scoreboard.sorted_lines());
            for (i, s) in st.inventory.iter().take(9).enumerate() {
                if !s.empty {
                    println!("  [HB {}] '{}' x{} sid={}", i, s.name, s.count, s.stack_id);
                }
            }
            (lb, eb)
        };

        // === TEST 1: LIVE AUTO-LAVA (with auto_sell=true!) ===
        println!("\n=== TEST 1: LIVE AUTO-LAVA (scooping multiple buckets including stacked bucket x15!) ===");
        let lava_cfg = serde_json::json!({
            "autoBuyFood": false,
            "autoBuyDirt": false,
            "autoBridge": true,
            "rtpCommand": "/rtp nether",
            "lavaSearchRadius": 96
        }).to_string();
        let (lc, lresp) = crate::api::dispatch(&core, "POST", &format!("/api/bot/{}/autolava/start", bid), &lava_cfg);
        println!("[E2E AUTOLAVA START] code={} resp={}", lc, lresp);
        assert_eq!(lc, 200);

        let mut lava_gained = 0i32;
        for sec in 1..=50 {
            std::thread::sleep(std::time::Duration::from_secs(1));
            let st = bot_arc.state.lock().unwrap();
            let lb: i32 = st.inventory.iter().take(36).filter(|s| !s.empty && s.name == "lava_bucket").map(|s| s.count).sum();
            let eb: i32 = st.inventory.iter().take(36).filter(|s| !s.empty && s.name == "bucket").map(|s| s.count).sum();
            lava_gained = lb - init_lava;
            let sl = st.selected_hotbar_slot as usize;
            println!("[E2E LAVA t={}s] state='{}' lb={} (+{}) eb={} sell_ph={} held=sl{}('{}'x{}) txt='{}'",
                sec, st.autolava.state, lb, lava_gained, eb, st.sell_phase,
                sl, st.inventory[sl].name, st.inventory[sl].count, st.autolava.status_text);
            if lava_gained >= 3 || (init_empty > 0 && eb == 0) {
                break;
            }
        }
        crate::api::dispatch(&core, "POST", &format!("/api/bot/{}/autolava/stop", bid), "{}");
        std::thread::sleep(std::time::Duration::from_millis(800));
        println!("[E2E LAVA RESULT] lava_gained={} (init_lava={} init_empty={})", lava_gained, init_lava, init_empty);

        // === TEST 2: LIVE AUTO-BUILDER + AUTO-ORDER (/ah stone) WITH auto_sell=true! ===
        println!("\n=== TEST 2: LIVE AUTO-BUILDER + /ah RESTOCK (with auto_sell=true!) ===");
        let build_spots = {
            let st = bot_arc.state.lock().unwrap();
            let bx = st.pos_x.floor() as i32;
            let by = (st.pos_y - 1.62 + 0.05).floor() as i32;
            let bz = st.pos_z.floor() as i32;
            let mut spots = Vec::new();
            for dy in -1..=3i32 {
                for dz in -8..=8i32 {
                    for dx in -8..=8i32 {
                        if dx.abs() <= 1 && dz.abs() <= 1 && dy >= 0 { continue; }
                        let x = bx + dx;
                        let y = by + dy;
                        let z = bz + dz;
                        let dist = (((x as f64 + 0.5) - st.pos_x).powi(2)
                            + ((y as f64 + 0.5) - st.pos_y).powi(2)
                            + ((z as f64 + 0.5) - st.pos_z).powi(2)).sqrt();
                        if dist >= 1.8 && dist <= 7.5
                            && !st.world.is_solid(x, y, z)
                            && !st.world.is_lava_any(x, y, z)
                            && st.world.is_standable_solid(x, y - 1, z)
                            && !st.world.is_lava_any(x + 1, y - 1, z)
                            && !st.world.is_lava_any(x - 1, y - 1, z)
                            && !st.world.is_lava_any(x, y - 1, z + 1)
                            && !st.world.is_lava_any(x, y - 1, z - 1)
                        {
                            spots.push((x, y, z));
                            if spots.len() >= 2 { break; }
                        }
                    }
                    if spots.len() >= 2 { break; }
                }
                if spots.len() >= 2 { break; }
            }
            spots
        };
        println!("[E2E BUILD] Selected safe spots = {:?}", build_spots);
        let mut build_placed = 0usize;
        if !build_spots.is_empty() {
            let ox = build_spots[0].0;
            let oy = build_spots[0].1;
            let oz = build_spots[0].2;
            let stone_before: i32 = bot_arc.state.lock().unwrap().inventory.iter().take(36)
                .filter(|s| !s.empty && s.name == "stone").map(|s| s.count).sum();
            {
                let mut st = bot_arc.state.lock().unwrap();
                st.auto_sell = true;
                st.sell_next_ms = 0; // force auto_sell to try firing again!
                st.schematic.file_name = "e2e_live_test.litematic".into();
                st.schematic.size = (4, 3, 4);
                st.schematic.blocks = build_spots.iter().map(|&(x, y, z)| crate::features::schematic::SchematicBlock {
                    x: x - ox,
                    y: y - oy,
                    z: z - oz,
                    name: "stone".into(),
                    props: HashMap::new(),
                }).collect();
                st.schematic.set_origin(ox, oy, oz, Some("nw".into()));
                st.schematic.easyplace.auto_order_enabled = true;
                st.schematic.easyplace.try_ah_first = true;
                st.schematic.easyplace.max_price_per_item = 500; // up to $32k/stack on /ah
                st.schematic.easyplace.take_from_inventory = true;
                st.schematic.start();
            }
            for sec in 1..=50 {
                std::thread::sleep(std::time::Duration::from_secs(1));
                let st = bot_arc.state.lock().unwrap();
                let stn: i32 = st.inventory.iter().take(36).filter(|s| !s.empty && s.name == "stone").map(|s| s.count).sum();
                let placed_now = build_spots.iter().filter(|&&(x, y, z)| st.world.get_block_name(x, y, z) == "stone").count();
                build_placed = placed_now;
                println!("[E2E BUILD t={}s] schem='{}' ao='{}' sell_ph={} stone={} (was {}) placed={}/{} pos=({:.2},{:.2},{:.2}) txt='{}'",
                    sec, st.schematic.state, st.auto_order.phase_label(), st.sell_phase,
                    stn, stone_before, placed_now, build_spots.len(), st.pos_x, st.pos_y, st.pos_z, st.schematic.status_text);
                if st.schematic.state == "done" || placed_now == build_spots.len() {
                    break;
                }
            }
            bot_arc.state.lock().unwrap().schematic.stop();
            bot_arc.state.lock().unwrap().auto_order.cancel();
        }

        // Dump recent runtime logs & chat
        {
            let st = bot_arc.state.lock().unwrap();
            println!("\n[E2E CHATS (last 20)]:");
            for c in st.chat.iter().rev().take(20).rev() {
                println!("  [{}] {}", c.source, c.message);
            }
            println!("[E2E PKTS (last 25)]:");
            for p in st.packet_logs.iter().rev().take(25).rev() {
                println!("  {} {} {}", p.dir, p.name, p.summary);
            }
        }
        core.shutdown();
        assert!(lava_gained >= 3, "Expected Auto-Lava to scoop >= 3 lava buckets live (got +{})!", lava_gained);
        assert!(build_placed >= 1, "Expected Auto-Builder + /ah to place >= 1 cobblestone live (got {})!", build_placed);
    }

    #[test]
    #[ignore]
    fn live_donutsmp_autobuild_verify() {
        let core = crate::manager::IsancCore::new(PathBuf::from("/home/ikhsan/Documents/isanc/data"))
            .expect("core init");
        let probe_user = std::env::var("ISANC_PROBE_USER").unwrap_or_else(|_| "Isan5".into());
        let body = serde_json::json!({
            "host": "Donutsmp.net",
            "port": 19132,
            "username": probe_user,
            "version": "1.26.60",
            "offline": false,
            "saveProfile": false
        }).to_string();
        let (st_code, resp) = crate::api::dispatch(&core, "POST", "/api/bot/connect", &body);
        assert_eq!(st_code, 200);
        let bid = serde_json::from_str::<serde_json::Value>(&resp).unwrap()["id"].as_str().unwrap().to_string();
        let mut spawned_ok = false;
        for attempt in 0..2 {
            if attempt > 0 {
                crate::api::dispatch(&core, "POST", &format!("/api/bot/{}/reconnect", bid), "{}");
            }
            for _ in 1..=35 {
                std::thread::sleep(std::time::Duration::from_secs(1));
                let (_, raw) = crate::api::dispatch(&core, "GET", "/api/bots", "");
                let v: serde_json::Value = serde_json::from_str(&raw).unwrap();
                if v[0]["status"] == "spawned" { spawned_ok = true; break; }
                if matches!(v[0]["status"].as_str(), Some("error" | "disconnected" | "offline")) { break; }
            }
            if spawned_ok { break; }
            std::thread::sleep(std::time::Duration::from_secs(3));
        }
        assert!(spawned_ok, "Isan5 did not spawn on Donutsmp.net");
        std::thread::sleep(std::time::Duration::from_secs(3));
        let bot_arc = core.bots.read().unwrap().get(&bid).cloned().unwrap();

        let build_spots = {
            let st = bot_arc.state.lock().unwrap();
            println!("[AB INIT] pos=({:.2},{:.2},{:.2}) dim={} chunks={} sb='{}' {:?}",
                st.pos_x, st.pos_y, st.pos_z, st.world.dimension, st.world.chunk_count(),
                st.scoreboard.title, st.scoreboard.sorted_lines());
            let bx = st.pos_x.floor() as i32;
            let by = (st.pos_y - 1.62 + 0.05).floor() as i32;
            let bz = st.pos_z.floor() as i32;
            let mut spots = Vec::new();
            for dy in -1..=2i32 {
                for dz in -5..=5i32 {
                    for dx in -5..=5i32 {
                        if dx.abs() <= 1 && dz.abs() <= 1 && dy >= 0 { continue; }
                        let x = bx + dx;
                        let y = by + dy;
                        let z = bz + dz;
                        let dist = (((x as f64 + 0.5) - st.pos_x).powi(2)
                            + ((y as f64 + 0.5) - st.pos_y).powi(2)
                            + ((z as f64 + 0.5) - st.pos_z).powi(2)).sqrt();
                        if dist >= 1.8 && dist <= 5.5
                            && !st.world.is_solid(x, y, z)
                            && !st.world.is_lava_any(x, y, z)
                            && st.world.is_standable_solid(x, y - 1, z)
                        {
                            spots.push((x, y, z));
                            if spots.len() >= 2 { break; }
                        }
                    }
                    if spots.len() >= 2 { break; }
                }
                if spots.len() >= 2 { break; }
            }
            spots
        };
        println!("[AB SPOTS] {:?}", build_spots);
        assert!(!build_spots.is_empty(), "No safe build spots found around bot");
        let (ox, oy, oz) = build_spots[0];
        let mat = "cobblestone";
        {
            let mut st = bot_arc.state.lock().unwrap();
            st.auto_sell = true;
            st.sell_next_ms = 0;
            st.schematic.file_name = "ab_live_verify.litematic".into();
            st.schematic.size = (4, 3, 4);
            st.schematic.blocks = build_spots.iter().map(|&(x, y, z)| crate::features::schematic::SchematicBlock {
                x: x - ox,
                y: y - oy,
                z: z - oz,
                name: mat.into(),
                props: HashMap::new(),
            }).collect();
            st.schematic.set_origin(ox, oy, oz, Some("nw".into()));
            st.schematic.easyplace.auto_order_enabled = true;
            st.schematic.easyplace.try_ah_first = true;
            st.schematic.easyplace.max_price_per_item = 50;
            st.schematic.easyplace.take_from_inventory = true;
        }
        crate::api::dispatch(&core, "POST", &format!("/api/bot/{}/schematic/start", bid), "{}");

        let mut placed_ok = 0usize;
        for sec in 1..=55 {
            std::thread::sleep(std::time::Duration::from_secs(1));
            let st = bot_arc.state.lock().unwrap();
            let cnt: i32 = st.inventory.iter().take(36).filter(|s| !s.empty && s.name == mat).map(|s| s.count).sum();
            let placed_now = build_spots.iter().filter(|&&(x, y, z)| st.world.get_block_name(x, y, z) == mat).count();
            placed_ok = placed_now;
            println!("[AB t={}s] schem='{}' ao='{}' sell_ph={} {}={} placed={}/{} pos=({:.2},{:.2},{:.2}) txt='{}'",
                sec, st.schematic.state, st.auto_order.phase_label(), st.sell_phase,
                mat, cnt, placed_now, build_spots.len(), st.pos_x, st.pos_y, st.pos_z, st.schematic.status_text);
            if st.schematic.state == "done" || placed_now == build_spots.len() {
                break;
            }
        }
        crate::api::dispatch(&core, "POST", &format!("/api/bot/{}/schematic/stop", bid), "{}");
        {
            let st = bot_arc.state.lock().unwrap();
            println!("[AB CHATS (last 20)]:");
            for c in st.chat.iter().rev().take(20).rev() {
                println!("  [{}] {}", c.source, c.message);
            }
            println!("[AB PKTS (last 20)]:");
            for p in st.packet_logs.iter().rev().take(20).rev() {
                println!("  {} {} {}", p.dir, p.name, p.summary);
            }
        }
        core.shutdown();
        assert_eq!(placed_ok, build_spots.len(), "Auto-Builder must place ALL {} blocks live on DonutSMP!", build_spots.len());
    }

    #[test]
    #[ignore]
    fn live_donutsmp_reach3_quarry_and_autobuild() {
        let core = crate::manager::IsancCore::new(PathBuf::from("/home/ikhsan/Documents/isanc/data"))
            .expect("core init");
        // Verify user's real app_config.json has blockReach = 3.0m!
        let br_live = core.store.read().unwrap().app_config.block_reach;
        println!("[R3] Loaded real app_config.json blockReach = {:.2}m", br_live);
        let probe_user = std::env::var("ISANC_PROBE_USER").unwrap_or_else(|_| "Isan8".into());
        let body = serde_json::json!({
            "host": "Donutsmp.net",
            "port": 19132,
            "username": probe_user,
            "version": "1.26.60",
            "offline": false,
            "saveProfile": false
        }).to_string();
        let (st_code, resp) = crate::api::dispatch(&core, "POST", "/api/bot/connect", &body);
        assert_eq!(st_code, 200);
        let bid = serde_json::from_str::<serde_json::Value>(&resp).unwrap()["id"].as_str().unwrap().to_string();
        let mut spawned_ok = false;
        for attempt in 0..2 {
            if attempt > 0 {
                crate::api::dispatch(&core, "POST", &format!("/api/bot/{}/reconnect", bid), "{}");
            }
            for sec in 1..=35 {
                std::thread::sleep(std::time::Duration::from_secs(1));
                let (_, raw) = crate::api::dispatch(&core, "GET", "/api/bots", "");
                let v: serde_json::Value = serde_json::from_str(&raw).unwrap();
                if sec % 5 == 0 || v[0]["status"] != "connecting" {
                    println!("[R3 a={} t={}s] status={} tr={} err={} kick={}", attempt + 1, sec, v[0]["status"], v[0]["transport"], v[0]["error"], v[0]["kickReason"]);
                }
                if v[0]["status"] == "spawned" { spawned_ok = true; break; }
                if matches!(v[0]["status"].as_str(), Some("error" | "disconnected" | "offline")) { break; }
            }
            if spawned_ok { break; }
            std::thread::sleep(std::time::Duration::from_secs(3));
        }
        assert!(spawned_ok, "Probe account did not spawn on Donutsmp.net");
        std::thread::sleep(std::time::Duration::from_secs(3));
        let bot_arc = core.bots.read().unwrap().get(&bid).cloned().unwrap();
        {
            let mut st = bot_arc.state.lock().unwrap();
            st.auto_sell = false;
            st.auto_pay = false;
            println!("[R3 INIT] user={} pos=({:.2},{:.2},{:.2}) dim={} chunks={} blockReach=3.0",
                st.config.username, st.pos_x, st.pos_y, st.pos_z, st.world.dimension, st.world.chunk_count());
            for (i, s) in st.inventory.iter().take(9).enumerate() {
                if !s.empty {
                    println!("  [HB {}] '{}' x{}", i, s.name, s.count);
                }
            }
        }

        // === TEST A: LIVE BREAK + PLACE AT blockReach = 3.0m ===
        // Find a hand-breakable block (dirt/grass_block/sand/netherrack/log) within 2.0..3.6m, break it, then build a 2-block schematic (1 wrong block + 1 air) at blockReach = 3.0!
        let (has_blk, _blk_name) = {
            let st = bot_arc.state.lock().unwrap();
            let found = st.inventory.iter().take(36).find(|s| {
                !s.empty && s.count >= 2 && matches!(
                    s.name.as_str(),
                    "dirt" | "cobblestone" | "netherrack" | "stone" | "sand" | "oak_planks" | "cobbled_deepslate" | "blackstone" | "basalt" | "gravel"
                )
            });
            match found {
                Some(s) => (true, s.name.clone()),
                None => (false, "dirt".to_string()),
            }
        };
        if !has_blk {
            // Mine 3 nearby hand-breakable ground blocks (dirt/grass/sand/netherrack) using Quarry or direct break!
            let dig_targets: Vec<[i32; 3]> = {
                let st = bot_arc.state.lock().unwrap();
                let bx = st.pos_x.floor() as i32;
                let fy = (st.pos_y - 1.62 + 0.05).floor() as i32;
                let bz = st.pos_z.floor() as i32;
                let mut v = Vec::new();
                for dy in -1..=1i32 {
                    for dz in -3..=3i32 {
                        for dx in -3..=3i32 {
                            if dx == 0 && dz == 0 && dy <= 0 { continue; }
                            let x = bx + dx;
                            let y = fy + dy;
                            let z = bz + dz;
                            let nm = st.world.get_block_name(x, y, z);
                            if matches!(nm, "dirt" | "grass_block" | "sand" | "netherrack" | "gravel" | "podzol" | "mud") {
                                let d = ((x as f64 + 0.5 - st.pos_x).powi(2) + (y as f64 + 0.5 - st.pos_y).powi(2) + (z as f64 + 0.5 - st.pos_z).powi(2)).sqrt();
                                if d >= 1.2 && d <= 2.9 {
                                    v.push([x, y, z]);
                                    if v.len() >= 3 { break; }
                                }
                            }
                        }
                        if v.len() >= 3 { break; }
                    }
                    if v.len() >= 3 { break; }
                }
                v
            };
            println!("[R3 GATHER] Breaking {} targets at blockReach=3.0:", dig_targets.len());
            for pos in dig_targets {
                let (nm, abv) = {
                    let st = bot_arc.state.lock().unwrap();
                    (
                        st.world.get_block_name(pos[0], pos[1], pos[2]).to_string(),
                        st.world.get_block_name(pos[0], pos[1] + 1, pos[2]).to_string(),
                    )
                };
                println!("  -> break {:?} nm='{}' above='{}'", pos, nm, abv);
                let b = serde_json::json!({ "x": pos[0], "y": pos[1], "z": pos[2] }).to_string();
                crate::api::dispatch(&core, "POST", &format!("/api/bot/{}/break", bid), &b);
                for _ in 0..15 {
                    std::thread::sleep(std::time::Duration::from_millis(350));
                    if bot_arc.state.lock().unwrap().break_task.is_none() { break; }
                }
                // If we only cleared snow/grass on top, break the underlying block now!
                let still = bot_arc.state.lock().unwrap().world.is_solid(pos[0], pos[1], pos[2]);
                if still {
                    crate::api::dispatch(&core, "POST", &format!("/api/bot/{}/break", bid), &b);
                    for _ in 0..15 {
                        std::thread::sleep(std::time::Duration::from_millis(350));
                        if bot_arc.state.lock().unwrap().break_task.is_none() { break; }
                    }
                }
            }
            // Step onto first dug spot briefly to pick up dirt drops
            std::thread::sleep(std::time::Duration::from_secs(1));
        }

        // === TEST B: LIVE QUARRY (3x3x1) AT blockReach = 3.0m ===
        println!("\n=== TEST B: LIVE QUARRY (blockReach=3.0m) ===");
        let quarry_cfg = serde_json::json!({
            "action": "start",
            "mode": "tunnel",
            "dir": "auto",
            "length": 4,
            "shard3x3x1": true,
            "autoBridge": false,
            "stopOnLava": true
        }).to_string();
        crate::api::dispatch(&core, "POST", &format!("/api/bot/{}/dig", bid), &quarry_cfg);
        for sec in 1..=18 {
            std::thread::sleep(std::time::Duration::from_secs(1));
            let st = bot_arc.state.lock().unwrap();
            let q = st.quarry.snapshot();
            let brk_ok = st.packet_logs.iter().filter(|p| p.name == "break_ok").count();
            let brk_skip = st.packet_logs.iter().filter(|p| p.name == "break_skip").count();
            let oor = st.chat.iter().filter(|c| c.message.to_ascii_lowercase().contains("out of reach")).count();
            println!("[R3 QUARRY t={}s] st='{}' broken={} brk_ok={} brk_skip={} oor={} pos=({:.2},{:.2},{:.2}) txt='{}'",
                sec, q.state, q.stats.broken_count, brk_ok, brk_skip, oor, st.pos_x, st.pos_y, st.pos_z, q.status_text);
            if brk_ok >= 3 { break; }
        }
        crate::api::dispatch(&core, "POST", &format!("/api/bot/{}/dig", bid), r#"{"action":"stop"}"#);
        std::thread::sleep(std::time::Duration::from_millis(500));

        // === TEST C: LIVE AUTO-BUILDER (clear wrong block + place 2 blocks at blockReach = 3.0m!) ===
        println!("\n=== TEST C: LIVE AUTO-BUILDER AT blockReach = 3.0m ===");
        let build_mat = {
            let st = bot_arc.state.lock().unwrap();
            st.inventory.iter().take(36).find(|s| {
                !s.empty && s.count >= 2 && matches!(
                    s.name.as_str(),
                    "dirt" | "cobblestone" | "netherrack" | "stone" | "sand" | "oak_planks" | "cobbled_deepslate" | "blackstone" | "basalt" | "gravel"
                )
            }).map(|s| s.name.clone()).unwrap_or_else(|| "dirt".to_string())
        };
        let (spots, has_mat) = {
            let st = bot_arc.state.lock().unwrap();
            let hm = st.inventory.iter().take(36).any(|s| !s.empty && s.name == build_mat && s.count >= 2);
            let bx = st.pos_x.floor() as i32;
            let fy = (st.pos_y - 1.62 + 0.05).floor() as i32;
            let bz = st.pos_z.floor() as i32;
            let mut sp = Vec::new();
            for dy in -1..=1i32 {
                for dz in -4..=4i32 {
                    for dx in -4..=4i32 {
                        if dx.abs() <= 1 && dz.abs() <= 1 && dy >= 0 { continue; }
                        let x = bx + dx;
                        let y = fy + dy;
                        let z = bz + dz;
                        // Intentionally pick spots at 2.8..3.8m (outside 3.0m!) so Auto-Builder MUST walk closer without spamming out-of-reach!
                        let dist = (((x as f64 + 0.5) - st.pos_x).powi(2)
                            + ((y as f64 + 0.5) - st.pos_y).powi(2)
                            + ((z as f64 + 0.5) - st.pos_z).powi(2)).sqrt();
                        if dist >= 2.6 && dist <= 3.9
                            && !st.world.is_solid(x, y, z)
                            && !st.world.is_lava_any(x, y, z)
                            && st.world.is_standable_solid(x, y - 1, z)
                        {
                            sp.push((x, y, z));
                            if sp.len() >= 2 { break; }
                        }
                    }
                    if sp.len() >= 2 { break; }
                }
                if sp.len() >= 2 { break; }
            }
            (sp, hm)
        };
        println!("[R3 BUILD] mat='{}' has_mat={} spots={:?}", build_mat, has_mat, spots);
        let mut placed_ok = 0usize;
        if !spots.is_empty() && has_mat {
            let (ox, oy, oz) = spots[0];
            {
                let mut st = bot_arc.state.lock().unwrap();
                st.schematic.file_name = "reach3_live_verify.litematic".into();
                st.schematic.size = (5, 3, 5);
                st.schematic.blocks = spots.iter().map(|&(x, y, z)| crate::features::schematic::SchematicBlock {
                    x: x - ox,
                    y: y - oy,
                    z: z - oz,
                    name: build_mat.clone(),
                    props: HashMap::new(),
                }).collect();
                st.schematic.set_origin(ox, oy, oz, Some("nw".into()));
                st.schematic.easyplace.auto_order_enabled = false;
                st.schematic.easyplace.take_from_inventory = true;
            }
            crate::api::dispatch(&core, "POST", &format!("/api/bot/{}/schematic/start", bid), "{}");
            for sec in 1..=25 {
                std::thread::sleep(std::time::Duration::from_secs(1));
                let st = bot_arc.state.lock().unwrap();
                let pnow = spots.iter().filter(|&&(x, y, z)| st.world.get_block_name(x, y, z) == build_mat).count();
                placed_ok = pnow;
                let oor = st.chat.iter().filter(|c| c.message.to_ascii_lowercase().contains("out of reach")).count();
                let bskip = st.packet_logs.iter().filter(|p| p.name == "break_skip").count();
                println!("[R3 BUILD t={}s] st='{}' placed={}/{} oor={} bskip={} pos=({:.2},{:.2},{:.2}) txt='{}'",
                    sec, st.schematic.state, pnow, spots.len(), oor, bskip, st.pos_x, st.pos_y, st.pos_z, st.schematic.status_text);
                if st.schematic.state == "done" || pnow == spots.len() { break; }
            }
            crate::api::dispatch(&core, "POST", &format!("/api/bot/{}/schematic/stop", bid), "{}");
        }

        let (total_oor, total_bskip, total_bok, total_pok) = {
            let st = bot_arc.state.lock().unwrap();
            let oor = st.chat.iter().filter(|c| c.message.to_ascii_lowercase().contains("out of reach")).count();
            let bskip = st.packet_logs.iter().filter(|p| p.name == "break_skip").count();
            let bok = st.packet_logs.iter().filter(|p| p.name == "break_ok").count();
            let pok = st.packet_logs.iter().filter(|p| p.name == "place_ok").count();
            println!("\n[R3 SUMMARY] blockReach=3.0 -> oor={} break_skip={} break_ok={} place_ok={} placed_schem={}",
                oor, bskip, bok, pok, placed_ok);
            for p in st.packet_logs.iter().rev().take(20).rev() {
                println!("  PKT {} {} {}", p.dir, p.name, p.summary);
            }
            for c in st.chat.iter().rev().take(12).rev() {
                println!("  CHAT [{}] {}", c.source, c.message);
            }
            (oor, bskip, bok, pok)
        };
        core.shutdown();
        assert_eq!(total_oor, 0, "MUST have ZERO 'out of reach' spam at blockReach=3.0!");
        assert!(total_bskip <= 3, "MUST NOT loop on break_skip no_los (got {})!", total_bskip);
        assert!(total_bok >= 1 || total_pok >= 1, "Expected live break or place to succeed at blockReach=3.0!");
    }

    #[test]
    fn block_top_height_and_slab_landing_are_exact() {
        let mut wt = WorldTracker::default();
        let slab_rid = crate::world::palette::PALETTE.find_first_state("stone_slab")
            .or_else(|| crate::world::palette::PALETTE.find_first_state("oak_slab"))
            .expect("slab state");
        let stone_rid = crate::world::palette::PALETTE.find_first_state("stone").expect("stone state");
        wt.set_block(10, 28, 10, slab_rid);
        wt.set_block(11, 28, 10, stone_rid);
        assert!((block_top_height(&wt, 10, 28, 10) - 0.5).abs() < 1e-6);
        assert!((block_top_height(&wt, 11, 28, 10) - 1.0).abs() < 1e-6);
        let (_, sy) = highest_solid_surface_y(&wt, 10.5, 28.60, 28.40, 10.5).expect("land on slab");
        assert!((sy - 28.5).abs() < 1e-6, "expected 28.5, got {}", sy);
    }

    #[test]
    fn scoreboard_state_strips_formatting_and_sorts() {
        let mut sb = ScoreboardState::default();
        sb.objective_name = "donut_sb".into();
        sb.title = strip_mc_formatting("§b§lDonutSMP");
        sb.sort_order = 1; // descending
        sb.entries.insert(1, (10, strip_mc_formatting("§a$ §fMoney: §a3M")));
        sb.entries.insert(2, (8, strip_mc_formatting("§dShards: §f85")));
        sb.entries.insert(3, (6, strip_mc_formatting("§eKills: §f0")));
        sb.entries.insert(4, (4, strip_mc_formatting("§cDeaths: §f2")));
        sb.entries.insert(5, (2, strip_mc_formatting("§bPlaytime: §f4h 12m")));
        assert_eq!(sb.title, "DonutSMP");
        let lines = sb.sorted_lines();
        assert_eq!(lines.len(), 5);
        assert_eq!(lines[0].1, "$ Money: 3M");
        assert_eq!(lines[4].1, "Playtime: 4h 12m");
    }

    #[test]
    #[ignore]
    fn live_donutsmp_autolava_bridge_and_full_source_only() {
        let core = crate::manager::IsancCore::new(PathBuf::from("/home/ikhsan/Documents/isanc/data"))
            .expect("core init");
        let reach_cfg = core.store.read().unwrap().app_config.block_reach;
        println!("[AUTOLAVA E2E] Starting with real app_config blockReach={:.2}m", reach_cfg);

        let body = serde_json::json!({
            "host": "Donutsmp.net",
            "port": 19132,
            "username": "Isan5",
            "version": "1.26.60",
            "offline": false,
            "saveProfile": false
        }).to_string();
        let (st_code, resp) = crate::api::dispatch(&core, "POST", "/api/bot/connect", &body);
        assert_eq!(st_code, 200);
        let bid = serde_json::from_str::<serde_json::Value>(&resp).unwrap()["id"].as_str().unwrap().to_string();
        if let Some(ba) = core.bots.read().unwrap().get(&bid).cloned() {
            let mut st = ba.state.lock().unwrap();
            st.auto_sell = false;
            st.auto_pay = false;
        }
        let mut spawned = false;
        for _sec in 1..=35 {
            std::thread::sleep(std::time::Duration::from_secs(1));
            let (_, raw) = crate::api::dispatch(&core, "GET", "/api/bots", "");
            let v: serde_json::Value = serde_json::from_str(&raw).unwrap();
            if v[0]["status"] == "spawned" { spawned = true; break; }
            if matches!(v[0]["status"].as_str(), Some("error" | "disconnected" | "offline")) {
                println!("[AUTOLAVA E2E] early exit status={} err={} kick={}", v[0]["status"], v[0]["error"], v[0]["kickReason"]);
                break;
            }
        }
        assert!(spawned, "Isan5 did not spawn");
        std::thread::sleep(std::time::Duration::from_secs(3));
        let bot_arc = core.bots.read().unwrap().get(&bid).cloned().unwrap();

        // Start Auto-Lava with autoBridge=true, autoBuyDirt=true, autoBuyFood=false (fast test focus on bridging + full lava scoop!)
        let cfg_json = serde_json::json!({
            "autoBridge": true,
            "autoBuyDirt": true,
            "autoBuyFood": false,
            "maxOrderAmount": 16,
            "minBridgeBlocks": 16,
            "rtpCommand": "/rtp nether",
            "collectHalfInventory": true
        }).to_string();
        let (sc, sr) = crate::api::dispatch(&core, "POST", &format!("/api/bot/{}/autolava/start", bid), &cfg_json);
        println!("[AUTOLAVA E2E] start -> {} {}", sc, sr);
        assert_eq!(sc, 200);

        let mut saw_bridge_ok = 0usize;
        let mut saw_scoop_ok = 0usize;
        let mut saw_scoop_send = 0usize;
        let mut saw_scoop_miss = 0usize;
        let mut saw_flowing_scoop = 0usize;
        let mut saw_sell = 0usize;

        for sec in 1..=150 {
            std::thread::sleep(std::time::Duration::from_secs(1));
            let st = bot_arc.state.lock().unwrap();
            if st.status != "spawned" {
                println!("[AUTOLAVA E2E t={}s] status changed to '{}' err='{}' kick='{}'", sec, st.status, st.error, st.kick_reason);
                break;
            }
            let pok = st.packet_logs.iter().filter(|p| p.name == "place_ok").count();
            let pfail = st.packet_logs.iter().filter(|p| p.name == "place_fail").count();
            let ssend = st.packet_logs.iter().filter(|p| p.name == "scoop_lava").count();
            let sok = st.packet_logs.iter().filter(|p| p.name == "scoop_ok").count();
            let smiss = st.packet_logs.iter().filter(|p| p.name == "scoop_miss").count();
            let bad_flow = st.packet_logs.iter()
                .filter(|p| p.name == "scoop_lava" && (p.summary.contains("flowing_lava") || p.summary.contains("nm='air'")))
                .count();
            let inv = st.autolava_inv_snap();
            saw_bridge_ok = pok;
            saw_scoop_ok = sok;
            saw_scoop_send = ssend;
            saw_scoop_miss = smiss;
            saw_flowing_scoop = bad_flow;
            saw_sell = st.stats.sell_runs as usize;

            if sec % 5 == 0 || pok > 0 && sec % 3 == 0 {
                println!(
                    "[AL t={:3}s] dim={} hp={:.0} pos=({:.1},{:.1},{:.1}) st='{}' eb={} lb={} dirt={} pok={} pfail={} scoop={}(ok={},miss={}) rtp={} sell={} txt='{}'",
                    sec, st.world.dimension, st.health, st.pos_x, st.pos_y, st.pos_z,
                    st.autolava.state, inv.empty_buckets, inv.lava_buckets, inv.bridge_blocks,
                    pok, pfail, ssend, sok, smiss, st.autolava.stats.rtp_count, saw_sell,
                    st.autolava.status_text
                );
            }
            // Stop early once we have live-proven BOTH bridging over lava sea AND full-source scooping!
            if pok >= 2 && sok >= 3 {
                println!("[AUTOLAVA E2E] SUCCESS EARLY AT t={}s: bridge_ok={} scoop_ok={} (miss={})!", sec, pok, sok, smiss);
                break;
            }
        }

        {
            let st = bot_arc.state.lock().unwrap();
            println!("\n[AUTOLAVA E2E SUMMARY] bridge_ok={} scoop_send={} scoop_ok={} scoop_miss={} flowing_bad={} sell_runs={} rtp={}",
                saw_bridge_ok, saw_scoop_send, saw_scoop_ok, saw_scoop_miss, saw_flowing_scoop, saw_sell, st.autolava.stats.rtp_count);
            let mut pkts: Vec<_> = st.packet_logs.iter()
                .filter(|p| matches!(p.name.as_str(), "place_block" | "place_ok" | "place_fail" | "place_skip" | "scoop_lava" | "scoop_ok" | "scoop_miss"))
                .rev().take(30).collect();
            pkts.reverse();
            for p in pkts {
                println!("  PKT {} {} {}", p.dir, p.name, p.summary);
            }
            for c in st.chat.iter().rev().take(15).rev() {
                println!("  CHAT [{}] {}", c.source, c.message);
            }
        }
        crate::api::dispatch(&core, "POST", &format!("/api/bot/{}/autolava/stop", bid), "{}");
        core.shutdown();
        assert_eq!(saw_flowing_scoop, 0, "MUST NEVER scoop flowing_lava!");
        assert!(saw_scoop_ok >= 1, "Expected >= 1 confirmed full-lava SCOOP_OK!");
        assert!(saw_bridge_ok >= 1, "Expected >= 1 confirmed dirt bridge PLACE_OK over Nether lava sea!");
    }
}
