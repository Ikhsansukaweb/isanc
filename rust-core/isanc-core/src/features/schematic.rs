use flate2::read::GzDecoder;
use serde::Serialize;
use std::collections::HashMap;
use std::fs;
use std::io::Read;
use std::path::Path;

#[derive(Debug, Clone, Serialize)]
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
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SchematicSnapshot {
    pub file_name: String,
    pub state: String, // "idle" | "ready" | "building" | "paused" | "done"
    pub rotation: i32,
    pub corner_anchor: String,
    pub stats: SchematicStats,
    pub origin: Option<SchematicOrigin>,
    pub supply_chests: Vec<SchematicOrigin>,
}

#[derive(Debug, Clone)]
pub struct SchematicBlock {
    pub x: i32,
    pub y: i32,
    pub z: i32,
    pub name: String,
}

#[derive(Default)]
pub struct SchematicEngine {
    pub file_name: String,
    pub state: String,
    pub rotation: i32,
    pub corner_anchor: String,
    pub origin: Option<SchematicOrigin>,
    pub supply_chests: Vec<SchematicOrigin>,
    pub blocks: Vec<SchematicBlock>,
    pub cursor: usize,
    pub size: (i32, i32, i32),
}

impl SchematicEngine {
    pub fn new() -> Self {
        Self {
            state: "idle".into(),
            corner_anchor: "nw".into(),
            ..Default::default()
        }
    }

    pub fn load_file(&mut self, schematics_dir: &Path, file_name: &str) -> Result<usize, String> {
        let safe_name = Path::new(file_name)
            .file_name()
            .and_then(|s| s.to_str())
            .ok_or_else(|| "Invalid schematic file name".to_string())?;
        let full = schematics_dir.join(safe_name);
        let raw = fs::read(&full).map_err(|e| format!("Read {}: {}", full.display(), e))?;

        // Decompress if Gzipped (magic 1f 8b)
        let bytes = if raw.len() >= 2 && raw[0] == 0x1F && raw[1] == 0x8B {
            let mut dec = GzDecoder::new(&raw[..]);
            let mut out = Vec::new();
            dec.read_to_end(&mut out)
                .map_err(|e| format!("Gzip decode failed: {}", e))?;
            out
        } else {
            raw
        };

        let parsed = parse_schematic_nbt(&bytes)?;
        self.file_name = safe_name.to_string();
        self.size = parsed.size;
        self.blocks = parsed.blocks;
        self.cursor = 0;
        self.state = "ready".into();
        Ok(self.blocks.len())
    }

    pub fn set_rotation(&mut self, rot: i32) {
        self.rotation = ((rot % 360) + 360) % 360;
    }

    pub fn set_origin(&mut self, x: i32, y: i32, z: i32, anchor: Option<String>) {
        self.origin = Some(SchematicOrigin { x, y, z });
        if let Some(a) = anchor {
            self.corner_anchor = a;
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
        if !self.blocks.is_empty() {
            self.state = "building".into();
        }
    }

    pub fn pause(&mut self) {
        if self.state == "building" {
            self.state = "paused".into();
        }
    }

    pub fn stop(&mut self) {
        self.state = if self.blocks.is_empty() {
            "idle".into()
        } else {
            "ready".into()
        };
        self.cursor = 0;
    }

    pub fn next_world_block(&mut self) -> Option<(i32, i32, i32, String)> {
        if self.state != "building" {
            return None;
        }
        let org = self.origin.as_ref()?;
        if self.cursor >= self.blocks.len() {
            self.state = "done".into();
            return None;
        }
        let b = &self.blocks[self.cursor];
        self.cursor += 1;
        let (rx, rz) = match self.rotation {
            90 => (-b.z, b.x),
            180 => (-b.x, -b.z),
            270 => (b.z, -b.x),
            _ => (b.x, b.z),
        };
        Some((org.x + rx, org.y + b.y, org.z + rz, b.name.clone()))
    }

    pub fn snapshot(&self) -> SchematicSnapshot {
        SchematicSnapshot {
            file_name: self.file_name.clone(),
            state: self.state.clone(),
            rotation: self.rotation,
            corner_anchor: self.corner_anchor.clone(),
            stats: SchematicStats {
                total_blocks: self.blocks.len() as i32,
                built_blocks: self.cursor.min(self.blocks.len()) as i32,
            },
            origin: self.origin.clone(),
            supply_chests: self.supply_chests.clone(),
        }
    }
}

struct ParsedSchematic {
    size: (i32, i32, i32),
    blocks: Vec<SchematicBlock>,
}

// Minimal big-endian NBT parser supporting .litematic and Sponge .schem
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
        if let Nbt::Compound(m) = self {
            Some(m)
        } else {
            None
        }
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
        if let Nbt::String(s) = self {
            Some(s.as_str())
        } else {
            None
        }
    }
}

struct NbtCur<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> NbtCur<'a> {
    fn u8(&mut self) -> Result<u8, String> {
        if self.pos >= self.data.len() {
            return Err("NBT EOF".into());
        }
        let v = self.data[self.pos];
        self.pos += 1;
        Ok(v)
    }
    fn i16(&mut self) -> Result<i16, String> {
        if self.pos + 2 > self.data.len() {
            return Err("NBT EOF".into());
        }
        let v = i16::from_be_bytes([self.data[self.pos], self.data[self.pos + 1]]);
        self.pos += 2;
        Ok(v)
    }
    fn i32(&mut self) -> Result<i32, String> {
        if self.pos + 4 > self.data.len() {
            return Err("NBT EOF".into());
        }
        let v = i32::from_be_bytes([
            self.data[self.pos],
            self.data[self.pos + 1],
            self.data[self.pos + 2],
            self.data[self.pos + 3],
        ]);
        self.pos += 4;
        Ok(v)
    }
    fn i64(&mut self) -> Result<i64, String> {
        if self.pos + 8 > self.data.len() {
            return Err("NBT EOF".into());
        }
        let mut b = [0u8; 8];
        b.copy_from_slice(&self.data[self.pos..self.pos + 8]);
        self.pos += 8;
        Ok(i64::from_be_bytes(b))
    }
    fn string(&mut self) -> Result<String, String> {
        let len = self.i16()? as u16 as usize;
        if self.pos + len > self.data.len() {
            return Err("NBT string EOF".into());
        }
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
                if self.pos + n > self.data.len() {
                    return Err("NBT byte array EOF".into());
                }
                let v = self.data[self.pos..self.pos + n].to_vec();
                self.pos += n;
                Ok(Nbt::ByteArray(v))
            }
            8 => Ok(Nbt::String(self.string()?)),
            9 => {
                let elem_tag = self.u8()?;
                let n = self.i32()?.max(0) as usize;
                let mut list = Vec::with_capacity(n.min(4096));
                for _ in 0..n {
                    list.push(self.payload(elem_tag)?);
                }
                Ok(Nbt::List(list))
            }
            10 => {
                let mut map = HashMap::new();
                loop {
                    let t = self.u8()?;
                    if t == 0 {
                        break;
                    }
                    let nm = self.string()?;
                    let val = self.payload(t)?;
                    map.insert(nm, val);
                }
                Ok(Nbt::Compound(map))
            }
            11 => {
                let n = self.i32()?.max(0) as usize;
                let mut v = Vec::with_capacity(n.min(4096));
                for _ in 0..n {
                    v.push(self.i32()?);
                }
                Ok(Nbt::IntArray(v))
            }
            12 => {
                let n = self.i32()?.max(0) as usize;
                let mut v = Vec::with_capacity(n.min(4096));
                for _ in 0..n {
                    v.push(self.i64()?);
                }
                Ok(Nbt::LongArray(v))
            }
            _ => Err(format!("Unknown NBT tag {}", tag)),
        }
    }
}

fn parse_schematic_nbt(bytes: &[u8]) -> Result<ParsedSchematic, String> {
    let mut cur = NbtCur {
        data: bytes,
        pos: 0,
    };
    let root_tag = cur.u8()?;
    if root_tag != 10 {
        return Err("Schematic root is not NBT Compound".into());
    }
    let _root_name = cur.string()?;
    let root = cur.payload(10)?;
    let map = root.as_compound().ok_or("Invalid root compound")?;

    // Litematica format: Regions -> <name> -> { Size, BlockStatePalette, BlockStates }
    if let Some(Nbt::Compound(regions)) = map.get("Regions") {
        let mut blocks = Vec::new();
        let mut max_size = (0, 0, 0);
        for reg in regions.values() {
            let Some(rm) = reg.as_compound() else { continue };
            let sz = rm.get("Size").and_then(|v| v.as_compound());
            let (sx, sy, szz) = sz
                .map(|m| {
                    (
                        m.get("x").and_then(|v| v.as_i32()).unwrap_or(0).abs(),
                        m.get("y").and_then(|v| v.as_i32()).unwrap_or(0).abs(),
                        m.get("z").and_then(|v| v.as_i32()).unwrap_or(0).abs(),
                    )
                })
                .unwrap_or((0, 0, 0));
            max_size = (max_size.0.max(sx), max_size.1.max(sy), max_size.2.max(szz));
            let palette: Vec<String> = match rm.get("BlockStatePalette") {
                Some(Nbt::List(l)) => l
                    .iter()
                    .map(|e| {
                        e.as_compound()
                            .and_then(|c| c.get("Name"))
                            .and_then(|s| s.as_str())
                            .unwrap_or("minecraft:air")
                            .strip_prefix("minecraft:")
                            .unwrap_or("air")
                            .to_string()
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
                let name = palette.get(pid).map(|s| s.as_str()).unwrap_or("air");
                if name == "air" || name == "cave_air" || name == "void_air" {
                    continue;
                }
                let y = (idx as i32) / (sx * szz);
                let rem = (idx as i32) % (sx * szz);
                let z = rem / sx;
                let x = rem % sx;
                blocks.push(SchematicBlock {
                    x,
                    y,
                    z,
                    name: name.to_string(),
                });
            }
        }
        return Ok(ParsedSchematic {
            size: max_size,
            blocks,
        });
    }

    // Sponge .schem format: Width, Height, Length, Palette, BlockData
    let w = map.get("Width").and_then(|v| v.as_i32()).unwrap_or(0);
    let h = map.get("Height").and_then(|v| v.as_i32()).unwrap_or(0);
    let l = map.get("Length").and_then(|v| v.as_i32()).unwrap_or(0);
    let mut rev_pal: HashMap<i32, String> = HashMap::new();
    if let Some(Nbt::Compound(pal)) = map.get("Palette") {
        for (k, v) in pal {
            if let Some(id) = v.as_i32() {
                let clean = k
                    .split('[')
                    .next()
                    .unwrap_or(k)
                    .strip_prefix("minecraft:")
                    .unwrap_or(k)
                    .to_string();
                rev_pal.insert(id, clean);
            }
        }
    }
    let mut blocks = Vec::new();
    if let Some(Nbt::ByteArray(bdata)) = map.get("BlockData") {
        let mut idx = 0usize;
        let mut p = 0usize;
        let total = (w * h * l).max(0) as usize;
        while p < bdata.len() && idx < total {
            let mut val = 0i32;
            let mut shift = 0;
            loop {
                if p >= bdata.len() {
                    break;
                }
                let b = bdata[p];
                p += 1;
                val |= ((b & 0x7F) as i32) << shift;
                if (b & 0x80) == 0 {
                    break;
                }
                shift += 7;
            }
            if let Some(nm) = rev_pal.get(&val) {
                if nm != "air" && nm != "cave_air" && nm != "void_air" {
                    let y = (idx as i32) / (w * l).max(1);
                    let rem = (idx as i32) % (w * l).max(1);
                    let z = rem / w.max(1);
                    let x = rem % w.max(1);
                    blocks.push(SchematicBlock {
                        x,
                        y,
                        z,
                        name: nm.clone(),
                    });
                }
            }
            idx += 1;
        }
    }
    Ok(ParsedSchematic {
        size: (w, h, l),
        blocks,
    })
}
