use crate::world::WorldTracker;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QuarryConfig {
    #[serde(default = "def_mode")]
    pub mode: String, // "tunnel" | "box"
    #[serde(default = "def_dir")]
    pub dir: String, // "N" | "S" | "E" | "W"
    #[serde(default = "def_len")]
    pub length: i32,
    #[serde(default = "def_true")]
    pub shard_3x3x1: bool,
    #[serde(default = "def_true")]
    pub stop_on_lava: bool,
    #[serde(default = "def_true")]
    pub auto_bridge: bool,
    #[serde(default)]
    pub min_x: i32,
    #[serde(default)]
    pub max_x: i32,
    #[serde(default)]
    pub min_y: i32,
    #[serde(default)]
    pub max_y: i32,
    #[serde(default)]
    pub min_z: i32,
    #[serde(default)]
    pub max_z: i32,
}

fn def_mode() -> String {
    "tunnel".into()
}
fn def_dir() -> String {
    "N".into()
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
            dir: "N".into(),
            length: 256,
            shard_3x3x1: true,
            stop_on_lava: true,
            auto_bridge: true,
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
    pub current_slice_y: i32,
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

pub struct QuarryEngine {
    pub state: String,
    pub pause_reason: String,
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
    pub box_queue: Vec<(i32, i32, i32)>,
    pub box_cursor: usize,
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
            box_queue: Vec::new(),
            box_cursor: 0,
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

    pub fn start(&mut self, cfg: QuarryConfig, bot_x: f64, bot_y: f64, bot_z: f64, yaw: f32) {
        self.config = cfg;
        if self.config.dir.is_empty() || self.config.dir.eq_ignore_ascii_case("auto") {
            self.config.dir = Self::yaw_to_dir(yaw);
        }
        self.anchor_x = bot_x.floor() as i32;
        self.anchor_y = bot_y.floor() as i32;
        self.anchor_z = bot_z.floor() as i32;
        self.tunnel_step = 0;
        self.current_slice_y = self.anchor_y;
        self.broken_count = 0;
        self.pause_reason.clear();
        self.box_queue.clear();
        self.box_cursor = 0;

        if self.config.mode == "box" {
            let x0 = self.config.min_x.min(self.config.max_x);
            let x1 = self.config.min_x.max(self.config.max_x);
            let y0 = self.config.min_y.min(self.config.max_y);
            let y1 = self.config.min_y.max(self.config.max_y);
            let z0 = self.config.min_z.min(self.config.max_z);
            let z1 = self.config.min_z.max(self.config.max_z);
            let stride = if self.config.shard_3x3x1 { 3 } else { 1 };
            let mut y = y1;
            while y >= y0 {
                let mut z = z0;
                while z <= z1 {
                    let mut x = x0;
                    while x <= x1 {
                        self.box_queue.push((x, y, z));
                        x += 1;
                    }
                    z += stride;
                }
                y -= stride;
            }
            self.total_blocks = self.box_queue.len() as i32;
            self.current_slice_y = y1;
        } else {
            self.total_blocks = self.config.length.max(1) * 9;
        }
        self.state = "running".into();
    }

    pub fn pause(&mut self, reason: &str) {
        if self.state == "running" {
            self.state = "paused".into();
            self.pause_reason = reason.to_string();
        }
    }

    pub fn resume(&mut self) {
        if self.state == "paused" {
            self.state = "running".into();
            self.pause_reason.clear();
        }
    }

    pub fn stop(&mut self) {
        self.state = "idle".into();
        self.pause_reason.clear();
    }

    pub fn update_durability(&mut self, cur: i32, max: i32, pct: i32) {
        self.dur_current = cur;
        self.dur_max = max;
        self.dur_pct = pct;
    }

    /// Compute next action for 3x3x1 Vertical Shard Pickaxe Tunnel or Area Box.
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

        if self.config.mode == "box" {
            while self.box_cursor < self.box_queue.len() {
                let (tx, ty, tz) = self.box_queue[self.box_cursor];
                self.current_slice_y = ty;
                if !world.is_solid(tx, ty, tz) {
                    self.box_cursor += 1;
                    continue;
                }
                if self.config.stop_on_lava && has_adjacent_lava(world, tx, ty, tz) {
                    self.pause("Lava terdeteksi di area quarry");
                    return QuarryAction::Pause(self.pause_reason.clone());
                }
                let dist = ((tx as f64 + 0.5 - bot_x).powi(2)
                    + (ty as f64 - bot_y).powi(2)
                    + (tz as f64 + 0.5 - bot_z).powi(2))
                .sqrt();
                if dist > 4.2 {
                    return QuarryAction::WalkTo(tx as f64 + 0.5, ty as f64, tz as f64 + 0.5);
                }
                self.broken_count += 1;
                return QuarryAction::BreakBlock(tx, ty, tz);
            }
            self.stop();
            return QuarryAction::Complete;
        }

        // === 3x3x1 VERTICAL SHARD PICKAXE TUNNEL MODE ===
        // A vertical wall 3 wide x 3 tall x 1 deep perpendicular to travel direction (fx, fz).
        // Perpendicular horizontal axis is (px, pz) = (-fz, fx).
        // Center of the 3x3x1 vertical wall at step s is (wx, wy+1, wz).
        if self.tunnel_step >= self.config.length {
            self.stop();
            return QuarryAction::Complete;
        }

        let (fx, fz) = Self::dir_vec(&self.config.dir);
        let (px, pz) = (-fz, fx);

        let stand_x = self.anchor_x + fx * self.tunnel_step;
        let stand_y = self.anchor_y;
        let stand_z = self.anchor_z + fz * self.tunnel_step;
        self.current_slice_y = stand_y;

        // 1. Walk to stand position of current step first
        let dist_xz = ((stand_x as f64 + 0.5 - bot_x).powi(2)
            + (stand_z as f64 + 0.5 - bot_z).powi(2))
        .sqrt();
        if dist_xz > 0.65 {
            // Ensure floor under target stand position is safe
            if !world.is_solid(stand_x, stand_y - 1, stand_z) {
                if self.config.auto_bridge {
                    return QuarryAction::PlaceBridge(stand_x, stand_y - 1, stand_z);
                } else {
                    self.pause("Lantai kosong di depan tunnel");
                    return QuarryAction::Pause(self.pause_reason.clone());
                }
            }
            return QuarryAction::WalkTo(
                stand_x as f64 + 0.5,
                stand_y as f64,
                stand_z as f64 + 0.5,
            );
        }

        // 2. Inspect the 3x3x1 vertical wall 1 block ahead
        let wall_x = stand_x + fx;
        let wall_z = stand_z + fz;

        // Lava safety scan across 3x3x1 wall + 1 block beyond
        if self.config.stop_on_lava {
            for side in -1..=1 {
                for dy in 0..=2 {
                    let bx = wall_x + px * side;
                    let by = stand_y + dy;
                    let bz = wall_z + pz * side;
                    if world.is_lava_any(bx, by, bz)
                        || world.is_lava_any(bx + fx, by, bz + fz)
                    {
                        self.pause("Lava terdeteksi di dinding 3x3x1");
                        return QuarryAction::Pause(self.pause_reason.clone());
                    }
                }
            }
        }

        // 3. Center block of 3x3x1 wall FIRST — with Shard Pickaxe breaking center clears all 9 blocks in 1 swing!
        let center_y = stand_y + 1;
        if world.is_solid(wall_x, center_y, wall_z) {
            self.broken_count += if self.config.shard_3x3x1 { 9 } else { 1 };
            return QuarryAction::BreakBlock(wall_x, center_y, wall_z);
        }

        // 4. Fallback: clear any remaining solid blocks in the 3x3x1 vertical wall (e.g. non-shard pickaxe or partial break)
        for dy in [1, 0, 2] {
            for side in [0, -1, 1] {
                let bx = wall_x + px * side;
                let by = stand_y + dy;
                let bz = wall_z + pz * side;
                if world.is_solid(bx, by, bz) {
                    self.broken_count += 1;
                    return QuarryAction::BreakBlock(bx, by, bz);
                }
            }
        }

        // 5. Wall 3x3x1 is clear! Ensure floor ahead before advancing step
        if !world.is_solid(wall_x, stand_y - 1, wall_z) {
            if self.config.auto_bridge {
                return QuarryAction::PlaceBridge(wall_x, stand_y - 1, wall_z);
            } else {
                self.pause("Jurang di depan tunnel");
                return QuarryAction::Pause(self.pause_reason.clone());
            }
        }

        self.tunnel_step += 1;
        QuarryAction::WalkTo(wall_x as f64 + 0.5, stand_y as f64, wall_z as f64 + 0.5)
    }

    pub fn snapshot(&self) -> QuarrySnapshot {
        QuarrySnapshot {
            state: self.state.clone(),
            mode: self.config.mode.clone(),
            pause_reason: self.pause_reason.clone(),
            current_slice_y: self.current_slice_y,
            tunnel: QuarryTunnelSnap {
                dir: self.config.dir.clone(),
                step: self.tunnel_step,
                length: self.config.length,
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

fn has_adjacent_lava(world: &WorldTracker, x: i32, y: i32, z: i32) -> bool {
    const DIRS: [(i32, i32, i32); 7] = [
        (0, 0, 0),
        (1, 0, 0),
        (-1, 0, 0),
        (0, 1, 0),
        (0, -1, 0),
        (0, 0, 1),
        (0, 0, -1),
    ];
    DIRS.iter()
        .any(|&(dx, dy, dz)| world.is_lava_any(x + dx, y + dy, z + dz))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::PALETTE;

    #[test]
    fn tunnel_3x3x1_targets_center_wall_first() {
        let mut world = WorldTracker::new();
        let stone = PALETTE.find_first_state("stone").unwrap_or(1);
        // Floor under bot and ahead
        world.set_block(0, 63, 0, stone);
        world.set_block(0, 63, -1, stone);
        // Build 3x3x1 vertical wall north of bot (z = -1, x in -1..=1, y in 64..=66)
        for x in -1..=1 {
            for y in 64..=66 {
                world.set_block(x, y, -1, stone);
            }
        }
        let mut q = QuarryEngine::new();
        let mut cfg = QuarryConfig::default();
        cfg.dir = "N".into();
        cfg.length = 10;
        q.start(cfg, 0.5, 64.0, 0.5, 180.0);

        match q.next_action(&world, 0.5, 64.0, 0.5) {
            QuarryAction::BreakBlock(x, y, z) => {
                assert_eq!((x, y, z), (0, 65, -1), "Must break center of 3x3x1 vertical wall!");
            }
            other => panic!("Expected BreakBlock(0,65,-1), got {:?}", other),
        }
    }
}
