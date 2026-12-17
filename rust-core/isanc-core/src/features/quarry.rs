use crate::world::WorldTracker;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QuarryConfig {
    #[serde(default = "def_mode")]
    pub mode: String, // "tunnel" | "area" | "box"
    #[serde(default = "def_dir")]
    pub dir: String, // "facing" | "auto" | "N" | "S" | "E" | "W"
    #[serde(default = "def_len")]
    pub length: i32,
    #[serde(default = "def_true", alias = "shardPickaxe")]
    pub shard_3x3x1: bool,
    #[serde(default = "def_true")]
    pub stop_on_lava: bool,
    #[serde(default = "def_true", alias = "bridgeHoles")]
    pub auto_bridge: bool,
    #[serde(default)]
    pub team_mode: bool,
    #[serde(default, alias = "x1")]
    pub min_x: i32,
    #[serde(default, alias = "x2")]
    pub max_x: i32,
    #[serde(default, alias = "y1")]
    pub min_y: i32,
    #[serde(default, alias = "y2")]
    pub max_y: i32,
    #[serde(default, alias = "z1")]
    pub min_z: i32,
    #[serde(default, alias = "z2")]
    pub max_z: i32,
}

fn def_mode() -> String {
    "tunnel".into()
}
fn def_dir() -> String {
    "facing".into()
}
fn def_len() -> i32 {
    256
}
fn def_true() -> bool {
    true
}

impl Default for QuarryConfig {
    fn default() -> Self {
        Self {
            mode: "tunnel".into(),
            dir: "facing".into(),
            length: 256,
            shard_3x3x1: true,
            stop_on_lava: true,
            auto_bridge: true,
            team_mode: false,
            min_x: 0,
            max_x: 0,
            min_y: 0,
            max_y: 0,
            min_z: 0,
            max_z: 0,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct QuarryTunnelSnap {
    pub dir: String,
    pub step: i32,
    pub length: i32,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct QuarryDurabilitySnap {
    pub current: i32,
    pub max: i32,
    pub percent: i32,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct QuarryStatsSnap {
    pub broken_count: i32,
    pub total_blocks: i32,
    pub durability: QuarryDurabilitySnap,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct QuarrySnapshot {
    pub state: String, // "idle" | "running" | "paused"
    pub mode: String,
    pub pause_reason: String,
    pub status_text: String,
    pub current_slice_y: i32,
    pub lane_current: i32,
    pub lane_total: i32,
    pub layer_current: i32,
    pub layer_total: i32,
    pub team_mode: bool,
    pub team_slot: usize,
    pub team_total: usize,
    pub tunnel: QuarryTunnelSnap,
    pub stats: QuarryStatsSnap,
}

#[derive(Debug, Clone)]
pub enum QuarryAction {
    None,
    WalkTo(f64, f64, f64),
    BreakBlock(i32, i32, i32),
    PlaceBridge(i32, i32, i32),
    Pause(String),
    Complete,
}

/// One straight strip-mining lane inside a layer of Auto Area Mine (zigzag lane-by-lane, layer-by-layer).
#[derive(Debug, Clone)]
struct AreaLane {
    layer_idx: usize,
    lane_idx_in_layer: usize,
    start_x: i32,
    start_z: i32,
    y: i32, // standing feet Y (wall covers y..=y+2, center at y+1)
    fx: i32,
    fz: i32,
    steps: i32,
}

pub struct QuarryEngine {
    pub state: String,
    pub pause_reason: String,
    pub status_text: String,
    pub config: QuarryConfig,
    pub anchor_x: i32,
    pub anchor_y: i32,
    pub anchor_z: i32,
    pub tunnel_step: i32,
    pub current_slice_y: i32,
    pub broken_count: i32,
    pub total_blocks: i32,
    pub dur_current: i32,
    pub dur_max: i32,
    pub dur_pct: i32,
    // Zigzag Auto Area Mine state (Lane X of N | Layer Y of M)
    lanes: Vec<AreaLane>,
    lane_cursor: usize,
    lane_step: i32,
    lanes_per_layer: usize,
    total_layers: usize,
    pub team_slot: usize,
    pub team_total: usize,
}

impl Default for QuarryEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl QuarryEngine {
    pub fn new() -> Self {
        Self {
            state: "idle".into(),
            pause_reason: String::new(),
            status_text: "Idle".into(),
            config: QuarryConfig::default(),
            anchor_x: 0,
            anchor_y: 64,
            anchor_z: 0,
            tunnel_step: 0,
            current_slice_y: 64,
            broken_count: 0,
            total_blocks: 0,
            dur_current: 0,
            dur_max: 0,
            dur_pct: 100,
            lanes: Vec::new(),
            lane_cursor: 0,
            lane_step: 0,
            lanes_per_layer: 0,
            total_layers: 0,
            team_slot: 0,
            team_total: 1,
        }
    }

    pub fn dir_vec(dir: &str) -> (i32, i32) {
        match dir.to_ascii_uppercase().as_str() {
            "N" | "NORTH" => (0, -1),
            "S" | "SOUTH" => (0, 1),
            "E" | "EAST" => (1, 0),
            "W" | "WEST" => (-1, 0),
            _ => (0, -1),
        }
    }

    pub fn yaw_to_dir(yaw: f32) -> String {
        let mut y = yaw % 360.0;
        if y < 0.0 {
            y += 360.0;
        }
        if (45.0..135.0).contains(&y) {
            "W".into()
        } else if (135.0..225.0).contains(&y) {
            "N".into()
        } else if (225.0..315.0).contains(&y) {
            "E".into()
        } else {
            "S".into()
        }
    }

    fn is_area_mode(&self) -> bool {
        matches!(self.config.mode.to_ascii_lowercase().as_str(), "area" | "box")
    }

    pub fn start(&mut self, cfg: QuarryConfig, bot_x: f64, bot_y: f64, bot_z: f64, yaw: f32) {
        self.start_team(cfg, bot_x, bot_y, bot_z, yaw, 0, 1);
    }

    /// Team-aware Quarry/Tunnel start:
    /// - In `area`/`box` mode: partitions zigzag lanes across `(team_slot, team_total)` so bots mine separate lanes in parallel!
    /// - In `tunnel` mode: offsets parallel shafts laterally so bots never walk single-file in the same shaft!
    pub fn start_team(
        &mut self,
        cfg: QuarryConfig,
        bot_x: f64,
        bot_y: f64,
        bot_z: f64,
        yaw: f32,
        team_slot: usize,
        team_total: usize,
    ) {
        self.team_slot = team_slot;
        self.team_total = team_total.max(1);
        self.config = cfg;
        if self.config.dir.is_empty()
            || self.config.dir.eq_ignore_ascii_case("auto")
            || self.config.dir.eq_ignore_ascii_case("facing")
        {
            self.config.dir = Self::yaw_to_dir(yaw);
        }
        let (fx, fz) = Self::dir_vec(&self.config.dir);
        let (px, pz) = (-fz, fx);
        // Lateral shaft offset in Team Tunnel mode so each teammate digs an independent parallel tunnel!
        let shaft_off = if self.config.team_mode && self.team_total > 1 && !matches!(self.config.mode.to_ascii_lowercase().as_str(), "area" | "box") {
            let spacing = if self.config.shard_3x3x1 { 4 } else { 2 };
            (self.team_slot as i32 - (self.team_total as i32 / 2)) * spacing
        } else {
            0
        };
        self.anchor_x = bot_x.floor() as i32 + px * shaft_off;
        // Bedrock eye_y = feet_y + 1.62; convert to standing feet block Y cleanly
        self.anchor_y = (bot_y - 1.5).floor() as i32;
        self.anchor_z = bot_z.floor() as i32 + pz * shaft_off;
        self.tunnel_step = 0;
        self.current_slice_y = self.anchor_y;
        self.broken_count = 0;
        self.pause_reason.clear();
        self.lanes.clear();
        self.lane_cursor = 0;
        self.lane_step = 0;
        self.lanes_per_layer = 0;
        self.total_layers = 0;

        if self.is_area_mode() {
            let x0 = self.config.min_x.min(self.config.max_x);
            let x1 = self.config.min_x.max(self.config.max_x);
            let y0 = self.config.min_y.min(self.config.max_y);
            let y1 = self.config.min_y.max(self.config.max_y);
            let z0 = self.config.min_z.min(self.config.max_z);
            let z1 = self.config.min_z.max(self.config.max_z);

            let width_x = (x1 - x0 + 1).max(1);
            let width_z = (z1 - z0 + 1).max(1);
            let height_y = (y1 - y0 + 1).max(1);

            let lane_stride = if self.config.shard_3x3x1 { 3 } else { 1 };
            let layer_stride = if self.config.shard_3x3x1 { 3 } else { 2 };

            // Build layers top -> bottom so bot never falls into unmined void below
            let mut layer_ys: Vec<i32> = Vec::new();
            let mut top_y = y1;
            loop {
                let stand_y = (top_y - (layer_stride - 1)).max(y0);
                layer_ys.push(stand_y);
                if stand_y <= y0 {
                    break;
                }
                top_y = stand_y - 1;
            }
            self.total_layers = layer_ys.len();

            // Mine along the longer horizontal axis; zigzag across the shorter axis lane by lane!
            let along_x = width_x >= width_z;
            let (cross_min, cross_max, along_min, along_max) = if along_x {
                (z0, z1, x0, x1)
            } else {
                (x0, x1, z0, z1)
            };

            let mut cross_centers: Vec<i32> = Vec::new();
            let mut c = if lane_stride == 3 && (cross_max - cross_min) >= 2 {
                cross_min + 1
            } else {
                cross_min
            };
            while c <= cross_max {
                cross_centers.push(c);
                let next_c = c + lane_stride;
                if next_c > cross_max && c + 1 < cross_max && lane_stride == 3 {
                    cross_centers.push(cross_max);
                    break;
                }
                c = next_c;
            }
            if cross_centers.is_empty() {
                cross_centers.push(cross_min);
            }
            self.lanes_per_layer = cross_centers.len();
            let steps_per_lane = (along_max - along_min).max(1);

            for (layer_idx, &sy) in layer_ys.iter().enumerate() {
                for (lane_i, &cc) in cross_centers.iter().enumerate() {
                    // Team Area Mine partitioning: assign every N-th lane to each bot!
                    if self.config.team_mode && self.team_total > 1 && (lane_i % self.team_total) != self.team_slot {
                        continue;
                    }
                    // Zigzag (boustrophedon): even lanes go forward (+1), odd lanes go backward (-1)
                    let forward = (lane_i % 2 == 0) ^ (layer_idx % 2 == 1);
                    let (start_x, start_z, fx, fz) = if along_x {
                        if forward {
                            (along_min, cc, 1, 0)
                        } else {
                            (along_max, cc, -1, 0)
                        }
                    } else if forward {
                        (cc, along_min, 0, 1)
                    } else {
                        (cc, along_max, 0, -1)
                    };
                    self.lanes.push(AreaLane {
                        layer_idx,
                        lane_idx_in_layer: lane_i,
                        start_x,
                        start_z,
                        y: sy,
                        fx,
                        fz,
                        steps: steps_per_lane,
                    });
                }
            }

            self.total_blocks = width_x * width_z * height_y;
            self.current_slice_y = layer_ys.first().copied().unwrap_or(y1);
            self.status_text = format!(
                "Walking to corner... (Lane 1/{} | Layer 1/{})",
                self.lanes_per_layer.max(1),
                self.total_layers.max(1)
            );
        } else {
            self.total_blocks = self.config.length.max(1) * 9;
            self.lanes_per_layer = 1;
            self.total_layers = 1;
            self.status_text = format!("Tunnel {} (Step 0/{})", self.config.dir, self.config.length);
        }
        self.state = "running".into();
    }

    pub fn pause(&mut self, reason: &str) {
        if self.state == "running" {
            self.state = "paused".into();
            self.pause_reason = reason.to_string();
            self.status_text = format!("Paused: {}", reason);
        }
    }

    pub fn resume(&mut self) {
        if self.state == "paused" {
            self.state = "running".into();
            self.pause_reason.clear();
            self.status_text = "Resuming...".into();
        }
    }

    pub fn stop(&mut self) {
        self.state = "idle".into();
        self.pause_reason.clear();
        self.status_text = "Idle".into();
    }

    pub fn update_durability(&mut self, cur: i32, max: i32, pct: i32) {
        self.dur_current = cur;
        self.dur_max = max;
        self.dur_pct = pct;
    }

    /// Shared 3x3x1 strip-mine step: walk to `stand`, break center (then any leftover) of 3x3 wall ahead, bridge floor, advance!
    fn step_strip_wall(
        &mut self,
        world: &WorldTracker,
        bot_x: f64,
        bot_y: f64,
        bot_z: f64,
        stand_x: i32,
        stand_y: i32,
        stand_z: i32,
        fx: i32,
        fz: i32,
    ) -> Result<QuarryAction, ()> {
        let (px, pz) = (-fz, fx);
        let bot_feet_y = bot_y - 1.62;

        // 1. If bot needs to travel to stand_pos (e.g. corner start, lane shift, or layer drop)
        let dx = stand_x as f64 + 0.5 - bot_x;
        let dz = stand_z as f64 + 0.5 - bot_z;
        let dist_xz = (dx * dx + dz * dz).sqrt();
        if dist_xz > 0.70 {
            let cur_bx = bot_x.floor() as i32;
            let cur_by = bot_feet_y.round() as i32;
            let cur_bz = bot_z.floor() as i32;
            // Check primary and secondary travel axes so diagonal travel never gets wedged on a wall!
            let mut step_dirs: Vec<(i32, i32)> = Vec::new();
            if dx.abs() >= dz.abs() {
                if dx.abs() > 0.15 { step_dirs.push((dx.signum() as i32, 0)); }
                if dz.abs() > 0.15 { step_dirs.push((0, dz.signum() as i32)); }
            } else {
                if dz.abs() > 0.15 { step_dirs.push((0, dz.signum() as i32)); }
                if dx.abs() > 0.15 { step_dirs.push((dx.signum() as i32, 0)); }
            }
            for (sdx, sdz) in &step_dirs {
                let nx = cur_bx + sdx;
                let nz = cur_bz + sdz;
                if world.is_solid(nx, cur_by + 1, nz) {
                    self.broken_count += if self.config.shard_3x3x1 { 9 } else { 1 };
                    return Ok(QuarryAction::BreakBlock(nx, cur_by + 1, nz));
                }
                if world.is_solid(nx, cur_by, nz) {
                    self.broken_count += 1;
                    return Ok(QuarryAction::BreakBlock(nx, cur_by, nz));
                }
            }
            if let Some(&(sdx, sdz)) = step_dirs.first() {
                let nx = cur_bx + sdx;
                let nz = cur_bz + sdz;
                if !world.is_solid(nx, cur_by - 1, nz) && self.config.auto_bridge {
                    return Ok(QuarryAction::PlaceBridge(nx, cur_by - 1, nz));
                }
            }
            // If we're already close enough to the lane wall (<= 1.4m) and it's solid, break it right away!
            if dist_xz <= 1.40 {
                let wall_x = stand_x + fx;
                let wall_z = stand_z + fz;
                if world.is_solid(wall_x, stand_y + 1, wall_z) {
                    self.broken_count += if self.config.shard_3x3x1 { 9 } else { 1 };
                    return Ok(QuarryAction::BreakBlock(wall_x, stand_y + 1, wall_z));
                }
                if world.is_solid(wall_x, stand_y, wall_z) {
                    self.broken_count += 1;
                    return Ok(QuarryAction::BreakBlock(wall_x, stand_y, wall_z));
                }
            }
            return Ok(QuarryAction::WalkTo(
                stand_x as f64 + 0.5,
                stand_y as f64 + 1.62,
                stand_z as f64 + 0.5,
            ));
        }

        // If bot is above target layer Y, dig straight down under the bot's ACTUAL feet column to drop cleanly onto layer Y
        if bot_feet_y > stand_y as f64 + 0.65 {
            let cur_bx = bot_x.floor() as i32;
            let cur_bz = bot_z.floor() as i32;
            let under_y = (bot_feet_y - 0.1).floor() as i32;
            if world.is_solid(cur_bx, under_y, cur_bz) {
                self.broken_count += 1;
                return Ok(QuarryAction::BreakBlock(cur_bx, under_y, cur_bz));
            }
            if world.is_solid(stand_x, under_y, stand_z) {
                self.broken_count += 1;
                return Ok(QuarryAction::BreakBlock(stand_x, under_y, stand_z));
            }
        }

        // 2. Inspect 3x3x1 vertical wall 1 block ahead
        let wall_x = stand_x + fx;
        let wall_z = stand_z + fz;

        if self.config.stop_on_lava {
            for side in -1..=1 {
                for dy in 0..=2 {
                    let bx = wall_x + px * side;
                    let by = stand_y + dy;
                    let bz = wall_z + pz * side;
                    if world.is_lava_any(bx, by, bz) || world.is_lava_any(bx + fx, by, bz + fz) {
                        self.pause("Lava detected ahead");
                        return Ok(QuarryAction::Pause(self.pause_reason.clone()));
                    }
                }
            }
        }

        // 3. Break CENTER block (wall_x, stand_y + 1, wall_z) FIRST (3x3 drill / Shard Pickaxe clears all 9 blocks!)
        let center_y = stand_y + 1;
        if world.is_solid(wall_x, center_y, wall_z) {
            self.broken_count += if self.config.shard_3x3x1 { 9 } else { 1 };
            return Ok(QuarryAction::BreakBlock(wall_x, center_y, wall_z));
        }

        // 4. Clear any remaining solid blocks in the 3x3x1 vertical wall (or 1x2 tunnel if non-shard)
        let sides: &[i32] = if self.config.shard_3x3x1 { &[0, -1, 1] } else { &[0] };
        let dys: &[i32] = if self.config.shard_3x3x1 { &[1, 0, 2] } else { &[1, 0] };
        for &dy in dys {
            for &side in sides {
                let bx = wall_x + px * side;
                let by = stand_y + dy;
                let bz = wall_z + pz * side;
                if world.is_solid(bx, by, bz) {
                    self.broken_count += 1;
                    return Ok(QuarryAction::BreakBlock(bx, by, bz));
                }
            }
        }

        // 5. Wall is clear! Bridge missing floor before stepping forward
        if !world.is_solid(wall_x, stand_y - 1, wall_z) {
            if self.config.auto_bridge {
                return Ok(QuarryAction::PlaceBridge(wall_x, stand_y - 1, wall_z));
            } else {
                self.pause("Gap ahead in lane");
                return Ok(QuarryAction::Pause(self.pause_reason.clone()));
            }
        }

        // Err(()) signals caller: current step wall is completely cleared -> advance step!
        Err(())
    }

    /// Compute next action for Zigzag Auto Area Mine (`Lane X of N | Layer Y of M`) or 3x3x1 Straight Tunnel.
    pub fn next_action(
        &mut self,
        world: &WorldTracker,
        bot_x: f64,
        bot_y: f64,
        bot_z: f64,
    ) -> QuarryAction {
        if self.state != "running" {
            return QuarryAction::None;
        }

        if self.is_area_mode() {
            let Some(lane) = self.lanes.get(self.lane_cursor).cloned() else {
                self.stop();
                return QuarryAction::Complete;
            };
            self.current_slice_y = lane.y;
            let stand_x = lane.start_x + lane.fx * self.lane_step;
            let stand_y = lane.y;
            let stand_z = lane.start_z + lane.fz * self.lane_step;

            self.status_text = format!(
                "Lane {} of {} | Layer {} of {} (Step {}/{})",
                lane.lane_idx_in_layer + 1,
                self.lanes_per_layer.max(1),
                lane.layer_idx + 1,
                self.total_layers.max(1),
                self.lane_step,
                lane.steps
            );

            match self.step_strip_wall(world, bot_x, bot_y, bot_z, stand_x, stand_y, stand_z, lane.fx, lane.fz) {
                Ok(act) => return act,
                Err(()) => {
                    self.lane_step += 1;
                    if self.lane_step >= lane.steps {
                        // Finished this lane! Zigzag to next lane (or drop to next layer)
                        self.lane_cursor += 1;
                        self.lane_step = 0;
                        if let Some(next_lane) = self.lanes.get(self.lane_cursor) {
                            return QuarryAction::WalkTo(
                                next_lane.start_x as f64 + 0.5,
                                next_lane.y as f64 + 1.62,
                                next_lane.start_z as f64 + 0.5,
                            );
                        } else {
                            self.stop();
                            return QuarryAction::Complete;
                        }
                    }
                    let next_x = lane.start_x + lane.fx * self.lane_step;
                    let next_z = lane.start_z + lane.fz * self.lane_step;
                    return QuarryAction::WalkTo(
                        next_x as f64 + 0.5,
                        stand_y as f64 + 1.62,
                        next_z as f64 + 0.5,
                    );
                }
            }
        }

        // === 3x3x1 VERTICAL SHARD PICKAXE TUNNEL MODE ===
        if self.tunnel_step >= self.config.length {
            self.stop();
            return QuarryAction::Complete;
        }

        let (fx, fz) = Self::dir_vec(&self.config.dir);
        let stand_x = self.anchor_x + fx * self.tunnel_step;
        let stand_y = self.anchor_y;
        let stand_z = self.anchor_z + fz * self.tunnel_step;
        self.current_slice_y = stand_y;
        self.status_text = format!(
            "Tunnel {} | Step {} / {}",
            self.config.dir, self.tunnel_step, self.config.length
        );

        match self.step_strip_wall(world, bot_x, bot_y, bot_z, stand_x, stand_y, stand_z, fx, fz) {
            Ok(act) => act,
            Err(()) => {
                self.tunnel_step += 1;
                let nx = stand_x + fx;
                let nz = stand_z + fz;
                QuarryAction::WalkTo(nx as f64 + 0.5, stand_y as f64 + 1.62, nz as f64 + 0.5)
            }
        }
    }

    pub fn snapshot(&self) -> QuarrySnapshot {
        let (lane_cur, layer_cur, cur_step, cur_len) = if self.is_area_mode() {
            if let Some(l) = self.lanes.get(self.lane_cursor) {
                (
                    (l.lane_idx_in_layer + 1) as i32,
                    (l.layer_idx + 1) as i32,
                    self.lane_step,
                    l.steps,
                )
            } else {
                (self.lanes_per_layer as i32, self.total_layers as i32, 0, 0)
            }
        } else {
            (1, 1, self.tunnel_step, self.config.length)
        };
        QuarrySnapshot {
            state: self.state.clone(),
            mode: self.config.mode.clone(),
            pause_reason: self.pause_reason.clone(),
            status_text: self.status_text.clone(),
            current_slice_y: self.current_slice_y,
            lane_current: lane_cur,
            lane_total: self.lanes_per_layer as i32,
            layer_current: layer_cur,
            layer_total: self.total_layers as i32,
            team_mode: self.config.team_mode,
            team_slot: self.team_slot,
            team_total: self.team_total.max(1),
            tunnel: QuarryTunnelSnap {
                dir: self.config.dir.clone(),
                step: cur_step,
                length: cur_len,
            },
            stats: QuarryStatsSnap {
                broken_count: self.broken_count,
                total_blocks: self.total_blocks,
                durability: QuarryDurabilitySnap {
                    current: self.dur_current,
                    max: self.dur_max,
                    percent: self.dur_pct,
                },
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::PALETTE;

    #[test]
    fn tunnel_3x3x1_targets_center_wall_first() {
        let mut world = WorldTracker::new();
        let stone = PALETTE.find_first_state("stone").unwrap_or(1);
        world.set_block(0, 63, 0, stone);
        world.set_block(0, 63, -1, stone);
        for x in -1..=1 {
            for y in 64..=66 {
                world.set_block(x, y, -1, stone);
            }
        }
        let mut q = QuarryEngine::new();
        let mut cfg = QuarryConfig::default();
        cfg.dir = "N".into();
        cfg.length = 10;
        q.start(cfg, 0.5, 65.62, 0.5, 180.0);

        match q.next_action(&world, 0.5, 65.62, 0.5) {
            QuarryAction::BreakBlock(x, y, z) => {
                assert_eq!((x, y, z), (0, 65, -1), "Must break center of 3x3x1 vertical wall!");
            }
            other => panic!("Expected BreakBlock(0,65,-1), got {:?}", other),
        }
    }

    #[test]
    fn area_mine_zigzags_lanes_and_layers_like_3x3_drill() {
        let mut q = QuarryEngine::new();
        let cfg = QuarryConfig {
            mode: "area".into(),
            shard_3x3x1: true,
            min_x: 0,
            max_x: 20,
            min_y: 50,
            max_y: 64, // 15 tall -> 5 layers of 3
            min_z: 0,
            max_z: 26, // 27 wide -> 9 lanes of 3!
            ..Default::default()
        };
        q.start(cfg, 0.5, 63.62, 0.5, 0.0);
        let snap = q.snapshot();
        assert_eq!(snap.layer_total, 5, "15 blocks tall / 3 = 5 layers");
        assert!(snap.lane_total >= 7, "wide area should slice into multiple 3-wide lanes");
        // Verify zigzag direction flips between lane 0 and lane 1
        assert_eq!(q.lanes[0].fx, -q.lanes[1].fx);
        assert_eq!(q.lanes[0].fz, -q.lanes[1].fz);
    }
}
