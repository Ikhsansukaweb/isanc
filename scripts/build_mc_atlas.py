#!/usr/bin/env python3
"""
Download authentic 16x16 Minecraft 1.21.4 block textures from PrismarineJS/minecraft-assets
and pack them into a crisp 256x256 (16x16 grid of 16x16 RGBA tiles) PNG atlas for ISANC 3D Worldview.
"""
import io
import os
import sys
import urllib.request
from concurrent.futures import ThreadPoolExecutor, as_completed
from PIL import Image

BASE_URL = "https://raw.githubusercontent.com/PrismarineJS/minecraft-assets/master/data/1.21.4"
ATLAS_COLS = 16
ATLAS_ROWS = 16
TILE_PX = 16
OUT_PATH = os.path.join(
    os.path.dirname(os.path.dirname(os.path.abspath(__file__))),
    "native-ui", "assets", "textures", "blocks_atlas.png"
)

def fetch_png(rel_path: str) -> Image.Image:
    url = f"{BASE_URL}/{rel_path}"
    req = urllib.request.Request(url, headers={"User-Agent": "isanc-atlas-builder/1.0"})
    with urllib.request.urlopen(req, timeout=15) as resp:
        data = resp.read()
    img = Image.open(io.BytesIO(data)).convert("RGBA")
    # Crop first 16x16 frame for vertical animation strips (water, lava, magma, sea_lantern, sculk)
    if img.width >= TILE_PX and img.height >= TILE_PX and img.height != img.width and rel_path.startswith("blocks/"):
        img = img.crop((0, 0, img.width, img.width))
    if img.size != (TILE_PX, TILE_PX) and rel_path.startswith("blocks/"):
        img = img.resize((TILE_PX, TILE_PX), Image.NEAREST)
    return img

def tint_rgba(img: Image.Image, rgb: tuple[int, int, int], alpha_override: int | None = None) -> Image.Image:
    tr, tg, tb = rgb
    px = img.load()
    out = Image.new("RGBA", img.size)
    opx = out.load()
    for y in range(img.height):
        for x in range(img.width):
            r, g, b, a = px[x, y]
            nr = (r * tr) // 255
            ng = (g * tg) // 255
            nb = (b * tb) // 255
            na = alpha_override if (alpha_override is not None and a > 0) else a
            opx[x, y] = (nr, ng, nb, na)
    return out

def set_opaque_bg(img: Image.Image, bg_rgb: tuple[int, int, int]) -> Image.Image:
    bg = Image.new("RGBA", img.size, (*bg_rgb, 255))
    return Image.alpha_composite(bg, img)

# Tile index -> ("blocks/...", optional post-process)
TILE_SOURCES: dict[int, tuple[str, str | None]] = {
    1:  ("blocks/grass_block_top.png", "grass_tint"),
    2:  ("blocks/dirt.png", None),
    3:  ("blocks/farmland.png", None),
    4:  ("blocks/stone.png", None),
    5:  ("blocks/cobblestone.png", None),
    6:  ("blocks/stone_bricks.png", None),
    7:  ("blocks/deepslate.png", None),
    8:  ("blocks/sand.png", None),
    9:  ("blocks/gravel.png", None),
    10: ("blocks/oak_planks.png", None),
    11: ("blocks/oak_log.png", None),
    12: ("blocks/oak_leaves.png", "leaves_tint"),
    13: ("blocks/short_grass.png", "grass_tint"),
    14: ("blocks/glass.png", "glass_tint"),
    15: ("blocks/water_still.png", "water_tint"),
    16: ("blocks/ice.png", "ice_alpha"),
    17: ("blocks/lava_still.png", None),
    18: ("blocks/barrel_side.png", None),        # overridden by real entity/chest front if available!
    19: ("blocks/hopper_outside.png", None),
    20: ("blocks/piston_side.png", None),
    21: ("blocks/observer_side.png", None),
    22: ("blocks/redstone_block.png", None),
    23: ("blocks/sea_lantern.png", None),
    24: ("blocks/iron_block.png", None),
    25: ("blocks/gold_block.png", None),
    26: ("blocks/diamond_block.png", None),
    27: ("blocks/emerald_block.png", None),
    28: ("blocks/diamond_ore.png", None),
    29: ("blocks/obsidian.png", None),
    30: ("blocks/bedrock.png", None),
    31: ("blocks/netherrack.png", None),
    32: ("blocks/nether_bricks.png", None),
    33: ("blocks/soul_sand.png", None),
    34: ("blocks/purple_shulker_box.png", None),
    35: ("blocks/red_concrete.png", None),
    36: ("blocks/blue_concrete.png", None),
    37: ("blocks/copper_block.png", None),
    38: ("blocks/black_concrete.png", None),
    39: ("blocks/smooth_stone_slab_side.png", None),
    47: ("blocks/sculk.png", None),
    48: ("blocks/amethyst_block.png", None),
    49: ("blocks/magma.png", None),
    50: ("blocks/warped_planks.png", None),
    51: ("blocks/cherry_planks.png", None),
    52: ("blocks/moss_block.png", None),
    53: ("blocks/spruce_planks.png", None),
    54: ("blocks/birch_planks.png", None),
    55: ("blocks/oak_planks.png", None),
    56: ("blocks/bricks.png", None),
    57: ("blocks/oak_planks.png", None),
    58: ("blocks/oak_trapdoor.png", None),
    59: ("blocks/snow.png", None),
    60: ("blocks/end_stone.png", None),
    61: ("blocks/granite.png", None),
    62: ("blocks/end_portal_frame_side.png", None),
    # Special multi-face & extra tiles (64..79)
    64: ("blocks/grass_block_side.png", "grass_side_composite"),
    65: ("blocks/oak_log_top.png", None),
    66: ("blocks/barrel_top.png", None),         # overridden by real entity/chest top if available!
    67: ("blocks/piston_top.png", None),
    68: ("blocks/hopper_top.png", "hopper_top_composite"),
    69: ("blocks/observer_top.png", None),
    70: ("blocks/farmland_moist.png", None),
    71: ("blocks/deepslate_top.png", None),
    72: ("blocks/piston_bottom.png", None),
    73: ("blocks/observer_front.png", None),
    74: ("blocks/redstone_dust_dot.png", "redstone_tint"),
    75: ("blocks/smooth_stone.png", None),
    76: ("blocks/end_portal_frame_top.png", None),
    77: ("blocks/poppy.png", None),
    78: ("blocks/sugar_cane.png", "grass_tint"),
    79: ("blocks/crafting_table_top.png", None),
}

EXTRA_FILES = [
    "blocks/grass_block_side_overlay.png",
    "blocks/hopper_inside.png",
    "entity/chest/normal.png",
]

def main():
    needed = set(src for src, _ in TILE_SOURCES.values()) | set(EXTRA_FILES)
    cache: dict[str, Image.Image] = {}
    failed: list[str] = []

    print(f"Downloading {len(needed)} authentic Minecraft 1.21.4 textures...")
    with ThreadPoolExecutor(max_workers=12) as ex:
        futs = {ex.submit(fetch_png, p): p for p in sorted(needed)}
        for fut in as_completed(futs):
            p = futs[fut]
            try:
                cache[p] = fut.result()
            except Exception as e:
                failed.append(f"{p}: {e}")

    if failed:
        print("Warnings (non-fatal if optional):", failed)

    atlas = Image.new("RGBA", (ATLAS_COLS * TILE_PX, ATLAS_ROWS * TILE_PX), (0, 0, 0, 0))

    def paste_tile(idx: int, tile: Image.Image):
        tx = (idx % ATLAS_COLS) * TILE_PX
        ty = (idx // ATLAS_COLS) * TILE_PX
        if tile.size != (TILE_PX, TILE_PX):
            tile = tile.resize((TILE_PX, TILE_PX), Image.NEAREST)
        atlas.paste(tile, (tx, ty))

    for idx, (src, mode) in TILE_SOURCES.items():
        if src not in cache:
            print(f"MISSING required texture {src} for tile {idx}!", file=sys.stderr)
            sys.exit(1)
        im = cache[src].copy()
        if mode == "grass_tint":
            im = tint_rgba(im, (121, 192, 90))
        elif mode == "leaves_tint":
            im = tint_rgba(im, (92, 178, 56))
            im = set_opaque_bg(im, (34, 72, 24))
        elif mode == "water_tint":
            im = tint_rgba(im, (63, 118, 228), alpha_override=192)
        elif mode == "ice_alpha":
            im = tint_rgba(im, (235, 248, 255), alpha_override=205)
        elif mode == "glass_tint":
            # Keep glass frame crisp & tint center very lightly so interiors are crystal clear
            px = im.load()
            for y in range(16):
                for x in range(16):
                    r, g, b, a = px[x, y]
                    if a == 0:
                        px[x, y] = (195, 232, 252, 34)
        elif mode == "redstone_tint":
            im = tint_rgba(im, (235, 36, 26))
        elif mode == "grass_side_composite":
            if "blocks/grass_block_side_overlay.png" in cache:
                ov = tint_rgba(cache["blocks/grass_block_side_overlay.png"], (121, 192, 90))
                im = Image.alpha_composite(im, ov)
        elif mode == "hopper_top_composite":
            if "blocks/hopper_inside.png" in cache:
                im = Image.alpha_composite(cache["blocks/hopper_inside.png"], im)
        paste_tile(idx, im)

    # Upgrade Chest front (tile 18) & Chest top (tile 66) from authentic entity/chest/normal.png (64x64)!
    if "entity/chest/normal.png" in cache:
        ch = cache["entity/chest/normal.png"]
        if ch.width == 64 and ch.height == 64:
            # Minecraft 1.15+ chest atlas:
            # Lid top: (14,0)-(28,14), Lid front: (42,14)-(56,19), Base front: (42,33)-(56,43)
            lid_top = ch.crop((14, 0, 28, 14)).resize((16, 16), Image.NEAREST)
            chest_front = Image.new("RGBA", (14, 14))
            lid_f = ch.crop((42, 14, 56, 19))
            base_f = ch.crop((42, 33, 56, 43))
            chest_front.paste(lid_f, (0, 0))
            chest_front.paste(base_f, (0, 4))
            # Add authentic golden clasp in center (6..8, 3..7)
            latch = ch.crop((1, 1, 3, 5))
            chest_front.paste(latch, (6, 3))
            paste_tile(18, chest_front.resize((16, 16), Image.NEAREST))
            paste_tile(66, lid_top)
            print("Applied authentic entity/chest/normal.png textures for tiles 18 & 66!")

    os.makedirs(os.path.dirname(OUT_PATH), exist_ok=True)
    atlas.save(OUT_PATH, "PNG", optimize=True)
    print(f"Saved authentic Minecraft block atlas -> {OUT_PATH} ({os.path.getsize(OUT_PATH)} bytes)")

if __name__ == "__main__":
    main()
