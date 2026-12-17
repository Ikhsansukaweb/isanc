use crate::bedrock::codec::Reader;
use crate::world::palette::{is_occluding_mat, BlockStateInfo, SessionPalette};
use serde::Serialize;
use std::collections::HashMap;

const MAX_CHUNKS: usize = 2500;
const SUBCHUNK_VOLUME: usize = 4096;

#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct Voxel3D {
    pub dx: i16,
    pub dy: i16,
    pub dz: i16,
    pub mat_id: u8,
    pub face_mask: u8,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Player2D {
    pub name: String,
    pub dx: f32,
    pub dz: f32,
    pub trusted: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PathPoint2D {
    pub dx: f32,
    pub dz: f32,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Slice2D {
    pub center_x: i32,
    pub center_y: i32,
    pub center_z: i32,
    pub half_size: i32,
    pub size: i32,
    pub render_distance: i32,
    pub yaw: f32,
    pub grid: Vec<u8>,
    pub players: Vec<Player2D>,
    pub path: Vec<PathPoint2D>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Player3D {
    pub name: String,
    pub uuid: String,
    pub dx: f32,
    pub dy: f32,
    pub dz: f32,
    pub yaw: f32,
    pub trusted: bool,
    pub skin_hash: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PathPoint3D {
    pub dx: f32,
    pub dy: f32,
    pub dz: f32,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Badge3D {
    pub kind: String,
    pub label: String,
    pub dx: f32,
    pub dy: f32,
    pub dz: f32,
    pub count: i32,
}

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct World3DStats {
    pub chests: i32,
    pub hoppers: i32,
    pub machines: i32,
    pub crops: i32,
    pub lava: i32,
    pub water: i32,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct World3DMeta {
    pub origin_x: i32,
    pub origin_y: i32,
    pub origin_z: i32,
    pub radius: i32,
    pub min_y: i32,
    pub max_y: i32,
    pub dimension: i32,
    pub render_distance: i32,
    pub bot_x: f32,
    pub bot_y: f32,
    pub bot_z: f32,
    pub yaw: f32,
    pub pitch: f32,
    pub bot_skin_hash: String,
    pub format: String,
    pub stats: World3DStats,
    pub players: Vec<Player3D>,
    pub path: Vec<PathPoint3D>,
    pub badges: Vec<Badge3D>,
}

pub struct World3DResult {
    pub meta: World3DMeta,
    pub voxels: Vec<Voxel3D>,
}

struct SubChunk {
    blocks: Box<[u32; SUBCHUNK_VOLUME]>,
}

impl SubChunk {
    fn filled(runtime_id: u32) -> Self {
        Self {
            blocks: vec![runtime_id; SUBCHUNK_VOLUME].into_boxed_slice().try_into().unwrap(),
        }
    }

    #[inline]
    fn get(&self, lx: usize, ly: usize, lz: usize) -> u32 {
        self.blocks[(lx << 8) | (lz << 4) | ly]
    }

    #[inline]
    fn set(&mut self, lx: usize, ly: usize, lz: usize, rid: u32) {
        self.blocks[(lx << 8) | (lz << 4) | ly] = rid;
    }
}

struct ChunkColumn {
    subchunks: HashMap<i32, SubChunk>,
    last_touch: u64,
}

pub struct WorldTracker {
    chunks: HashMap<(i32, i32), ChunkColumn>,
    overrides: HashMap<(i32, i32, i32), u32>,
    touch_seq: u64,
    pub dimension: i32,
    pub render_distance: i32,
    pub palette: SessionPalette,
}

impl Default for WorldTracker {
    fn default() -> Self {
        Self::new()
    }
}

impl WorldTracker {
    pub fn new() -> Self {
        Self {
            chunks: HashMap::new(),
            overrides: HashMap::new(),
            touch_seq: 0,
            dimension: 0,
            render_distance: 8,
            palette: SessionPalette::default(),
        }
    }

    pub fn configure_palette(&mut self, use_hashes: bool, custom_blocks: &[(String, usize)]) {
        self.palette.configure(use_hashes, custom_blocks);
    }

    pub fn air_runtime_id(&self) -> u32 {
        self.palette.air_id
    }

    pub fn clear(&mut self) {
        self.chunks.clear();
        self.overrides.clear();
    }

    pub fn chunk_count(&self) -> usize {
        self.chunks.len()
    }

    #[cfg(test)]
    pub fn insert_empty_chunk_for_test(&mut self, cx: i32, cz: i32) {
        self.chunks.entry((cx, cz)).or_insert_with(|| ChunkColumn {
            subchunks: HashMap::new(),
            last_touch: 0,
        });
    }

    #[inline]
    pub fn has_chunk_at(&self, x: f64, z: f64) -> bool {
        let cx = (x.floor() as i32).div_euclid(16);
        let cz = (z.floor() as i32).div_euclid(16);
        self.chunks.contains_key(&(cx, cz))
    }

    pub fn set_block(&mut self, x: i32, y: i32, z: i32, runtime_id: u32) {
        self.overrides.insert((x, y, z), runtime_id);
        let cx = x.div_euclid(16);
        let cz = z.div_euclid(16);
        let sy = y.div_euclid(16);
        let lx = x.rem_euclid(16) as usize;
        let ly = y.rem_euclid(16) as usize;
        let lz = z.rem_euclid(16) as usize;
        if let Some(col) = self.chunks.get_mut(&(cx, cz)) {
            self.touch_seq += 1;
            col.last_touch = self.touch_seq;
            if let Some(sc) = col.subchunks.get_mut(&sy) {
                sc.set(lx, ly, lz, runtime_id);
            }
        }
        if self.overrides.len() > 25000 {
            self.overrides.clear();
        }
    }

    pub fn get_runtime_id(&self, x: i32, y: i32, z: i32) -> Option<u32> {
        if let Some(&rid) = self.overrides.get(&(x, y, z)) {
            return Some(rid);
        }
        let cx = x.div_euclid(16);
        let cz = z.div_euclid(16);
        let sy = y.div_euclid(16);
        let col = self.chunks.get(&(cx, cz))?;
        let sc = col.subchunks.get(&sy)?;
        let lx = x.rem_euclid(16) as usize;
        let ly = y.rem_euclid(16) as usize;
        let lz = z.rem_euclid(16) as usize;
        Some(sc.get(lx, ly, lz))
    }

    #[inline]
    pub fn get_block_info(&self, x: i32, y: i32, z: i32) -> Option<BlockStateInfo> {
        self.get_runtime_id(x, y, z).map(|rid| self.palette.get(rid))
    }

    #[inline]
    pub fn get_block_name(&self, x: i32, y: i32, z: i32) -> &str {
        match self.get_runtime_id(x, y, z) {
            Some(rid) => self.palette.name(rid),
            None => "air",
        }
    }

    #[inline]
    pub fn is_solid(&self, x: i32, y: i32, z: i32) -> bool {
        self.get_block_info(x, y, z)
            .map(|b| b.is_solid())
            .unwrap_or(false)
    }

    /// True only for full-height horizontally obstructing blocks (excludes low slabs/carpets/farmland/paths
    /// so walking never snags on floor height transitions).
    #[inline]
    pub fn is_full_horizontal_solid(&self, x: i32, y: i32, z: i32) -> bool {
        self.get_block_info(x, y, z)
            .map(|b| b.is_solid() && !b.is_low_collision())
            .unwrap_or(false)
    }

    /// True only for solid blocks that a player can reliably stand on / jump up onto
    /// (excludes passable foliage/grass/flowers/carpets AND 1.5-block unclimbable fences/walls/panes/cactus).
    #[inline]
    pub fn is_standable_solid(&self, x: i32, y: i32, z: i32) -> bool {
        self.get_block_info(x, y, z)
            .map(|b| b.is_solid() && !b.is_unclimbable())
            .unwrap_or(false)
    }

    #[inline]
    pub fn is_unclimbable(&self, x: i32, y: i32, z: i32) -> bool {
        self.get_block_info(x, y, z)
            .map(|b| b.is_unclimbable())
            .unwrap_or(false)
    }

    #[inline]
    pub fn is_lava_source(&self, x: i32, y: i32, z: i32) -> bool {
        self.get_block_info(x, y, z)
            .map(|b| b.is_lava_source())
            .unwrap_or(false)
    }

    #[inline]
    pub fn is_lava_any(&self, x: i32, y: i32, z: i32) -> bool {
        self.get_block_info(x, y, z)
            .map(|b| b.is_lava())
            .unwrap_or(false)
    }

    #[inline]
    pub fn is_water(&self, x: i32, y: i32, z: i32) -> bool {
        self.get_block_info(x, y, z)
            .map(|b| b.is_water())
            .unwrap_or(false)
    }

    fn evict_if_needed(&mut self) {
        if self.chunks.len() <= MAX_CHUNKS {
            return;
        }
        let mut items: Vec<((i32, i32), u64)> = self
            .chunks
            .iter()
            .map(|(&k, v)| (k, v.last_touch))
            .collect();
        items.sort_by_key(|&(_, t)| t);
        let to_drop = self.chunks.len().saturating_sub(MAX_CHUNKS - 256);
        for (k, _) in items.into_iter().take(to_drop) {
            self.chunks.remove(&k);
        }
    }

    /// Decode a Bedrock LevelChunk payload containing `sub_chunk_count` subchunks starting from
    /// the dimension's base subchunk Y (Overworld = -4, Nether/End = 0).
    pub fn ingest_level_chunk(
        &mut self,
        cx: i32,
        cz: i32,
        dimension: i32,
        sub_chunk_count: i32,
        payload: &[u8],
    ) {
        if sub_chunk_count <= 0 || payload.is_empty() {
            return;
        }
        let base_sy = if dimension == 0 { -4 } else { 0 };
        let mut r = Reader::new(payload);
        let mut parsed_any = false;
        self.touch_seq += 1;
        let touch = self.touch_seq;

        let col = self.chunks.entry((cx, cz)).or_insert_with(|| ChunkColumn {
            subchunks: HashMap::new(),
            last_touch: touch,
        });
        col.last_touch = touch;

        for i in 0..sub_chunk_count.min(32) {
            if r.remaining() < 2 {
                break;
            }
            if let Some((sy_opt, sc)) = decode_subchunk(&mut r, self.palette.air_id) {
                let sy = sy_opt.unwrap_or(base_sy + i);
                col.subchunks.insert(sy, sc);
                parsed_any = true;
            } else {
                break;
            }
        }
        if parsed_any {
            // Clear stale overrides in this chunk column so fresh server chunk data always wins
            self.overrides.retain(|&(ox, _, oz), _| {
                ox.div_euclid(16) != cx || oz.div_euclid(16) != cz
            });
            self.evict_if_needed();
        }
    }

    /// Decode a single SubChunk payload from packet 174 (`subchunk`).
    pub fn ingest_subchunk(&mut self, cx: i32, cy: i32, cz: i32, payload: &[u8]) {
        if payload.is_empty() {
            return;
        }
        let mut r = Reader::new(payload);
        if let Some((sy_opt, sc)) = decode_subchunk(&mut r, self.palette.air_id) {
            let final_sy = sy_opt.unwrap_or(cy);
            self.touch_seq += 1;
            let touch = self.touch_seq;
            let col = self.chunks.entry((cx, cz)).or_insert_with(|| ChunkColumn {
                subchunks: HashMap::new(),
                last_touch: touch,
            });
            col.last_touch = touch;
            col.subchunks.insert(final_sy, sc);
            // Clear stale overrides in this subchunk so updated blocks/emptied regions stay in sync
            self.overrides.retain(|&(ox, oy, oz), _| {
                ox.div_euclid(16) != cx || oy.div_euclid(16) != final_sy || oz.div_euclid(16) != cz
            });
            self.evict_if_needed();
        }
    }

    /// Mark a subchunk as completely air (`subchunk` packet result == 6 `success_all_air`).
    pub fn set_subchunk_all_air(&mut self, cx: i32, cy: i32, cz: i32) {
        self.touch_seq += 1;
        let touch = self.touch_seq;
        let air_id = self.palette.air_id;
        let col = self.chunks.entry((cx, cz)).or_insert_with(|| ChunkColumn {
            subchunks: HashMap::new(),
            last_touch: touch,
        });
        col.last_touch = touch;
        col.subchunks.insert(cy, SubChunk::filled(air_id));
        self.overrides.retain(|&(ox, oy, oz), _| {
            ox.div_euclid(16) != cx || oy.div_euclid(16) != cy || oz.div_euclid(16) != cz
        });
    }

    pub fn build_slice_2d(
        &self,
        bot_x: f64,
        bot_y: f64,
        bot_z: f64,
        yaw: f32,
        half_size_req: i32,
        y_offset: i32,
        fixed_y: Option<i32>,
        players: Vec<Player2D>,
        path: Vec<PathPoint2D>,
    ) -> Slice2D {
        let half_size = if half_size_req <= 0 {
            (self.render_distance.clamp(2, 16) * 8).clamp(24, 96)
        } else {
            half_size_req.clamp(8, 128)
        };
        let size = half_size * 2 + 1;
        let cx = bot_x.floor() as i32;
        let cy = fixed_y.unwrap_or_else(|| bot_y.floor() as i32 + y_offset);
        let cz = bot_z.floor() as i32;

        let mut grid = vec![0u8; (size * size) as usize];
        for dz in -half_size..=half_size {
            let wz = cz + dz;
            let row_off = ((dz + half_size) * size) as usize;
            for dx in -half_size..=half_size {
                let wx = cx + dx;
                // Surface scan down a few blocks from cy so top-down 2D map looks crisp with real mats
                let mut mat = 0u8;
                for dy in (0..=8).rev() {
                    if let Some(info) = self.get_block_info(wx, cy - 8 + dy, wz) {
                        if !info.is_air() && info.mat_id != 0 {
                            mat = info.mat_id;
                            break;
                        }
                    }
                }
                if mat == 0 {
                    // Look slightly below if air at slice height
                    for step in 1..=12 {
                        if let Some(info) = self.get_block_info(wx, cy - step, wz) {
                            if !info.is_air() && info.mat_id != 0 {
                                mat = info.mat_id;
                                break;
                            }
                        }
                    }
                }
                grid[row_off + (dx + half_size) as usize] = mat;
            }
        }

        Slice2D {
            center_x: cx,
            center_y: cy,
            center_z: cz,
            half_size,
            size,
            render_distance: self.render_distance,
            yaw,
            grid,
            players,
            path,
        }
    }

    /// Build packed 3D voxels with 128-block vertical height (64 below + 64 above default),
    /// radius up to 160, Pass 1A/1B zero-hole face culling, and Factorio cluster badges.
    pub fn build_world_3d(
        &self,
        bot_x: f64,
        bot_y: f64,
        bot_z: f64,
        yaw: f32,
        pitch: f32,
        bot_skin_hash: String,
        radius_req: i32,
        y_below_req: i32,
        y_above_req: i32,
        cut_y: Option<i32>,
        players: Vec<Player3D>,
        path: Vec<PathPoint3D>,
    ) -> World3DResult {
        let radius = radius_req.clamp(12, 160);
        let y_below = y_below_req.clamp(8, 96);
        let y_above = y_above_req.clamp(8, 96);
        // Bedrock `bot_y` is eye height (feet_y + 1.62); anchor origin_y to feet level so
        // floor blocks sit at dy=-1 (top face y=0.0) and bot/players stand flush on the floor!
        let feet_y = bot_y - 1.62;
        let origin_x = bot_x.floor() as i32;
        let origin_y = feet_y.floor() as i32;
        let origin_z = bot_z.floor() as i32;
        let min_y = origin_y - y_below;
        let max_y = cut_y.map(|cy| cy.min(origin_y + y_above)).unwrap_or(origin_y + y_above);
        let height = (max_y - min_y + 1).max(1) as usize;
        let span = (radius * 2 + 1) as usize;

        // Dense 3D material & occlusion grids for zero-hole O(1) neighbor face culling
        let total = span * span * height;
        let mut mat_grid = vec![0u8; total];
        let mut occ_grid = vec![false; total];
        let mut stats = World3DStats::default();
        let mut badge_buckets: HashMap<(u8, i32, i32, i32), (i32, i64, i64, i64)> = HashMap::new();

        let idx3 = |ix: usize, iy: usize, iz: usize| -> usize {
            (iz * span + ix) * height + iy
        };

        let min_cx = (origin_x - radius).div_euclid(16);
        let max_cx = (origin_x + radius).div_euclid(16);
        let min_cz = (origin_z - radius).div_euclid(16);
        let max_cz = (origin_z + radius).div_euclid(16);
        let min_sy = min_y.div_euclid(16);
        let max_sy = max_y.div_euclid(16);

        for cz in min_cz..=max_cz {
            for cx in min_cx..=max_cx {
                let Some(col) = self.chunks.get(&(cx, cz)) else {
                    continue;
                };
                let wx0 = cx * 16;
                let wz0 = cz * 16;
                for sy in min_sy..=max_sy {
                    let Some(sc) = col.subchunks.get(&sy) else {
                        continue;
                    };
                    let wy0 = sy * 16;
                    for lx in 0..16i32 {
                        let wx = wx0 + lx;
                        let dx = wx - origin_x;
                        if dx < -radius || dx > radius {
                            continue;
                        }
                        let ix = (dx + radius) as usize;
                        for lz in 0..16i32 {
                            let wz = wz0 + lz;
                            let dz = wz - origin_z;
                            if dz < -radius || dz > radius {
                                continue;
                            }
                            let iz = (dz + radius) as usize;
                            for ly in 0..16i32 {
                                let wy = wy0 + ly;
                                if wy < min_y || wy > max_y {
                                    continue;
                                }
                                let rid = sc.get(lx as usize, ly as usize, lz as usize);
                                let info = self.palette.get(rid);
                                if info.is_air() || info.mat_id == 0 {
                                    continue;
                                }
                                let iy = (wy - min_y) as usize;
                                let cell = idx3(ix, iy, iz);
                                mat_grid[cell] = info.mat_id;
                                occ_grid[cell] = !info.is_non_occluding() && is_occluding_mat(info.mat_id);
                            }
                        }
                    }
                }
            }
        }

        // Apply live block overrides inside the volume
        for (&(wx, wy, wz), &rid) in &self.overrides {
            let dx = wx - origin_x;
            let dz = wz - origin_z;
            if dx < -radius || dx > radius || dz < -radius || dz > radius || wy < min_y || wy > max_y {
                continue;
            }
            let info = self.palette.get(rid);
            let ix = (dx + radius) as usize;
            let iy = (wy - min_y) as usize;
            let iz = (dz + radius) as usize;
            let cell = idx3(ix, iy, iz);
            mat_grid[cell] = if info.is_air() { 0 } else { info.mat_id };
            occ_grid[cell] = !info.is_air() && !info.is_non_occluding() && is_occluding_mat(info.mat_id);
        }

        let max_voxels: usize = match radius {
            r if r <= 32 => 200_000,
            r if r <= 64 => 280_000,
            r if r <= 96 => 360_000,
            _ => 420_000,
        };

        let mut voxels = Vec::with_capacity(max_voxels.min(65536));
        let mut emitted = vec![false; total];

        let emit_cell = |ix: usize,
                             iy: usize,
                             iz: usize,
                             mat: u8,
                             mat_grid: &[u8],
                             occ_grid: &[bool],
                             voxels: &mut Vec<Voxel3D>,
                             stats: &mut World3DStats,
                             badge_buckets: &mut HashMap<(u8, i32, i32, i32), (i32, i64, i64, i64)>| {
            let occludes = |nx: isize, ny: isize, nz: isize| -> bool {
                if nx < 0
                    || ny < 0
                    || nz < 0
                    || nx >= span as isize
                    || ny >= height as isize
                    || nz >= span as isize
                {
                    return false;
                }
                let nc = idx3(nx as usize, ny as usize, nz as usize);
                let nm = mat_grid[nc];
                if nm == mat && matches!(mat, 14 | 15 | 16 | 17) {
                    // Same liquid/glass/ice material hides internal seam cleanly
                    return true;
                }
                occ_grid[nc]
            };

            // Face bit order MUST match world_renderer_3d.cpp:
            // bit 0 = +Y (top), bit 1 = -Y (bottom), bit 2 = +X, bit 3 = -X, bit 4 = +Z, bit 5 = -Z
            let mut mask: u8 = 0;
            if !occludes(ix as isize, iy as isize + 1, iz as isize) {
                mask |= 1 << 0; // +Y (top)
            }
            if !occludes(ix as isize, iy as isize - 1, iz as isize) {
                mask |= 1 << 1; // -Y (bottom)
            }
            if !occludes(ix as isize + 1, iy as isize, iz as isize) {
                mask |= 1 << 2; // +X
            }
            if !occludes(ix as isize - 1, iy as isize, iz as isize) {
                mask |= 1 << 3; // -X
            }
            if !occludes(ix as isize, iy as isize, iz as isize + 1) {
                mask |= 1 << 4; // +Z
            }
            if !occludes(ix as isize, iy as isize, iz as isize - 1) {
                mask |= 1 << 5; // -Z
            }
            if mask == 0 {
                return;
            }

            let dx = ix as i32 - radius;
            let dy = (iy as i32 + min_y) - origin_y;
            let dz = iz as i32 - radius;

            match mat {
                18 => {
                    stats.chests += 1;
                    let e = badge_buckets
                        .entry((18, dx / 8, dy / 8, dz / 8))
                        .or_insert((0, 0, 0, 0));
                    e.0 += 1;
                    e.1 += dx as i64;
                    e.2 += dy as i64;
                    e.3 += dz as i64;
                }
                19 => {
                    stats.hoppers += 1;
                    let e = badge_buckets
                        .entry((19, dx / 8, dy / 8, dz / 8))
                        .or_insert((0, 0, 0, 0));
                    e.0 += 1;
                    e.1 += dx as i64;
                    e.2 += dy as i64;
                    e.3 += dz as i64;
                }
                20 | 21 | 22 => {
                    stats.machines += 1;
                    let e = badge_buckets
                        .entry((21, dx / 8, dy / 8, dz / 8))
                        .or_insert((0, 0, 0, 0));
                    e.0 += 1;
                    e.1 += dx as i64;
                    e.2 += dy as i64;
                    e.3 += dz as i64;
                }
                13 => stats.crops += 1,
                17 => stats.lava += 1,
                15 => stats.water += 1,
                _ => {}
            }

            if voxels.len() < max_voxels {
                voxels.push(Voxel3D {
                    dx: dx as i16,
                    dy: dy as i16,
                    dz: dz as i16,
                    mat_id: mat,
                    face_mask: mask,
                });
            }
        };

        // Emit radially from center (bot) outward in 2 vertical passes:
        // Pass 1: primary gameplay band around bot (-24..+32 Y) across ALL concentric rings
        //         so surrounding terrain & builds NEVER get sliced off by deep underground caves!
        // Pass 2: remaining deep/high Y (-64..-25 and +33..+64) outward from center.
        let band_lo = ((origin_y - 24).max(min_y) - min_y) as usize;
        let band_hi = ((origin_y + 32).min(max_y) - min_y) as usize;
        let emit_column = |ix: usize,
                               iz: usize,
                               y_start: usize,
                               y_end: usize,
                               emitted: &mut [bool],
                               voxels: &mut Vec<Voxel3D>,
                               stats: &mut World3DStats,
                               badge_buckets: &mut HashMap<(u8, i32, i32, i32), (i32, i64, i64, i64)>| {
            for iy in (y_start..=y_end).rev() {
                if voxels.len() >= max_voxels {
                    return;
                }
                let cell = idx3(ix, iy, iz);
                if emitted[cell] {
                    continue;
                }
                let mat = mat_grid[cell];
                if mat == 0 {
                    continue;
                }
                emitted[cell] = true;
                emit_cell(ix, iy, iz, mat, &mat_grid, &occ_grid, voxels, stats, badge_buckets);
            }
        };

        for pass in 0..2 {
            if voxels.len() >= max_voxels {
                break;
            }
            for ring in 0..=radius {
                if voxels.len() >= max_voxels {
                    break;
                }
                let emit_pt = |dx: i32,
                               dz: i32,
                               emitted: &mut [bool],
                               voxels: &mut Vec<Voxel3D>,
                               stats: &mut World3DStats,
                               badge_buckets: &mut HashMap<(u8, i32, i32, i32), (i32, i64, i64, i64)>| {
                    let ix = (dx + radius) as usize;
                    let iz = (dz + radius) as usize;
                    if pass == 0 {
                        emit_column(ix, iz, band_lo, band_hi, emitted, voxels, stats, badge_buckets);
                    } else {
                        if band_hi + 1 < height {
                            emit_column(ix, iz, band_hi + 1, height - 1, emitted, voxels, stats, badge_buckets);
                        }
                        if band_lo > 0 {
                            emit_column(ix, iz, 0, band_lo - 1, emitted, voxels, stats, badge_buckets);
                        }
                    }
                };
                if ring == 0 {
                    emit_pt(0, 0, &mut emitted, &mut voxels, &mut stats, &mut badge_buckets);
                } else {
                    for d in -ring..=ring {
                        emit_pt(d, -ring, &mut emitted, &mut voxels, &mut stats, &mut badge_buckets);
                        emit_pt(d, ring, &mut emitted, &mut voxels, &mut stats, &mut badge_buckets);
                    }
                    for d in (-ring + 1)..=(ring - 1) {
                        emit_pt(-ring, d, &mut emitted, &mut voxels, &mut stats, &mut badge_buckets);
                        emit_pt(ring, d, &mut emitted, &mut voxels, &mut stats, &mut badge_buckets);
                    }
                }
            }
        }

        let mut badges: Vec<Badge3D> = badge_buckets
            .into_iter()
            .filter(|(_, (cnt, _, _, _))| *cnt >= 2)
            .map(|((mat, _, _, _), (cnt, sx, sy, sz))| {
                let (kind, label) = match mat {
                    18 => ("chest", format!("Chest x{}", cnt)),
                    19 => ("hopper", format!("Hopper x{}", cnt)),
                    _ => ("machine", format!("Machine x{}", cnt)),
                };
                Badge3D {
                    kind: kind.to_string(),
                    label,
                    dx: sx as f32 / cnt as f32,
                    dy: sy as f32 / cnt as f32 + 1.5,
                    dz: sz as f32 / cnt as f32,
                    count: cnt,
                }
            })
            .collect();
        badges.sort_by(|a, b| b.count.cmp(&a.count));
        badges.truncate(24);

        let meta = World3DMeta {
            origin_x,
            origin_y,
            origin_z,
            radius,
            min_y,
            max_y,
            dimension: self.dimension,
            render_distance: self.render_distance,
            // Relative to (origin_x, origin_y, origin_z) so bot avatar & Follow-Bot camera
            // sit right inside the voxel mesh at ~(0.5, 0.0, 0.5) instead of world coords!
            bot_x: (bot_x - origin_x as f64) as f32,
            bot_y: (feet_y - origin_y as f64) as f32,
            bot_z: (bot_z - origin_z as f64) as f32,
            yaw,
            pitch,
            bot_skin_hash,
            format: "i16_v2".to_string(),
            stats,
            players,
            path,
            badges,
        };

        World3DResult { meta, voxels }
    }
}

/// Decodes a Bedrock SubChunk (version 8 or 9). Returns `(optional_subchunk_y, SubChunk)`.
fn decode_subchunk(r: &mut Reader<'_>, air_rid: u32) -> Option<(Option<i32>, SubChunk)> {
    let version = r.read_u8().ok()?;
    let (storage_count, sub_y) = match version {
        1 => (1usize, None),
        8 => (r.read_u8().ok()? as usize, None),
        9 => {
            let sc = r.read_u8().ok()? as usize;
            let sy = r.read_u8().ok()? as i8 as i32;
            (sc, Some(sy))
        }
        _ => return None,
    };

    if storage_count == 0 {
        return Some((sub_y, SubChunk::filled(air_rid)));
    }

    let mut primary = SubChunk::filled(air_rid);
    for layer in 0..storage_count.min(4) {
        let header = r.read_u8().ok()?;
        let is_runtime = (header & 1) != 0;
        let bits_per_block = (header >> 1) as usize;
        if bits_per_block == 0x7f {
            // Empty / inherited storage marker
            continue;
        }
        if bits_per_block == 0 {
            let rid = if is_runtime {
                r.read_zigzag32().ok()? as u32
            } else {
                air_rid
            };
            if layer == 0 {
                primary = SubChunk::filled(rid);
            }
            continue;
        }
        if bits_per_block > 16 {
            return None;
        }
        let blocks_per_word = 32 / bits_per_block;
        let word_count = (SUBCHUNK_VOLUME + blocks_per_word - 1) / blocks_per_word;
        if r.remaining() < word_count * 4 {
            return None;
        }
        let mut words = Vec::with_capacity(word_count);
        for _ in 0..word_count {
            words.push(r.read_u32_le().ok()?);
        }

        let palette_len = if is_runtime {
            r.read_zigzag32().ok()?.max(0) as usize
        } else {
            r.read_u32_le().ok()? as usize
        };
        if palette_len > 65536 {
            return None;
        }
        let mut pal = Vec::with_capacity(palette_len);
        if is_runtime {
            for _ in 0..palette_len {
                pal.push(r.read_zigzag32().ok()? as u32);
            }
        } else {
            // Persistent NBT palette unsupported in network stream -> bail safely
            return None;
        }

        if layer == 0 {
            let mask: u32 = (1u32 << bits_per_block) - 1;
            let mut block_idx = 0usize;
            for w in words {
                for j in 0..blocks_per_word {
                    if block_idx >= SUBCHUNK_VOLUME {
                        break;
                    }
                    let pal_idx = ((w >> (j * bits_per_block)) & mask) as usize;
                    let rid = pal.get(pal_idx).copied().unwrap_or(air_rid);
                    primary.blocks[block_idx] = rid;
                    block_idx += 1;
                }
            }
        }
    }

    Some((sub_y, primary))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::palette::PALETTE;

    #[test]
    fn world3d_supports_128_height_and_non_occluding_blocks() {
        let mut wt = WorldTracker::new();
        let stone = PALETTE.find_first_state("stone").unwrap_or(1);
        let glass = PALETTE.find_first_state("glass").unwrap_or(1);
        wt.set_block(0, 64, 0, stone);
        wt.set_block(0, 65, 0, glass);
        wt.set_block(0, 120, 0, stone);
        wt.set_block(0, 10, 0, stone);

        let res = wt.build_world_3d(
            0.5,
            64.0 + 1.62,
            0.5,
            0.0,
            0.0,
            "12345678".into(),
            16,
            64,
            64,
            None,
            vec![],
            vec![],
        );
        assert_eq!(res.meta.min_y, 0);
        assert_eq!(res.meta.max_y, 128);
        assert!((res.meta.bot_x - 0.5).abs() < 0.01);
        assert!(res.meta.bot_y.abs() < 0.01);
        // Stone at y=64 under glass at y=65 MUST have its +Y face exposed (bit 0)
        let stone_v = res
            .voxels
            .iter()
            .find(|v| v.dx == 0 && v.dy == 0 && v.dz == 0)
            .expect("stone voxel present");
        assert_ne!(stone_v.face_mask & (1 << 0), 0);
    }
}
