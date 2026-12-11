use once_cell::sync::Lazy;
use std::collections::{HashMap, HashSet};

static PALETTE_BYTES: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/palette_1_26_60.bin"));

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
        BlockStateInfo {
            name_idx: 0,
            mat_id: 0,
            flags: 1,
        }
    }

    #[inline]
    pub fn name(&self, runtime_id: u32) -> &str {
        let info = self.get(runtime_id);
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
            let info = BlockStateInfo {
                name_idx: custom_idx,
                mat_id: 4, // neutral stone-like fallback for custom server blocks
                flags: 1 << 1, // solid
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
        if self.use_hashes {
            if let Some(&st) = PALETTE.hash_to_state.get(&runtime_id) {
                return st;
            }
            return BlockStateInfo {
                name_idx: 0,
                mat_id: 0,
                flags: 1,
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
        let info = self.get(runtime_id);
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

/// Non-occluding materials (transparent / partial geometry) must NOT hide adjacent full cubes
/// so the 3D map never has see-through holes behind slabs, chests, glass, water, lava, crops, etc.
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
        | 22 // redstone / rail / lever
        | 23 // torch / lantern
        | 39 // slabs
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn palette_loads_non_empty() {
        assert!(!PALETTE.names.is_empty());
        assert!(!PALETTE.states.is_empty());
        assert!(!PALETTE.hash_to_state.is_empty());
        let air = PALETTE.get(PALETTE.air_runtime_id);
        assert!(air.is_air());
        assert!(!air.is_solid());
        let air_by_hash = PALETTE.hash_to_state.get(&PALETTE.air_hash).expect("air hash");
        assert!(air_by_hash.is_air());
    }
}
