use serde::Deserialize;
use std::collections::HashMap;
use std::env;
use std::fs::{self, File};
use std::io::{BufWriter, Write};
use std::path::PathBuf;

#[derive(Deserialize)]
struct BlockStateEntry {
    name: String,
    #[serde(default)]
    states: HashMap<String, serde_json::Value>,
}

fn classify_mat_3d(raw_name: &str) -> u8 {
    let nm = raw_name.to_ascii_lowercase();
    let nm = nm.strip_prefix("minecraft:").unwrap_or(&nm);
    if nm.is_empty()
        || matches!(
            nm,
            "air"
                | "cave_air"
                | "void_air"
                | "structure_void"
                | "barrier"
                | "light_block"
                | "unknown"
        )
    {
        return 0;
    }
    if nm == "grass_block" || nm == "grass" {
        return 1;
    }
    if matches!(
        nm,
        "farmland" | "podzol" | "mycelium" | "mud" | "muddy_mangrove_roots"
    ) {
        return 3;
    }
    if matches!(
        nm,
        "dirt" | "coarse_dirt" | "rooted_dirt" | "dirt_path" | "grass_path"
    ) {
        return 2;
    }
    if nm.contains("lava") || nm == "fire" || nm == "soul_fire" {
        return 17;
    }
    if nm.contains("water") || nm == "bubble_column" || nm == "kelp" || nm == "seagrass" {
        return 15;
    }
    if nm.contains("glass") || nm.contains("pane") {
        return 14;
    }
    if nm.contains("ice") {
        return 16;
    }
    if matches!(nm, "chest" | "trapped_chest" | "ender_chest" | "barrel")
        || nm.contains("crafting_table")
        || nm.contains("lectern")
        || nm.contains("composter")
    {
        return 18;
    }
    if nm.contains("hopper") || nm == "cauldron" || nm == "anvil" {
        return 19;
    }
    if nm.contains("piston") {
        return 20;
    }
    if matches!(
        nm,
        "observer"
            | "dispenser"
            | "dropper"
            | "crafter"
            | "smoker"
            | "stonecutter"
            | "brewing_stand"
    ) || nm.contains("furnace")
    {
        return 21;
    }
    if nm.contains("redstone")
        || nm.contains("repeater")
        || nm.contains("comparator")
        || nm.contains("rail")
        || nm == "lever"
        || nm == "target"
    {
        return 22;
    }
    if matches!(
        nm,
        "sea_lantern"
            | "glowstone"
            | "shroomlight"
            | "ochre_froglight"
            | "verdant_froglight"
            | "pearlescent_froglight"
            | "end_rod"
            | "beacon"
    ) || nm.contains("lantern")
        || nm.contains("torch")
    {
        return 23;
    }
    if nm.contains("shulker_box")
        || nm.contains("purpur")
        || nm.contains("amethyst")
        || nm.contains("purple_")
        || nm.contains("magenta_")
    {
        return 34;
    }
    if matches!(nm, "obsidian" | "crying_obsidian" | "respawn_anchor") {
        return 29;
    }
    if nm == "bedrock" || nm == "reinforced_deepslate" {
        return 30;
    }
    if matches!(nm, "netherrack" | "crimson_nylium" | "magma" | "nether_wart_block") {
        return 31;
    }
    if nm.contains("nether_brick") {
        return 32;
    }
    if nm.contains("soul_sand") || nm.contains("soul_soil") {
        return 33;
    }
    if nm.contains("diamond_")
        || nm.contains("lapis_")
        || nm.contains("prismarine")
        || nm == "warped_nylium"
        || nm == "warped_wart_block"
    {
        return 26;
    }
    if nm.contains("emerald_")
        || nm == "slime"
        || nm.contains("lime_")
        || nm.contains("green_concrete")
        || nm.contains("green_wool")
    {
        return 27;
    }
    if nm.contains("_ore")
        || nm == "ancient_debris"
        || nm == "raw_iron_block"
        || nm == "raw_gold_block"
    {
        return 28;
    }
    if nm.contains("sugar_cane")
        || nm.contains("reeds")
        || nm.contains("bamboo")
        || nm == "cactus"
        || nm.contains("wheat")
        || nm.contains("carrot")
        || nm.contains("potato")
        || nm.contains("beetroot")
        || nm.contains("melon")
        || nm.contains("vine")
        || nm.contains("fern")
        || nm.contains("tallgrass")
        || nm.contains("short_grass")
        || nm.contains("moss")
        || nm.contains("sapling")
        || nm.contains("azalea")
        || nm.contains("sweet_berry")
    {
        return 13;
    }
    if nm.contains("leaves") {
        return 12;
    }
    if nm.contains("_log")
        || nm.contains("_wood")
        || nm.contains("_stem")
        || nm.contains("_hyphae")
        || nm == "log"
        || nm == "log2"
    {
        return 11;
    }
    if nm.contains("plank")
        || nm.contains("wooden_")
        || nm.contains("oak_")
        || nm.contains("spruce_")
        || nm.contains("birch_")
        || nm.contains("jungle_")
        || nm.contains("acacia_")
        || nm.contains("dark_oak_")
        || nm.contains("mangrove_")
        || nm.contains("cherry_")
        || nm.contains("fence")
        || nm.contains("trapdoor")
        || nm.contains("door")
        || nm.contains("sign")
        || nm.contains("bookshelf")
    {
        return 10;
    }
    if nm.contains("sand") || nm.contains("end_stone") {
        return 8;
    }
    if matches!(nm, "gravel" | "clay" | "tuff") {
        return 9;
    }
    if nm.contains("_slab") {
        return 39;
    }
    if nm.contains("smooth_stone")
        || nm.contains("brick")
        || nm.contains("polished_")
        || nm.contains("chiseled_")
    {
        return 6;
    }
    if nm.contains("cobblestone") || nm.contains("cobbled_") {
        return 5;
    }
    if nm.contains("deepslate") || nm.contains("basalt") || nm.contains("blackstone") {
        return 7;
    }
    if matches!(
        nm,
        "iron_block" | "calcite" | "diorite" | "bone_block" | "iron_bars"
    ) || nm.contains("quartz")
        || nm.contains("snow")
        || nm.contains("white_")
    {
        return 24;
    }
    if matches!(
        nm,
        "gold_block"
            | "hay_block"
            | "sponge"
            | "honey_block"
            | "bee_nest"
            | "beehive"
            | "dandelion"
            | "sunflower"
    ) || nm.contains("yellow_")
        || nm.contains("flower")
    {
        return 25;
    }
    if nm.contains("red_")
        || matches!(nm, "tnt" | "terracotta" | "nether_wart" | "poppy")
        || nm.contains("crimson_")
    {
        return 35;
    }
    if nm.contains("blue_") || nm.contains("cyan_") || nm.contains("light_blue_") {
        return 36;
    }
    if nm.contains("orange_") || nm.contains("copper") || nm.contains("pumpkin") {
        return 37;
    }
    if nm.contains("black_") || nm.contains("gray_") || nm.contains("coal_block") {
        return 38;
    }
    4
}

fn is_non_solid_name(nm: &str) -> bool {
    let nm = nm.strip_prefix("minecraft:").unwrap_or(nm);
    matches!(
        nm,
        "air"
            | "cave_air"
            | "void_air"
            | "structure_void"
            | "water"
            | "flowing_water"
            | "lava"
            | "flowing_lava"
            | "fire"
            | "soul_fire"
            | "tallgrass"
            | "short_grass"
            | "fern"
            | "deadbush"
            | "seagrass"
            | "kelp"
            | "vine"
            | "web"
            | "torch"
            | "soul_torch"
            | "redstone_torch"
            | "lever"
            | "rail"
            | "golden_rail"
            | "detector_rail"
            | "activator_rail"
            | "snow_layer"
            | "redstone_wire"
            | "tripwire"
            | "light_block"
    ) || nm.contains("flower")
        || nm.contains("sapling")
        || nm.contains("button")
        || nm.contains("pressure_plate")
        || nm.contains("carpet")
        || nm.contains("sign")
}

fn fnv1a32(data: &[u8]) -> u32 {
    let mut hash: u32 = 0x811c9dc5;
    for &b in data {
        hash ^= b as u32;
        hash = hash.wrapping_mul(0x01000193);
    }
    hash
}

fn write_lnbt_str(out: &mut Vec<u8>, s: &str) {
    let b = s.as_bytes();
    out.extend_from_slice(&(b.len() as u16).to_le_bytes());
    out.extend_from_slice(b);
}

/// Exact Bedrock canonical little-endian NBT + FNV-1a 32-bit block state hash.
fn compute_block_state_hash(clean_name: &str, states: &HashMap<String, serde_json::Value>) -> u32 {
    if clean_name == "unknown" {
        return (-2i32) as u32;
    }
    let full_name = if clean_name.contains(':') {
        clean_name.to_string()
    } else {
        format!("minecraft:{clean_name}")
    };
    let mut keys: Vec<&String> = states.keys().collect();
    keys.sort();

    let mut buf = Vec::with_capacity(96);
    // Root compound ("")
    buf.push(10); // TAG_Compound
    write_lnbt_str(&mut buf, "");
    // name: TAG_String
    buf.push(8);
    write_lnbt_str(&mut buf, "name");
    write_lnbt_str(&mut buf, &full_name);
    // states: TAG_Compound
    buf.push(10);
    write_lnbt_str(&mut buf, "states");
    for k in keys {
        let raw = &states[k];
        if let (Some(tp), Some(val)) = (raw.get("type").and_then(|x| x.as_str()), raw.get("value")) {
            match tp {
                "byte" => {
                    buf.push(1);
                    write_lnbt_str(&mut buf, k);
                    let b = val.as_i64().unwrap_or(if val.as_bool().unwrap_or(false) { 1 } else { 0 }) as u8;
                    buf.push(b);
                }
                "int" => {
                    buf.push(3);
                    write_lnbt_str(&mut buf, k);
                    buf.extend_from_slice(&(val.as_i64().unwrap_or(0) as i32).to_le_bytes());
                }
                _ => {
                    buf.push(8);
                    write_lnbt_str(&mut buf, k);
                    write_lnbt_str(&mut buf, val.as_str().unwrap_or(""));
                }
            }
        } else if let Some(b) = raw.as_bool() {
            buf.push(1);
            write_lnbt_str(&mut buf, k);
            buf.push(if b { 1 } else { 0 });
        } else if let Some(i) = raw.as_i64() {
            buf.push(3);
            write_lnbt_str(&mut buf, k);
            buf.extend_from_slice(&(i as i32).to_le_bytes());
        } else {
            buf.push(8);
            write_lnbt_str(&mut buf, k);
            write_lnbt_str(&mut buf, raw.as_str().unwrap_or(""));
        }
    }
    buf.push(0); // TAG_End states
    buf.push(0); // TAG_End root
    fnv1a32(&buf)
}

fn main() {
    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());
    let repo_root = manifest_dir.parent().unwrap().parent().unwrap();
    let out_dir = PathBuf::from(env::var("OUT_DIR").unwrap());

    let bs_path = repo_root
        .join("node_modules/minecraft-data/minecraft-data/data/bedrock/1.26.60/blockStates.json");
    println!("cargo:rerun-if-changed={}", bs_path.display());

    // Compact binary format (v2 with FNV-1a 32-bit hash):
    // u32 name_count
    // [u16 len, utf8 bytes] * name_count
    // u32 state_count
    // [u16 name_idx, u8 mat_id, u8 flags, u32 fnv1a_hash] * state_count
    //   flags: bit0=is_air, bit1=is_solid, bit2=is_lava_source, bit3=is_water, bit4=is_lava
    let out_path = out_dir.join("palette_1_26_60.bin");
    let mut w = BufWriter::new(File::create(&out_path).expect("create palette bin"));

    if let Ok(raw) = fs::read_to_string(&bs_path) {
        let entries: Vec<BlockStateEntry> =
            serde_json::from_str(&raw).expect("parse blockStates.json");
        let mut name_to_idx: HashMap<String, u16> = HashMap::new();
        let mut names: Vec<String> = Vec::new();
        let mut packed_states: Vec<(u16, u8, u8, u32)> = Vec::with_capacity(entries.len());

        for e in entries {
            let clean = e
                .name
                .strip_prefix("minecraft:")
                .unwrap_or(&e.name)
                .to_ascii_lowercase();
            let name_idx = if let Some(&idx) = name_to_idx.get(&clean) {
                idx
            } else {
                let idx = names.len() as u16;
                name_to_idx.insert(clean.clone(), idx);
                names.push(clean.clone());
                idx
            };
            let mat_id = classify_mat_3d(&clean);
            let is_air = matches!(
                clean.as_str(),
                "air" | "cave_air" | "void_air" | "structure_void"
            );
            let is_solid = !is_air && !is_non_solid_name(&clean);
            let is_water = clean.contains("water");
            let is_lava = clean == "lava" || clean == "flowing_lava";
            let liquid_depth = e
                .states
                .get("liquid_depth")
                .and_then(|v| v.get("value").and_then(|x| x.as_i64()).or_else(|| v.as_i64()))
                .unwrap_or(0);
            let is_lava_source = clean == "lava" && liquid_depth == 0;
            let state_hash = compute_block_state_hash(&clean, &e.states);

            let mut flags: u8 = 0;
            if is_air {
                flags |= 1 << 0;
            }
            if is_solid {
                flags |= 1 << 1;
            }
            if is_lava_source {
                flags |= 1 << 2;
            }
            if is_water {
                flags |= 1 << 3;
            }
            if is_lava {
                flags |= 1 << 4;
            }
            packed_states.push((name_idx, mat_id, flags, state_hash));
        }

        w.write_all(&(names.len() as u32).to_le_bytes()).unwrap();
        for nm in &names {
            let b = nm.as_bytes();
            w.write_all(&(b.len() as u16).to_le_bytes()).unwrap();
            w.write_all(b).unwrap();
        }
        w.write_all(&(packed_states.len() as u32).to_le_bytes())
            .unwrap();
        for (nidx, mat, fl, shash) in packed_states {
            w.write_all(&nidx.to_le_bytes()).unwrap();
            w.write_all(&[mat, fl]).unwrap();
            w.write_all(&shash.to_le_bytes()).unwrap();
        }
    } else {
        // Fallback minimal palette if node_modules removed in future standalone build
        w.write_all(&1u32.to_le_bytes()).unwrap();
        w.write_all(&3u16.to_le_bytes()).unwrap();
        w.write_all(b"air").unwrap();
        w.write_all(&1u32.to_le_bytes()).unwrap();
        w.write_all(&0u16.to_le_bytes()).unwrap();
        w.write_all(&[0u8, 1u8]).unwrap();
        w.write_all(&0u32.to_le_bytes()).unwrap();
    }
    w.flush().unwrap();
}
