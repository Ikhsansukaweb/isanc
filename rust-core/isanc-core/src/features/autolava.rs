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
fn def_max_food_price() -> i64 { 120_000 }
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
            max_food_stack_price: 120_000,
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
    pub order_fail_streak: u32,
    pub dirt_retry_after_ms: i64,
    pub food_retry_after_ms: i64,
    pub bridge_dir: Option<(i32, i32)>,
    pub bridge_target: Option<(i32, i32, i32)>,
    pub bridge_step_since_ms: i64,
    pub bridge_stuck_blocks: HashSet<(i32, i32, i32)>,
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
            order_fail_streak: 0,
            dirt_retry_after_ms: 0,
            food_retry_after_ms: 0,
            bridge_dir: None,
            bridge_target: None,
            bridge_step_since_ms: 0,
            bridge_stuck_blocks: HashSet::new(),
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
        self.order_fail_streak = 0;
        self.dirt_retry_after_ms = 0;
        self.food_retry_after_ms = 0;
        self.bridge_dir = None;
        self.bridge_target = None;
        self.bridge_step_since_ms = 0;
        self.bridge_stuck_blocks.clear();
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

    /// Strict FULL STILL LAVA SOURCE check (NEVER flowing lava, NEVER submerged pit lava!).
    /// - Requires `world.is_lava_source(x, y, z)` (`minecraft:lava[liquid_depth == 0]` ONLY).
    /// - Requires open exposed air/non-solid/non-lava space directly above `(x, y + 1, z)`.
    /// - Anti-pit flowing-lava guard: rejects submerged holes underneath a lava sea (`y == 30`)
    ///   where >= 2 cardinal neighbors at `(x±1, y+1, z±1)` are lava (which immediately flow in
    ///   and fill `(x, y+1, z)` with `flowing_lava`!).
    /// - Nether waterfall guard: in the Nether (`dim == 1`), ignores stray 1-block ceiling/wall
    ///   lava pockets high above the lava sea (`y > 33`) unless surrounded by >= 3 source blocks.
    pub fn is_scoopable_lava_source(world: &WorldTracker, x: i32, y: i32, z: i32) -> bool {
        if !world.is_lava_source(x, y, z) {
            return false;
        }
        if world.is_solid(x, y + 1, z) || world.is_lava_any(x, y + 1, z) {
            return false;
        }
        // Reject submerged pits underneath a lava sea (e.g. Y=30 directly below a freshly scooped Y=31 hole)
        let mut above_lava_nbrs = 0u8;
        for &(ox, oz) in &[(1, 0), (-1, 0), (0, 1), (0, -1)] {
            if world.is_lava_any(x + ox, y + 1, z + oz) {
                above_lava_nbrs += 1;
            }
        }
        if above_lava_nbrs >= 2 {
            return false;
        }
        // In the Nether, avoid tiny 1-block waterfall pockets high up on caves/walls (Y > 33)
        if world.dimension == 1 && y > 33 {
            let mut pool_srcs = 0u8;
            for dz in -1..=1 {
                for dx in -1..=1 {
                    if (dx != 0 || dz != 0) && world.is_lava_source(x + dx, y, z + dz) {
                        pool_srcs += 1;
                    }
                }
            }
            if pool_srcs < 3 {
                return false;
            }
        }
        true
    }

    /// Find the closest safe walkable shore block within 3 blocks of lava `(lx, ly, lz)`
    /// that has clear fluid line-of-sight and is within clean steep bucket raycast range (`<= 3.80m`).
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
        for sy in (ly + 1..=(ly + 3)).rev() {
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
                    if sd <= 3.80 && Self::has_clear_fluid_los(world, eye_x, eye_y, eye_z, lx, ly, lz) {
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

    pub fn has_clear_fluid_los(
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
                    if !Self::is_scoopable_lava_source(world, x, y, z) {
                        continue;
                    }
                    if dx == 0 && dz == 0 && dy <= 0 {
                        continue;
                    }
                    let tx = x as f64 + 0.5;
                    let ty = y as f64 + 0.82;
                    let tz = z as f64 + 0.5;
                    let d2 = (tx - bot_x).powi(2) + (ty - bot_y).powi(2) + (tz - bot_z).powi(2);
                    if d2 <= 14.82 // <= 3.85m (clean steep fluid raycast — avoids grazing flowing lava!)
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
                    if Self::is_scoopable_lava_source(world, x, y, z) {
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

    /// Count unskipped full lava sources ahead in a 14-block-long x 7-block-wide cone along cardinal `(dx, dz)`.
    fn count_sea_lava_ahead(
        &self,
        world: &WorldTracker,
        sx: i32,
        sea_y: i32,
        sz: i32,
        dx: i32,
        dz: i32,
    ) -> usize {
        let mut count = 0usize;
        let (px, pz) = (-dz, dx); // perpendicular unit vector
        for step in 1..=14i32 {
            for lat in -3..=3i32 {
                let x = sx + dx * step + px * lat;
                let z = sz + dz * step + pz * lat;
                if !self.skipped_sources.contains(&(x, sea_y, z))
                    && Self::is_scoopable_lava_source(world, x, sea_y, z)
                {
                    count += 1;
                }
            }
        }
        count
    }

    /// True if advancing 1 block in `(dx, dz)` from `(bx, feet_y, bz)` leads out over a real lava sea.
    fn can_bridge_step(
        &self,
        world: &WorldTracker,
        bx: i32,
        feet_y: i32,
        bz: i32,
        sea_y: i32,
        dx: i32,
        dz: i32,
    ) -> bool {
        let nx = bx + dx;
        let nz = bz + dz;
        let bridge_y = feet_y - 1;
        if self.bridge_stuck_blocks.contains(&(nx, bridge_y, nz)) {
            return false;
        }
        // Head & feet clearance along the bridge step (never walk into a wall or lava body!)
        if !crate::features::pathfinder::is_passable(world, nx, feet_y, nz)
            || !crate::features::pathfinder::is_passable(world, nx, feet_y + 1, nz)
            || crate::features::pathfinder::has_adjacent_lava(world, nx, feet_y, nz)
        {
            return false;
        }
        // Must have lava at `sea_y` directly beneath/at next step OR within 3 blocks straight ahead
        let over_lava = (1..=3i32).any(|s| {
            let cx = bx + dx * s;
            let cz = bz + dz * s;
            world.is_lava_any(cx, sea_y, cz)
                || world.is_lava_any(cx - dz, sea_y, cz + dx)
                || world.is_lava_any(cx + dz, sea_y, cz - dx)
        });
        over_lava && self.count_sea_lava_ahead(world, bx, sea_y, bz, dx, dz) >= 2
    }

    /// Pass 2B-1 (immediate bridge continuation): If the bot is already at a lava sea edge/bridge
    /// (`feet_y == sea_y + 2` or `sea_y + 1`), extend the bridge 1 block forward OR step onto the
    /// newly placed bridge block so Pass 1 can scoop all newly reachable full lava sources!
    fn find_active_bridge_action(
        &mut self,
        world: &WorldTracker,
        bot_x: f64,
        bot_y: f64,
        bot_z: f64,
        now_ms: i64,
    ) -> Option<AutoLavaStep> {
        if !self.config.auto_bridge || self.inv.bridge_blocks <= 0 {
            return None;
        }
        let mut bx = bot_x.floor() as i32;
        let feet_y = (bot_y - 1.62 + 0.05).floor() as i32;
        let mut bz = bot_z.floor() as i32;
        let bridge_y = feet_y - 1;

        // If actively sneaking out on a block overhang to place `bridge_target`, NEVER cancel or pull back
        // just because `bot_x.floor()` crossed the edge into the target air/lava cell!
        if let Some((tx, ty, tz)) = self.bridge_target {
            if ty == bridge_y && !world.is_solid(tx, ty, tz) && !self.bridge_stuck_blocks.contains(&(tx, ty, tz)) {
                let hd = ((bot_x - (tx as f64 + 0.5)).powi(2) + (bot_z - (tz as f64 + 0.5)).powi(2)).sqrt();
                if hd <= 1.75 {
                    if now_ms - self.bridge_step_since_ms > 4_500 {
                        self.bridge_stuck_blocks.insert((tx, ty, tz));
                        self.bridge_dir = None;
                        self.bridge_target = None;
                    } else {
                        self.state = "bridge_to_lava".into();
                        self.status_text = format!("Placing bridge block @ ({},{},{})...", tx, ty, tz);
                        return Some(AutoLavaStep::BridgeAt(tx, ty, tz));
                    }
                }
            } else if world.is_solid(tx, ty, tz) {
                self.bridge_target = None;
            }
        }

        // If on a sneak overhang, snap `(bx, bz)` to the solid block supporting our 0.299m AABB footprint!
        if !world.is_standable_solid(bx, bridge_y, bz) {
            let r = 0.299;
            let mut snapped = None;
            for &(cx, cz) in &[
                (bot_x - r, bot_z), (bot_x + r, bot_z), (bot_x, bot_z - r), (bot_x, bot_z + r),
                (bot_x - r, bot_z - r), (bot_x + r, bot_z - r), (bot_x - r, bot_z + r), (bot_x + r, bot_z + r),
            ] {
                let sx = cx.floor() as i32;
                let sz = cz.floor() as i32;
                if world.is_standable_solid(sx, bridge_y, sz) {
                    snapped = Some((sx, sz));
                    break;
                }
            }
            if let Some((sx, sz)) = snapped {
                bx = sx;
                bz = sz;
            } else {
                return None;
            }
        }

        // Prefer bridging 1 block ABOVE lava (`sea_y = feet_y - 2`, e.g. Y=32 dirt over Y=31 lava!)
        // with fallback to flush (`feet_y - 1`, works on BOTH Y=31 lava seas AND Y=45/Y=58 Nether lava lakes!).
        let candidate_sea_ys = [feet_y - 2, feet_y - 1];
        let mut chosen: Option<(i32, (i32, i32), usize)> = None;
        for &sy in &candidate_sea_ys {
            if sy < 4 || sy > 115 {
                continue;
            }
            // Keep our sticky bridge direction if it still leads into open full lava sources!
            if let Some((sdx, sdz)) = self.bridge_dir {
                if self.can_bridge_step(world, bx, feet_y, bz, sy, sdx, sdz) {
                    let c = self.count_sea_lava_ahead(world, bx, sy, bz, sdx, sdz);
                    chosen = Some((sy, (sdx, sdz), c));
                    break;
                }
            }
            // Otherwise evaluate all 4 cardinal directions and pick the densest open lava sea!
            const DIRS: [(i32, i32); 4] = [(1, 0), (-1, 0), (0, 1), (0, -1)];
            let mut best_dir: Option<((i32, i32), usize)> = None;
            for &(dx, dz) in &DIRS {
                if self.can_bridge_step(world, bx, feet_y, bz, sy, dx, dz) {
                    let c = self.count_sea_lava_ahead(world, bx, sy, bz, dx, dz);
                    if best_dir.map(|(_, bc)| c > bc).unwrap_or(true) {
                        best_dir = Some(((dx, dz), c));
                    }
                }
            }
            if let Some((d, c)) = best_dir {
                chosen = Some((sy, d, c));
                break;
            }
        }

        let (sea_y, (dx, dz), ahead_cnt) = chosen?;
        self.bridge_dir = Some((dx, dz));
        let nx = bx + dx;
        let nz = bz + dz;

        if !world.is_solid(nx, bridge_y, nz) {
            // Watchdog: if the same bridge cell fails to confirm for >4.5s, mark it stuck & switch dir!
            if self.bridge_target == Some((nx, bridge_y, nz)) {
                if now_ms - self.bridge_step_since_ms > 4_500 {
                    self.bridge_stuck_blocks.insert((nx, bridge_y, nz));
                    self.bridge_dir = None;
                    self.bridge_target = None;
                    return None;
                }
            } else {
                self.bridge_target = Some((nx, bridge_y, nz));
                self.bridge_step_since_ms = now_ms;
                self.stats.blocks_bridged += 1;
            }
            self.state = "bridge_to_lava".into();
            self.status_text = format!(
                "Bridging over lava sea @ ({},{},{}) [{} sources ahead]",
                nx, bridge_y, nz, ahead_cnt
            );
            return Some(AutoLavaStep::BridgeAt(nx, bridge_y, nz));
        }

        // Next bridge block IS ALREADY SOLID -> step forward onto it so Pass 1 scoops new lava!
        self.bridge_target = None;
        if crate::features::pathfinder::is_walkable_stand(world, nx, feet_y, nz)
            && !crate::features::pathfinder::has_adjacent_lava(world, nx, feet_y, nz)
        {
            self.state = "bridge_to_lava".into();
            self.status_text = format!(
                "Advancing along bridge ({},{},{}) [sea Y={}, {} sources]",
                nx, feet_y, nz, sea_y, ahead_cnt
            );
            return Some(AutoLavaStep::WalkTo(
                nx as f64 + 0.5,
                feet_y as f64,
                nz as f64 + 0.5,
            ));
        }
        None
    }

    /// Pass 2B-2 (bridge launchpad finder): When all immediate shore lava is scooped, walk to the
    /// closest safe shore/bridge edge facing an open lava sea (`>= 4` full lava sources ahead)
    /// so `find_active_bridge_action` can bridge right out over the sea instead of `/rtp`-ing!
    fn find_bridge_launchpad(
        &self,
        world: &WorldTracker,
        bot_x: f64,
        bot_y: f64,
        bot_z: f64,
    ) -> Option<((i32, i32, i32), (i32, i32))> {
        if !self.config.auto_bridge || self.inv.bridge_blocks <= 0 {
            return None;
        }
        let feet_y = (bot_y - 1.62 + 0.05).floor() as i32;
        let bx = bot_x.floor() as i32;
        let bz = bot_z.floor() as i32;
        let scan_r = self.config.lava_search_radius.clamp(16, 48);
        // Support BOTH the main Nether Y=31 lava sea AND real upper Nether lava lakes (e.g. Y=45/Y=58)!
        let min_sea_y = (feet_y - 18).max(4);
        let max_sea_y = (feet_y + 6).min(115);

        const DIRS: [(i32, i32); 4] = [(1, 0), (-1, 0), (0, 1), (0, -1)];
        let mut candidates: Vec<((i32, i32, i32), (i32, i32), f64)> = Vec::new();

        let mut dz = -scan_r;
        while dz <= scan_r {
            let mut dx = -scan_r;
            while dx <= scan_r {
                let sx = bx + dx;
                let sz = bz + dz;
                for sea_y in (min_sea_y..=max_sea_y).rev() {
                    // Check stand at `sea_y + 2` (preferred: bridge in air at `sea_y + 1`) and `sea_y + 1` (flush)
                    for &sy in &[sea_y + 2, sea_y + 1] {
                        if !crate::features::pathfinder::is_walkable_stand(world, sx, sy, sz)
                            || crate::features::pathfinder::has_adjacent_lava(world, sx, sy, sz)
                        {
                            continue;
                        }
                        for &(ddx, ddz) in &DIRS {
                            let nx = sx + ddx;
                            let nz = sz + ddz;
                            if world.is_solid(nx, sy - 1, nz)
                                || self.bridge_stuck_blocks.contains(&(nx, sy - 1, nz))
                            {
                                continue;
                            }
                            if !crate::features::pathfinder::is_passable(world, nx, sy, nz)
                                || !crate::features::pathfinder::is_passable(world, nx, sy + 1, nz)
                                || crate::features::pathfinder::has_adjacent_lava(world, nx, sy, nz)
                            {
                                continue;
                            }
                            if !world.is_lava_any(nx, sea_y, nz)
                                && !world.is_lava_any(nx + ddx, sea_y, nz + ddz)
                            {
                                continue;
                            }
                            let ahead = self.count_sea_lava_ahead(world, sx, sea_y, sz, ddx, ddz);
                            if ahead >= 4 {
                                let hd = ((dx * dx + dz * dz) as f64).sqrt();
                                let elev_bonus = if sy == sea_y + 2 { 4.5 } else { 0.0 };
                                let sea_bonus = if world.dimension == 1 && (29..=32).contains(&sea_y) { 4.0 } else { 0.0 };
                                let score = hd + ((sy - feet_y).abs() as f64 * 2.4)
                                    - (ahead.min(25) as f64 * 0.45)
                                    - elev_bonus
                                    - sea_bonus;
                                candidates.push(((sx, sy, sz), (ddx, ddz), score));
                            }
                        }
                    }
                }
                dx += 2;
            }
            dz += 2;
        }

        candidates.sort_by(|a, b| a.2.partial_cmp(&b.2).unwrap_or(std::cmp::Ordering::Equal));
        let bot_feet_y = bot_y - 1.62;
        for &(pad, dir, _) in candidates.iter().take(6) {
            let route = crate::features::pathfinder::find_path_3d_ex(
                world,
                bot_x,
                bot_y,
                bot_z,
                pad.0 as f64 + 0.5,
                pad.1 as f64,
                pad.2 as f64 + 0.5,
                1800,
                true,
            );
            if let Some(&(end_x, end_y, end_z)) = route.last() {
                let px = pad.0 as f64 + 0.5;
                let py = pad.1 as f64;
                let pz = pad.2 as f64 + 0.5;
                let start_hd = ((bot_x - px).powi(2) + (bot_z - pz).powi(2)).sqrt();
                let end_hd = ((end_x - px).powi(2) + (end_z - pz).powi(2)).sqrt();
                let end_dy = (end_y - py).abs();
                let complete = end_hd <= 2.2 && end_dy <= 1.5;
                let strong_progress = (start_hd - end_hd) >= 4.0
                    && end_dy <= 5.0
                    && (end_y - bot_feet_y).abs() <= 9.0;
                if complete || strong_progress {
                    return Some((pad, dir));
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

        // Sell safely BEFORE risking death OR ordering new buckets while still holding lava buckets!
        if (self.inv.free_slots <= 2 && self.inv.lava_buckets > 0)
            || self.inv.lava_buckets >= 12
            || (self.inv.empty_buckets == 0 && self.inv.lava_buckets > 0)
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
            if near_lava_danger {
                // Step back from lava shore before opening /order GUI!
                for dz in -3..=3i32 {
                    for dx in -3..=3i32 {
                        if dx == 0 && dz == 0 { continue; }
                        let sx = cur_bx + dx;
                        let sz = cur_bz + dz;
                        if crate::features::pathfinder::is_walkable_stand(world, sx, cur_by, sz)
                            && !crate::features::pathfinder::has_adjacent_lava(world, sx, cur_by, sz)
                        {
                            self.state = "step_safe".into();
                            self.status_text = "Stepping away from lava before /order...".into();
                            return AutoLavaStep::WalkTo(sx as f64 + 0.5, cur_by as f64, sz as f64 + 0.5);
                        }
                    }
                }
            }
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
                self.bridge_stuck_blocks.clear();
                self.bridge_dir = None;
                self.bridge_target = None;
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

        // 1) Pass 1 (always runs, <0.05ms): immediately scoop any reachable FULL lava source right here!
        if let Some((lx, ly, lz)) = self.find_immediate_lava_source(world, bot_x, bot_y, bot_z, bot_id, team) {
            self.current_target = None;
            self.bridge_target = None;
            self.unreachable_skips = 0;
            // Pause ~610ms after firing a scoop so Paper/Geyser inventory + block updates settle cleanly
            self.last_action_ms = now_ms + 350;
            if self.config.team_mode {
                if let Some(tc) = team {
                    tc.claim_block("autolava", bot_id, (lx, ly, lz), 4000);
                }
            }
            self.state = "scoop_lava".into();
            self.status_text = format!("Scooping full lava source ({}, {}, {})", lx, ly, lz);
            self.stats.lava_scooped += 1;
            return AutoLavaStep::ScoopSource(lx, ly, lz);
        }

        // 2) Pass 2B-1 (ACTIVE BRIDGE CONTINUATION): If already on a lava-sea edge or active dirt bridge,
        //    keep extending the bridge straight out across the lava sea instead of wandering or /rtp-ing!
        if let Some(bridge_step) = self.find_active_bridge_action(world, bot_x, bot_y, bot_z, now_ms) {
            self.unreachable_skips = 0;
            return bridge_step;
        }

        // 3) Pass 2A (sticky / wide shore scan): Walk to a nearby reachable shore-backed full lava source!
        let sticky_ok = self.current_target.filter(|&(lx, ly, lz)| {
            now_ms - self.current_target_since_ms < 12_000
                && !self.skipped_sources.contains(&(lx, ly, lz))
                && Self::is_scoopable_lava_source(world, lx, ly, lz)
        });
        let found_lava = if let Some(pos) = sticky_ok {
            Some(pos)
        } else if self.unreachable_skips >= 8 {
            None
        } else if now_ms - self.last_wide_scan_ms < 2_200 {
            // Wide scan on cooldown — stay idle until cooldown expires (do NOT prematurely /rtp!).
            return AutoLavaStep::Idle;
        } else {
            self.last_wide_scan_ms = now_ms;
            let next = self.find_wide_lava_source(world, bot_x, bot_y, bot_z, bot_id, team);
            self.current_target = next;
            self.current_target_since_ms = now_ms;
            next
        };

        if self.unreachable_skips < 8 {
            if let Some((lx, ly, lz)) = found_lava {
                if let Some(((sx, sy, sz), _)) = Self::find_shore_for_lava(world, bot_x, bot_y, bot_z, lx, ly, lz) {
                    self.state = "find_lava_sea".into();
                    self.status_text = format!("Approaching lava ({},{},{}) via shore ({},{},{})", lx, ly, lz, sx, sy, sz);
                    return AutoLavaStep::WalkTo(sx as f64 + 0.5, sy as f64, sz as f64 + 0.5);
                }
                self.skipped_sources.insert((lx, ly, lz));
                self.current_target = None;
                self.unreachable_skips = self.unreachable_skips.saturating_add(1);
                self.state = "find_lava_sea".into();
                self.status_text = format!("Skipped unreachable lava ({},{},{}) — scanning next...", lx, ly, lz);
                return AutoLavaStep::Idle;
            }
        }

        // 4) Pass 2B-2 (BRIDGE LAUNCHPAD): All shore tiles scooped? Walk to the closest safe edge
        //    facing the open lava sea and start bridging out across it instead of spamming /rtp!
        if let Some(((px, py, pz), dir)) = self.find_bridge_launchpad(world, bot_x, bot_y, bot_z) {
            self.bridge_dir = Some(dir);
            self.unreachable_skips = 0;
            self.state = "bridge_to_lava".into();
            self.status_text = format!("Walking to bridge launchpad ({},{},{})...", px, py, pz);
            return AutoLavaStep::WalkTo(px as f64 + 0.5, py as f64, pz as f64 + 0.5);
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::palette::PALETTE;

    fn make_world_with_16_chunks() -> WorldTracker {
        let mut wt = WorldTracker::new();
        wt.dimension = 1; // Nether
        // Populate 16 empty chunk columns so world.chunk_count() >= 16
        for cz in -2..2 {
            for cx in -2..2 {
                wt.insert_empty_chunk_for_test(cx, cz);
            }
        }
        wt
    }

    #[test]
    fn palette_only_marks_full_still_lava_as_source() {
        let mut lava_srcs = 0usize;
        let mut lava_non_srcs = 0usize;
        let mut flowing_srcs = 0usize;
        for (rid, st) in PALETTE.states.iter().enumerate() {
            let nm = PALETTE.name(rid as u32);
            if nm == "lava" {
                if st.is_lava_source() {
                    lava_srcs += 1;
                } else {
                    lava_non_srcs += 1;
                }
            } else if nm == "flowing_lava" && st.is_lava_source() {
                flowing_srcs += 1;
            }
        }
        assert_eq!(lava_srcs, 1, "Only liquid_depth==0 minecraft:lava may be a source!");
        assert_eq!(lava_non_srcs, 15, "All 15 flowing liquid_depth 1..15 states must NOT be sources!");
        assert_eq!(flowing_srcs, 0, "No flowing_lava state may ever be a lava source!");
    }

    #[test]
    fn scoopable_filter_rejects_flowing_pit_and_wall_waterfall() {
        let mut wt = make_world_with_16_chunks();
        let lava_src = PALETTE.find_first_state("lava").expect("lava[0]");
        let lava_flow = lava_src + 2; // liquid_depth=2
        let flowing_lava = PALETTE.find_first_state("flowing_lava").expect("flowing_lava[0]") + 1;
        let netherrack = PALETTE.find_first_state("netherrack").expect("netherrack");

        // 1) Open surface Y=31 full lava source -> scoopable
        wt.set_block(5, 31, 5, lava_src);
        assert!(AutoLavaEngine::is_scoopable_lava_source(&wt, 5, 31, 5));

        // 2) Flowing lava (both lava[depth=2] and flowing_lava[depth=1]) -> NEVER scoopable
        wt.set_block(6, 31, 5, lava_flow);
        wt.set_block(7, 31, 5, flowing_lava);
        assert!(!AutoLavaEngine::is_scoopable_lava_source(&wt, 6, 31, 5));
        assert!(!AutoLavaEngine::is_scoopable_lava_source(&wt, 7, 31, 5));

        // 3) Submerged Y=30 full lava under a freshly scooped Y=31 hole surrounded by Y=31 lava -> REJECTED!
        wt.set_block(10, 30, 10, lava_src);
        wt.set_block(11, 31, 10, lava_src);
        wt.set_block(9, 31, 10, lava_src);
        assert!(!AutoLavaEngine::is_scoopable_lava_source(&wt, 10, 30, 10));

        // 4) High Y=92 stray 1-block Nether waterfall pocket on blackstone -> REJECTED!
        wt.set_block(0, 91, 0, netherrack);
        wt.set_block(0, 92, 0, lava_src);
        assert!(!AutoLavaEngine::is_scoopable_lava_source(&wt, 0, 92, 0));
    }

    #[test]
    fn autolava_bridges_over_lava_sea_instead_of_rtp_and_sells_single_bucket() {
        let mut wt = make_world_with_16_chunks();
        let lava_src = PALETTE.find_first_state("lava").expect("lava[0]");
        let dirt = PALETTE.find_first_state("dirt").expect("dirt");

        // Build a 3x3 shore island at Y=32 (feet_y=33), surrounded by a huge Y=31 lava sea!
        for z in -12..=12 {
            for x in -12..=12 {
                wt.set_block(x, 31, z, lava_src);
            }
        }
        for z in -1..=1 {
            for x in -1..=1 {
                wt.set_block(x, 32, z, dirt);
            }
        }

        let mut al = AutoLavaEngine::new();
        al.start(None);
        al.last_rtp_ms = 0;

        // 1) When empty_buckets == 0 && lava_buckets == 1, MUST sell FIRST instead of /order!
        let sell_step = al.tick(
            10_000,
            "b1",
            &wt,
            0.5,
            33.0 + 1.62,
            0.5,
            AutoLavaInvSnap { empty_buckets: 0, lava_buckets: 1, bridge_blocks: 32, food_count: 16, free_slots: 20 },
            false,
            None,
        );
        assert!(matches!(sell_step, AutoLavaStep::SellAll), "Expected SellAll for 1 lava bucket when empty_buckets==0, got {:?}", sell_step);

        // 2) Mark all immediately reachable shore lava within 4 blocks as already scooped ->
        //    standing at edge (1, 33, 0) with dirt blocks MUST emit BridgeAt(2, 32, 0), NOT /rtp!
        for z in -5..=5 {
            for x in -5..=5 {
                al.skipped_sources.insert((x, 31, z));
            }
        }
        al.last_action_ms = 0;
        let bridge_step = al.tick(
            20_000,
            "b1",
            &wt,
            1.5,
            33.0 + 1.62,
            0.5,
            AutoLavaInvSnap { empty_buckets: 8, lava_buckets: 0, bridge_blocks: 32, food_count: 16, free_slots: 20 },
            false,
            None,
        );
        match bridge_step {
            AutoLavaStep::BridgeAt(bx, by, bz) => {
                assert_eq!(by, 32, "Bridge should be placed at Y=32 (1 block above Y=31 lava)!");
                assert!((bx == 2 && bz == 0) || (bx == 1 && (bz == 1 || bz == -1)), "Unexpected bridge target ({},{},{})", bx, by, bz);
            }
            other => panic!("Expected AutoLavaStep::BridgeAt over open lava sea, got {:?}", other),
        }

        // 3) While sneaking out on the overhang (`bot_x = 2.08`, floor == 2 == target air cell!),
        //    Auto-Lava MUST stay sticky on BridgeAt(2, 32, 0) instead of pulling back!
        al.last_action_ms = 0;
        let overhang_step = al.tick(
            20_400,
            "b1",
            &wt,
            2.08,
            33.0 + 1.62,
            0.5,
            AutoLavaInvSnap { empty_buckets: 8, lava_buckets: 0, bridge_blocks: 32, food_count: 16, free_slots: 20 },
            false,
            None,
        );
        assert!(
            matches!(overhang_step, AutoLavaStep::BridgeAt(2, 32, 0)),
            "Expected sticky BridgeAt(2,32,0) on sneak overhang, got {:?}",
            overhang_step
        );
    }
}
