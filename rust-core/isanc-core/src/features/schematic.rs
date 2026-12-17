use crate::features::team::TeamCoordinator;
use crate::world::WorldTracker;
use flate2::read::GzDecoder;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::Read;
use std::path::Path;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SchematicOrigin {
    pub x: i32,
    pub y: i32,
    pub z: i32,
}

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SchematicStats {
    pub total_blocks: i32,
    pub built_blocks: i32,
    pub remaining_blocks: i32,
    pub wrong_blocks: i32,
    pub current_layer_y: i32,
    pub total_layers: i32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EasyPlaceConfig {
    /// "verified" (default, best SeaTech EasyPlace V2 verified orientation + support + confirm),
    /// "strict" (extra conservative anti-flag), or "fast" (higher cadence, still verified).
    #[serde(default = "def_ep_mode")]
    pub mode: String,
    #[serde(default = "def_true")]
    pub auto_select_material: bool,
    #[serde(default = "def_true")]
    pub take_from_inventory: bool,
    #[serde(default = "def_true")]
    pub auto_swap_back: bool,
    #[serde(default)]
    pub return_hotbar_slot: u8,
    #[serde(default = "def_true")]
    pub block_wrong_facing: bool,
    #[serde(default = "def_true")]
    pub clear_wrong_blocks: bool,
    #[serde(default = "def_true")]
    pub layer_by_layer: bool,
    #[serde(default)]
    pub team_mode: bool,
    #[serde(default = "def_reach")]
    pub max_reach: f32,
    #[serde(default = "def_delay")]
    pub place_delay_ms: i32,
    #[serde(default = "def_rot_margin")]
    pub rotation_margin: f32,
    /// SeaTech AutoRotate `pickDelayTicks` (wait ticks after moving item from bag to hotbar).
    #[serde(default = "def_pick_delay")]
    pub pick_delay_ticks: i32,
    /// SeaTech AutoRotate `slotFlip` (`refresh-held-slot` before placement click).
    #[serde(default = "def_true")]
    pub refresh_held_slot: bool,
    /// SeaTech AutoRotate `strict` (`strict-material` — never place wrong material).
    #[serde(default)]
    pub strict_material: bool,
    /// Automatically restock missing schematic materials via DonutSMP `/ah` & `/order` (no supply chests!).
    #[serde(default = "def_true")]
    pub auto_order_enabled: bool,
    /// Try instant purchase on `/ah <item>` before placing a `/order`.
    #[serde(default = "def_true")]
    pub try_ah_first: bool,
    /// Outbid markup % above current highest `/order` bid.
    #[serde(default = "def_order_markup")]
    pub order_markup_pct: f64,
    /// Maximum price per block/item (0 = follow market + markup).
    #[serde(default)]
    pub max_price_per_item: i64,
    /// Fallback price per item if no active market order exists.
    #[serde(default = "def_fallback_price")]
    pub fallback_unit_price: i64,
    /// Minimum balance kept untouched when auto-ordering materials.
    #[serde(default)]
    pub reserve_balance: i64,
}

fn def_ep_mode() -> String { "autorotate_verified".into() }
fn def_true() -> bool { true }
fn def_reach() -> f32 { 4.35 }
fn def_delay() -> i32 { 210 }
fn def_rot_margin() -> f32 { 1.5 }
fn def_pick_delay() -> i32 { 4 }
fn def_order_markup() -> f64 { 5.0 }
fn def_fallback_price() -> i64 { 150 }

impl Default for EasyPlaceConfig {
    fn default() -> Self {
        Self {
            mode: def_ep_mode(),
            auto_select_material: true,
            take_from_inventory: true,
            auto_swap_back: true,
            return_hotbar_slot: 0,
            block_wrong_facing: true,
            clear_wrong_blocks: true,
            layer_by_layer: true,
            team_mode: false,
            max_reach: 4.35,
            place_delay_ms: 210,
            rotation_margin: 1.5,
            pick_delay_ticks: 4,
            refresh_held_slot: true,
            strict_material: false,
            auto_order_enabled: true,
            try_ah_first: true,
            order_markup_pct: 5.0,
            max_price_per_item: 0,
            fallback_unit_price: 150,
            reserve_balance: 0,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SchematicSnapshot {
    pub file_name: String,
    pub state: String, // "idle" | "ready" | "building" | "paused" | "restocking" | "done"
    pub status_text: String,
    pub rotation: i32,
    pub corner_anchor: String,
    pub width: i32,
    pub height: i32,
    pub length: i32,
    pub easyplace: EasyPlaceConfig,
    pub team_slot: usize,
    pub team_total: usize,
    pub missing_material: String,
    pub stats: SchematicStats,
    pub origin: Option<SchematicOrigin>,
}

#[derive(Debug, Clone)]
pub struct SchematicBlock {
    pub x: i32,
    pub y: i32,
    pub z: i32,
    pub name: String,
    /// Full Java/Bedrock state properties (`facing`, `half`, `axis`, `type`, `open`, etc.)
    pub props: HashMap<String, String>,
}

/// Output of SeaTech EasyPlace V2 `StateSolver` adapted for Minecraft Bedrock 1.26.60 + GeyserMC.
#[derive(Debug, Clone)]
pub struct SolvedPlacement {
    pub target_pos: [i32; 3],
    pub ref_pos: [i32; 3],
    pub face: u8,
    pub click_pos: [f32; 3],
    pub aim_yaw: f32,
    pub aim_pitch: f32,
    pub need_sneak: bool,
    pub block_name: String,
}

#[derive(Debug, Clone)]
pub enum AutoBuildAction {
    Idle,
    WalkTo(f64, f64, f64),
    BreakWrong([i32; 3]),
    PlaceVerified(SolvedPlacement),
    OrderMaterial { item_name: String, needed_amount: i32 },
    WaitMaterial(String),
    Done,
}

#[derive(Debug, Clone)]
struct PendingVerify {
    pos: [i32; 3],
    expected_name: String,
    queued_at_ms: i64,
    sent_at_ms: Option<i64>,
}

#[derive(Default)]
pub struct SchematicEngine {
    pub file_name: String,
    pub state: String,
    pub status_text: String,
    pub rotation: i32,
    pub corner_anchor: String,
    pub origin: Option<SchematicOrigin>,
    pub blocks: Vec<SchematicBlock>,
    pub size: (i32, i32, i32),
    pub easyplace: EasyPlaceConfig,
    pub missing_material: String,
    pub team_slot: usize,
    pub team_total: usize,

    // Runtime verified-placement bookkeeping
    built_count: i32,
    wrong_count: i32,
    current_layer_y: i32,
    total_layers: i32,
    min_y_rel: i32,
    max_y_rel: i32,
    retry_counts: HashMap<[i32; 3], u8>,
    skipped_until: HashMap<[i32; 3], i64>,
    pending_verify: Option<PendingVerify>,
    last_action_ms: i64,
    last_claimed_pos: Option<(i32, i32, i32)>,
    last_walk_target: Option<[i32; 3]>,
}

impl SchematicEngine {
    pub fn new() -> Self {
        Self {
            state: "idle".into(),
            status_text: "No schematic loaded".into(),
            corner_anchor: "nw".into(),
            easyplace: EasyPlaceConfig::default(),
            team_total: 1,
            ..Default::default()
        }
    }

    pub fn mark_walk_unreachable(&mut self, now_ms: i64) {
        if let Some(pos) = self.last_walk_target.take() {
            self.skipped_until.insert(pos, now_ms + 6_000);
        }
    }

    pub fn skip_pos(&mut self, pos: [i32; 3], until_ms: i64) {
        self.skipped_until.insert(pos, until_ms);
    }

    pub fn load_file(&mut self, schematics_dir: &Path, file_name: &str) -> Result<usize, String> {
        let safe_name = Path::new(file_name)
            .file_name()
            .and_then(|s| s.to_str())
            .ok_or_else(|| "Invalid schematic file name".to_string())?;
        let full = schematics_dir.join(safe_name);
        let raw = fs::read(&full).map_err(|e| format!("Read {}: {}", full.display(), e))?;

        let bytes = if raw.len() >= 2 && raw[0] == 0x1F && raw[1] == 0x8B {
            let mut dec = GzDecoder::new(&raw[..]);
            let mut out = Vec::new();
            dec.read_to_end(&mut out)
                .map_err(|e| format!("Gzip decode failed: {}", e))?;
            out
        } else {
            raw
        };

        let mut parsed = parse_schematic_nbt(&bytes)?;
        // Sort bottom-up (Y ascending), then spatial serpentine so layer-by-layer traversal is smooth
        parsed.blocks.sort_by_key(|b| (b.y, b.z, b.x));
        self.min_y_rel = parsed.blocks.iter().map(|b| b.y).min().unwrap_or(0);
        self.max_y_rel = parsed.blocks.iter().map(|b| b.y).max().unwrap_or(0);
        self.total_layers = if parsed.blocks.is_empty() {
            0
        } else {
            (self.max_y_rel - self.min_y_rel + 1).max(1)
        };
        self.file_name = safe_name.to_string();
        self.size = parsed.size;
        self.blocks = parsed.blocks;
        self.built_count = 0;
        self.wrong_count = 0;
        self.current_layer_y = self.min_y_rel;
        self.retry_counts.clear();
        self.skipped_until.clear();
        self.pending_verify = None;
        self.missing_material.clear();
        self.state = "ready".into();
        self.status_text = format!(
            "Loaded {} ({} blocks, {}x{}x{})",
            self.file_name,
            self.blocks.len(),
            self.size.0,
            self.size.1,
            self.size.2
        );
        Ok(self.blocks.len())
    }

    pub fn set_rotation(&mut self, rot: i32) {
        self.rotation = ((rot % 360) + 360) % 360;
        self.retry_counts.clear();
        self.skipped_until.clear();
    }

    pub fn set_origin(&mut self, x: i32, y: i32, z: i32, anchor: Option<String>) {
        self.origin = Some(SchematicOrigin { x, y, z });
        if let Some(a) = anchor {
            self.corner_anchor = a;
        }
        self.retry_counts.clear();
        self.skipped_until.clear();
        self.status_text = format!("Origin set ({}, {}, {})", x, y, z);
    }

    pub fn update_config(&mut self, cfg: EasyPlaceConfig) {
        self.easyplace = cfg;
    }

    pub fn cancel_pending_verify(&mut self) {
        self.pending_verify = None;
        self.last_action_ms = 0;
    }

    /// Called by `bot.rs` when Stage 1 of SeaTech AutoRotate (Verified) actually transmits `USE_ITEM`,
    /// starting the server `UPDATE_BLOCK` confirmation window cleanly.
    pub fn mark_place_sent(&mut self, now_ms: i64) {
        if let Some(ref mut pv) = self.pending_verify {
            pv.sent_at_ms = Some(now_ms);
        }
    }

    pub fn material_summary(&self) -> HashMap<String, usize> {
        let mut counts = HashMap::new();
        for b in &self.blocks {
            *counts.entry(b.name.clone()).or_insert(0) += 1;
        }
        counts
    }

    pub fn start(&mut self) {
        if !self.blocks.is_empty() && self.origin.is_some() {
            self.state = "building".into();
            self.retry_counts.clear();
            self.skipped_until.clear();
            self.pending_verify = None;
            self.missing_material.clear();
            let mode_label = match self.easyplace.mode.as_str() {
                "strict" => "AutoRotate (Strict)",
                "fast" => "AutoRotate (Fast)",
                _ => "AutoRotate (Verified)",
            };
            self.status_text = format!("{} active", mode_label);
        } else if self.origin.is_none() {
            self.status_text = "Set build origin first!".into();
        }
    }

    pub fn pause(&mut self) {
        if self.state == "building" || self.state == "restocking" {
            self.state = "paused".into();
            self.status_text = "Paused".into();
        }
    }

    pub fn stop(&mut self) {
        self.state = if self.blocks.is_empty() {
            "idle".into()
        } else {
            "ready".into()
        };
        self.pending_verify = None;
        self.missing_material.clear();
        self.last_claimed_pos = None;
        self.status_text = "Stopped".into();
    }

    /// Transform a schematic-local block `(x, y, z)` + directional properties into world space.
    pub fn to_world_coords(&self, b: &SchematicBlock) -> Option<(i32, i32, i32)> {
        let org = self.origin.as_ref()?;
        let (rx, rz) = match self.rotation {
            90 => (-b.z, b.x),
            180 => (-b.x, -b.z),
            270 => (b.z, -b.x),
            _ => (b.x, b.z),
        };
        let (ax, az) = match self.corner_anchor.as_str() {
            "ne" => (-self.size.0, 0),
            "sw" => (0, -self.size.2),
            "se" => (-self.size.0, -self.size.2),
            _ => (0, 0),
        };
        Some((org.x + ax + rx, org.y + b.y, org.z + az + rz))
    }

    /// Rotate a cardinal direction (`north`/`east`/`south`/`west`) by `self.rotation`.
    pub fn rotate_facing(&self, facing: &str) -> String {
        let dirs = ["north", "east", "south", "west"];
        if let Some(idx) = dirs.iter().position(|&d| d == facing) {
            let steps = ((self.rotation / 90).rem_euclid(4)) as usize;
            return dirs[(idx + steps) % 4].to_string();
        }
        facing.to_string()
    }

    pub fn rotate_axis(&self, axis: &str) -> String {
        if matches!(self.rotation, 90 | 270) {
            match axis {
                "x" => "z".into(),
                "z" => "x".into(),
                other => other.into(),
            }
        } else {
            axis.into()
        }
    }

    /// Core Auto-Builder + SeaTech AutoRotate (Verified Mode) tick!
    #[allow(clippy::too_many_arguments)]
    pub fn tick(
        &mut self,
        now_ms: i64,
        bot_id: &str,
        world: &WorldTracker,
        bot_x: f64,
        bot_y: f64,
        bot_z: f64,
        max_reach_override: f64,
        available_items: &HashSet<String>,
        team: Option<&TeamCoordinator>,
    ) -> AutoBuildAction {
        if self.state != "building" && self.state != "restocking" {
            return AutoBuildAction::Idle;
        }
        let Some(ref org) = self.origin.clone() else {
            self.state = "paused".into();
            self.status_text = "Missing build origin".into();
            return AutoBuildAction::Idle;
        };

        // 1) Verify previous placement against live WorldTracker (SeaTech AutoRotate Verified!)
        if let Some(pv) = self.pending_verify.clone() {
            let actual = normalize_block_id(world.get_block_name(pv.pos[0], pv.pos[1], pv.pos[2]));
            if block_matches(&actual, &pv.expected_name) {
                // Placement confirmed by server!
                self.pending_verify = None;
                self.retry_counts.remove(&pv.pos);
                if let Some(tc) = team {
                    tc.release_block("autobuild", bot_id, (pv.pos[0], pv.pos[1], pv.pos[2]));
                }
            } else {
                let timed_out = match pv.sent_at_ms {
                    Some(sent_ms) => now_ms - sent_ms >= 1300,
                    None => now_ms - pv.queued_at_ms >= 2200,
                };
                if !timed_out {
                    return AutoBuildAction::Idle;
                }
                // Server didn't confirm -> retry or temporarily skip
                self.pending_verify = None;
                let tries = self.retry_counts.entry(pv.pos).or_insert(0);
                *tries += 1;
                if *tries >= 3 {
                    self.skipped_until.insert(pv.pos, now_ms + 8000);
                    *tries = 0;
                }
                if let Some(tc) = team {
                    tc.release_block("autobuild", bot_id, (pv.pos[0], pv.pos[1], pv.pos[2]));
                }
            }
        }

        let min_delay = match self.easyplace.mode.as_str() {
            "strict" => self.easyplace.place_delay_ms.max(260) as i64,
            "fast" => self.easyplace.place_delay_ms.max(160) as i64,
            _ => self.easyplace.place_delay_ms.max(200) as i64,
        };
        if now_ms - self.last_action_ms < min_delay {
            return AutoBuildAction::Idle;
        }

        // Team spatial strip assignment
        let (slot_idx, slot_total) = if self.easyplace.team_mode {
            if let Some(tc) = team {
                tc.slot_of("autobuild", bot_id)
            } else {
                (0, 1)
            }
        } else {
            (0, 1)
        };
        self.team_slot = slot_idx;
        self.team_total = slot_total.max(1);

        let split_along_x = self.size.0 >= self.size.2;
        let span_axis = if split_along_x { self.size.0.max(1) } else { self.size.2.max(1) };
        let strip_width = ((span_axis as f32) / (self.team_total as f32)).ceil().max(1.0) as i32;

        // 2) Scan schematic blocks bottom-up to compute live progress & pick best next block!
        let mut built = 0i32;
        let mut wrong = 0i32;
        let mut lowest_unfinished_y: Option<i32> = None;

        struct Candidate {
            world_pos: [i32; 3],
            block_idx: usize,
            in_own_strip: bool,
            has_material: bool,
            is_wrong_block: bool,
            dist_sq: f64,
        }

        let mut candidates: Vec<Candidate> = Vec::new();
        for (idx, blk) in self.blocks.iter().enumerate() {
            let Some((wx, wy, wz)) = self.to_world_coords(blk) else {
                continue;
            };
            let cur_name = normalize_block_id(world.get_block_name(wx, wy, wz));
            let expected = normalize_block_id(&blk.name);
            if block_matches(&cur_name, &expected) {
                built += 1;
                continue;
            }
            let is_foliage = !world.is_solid(wx, wy, wz)
                && !matches!(
                    cur_name.as_str(),
                    "" | "air" | "cave_air" | "void_air" | "water" | "lava" | "flowing_water" | "flowing_lava"
                );
            let is_wrong = world.is_solid(wx, wy, wz) || is_foliage;
            if is_wrong {
                wrong += 1;
                if !is_foliage && !self.easyplace.clear_wrong_blocks {
                    continue;
                }
            }
            if lowest_unfinished_y.map(|ly| wy < ly).unwrap_or(true) {
                lowest_unfinished_y = Some(wy);
            }
            if self.easyplace.layer_by_layer {
                if let Some(ly) = lowest_unfinished_y {
                    if wy > ly + 1 {
                        // Layer-by-layer: only consider active layer (plus 1 above for wall continuity)
                        continue;
                    }
                }
            }
            if let Some(&until) = self.skipped_until.get(&[wx, wy, wz]) {
                if now_ms < until {
                    continue;
                }
            }
            if self.easyplace.team_mode {
                if let Some(tc) = team {
                    if tc.is_claimed_by_other("autobuild", bot_id, (wx, wy, wz)) {
                        continue;
                    }
                }
            }

            let coord_along = if split_along_x { blk.x } else { blk.z };
            let strip_id = ((coord_along.max(0)) / strip_width) as usize;
            let in_own_strip = (strip_id % self.team_total) == self.team_slot;
            let has_mat = is_wrong || has_item_for_block(available_items, &expected);
            let d2 = (wx as f64 + 0.5 - bot_x).powi(2)
                + (wy as f64 + 0.5 - bot_y).powi(2)
                + (wz as f64 + 0.5 - bot_z).powi(2);

            candidates.push(Candidate {
                world_pos: [wx, wy, wz],
                block_idx: idx,
                in_own_strip,
                has_material: has_mat,
                is_wrong_block: is_wrong,
                dist_sq: d2,
            });
        }

        self.built_count = built;
        self.wrong_count = wrong;
        if let Some(ly) = lowest_unfinished_y {
            self.current_layer_y = ly;
        }

        if built as usize >= self.blocks.len() {
            self.state = "done".into();
            self.missing_material.clear();
            self.status_text = format!("Completed {} blocks!", built);
            return AutoBuildAction::Done;
        }

        if candidates.is_empty() {
            self.status_text = if self.easyplace.team_mode {
                format!("Team {}/{} waiting on layer Y={}", self.team_slot + 1, self.team_total, self.current_layer_y)
            } else {
                format!("Waiting / retrying layer Y={}", self.current_layer_y)
            };
            return AutoBuildAction::Idle;
        }

        // Prefer own team strip first (work-steal others if own strip has no candidates),
        // then prefer blocks we have material for, then lowest Y, then nearest distance!
        let has_own = candidates.iter().any(|c| c.in_own_strip && c.has_material);
        let has_any_mat = candidates.iter().any(|c| c.has_material);

        if !has_any_mat {
            // Out of materials -> automatically order / buy missing material via DonutSMP /ah & /order (zero chests!)
            let missing_name = self.blocks[candidates[0].block_idx].name.clone();
            let norm_missing = normalize_block_id(&missing_name);
            self.missing_material = missing_name.clone();
            // Compute remaining unfinished blocks of this material across the entire schematic (capped at 9 stacks per batch)
            let mut rem_needed = 0i32;
            for blk in &self.blocks {
                if block_matches(&normalize_block_id(&blk.name), &norm_missing) {
                    if let Some((wx, wy, wz)) = self.to_world_coords(blk) {
                        let cur = normalize_block_id(world.get_block_name(wx, wy, wz));
                        if !block_matches(&cur, &norm_missing) {
                            rem_needed += 1;
                        }
                    }
                }
            }
            let batch = rem_needed.clamp(1, 576);
            if self.easyplace.auto_order_enabled {
                self.state = "restocking".into();
                self.status_text = format!("Auto-Ordering {}x {}...", batch, missing_name);
                self.last_action_ms = now_ms;
                return AutoBuildAction::OrderMaterial {
                    item_name: missing_name,
                    needed_amount: batch,
                };
            }
            self.status_text = format!("Need material: {} (x{})", missing_name, rem_needed.max(1));
            return AutoBuildAction::WaitMaterial(missing_name);
        }

        self.state = "building".into();
        self.missing_material.clear();

        candidates.sort_by(|a, b| {
            let a_own = if has_own { a.in_own_strip } else { true };
            let b_own = if has_own { b.in_own_strip } else { true };
            b_own
                .cmp(&a_own)
                .then(b.has_material.cmp(&a.has_material))
                .then(a.world_pos[1].cmp(&b.world_pos[1]))
                .then(a.dist_sq.partial_cmp(&b.dist_sq).unwrap_or(std::cmp::Ordering::Equal))
        });

        // Honor BOTH per-bot EasyPlace max_reach AND Global Settings blockReach (prevents infinite reach mismatch deadlock!)
        let max_reach = (self.easyplace.max_reach as f64)
            .min(max_reach_override)
            .clamp(2.5, 4.45);
        // Coarse prefilter uses +0.95m padding because block center is ~0.5m farther than the clicked near face!
        let coarse_reach_sq = (max_reach + 0.95) * (max_reach + 0.95);

        // Pass A: Find a reachable candidate right now with valid AutoRotate Verified placement (or wrong block to clear)
        for cand in candidates.iter().filter(|c| c.has_material && c.dist_sq <= coarse_reach_sq) {
            if cand.is_wrong_block {
                // Require AT LEAST ONE open visible face with clear LOS strictly inside max_reach!
                // Prevents trying to mine buried blocks behind walls (no_los spam) or beyond blockReach=3.0!
                const FACES: [(u8, [i32; 3], [f64; 3]); 6] = [
                    (1, [0, 1, 0], [0.5, 1.0, 0.5]),
                    (2, [0, 0, -1], [0.5, 0.5, 0.0]),
                    (3, [0, 0, 1], [0.5, 0.5, 1.0]),
                    (4, [-1, 0, 0], [0.0, 0.5, 0.5]),
                    (5, [1, 0, 0], [1.0, 0.5, 0.5]),
                    (0, [0, -1, 0], [0.5, 0.0, 0.5]),
                ];
                let break_reach = (max_reach - 0.12).max(2.1);
                let mut can_break_now = false;
                for &(face, off, cpos) in &FACES {
                    let nx = cand.world_pos[0] + off[0];
                    let ny = cand.world_pos[1] + off[1];
                    let nz = cand.world_pos[2] + off[2];
                    if world.is_solid(nx, ny, nz) {
                        continue;
                    }
                    let cx = cand.world_pos[0] as f64 + cpos[0];
                    let cy = cand.world_pos[1] as f64 + cpos[1];
                    let cz = cand.world_pos[2] as f64 + cpos[2];
                    let d = ((cx - bot_x).powi(2) + (cy - bot_y).powi(2) + (cz - bot_z).powi(2)).sqrt();
                    if d > break_reach {
                        continue;
                    }
                    let n = face_normal(face);
                    let dot = n[0] * (bot_x - cx) + n[1] * (bot_y - cy) + n[2] * (bot_z - cz);
                    if dot > 0.01
                        && has_clear_face_los(world, bot_x, bot_y, bot_z, cx, cy, cz, cand.world_pos, [nx, ny, nz])
                    {
                        can_break_now = true;
                        break;
                    }
                }
                if !can_break_now {
                    continue;
                }
                if self.easyplace.team_mode {
                    if let Some(tc) = team {
                        if !tc.claim_block("autobuild", bot_id, (cand.world_pos[0], cand.world_pos[1], cand.world_pos[2]), 4000) {
                            continue;
                        }
                    }
                }
                self.last_action_ms = now_ms;
                self.status_text = format!("Clearing wrong block ({},{},{})", cand.world_pos[0], cand.world_pos[1], cand.world_pos[2]);
                return AutoBuildAction::BreakWrong(cand.world_pos);
            }

            // Don't place inside bot's own body AABB
            if overlaps_pos(bot_x, bot_y, bot_z, cand.world_pos) {
                continue;
            }

            let blk = &self.blocks[cand.block_idx];
            if let Some(solved) = solve_autorotate_verified(self, world, cand.world_pos, blk, bot_x, bot_y, bot_z, max_reach) {
                if self.easyplace.team_mode {
                    if let Some(tc) = team {
                        if !tc.claim_block("autobuild", bot_id, (cand.world_pos[0], cand.world_pos[1], cand.world_pos[2]), 3500) {
                            continue;
                        }
                    }
                }
                self.last_action_ms = now_ms;
                self.last_claimed_pos = Some((cand.world_pos[0], cand.world_pos[1], cand.world_pos[2]));
                self.pending_verify = Some(PendingVerify {
                    pos: cand.world_pos,
                    expected_name: normalize_block_id(&blk.name),
                    queued_at_ms: now_ms,
                    sent_at_ms: None,
                });
                self.status_text = format!(
                    "AutoRotate [Verified] {} @ ({},{},{}) [{}/{}]",
                    blk.name,
                    cand.world_pos[0],
                    cand.world_pos[1],
                    cand.world_pos[2],
                    self.built_count + 1,
                    self.blocks.len()
                );
                return AutoBuildAction::PlaceVerified(solved);
            }
        }

        // Pass B: Nearest actionable block that ACTUALLY has a solid neighbor (or is wrong) — never stall on floating blocks!
        for best in candidates.iter().filter(|c| c.has_material && (c.is_wrong_block || has_solid_neighbor(world, c.world_pos))) {
            let [tx, ty, tz] = best.world_pos;
            let blk = &self.blocks[best.block_idx];
            let overlaps = overlaps_pos(bot_x, bot_y, bot_z, best.world_pos);
            let stand = find_stand_for_block(self, world, tx, ty, tz, blk, best.is_wrong_block, bot_x, bot_y, bot_z, org.y, max_reach);
            let h_dist = ((stand.0 - bot_x).powi(2) + (stand.2 - bot_z).powi(2)).sqrt();
            let v_dist = ((stand.1 + 1.62) - bot_y).abs();
            // Only consider "already arrived" when genuinely centered on stand (<0.45m) AND not overlapping target!
            // (Old 0.85m threshold trapped bots standing inside/touching the target block in an infinite skip loop!)
            let at_stand = !overlaps && h_dist < 0.45 && v_dist < 0.55;
            if at_stand {
                if !best.is_wrong_block {
                    if let Some(solved) = solve_autorotate_verified_ex(self, world, best.world_pos, blk, bot_x, bot_y, bot_z, max_reach, false) {
                        self.last_action_ms = now_ms;
                        self.pending_verify = Some(PendingVerify {
                            pos: best.world_pos,
                            expected_name: normalize_block_id(&blk.name),
                            queued_at_ms: now_ms,
                            sent_at_ms: None,
                        });
                        self.status_text = format!(
                            "AutoRotate [Fallback] {} @ ({},{},{})",
                            blk.name, tx, ty, tz
                        );
                        return AutoBuildAction::PlaceVerified(solved);
                    }
                }
                self.skipped_until.insert(best.world_pos, now_ms + 3000);
                continue;
            }
            // Even when overlapping or slightly off stand, if we are already almost at `stand` (<0.25m) and still
            // overlapping, skip briefly so we don't micro-stutter on an unreachable spot.
            if overlaps && h_dist < 0.25 && v_dist < 0.55 {
                self.skipped_until.insert(best.world_pos, now_ms + 3000);
                continue;
            }
            self.last_action_ms = now_ms;
            self.last_walk_target = Some(best.world_pos);
            self.status_text = format!(
                "Moving to ({},{},{}) for '{}' [Y={}]",
                tx, ty, tz, blk.name, ty
            );
            return AutoBuildAction::WalkTo(stand.0, stand.1, stand.2);
        }

        // Fallback if only floating/unsupported candidates remained
        if let Some(best) = candidates.iter().find(|c| c.has_material) {
            let [tx, ty, tz] = best.world_pos;
            let blk = &self.blocks[best.block_idx];
            let stand = find_stand_for_block(self, world, tx, ty, tz, blk, best.is_wrong_block, bot_x, bot_y, bot_z, org.y, max_reach);
            let h_dist = ((stand.0 - bot_x).powi(2) + (stand.2 - bot_z).powi(2)).sqrt();
            if h_dist >= 0.45 {
                self.last_action_ms = now_ms;
                self.last_walk_target = Some(best.world_pos);
                self.status_text = format!("Approaching ({},{},{}) for '{}'", tx, ty, tz, blk.name);
                return AutoBuildAction::WalkTo(stand.0, stand.1, stand.2);
            }
        }

        AutoBuildAction::Idle
    }

    pub fn snapshot(&self) -> SchematicSnapshot {
        let total = self.blocks.len() as i32;
        let built = self.built_count.min(total);
        SchematicSnapshot {
            file_name: self.file_name.clone(),
            state: self.state.clone(),
            status_text: self.status_text.clone(),
            rotation: self.rotation,
            corner_anchor: self.corner_anchor.clone(),
            width: self.size.0,
            height: self.size.1,
            length: self.size.2,
            easyplace: self.easyplace.clone(),
            team_slot: self.team_slot,
            team_total: self.team_total.max(1),
            missing_material: self.missing_material.clone(),
            stats: SchematicStats {
                total_blocks: total,
                built_blocks: built,
                remaining_blocks: (total - built).max(0),
                wrong_blocks: self.wrong_count,
                current_layer_y: self.current_layer_y,
                total_layers: self.total_layers,
            },
            origin: self.origin.clone(),
        }
    }
}

/// SeaTech EasyPlace V2 Verified `StateSolver` adapted for Minecraft Bedrock 1.26.60 + GeyserMC!
/// Computes exact:
/// - solid support block `ref_pos` & `face` (NEVER air-places!)
/// - exact Bedrock `click_pos` (`cy > 0.5` for upper slab / top stair / top trapdoor; `cy < 0.5` for bottom)
/// - exact player `(aim_yaw, aim_pitch)` required for directional blocks (stairs, pistons, observers, chests, furnaces, repeaters, hoppers, logs, doors)
/// Backwards-compatible alias forwarding to SeaTech `AutoRotate (Verified)` solver.
pub fn solve_verified_easyplace(
    engine: &SchematicEngine,
    world: &WorldTracker,
    target: [i32; 3],
    blk: &SchematicBlock,
    bot_x: f64,
    bot_y: f64,
    bot_z: f64,
    max_reach: f64,
) -> Option<SolvedPlacement> {
    solve_autorotate_verified(engine, world, target, blk, bot_x, bot_y, bot_z, max_reach)
}

fn angle_diff_deg(a: f32, b: f32) -> f32 {
    ((a - b + 540.0).rem_euclid(360.0) - 180.0).abs()
}

fn face_normal(face: u8) -> [f64; 3] {
    match face {
        0 => [0.0, -1.0, 0.0],
        1 => [0.0, 1.0, 0.0],
        2 => [0.0, 0.0, -1.0],
        3 => [0.0, 0.0, 1.0],
        4 => [-1.0, 0.0, 0.0],
        5 => [1.0, 0.0, 0.0],
        _ => [0.0, 1.0, 0.0],
    }
}

fn has_solid_neighbor(world: &WorldTracker, pos: [i32; 3]) -> bool {
    const OFFS: [[i32; 3]; 6] = [
        [0, -1, 0],
        [0, 1, 0],
        [0, 0, 1],
        [0, 0, -1],
        [1, 0, 0],
        [-1, 0, 0],
    ];
    OFFS.iter()
        .any(|o| world.is_solid(pos[0] + o[0], pos[1] + o[1], pos[2] + o[2]))
}

/// Raymarch from bot eyes to clicked face point to confirm no intervening solid block occludes the click (anti-WallInteract!).
fn has_clear_face_los(
    world: &WorldTracker,
    eye_x: f64,
    eye_y: f64,
    eye_z: f64,
    cx: f64,
    cy: f64,
    cz: f64,
    ref_pos: [i32; 3],
    target_pos: [i32; 3],
) -> bool {
    let dx = cx - eye_x;
    let dy = cy - eye_y;
    let dz = cz - eye_z;
    let dist = (dx * dx + dy * dy + dz * dz).sqrt();
    if dist < 0.2 {
        return true;
    }
    let steps = ((dist / 0.14).ceil() as i32).clamp(2, 48);
    for i in 1..steps {
        let t = (i as f64) / (steps as f64);
        // Stop just shy of the clicked face itself (avoid rounding into ref_pos interior)
        if t > 0.96 {
            break;
        }
        let px = (eye_x + dx * t).floor() as i32;
        let py = (eye_y + dy * t).floor() as i32;
        let pz = (eye_z + dz * t).floor() as i32;
        if [px, py, pz] == ref_pos || [px, py, pz] == target_pos {
            continue;
        }
        if world.is_solid(px, py, pz) {
            return false;
        }
    }
    true
}

/// SeaTech **AutoRotate (Verified)** `StateSolver` adapted for Minecraft Bedrock 1.26.60 + GeyserMC!
/// - Rejects back-face AND wall-occluded clicks (Paper & GrimAC strictly check front-face LOS!)
/// - Verifies exact 3D reach to the actual `click_pos` (`<= max_reach - 0.12`)
/// - Enforces strict cardinal quadrant alignment (`<= 44°`, keeping 0.0° crosshair deviation onto `click_pos`!)
///   so GrimAC raycast checks pass 100% cleanly!
/// - Enables `need_sneak` (`shouldFakeSneak`) whenever clicking against interactive blocks.
pub fn solve_autorotate_verified(
    engine: &SchematicEngine,
    world: &WorldTracker,
    target: [i32; 3],
    blk: &SchematicBlock,
    bot_x: f64,
    bot_y: f64,
    bot_z: f64,
    max_reach: f64,
) -> Option<SolvedPlacement> {
    solve_autorotate_verified_ex(engine, world, target, blk, bot_x, bot_y, bot_z, max_reach, true)
}

#[allow(clippy::too_many_arguments)]
pub fn solve_autorotate_verified_ex(
    engine: &SchematicEngine,
    world: &WorldTracker,
    target: [i32; 3],
    blk: &SchematicBlock,
    bot_x: f64,
    bot_y: f64,
    bot_z: f64,
    max_reach: f64,
    strict_quadrant: bool,
) -> Option<SolvedPlacement> {
    let [tx, ty, tz] = target;
    let name = normalize_block_id(&blk.name);

    // 1) Inspect schematic state properties (rotated into world orientation!)
    let facing_raw = blk.props.get("facing").map(|s| s.as_str()).unwrap_or("");
    let facing = if !facing_raw.is_empty() {
        engine.rotate_facing(facing_raw)
    } else {
        String::new()
    };
    let half = blk.props.get("half").map(|s| s.as_str()).unwrap_or("");
    let slab_type = blk.props.get("type").map(|s| s.as_str()).unwrap_or("");
    let axis_raw = blk.props.get("axis").map(|s| s.as_str()).unwrap_or("");
    let axis = if !axis_raw.is_empty() {
        engine.rotate_axis(axis_raw)
    } else {
        String::new()
    };
    let want_top_half = half == "top" || slab_type == "top";
    let want_bot_half = half == "bottom" || slab_type == "bottom";

    let preferred_faces: Vec<u8> = if !axis.is_empty()
        && (name.contains("log")
            || name.contains("pillar")
            || name.contains("wood")
            || name.contains("basalt")
            || name.contains("stem")
            || name.contains("chain")
            || name.contains("hay"))
    {
        match axis.as_str() {
            "x" => vec![4, 5],
            "z" => vec![2, 3],
            _ => vec![1, 0],
        }
    } else if name.contains("hopper") && !facing.is_empty() {
        match facing.as_str() {
            "down" => vec![1],
            "north" => vec![3],
            "south" => vec![2],
            "west" => vec![5],
            "east" => vec![4],
            _ => vec![1],
        }
    } else if want_top_half {
        vec![0, 2, 3, 4, 5]
    } else if want_bot_half {
        vec![1, 2, 3, 4, 5]
    } else {
        vec![1, 2, 3, 4, 5, 0]
    };

    const NEIGHBORS: [([i32; 3], u8); 6] = [
        ([0, -1, 0], 1), // click top (+Y) of block below
        ([0, 1, 0], 0),  // click bottom (-Y) of block above
        ([0, 0, 1], 2),  // click north (-Z) of block to south
        ([0, 0, -1], 3), // click south (+Z) of block to north
        ([1, 0, 0], 4),  // click west (-X) of block to east
        ([-1, 0, 0], 5), // click east (+X) of block to west
    ];

    let click_for_face = |face: u8| -> [f32; 3] {
        let cy = if face == 0 {
            0.0
        } else if face == 1 {
            1.0
        } else if want_top_half {
            0.78
        } else if want_bot_half {
            0.22
        } else {
            0.50
        };
        match face {
            0 => [0.50, 0.00, 0.50],
            1 => [0.50, 1.00, 0.50],
            2 => [0.50, cy, 0.00],
            3 => [0.50, cy, 1.00],
            4 => [0.00, cy, 0.50],
            5 => [1.00, cy, 0.50],
            _ => [0.50, 0.50, 0.50],
        }
    };

    // 2) Collect all solid support neighbors with exact click-point reach & front-face visibility!
    let eff_reach = (max_reach - 0.12).max(2.4);
    struct SupCand {
        ref_pos: [i32; 3],
        face: u8,
        click_pos: [f32; 3],
        front_facing: bool,
        pref_rank: usize,
        dist: f64,
    }
    let mut cands: Vec<SupCand> = Vec::new();
    for &(off, face) in &NEIGHBORS {
        let rp = [tx + off[0], ty + off[1], tz + off[2]];
        if !world.is_solid(rp[0], rp[1], rp[2]) {
            continue;
        }
        let cp = click_for_face(face);
        let cx = rp[0] as f64 + cp[0] as f64;
        let cy = rp[1] as f64 + cp[1] as f64;
        let cz = rp[2] as f64 + cp[2] as f64;
        let dist = ((cx - bot_x).powi(2) + (cy - bot_y).powi(2) + (cz - bot_z).powi(2)).sqrt();
        if dist > eff_reach {
            continue;
        }
        let n = face_normal(face);
        let vx = bot_x - cx;
        let vy = bot_y - cy;
        let vz = bot_z - cz;
        // Positive dot product means eye is on the visible front side of the clicked face!
        let front_dot = n[0] * vx + n[1] * vy + n[2] * vz;
        let los_clear = front_dot >= -0.02
            && has_clear_face_los(world, bot_x, bot_y, bot_z, cx, cy, cz, rp, target);
        let front_ok = if strict_quadrant {
            los_clear
        } else {
            // In fallback mode (already standing next to target), permit front-facing clicks even if a corner grazes
            los_clear || front_dot >= 0.05
        };
        let pref_idx = preferred_faces.iter().position(|&f| f == face);
        if pref_idx.is_none() && engine.easyplace.block_wrong_facing && (want_top_half || !axis.is_empty() || name.contains("hopper")) {
            continue;
        }
        cands.push(SupCand {
            ref_pos: rp,
            face,
            click_pos: cp,
            front_facing: front_ok,
            pref_rank: pref_idx.unwrap_or(99),
            dist,
        });
    }
    if cands.is_empty() {
        return None;
    }

    // Prefer: LOS-clear front-facing faces FIRST, then preferred orientation face, then closest!
    cands.sort_by(|a, b| {
        b.front_facing
            .cmp(&a.front_facing)
            .then(a.pref_rank.cmp(&b.pref_rank))
            .then(a.dist.partial_cmp(&b.dist).unwrap_or(std::cmp::Ordering::Equal))
    });

    // Reject completely invisible/wall-occluded faces (prevents Paper/GrimAC WallInteract rejections!)
    let best = cands.iter().find(|c| c.front_facing).or_else(|| cands.first())?;
    if !best.front_facing {
        return None;
    }

    let ref_pos = best.ref_pos;
    let face = best.face;
    let click_pos = best.click_pos;

    // 3) Compute exact look-at (yaw, pitch) & solve SeaTech AutoRotate (Verified) orientation!
    let cx = ref_pos[0] as f64 + click_pos[0] as f64;
    let cy = ref_pos[1] as f64 + click_pos[1] as f64;
    let cz = ref_pos[2] as f64 + click_pos[2] as f64;
    let dx = cx - bot_x;
    let dy = cy - bot_y;
    let dz = cz - bot_z;
    let horiz = (dx * dx + dz * dz).sqrt().max(1e-4);
    let look_yaw = ((-dx).atan2(dz).to_degrees() as f32 + 180.0).rem_euclid(360.0) - 180.0;
    let look_pitch = (-dy).atan2(horiz).to_degrees().clamp(-89.0, 89.0) as f32;

    let mut aim_yaw = look_yaw;
    let mut aim_pitch = look_pitch;

    if !facing.is_empty() && !name.contains("hopper") {
        let same_as_player = name.contains("stairs")
            || name.contains("repeater")
            || name.contains("comparator")
            || name.contains("door")
            || name.contains("fence_gate")
            || name.contains("bed");
        let face_toward_player = name.contains("piston")
            || name.contains("observer")
            || name.contains("dispenser")
            || name.contains("dropper")
            || name.contains("furnace")
            || name.contains("smoker")
            || name.contains("chest")
            || name.contains("barrel")
            || name.contains("lectern")
            || name.contains("loom")
            || name.contains("crafter")
            || name.contains("stonecutter")
            || name.contains("carved_pumpkin")
            || name.contains("jack_o_lantern")
            || name.contains("beehive")
            || name.contains("trapdoor");

        if facing == "up" && face_toward_player {
            aim_pitch = 78.0;
        } else if facing == "down" && face_toward_player {
            aim_pitch = -78.0;
        } else if same_as_player || face_toward_player {
            let req_yaw = if same_as_player {
                dir_to_yaw(&facing)
            } else {
                dir_to_yaw(opposite_dir(&facing))
            };
            let diff = angle_diff_deg(req_yaw, look_yaw);
            if strict_quadrant && engine.easyplace.block_wrong_facing {
                // GrimAC-clean strict quadrant: looking DIRECTLY at `click_pos` (`aim_yaw = look_yaw`)
                // already falls inside the exact ±44° cardinal quadrant for `facing` (0° crosshair deviation!).
                // If standing on another side (>44° off), return None so Auto-Builder walks to the proper side!
                if diff > 44.0 {
                    return None;
                }
                aim_yaw = look_yaw;
            } else {
                if engine.easyplace.block_wrong_facing && diff > 72.0 {
                    return None;
                }
                let delta = ((look_yaw - req_yaw + 540.0).rem_euclid(360.0) - 180.0).clamp(-40.0, 40.0);
                aim_yaw = ((req_yaw + delta + 180.0).rem_euclid(360.0)) - 180.0;
            }
        }
    }

    // 4) SeaTech `shouldFakeSneak`: crouch when placing against interactive containers/workstations
    let ref_name = world.get_block_name(ref_pos[0], ref_pos[1], ref_pos[2]).to_ascii_lowercase();
    let need_sneak = is_interactive_block(&ref_name);

    Some(SolvedPlacement {
        target_pos: target,
        ref_pos,
        face,
        click_pos,
        aim_yaw,
        aim_pitch,
        need_sneak,
        block_name: name,
    })
}

fn dir_to_yaw(dir: &str) -> f32 {
    match dir {
        "south" => 0.0,
        "west" => 90.0,
        "north" => 180.0,
        "east" => -90.0,
        _ => 0.0,
    }
}

fn opposite_dir(dir: &str) -> &'static str {
    match dir {
        "north" => "south",
        "south" => "north",
        "east" => "west",
        "west" => "east",
        "up" => "down",
        "down" => "up",
        _ => "south",
    }
}

fn is_interactive_block(nm: &str) -> bool {
    nm.contains("chest")
        || nm.contains("barrel")
        || nm.contains("hopper")
        || nm.contains("furnace")
        || nm.contains("smoker")
        || nm.contains("dispenser")
        || nm.contains("dropper")
        || nm.contains("shulker")
        || nm.contains("crafting_table")
        || nm.contains("anvil")
        || nm.contains("door")
        || nm.contains("trapdoor")
        || nm.contains("fence_gate")
        || nm.contains("button")
        || nm.contains("lever")
        || nm.contains("repeater")
        || nm.contains("comparator")
        || nm.contains("lectern")
        || nm.contains("crafter")
        || nm.contains("enchanting")
        || nm.contains("brewing")
        || nm.contains("bed")
}

fn overlaps_pos(bot_x: f64, bot_y: f64, bot_z: f64, pos: [i32; 3]) -> bool {
    let feet_y = bot_y - 1.62;
    (pos[0] as f64) < bot_x + 0.32
        && (pos[0] as f64 + 1.0) > bot_x - 0.32
        && (pos[2] as f64) < bot_z + 0.32
        && (pos[2] as f64 + 1.0) > bot_z - 0.32
        && (pos[1] as f64) < feet_y + 1.80
        && (pos[1] as f64 + 1.0) > feet_y + 0.02
}

/// Find the best walkable, A*-reachable standing cell near `(tx, ty, tz)` that puts the bot on
/// the CORRECT non-overlapping side for SeaTech AutoRotate (Verified) placement within `max_reach`!
#[allow(clippy::too_many_arguments)]
fn find_stand_for_block(
    engine: &SchematicEngine,
    world: &WorldTracker,
    tx: i32,
    ty: i32,
    tz: i32,
    blk: &SchematicBlock,
    for_break: bool,
    bot_x: f64,
    bot_y: f64,
    bot_z: f64,
    floor_hint: i32,
    max_reach: f64,
) -> (f64, f64, f64) {
    let eff_reach = max_reach.clamp(2.5, 4.45);
    let max_r = (eff_reach.ceil() as i32).clamp(2, 4);
    let mut cands: Vec<((f64, f64, f64), f64)> = Vec::new();
    for r in 1..=max_r {
        for dz in -r..=r {
            for dx in -r..=r {
                if dx.abs().max(dz.abs()) != r {
                    continue;
                }
                let sx = tx + dx;
                let sz = tz + dz;
                for dy in -2..=2 {
                    let sy = ty + dy;
                    if sx == tx && sz == tz && (sy == ty || sy + 1 == ty) {
                        continue;
                    }
                    if world.is_standable_solid(sx, sy - 1, sz)
                        && !world.is_solid(sx, sy, sz)
                        && !world.is_solid(sx, sy + 1, sz)
                        && !world.is_lava_any(sx, sy, sz)
                        && !world.is_lava_any(sx, sy - 1, sz)
                    {
                        let cx = sx as f64 + 0.5;
                        let cy_eye = sy as f64 + 1.62;
                        let cz = sz as f64 + 0.5;
                        // Never pick a stand cell whose center overlaps the target block!
                        if !for_break && overlaps_pos(cx, cy_eye, cz, [tx, ty, tz]) {
                            continue;
                        }
                        let (strict_ok, loose_ok) = if for_break {
                            let nx = cx.clamp(tx as f64, tx as f64 + 1.0);
                            let ny = cy_eye.clamp(ty as f64, ty as f64 + 1.0);
                            let nz = cz.clamp(tz as f64, tz as f64 + 1.0);
                            let fd = ((nx - cx).powi(2) + (ny - cy_eye).powi(2) + (nz - cz).powi(2)).sqrt();
                            let in_r = fd <= (eff_reach - 0.18).max(2.0);
                            let los = in_r && has_clear_face_los(world, cx, cy_eye, cz, nx, ny, nz, [tx, ty, tz], [tx, ty, tz]);
                            (los, in_r)
                        } else {
                            let s_ok = solve_autorotate_verified_ex(engine, world, [tx, ty, tz], blk, cx, cy_eye, cz, eff_reach, true).is_some();
                            let l_ok = s_ok || solve_autorotate_verified_ex(engine, world, [tx, ty, tz], blk, cx, cy_eye, cz, eff_reach, false).is_some();
                            (s_ok, l_ok)
                        };
                        let d_bot = ((cx - bot_x).powi(2) + (cz - bot_z).powi(2)).sqrt();
                        let d_blk = ((cx - (tx as f64 + 0.5)).powi(2) + (cz - (tz as f64 + 0.5)).powi(2)).sqrt();
                        // Strongly prioritize strict 0°-deviation AutoRotate cells comfortably inside reach
                        // and prefer r>=2 slightly over touching r=1 so goto stop-tolerance never overlaps the target!
                        let tier_pen = if strict_ok {
                            0.0
                        } else if loose_ok {
                            20.0
                        } else {
                            80.0
                        };
                        let close_pen = if r == 1 && dy == 0 { 1.1 } else { 0.0 };
                        let reach_pen = if d_blk > eff_reach - 0.35 { 8.0 } else { 0.0 };
                        let score = tier_pen + close_pen + reach_pen + d_bot + (dy.abs() as f64) * 1.5;
                        cands.push(((cx, sy as f64, cz), score));
                    }
                }
            }
        }
    }
    cands.sort_by(|a, b| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal));
    // Verify real 3D A* reachability on the top 6 candidates so we never pick a stand behind a wall or off a cliff!
    for &(pos, _) in cands.iter().take(6) {
        let d_now = ((pos.0 - bot_x).powi(2) + (pos.2 - bot_z).powi(2)).sqrt();
        if d_now < 0.8 && ((pos.1 + 1.62) - bot_y).abs() < 0.6 {
            return pos;
        }
        let route = crate::features::pathfinder::find_path_3d_ex(
            world,
            bot_x,
            bot_y,
            bot_z,
            pos.0,
            pos.1,
            pos.2,
            1200,
            true,
        );
        if let Some(&(ex, ey, ez)) = route.last() {
            if ((ex - pos.0).powi(2) + (ez - pos.2).powi(2)).sqrt() <= 1.25 && (ey - pos.1).abs() <= 1.1 {
                return pos;
            }
        }
    }
    let fb_off = (eff_reach * 0.55).clamp(1.5, 2.4);
    cands.first().map(|(p, _)| *p).unwrap_or((tx as f64 + fb_off, (ty.max(floor_hint)) as f64, tz as f64 + 0.5))
}

pub fn normalize_block_id(raw: &str) -> String {
    let s = raw.strip_prefix("minecraft:").unwrap_or(raw).to_ascii_lowercase();
    match s.as_str() {
        "powered_rail" => "golden_rail".into(),
        "cobweb" => "web".into(),
        "bricks" => "brick_block".into(),
        "nether_bricks" => "nether_brick".into(),
        "stonebrick" => "stone_bricks".into(),
        "terracotta" => "hardened_clay".into(),
        "sugar_cane" => "reeds".into(),
        "lily_pad" => "waterlily".into(),
        "note_block" => "noteblock".into(),
        "slime_block" => "slime".into(),
        "magma_block" => "magma".into(),
        "redstone_lamp" | "lit_redstone_lamp" => "redstone_lamp".into(),
        "waxed_copper_block" => "waxed_copper".into(),
        "unpowered_repeater" | "powered_repeater" => "repeater".into(),
        "unpowered_comparator" | "powered_comparator" => "comparator".into(),
        "unlit_redstone_torch" | "redstone_wall_torch" => "redstone_torch".into(),
        "wall_torch" => "torch".into(),
        "soul_wall_torch" => "soul_torch".into(),
        "lit_furnace" => "furnace".into(),
        "lit_smoker" => "smoker".into(),
        "lit_blast_furnace" => "blast_furnace".into(),
        "dirt_path" | "grass_path" => "grass_path".into(),
        other => other.to_string(),
    }
}

pub fn block_matches(world_name: &str, expected_name: &str) -> bool {
    if world_name == expected_name {
        return true;
    }
    let w = world_name
        .trim_start_matches("lit_")
        .trim_start_matches("unlit_")
        .trim_start_matches("powered_")
        .trim_start_matches("unpowered_");
    let e = expected_name
        .trim_start_matches("lit_")
        .trim_start_matches("unlit_")
        .trim_start_matches("powered_")
        .trim_start_matches("unpowered_");
    w == e
}

/// Map a schematic block ID to the exact Bedrock inventory item ID needed to place it.
pub fn required_item_for_block(expected_block: &str) -> &str {
    match expected_block {
        "redstone_wire" => "redstone",
        "wall_torch" => "torch",
        "redstone_wall_torch" | "unlit_redstone_torch" => "redstone_torch",
        "soul_wall_torch" => "soul_torch",
        "unpowered_repeater" | "powered_repeater" => "repeater",
        "unpowered_comparator" | "powered_comparator" => "comparator",
        "tripwire" | "trip_wire" => "string",
        "wheat" => "wheat_seeds",
        "carrots" => "carrot",
        "potatoes" => "potato",
        "beetroot" => "beetroot_seeds",
        other => other,
    }
}

pub fn has_item_for_block(available: &HashSet<String>, expected_block: &str) -> bool {
    if available.contains(expected_block) {
        return true;
    }
    let alt = required_item_for_block(expected_block);
    available.contains(alt) || available.iter().any(|it| block_matches(it, expected_block) || block_matches(it, alt))
}

struct ParsedSchematic {
    size: (i32, i32, i32),
    blocks: Vec<SchematicBlock>,
}

// Big-endian NBT parser supporting .litematic (with full Properties!) and Sponge .schem (v2/v3 with [prop=val]!)
#[allow(dead_code)]
#[derive(Debug, Clone)]
enum Nbt {
    Byte(i8),
    Short(i16),
    Int(i32),
    Long(i64),
    Float(f32),
    Double(f64),
    ByteArray(Vec<u8>),
    String(String),
    List(Vec<Nbt>),
    Compound(HashMap<String, Nbt>),
    IntArray(Vec<i32>),
    LongArray(Vec<i64>),
}

impl Nbt {
    fn as_compound(&self) -> Option<&HashMap<String, Nbt>> {
        if let Nbt::Compound(m) = self { Some(m) } else { None }
    }
    fn as_i32(&self) -> Option<i32> {
        match self {
            Nbt::Int(v) => Some(*v),
            Nbt::Short(v) => Some(*v as i32),
            Nbt::Byte(v) => Some(*v as i32),
            _ => None,
        }
    }
    fn as_str(&self) -> Option<&str> {
        if let Nbt::String(s) = self { Some(s.as_str()) } else { None }
    }
}

struct NbtCur<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> NbtCur<'a> {
    fn u8(&mut self) -> Result<u8, String> {
        if self.pos >= self.data.len() { return Err("NBT EOF".into()); }
        let v = self.data[self.pos];
        self.pos += 1;
        Ok(v)
    }
    fn i16(&mut self) -> Result<i16, String> {
        if self.pos + 2 > self.data.len() { return Err("NBT EOF".into()); }
        let v = i16::from_be_bytes([self.data[self.pos], self.data[self.pos + 1]]);
        self.pos += 2;
        Ok(v)
    }
    fn i32(&mut self) -> Result<i32, String> {
        if self.pos + 4 > self.data.len() { return Err("NBT EOF".into()); }
        let v = i32::from_be_bytes([
            self.data[self.pos], self.data[self.pos + 1], self.data[self.pos + 2], self.data[self.pos + 3],
        ]);
        self.pos += 4;
        Ok(v)
    }
    fn i64(&mut self) -> Result<i64, String> {
        if self.pos + 8 > self.data.len() { return Err("NBT EOF".into()); }
        let mut b = [0u8; 8];
        b.copy_from_slice(&self.data[self.pos..self.pos + 8]);
        self.pos += 8;
        Ok(i64::from_be_bytes(b))
    }
    fn string(&mut self) -> Result<String, String> {
        let len = self.i16()? as u16 as usize;
        if self.pos + len > self.data.len() { return Err("NBT string EOF".into()); }
        let s = String::from_utf8_lossy(&self.data[self.pos..self.pos + len]).to_string();
        self.pos += len;
        Ok(s)
    }
    fn payload(&mut self, tag: u8) -> Result<Nbt, String> {
        match tag {
            1 => Ok(Nbt::Byte(self.u8()? as i8)),
            2 => Ok(Nbt::Short(self.i16()?)),
            3 => Ok(Nbt::Int(self.i32()?)),
            4 => Ok(Nbt::Long(self.i64()?)),
            5 => Ok(Nbt::Float(f32::from_bits(self.i32()? as u32))),
            6 => Ok(Nbt::Double(f64::from_bits(self.i64()? as u64))),
            7 => {
                let n = self.i32()?.max(0) as usize;
                if self.pos + n > self.data.len() { return Err("NBT byte array EOF".into()); }
                let v = self.data[self.pos..self.pos + n].to_vec();
                self.pos += n;
                Ok(Nbt::ByteArray(v))
            }
            8 => Ok(Nbt::String(self.string()?)),
            9 => {
                let elem_tag = self.u8()?;
                let n = self.i32()?.max(0) as usize;
                let mut list = Vec::with_capacity(n.min(4096));
                for _ in 0..n { list.push(self.payload(elem_tag)?); }
                Ok(Nbt::List(list))
            }
            10 => {
                let mut map = HashMap::new();
                loop {
                    let t = self.u8()?;
                    if t == 0 { break; }
                    let nm = self.string()?;
                    let val = self.payload(t)?;
                    map.insert(nm, val);
                }
                Ok(Nbt::Compound(map))
            }
            11 => {
                let n = self.i32()?.max(0) as usize;
                let mut v = Vec::with_capacity(n.min(4096));
                for _ in 0..n { v.push(self.i32()?); }
                Ok(Nbt::IntArray(v))
            }
            12 => {
                let n = self.i32()?.max(0) as usize;
                let mut v = Vec::with_capacity(n.min(4096));
                for _ in 0..n { v.push(self.i64()?); }
                Ok(Nbt::LongArray(v))
            }
            _ => Err(format!("Unknown NBT tag {}", tag)),
        }
    }
}

fn parse_schem_state_string(raw: &str) -> (String, HashMap<String, String>) {
    let mut props = HashMap::new();
    let (head, tail) = match raw.split_once('[') {
        Some((h, t)) => (h, Some(t.trim_end_matches(']'))),
        None => (raw, None),
    };
    let name = head.strip_prefix("minecraft:").unwrap_or(head).to_ascii_lowercase();
    if let Some(pstr) = tail {
        for pair in pstr.split(',') {
            if let Some((k, v)) = pair.split_once('=') {
                props.insert(k.trim().to_ascii_lowercase(), v.trim().to_ascii_lowercase());
            }
        }
    }
    (name, props)
}

fn parse_schematic_nbt(bytes: &[u8]) -> Result<ParsedSchematic, String> {
    let mut cur = NbtCur { data: bytes, pos: 0 };
    let root_tag = cur.u8()?;
    if root_tag != 10 {
        return Err("Schematic root is not NBT Compound".into());
    }
    let _root_name = cur.string()?;
    let root = cur.payload(10)?;
    let map = root.as_compound().ok_or("Invalid root compound")?;

    // 1) Litematica format: Regions -> <name> -> { Position, Size, BlockStatePalette, BlockStates }
    if let Some(Nbt::Compound(regions)) = map.get("Regions") {
        let mut blocks = Vec::new();
        let mut max_size = (0, 0, 0);
        for reg in regions.values() {
            let Some(rm) = reg.as_compound() else { continue };
            let pos_off = rm.get("Position").and_then(|v| v.as_compound()).map(|m| {
                (
                    m.get("x").and_then(|v| v.as_i32()).unwrap_or(0),
                    m.get("y").and_then(|v| v.as_i32()).unwrap_or(0),
                    m.get("z").and_then(|v| v.as_i32()).unwrap_or(0),
                )
            }).unwrap_or((0, 0, 0));
            let sz_raw = rm.get("Size").and_then(|v| v.as_compound()).map(|m| {
                (
                    m.get("x").and_then(|v| v.as_i32()).unwrap_or(0),
                    m.get("y").and_then(|v| v.as_i32()).unwrap_or(0),
                    m.get("z").and_then(|v| v.as_i32()).unwrap_or(0),
                )
            }).unwrap_or((0, 0, 0));
            let (sx, sy, szz) = (sz_raw.0.abs(), sz_raw.1.abs(), sz_raw.2.abs());
            let base_x = pos_off.0 + if sz_raw.0 < 0 { sz_raw.0 + 1 } else { 0 };
            let base_y = pos_off.1 + if sz_raw.1 < 0 { sz_raw.1 + 1 } else { 0 };
            let base_z = pos_off.2 + if sz_raw.2 < 0 { sz_raw.2 + 1 } else { 0 };
            max_size = (max_size.0.max(sx), max_size.1.max(sy), max_size.2.max(szz));

            let palette: Vec<(String, HashMap<String, String>)> = match rm.get("BlockStatePalette") {
                Some(Nbt::List(l)) => l
                    .iter()
                    .map(|e| {
                        let Some(c) = e.as_compound() else {
                            return ("air".to_string(), HashMap::new());
                        };
                        let name = c
                            .get("Name")
                            .and_then(|s| s.as_str())
                            .unwrap_or("minecraft:air")
                            .strip_prefix("minecraft:")
                            .unwrap_or("air")
                            .to_ascii_lowercase();
                        let mut props = HashMap::new();
                        if let Some(Nbt::Compound(pm)) = c.get("Properties") {
                            for (pk, pv) in pm {
                                if let Some(vs) = pv.as_str() {
                                    props.insert(pk.to_ascii_lowercase(), vs.to_ascii_lowercase());
                                }
                            }
                        }
                        (name, props)
                    })
                    .collect(),
                _ => Vec::new(),
            };
            let Some(Nbt::LongArray(longs)) = rm.get("BlockStates") else {
                continue;
            };
            if palette.is_empty() || sx == 0 || sy == 0 || szz == 0 {
                continue;
            }
            let bits = ((palette.len() - 1) as f64).log2().floor().max(1.0) as usize + 1;
            let bits = bits.max(2);
            let mask = (1u64 << bits) - 1;
            let total = (sx * sy * szz) as usize;
            for idx in 0..total {
                let bit_idx = idx * bits;
                let long_idx = bit_idx / 64;
                let bit_off = bit_idx % 64;
                let Some(&lo) = longs.get(long_idx) else { break };
                let mut val = (lo as u64) >> bit_off;
                if bit_off + bits > 64 {
                    if let Some(&hi) = longs.get(long_idx + 1) {
                        val |= (hi as u64) << (64 - bit_off);
                    }
                }
                let pid = (val & mask) as usize;
                let Some((name, props)) = palette.get(pid) else { continue };
                if matches!(name.as_str(), "air" | "cave_air" | "void_air" | "structure_void") {
                    continue;
                }
                let y = (idx as i32) / (sx * szz);
                let rem = (idx as i32) % (sx * szz);
                let z = rem / sx;
                let x = rem % sx;
                blocks.push(SchematicBlock {
                    x: base_x + x,
                    y: base_y + y,
                    z: base_z + z,
                    name: name.clone(),
                    props: props.clone(),
                });
            }
        }
        // Normalize min coords to (0, 0, 0) so origin aligns cleanly!
        if let (Some(mx), Some(my), Some(mz)) = (
            blocks.iter().map(|b| b.x).min(),
            blocks.iter().map(|b| b.y).min(),
            blocks.iter().map(|b| b.z).min(),
        ) {
            for b in &mut blocks {
                b.x -= mx;
                b.y -= my;
                b.z -= mz;
            }
        }
        return Ok(ParsedSchematic { size: max_size, blocks });
    }

    // 2) Sponge .schem format (supports v2 root AND v3 nested `Schematic.Blocks`)
    let inner_map = map.get("Schematic").and_then(|v| v.as_compound()).unwrap_or(map);
    let w = inner_map.get("Width").and_then(|v| v.as_i32()).unwrap_or(0);
    let h = inner_map.get("Height").and_then(|v| v.as_i32()).unwrap_or(0);
    let l = inner_map.get("Length").and_then(|v| v.as_i32()).unwrap_or(0);
    let blocks_node = inner_map.get("Blocks").and_then(|v| v.as_compound()).unwrap_or(inner_map);

    let mut rev_pal: HashMap<i32, (String, HashMap<String, String>)> = HashMap::new();
    if let Some(Nbt::Compound(pal)) = blocks_node.get("Palette") {
        for (k, v) in pal {
            if let Some(id) = v.as_i32() {
                rev_pal.insert(id, parse_schem_state_string(k));
            }
        }
    }
    let mut blocks = Vec::new();
    let bdata_opt = blocks_node
        .get("Data")
        .or_else(|| blocks_node.get("BlockData"))
        .and_then(|v| if let Nbt::ByteArray(b) = v { Some(b) } else { None });
    if let Some(bdata) = bdata_opt {
        let mut idx = 0usize;
        let mut p = 0usize;
        let total = (w * h * l).max(0) as usize;
        while p < bdata.len() && idx < total {
            let mut val = 0i32;
            let mut shift = 0;
            loop {
                if p >= bdata.len() { break; }
                let b = bdata[p];
                p += 1;
                val |= ((b & 0x7F) as i32) << shift;
                if (b & 0x80) == 0 { break; }
                shift += 7;
            }
            if let Some((nm, props)) = rev_pal.get(&val) {
                if !matches!(nm.as_str(), "air" | "cave_air" | "void_air" | "structure_void") {
                    let y = (idx as i32) / (w * l).max(1);
                    let rem = (idx as i32) % (w * l).max(1);
                    let z = rem / w.max(1);
                    let x = rem % w.max(1);
                    blocks.push(SchematicBlock {
                        x,
                        y,
                        z,
                        name: nm.clone(),
                        props: props.clone(),
                    });
                }
            }
            idx += 1;
        }
    }
    Ok(ParsedSchematic { size: (w, h, l), blocks })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::palette::PALETTE;

    #[test]
    fn easyplace_verified_solver_handles_slabs_stairs_observers_and_fake_sneak() {
        let mut world = WorldTracker::new();
        let stone = PALETTE.find_first_state("stone").unwrap_or(1);
        let chest = PALETTE.find_first_state("chest").unwrap_or(1);
        world.set_block(0, 63, 0, stone);
        world.set_block(1, 64, 0, chest);

        let eng = SchematicEngine::new();

        // 1) Top slab next to chest -> clicks upper half of side face + triggers fake sneak on chest!
        let mut props_slab = HashMap::new();
        props_slab.insert("type".into(), "top".into());
        let slab = SchematicBlock { x: 0, y: 0, z: 0, name: "stone_slab".into(), props: props_slab };
        let solved = solve_verified_easyplace(&eng, &world, [0, 64, 0], &slab, 0.5, 65.62, 2.5, 4.35)
            .expect("top slab solved");
        assert_eq!(solved.ref_pos, [1, 64, 0]);
        assert_eq!(solved.face, 4); // -X face of chest at (1,64,0)
        assert!(solved.click_pos[1] > 0.65, "upper half click_y expected");
        assert!(solved.need_sneak, "placing against chest must sneak");

        // 2) SeaTech AutoRotate (Verified): Observer facing north requires player aiming SOUTH (yaw ~ 0)!
        //    Standing SOUTH of the block looking NORTH (180° opposite) MUST return None so bot walks around!
        let mut props_obs = HashMap::new();
        props_obs.insert("facing".into(), "north".into());
        let obs = SchematicBlock { x: 0, y: 0, z: 0, name: "observer".into(), props: props_obs };
        assert!(
            solve_autorotate_verified(&eng, &world, [0, 64, 0], &obs, 0.5, 65.62, 2.5, 4.35).is_none(),
            "standing 180 deg opposite must be rejected by AutoRotate Verified"
        );
        //    Standing NORTH of the block looking SOUTH (yaw ~ 0) succeeds cleanly!
        let solved_obs = solve_autorotate_verified(&eng, &world, [0, 64, 0], &obs, 0.5, 65.62, -1.5, 4.35)
            .expect("observer solved from north side");
        assert!(solved_obs.aim_yaw.abs() < 42.0, "expected SOUTH-quadrant yaw, got {}", solved_obs.aim_yaw);

        // 3) Stairs facing east + half=bottom from WEST side -> player aims EAST (yaw ~ -90)
        let mut props_st = HashMap::new();
        props_st.insert("facing".into(), "east".into());
        props_st.insert("half".into(), "bottom".into());
        let st = SchematicBlock { x: 0, y: 0, z: 0, name: "oak_stairs".into(), props: props_st };
        let solved_st = solve_autorotate_verified(&eng, &world, [0, 64, 0], &st, -1.5, 65.62, 0.5, 4.35)
            .expect("stairs solved from west side");
        assert!((solved_st.aim_yaw - (-90.0)).abs() < 42.0, "expected EAST-quadrant yaw, got {}", solved_st.aim_yaw);

        // 4) Required inventory item alias mapping
        assert_eq!(required_item_for_block("redstone_wire"), "redstone");
        assert_eq!(required_item_for_block("unpowered_repeater"), "repeater");
        assert_eq!(required_item_for_block("wall_torch"), "torch");
    }

    #[test]
    fn autobuilder_honors_3m_block_reach_and_walks_closer_instead_of_deadlocking() {
        let mut world = WorldTracker::new();
        let stone = PALETTE.find_first_state("stone").unwrap_or(1);
        // Flat floor from x=0..=6, z=-2..=2 at y=63
        for x in 0..=6 {
            for z in -2..=2 {
                world.set_block(x, 63, z, stone);
            }
        }
        let mut eng = SchematicEngine::new();
        eng.blocks = vec![SchematicBlock {
            x: 0,
            y: 0,
            z: 0,
            name: "cobblestone".into(),
            props: HashMap::new(),
        }];
        eng.size = (1, 1, 1);
        eng.origin = Some(SchematicOrigin { x: 4, y: 64, z: 0 });
        eng.state = "building".into();
        let mut avail = HashSet::new();
        avail.insert("cobblestone".into());

        // Bot stands at x=0.5 (distance to (4.5,64,0.5) is ~4.3m) while Global Settings blockReach = 3.0!
        // MUST emit WalkTo closer instead of emitting PlaceVerified that bot.rs would reject (>3.0m)!
        let act = eng.tick(1000, "bot1", &world, 0.5, 65.62, 0.5, 3.0, &avail, None);
        match act {
            AutoBuildAction::WalkTo(wx, wy, wz) => {
                let d_blk = ((wx - 4.5).powi(2) + (wz - 0.5).powi(2)).sqrt();
                assert!(d_blk <= 2.6, "expected stand strictly inside 3.0m reach, got {:.2}m", d_blk);
                assert!((wy - 64.0).abs() < 0.01);
            }
            other => panic!("expected WalkTo closer when reach=3.0m, got {:?}", other),
        }

        // Once bot walks to (2.5, 65.62, 0.5) (distance ~2.2m <= 3.0m), PlaceVerified succeeds cleanly!
        let act2 = eng.tick(2000, "bot1", &world, 2.5, 65.62, 0.5, 3.0, &avail, None);
        assert!(matches!(act2, AutoBuildAction::PlaceVerified(_)), "expected PlaceVerified at 2.2m, got {:?}", act2);
    }

    #[test]
    fn autorotate_verified_rejects_wall_occluded_and_off_quadrant_crosshair() {
        let mut world = WorldTracker::new();
        let stone = PALETTE.find_first_state("stone").unwrap_or(1);
        world.set_block(0, 63, 0, stone);
        // Wall between bot at (0.5, 65.62, 2.5) and target (0, 64, 0)
        world.set_block(0, 64, 1, stone);
        world.set_block(0, 65, 1, stone);
        let eng = SchematicEngine::new();
        let cob = SchematicBlock { x: 0, y: 0, z: 0, name: "cobblestone".into(), props: HashMap::new() };
        // Clicking (0,63,0) top or (0,64,1) north face from behind solid wall (0,64..65,1) must be rejected!
        assert!(
            solve_autorotate_verified(&eng, &world, [0, 64, 0], &cob, 0.5, 65.62, 2.5, 4.35).is_none(),
            "occluded click through wall must be rejected"
        );

        // Directional stairs facing east (req_yaw = -90): standing SOUTH (look_yaw = 180, 90° off!) MUST return None
        // under strict AutoRotate so crosshair never deviates from clicked face!
        let mut world2 = WorldTracker::new();
        world2.set_block(0, 63, 0, stone);
        let mut props_st = HashMap::new();
        props_st.insert("facing".into(), "east".into());
        props_st.insert("half".into(), "bottom".into());
        let st = SchematicBlock { x: 0, y: 0, z: 0, name: "oak_stairs".into(), props: props_st };
        assert!(
            solve_autorotate_verified(&eng, &world2, [0, 64, 0], &st, 0.5, 65.62, 2.0, 4.35).is_none(),
            "90-deg off-quadrant must return None so bot walks to West side"
        );
        // Standing WEST (-1.5, 65.62, 0.5): looking directly at (0.5, 64.0, 0.5) has look_yaw = -90° (0° deviation!)
        let solved = solve_autorotate_verified(&eng, &world2, [0, 64, 0], &st, -1.5, 65.62, 0.5, 4.35)
            .expect("west side solves with 0 deg crosshair deviation");
        assert!((solved.aim_yaw - (-90.0)).abs() < 1.0);
    }

    #[test]
    fn autobuilder_break_wrong_honors_3m_block_reach_without_out_of_reach_spam() {
        let mut world = WorldTracker::new();
        let stone = PALETTE.find_first_state("stone").unwrap_or(1);
        let dirt = PALETTE.find_first_state("dirt").unwrap_or(2);
        for x in 0..=6 {
            for z in -2..=2 {
                world.set_block(x, 63, z, stone);
            }
        }
        // Wrong block occupying schematic cell (4, 64, 0)
        world.set_block(4, 64, 0, dirt);
        let mut eng = SchematicEngine::new();
        eng.blocks = vec![SchematicBlock {
            x: 0,
            y: 0,
            z: 0,
            name: "cobblestone".into(),
            props: HashMap::new(),
        }];
        eng.size = (1, 1, 1);
        eng.origin = Some(SchematicOrigin { x: 4, y: 64, z: 0 });
        eng.state = "building".into();
        let avail = HashSet::new();

        // Bot stands at x=0.5 (face distance to (4,64,0) is 3.5m > 3.0m blockReach!).
        // MUST walk closer instead of emitting BreakWrong that would spam "out of reach"!
        let act = eng.tick(1000, "bot1", &world, 0.5, 65.62, 0.5, 3.0, &avail, None);
        assert!(matches!(act, AutoBuildAction::WalkTo(..)), "expected WalkTo closer for wrong block at 3.5m, got {:?}", act);

        // Once bot walks to x=2.0 (face distance ~2.0m <= 2.88m), BreakWrong fires cleanly!
        let act2 = eng.tick(2000, "bot1", &world, 2.0, 65.62, 0.5, 3.0, &avail, None);
        assert!(matches!(act2, AutoBuildAction::BreakWrong([4, 64, 0])), "expected BreakWrong at 2.0m, got {:?}", act2);
    }
}
