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
        if !cfg.discord_webhook_url.trim().is_empty() {
            let payload = serde_json::json!({
                "embeds": [{
                    "title": title,
                    "description": body,
                    "color": 0x06B6D4
                }]
            });
            let _ = self
                .http
                .post(cfg.discord_webhook_url.trim())
                .json(&payload)
                .send()
                .await;
        }
        if !cfg.telegram_token.trim().is_empty()
            && !cfg.telegram_chat_id.trim().is_empty()
        {
            let url = format!(
                "https://api.telegram.org/bot{}/sendMessage",
                cfg.telegram_token.trim()
            );
            let text = format!("*{}*\n{}", title, body);
            let payload = serde_json::json!({
                "chat_id": cfg.telegram_chat_id.trim(),
                "text": text,
                "parse_mode": "Markdown"
            });
            let _ = self.http.post(&url).json(&payload).send().await;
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
