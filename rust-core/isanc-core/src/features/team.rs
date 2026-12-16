use chrono::Utc;
use serde::Serialize;
use std::collections::{BTreeSet, HashMap};
use std::sync::Mutex;

/// Fleet-wide cooperative Team Coordinator shared across all active bots.
/// Enables spatial partitioning (strips, lanes, parallel tunnels, angular sectors)
/// plus a shared expiring block/target claim table so multiple bots collaborate
/// seamlessly without colliding on the same blocks or following identical paths.
pub struct TeamCoordinator {
    inner: Mutex<TeamInner>,
}

#[derive(Default)]
struct TeamInner {
    /// group_name ("autobuild" | "quarry" | "autolava" | custom) -> sorted member bot_ids
    groups: HashMap<String, BTreeSet<String>>,
    /// (group_name, block_pos) -> (owner_bot_id, expires_at_ms)
    claims: HashMap<(String, (i32, i32, i32)), (String, i64)>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TeamGroupStatus {
    pub group: String,
    pub members: Vec<String>,
    pub active_claims: usize,
}

impl Default for TeamCoordinator {
    fn default() -> Self {
        Self::new()
    }
}

impl TeamCoordinator {
    pub fn new() -> Self {
        Self {
            inner: Mutex::new(TeamInner::default()),
        }
    }

    pub fn join(&self, group: &str, bot_id: &str) -> (usize, usize) {
        let mut g = self.inner.lock().unwrap();
        let set = g.groups.entry(group.to_string()).or_default();
        set.insert(bot_id.to_string());
        let total = set.len().max(1);
        let idx = set.iter().position(|id| id == bot_id).unwrap_or(0);
        (idx, total)
    }

    pub fn leave(&self, group: &str, bot_id: &str) {
        let mut g = self.inner.lock().unwrap();
        if let Some(set) = g.groups.get_mut(group) {
            set.remove(bot_id);
            if set.is_empty() {
                g.groups.remove(group);
            }
        }
        g.claims
            .retain(|(grp, _), (owner, _)| !(grp == group && owner == bot_id));
    }

    pub fn leave_all(&self, bot_id: &str) {
        let mut g = self.inner.lock().unwrap();
        g.groups.retain(|_, set| {
            set.remove(bot_id);
            !set.is_empty()
        });
        g.claims.retain(|_, (owner, _)| owner != bot_id);
    }

    /// Returns `(bot_index, total_members)` for deterministic spatial partitioning.
    /// If the bot isn't registered yet, returns `(0, 1)`.
    pub fn slot_of(&self, group: &str, bot_id: &str) -> (usize, usize) {
        let g = self.inner.lock().unwrap();
        let Some(set) = g.groups.get(group) else {
            return (0, 1);
        };
        let total = set.len().max(1);
        let idx = set.iter().position(|id| id == bot_id).unwrap_or(0);
        (idx, total)
    }

    /// Attempt to claim `(x, y, z)` in `group` for `bot_id` for `ttl_ms`.
    /// Returns `true` if successfully claimed (or already owned by `bot_id`),
    /// `false` if currently claimed by another active bot.
    pub fn claim_block(&self, group: &str, bot_id: &str, pos: (i32, i32, i32), ttl_ms: i64) -> bool {
        let now = Utc::now().timestamp_millis();
        let mut g = self.inner.lock().unwrap();
        if g.claims.len() > 2048 {
            g.claims.retain(|_, (_, exp)| *exp > now);
        }
        let key = (group.to_string(), pos);
        if let Some((owner, exp)) = g.claims.get(&key) {
            if *exp > now && owner != bot_id {
                return false;
            }
        }
        g.claims.insert(key, (bot_id.to_string(), now + ttl_ms.clamp(500, 30_000)));
        true
    }

    pub fn release_block(&self, group: &str, bot_id: &str, pos: (i32, i32, i32)) {
        let mut g = self.inner.lock().unwrap();
        let key = (group.to_string(), pos);
        if let Some((owner, _)) = g.claims.get(&key) {
            if owner == bot_id {
                g.claims.remove(&key);
            }
        }
    }

    pub fn is_claimed_by_other(&self, group: &str, bot_id: &str, pos: (i32, i32, i32)) -> bool {
        let now = Utc::now().timestamp_millis();
        let g = self.inner.lock().unwrap();
        let key = (group.to_string(), pos);
        if let Some((owner, exp)) = g.claims.get(&key) {
            return *exp > now && owner != bot_id;
        }
        false
    }

    pub fn snapshot(&self) -> Vec<TeamGroupStatus> {
        let now = Utc::now().timestamp_millis();
        let mut g = self.inner.lock().unwrap();
        g.claims.retain(|_, (_, exp)| *exp > now);
        let mut out = Vec::with_capacity(g.groups.len());
        for (group, members) in &g.groups {
            let active_claims = g
                .claims
                .keys()
                .filter(|(grp, _)| grp == group)
                .count();
            out.push(TeamGroupStatus {
                group: group.clone(),
                members: members.iter().cloned().collect(),
                active_claims,
            });
        }
        out.sort_by(|a, b| a.group.cmp(&b.group));
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn team_partitioning_and_exclusive_claims() {
        let tc = TeamCoordinator::new();
        assert_eq!(tc.join("autobuild", "bot_b"), (0, 1));
        assert_eq!(tc.join("autobuild", "bot_a"), (0, 2));
        assert_eq!(tc.slot_of("autobuild", "bot_b"), (1, 2));

        assert!(tc.claim_block("autobuild", "bot_a", (10, 64, 20), 5000));
        assert!(!tc.claim_block("autobuild", "bot_b", (10, 64, 20), 5000));
        assert!(tc.is_claimed_by_other("autobuild", "bot_b", (10, 64, 20)));
        assert!(!tc.is_claimed_by_other("autobuild", "bot_a", (10, 64, 20)));

        tc.release_block("autobuild", "bot_a", (10, 64, 20));
        assert!(tc.claim_block("autobuild", "bot_b", (10, 64, 20), 5000));

        tc.leave_all("bot_b");
        assert_eq!(tc.slot_of("autobuild", "bot_a"), (0, 1));
        assert!(!tc.is_claimed_by_other("autobuild", "bot_a", (10, 64, 20)));
    }
}
