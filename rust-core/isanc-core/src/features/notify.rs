use crate::storage::AppConfig;
use std::collections::HashMap;
use std::sync::Mutex;

/// Normalize player names so Geyser/Floodgate `.PlayerName` and `PlayerName` always match cleanly.
pub fn normalize_player_name(raw: &str) -> String {
    let mut s = raw.trim().to_ascii_lowercase();
    while s.starts_with('.') {
        s.remove(0);
    }
    s
}

/// Checks if `player_name` is trusted: either in global `friends`, per-bot `whitelist`,
/// or is one of the user's own bots (`own_bot_names`). Handles `.Geyser` prefix automatically.
pub fn is_friend_or_self(
    player_name: &str,
    global_friends: &[String],
    bot_whitelist: &[String],
    own_bot_names: &[String],
) -> bool {
    let norm = normalize_player_name(player_name);
    if norm.is_empty() {
        return true;
    }
    global_friends
        .iter()
        .chain(bot_whitelist.iter())
        .chain(own_bot_names.iter())
        .any(|f| normalize_player_name(f) == norm)
}

pub struct Notifier {
    http: reqwest::Client,
    dedupe: Mutex<HashMap<String, i64>>,
}

impl Default for Notifier {
    fn default() -> Self {
        Self::new()
    }
}

impl Notifier {
    pub fn new() -> Self {
        let http = reqwest::Client::builder()
            .timeout(std::time::Duration::from_secs(10))
            .build()
            .unwrap_or_else(|_| reqwest::Client::new());
        Self {
            http,
            dedupe: Mutex::new(HashMap::new()),
        }
    }

    /// Returns true if this dedupe key has NOT fired within `cooldown_ms` (prevents double alerts!).
    pub fn should_fire(&self, key: &str, cooldown_ms: i64) -> bool {
        let now = chrono::Utc::now().timestamp_millis();
        let mut map = self.dedupe.lock().unwrap();
        if let Some(&last) = map.get(key) {
            if now - last < cooldown_ms {
                return false;
            }
        }
        map.insert(key.to_string(), now);
        if map.len() > 512 {
            map.retain(|_, &mut ts| now - ts < 600_000);
        }
        true
    }

    pub async fn send_alert(&self, cfg: &AppConfig, title: &str, body: &str, dedupe_key: &str) {
        if !dedupe_key.is_empty() && !self.should_fire(dedupe_key, 45_000) {
            return;
        }
        let url = cfg.discord_webhook_url.trim();
        if url.is_empty() {
            return;
        }
        let payload = serde_json::json!({
            "username": "ISANC Alert",
            "embeds": [{
                "title": title,
                "description": body,
                "color": 0x06B6D4,
                "timestamp": chrono::Utc::now().to_rfc3339(),
                "footer": { "text": "ISANC v3.0 · Native Bedrock Suite" }
            }]
        });
        let _ = self.http.post(url).json(&payload).send().await;
    }

    pub async fn send_test_discord(&self, url: &str) -> Result<(), String> {
        let u = url.trim();
        if u.is_empty() || (!u.starts_with("https://discord.com/api/webhooks/") && !u.starts_with("https://discordapp.com/api/webhooks/") && !u.starts_with("https://ptb.discord.com/api/webhooks/") && !u.starts_with("https://canary.discord.com/api/webhooks/")) {
            return Err("URL Discord Webhook tidak valid".to_string());
        }
        let payload = serde_json::json!({
            "username": "ISANC Alert",
            "embeds": [{
                "title": "ISANC v3.0 Webhook Terhubung",
                "description": "Semua notifikasi alert (Stranger, Durability Kritis, dll) aktif melalui Discord Webhook ini.",
                "color": 0x10B981,
                "timestamp": chrono::Utc::now().to_rfc3339(),
                "footer": { "text": "ISANC v3.0 · Native Bedrock Suite" }
            }]
        });
        let resp = self
            .http
            .post(u)
            .json(&payload)
            .send()
            .await
            .map_err(|e| format!("Failed to reach Discord: {}", e))?;
        if resp.status().is_success() {
            Ok(())
        } else {
            Err(format!("Discord HTTP {}", resp.status().as_u16()))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn friend_matching_handles_geyser_prefix_and_dedupe() {
        let friends = vec!["Isan8".to_string(), ".TemanBaik".to_string()];
        let own = vec!["isan6".to_string()];
        assert!(is_friend_or_self(".isan8", &friends, &[], &own));
        assert!(is_friend_or_self("TemanBaik", &friends, &[], &own));
        assert!(is_friend_or_self(".ISAN6", &friends, &[], &own));
        assert!(!is_friend_or_self("Stranger99", &friends, &[], &own));

        let n = Notifier::new();
        assert!(n.should_fire("stranger:bot1:stranger99", 30_000));
        assert!(!n.should_fire("stranger:bot1:stranger99", 30_000));
    }
}
