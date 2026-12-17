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
    pub current_target: Option<(i32, i32, i32)>,
    pub current_target_since_ms: i64,
    pub unreachable_skips: u32,
    pub last_action_ms: i64,
    pub last_wide_scan_ms: i64,
    pub last_rtp_ms: i64,
    pub last_rtp_origin: Option<(f64, f64)>,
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
            current_target: None,
            current_target_since_ms: 0,
            unreachable_skips: 0,
            last_action_ms: 0,
            last_wide_scan_ms: 0,
            last_rtp_ms: 0,
            last_rtp_origin: None,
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
        self.current_target = None;
        self.current_target_since_ms = 0;
        self.unreachable_skips = 0;
        self.last_wide_scan_ms = 0;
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

    pub fn mark_current_unreachable(&mut self) {
        if let Some(pos) = self.current_target.take() {
            self.skipped_sources.insert(pos);
        }
        self.unreachable_skips = self.unreachable_skips.saturating_add(1);
    }

    /// Find the closest safe walkable shore block within 3 blocks of lava `(lx, ly, lz)`
    /// that has clear fluid line-of-sight and is within Java's 4.5m bucket raycast range.
    fn find_shore_for_lava(
        world: &WorldTracker,
        bot_x: f64,
        bot_y: f64,
        bot_z: f64,
        lx: i32,
        ly: i32,
        lz: i32,
    ) -> Option<((i32, i32, i32), f64)> {
        let feet_y = (bot_y - 1.62 + 0.05).floor() as i32;
        let tx = lx as f64 + 0.5;
        let ty = ly as f64 + 0.82;
        let tz = lz as f64 + 0.5;
        let mut best_stand: Option<((i32, i32, i32), f64)> = None;
        for sy in (ly..=(ly + 3)).rev() {
            for dz in -3..=3i32 {
                for dx in -3..=3i32 {
                    if dx == 0 && dz == 0 {
                        continue;
                    }
                    let sx = lx + dx;
                    let sz = lz + dz;
                    if !crate::features::pathfinder::is_walkable_stand(world, sx, sy, sz)
                        || crate::features::pathfinder::has_adjacent_lava(world, sx, sy, sz)
                    {
                        continue;
                    }
                    let eye_x = sx as f64 + 0.5;
                    let eye_y = sy as f64 + 1.62;
                    let eye_z = sz as f64 + 0.5;
                    let sd = ((tx - eye_x).powi(2) + (ty - eye_y).powi(2) + (tz - eye_z).powi(2)).sqrt();
                    if sd <= 4.15 && Self::has_clear_fluid_los(world, eye_x, eye_y, eye_z, lx, ly, lz) {
                        let walk_d = ((eye_x - bot_x).powi(2) + (eye_z - bot_z).powi(2)).sqrt()
                            + ((sy - feet_y).abs() as f64 * 1.8);
                        if best_stand.map(|(_, bd)| walk_d < bd).unwrap_or(true) {
                            best_stand = Some(((sx, sy, sz), walk_d));
                        }
                    }
                }
            }
        }
        best_stand
    }

    pub fn on_balance_detected(&mut self, bal: i64) {
        if self.cycle_start_balance == 0 {
            self.cycle_start_balance = bal;
        }
        if bal >= 15_000 && self.stats.balance < 15_000 {
            // Balance recovered (e.g. after /sell) -> allow dirt/food restock again!
            self.dirt_retry_after_ms = 0;
            self.food_retry_after_ms = 0;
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

    /// Strict clear line-of-sight from bot eye to a lava source block.
    /// Java `BucketItem.use()` raycasts `Block.OUTLINE` BEFORE `Fluid.SOURCE_ONLY`, so if ANY solid
    /// shore ledge intersects (or nearly grazes!) the ray, the scoop silently fails!
    fn has_clear_fluid_los_single(
        world: &WorldTracker,
        x0: f64,
        y0: f64,
        z0: f64,
        x1: f64,
        y1: f64,
        z1: f64,
        target: (i32, i32, i32),
    ) -> bool {
        let dx = x1 - x0;
        let dy = y1 - y0;
        let dz = z1 - z0;
        let dist = (dx * dx + dy * dy + dz * dz).sqrt();
        if dist < 0.05 {
            return true;
        }
        let steps = (dist / 0.08).ceil() as i32;
        for s in 1..steps {
            let t = (s as f64) / (steps as f64);
            let rx = x0 + dx * t;
            let ry = y0 + dy * t;
            let rz = z0 + dz * t;
            let px = rx.floor() as i32;
            let py = ry.floor() as i32;
            let pz = rz.floor() as i32;
            if (px, py, pz) == target {
                return true;
            }
            if world.is_solid(px, py, pz) {
                return false;
            }
            // Reject rays grazing within 0.16m above a solid shore ledge (prevents Java/Paper outline clip!)
            if t > 0.12 {
                let py_lo = (ry - 0.16).floor() as i32;
                if (px, py_lo, pz) != target && world.is_solid(px, py_lo, pz) {
                    return false;
                }
            }
            // Any other lava block blocking our ray before target means ray stops early on that block
            if world.is_lava_any(px, py, pz) {
                return false;
            }
        }
        true
    }

    fn has_clear_fluid_los(
        world: &WorldTracker,
        x0: f64,
        y0: f64,
        z0: f64,
        lx: i32,
        ly: i32,
        lz: i32,
    ) -> bool {
        let tx = lx as f64 + 0.5;
        let tz = lz as f64 + 0.5;
        Self::has_clear_fluid_los_single(world, x0, y0, z0, tx, ly as f64 + 0.82, tz, (lx, ly, lz))
            && Self::has_clear_fluid_los_single(world, x0, y0, z0, tx, ly as f64 + 0.65, tz, (lx, ly, lz))
    }

    /// Pass 1 (ultra-fast): Reachable nearby surface lava source within 4.3m with CLEAR fluid LOS.
    pub fn find_immediate_lava_source(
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
                    if dx == 0 && dz == 0 && dy <= 0 {
                        continue;
                    }
                    if world.is_solid(x, y + 1, z) || world.is_lava_any(x, y + 1, z) {
                        continue;
                    }
                    let tx = x as f64 + 0.5;
                    let ty = y as f64 + 0.82;
                    let tz = z as f64 + 0.5;
                    let d2 = (tx - bot_x).powi(2) + (ty - bot_y).powi(2) + (tz - bot_z).powi(2);
                    if d2 <= 18.49 // <= 4.30m (Java BucketItem.use() fluid raycast range is 4.5m!)
                        && Self::has_clear_fluid_los(world, bot_x, bot_y, bot_z, x, y, z)
                        && best_near.map(|(_, bd)| d2 < bd).unwrap_or(true)
                    {
                        best_near = Some(((x, y, z), d2));
                    }
                }
            }
        }
        best_near.map(|(pos, _)| pos)
    }

    /// Pass 2 (wide shore scan): Finds the nearest reachable shore-backed lava source in loaded chunks.
    pub fn find_wide_lava_source(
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

        // Pass 2: Wide lava SHORE scan across loaded chunks (NEVER pick deep-ocean tiles with no shore!)
        // Collect top shore-backed candidates and verify real 3D A* reachability so a bot spawned on a high
        // Nether cliff (e.g. y=52 above y=31 lava sea) immediately /rtp's instead of skipping 10,000 unreachable tiles!
        let mut candidates: Vec<((i32, i32, i32), (i32, i32, i32), f64)> = Vec::new();
        let min_y = (by - 20).max(4);
        let max_y = (by + 8).min(115);
        let scan_r = radius.min(48);
        let mut dz = -scan_r;
        while dz <= scan_r {
            let mut dx = -scan_r;
            while dx <= scan_r {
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
                    if world.is_lava_source(x, y, z) && !world.is_solid(x, y + 1, z) && !world.is_lava_any(x, y + 1, z) {
                        // Fast shore pre-filter: must have at least one solid block within ±2 horizontally
                        let near_land = [
                            (2, 0), (-2, 0), (0, 2), (0, -2),
                            (1, 0), (-1, 0), (0, 1), (0, -1),
                        ].iter().any(|&(ox, oz)| {
                            world.is_solid(x + ox, y, z + oz)
                                || world.is_solid(x + ox, y + 1, z + oz)
                                || world.is_solid(x + ox, y + 2, z + oz)
                        });
                        if !near_land {
                            break;
                        }
                        if let Some((shore, _)) = Self::find_shore_for_lava(world, bot_x, bot_y, bot_z, x, y, z) {
                            let hdist = ((dx * dx + dz * dz) as f64).sqrt().max(1.0);
                            let sector_bonus = if self.config.team_mode && self.team_total > 1 {
                                let dot = (dx as f64 / hdist) * pref_x + (dz as f64 / hdist) * pref_z;
                                dot * 18.0
                            } else {
                                0.0
                            };
                            let score = hdist + ((shore.1 - by).abs() as f64 * 2.5) - sector_bonus;
                            candidates.push(((x, y, z), shore, score));
                        }
                        break;
                    }
                }
                dx += 2;
            }
            dz += 2;
        }
        candidates.sort_by(|a, b| a.2.partial_cmp(&b.2).unwrap_or(std::cmp::Ordering::Equal));
        let bot_feet_y = bot_y - 1.62;
        for &(lpos, shore, _) in candidates.iter().take(4) {
            let route = crate::features::pathfinder::find_path_3d_ex(
                world,
                bot_x,
                bot_y,
                bot_z,
                shore.0 as f64 + 0.5,
                shore.1 as f64,
                shore.2 as f64 + 0.5,
                1800,
                true,
            );
            // Accept COMPLETE routes to shore, OR partial routes that make real progress
            // (closer by >= 5m and within 6 blocks vertically — still rejects sheer 20-block cliffs!).
            if let Some(&(end_x, end_y, end_z)) = route.last() {
                let sx = shore.0 as f64 + 0.5;
                let sy = shore.1 as f64;
                let sz = shore.2 as f64 + 0.5;
                let start_hd = ((bot_x - sx).powi(2) + (bot_z - sz).powi(2)).sqrt();
                let end_hd = ((end_x - sx).powi(2) + (end_z - sz).powi(2)).sqrt();
                let end_dy = (end_y - sy).abs();
                let complete = end_hd <= 2.5 && end_dy <= 1.5;
                let strong_progress = (start_hd - end_hd) >= 5.0
                    && end_dy <= 6.0
                    && (end_y - bot_feet_y).abs() <= 10.0;
                if complete || strong_progress {
                    return Some(lpos);
                }
            }
        }
        None
    }

    pub fn find_nearest_lava_source(
        &self,
        world: &WorldTracker,
        bot_x: f64,
        bot_y: f64,
        bot_z: f64,
        bot_id: &str,
        team: Option<&TeamCoordinator>,
    ) -> Option<(i32, i32, i32)> {
        self.find_immediate_lava_source(world, bot_x, bot_y, bot_z, bot_id, team)
            .or_else(|| self.find_wide_lava_source(world, bot_x, bot_y, bot_z, bot_id, team))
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

        // Sell safely BEFORE risking death with large stacks of lava buckets in the Nether!
        if (self.inv.free_slots <= 2 && self.inv.lava_buckets > 0)
            || self.inv.lava_buckets >= 12
            || (self.inv.empty_buckets == 0 && self.inv.lava_buckets >= 4)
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

        // Never open /ah GUIs while standing right on a lava edge (prevents burning to death in GUI!),
        // and don't spam /ah dirt/food when known balance is too low (< $4,000)!
        let cur_bx = bot_x.floor() as i32;
        let cur_by = (bot_y - 1.62 + 0.05).floor() as i32;
        let cur_bz = bot_z.floor() as i32;
        let near_lava_danger = world.is_lava_any(cur_bx, cur_by, cur_bz)
            || crate::features::pathfinder::has_adjacent_lava(world, cur_bx, cur_by, cur_bz);
        let can_afford_ah_supply = self.stats.balance == 0 || self.stats.balance >= 4_000;

        // 1) Auto-Buy Golden Carrot from /ah if food low, safe spot, affordable balance, and free space
        if self.config.auto_buy_food
            && !near_lava_danger
            && can_afford_ah_supply
            && self.inv.food_count < self.config.min_food_count.max(1)
            && self.inv.free_slots >= 2
            && now_ms >= self.food_retry_after_ms
        {
            self.state = "buying_food".into();
            self.status_text = format!("Buying {} from /ah...", self.config.food_item);
            return AutoLavaStep::BuyAhFood;
        }

        // 2) Auto-Buy Dirt from /ah if auto-bridge enabled, safe spot, affordable balance, and dirt low
        if self.config.auto_bridge
            && self.config.auto_buy_dirt
            && !near_lava_danger
            && can_afford_ah_supply
            && self.inv.bridge_blocks < self.config.min_bridge_blocks.max(1)
            && self.inv.free_slots >= 2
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

        // 4) If configured for Nether (/rtp nether) and currently NOT in Nether (dim != 1),
        // go straight to Nether FIRST instead of wasting time on tiny Overworld lava puddles!
        let wants_nether = self.config.rtp_command.to_ascii_lowercase().contains("nether");
        if wants_nether && world.dimension != 1 {
            if now_ms - self.last_rtp_ms >= 18_000 {
                self.last_rtp_ms = now_ms;
                self.stats.rtp_count += 1;
                self.skipped_sources.clear();
                self.state = "rtp_nether".into();
                let rtp = self.config.rtp_command.clone();
                self.status_text = format!("Entering Nether lava sea ({} #{})...", rtp, self.stats.rtp_count);
                return AutoLavaStep::SendCommand(rtp);
            }
            self.state = "rtp_nether".into();
            self.status_text = "Waiting for /rtp nether warmup/cooldown...".into();
            return AutoLavaStep::Idle;
        }

        // Detect actual teleport completion (position jumped >16m) and only THEN reset skipped_sources!
        if let Some((ox, oz)) = self.last_rtp_origin {
            if ((bot_x - ox).powi(2) + (bot_z - oz).powi(2)).sqrt() > 16.0 {
                self.last_rtp_origin = None;
                self.skipped_sources.clear();
                self.current_target = None;
                self.unreachable_skips = 0;
                self.last_wide_scan_ms = 0;
            }
        }

        // Wait for chunks to finish loading after /rtp or spawn before deciding no lava is reachable
        if world.chunk_count() < 16 {
            self.status_text = format!("Loading Nether chunks ({}/16)...", world.chunk_count());
            return AutoLavaStep::Idle;
        }
        if now_ms - self.last_rtp_ms < 5_500 {
            self.status_text = "Waiting for /rtp teleport to settle...".into();
            return AutoLavaStep::Idle;
        }

        // 1) Pass 1 (always runs, <0.05ms): immediately scoop any reachable lava right in front of the bot!
        // 2) Keep a sticky target while walking toward a lava shore (up to 12s) so A* doesn't zig-zag!
        // 3) Pass 2 (wide shore + A* scan): rate-limited to max once per 2.5s; NEVER fall through to /rtp
        //    when throttled (wait for the real Pass-2 scan first!).
        let immediate_lava = self.find_immediate_lava_source(world, bot_x, bot_y, bot_z, bot_id, team);
        let sticky_ok = self.current_target.filter(|&(lx, ly, lz)| {
            now_ms - self.current_target_since_ms < 12_000
                && !self.skipped_sources.contains(&(lx, ly, lz))
                && world.is_lava_source(lx, ly, lz)
                && !world.is_solid(lx, ly + 1, lz)
                && !world.is_lava_any(lx, ly + 1, lz)
        });
        let found_lava = if let Some(pos) = immediate_lava.or(sticky_ok) {
            Some(pos)
        } else if self.unreachable_skips >= 8 {
            None
        } else if now_ms - self.last_wide_scan_ms < 2_500 {
            // Wide scan on cooldown — stay idle until cooldown expires (do NOT prematurely /rtp!).
            return AutoLavaStep::Idle;
        } else {
            self.last_wide_scan_ms = now_ms;
            let next = self.find_wide_lava_source(world, bot_x, bot_y, bot_z, bot_id, team);
            self.current_target = next;
            self.current_target_since_ms = now_ms;
            next
        };

        // We have empty buckets -> find lava source (NEVER flowing lava!)
        if self.unreachable_skips < 8 {
            if let Some((lx, ly, lz)) = found_lava {
                let tx = lx as f64 + 0.5;
                let ty = ly as f64 + 0.82;
                let tz = lz as f64 + 0.5;
                let d = ((tx - bot_x).powi(2) + (ty - bot_y).powi(2) + (tz - bot_z).powi(2)).sqrt();
                if d <= 4.25 && Self::has_clear_fluid_los(world, bot_x, bot_y, bot_z, lx, ly, lz) {
                    self.current_target = None;
                    self.unreachable_skips = 0;
                    // Pause ~610ms after firing a scoop so Paper/Geyser inventory + block updates settle cleanly
                    self.last_action_ms = now_ms + 350;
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

                // Pick a real walkable safe shore block near the lava with clear fluid LOS!
                let feet_y = (bot_y - 1.62 + 0.05).floor() as i32;
                if let Some(((sx, sy, sz), _)) = Self::find_shore_for_lava(world, bot_x, bot_y, bot_z, lx, ly, lz) {
                    self.state = "find_lava_sea".into();
                    self.status_text = format!("Approaching lava ({},{},{}) via shore ({},{},{})", lx, ly, lz, sx, sy, sz);
                    return AutoLavaStep::WalkTo(sx as f64 + 0.5, sy as f64, sz as f64 + 0.5);
                }

                // Otherwise bridge along ONE cardinal axis toward the lava sea if we have blocks
                let raw_dx = tx - bot_x;
                let raw_dz = tz - bot_z;
                let dx = if raw_dx.abs() > 0.25 { raw_dx.signum() as i32 } else { 0 };
                let dz = if raw_dz.abs() > 0.25 { raw_dz.signum() as i32 } else { 0 };
                let (bdx, bdz) = if raw_dx.abs() >= raw_dz.abs() { (dx, 0) } else { (0, dz) };
                let nx = bot_x.floor() as i32 + bdx;
                let nz = bot_z.floor() as i32 + bdz;

                if self.config.auto_bridge
                    && (bdx != 0 || bdz != 0)
                    && !world.is_solid(nx, feet_y - 1, nz)
                    && self.inv.bridge_blocks > 0
                {
                    self.state = "bridge_to_lava".into();
                    self.status_text = format!("Bridging to lava sea ({}, {}, {})", lx, ly, lz);
                    self.stats.blocks_bridged += 1;
                    return AutoLavaStep::BridgeAt(nx, feet_y - 1, nz);
                }

                // Cannot reach/scoop this lava without bridge blocks -> skip it and look for another reachable source or RTP!
                self.skipped_sources.insert((lx, ly, lz));
                self.current_target = None;
                self.unreachable_skips = self.unreachable_skips.saturating_add(1);
                self.state = "find_lava_sea".into();
                self.status_text = format!("Skipped unreachable lava ({},{},{}) — scanning next...", lx, ly, lz);
                return AutoLavaStep::Idle;
            }
        }

        // No reachable lava shore found -> RTP command (cooldown 18s so DonutSMP warmup/cooldown never cancels!)
        let since_rtp = now_ms - self.last_rtp_ms;
        if since_rtp >= 18_000 {
            self.last_rtp_ms = now_ms;
            self.last_rtp_origin = Some((bot_x, bot_z));
            self.stats.rtp_count += 1;
            self.current_target = None;
            self.unreachable_skips = 0;
            self.state = "rtp_nether".into();
            let rtp = if self.config.rtp_command.trim().is_empty() {
                "/rtp nether".to_string()
            } else {
                self.config.rtp_command.clone()
            };
            self.status_text = format!("Searching new lava sea ({} #{})...", rtp, self.stats.rtp_count);
            return AutoLavaStep::SendCommand(rtp);
        }

        let rem_s = ((18_000 - since_rtp) / 1000).max(1);
        self.state = "find_lava_sea".into();
        self.status_text = format!("No reachable lava here — next /rtp in {}s...", rem_s);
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
