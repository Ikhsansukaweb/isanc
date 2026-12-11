use crate::world::WorldTracker;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AutoLavaConfig {
    #[serde(default = "def_markup")]
    pub order_price_markup_pct: f64,
    #[serde(default = "def_tax")]
    pub order_tax_pct: f64,
    #[serde(default = "def_search_r")]
    pub lava_search_radius: i32,
    #[serde(default = "def_profit_share")]
    pub profit_pay_pct: f64,
    #[serde(default = "def_true")]
    pub auto_buy_dirt: bool,
    #[serde(default = "def_true")]
    pub auto_buy_food: bool,
    #[serde(default = "def_food_item")]
    pub food_item: String,
    #[serde(default = "def_min_food")]
    pub min_food_count: i32,
    #[serde(default = "def_min_dirt")]
    pub min_bridge_blocks: i32,
}

fn def_markup() -> f64 {
    5.0
}
fn def_tax() -> f64 {
    2.0
}
fn def_search_r() -> i32 {
    96
}
fn def_profit_share() -> f64 {
    50.0
}
fn def_true() -> bool {
    true
}
fn def_food_item() -> String {
    "golden_carrot".into()
}
fn def_min_food() -> i32 {
    16
}
fn def_min_dirt() -> i32 {
    32
}

impl Default for AutoLavaConfig {
    fn default() -> Self {
        Self {
            order_price_markup_pct: 5.0,
            order_tax_pct: 2.0,
            lava_search_radius: 96,
            profit_pay_pct: 50.0,
            auto_buy_dirt: true,
            auto_buy_food: true,
            food_item: "golden_carrot".into(),
            min_food_count: 16,
            min_bridge_blocks: 32,
        }
    }
}

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AutoLavaStats {
    pub balance: i64,
    pub last_market_bucket_price: i64,
    pub order_price: i64,
    pub ordered_amount: i32,
    pub delivered_count: i32,
    pub orders_placed: i32,
    pub buckets_collected: i32,
    pub lava_scooped: i32,
    pub lava_sold: i32,
    pub rtp_count: i32,
    pub blocks_bridged: i32,
    pub dirt_stacks_bought: i32,
    pub food_stacks_bought: i32,
    pub cycles_completed: i32,
    pub last_cycle_profit: i64,
    pub total_profit_paid: i64,
}

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AutoLavaInvSnap {
    pub empty_buckets: i32,
    pub lava_buckets: i32,
    pub bridge_blocks: i32,
    pub food_count: i32,
    pub free_slots: i32,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AutoLavaSnapshot {
    pub running: bool,
    pub state: String,
    pub status_text: String,
    pub stats: AutoLavaStats,
    pub inventory: AutoLavaInvSnap,
}

#[derive(Debug, Clone)]
pub enum AutoLavaStep {
    Idle,
    SendCommand(String),
    ScoopSource(i32, i32, i32),
    WalkTo(f64, f64, f64),
    BridgeAt(i32, i32, i32),
    SellAll,
    PayHalfProfit(i64),
}

pub struct AutoLavaEngine {
    pub running: bool,
    pub state: String,
    pub status_text: String,
    pub config: AutoLavaConfig,
    pub stats: AutoLavaStats,
    pub inv: AutoLavaInvSnap,
    pub skipped_sources: HashSet<(i32, i32, i32)>,
    pub last_action_ms: i64,
    pub last_rtp_ms: i64,
    pub cycle_start_balance: i64,
}

impl Default for AutoLavaEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl AutoLavaEngine {
    pub fn new() -> Self {
        Self {
            running: false,
            state: "idle".into(),
            status_text: "Idle".into(),
            config: AutoLavaConfig::default(),
            stats: AutoLavaStats::default(),
            inv: AutoLavaInvSnap::default(),
            skipped_sources: HashSet::new(),
            last_action_ms: 0,
            last_rtp_ms: 0,
            cycle_start_balance: 0,
        }
    }

    pub fn start(&mut self, cfg: Option<AutoLavaConfig>) {
        if let Some(c) = cfg {
            self.config = c;
        }
        self.running = true;
        self.state = "check_balance".into();
        self.status_text = "Memulai siklus Auto Lava (/bal)...".into();
        self.skipped_sources.clear();
    }

    pub fn stop(&mut self) {
        self.running = false;
        self.state = "idle".into();
        self.status_text = "Idle".into();
    }

    pub fn update_config(&mut self, cfg: AutoLavaConfig) {
        self.config = cfg;
    }

    pub fn on_balance_detected(&mut self, bal: i64) {
        if self.cycle_start_balance == 0 {
            self.cycle_start_balance = bal;
        }
        self.stats.balance = bal;
    }

    pub fn on_delivery_chat(&mut self, count: i32) {
        self.stats.delivered_count += count;
        if self.running && self.state == "wait_delivery" {
            self.status_text = format!(
                "Order terisi {}/{}",
                self.stats.delivered_count,
                self.stats.ordered_amount.max(1)
            );
        }
    }

    /// Strict lava source finder — ONLY returns blocks where `is_lava_source(x,y,z)` is true
    /// (liquid_depth == 0), NEVER flowing lava! Prefers lava sea clusters over isolated 1-block pools.
    pub fn find_nearest_lava_source(
        &self,
        world: &WorldTracker,
        bot_x: f64,
        bot_y: f64,
        bot_z: f64,
    ) -> Option<(i32, i32, i32)> {
        let bx = bot_x.floor() as i32;
        let by = bot_y.floor() as i32;
        let bz = bot_z.floor() as i32;
        let radius = self.config.lava_search_radius.clamp(16, 128);

        // Pass 1: Reachable nearby source (radius 5) for instant scoop
        let mut best_near: Option<((i32, i32, i32), f64)> = None;
        for dy in -3..=2 {
            for dz in -5..=5 {
                for dx in -5..=5 {
                    let x = bx + dx;
                    let y = by + dy;
                    let z = bz + dz;
                    if self.skipped_sources.contains(&(x, y, z)) {
                        continue;
                    }
                    if !world.is_lava_source(x, y, z) {
                        continue;
                    }
                    // Ensure not directly under bot's own feet and top is open
                    if dx == 0 && dz == 0 && dy <= 0 {
                        continue;
                    }
                    if world.is_solid(x, y + 1, z) {
                        continue;
                    }
                    let d2 = ((x as f64 + 0.5 - bot_x).powi(2))
                        + ((y as f64 + 0.5 - (bot_y + 1.2)).powi(2))
                        + ((z as f64 + 0.5 - bot_z).powi(2));
                    if d2 <= 22.0 && best_near.map(|(_, bd)| d2 < bd).unwrap_or(true) {
                        best_near = Some(((x, y, z), d2));
                    }
                }
            }
        }
        if let Some((pos, _)) = best_near {
            return Some(pos);
        }

        // Pass 2: Wide lava sea scan across loaded chunks (step 2 for speed)
        let mut best_sea: Option<((i32, i32, i32), f64)> = None;
        let min_y = (by - 28).max(4);
        let max_y = (by + 12).min(110);
        let mut dz = -radius;
        while dz <= radius {
            let mut dx = -radius;
            while dx <= radius {
                for y in (min_y..=max_y).rev() {
                    let x = bx + dx;
                    let z = bz + dz;
                    if self.skipped_sources.contains(&(x, y, z)) {
                        continue;
                    }
                    if world.is_lava_source(x, y, z) && !world.is_solid(x, y + 1, z) {
                        // Prefer sea (at least 2 adjacent lava sources)
                        let sea_bonus = [
                            world.is_lava_source(x + 1, y, z),
                            world.is_lava_source(x - 1, y, z),
                            world.is_lava_source(x, y, z + 1),
                            world.is_lava_source(x, y, z - 1),
                        ]
                        .iter()
                        .filter(|&&b| b)
                        .count();
                        let dist = ((dx * dx + dz * dz) as f64).sqrt()
                            + ((y - by).abs() as f64 * 1.8)
                            - (sea_bonus as f64 * 6.0);
                        if best_sea.map(|(_, bd)| dist < bd).unwrap_or(true) {
                            best_sea = Some(((x, y, z), dist));
                        }
                        break;
                    }
                }
                dx += 2;
            }
            dz += 2;
        }
        best_sea.map(|(p, _)| p)
    }

    pub fn tick(
        &mut self,
        now_ms: i64,
        world: &WorldTracker,
        bot_x: f64,
        bot_y: f64,
        bot_z: f64,
        inv_snap: AutoLavaInvSnap,
    ) -> AutoLavaStep {
        self.inv = inv_snap;
        if !self.running {
            return AutoLavaStep::Idle;
        }
        if now_ms - self.last_action_ms < 220 {
            return AutoLavaStep::Idle;
        }
        self.last_action_ms = now_ms;

        // If inventory full of lava buckets or no empty buckets + have lava -> sell!
        if (self.inv.free_slots == 0 && self.inv.lava_buckets > 0)
            || (self.inv.empty_buckets == 0 && self.inv.lava_buckets >= 10)
        {
            self.state = "sell_lava".into();
            self.status_text = format!("Menjual {} lava bucket (/sell)...", self.inv.lava_buckets);
            return AutoLavaStep::SellAll;
        }

        // Need empty buckets?
        if self.inv.empty_buckets == 0 {
            if self.state == "check_balance" {
                self.state = "check_market_order".into();
                self.status_text = "Cek saldo /bal untuk order bucket...".into();
                return AutoLavaStep::SendCommand("/bal".into());
            }
            if self.state == "check_market_order" {
                self.state = "wait_delivery".into();
                self.status_text = "Cek harga market /order buckets (+5%)...".into();
                return AutoLavaStep::SendCommand("/order buckets".into());
            }
            self.status_text = "Menunggu bucket dari /order (kosong di inventory)".into();
            return AutoLavaStep::Idle;
        }

        // We have empty buckets -> find lava source (NEVER flowing lava!)
        if let Some((lx, ly, lz)) = self.find_nearest_lava_source(world, bot_x, bot_y, bot_z) {
            let d = ((lx as f64 + 0.5 - bot_x).powi(2)
                + (ly as f64 + 0.5 - (bot_y + 1.2)).powi(2)
                + (lz as f64 + 0.5 - bot_z).powi(2))
            .sqrt();
            if d <= 4.3 {
                self.state = "scoop_lava".into();
                self.status_text = format!("Mengambil lava source ({}, {}, {})", lx, ly, lz);
                self.stats.lava_scooped += 1;
                return AutoLavaStep::ScoopSource(lx, ly, lz);
            }

            // Walk / bridge safely toward lava sea edge (stay 2 blocks back from lava)
            let dx = (lx as f64 + 0.5 - bot_x).signum() as i32;
            let dz = (lz as f64 + 0.5 - bot_z).signum() as i32;
            let nx = bot_x.floor() as i32 + dx;
            let ny = bot_y.floor() as i32;
            let nz = bot_z.floor() as i32 + dz;

            if !world.is_solid(nx, ny - 1, nz) && self.inv.bridge_blocks > 0 {
                self.state = "bridge_to_lava".into();
                self.status_text = format!("Bridging menuju laut lava ({}, {}, {})", lx, ly, lz);
                self.stats.blocks_bridged += 1;
                return AutoLavaStep::BridgeAt(nx, ny - 1, nz);
            }

            self.state = "find_lava_sea".into();
            self.status_text = format!("Menuju sumber lava ({}, {}, {}) jarak {:.1}m", lx, ly, lz, d);
            return AutoLavaStep::WalkTo(nx as f64 + 0.5, ny as f64, nz as f64 + 0.5);
        }

        // No lava source found in loaded radius -> /rtp nether (cooldown 8s)
        if now_ms - self.last_rtp_ms >= 8000 {
            self.last_rtp_ms = now_ms;
            self.stats.rtp_count += 1;
            self.skipped_sources.clear();
            self.state = "rtp_nether".into();
            self.status_text = format!("Mencari laut lava baru (/rtp nether #{})...", self.stats.rtp_count);
            return AutoLavaStep::SendCommand("/rtp nether".into());
        }

        AutoLavaStep::Idle
    }

    pub fn snapshot(&self) -> AutoLavaSnapshot {
        AutoLavaSnapshot {
            running: self.running,
            state: self.state.clone(),
            status_text: self.status_text.clone(),
            stats: self.stats.clone(),
            inventory: self.inv.clone(),
        }
    }
}
