use once_cell::sync::Lazy;
use std::collections::{HashMap, HashSet};

static PALETTE_BYTES: &[u8] = include_bytes!("../../assets/palette_1_26_60.bin");

#[derive(Debug, Clone, Copy)]
pub struct BlockStateInfo {
    pub name_idx: u16,
    pub mat_id: u8,
    pub flags: u8,
}

impl BlockStateInfo {
    #[inline]
    pub fn is_air(self) -> bool {
        (self.flags & (1 << 0)) != 0
    }
    #[inline]
    pub fn is_solid(self) -> bool {
        (self.flags & (1 << 1)) != 0
    }
    #[inline]
    pub fn is_lava_source(self) -> bool {
        (self.flags & (1 << 2)) != 0
    }
    #[inline]
    pub fn is_water(self) -> bool {
        (self.flags & (1 << 3)) != 0
    }
    #[inline]
    pub fn is_lava(self) -> bool {
        (self.flags & (1 << 4)) != 0
    }
    #[inline]
    pub fn is_non_occluding(self) -> bool {
        (self.flags & (1 << 5)) != 0
    }
    #[inline]
    pub fn is_low_collision(self) -> bool {
        (self.flags & (1 << 6)) != 0
    }
    #[inline]
    pub fn is_unclimbable(self) -> bool {
        (self.flags & (1 << 7)) != 0
    }
}

pub struct BlockPalette {
    pub names: Vec<String>,
    pub states: Vec<BlockStateInfo>,
    pub hash_to_state: HashMap<u32, BlockStateInfo>,
    pub air_runtime_id: u32,
    pub air_hash: u32,
}

impl BlockPalette {
    fn load() -> Self {
        let mut pos = 0usize;
        let read_u32 = |pos: &mut usize| -> u32 {
            if *pos + 4 > PALETTE_BYTES.len() {
                return 0;
            }
            let v = u32::from_le_bytes([
                PALETTE_BYTES[*pos],
                PALETTE_BYTES[*pos + 1],
                PALETTE_BYTES[*pos + 2],
                PALETTE_BYTES[*pos + 3],
            ]);
            *pos += 4;
            v
        };
        let read_u16 = |pos: &mut usize| -> u16 {
            if *pos + 2 > PALETTE_BYTES.len() {
                return 0;
            }
            let v = u16::from_le_bytes([PALETTE_BYTES[*pos], PALETTE_BYTES[*pos + 1]]);
            *pos += 2;
            v
        };

        let name_count = read_u32(&mut pos) as usize;
        let mut names = Vec::with_capacity(name_count);
        for _ in 0..name_count {
            let len = read_u16(&mut pos) as usize;
            if pos + len <= PALETTE_BYTES.len() {
                let s = String::from_utf8_lossy(&PALETTE_BYTES[pos..pos + len]).to_string();
                names.push(s);
                pos += len;
            } else {
                names.push("air".to_string());
            }
        }

        let state_count = read_u32(&mut pos) as usize;
        let mut states = Vec::with_capacity(state_count);
        let mut hash_to_state = HashMap::with_capacity(state_count);
        let mut air_runtime_id = 0u32;
        let mut air_hash = 0u32;
        for idx in 0..state_count {
            let name_idx = read_u16(&mut pos);
            let mat_id = if pos < PALETTE_BYTES.len() {
                let v = PALETTE_BYTES[pos];
                pos += 1;
                v
            } else {
                0
            };
            let flags = if pos < PALETTE_BYTES.len() {
                let v = PALETTE_BYTES[pos];
                pos += 1;
                v
            } else {
                0
            };
            let shash = read_u32(&mut pos);
            let info = BlockStateInfo {
                name_idx,
                mat_id,
                flags,
            };
            hash_to_state.insert(shash, info);
            if air_runtime_id == 0 && info.is_air() {
                if let Some(nm) = names.get(name_idx as usize) {
                    if nm == "air" {
                        air_runtime_id = idx as u32;
                        air_hash = shash;
                    }
                }
            }
            states.push(info);
        }

        Self {
            names,
            states,
            hash_to_state,
            air_runtime_id,
            air_hash,
        }
    }

    #[inline]
    pub fn get(&self, runtime_id: u32) -> BlockStateInfo {
        if let Some(&st) = self.states.get(runtime_id as usize) {
            return st;
        }
        if let Some(&st) = self.hash_to_state.get(&runtime_id) {
            return st;
        }
        if runtime_id == self.air_runtime_id || runtime_id == self.air_hash {
            return BlockStateInfo {
                name_idx: 0,
                mat_id: 0,
                flags: (1 << 0) | (1 << 5),
            };
        }
        // Unknown non-air block state -> render as visible solid block instead of an invisible hole!
        BlockStateInfo {
            name_idx: 0,
            mat_id: 4,
            flags: 1 << 1,
        }
    }

    #[inline]
    pub fn name(&self, runtime_id: u32) -> &str {
        if runtime_id == self.air_runtime_id || runtime_id == self.air_hash {
            return "air";
        }
        let info = self.get(runtime_id);
        if info.is_air() {
            return "air";
        }
        self.names
            .get(info.name_idx as usize)
            .map(|s| s.as_str())
            .unwrap_or("air")
    }

    pub fn find_first_state(&self, block_name: &str) -> Option<u32> {
        let target = block_name
            .strip_prefix("minecraft:")
            .unwrap_or(block_name)
            .to_ascii_lowercase();
        let name_idx = self.names.iter().position(|n| n == &target)? as u16;
        self.states
            .iter()
            .position(|st| st.name_idx == name_idx)
            .map(|i| i as u32)
    }
}

pub static PALETTE: Lazy<BlockPalette> = Lazy::new(BlockPalette::load);

/// Bedrock 1.18.30+ FNV-1 64-bit hash used to sort block name groups when `block_properties`
/// (custom blocks) are sent in `START_GAME`.
fn fnv1_64(s: &str) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in s.bytes() {
        h = h.wrapping_mul(0x100000001b3);
        h ^= b as u64;
    }
    h
}

/// Per-bot session palette that handles:
/// 1) `block_network_ids_are_hashes = true` (FNV-1a 32-bit hashes)
/// 2) `block_properties` custom blocks merged & sorted by FNV-1 64-bit hash (GeyserMC / MineSive / DonutSMP!)
/// 3) Vanilla sequential `1.26.60` runtime IDs
#[derive(Clone)]
pub struct SessionPalette {
    pub use_hashes: bool,
    custom_states: Option<Vec<BlockStateInfo>>,
    custom_names: Vec<String>,
    pub air_id: u32,
}

impl Default for SessionPalette {
    fn default() -> Self {
        Self {
            use_hashes: false,
            custom_states: None,
            custom_names: Vec::new(),
            air_id: PALETTE.air_runtime_id,
        }
    }
}

impl SessionPalette {
    pub fn configure(
        &mut self,
        use_hashes: bool,
        custom_blocks: &[(String, usize)],
    ) {
        self.use_hashes = use_hashes;
        self.custom_states = None;
        self.custom_names.clear();
        self.air_id = if use_hashes {
            PALETTE.air_hash
        } else {
            PALETTE.air_runtime_id
        };

        if use_hashes || custom_blocks.is_empty() {
            return;
        }

        // Group vanilla states by full block name ("minecraft:<name>"), merge custom blocks,
        // and sort groups by Bedrock's FNV-1 64-bit hash!
        struct Group {
            hash64: u64,
            states: Vec<BlockStateInfo>,
        }

        let mut groups: Vec<Group> = Vec::with_capacity(PALETTE.names.len() + custom_blocks.len());
        let mut seen: HashSet<String> = HashSet::with_capacity(PALETTE.names.len() + custom_blocks.len());

        let mut cur_name_idx: Option<u16> = None;
        for &st in &PALETTE.states {
            if cur_name_idx == Some(st.name_idx) {
                if let Some(last) = groups.last_mut() {
                    last.states.push(st);
                    continue;
                }
            }
            cur_name_idx = Some(st.name_idx);
            let nm = PALETTE
                .names
                .get(st.name_idx as usize)
                .map(|s| s.as_str())
                .unwrap_or("air");
            let full = if nm.contains(':') {
                nm.to_string()
            } else {
                format!("minecraft:{nm}")
            };
            seen.insert(full.clone());
            groups.push(Group {
                hash64: fnv1_64(&full),
                states: vec![st],
            });
        }

        let base_name_offset = PALETTE.names.len() as u16;
        for (raw_name, state_cnt) in custom_blocks {
            if raw_name.is_empty() {
                continue;
            }
            let full = if raw_name.contains(':') {
                raw_name.to_ascii_lowercase()
            } else {
                format!("minecraft:{}", raw_name.to_ascii_lowercase())
            };
            if !seen.insert(full.clone()) {
                continue;
            }
            let custom_idx = base_name_offset.saturating_add(self.custom_names.len() as u16);
            self.custom_names.push(full.clone());
            let (mat_id, flags) = classify_custom_block(&full);
            let info = BlockStateInfo {
                name_idx: custom_idx,
                mat_id,
                flags,
            };
            groups.push(Group {
                hash64: fnv1_64(&full),
                states: vec![info; (*state_cnt).max(1)],
            });
        }

        groups.sort_by_key(|g| g.hash64);

        let total: usize = groups.iter().map(|g| g.states.len()).sum();
        let mut merged = Vec::with_capacity(total);
        let mut new_air = PALETTE.air_runtime_id;
        for g in groups {
            for st in g.states {
                let idx = merged.len() as u32;
                if st.is_air() {
                    if let Some(nm) = PALETTE.names.get(st.name_idx as usize) {
                        if nm == "air" {
                            new_air = idx;
                        }
                    }
                }
                merged.push(st);
            }
        }
        self.air_id = new_air;
        self.custom_states = Some(merged);
    }

    #[inline]
    pub fn get(&self, runtime_id: u32) -> BlockStateInfo {
        if runtime_id == self.air_id {
            return BlockStateInfo {
                name_idx: 0,
                mat_id: 0,
                flags: (1 << 0) | (1 << 5),
            };
        }
        if self.use_hashes {
            if let Some(&st) = PALETTE.hash_to_state.get(&runtime_id) {
                return st;
            }
            // Unknown non-air hash -> render as visible stone-type block rather than missing hole!
            return BlockStateInfo {
                name_idx: 0,
                mat_id: 4,
                flags: 1 << 1,
            };
        }
        if let Some(ref custom) = self.custom_states {
            if let Some(&st) = custom.get(runtime_id as usize) {
                return st;
            }
        }
        PALETTE.get(runtime_id)
    }

    #[inline]
    pub fn name(&self, runtime_id: u32) -> &str {
        if runtime_id == self.air_id {
            return "air";
        }
        let info = self.get(runtime_id);
        if info.is_air() {
            return "air";
        }
        let idx = info.name_idx as usize;
        if let Some(nm) = PALETTE.names.get(idx) {
            return nm.as_str();
        }
        let cidx = idx.saturating_sub(PALETTE.names.len());
        self.custom_names
            .get(cidx)
            .map(|s| s.as_str())
            .unwrap_or("air")
    }
}

/// Classify custom server blocks (e.g. `geyser_custom:obsidian`, `geyser_custom:piston_head`, etc.)
/// by matching the base name against the vanilla 1.26.60 palette first, then keyword fallbacks.
fn classify_custom_block(full_name: &str) -> (u8, u8) {
    let short = full_name.rsplit(':').next().unwrap_or(full_name);
    if let Some(rid) = PALETTE.find_first_state(short) {
        let st = PALETTE.get(rid);
        return (st.mat_id, st.flags);
    }
    // Try stripping trailing `_<number>` or variant suffix (e.g. `geyser_custom:light_block_15`)
    if let Some((head, _)) = short.rsplit_once('_') {
        if let Some(rid) = PALETTE.find_first_state(head) {
            let st = PALETTE.get(rid);
            return (st.mat_id, st.flags);
        }
    }
    if short.contains("air") || short.contains("barrier") || short.contains("light_block") || short.contains("structure_void") {
        return (0, (1 << 0) | (1 << 5));
    }
    let mat = if short.contains("obsidian") || short.contains("respawn_anchor") { 29 }
        else if short.contains("bedrock") || short.contains("netherite") { 30 }
        else if short.contains("lava") || short.contains("fire") { 17 }
        else if short.contains("water") { 15 }
        else if short.contains("glass") || short.contains("pane") { 14 }
        else if short.contains("ice") { 16 }
        else if short.contains("sculk") { 47 }
        else if short.contains("amethyst") || short.contains("purpur") { 48 }
        else if short.contains("chest") || short.contains("barrel") || short.contains("bookshelf") { 18 }
        else if short.contains("hopper") || short.contains("anvil") || short.contains("cauldron") || short.contains("chain") { 19 }
        else if short.contains("piston") { 20 }
        else if short.contains("furnace") || short.contains("observer") || short.contains("dispenser") || short.contains("dropper") || short.contains("spawner") { 21 }
        else if short.contains("redstone") || short.contains("rail") || short.contains("repeater") || short.contains("comparator") { 22 }
        else if short.contains("lantern") || short.contains("torch") || short.contains("glowstone") || short.contains("beacon") || short.contains("candle") { 23 }
        else if short.contains("shulker") || short.contains("purple_") || short.contains("magenta_") { 34 }
        else if short.contains("cherry_") || short.contains("pink_") || short.contains("coral") { 51 }
        else if short.contains("bamboo") || short.contains("moss") || short.contains("cactus") { 52 }
        else if short.contains("warped_") || short.contains("prismarine") || short.contains("cyan_") { 50 }
        else if short.contains("stairs") { 55 }
        else if short.contains("fence") || short.contains("_wall") || short.contains("ladder") { 57 }
        else if short.contains("door") || short.contains("bed") || short.contains("sign") { 58 }
        else if short.contains("carpet") || short.contains("snow_layer") || short.contains("web") { 59 }
        else if short.contains("deepslate") || short.contains("blackstone") || short.contains("basalt") { 7 }
        else if short.contains("cobblestone") || short.contains("cobbled") { 5 }
        else if short.contains("brick") || short.contains("smooth_stone") { 6 }
        else if short.contains("slab") { 39 }
        else if short.contains("grass") { 1 }
        else if short.contains("dirt") { 2 }
        else if short.contains("sand") { 8 }
        else if short.contains("gravel") || short.contains("clay") || short.contains("tuff") { 9 }
        else if short.contains("log") || short.contains("wood") { 11 }
        else if short.contains("plank") { 10 }
        else if short.contains("leaves") { 12 }
        else if short.contains("netherrack") || short.contains("magma") { 31 }
        else if short.contains("soul_") { 33 }
        else if short.contains("diamond") || short.contains("lapis") { 26 }
        else if short.contains("emerald") || short.contains("slime") || short.contains("green_") || short.contains("lime_") { 27 }
        else if short.contains("ore") || short.contains("debris") { 28 }
        else if short.contains("gold") || short.contains("yellow_") { 25 }
        else if short.contains("copper") || short.contains("orange_") { 37 }
        else if short.contains("red_") { 35 }
        else if short.contains("blue_") { 36 }
        else if short.contains("black_") || short.contains("gray_") { 38 }
        else if short.contains("iron") || short.contains("quartz") || short.contains("snow") || short.contains("white_") { 24 }
        else { 4 };
    let is_passable_custom = short.contains("short_grass")
        || short.contains("tall_grass")
        || short.contains("tallgrass")
        || short.contains("fern")
        || short.contains("bush")
        || short.contains("flower")
        || short.contains("petals")
        || short.contains("leaf_litter")
        || short.contains("vine")
        || short.contains("sapling")
        || short.contains("carpet")
        || short.contains("torch")
        || short.contains("rail")
        || short.contains("sign")
        || short.contains("banner")
        || short.contains("button")
        || short.contains("pressure_plate");
    let mut flags = if is_passable_custom { 1u8 << 5 } else { 1u8 << 1 };
    if !is_occluding_mat(mat) {
        flags |= 1u8 << 5;
    }
    if matches!(mat, 39 | 59) && !is_passable_custom {
        flags |= 1u8 << 6;
    }
    if !is_passable_custom
        && (short.contains("fence") || short.ends_with("_wall") || short.contains("pane") || short.contains("_bars") || short == "cactus")
    {
        flags |= 1u8 << 7;
    }
    if mat == 15 { flags = (1u8 << 3) | (1u8 << 5); } // water (non-solid, non-occluding)
    if short.contains("lava") { flags = (1u8 << 4) | (1u8 << 2) | (1u8 << 5); } // lava only (never fire/campfire!)
    (mat, flags)
}

/// Non-occluding materials (transparent / partial geometry) must NOT hide adjacent full cubes
/// so the 3D map never has see-through holes behind slabs, stairs, fences, chests, glass, water, lava, crops, etc.
#[inline]
pub fn is_occluding_mat(mat_id: u8) -> bool {
    !matches!(
        mat_id,
        0  // air
        | 12 // leaves
        | 13 // crops / flora
        | 14 // glass / pane
        | 15 // water
        | 16 // ice
        | 17 // lava / fire
        | 18 // chest / barrel / workstation
        | 19 // hopper / cauldron / anvil
        | 20 // piston
        | 22 // redstone / rail / lever
        | 23 // torch / lantern
        | 39 // slabs
        | 55 // stairs
        | 57 // fences / walls / ladders
        | 58 // doors / trapdoors / beds / signs
        | 59 // carpets / snow layer / cobweb
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bedrock_1_26_60_palette_is_complete() {
        assert_eq!(PALETTE.names.len(), 1_480);
        assert_eq!(PALETTE.states.len(), 23_960);
        assert_eq!(PALETTE.hash_to_state.len(), PALETTE.states.len());
        assert!(PALETTE.get(PALETTE.find_first_state("stone").unwrap()).is_solid());
        assert!(PALETTE.get(PALETTE.find_first_state("lava").unwrap()).is_lava_source());
        let air = PALETTE.get(PALETTE.air_runtime_id);
        assert!(air.is_air());
        assert!(!air.is_solid());
        let air_by_hash = PALETTE.hash_to_state.get(&PALETTE.air_hash).expect("air hash");
        assert!(air_by_hash.is_air());
    }
}
