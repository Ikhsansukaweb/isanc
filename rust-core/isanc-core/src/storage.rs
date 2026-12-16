use chrono::Utc;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppConfig {
    #[serde(default = "default_theme_preset")]
    pub theme_preset: i32,
    #[serde(default = "default_custom_accent")]
    pub custom_accent: String,
    #[serde(default = "default_rounding")]
    pub rounding: f32,
    #[serde(default = "default_frame_limit")]
    pub frame_limit: i32,
    #[serde(default)]
    pub compact_rows: bool,
    #[serde(default)]
    pub auto_start_fleet: bool,
    #[serde(default = "default_true")]
    pub hide_non_schematic_coords: bool,
    #[serde(default = "default_max_bots_per_proxy")]
    pub max_bots_per_proxy: i32,
    #[serde(default = "default_render_dist")]
    pub render_distance_target: i32,
    #[serde(default)]
    pub discord_webhook_url: String,
    #[serde(default = "default_friends")]
    pub friends: Vec<String>,
    // Expanded UX, Appearance, Anti-Flag, Network & Automation Settings
    #[serde(default = "default_ui_scale")]
    pub ui_scale: f32,
    #[serde(default = "default_true")]
    pub enable_animations: bool,
    #[serde(default = "default_true")]
    pub enable_intro_anim: bool,
    #[serde(default = "default_true")]
    pub sfx_enabled: bool,
    #[serde(default = "default_sfx_vol")]
    pub sfx_volume: f32,
    #[serde(default = "default_true")]
    pub default_sprint: bool,
    #[serde(default = "default_rot_speed")]
    pub rot_speed_deg: f32,
    #[serde(default = "default_combat_reach")]
    pub combat_reach: f32,
    #[serde(default = "default_block_reach")]
    pub block_reach: f32,
    #[serde(default = "default_silence_sec")]
    pub silence_timeout_sec: i32,
    #[serde(default = "default_transport")]
    pub transport_pref: String,
    #[serde(default)]
    pub team_mode_default: bool,
    #[serde(default = "default_easyplace_mode")]
    pub easyplace_mode: String,
    #[serde(default = "default_autosell_mode")]
    pub auto_sell_mode_default: String,
    #[serde(default = "default_true")]
    pub auto_packet_batch: bool,
}

fn default_theme_preset() -> i32 { 1 }
fn default_custom_accent() -> String { "#06b6d4".to_string() }
fn default_rounding() -> f32 { 11.0 }
fn default_frame_limit() -> i32 { 60 }
fn default_true() -> bool { true }
fn default_max_bots_per_proxy() -> i32 { 2 }
fn default_render_dist() -> i32 { 96 }
fn default_ui_scale() -> f32 { 1.0 }
fn default_sfx_vol() -> f32 { 0.55 }
fn default_rot_speed() -> f32 { 40.0 }
fn default_combat_reach() -> f32 { 3.0 }
fn default_block_reach() -> f32 { 4.35 }
fn default_silence_sec() -> i32 { 22 }
fn default_transport() -> String { "auto".into() }
fn default_easyplace_mode() -> String { "autorotate_verified".into() }
fn default_autosell_mode() -> String { "container".into() }
fn default_friends() -> Vec<String> {
    vec!["Isan1".into(), "Isan3".into(), "Sannbets".into()]
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            theme_preset: default_theme_preset(),
            custom_accent: default_custom_accent(),
            rounding: default_rounding(),
            frame_limit: default_frame_limit(),
            compact_rows: false,
            auto_start_fleet: false,
            hide_non_schematic_coords: true,
            max_bots_per_proxy: default_max_bots_per_proxy(),
            render_distance_target: default_render_dist(),
            discord_webhook_url: String::new(),
            friends: default_friends(),
            ui_scale: default_ui_scale(),
            enable_animations: true,
            enable_intro_anim: true,
            sfx_enabled: true,
            sfx_volume: default_sfx_vol(),
            default_sprint: true,
            rot_speed_deg: default_rot_speed(),
            combat_reach: default_combat_reach(),
            block_reach: default_block_reach(),
            silence_timeout_sec: default_silence_sec(),
            transport_pref: default_transport(),
            team_mode_default: false,
            easyplace_mode: default_easyplace_mode(),
            auto_sell_mode_default: default_autosell_mode(),
            auto_packet_batch: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BotPacing {
    #[serde(default = "p65")] pub sell_move_min_ms: i32,
    #[serde(default = "p115")] pub sell_move_max_ms: i32,
    #[serde(default = "p250")] pub sell_pre_confirm_min_ms: i32,
    #[serde(default = "p450")] pub sell_pre_confirm_max_ms: i32,
    #[serde(default = "p500")] pub sell_post_confirm_min_ms: i32,
    #[serde(default = "p900")] pub sell_post_confirm_max_ms: i32,
    #[serde(default = "p10000")] pub reconnect_delay_ms: i32,
}
fn p65() -> i32 { 65 }
fn p115() -> i32 { 115 }
fn p250() -> i32 { 250 }
fn p450() -> i32 { 450 }
fn p500() -> i32 { 500 }
fn p900() -> i32 { 900 }
fn p10000() -> i32 { 10000 }

impl Default for BotPacing {
    fn default() -> Self {
        Self {
            sell_move_min_ms: 65,
            sell_move_max_ms: 115,
            sell_pre_confirm_min_ms: 250,
            sell_pre_confirm_max_ms: 450,
            sell_post_confirm_min_ms: 500,
            sell_post_confirm_max_ms: 900,
            reconnect_delay_ms: 10000,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BotSafety {
    #[serde(default = "default_friends")]
    pub whitelist: Vec<String>,
    #[serde(default = "default_stranger_action")]
    pub stranger_action: String,
    #[serde(default = "default_stranger_radius")]
    pub stranger_radius: i32,
    #[serde(default = "default_home_cmd")]
    pub home_command: String,
    #[serde(default = "default_min_dur")]
    pub min_durability_stop: i32,
    #[serde(default = "default_true")]
    pub auto_switch_pickaxe: bool,
    #[serde(default = "default_true")]
    pub alert_low_durability: bool,
}
fn default_stranger_action() -> String { "alert".into() }
fn default_stranger_radius() -> i32 { 24 }
fn default_home_cmd() -> String { "/home".into() }
fn default_min_dur() -> i32 { 15 }

impl Default for BotSafety {
    fn default() -> Self {
        Self {
            whitelist: default_friends(),
            stranger_action: default_stranger_action(),
            stranger_radius: default_stranger_radius(),
            home_command: default_home_cmd(),
            min_durability_stop: default_min_dur(),
            auto_switch_pickaxe: true,
            alert_low_durability: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AfkMinerCfg {
    #[serde(default)] pub enabled: bool,
    #[serde(default = "d260")] pub interval_ms: i32,
}
fn d260() -> i32 { 260 }
impl Default for AfkMinerCfg { fn default() -> Self { Self { enabled: false, interval_ms: 260 } } }

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MobGrinderCfg {
    #[serde(default)] pub enabled: bool,
    #[serde(default = "d4f")] pub range: f32,
    #[serde(default = "d650")] pub min_interval_ms: i32,
    #[serde(default = "d1100")] pub max_interval_ms: i32,
}
fn d4f() -> f32 { 4.0 }
fn d650() -> i32 { 650 }
fn d1100() -> i32 { 1100 }
impl Default for MobGrinderCfg {
    fn default() -> Self { Self { enabled: false, range: 4.0, min_interval_ms: 650, max_interval_ms: 1100 } }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CmdSchedCfg {
    #[serde(default)] pub enabled: bool,
    #[serde(default = "d_bal")] pub command: String,
    #[serde(default = "d300")] pub interval_sec: i32,
    #[serde(default = "d30")] pub jitter_sec: i32,
}
fn d_bal() -> String { "/bal".into() }
fn d300() -> i32 { 300 }
fn d30() -> i32 { 30 }
impl Default for CmdSchedCfg {
    fn default() -> Self { Self { enabled: false, command: "/bal".into(), interval_sec: 300, jitter_sec: 30 } }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AutoPlaceCfg {
    #[serde(default)] pub enabled: bool,
    #[serde(default = "d1200")] pub interval_ms: i32,
    #[serde(default)] pub hotbar_slot: i32,
}
fn d1200() -> i32 { 1200 }
impl Default for AutoPlaceCfg { fn default() -> Self { Self { enabled: false, interval_ms: 1200, hotbar_slot: 0 } } }

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AutoDropCfg {
    #[serde(default)] pub enabled: bool,
    #[serde(default = "d2500")] pub interval_ms: i32,
    #[serde(default = "d_drop_bl")] pub blacklist: Vec<String>,
}
fn d2500() -> i32 { 2500 }
fn d_drop_bl() -> Vec<String> {
    vec![
        "cobblestone", "cobbled_deepslate", "dirt", "gravel", "andesite", "diorite",
        "granite", "tuff", "netherrack", "rotten_flesh", "bone", "arrow",
    ].into_iter().map(String::from).collect()
}
impl Default for AutoDropCfg { fn default() -> Self { Self { enabled: false, interval_ms: 2500, blacklist: d_drop_bl() } } }

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AutoTotemCfg {
    #[serde(default)] pub enabled: bool,
    #[serde(default = "d1200")] pub interval_ms: i32,
}
impl Default for AutoTotemCfg { fn default() -> Self { Self { enabled: false, interval_ms: 1200 } } }

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AntiAfkProCfg {
    #[serde(default)] pub enabled: bool,
    #[serde(default = "d_strafe")] pub mode: String,
    #[serde(default = "d45")] pub interval_sec: i32,
    #[serde(default = "default_true")] pub jump: bool,
    #[serde(default)] pub sneak: bool,
    #[serde(default = "default_true")] pub swing: bool,
}
fn d_strafe() -> String { "strafe_jump".into() }
fn d45() -> i32 { 45 }
impl Default for AntiAfkProCfg {
    fn default() -> Self { Self { enabled: false, mode: "strafe_jump".into(), interval_sec: 45, jump: true, sneak: false, swing: true } }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BotAutomation {
    #[serde(default)] pub afk_miner: AfkMinerCfg,
    #[serde(default)] pub mob_grinder: MobGrinderCfg,
    #[serde(default)] pub command_scheduler: CmdSchedCfg,
    #[serde(default)] pub auto_place: AutoPlaceCfg,
    #[serde(default)] pub auto_drop: AutoDropCfg,
    #[serde(default)] pub auto_totem: AutoTotemCfg,
    #[serde(default)] pub anti_afk_pro: AntiAfkProCfg,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BotProfile {
    pub id: String,
    #[serde(default)] pub name: String,
    pub host: String,
    #[serde(default = "d19132")] pub port: u16,
    #[serde(default = "d_ver")] pub version: String,
    pub username: String,
    #[serde(default)] pub offline: bool,
    #[serde(default)] pub proxy_id: Option<String>,
    #[serde(default)] pub auto_start: bool,
    #[serde(default = "default_true")] pub auto_reconnect: bool,
    #[serde(default = "default_true")] pub auto_eat: bool,
    #[serde(default)] pub afk: bool,
    #[serde(default)] pub auto_sell: bool,
    #[serde(default = "default_autosell_mode")] pub auto_sell_mode: String,
    #[serde(default)] pub auto_pay: bool,
    #[serde(default)] pub auto_pay_target: String,
    #[serde(default)] pub pacing: BotPacing,
    #[serde(default)] pub safety: BotSafety,
    #[serde(default)] pub automation: BotAutomation,
}
fn d19132() -> u16 { 19132 }
fn d_ver() -> String { "1.26.60".into() }

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProxyEntry {
    pub id: String,
    pub host: String,
    #[serde(default = "d1080")] pub port: u16,
    #[serde(default)] pub username: String,
    #[serde(default)] pub password: String,
    #[serde(default = "d_untested")] pub status: String,
    #[serde(default = "d_neg1")] pub ping_ms: i32,
    #[serde(default)] pub udp_verified: bool,
    #[serde(default)] pub assigned_count: i32,
    #[serde(default)] pub last_error: String,
}
fn d1080() -> u16 { 1080 }
fn d_untested() -> String { "Untested".into() }
fn d_neg1() -> i32 { -1 }

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EconomyEvent {
    pub at: i64,
    #[serde(rename = "type")]
    pub kind: String, // "sell" | "pay"
    pub bot: String,
    #[serde(default)] pub target: String,
    pub amount: i64,
    #[serde(default)] pub stacks: i32,
    #[serde(default)] pub note: String,
}

pub fn normalize_friends(list: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    for raw in list {
        let clean = raw.trim();
        if clean.is_empty() { continue; }
        let key = clean.trim_start_matches('.').to_ascii_lowercase();
        if key.is_empty() || !seen.insert(key) { continue; }
        out.push(clean.to_string());
    }
    out
}

pub struct DataStore {
    pub data_dir: PathBuf,
    pub app_config: AppConfig,
    pub profiles: Vec<BotProfile>,
    pub proxies: Vec<ProxyEntry>,
    pub economy: Vec<EconomyEvent>,
}

impl DataStore {
    pub fn load(data_dir: &Path) -> Self {
        let _ = fs::create_dir_all(data_dir);
        let _ = fs::create_dir_all(data_dir.join("scripts"));
        let _ = fs::create_dir_all(data_dir.join("schematics"));
        let _ = fs::create_dir_all(data_dir.join("auth_cache"));

        let app_config: AppConfig = fs::read_to_string(data_dir.join("app_config.json"))
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default();

        let profiles: Vec<BotProfile> = fs::read_to_string(data_dir.join("profiles.json"))
            .ok()
            .and_then(|s| {
                serde_json::from_str::<Vec<BotProfile>>(&s).ok().or_else(|| {
                    serde_json::from_str::<serde_json::Value>(&s)
                        .ok()
                        .and_then(|v| v.get("profiles").cloned())
                        .and_then(|p| serde_json::from_value(p).ok())
                })
            })
            .unwrap_or_default();

        let proxies: Vec<ProxyEntry> = fs::read_to_string(data_dir.join("proxies.json"))
            .ok()
            .and_then(|s| {
                serde_json::from_str::<Vec<ProxyEntry>>(&s).ok().or_else(|| {
                    serde_json::from_str::<serde_json::Value>(&s)
                        .ok()
                        .and_then(|v| v.get("proxies").cloned())
                        .and_then(|p| serde_json::from_value(p).ok())
                })
            })
            .unwrap_or_default();

        let economy: Vec<EconomyEvent> = fs::read_to_string(data_dir.join("economy.json"))
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default();

        Self {
            data_dir: data_dir.to_path_buf(),
            app_config,
            profiles,
            proxies,
            economy,
        }
    }

    fn write_json_atomic(path: &Path, content: &str) {
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        let tmp = path.with_extension("json.tmp");
        if fs::write(&tmp, content).is_ok() {
            if fs::rename(&tmp, path).is_ok() {
                return;
            }
            // Windows fs::rename fails when destination exists; fallback cleanly
            let _ = fs::remove_file(&tmp);
        }
        let _ = fs::write(path, content);
    }

    pub fn save_app_config(&self) {
        if let Ok(s) = serde_json::to_string_pretty(&self.app_config) {
            Self::write_json_atomic(&self.data_dir.join("app_config.json"), &s);
        }
    }

    pub fn save_profiles(&self) {
        if let Ok(s) = serde_json::to_string_pretty(&self.profiles) {
            Self::write_json_atomic(&self.data_dir.join("profiles.json"), &s);
        }
    }

    /// Find an existing saved profile by ID or case-insensitive (username, host, port).
    pub fn find_profile(&self, id: Option<&str>, username: &str, host: &str, port: u16) -> Option<BotProfile> {
        if let Some(pid) = id.filter(|s| !s.trim().is_empty()) {
            if let Some(p) = self.profiles.iter().find(|x| x.id == pid) {
                return Some(p.clone());
            }
        }
        let u_low = username.trim().to_ascii_lowercase();
        let h_low = host.trim().to_ascii_lowercase();
        self.profiles
            .iter()
            .find(|x| {
                x.username.trim().to_ascii_lowercase() == u_low
                    && x.host.trim().to_ascii_lowercase() == h_low
                    && x.port == port
            })
            .cloned()
    }

    /// Insert or update a saved profile atomically, deduplicating by ID or (username, host, port)
    /// while preserving existing pacing/safety/automation settings when updating.
    pub fn upsert_profile(&mut self, mut prof: BotProfile) -> String {
        prof.username = prof.username.trim().to_string();
        prof.host = prof.host.trim().to_string();
        if prof.name.trim().is_empty() {
            prof.name = format!("{}@{}", prof.username, prof.host);
        }
        if prof.port == 0 {
            prof.port = 19132;
        }
        if prof.version.trim().is_empty() {
            prof.version = "1.26.60".into();
        }
        let u_low = prof.username.to_ascii_lowercase();
        let h_low = prof.host.to_ascii_lowercase();

        let existing_idx = if !prof.id.trim().is_empty() {
            self.profiles.iter().position(|p| p.id == prof.id)
        } else {
            None
        }
        .or_else(|| {
            self.profiles.iter().position(|p| {
                p.username.trim().to_ascii_lowercase() == u_low
                    && p.host.trim().to_ascii_lowercase() == h_low
                    && p.port == prof.port
            })
        });

        let final_id = if let Some(idx) = existing_idx {
            let prev = self.profiles[idx].clone();
            prof.id = prev.id.clone();
            prof.pacing = prev.pacing;
            prof.safety = prev.safety;
            prof.automation = prev.automation;
            self.profiles[idx] = prof;
            prev.id
        } else {
            if prof.id.trim().is_empty() {
                prof.id = format!("prof_{}", &uuid::Uuid::new_v4().to_string()[..8]);
            }
            let id = prof.id.clone();
            self.profiles.push(prof);
            id
        };
        self.save_profiles();
        final_id
    }

    pub fn save_proxies(&self) {
        if let Ok(s) = serde_json::to_string_pretty(&self.proxies) {
            Self::write_json_atomic(&self.data_dir.join("proxies.json"), &s);
        }
    }

    pub fn save_economy(&self) {
        let slice = if self.economy.len() > 2000 {
            &self.economy[self.economy.len() - 2000..]
        } else {
            &self.economy
        };
        if let Ok(s) = serde_json::to_string_pretty(slice) {
            Self::write_json_atomic(&self.data_dir.join("economy.json"), &s);
        }
    }

    pub fn record_economy(&mut self, kind: &str, bot: &str, target: &str, amount: i64, stacks: i32, note: &str) {
        self.economy.push(EconomyEvent {
            at: Utc::now().timestamp_millis(),
            kind: kind.to_string(),
            bot: bot.to_string(),
            target: target.to_string(),
            amount,
            stacks,
            note: note.to_string(),
        });
        if self.economy.len() > 2500 {
            self.economy.drain(0..500);
        }
        self.save_economy();
    }

    pub fn economy_summary_json(&self, hours: i64) -> serde_json::Value {
        let now_ms = Utc::now().timestamp_millis();
        let cutoff = now_ms - hours.max(1) * 3_600_000;
        let last_hour_cutoff = now_ms - 3_600_000;

        let mut sell_total = 0i64;
        let mut sell_stacks = 0i32;
        let mut sell_count = 0i32;
        let mut pay_total = 0i64;
        let mut pay_count = 0i32;
        let mut last_hour_sell = 0i64;
        let mut last_hour_stacks = 0i32;

        let mut by_bot: HashMap<String, (i64, i32, i32, i64, i32)> = HashMap::new();
        let mut hourly = vec![0i64; hours.clamp(1, 48) as usize];
        let mut recent = Vec::new();

        for ev in &self.economy {
            if ev.at < cutoff { continue; }
            recent.push(ev.clone());
            let entry = by_bot.entry(ev.bot.clone()).or_insert((0, 0, 0, 0, 0));
            if ev.kind == "sell" {
                sell_total += ev.amount;
                sell_stacks += ev.stacks;
                sell_count += 1;
                entry.0 += ev.amount;
                entry.1 += ev.stacks;
                entry.2 += 1;
                if ev.at >= last_hour_cutoff {
                    last_hour_sell += ev.amount;
                    last_hour_stacks += ev.stacks;
                }
                let age_h = ((now_ms - ev.at).max(0) / 3_600_000) as usize;
                let idx = hourly.len().saturating_sub(1).saturating_sub(age_h);
                if idx < hourly.len() {
                    hourly[idx] += ev.amount;
                }
            } else if ev.kind == "pay" {
                pay_total += ev.amount;
                pay_count += 1;
                entry.3 += ev.amount;
                entry.4 += 1;
            }
        }

        let bots_arr: Vec<serde_json::Value> = by_bot
            .into_iter()
            .map(|(bot, (st, ss, sc, pt, pc))| {
                serde_json::json!({
                    "bot": bot,
                    "sellTotal": st,
                    "sellStacks": ss,
                    "sellCount": sc,
                    "payTotal": pt,
                    "payCount": pc
                })
            })
            .collect();

        let hourly_arr: Vec<serde_json::Value> = hourly
            .into_iter()
            .map(|sell| serde_json::json!({ "sell": sell }))
            .collect();

        recent.reverse();
        recent.truncate(80);

        serde_json::json!({
            "ok": true,
            "totals": {
                "sellTotal": sell_total,
                "sellStacks": sell_stacks,
                "sellCount": sell_count,
                "payTotal": pay_total,
                "payCount": pay_count,
                "lastHourSell": last_hour_sell,
                "lastHourStacks": last_hour_stacks
            },
            "bots": bots_arr,
            "hourly": hourly_arr,
            "recent": recent
        })
    }

    pub fn list_scripts(&self) -> Vec<(String, String)> {
        let dir = self.data_dir.join("scripts");
        let mut out = Vec::new();
        if let Ok(rd) = fs::read_dir(&dir) {
            for e in rd.flatten() {
                let p = e.path();
                if p.is_file() {
                    if let Some(nm) = p.file_name().and_then(|n| n.to_str()) {
                        let content = fs::read_to_string(&p).unwrap_or_default();
                        out.push((nm.to_string(), content));
                    }
                }
            }
        }
        out.sort_by(|a, b| a.0.cmp(&b.0));
        out
    }

    pub fn list_schematics(&self) -> Vec<String> {
        let dir = self.data_dir.join("schematics");
        let mut out = Vec::new();
        if let Ok(rd) = fs::read_dir(&dir) {
            for e in rd.flatten() {
                let p = e.path();
                if p.is_file() {
                    if let Some(nm) = p.file_name().and_then(|n| n.to_str()) {
                        if nm.ends_with(".litematic") || nm.ends_with(".schem") || nm.ends_with(".schematic") {
                            out.push(nm.to_string());
                        }
                    }
                }
            }
        }
        out.sort();
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn profile_upsert_dedupes_preserves_settings_and_persists_atomically() {
        let dir = std::env::temp_dir().join(format!("isanc_prof_test_{}", uuid::Uuid::new_v4()));
        let mut store = DataStore::load(&dir);
        let id1 = store.upsert_profile(BotProfile {
            id: String::new(),
            name: "Main".into(),
            host: "Donutsmp.net".into(),
            port: 19132,
            version: "1.26.60".into(),
            username: "Isan5".into(),
            offline: false,
            proxy_id: None,
            auto_start: true,
            auto_reconnect: true,
            auto_eat: true,
            afk: false,
            auto_sell: true,
            auto_sell_mode: "container".into(),
            auto_pay: true,
            auto_pay_target: "Sannbets".into(),
            pacing: BotPacing { reconnect_delay_ms: 15000, ..Default::default() },
            safety: BotSafety::default(),
            automation: BotAutomation::default(),
        });
        assert_eq!(store.profiles.len(), 1);
        assert_eq!(store.profiles[0].pacing.reconnect_delay_ms, 15000);

        // Upserting same (username, host, port) with different casing & empty ID must UPDATE, not duplicate,
        // and preserve pacing/safety/automation!
        let id2 = store.upsert_profile(BotProfile {
            id: String::new(),
            name: "Main Updated".into(),
            host: "donutsmp.net".into(),
            port: 19132,
            version: "1.26.60".into(),
            username: "isan5".into(),
            offline: false,
            proxy_id: None,
            auto_start: true,
            auto_reconnect: true,
            auto_eat: true,
            afk: false,
            auto_sell: false,
            auto_sell_mode: "container".into(),
            auto_pay: true,
            auto_pay_target: "Isan1".into(),
            pacing: BotPacing::default(),
            safety: BotSafety::default(),
            automation: BotAutomation::default(),
        });
        assert_eq!(id1, id2);
        assert_eq!(store.profiles.len(), 1);
        assert_eq!(store.profiles[0].pacing.reconnect_delay_ms, 15000);
        assert_eq!(store.profiles[0].auto_pay_target, "Isan1");

        // Reload from disk to prove atomic save_profiles() succeeded
        let reloaded = DataStore::load(&dir);
        assert_eq!(reloaded.profiles.len(), 1);
        assert_eq!(reloaded.profiles[0].id, id1);
        assert_eq!(reloaded.profiles[0].auto_pay_target, "Isan1");

        let _ = fs::remove_dir_all(&dir);
    }
}
