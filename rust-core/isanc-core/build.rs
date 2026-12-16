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

/// Complete 64-material 3D/2D world map classification (IDs 0..63 matching `world_renderer_3d.cpp` 8x16 atlas).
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
        || nm.starts_with("light_block_")
    {
        return 0;
    }

    // 1: Grass Block
    if nm == "grass_block" || nm == "grass" {
        return 1;
    }
    // 3: Farmland / Podzol / Mycelium / Mud
    if matches!(
        nm,
        "farmland" | "podzol" | "mycelium" | "mud" | "muddy_mangrove_roots" | "packed_mud"
    ) || nm.contains("mud_brick")
    {
        return 3;
    }
    // 2: Dirt / Path
    if matches!(
        nm,
        "dirt" | "coarse_dirt" | "rooted_dirt" | "dirt_path" | "grass_path"
    ) {
        return 2;
    }
    // 17: Lava / Fire
    if nm.contains("lava") || nm == "fire" || nm == "soul_fire" || nm == "campfire" || nm == "soul_campfire" {
        return 17;
    }
    // 15: Water / Aquatic
    if nm.contains("water") || nm == "bubble_column" || nm == "kelp" || nm == "seagrass" || nm == "sea_pickle" {
        return 15;
    }
    // 14: Glass / Panes
    if nm.contains("glass") || nm.contains("pane") {
        return 14;
    }
    // 16: Ice
    if nm.contains("ice") {
        return 16;
    }
    // 18: Chest / Barrel / Storage / Workstations
    if matches!(
        nm,
        "chest"
            | "trapped_chest"
            | "ender_chest"
            | "barrel"
            | "cartography_table"
            | "fletching_table"
            | "loom"
            | "smithing_table"
            | "beehive"
            | "bee_nest"
            | "jukebox"
            | "noteblock"
            | "note_block"
    ) || nm.contains("crafting_table")
        || nm.contains("lectern")
        || nm.contains("composter")
        || nm.contains("bookshelf")
    {
        return 18;
    }
    // 19: Hopper / Cauldron / Anvil / Metal fixtures
    if nm.contains("hopper")
        || nm.contains("cauldron")
        || nm.contains("anvil")
        || nm == "grindstone"
        || nm == "bell"
        || nm == "chain"
        || nm == "iron_bars"
        || nm == "heavy_core"
        || nm == "lodestone"
    {
        return 19;
    }
    // 20: Piston
    if nm.contains("piston") {
        return 20;
    }
    // 21: Observer / Dispenser / Dropper / Furnace / Crafter
    if matches!(
        nm,
        "observer"
            | "dispenser"
            | "dropper"
            | "crafter"
            | "smoker"
            | "blast_furnace"
            | "stonecutter"
            | "brewing_stand"
            | "enchanting_table"
            | "mob_spawner"
            | "trial_spawner"
            | "vault"
    ) || nm.contains("furnace")
    {
        return 21;
    }
    // 22: Redstone / Rails / Mechanisms
    if nm.contains("redstone")
        || nm.contains("repeater")
        || nm.contains("comparator")
        || nm.contains("rail")
        || nm == "lever"
        || nm == "target"
        || nm == "daylight_detector"
        || nm == "daylight_detector_inverted"
        || nm == "tripwire_hook"
        || nm == "calibrated_sculk_sensor"
    {
        return 22;
    }
    // 23: Light Sources (Lantern / Torch / Glowstone / Froglight / Beacon / End Rod)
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
            | "conduit"
            | "jack_o_lantern"
            | "lit_pumpkin"
            | "glow_lichen"
    ) || nm.contains("lantern")
        || nm.contains("torch")
        || nm.contains("candle")
        || nm.contains("copper_bulb")
    {
        return 23;
    }
    // 47: Sculk / Deep Dark
    if nm.contains("sculk") {
        return 47;
    }
    // 48: Amethyst / Purpur / Geode
    if nm.contains("amethyst") || nm.contains("purpur") {
        return 48;
    }
    // 34: Shulker / Purple / Magenta
    if nm.contains("shulker_box") || nm.contains("purple_") || nm.contains("magenta_") {
        return 34;
    }
    // 29: Obsidian / Crying Obsidian / Respawn Anchor / End Portal
    if matches!(
        nm,
        "obsidian" | "crying_obsidian" | "respawn_anchor" | "end_portal" | "end_gateway" | "portal"
    ) {
        return 29;
    }
    // 30: Bedrock / Reinforced Deepslate / Netherite
    if matches!(nm, "bedrock" | "reinforced_deepslate" | "netherite_block") {
        return 30;
    }
    // 49: Magma / Crimson / Nether Wart
    if matches!(nm, "magma" | "crimson_nylium" | "nether_wart_block" | "nether_wart") {
        return 49;
    }
    // 31: Netherrack
    if nm == "netherrack" {
        return 31;
    }
    // 32: Nether Bricks
    if nm.contains("nether_brick") {
        return 32;
    }
    // 33: Soul Sand / Soul Soil
    if nm.contains("soul_sand") || nm.contains("soul_soil") {
        return 33;
    }
    // 50: Warped / Prismarine / Oxidized Copper
    if nm.contains("warped_")
        || nm.contains("prismarine")
        || nm.contains("oxidized_copper")
        || nm.contains("weathered_copper")
        || nm.contains("cyan_")
    {
        return 50;
    }
    // 26: Diamond / Lapis
    if nm.contains("diamond_") || nm.contains("lapis_") {
        return 26;
    }
    // 27: Emerald / Slime / Lime / Green
    if nm.contains("emerald_")
        || nm == "slime"
        || nm == "slime_block"
        || nm.contains("lime_")
        || nm.contains("green_")
    {
        return 27;
    }
    // 28: Ores & Raw Blocks
    if nm.contains("_ore")
        || nm == "ancient_debris"
        || nm == "raw_iron_block"
        || nm == "raw_gold_block"
        || nm == "raw_copper_block"
    {
        return 28;
    }
    // 51: Cherry / Pink / Coral
    if nm.contains("cherry_") || nm.contains("pink_") || nm.contains("coral") || nm == "spore_blossom" {
        return 51;
    }
    // 52: Bamboo / Moss / Azalea / Cactus
    if nm.contains("bamboo") || nm.contains("moss") || nm.contains("azalea") || nm == "cactus" || nm == "melon_block" || nm == "melon" {
        return 52;
    }
    // 13: Crops / Sugarcane / Grass / Ferns / Bushes / Vines / Roots
    if nm.contains("sugar_cane")
        || nm.contains("reeds")
        || nm.contains("wheat")
        || nm.contains("carrot")
        || nm.contains("potato")
        || nm.contains("beetroot")
        || nm.contains("vine")
        || nm.contains("fern")
        || nm.contains("tallgrass")
        || nm.contains("tall_grass")
        || nm.contains("short_grass")
        || nm.contains("short_dry_grass")
        || nm.contains("tall_dry_grass")
        || nm.contains("seagrass")
        || nm.contains("kelp")
        || nm.contains("sapling")
        || nm.contains("sweet_berry")
        || nm.contains("dripleaf")
        || nm.contains("lily_pad")
        || nm.contains("waterlily")
        || nm == "deadbush"
        || nm == "bush"
        || nm == "firefly_bush"
        || nm == "leaf_litter"
        || nm == "hanging_roots"
        || nm == "glow_lichen"
        || nm == "pale_hanging_moss"
        || nm == "nether_sprouts"
        || nm == "crimson_roots"
        || nm == "warped_roots"
        || nm == "pitcher_crop"
        || nm == "torchflower_crop"
        || nm == "melon_stem"
        || nm == "pumpkin_stem"
    {
        return 13;
    }
    // 12: Leaves
    if nm.contains("leaves") {
        return 12;
    }
    // 53: Spruce / Dark Oak / Mangrove Dark Wood
    if (nm.contains("spruce_") || nm.contains("dark_oak_") || nm.contains("mangrove_"))
        && (nm.contains("plank") || nm.contains("stair") || nm.contains("slab") || nm.contains("fence") || nm.contains("door") || nm.contains("trapdoor") || nm.contains("sign"))
    {
        return 53;
    }
    // 54: Birch / Pale Oak Light Wood
    if (nm.contains("birch_") || nm.contains("pale_oak_"))
        && (nm.contains("plank") || nm.contains("stair") || nm.contains("slab") || nm.contains("fence") || nm.contains("door") || nm.contains("trapdoor") || nm.contains("sign"))
    {
        return 54;
    }
    // 11: Logs / Stems / Hyphae / Wood Bark
    if nm.contains("_log")
        || nm.contains("_wood")
        || nm.contains("_stem")
        || nm.contains("_hyphae")
        || nm == "log"
        || nm == "log2"
        || nm == "wood"
        || nm == "mangrove_roots"
    {
        return 11;
    }
    // 55: Stairs (wood or stone stairs clearly visible!)
    if nm.contains("_stairs") {
        if nm.contains("deepslate") || nm.contains("blackstone") || nm.contains("basalt") {
            return 7;
        }
        if nm.contains("sandstone") || nm.contains("quartz") || nm.contains("end_stone") {
            return 8;
        }
        if nm.contains("nether_brick") {
            return 32;
        }
        if nm.contains("copper") || nm.contains("red_sandstone") || nm.contains("brick") {
            return 56;
        }
        return 55;
    }
    // 57: Fences / Gates / Walls / Ladders / Scaffolding
    if nm.contains("fence")
        || nm.contains("_wall")
        || nm == "ladder"
        || nm == "scaffolding"
    {
        return 57;
    }
    // 58: Doors / Trapdoors / Beds / Banners / Signs
    if nm.contains("door") || nm.contains("bed") || nm.contains("banner") || nm.contains("sign") {
        return 58;
    }
    // 59: Carpets / Snow / Cobweb
    if nm.contains("carpet") || nm == "snow_layer" || nm == "web" || nm == "cobweb" {
        return 59;
    }
    // 10: Wood Planks & Misc Wood
    if nm.contains("plank")
        || nm.contains("wooden_")
        || nm.contains("oak_")
        || nm.contains("spruce_")
        || nm.contains("birch_")
        || nm.contains("jungle_")
        || nm.contains("acacia_")
        || nm.contains("dark_oak_")
        || nm.contains("mangrove_")
        || nm.contains("crimson_")
    {
        return 10;
    }
    // 39: Slabs
    if nm.contains("_slab") {
        return 39;
    }
    // 56: Bricks / Clay Bricks / Terracotta
    if nm == "brick_block" || nm == "bricks" || nm.contains("brick_wall") || nm == "terracotta" || nm == "hardened_clay" {
        return 56;
    }
    // 6: Stone Bricks / Smooth Stone / Polished / Chiseled
    if nm.contains("smooth_stone")
        || nm.contains("brick")
        || nm.contains("polished_")
        || nm.contains("chiseled_")
    {
        return 6;
    }
    // 5: Cobblestone / Mossy Cobble
    if nm.contains("cobblestone") || nm.contains("cobbled_") {
        return 5;
    }
    // 7: Deepslate / Basalt / Blackstone
    if nm.contains("deepslate") || nm.contains("basalt") || nm.contains("blackstone") {
        return 7;
    }
    // 60: End Stone / Bone / Sandstone
    if nm.contains("end_stone") || nm.contains("sandstone") || nm == "bone_block" {
        return 60;
    }
    // 8: Sand / Red Sand
    if nm.contains("sand") {
        return 8;
    }
    // 9: Gravel / Clay / Tuff / Andesite / Dripstone
    if matches!(nm, "gravel" | "clay" | "tuff" | "andesite" | "dripstone_block" | "pointed_dripstone")
        || nm.contains("tuff")
        || nm.contains("light_gray_")
        || nm.contains("silver_")
    {
        return 9;
    }
    // 61: Brown / Granite / Mushroom / Podzol-brown blocks
    if nm.contains("brown_") || nm.contains("granite") || nm.contains("mushroom") || nm == "soul_lantern" {
        return 61;
    }
    // 24: Iron / Quartz / Calcite / Diorite / Snow / White
    if matches!(
        nm,
        "iron_block" | "calcite" | "diorite" | "powder_snow" | "snow" | "cake"
    ) || nm.contains("quartz")
        || nm.contains("snow")
        || nm.contains("white_")
    {
        return 24;
    }
    // 25: Gold / Yellow / Honey / Sponge / Hay / Flowers
    if matches!(
        nm,
        "gold_block"
            | "hay_block"
            | "sponge"
            | "wet_sponge"
            | "honey_block"
            | "honeycomb_block"
            | "dandelion"
            | "sunflower"
            | "ochre"
    ) || nm.contains("yellow_")
        || nm.contains("flower")
        || nm.contains("tulip")
        || nm.contains("orchid")
        || nm.contains("allium")
        || nm.contains("poppy")
        || nm.contains("bluet")
        || nm.contains("daisy")
        || nm.contains("lily_of_the_valley")
        || nm.contains("cornflower")
        || nm.contains("rose")
        || nm.contains("peony")
        || nm.contains("lilac")
    {
        return 25;
    }
    // 35: Red Concrete / Wool / TNT / Red blocks
    if nm.contains("red_") || nm == "tnt" {
        return 35;
    }
    // 36: Blue / Light Blue Concrete / Wool
    if nm.contains("blue_") || nm.contains("light_blue_") {
        return 36;
    }
    // 37: Orange / Copper / Pumpkin / Resin
    if nm.contains("orange_") || nm.contains("copper") || nm.contains("pumpkin") || nm.contains("resin") {
        return 37;
    }
    // 38: Black / Gray / Coal
    if nm.contains("black_") || nm.contains("gray_") || nm.contains("coal_block") || nm == "tinted_glass" {
        return 38;
    }
    // 62: End Portal Frame / Command / Misc special
    if nm.contains("end_portal_frame") || nm.contains("command_block") || nm.contains("structure_block") {
        return 62;
    }
    // 4: Stone / Default fallback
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
            | "tall_grass"
            | "short_grass"
            | "short_dry_grass"
            | "tall_dry_grass"
            | "double_plant"
            | "fern"
            | "large_fern"
            | "deadbush"
            | "bush"
            | "firefly_bush"
            | "rose_bush"
            | "wildflowers"
            | "pink_petals"
            | "leaf_litter"
            | "seagrass"
            | "kelp"
            | "vine"
            | "cave_vines"
            | "cave_vines_body_with_berries"
            | "cave_vines_head_with_berries"
            | "twisting_vines"
            | "weeping_vines"
            | "glow_lichen"
            | "hanging_roots"
            | "pale_hanging_moss"
            | "small_dripleaf_block"
            | "spore_blossom"
            | "crimson_roots"
            | "warped_roots"
            | "crimson_fungus"
            | "warped_fungus"
            | "nether_sprouts"
            | "sculk_vein"
            | "resin_clump"
            | "frog_spawn"
            | "sea_pickle"
            | "web"
            | "cobweb"
            | "torch"
            | "soul_torch"
            | "copper_torch"
            | "underwater_torch"
            | "redstone_torch"
            | "unlit_redstone_torch"
            | "lever"
            | "rail"
            | "golden_rail"
            | "detector_rail"
            | "activator_rail"
            | "redstone_wire"
            | "tripwire"
            | "trip_wire"
            | "tripwire_hook"
            | "light_block"
            | "ladder"
            | "scaffolding"
            | "sugar_cane"
            | "reeds"
            | "wheat"
            | "carrots"
            | "potatoes"
            | "beetroot"
            | "nether_wart"
            | "sweet_berry_bush"
            | "melon_stem"
            | "pumpkin_stem"
            | "bamboo_sapling"
            | "pitcher_plant"
            | "pitcher_crop"
            | "torchflower"
            | "torchflower_crop"
            | "sunflower"
            | "cornflower"
            | "lily_of_the_valley"
            | "wither_rose"
            | "oxeye_daisy"
            | "azure_bluet"
            | "blue_orchid"
            | "golden_dandelion"
            | "cactus_flower"
            | "closed_eyeblossom"
            | "open_eyeblossom"
            | "red_flower"
            | "yellow_flower"
            | "frame"
            | "glow_frame"
            | "small_amethyst_bud"
            | "medium_amethyst_bud"
            | "large_amethyst_bud"
            | "unpowered_repeater"
            | "powered_repeater"
            | "unpowered_comparator"
            | "powered_comparator"
            | "powder_snow"
            | "portal"
            | "end_portal"
            | "end_gateway"
            | "bubble_column"
    ) || nm.starts_with("light_block_")
        || nm.starts_with("colored_torch_")
        || nm.contains("torch")
        || nm.contains("rail")
        || nm.contains("vines")
        || nm.contains("flower")
        || nm.contains("tulip")
        || nm.contains("orchid")
        || nm.contains("daisy")
        || nm.contains("poppy")
        || nm.contains("dandelion")
        || nm.contains("allium")
        || nm.contains("bluet")
        || nm.contains("peony")
        || nm.contains("lilac")
        || nm.contains("rose")
        || nm.contains("eyeblossom")
        || nm.contains("sapling")
        || nm.contains("button")
        || nm.contains("pressure_plate")
        || nm.contains("carpet")
        || nm.contains("sign")
        || nm.contains("banner")
        || (nm.contains("coral") && !nm.contains("_block"))
        || (nm.contains("mushroom") && !nm.contains("block") && !nm.contains("stem"))
}

/// Blocks that are solid obstacles horizontally (or hazards/thin props) that a player CANNOT jump onto
/// in vanilla Minecraft (e.g. 1.5-block fences/walls/gates, thin panes/bars/chains/rods, cactus, doors).
fn is_unclimbable_name(nm: &str) -> bool {
    let nm = nm.strip_prefix("minecraft:").unwrap_or(nm);
    nm.contains("fence")
        || nm.ends_with("_wall")
        || nm.contains("_bars")
        || nm.contains("glass_pane")
        || nm.ends_with("_door")
        || nm == "wooden_door"
        || nm == "iron_door"
        || nm == "cactus"
        || nm == "bamboo"
        || (nm.contains("chain") && !nm.contains("command_block"))
        || nm.contains("lantern")
        || nm.contains("candle")
        || nm == "end_rod"
        || nm.contains("lightning_rod")
        || nm == "flower_pot"
        || nm == "amethyst_cluster"
        || nm.contains("pointed_dripstone")
        || nm == "sweet_berry_bush"
        || nm == "campfire"
        || nm == "soul_campfire"
}

/// Non-occluding blocks (transparent or partial-cube geometry) MUST NOT hide adjacent solid faces on the 3D map.
fn is_non_occluding_name(nm: &str) -> bool {
    let nm = nm.strip_prefix("minecraft:").unwrap_or(nm);
    is_non_solid_name(nm)
        || nm.contains("glass")
        || nm.contains("pane")
        || nm.contains("leaves")
        || nm.contains("slab")
        || nm.contains("stairs")
        || nm.contains("fence")
        || nm.contains("_wall")
        || nm.contains("door")
        || nm.contains("trapdoor")
        || nm.contains("chest")
        || nm.contains("hopper")
        || nm.contains("anvil")
        || nm.contains("cauldron")
        || nm.contains("bed")
        || nm.contains("lantern")
        || nm.contains("candle")
        || nm.contains("repeater")
        || nm.contains("comparator")
        || nm.contains("ice")
        || nm.contains("piston")
        || nm.contains("cactus")
        || nm.contains("bamboo")
        || nm.contains("amethyst_cluster")
        || nm.contains("amethyst_bud")
        || nm.contains("dripstone")
        || nm.contains("campfire")
        || nm.contains("head")
        || nm.contains("skull")
        || nm.contains("pot")
        || nm.contains("shulker")
        || nm.contains("chain")
        || nm.contains("bars")
        || matches!(
            nm,
            "farmland"
                | "dirt_path"
                | "grass_path"
                | "soul_sand"
                | "honey_block"
                | "slime"
                | "slime_block"
                | "enchanting_table"
                | "brewing_stand"
                | "lectern"
                | "stonecutter"
                | "grindstone"
                | "bell"
                | "daylight_detector"
                | "daylight_detector_inverted"
                | "end_rod"
                | "lightning_rod"
                | "beacon"
                | "mob_spawner"
                | "trial_spawner"
                | "conduit"
                | "composter"
                | "lily_pad"
                | "waterlily"
                | "cake"
                | "chorus_plant"
                | "chorus_flower"
                | "dragon_egg"
                | "end_portal_frame"
                | "sculk_sensor"
                | "calibrated_sculk_sensor"
                | "sculk_shrieker"
                | "decorated_pot"
                | "heavy_core"
        )
}

/// Walkable low-profile blocks (< 0.5625 height or recessed floor surface) that must NOT snag horizontal feet collision.
fn is_low_collision_name(nm: &str) -> bool {
    let nm = nm.strip_prefix("minecraft:").unwrap_or(nm);
    nm.contains("slab")
        || nm.contains("carpet")
        || nm.contains("trapdoor")
        || nm.contains("repeater")
        || nm.contains("comparator")
        || nm.contains("bed")
        || matches!(
            nm,
            "farmland"
                | "dirt_path"
                | "grass_path"
                | "soul_sand"
                | "snow_layer"
                | "daylight_detector"
                | "daylight_detector_inverted"
                | "lily_pad"
                | "waterlily"
                | "enchanting_table"
                | "stonecutter"
                | "end_portal_frame"
                | "sculk_sensor"
                | "calibrated_sculk_sensor"
                | "campfire"
                | "soul_campfire"
        )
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
    buf.push(10); // TAG_Compound
    write_lnbt_str(&mut buf, "");
    buf.push(8);
    write_lnbt_str(&mut buf, "name");
    write_lnbt_str(&mut buf, &full_name);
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

    // Compact binary format (v3 with 64 mats + non_occluding + low_collision flags):
    // u32 name_count
    // [u16 len, utf8 bytes] * name_count
    // u32 state_count
    // [u16 name_idx, u8 mat_id, u8 flags, u32 fnv1a_hash] * state_count
    //   flags: bit0=is_air, bit1=is_solid, bit2=is_lava_source, bit3=is_water,
    //          bit4=is_lava, bit5=is_non_occluding, bit6=is_low_collision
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
            let open_bit = e
                .states
                .get("open_bit")
                .and_then(|v| v.get("value").and_then(|x| x.as_i64()).or_else(|| v.as_i64()))
                .unwrap_or(0);
            let is_open_passage = open_bit != 0
                && (clean.contains("fence_gate")
                    || clean.ends_with("_door")
                    || clean == "wooden_door"
                    || clean == "iron_door");
            let snow_h = e
                .states
                .get("height")
                .and_then(|v| v.get("value").and_then(|x| x.as_i64()).or_else(|| v.as_i64()))
                .unwrap_or(0);
            let is_thin_snow = clean == "snow_layer" && snow_h <= 1;
            let is_solid = !is_air && !is_open_passage && !is_thin_snow && !is_non_solid_name(&clean);
            let is_water = clean.contains("water");
            let is_lava = clean == "lava" || clean == "flowing_lava";
            let liquid_depth = e
                .states
                .get("liquid_depth")
                .and_then(|v| v.get("value").and_then(|x| x.as_i64()).or_else(|| v.as_i64()))
                .unwrap_or(0);
            let is_lava_source = clean == "lava" && liquid_depth == 0;
            let is_non_occluding = is_air || is_non_occluding_name(&clean);
            let is_low_collision = (clean == "snow_layer" && snow_h >= 2 && snow_h <= 3)
                || (clean != "snow_layer" && is_low_collision_name(&clean));
            let is_unclimbable = is_solid && is_unclimbable_name(&clean);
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
            if is_non_occluding {
                flags |= 1 << 5;
            }
            if is_low_collision {
                flags |= 1 << 6;
            }
            if is_unclimbable {
                flags |= 1 << 7;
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
        w.write_all(&1u32.to_le_bytes()).unwrap();
        w.write_all(&3u16.to_le_bytes()).unwrap();
        w.write_all(b"air").unwrap();
        w.write_all(&1u32.to_le_bytes()).unwrap();
        w.write_all(&0u16.to_le_bytes()).unwrap();
        w.write_all(&[0u8, (1u8 << 0) | (1u8 << 5)]).unwrap();
        w.write_all(&0u32.to_le_bytes()).unwrap();
    }
    w.flush().unwrap();
}
