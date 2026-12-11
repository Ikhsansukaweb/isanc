use once_cell::sync::Lazy;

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
    pub air_runtime_id: u32,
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
        let mut air_runtime_id = 0u32;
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
            let info = BlockStateInfo {
                name_idx,
                mat_id,
                flags,
            };
            if air_runtime_id == 0 && info.is_air() {
                if let Some(nm) = names.get(name_idx as usize) {
                    if nm == "air" {
                        air_runtime_id = idx as u32;
                    }
                }
            }
            states.push(info);
        }

        Self {
            names,
            states,
            air_runtime_id,
        }
    }

    #[inline]
    pub fn get(&self, runtime_id: u32) -> BlockStateInfo {
        self.states
            .get(runtime_id as usize)
            .copied()
            .unwrap_or(BlockStateInfo {
                name_idx: 0,
                mat_id: 0,
                flags: 1, // treat out-of-range as air
            })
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
        let air = PALETTE.get(PALETTE.air_runtime_id);
        assert!(air.is_air());
        assert!(!air.is_solid());
    }
}
