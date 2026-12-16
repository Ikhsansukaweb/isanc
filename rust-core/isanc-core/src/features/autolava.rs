use crate::features::team::TeamCoordinator;
use crate::world::WorldTracker;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AutoLavaConfig {
    #[serde(default = "def_markup", alias = "priceMarkupPct")]
    pub order_price_markup_pct: f64,
    #[serde(default)]
    pub price_offset: i64,
    #[serde(default)]
    pub max_price_per_bucket: i64,
    #[serde(default = "def_fallback_bucket_price")]
    pub fallback_price: i64,
    #[serde(default)]
    pub max_order_amount: i32,
    #[serde(default)]
    pub reserve_balance: i64,
    #[serde(default = "def_true")]
    pub collect_half_inventory: bool,
    #[serde(default = "def_tax")]
    pub order_tax_pct: f64,
    #[serde(default = "def_search_r", alias = "scanRadius")]
    pub lava_search_radius: i32,
    #[serde(default = "def_profit_share")]
    pub profit_pay_pct: f64,
    #[serde(default = "def_true", alias = "enableAutoBridge")]
    pub auto_bridge: bool,
    #[serde(default = "def_true")]
    pub auto_buy_dirt: bool,
    #[serde(default = "def_max_dirt_price")]
    pub max_dirt_stack_price: i64,
    #[serde(default = "def_true")]
    pub auto_buy_food: bool,
    #[serde(default = "def_max_food_price")]
    pub max_food_stack_price: i64,
    #[serde(default = "def_food_item")]
    pub food_item: String,
    #[serde(default = "def_min_food")]
    pub min_food_count: i32,
    #[serde(default = "def_min_dirt")]
    pub min_bridge_blocks: i32,
    #[serde(default = "def_rtp_cmd")]
    pub rtp_command: String,
    #[serde(default)]
    pub team_mode: bool,
}

fn def_markup() -> f64 { 5.0 }
fn def_fallback_bucket_price() -> i64 { 2500 }
fn def_max_dirt_price() -> i64 { 50_000 }
fn def_max_food_price() -> i64 { 80_000 }
fn def_tax() -> f64 { 2.0 }
fn def_search_r() -> i32 { 96 }
fn def_profit_share() -> f64 { 50.0 }
fn def_true() -> bool { true }
fn def_food_item() -> String { "golden_carrot".into() }
fn def_min_food() -> i32 { 16 }
fn def_min_dirt() -> i32 { 8 }
fn def_rtp_cmd() -> String { "/rtp nether".into() }

impl Default for AutoLavaConfig {
    fn default() -> Self {
        Self {
            order_price_markup_pct: 5.0,
            price_offset: 0,
            max_price_per_bucket: 0,
            fallback_price: 2500,
            max_order_amount: 0,
            reserve_balance: 0,
            collect_half_inventory: true,
            order_tax_pct: 2.0,
            lava_search_radius: 96,
            profit_pay_pct: 50.0,
            auto_bridge: true,
            auto_buy_dirt: true,
            max_dirt_stack_price: 50_000,
            auto_buy_food: true,
            max_food_stack_price: 80_000,
            food_item: "golden_carrot".into(),
            min_food_count: 16,
            min_bridge_blocks: 8,
            rtp_command: "/rtp nether".into(),
            team_mode: false,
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
    pub team_mode: bool,
    pub team_slot: usize,
    pub team_total: usize,
    pub stats: AutoLavaStats,
    pub inventory: AutoLavaInvSnap,
}

#[derive(Debug, Clone)]
pub enum AutoLavaStep {
    Idle,
    SendCommand(String),
    OrderBuckets,
    BuyAhDirt,
    BuyAhFood,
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
    pub last_sell_trigger_ms: i64,
    pub order_retry_after_ms: i64,
    pub dirt_retry_after_ms: i64,
    pub food_retry_after_ms: i64,
    pub cycle_start_balance: i64,
    pub team_slot: usize,
    pub team_total: usize,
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
            last_sell_trigger_ms: 0,
            order_retry_after_ms: 0,
            dirt_retry_after_ms: 0,
            food_retry_after_ms: 0,
            cycle_start_balance: 0,
            team_slot: 0,
            team_total: 1,
        }
    }

    pub fn start(&mut self, cfg: Option<AutoLavaConfig>) {
        if let Some(c) = cfg {
            self.config = c;
        }
        self.running = true;
        self.state = "check_balance".into();
        self.status_text = "Starting Auto-Lava cycle (/bal)...".into();
        self.skipped_sources.clear();
        self.last_sell_trigger_ms = 0;
        self.order_retry_after_ms = 0;
        self.dirt_retry_after_ms = 0;
        self.food_retry_after_ms = 0;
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
                "Order filled {}/{}",
                self.stats.delivered_count,
                self.stats.ordered_amount.max(1)
            );
        }
    }

    /// Strict lava source finder — ONLY returns blocks where `is_lava_source(x,y,z)` is true
    /// (liquid_depth == 0), NEVER flowing lava! Uses accurate `feet_y = bot_y - 1.62`,
    /// respects Team Mode angular sectors & shared claims so teammates spread across the lava sea!
    pub fn find_nearest_lava_source(
        &self,
        world: &WorldTracker,
        bot_x: f64,
        bot_y: f64,
        bot_z: f64,
        bot_id: &str,
        team: Option<&TeamCoordinator>,
    ) -> Option<(i32, i32, i32)> {
        let feet_y = bot_y - 1.62;
        let bx = bot_x.floor() as i32;
        let by = feet_y.floor() as i32;
        let bz = bot_z.floor() as i32;
        let radius = self.config.lava_search_radius.clamp(16, 128);

        let (pref_x, pref_z) = if self.config.team_mode && self.team_total > 1 {
            let angle = (self.team_slot as f64 / self.team_total as f64) * std::f64::consts::TAU;
            (angle.cos(), angle.sin())
        } else {
            (0.0, 0.0)
        };

        // Pass 1: Reachable nearby source (radius 4) for instant scoop
        let mut best_near: Option<((i32, i32, i32), f64)> = None;
        for dy in -3..=2 {
            for dz in -4..=4 {
                for dx in -4..=4 {
                    let x = bx + dx;
                    let y = by + dy;
                    let z = bz + dz;
                    if self.skipped_sources.contains(&(x, y, z)) {
                        continue;
                    }
                    if self.config.team_mode {
                        if let Some(tc) = team {
                            if tc.is_claimed_by_other("autolava", bot_id, (x, y, z)) {
                                continue;
                            }
                        }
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
                        + ((y as f64 + 0.85 - bot_y).powi(2))
                        + ((z as f64 + 0.5 - bot_z).powi(2));
                    if d2 <= 19.36 && best_near.map(|(_, bd)| d2 < bd).unwrap_or(true) {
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
        let max_y = (by + 12).min(115);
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
                    if self.config.team_mode {
                        if let Some(tc) = team {
                            if tc.is_claimed_by_other("autolava", bot_id, (x, y, z)) {
                                continue;
                            }
                        }
                    }
                    if world.is_lava_source(x, y, z) && !world.is_solid(x, y + 1, z) {
                        let sea_bonus = [
                            world.is_lava_source(x + 1, y, z),
                            world.is_lava_source(x - 1, y, z),
                            world.is_lava_source(x, y, z + 1),
                            world.is_lava_source(x, y, z - 1),
                        ]
                        .iter()
                        .filter(|&&b| b)
                        .count();
                        let hdist = ((dx * dx + dz * dz) as f64).sqrt().max(1.0);
                        let sector_bonus = if self.config.team_mode && self.team_total > 1 {
                            let dot = (dx as f64 / hdist) * pref_x + (dz as f64 / hdist) * pref_z;
                            dot * 18.0
                        } else {
                            0.0
                        };
                        let score = hdist + ((y - by).abs() as f64 * 1.6) - (sea_bonus as f64 * 6.0) - sector_bonus;
                        if best_sea.map(|(_, bd)| score < bd).unwrap_or(true) {
                            best_sea = Some(((x, y, z), score));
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

    #[allow(clippy::too_many_arguments)]
    pub fn tick(
        &mut self,
        now_ms: i64,
        bot_id: &str,
        world: &WorldTracker,
        bot_x: f64,
        bot_y: f64,
        bot_z: f64,
        inv_snap: AutoLavaInvSnap,
        sell_in_progress: bool,
        team: Option<&TeamCoordinator>,
    ) -> AutoLavaStep {
        self.inv = inv_snap;
        if !self.running {
            return AutoLavaStep::Idle;
        }
        if self.config.team_mode {
            if let Some(tc) = team {
                let (s, t) = tc.slot_of("autolava", bot_id);
                self.team_slot = s;
                self.team_total = t.max(1);
            }
        } else {
            self.team_slot = 0;
            self.team_total = 1;
        }

        if sell_in_progress {
            self.state = "sell_lava".into();
            self.status_text = format!("Selling {} lava buckets...", self.inv.lava_buckets);
            return AutoLavaStep::Idle;
        }
        if now_ms - self.last_action_ms < 260 {
            return AutoLavaStep::Idle;
        }
        self.last_action_ms = now_ms;

        // If inventory full of lava buckets or no empty buckets + have lava -> sell ONCE cleanly!
        if (self.inv.free_slots == 0 && self.inv.lava_buckets > 0)
            || (self.inv.empty_buckets == 0 && self.inv.lava_buckets >= 6)
        {
            if now_ms - self.last_sell_trigger_ms >= 3500 {
                self.last_sell_trigger_ms = now_ms;
                self.state = "sell_lava".into();
                self.stats.lava_sold += self.inv.lava_buckets;
                self.status_text = format!("Selling {} lava buckets (/sell)...", self.inv.lava_buckets);
                return AutoLavaStep::SellAll;
            }
            return AutoLavaStep::Idle;
        }

        // 1) Auto-Buy Golden Carrot from /ah if food low and we have free space
        if self.config.auto_buy_food
            && self.inv.food_count < self.config.min_food_count.max(1)
            && self.inv.free_slots >= 1
            && now_ms >= self.food_retry_after_ms
        {
            self.state = "buying_food".into();
            self.status_text = format!("Buying {} from /ah...", self.config.food_item);
            return AutoLavaStep::BuyAhFood;
        }

        // 2) Auto-Buy Dirt from /ah if auto-bridge enabled and dirt low
        if self.config.auto_bridge
            && self.config.auto_buy_dirt
            && self.inv.bridge_blocks < self.config.min_bridge_blocks.max(1)
            && self.inv.free_slots >= 1
            && now_ms >= self.dirt_retry_after_ms
        {
            self.state = "buying_dirt".into();
            self.status_text = "Buying dirt stack from /ah dirt...".into();
            return AutoLavaStep::BuyAhDirt;
        }

        // 3) Need empty buckets -> run full DonutSMP /order buckets -> Your Orders -> New Order -> Wait -> Collect!
        if self.inv.empty_buckets == 0 {
            if now_ms >= self.order_retry_after_ms {
                self.state = "ordering_buckets".into();
                self.status_text = "Starting /order buckets pipeline...".into();
                return AutoLavaStep::OrderBuckets;
            }
            self.status_text = "Waiting before retrying bucket order...".into();
            return AutoLavaStep::Idle;
        }

        // We have empty buckets -> find lava source (NEVER flowing lava!)
        if let Some((lx, ly, lz)) = self.find_nearest_lava_source(world, bot_x, bot_y, bot_z, bot_id, team) {
            let d = ((lx as f64 + 0.5 - bot_x).powi(2)
                + (ly as f64 + 0.85 - bot_y).powi(2)
                + (lz as f64 + 0.5 - bot_z).powi(2))
            .sqrt();
            if d <= 4.35 {
                if self.config.team_mode {
                    if let Some(tc) = team {
                        tc.claim_block("autolava", bot_id, (lx, ly, lz), 4000);
                    }
                }
                self.state = "scoop_lava".into();
                self.status_text = format!("Scooping lava source ({}, {}, {})", lx, ly, lz);
                self.stats.lava_scooped += 1;
                return AutoLavaStep::ScoopSource(lx, ly, lz);
            }

            // Walk / bridge safely toward lava sea edge using FEET Y (NOT eye Y!)
            let feet_y = (bot_y - 1.62 + 0.05).floor() as i32;
            let dx = (lx as f64 + 0.5 - bot_x).signum() as i32;
            let dz = (lz as f64 + 0.5 - bot_z).signum() as i32;
            let nx = bot_x.floor() as i32 + dx;
            let nz = bot_z.floor() as i32 + dz;

            if self.config.auto_bridge && !world.is_solid(nx, feet_y - 1, nz) && self.inv.bridge_blocks > 0 {
                self.state = "bridge_to_lava".into();
                self.status_text = format!("Bridging to lava sea ({}, {}, {})", lx, ly, lz);
                self.stats.blocks_bridged += 1;
                return AutoLavaStep::BridgeAt(nx, feet_y - 1, nz);
            }

            // Stop 2 blocks back from the lava block itself so bot never steps into lava!
            let stand_x = (lx as f64 + 0.5) - (dx as f64) * 2.0;
            let stand_z = (lz as f64 + 0.5) - (dz as f64) * 2.0;
            self.state = "find_lava_sea".into();
            self.status_text = format!("Moving to lava source ({},{},{}) {:.1}m", lx, ly, lz, d);
            return AutoLavaStep::WalkTo(stand_x, feet_y as f64, stand_z);
        }

        // No lava source found in loaded radius -> RTP command (cooldown 8s)
        if now_ms - self.last_rtp_ms >= 8000 {
            self.last_rtp_ms = now_ms;
            self.stats.rtp_count += 1;
            self.skipped_sources.clear();
            self.state = "rtp_nether".into();
            let rtp = if self.config.rtp_command.trim().is_empty() {
                "/rtp nether".to_string()
            } else {
                self.config.rtp_command.clone()
            };
            self.status_text = format!("Searching new lava sea ({} #{})...", rtp, self.stats.rtp_count);
            return AutoLavaStep::SendCommand(rtp);
        }

        AutoLavaStep::Idle
    }

    pub fn snapshot(&self) -> AutoLavaSnapshot {
        AutoLavaSnapshot {
            running: self.running,
            state: self.state.clone(),
            status_text: self.status_text.clone(),
            team_mode: self.config.team_mode,
            team_slot: self.team_slot,
            team_total: self.team_total.max(1),
            stats: self.stats.clone(),
            inventory: self.inv.clone(),
        }
    }
}
