use crate::world::WorldTracker;
use std::cmp::Ordering;
use std::collections::{BinaryHeap, HashMap};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Node3 {
    pub x: i32,
    pub y: i32, // standing feet block Y (solid floor at y - 1, body at y and y + 1)
    pub z: i32,
}

#[derive(Clone, Copy)]
struct HeapItem {
    f_cost: i32, // fixed-point (x100) for deterministic fast heap ordering
    g_cost: i32,
    node: Node3,
}

impl PartialEq for HeapItem {
    fn eq(&self, other: &Self) -> bool {
        self.f_cost == other.f_cost && self.g_cost == other.g_cost
    }
}
impl Eq for HeapItem {}
impl PartialOrd for HeapItem {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}
impl Ord for HeapItem {
    fn cmp(&self, other: &Self) -> Ordering {
        // Min-heap by f_cost, tie-break preferring larger g_cost (closer to goal)
        other
            .f_cost
            .cmp(&self.f_cost)
            .then_with(|| self.g_cost.cmp(&other.g_cost))
    }
}

#[inline]
pub fn is_passable(world: &WorldTracker, x: i32, y: i32, z: i32) -> bool {
    !world.is_solid(x, y, z) && !world.is_lava_any(x, y, z)
}

#[inline]
pub fn has_adjacent_lava(world: &WorldTracker, x: i32, y: i32, z: i32) -> bool {
    let under_sunk = matches!(world.get_block_name(x, y - 1, z), "soul_sand" | "mud");
    for &(dx, dz) in &[(1, 0), (-1, 0), (0, 1), (0, -1)] {
        if world.is_lava_any(x + dx, y, z + dz)
            || world.is_lava_any(x + dx, y + 1, z + dz)
            || (under_sunk && world.is_lava_any(x + dx, y - 1, z + dz))
        {
            return true;
        }
    }
    false
}

#[inline]
pub fn is_walkable_stand(world: &WorldTracker, x: i32, y: i32, z: i32) -> bool {
    world.is_standable_solid(x, y - 1, z)
        && !world.is_lava_any(x, y - 1, z)
        && is_passable(world, x, y, z)
        && is_passable(world, x, y + 1, z)
}

#[inline]
fn is_walkable_stand_safe(world: &WorldTracker, x: i32, y: i32, z: i32, avoid_lava_margin: bool) -> bool {
    is_walkable_stand(world, x, y, z) && (!avoid_lava_margin || !has_adjacent_lava(world, x, y, z))
}

#[inline]
fn wall_hug_penalty(world: &WorldTracker, x: i32, y: i32, z: i32) -> i32 {
    let mut pen = 0;
    for &(dx, dz) in &[(1, 0), (-1, 0), (0, 1), (0, -1)] {
        if world.is_full_horizontal_solid(x + dx, y, z + dz)
            || world.is_full_horizontal_solid(x + dx, y + 1, z + dz)
        {
            pen += 10;
        }
    }
    pen
}

/// Snap a raw (x, y, z) coordinate vertically (within ±4 blocks) or horizontally (radius 1..2) to the nearest valid standing cell.
pub fn snap_to_walkable(world: &WorldTracker, x: i32, y: i32, z: i32) -> Node3 {
    if is_walkable_stand(world, x, y, z) {
        return Node3 { x, y, z };
    }
    for d in 1..=4 {
        if is_walkable_stand(world, x, y + d, z) {
            return Node3 { x, y: y + d, z };
        }
        if is_walkable_stand(world, x, y - d, z) {
            return Node3 { x, y: y - d, z };
        }
    }
    for r in 1..=2i32 {
        for dz in -r..=r {
            for dx in -r..=r {
                if dx.abs().max(dz.abs()) != r {
                    continue;
                }
                for dy in -2..=2 {
                    if is_walkable_stand(world, x + dx, y + dy, z + dz) {
                        return Node3 { x: x + dx, y: y + dy, z: z + dz };
                    }
                }
            }
        }
    }
    Node3 { x, y, z }
}

#[inline]
fn heuristic(a: Node3, b: Node3) -> i32 {
    let dx = (a.x - b.x).abs();
    let dz = (a.z - b.z).abs();
    let dy = (a.y - b.y).abs();
    let diag = dx.min(dz);
    let straight = (dx - dz).abs();
    diag * 141 + straight * 100 + dy * 130
}

/// 3D Minecraft A* pathfinder supporting:
/// - flat walking (cardinal + corner-safe diagonal)
/// - 1-block step-up jumps (with ceiling clearance)
/// - 1..3-block safe drops (avoiding lava & cliffs)
/// - best-effort closest reachable fallback when goal is behind an unloaded chunk or sealed wall.
///
/// Returns waypoints as `(world_x, eye_y, world_z)` centered in each block (`x+0.5, y+1.62, z+0.5`),
/// excluding the start block itself.
pub fn find_path_3d(
    world: &WorldTracker,
    start_x: f64,
    start_eye_y: f64,
    start_z: f64,
    goal_x: f64,
    goal_feet_y: f64,
    goal_z: f64,
    max_expansions: usize,
) -> Vec<(f64, f64, f64)> {
    find_path_3d_ex(world, start_x, start_eye_y, start_z, goal_x, goal_feet_y, goal_z, max_expansions, false)
}

#[allow(clippy::too_many_arguments)]
pub fn find_path_3d_ex(
    world: &WorldTracker,
    start_x: f64,
    start_eye_y: f64,
    start_z: f64,
    goal_x: f64,
    goal_feet_y: f64,
    goal_z: f64,
    max_expansions: usize,
    avoid_lava_margin: bool,
) -> Vec<(f64, f64, f64)> {
    let sx = start_x.floor() as i32;
    let sy = (start_eye_y - 1.62 + 0.1).floor() as i32;
    let sz = start_z.floor() as i32;
    let start = snap_to_walkable(world, sx, sy, sz);

    let gx = goal_x.floor() as i32;
    let gy = goal_feet_y.floor() as i32;
    let gz = goal_z.floor() as i32;
    let goal = snap_to_walkable(world, gx, gy, gz);

    if start == goal {
        return vec![(goal.x as f64 + 0.5, goal.y as f64 + 1.62, goal.z as f64 + 0.5)];
    }

    let mut open = BinaryHeap::new();
    let mut g_scores: HashMap<Node3, i32> = HashMap::with_capacity(512);
    let mut came_from: HashMap<Node3, Node3> = HashMap::with_capacity(512);

    let h0 = heuristic(start, goal);
    g_scores.insert(start, 0);
    open.push(HeapItem {
        f_cost: h0,
        g_cost: 0,
        node: start,
    });

    let mut best_node = start;
    let mut best_h = h0;
    let mut expanded = 0usize;

    const CARDINALS: [(i32, i32); 4] = [(1, 0), (-1, 0), (0, 1), (0, -1)];
    const DIAGONALS: [(i32, i32); 4] = [(1, 1), (1, -1), (-1, 1), (-1, -1)];

    while let Some(cur) = open.pop() {
        let u = cur.node;
        if u == goal {
            best_node = u;
            break;
        }
        if let Some(&best_g) = g_scores.get(&u) {
            if cur.g_cost > best_g {
                continue;
            }
        }
        let uh = heuristic(u, goal);
        if uh < best_h {
            best_h = uh;
            best_node = u;
        }
        expanded += 1;
        if expanded >= max_expansions {
            break;
        }

        let mut try_push = |next: Node3, step_cost: i32| {
            let water_pen = if world.is_water(next.x, next.y, next.z) { 120 } else { 0 };
            let wall_pen = wall_hug_penalty(world, next.x, next.y, next.z);
            let ng = cur.g_cost + step_cost + water_pen + wall_pen;
            if ng < *g_scores.get(&next).unwrap_or(&i32::MAX) {
                g_scores.insert(next, ng);
                came_from.insert(next, u);
                open.push(HeapItem {
                    f_cost: ng + heuristic(next, goal),
                    g_cost: ng,
                    node: next,
                });
            }
        };

        // 1) Cardinal moves: flat, 1-block jump up, or 1..3-block safe drop
        let can_jump_head = is_passable(world, u.x, u.y + 2, u.z);
        for &(dx, dz) in &CARDINALS {
            let nx = u.x + dx;
            let nz = u.z + dz;
            if is_walkable_stand_safe(world, nx, u.y, nz, avoid_lava_margin) {
                try_push(Node3 { x: nx, y: u.y, z: nz }, 100);
            } else if can_jump_head && is_walkable_stand_safe(world, nx, u.y + 1, nz, avoid_lava_margin) {
                // 1-block step up (jump!)
                try_push(Node3 { x: nx, y: u.y + 1, z: nz }, 155);
            } else if is_passable(world, nx, u.y, nz) && is_passable(world, nx, u.y + 1, nz) {
                // Safe drop down 1..3 blocks
                for drop in 1..=3 {
                    let ny = u.y - drop;
                    if !is_passable(world, nx, ny, nz) {
                        break;
                    }
                    if world.is_standable_solid(nx, ny - 1, nz)
                        && !world.is_lava_any(nx, ny - 1, nz)
                        && (!avoid_lava_margin || !has_adjacent_lava(world, nx, ny, nz))
                    {
                        try_push(Node3 { x: nx, y: ny, z: nz }, 115 + drop * 25);
                        break;
                    }
                }
            }
        }

        // 2) Corner-safe flat diagonal moves (never squeeze through solid corners or clip over cliffs/lava!)
        for &(dx, dz) in &DIAGONALS {
            let nx = u.x + dx;
            let nz = u.z + dz;
            if is_walkable_stand_safe(world, nx, u.y, nz, avoid_lava_margin)
                && is_passable(world, u.x + dx, u.y, u.z)
                && is_passable(world, u.x + dx, u.y + 1, u.z)
                && is_passable(world, u.x, u.y, u.z + dz)
                && is_passable(world, u.x, u.y + 1, u.z + dz)
                && world.is_standable_solid(u.x + dx, u.y - 1, u.z)
                && world.is_standable_solid(u.x, u.y - 1, u.z + dz)
            {
                try_push(Node3 { x: nx, y: u.y, z: nz }, 141);
            }
        }
    }

    // Reconstruct path from best_node back to start
    if best_node == start {
        // Fallback: direct goal if world chunks are not yet loaded around target
        return vec![(goal_x.floor() + 0.5, goal_feet_y + 1.62, goal_z.floor() + 0.5)];
    }

    let mut rev = Vec::new();
    let mut cur = best_node;
    while cur != start {
        rev.push((cur.x as f64 + 0.5, cur.y as f64 + 1.62, cur.z as f64 + 0.5));
        if let Some(&p) = came_from.get(&cur) {
            cur = p;
        } else {
            break;
        }
    }
    rev.reverse();
    rev
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::palette::PALETTE;

    #[test]
    fn astar_climbs_one_block_step_and_routes_around_wall() {
        let mut wt = WorldTracker::new();
        let stone = PALETTE.find_first_state("stone").unwrap_or(1);
        // Flat floor at Y=63 across -2..=10, -4..=4
        for x in -2..=10 {
            for z in -4..=4 {
                wt.set_block(x, 63, z, stone);
            }
        }
        // 1-block raised platform at x=3..=5, z=-1..=1 (solid block at Y=64 -> stand at Y=65!)
        for x in 3..=5 {
            for z in -1..=1 {
                wt.set_block(x, 64, z, stone);
            }
        }
        // Tall 3-block wall at x=7, z=-2..=2 (blocks straight line, must route around z=3 or z=-3!)
        for z in -2..=2 {
            for y in 64..=66 {
                wt.set_block(7, y, z, stone);
            }
        }

        let path = find_path_3d(&wt, 0.5, 64.0 + 1.62, 0.5, 9.5, 64.0, 0.5, 4096);
        assert!(path.len() >= 8, "expected multi-waypoint path, got {:?}", path);
        // Must reach goal (9.5, 65.62, 0.5)
        let last = path.last().unwrap();
        assert!((last.0 - 9.5).abs() < 0.1 && (last.2 - 0.5).abs() < 0.1);
        // Must NOT pass through the tall wall at x=7, z=-2..=2
        for &(px, py, pz) in &path {
            let bx = px.floor() as i32;
            let by = (py - 1.62).floor() as i32;
            let bz = pz.floor() as i32;
            assert!(!wt.is_solid(bx, by, bz), "path walked into solid block ({bx},{by},{bz})");
        }

        // Direct test climbing onto the 1-block platform (0,64,0) -> (4,65,0)
        let climb = find_path_3d(&wt, 0.5, 64.0 + 1.62, 0.5, 4.5, 65.0, 0.5, 2048);
        assert!(climb.iter().any(|&(_, py, _)| (py - (65.0 + 1.62)).abs() < 0.1), "expected climb to Y=65");
    }

    #[test]
    fn astar_walks_flat_through_tall_grass_and_flowers_without_jumping() {
        let mut wt = WorldTracker::new();
        let grass_blk = PALETTE.find_first_state("grass_block").unwrap_or(1);
        let tall_grass = PALETTE.find_first_state("tall_grass").expect("tall_grass");
        let short_grass = PALETTE.find_first_state("short_grass").expect("short_grass");
        let bush = PALETTE.find_first_state("bush").expect("bush");
        let leaf_litter = PALETTE.find_first_state("leaf_litter").expect("leaf_litter");
        let wildflowers = PALETTE.find_first_state("wildflowers").expect("wildflowers");

        for x in 0..=8 {
            for z in -1..=1 {
                wt.set_block(x, 63, z, grass_blk);
            }
        }
        // Cover the walking lane with passable foliage!
        wt.set_block(2, 64, 0, tall_grass);
        wt.set_block(2, 65, 0, tall_grass);
        wt.set_block(3, 64, 0, short_grass);
        wt.set_block(4, 64, 0, bush);
        wt.set_block(5, 64, 0, leaf_litter);
        wt.set_block(6, 64, 0, wildflowers);

        assert!(!wt.is_solid(2, 64, 0), "tall_grass must be non-solid");
        assert!(!wt.is_solid(3, 64, 0), "short_grass must be non-solid");
        assert!(!wt.is_solid(4, 64, 0), "bush must be non-solid");
        assert!(!wt.is_solid(5, 64, 0), "leaf_litter must be non-solid");
        assert!(!wt.is_solid(6, 64, 0), "wildflowers must be non-solid");

        let path = find_path_3d(&wt, 0.5, 65.62, 0.5, 7.5, 64.0, 0.5, 1024);
        assert!(!path.is_empty());
        // Every single waypoint must stay flat at Y=64+1.62 = 65.62 (NO jumping onto grass!)
        for wp in &path {
            assert!((wp.1 - 65.62).abs() < 0.05, "unexpected jump waypoint y={}", wp.1);
        }
    }

    #[test]
    fn astar_routes_around_fence_without_trying_to_climb() {
        let mut wt = WorldTracker::new();
        let stone = PALETTE.find_first_state("stone").unwrap_or(1);
        let fence = PALETTE.find_first_state("oak_fence").expect("oak_fence");
        for x in 0..=6 {
            for z in -2..=2 {
                wt.set_block(x, 63, z, stone);
            }
        }
        wt.set_block(3, 64, 0, fence);
        assert!(wt.is_unclimbable(3, 64, 0), "fence must be unclimbable");
        assert!(!wt.is_standable_solid(3, 64, 0), "cannot plan to jump onto fence");

        let path = find_path_3d(&wt, 1.5, 65.62, 0.5, 5.5, 64.0, 0.5, 1024);
        assert!(!path.is_empty());
        assert!(!path.iter().any(|p| p.1 > 65.8), "must detour around fence instead of jumping onto it");
    }

    #[test]
    fn astar_lava_margin_detours_safely_away_from_lava_edge() {
        let mut wt = WorldTracker::new();
        let stone = PALETTE.find_first_state("stone").unwrap_or(1);
        let lava = PALETTE.find_first_state("lava").expect("lava");
        for x in 0..=8 {
            for z in -3..=3 {
                wt.set_block(x, 63, z, stone);
            }
        }
        // Lava pit at (4, 64, 0)
        wt.set_block(4, 64, 0, lava);

        let path = find_path_3d_ex(&wt, 0.5, 65.62, 0.5, 8.5, 64.0, 0.5, 2048, true);
        assert!(!path.is_empty());
        for &(wx, wy, wz) in &path {
            let bx = wx.floor() as i32;
            let by = (wy - 1.62 + 0.1).floor() as i32;
            let bz = wz.floor() as i32;
            assert!(!has_adjacent_lava(&wt, bx, by, bz), "path stepped adjacent to lava at ({},{},{})", bx, by, bz);
        }
    }
}
