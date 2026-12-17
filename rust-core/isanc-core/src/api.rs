use crate::bot::{BotCmd, BotConfig};
use crate::features::autolava::AutoLavaConfig;
use crate::features::executor::ScriptContext;
use crate::features::quarry::QuarryConfig;
use crate::features::schematic::EasyPlaceConfig;
use crate::manager::IsancCore;
use crate::storage::{normalize_friends, BotAutomation, BotPacing, BotProfile, BotSafety, ProxyEntry};
use base64::engine::general_purpose::STANDARD;
use base64::Engine;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::fs;
use std::path::Path;

fn parse_query(raw_path: &str) -> (&str, HashMap<String, String>) {
    let mut map = HashMap::new();
    let Some((path, q)) = raw_path.split_once('?') else {
        return (raw_path, map);
    };
    for pair in q.split('&') {
        if let Some((k, v)) = pair.split_once('=') {
            map.insert(url_decode(k), url_decode(v));
        }
    }
    (path, map)
}

fn url_decode(s: &str) -> String {
    let mut out = Vec::with_capacity(s.len());
    let b = s.as_bytes();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let Ok(hex_str) = std::str::from_utf8(&b[i + 1..i + 3]) {
                if let Ok(val) = u8::from_str_radix(hex_str, 16) {
                    out.push(val);
                    i += 3;
                    continue;
                }
            }
        }
        if b[i] == b'+' {
            out.push(b' ');
        } else {
            out.push(b[i]);
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).to_string()
}

fn ok_json(v: Value) -> (i32, String) {
    (200, v.to_string())
}

fn err_json(status: i32, msg: impl Into<String>) -> (i32, String) {
    (status, json!({ "ok": false, "error": msg.into() }).to_string())
}

/// Pure in-process RPC dispatcher replacing the old local HTTP server (`127.0.0.1:3003`).
pub fn dispatch(core: &IsancCore, method: &str, raw_path: &str, body_str: &str) -> (i32, String) {
    let (path, query) = parse_query(raw_path);
    let body: Value = if body_str.trim().is_empty() {
        json!({})
    } else {
        serde_json::from_str(body_str).unwrap_or_else(|_| json!({}))
    };

    // === License API ===
    if path == "/api/license/status" && method == "GET" {
        let st = core.licenser.check();
        return ok_json(json!({
            "ok": true,
            "valid": st.valid,
            "issuedAt": st.issued_at,
            "expiresAt": st.expires_at,
            "daysLeft": st.days_left,
            "maxBots": st.max_bots,
            "keyId": st.key_id,
            "hwid": st.hwid,
            "statusMsg": st.status_msg
        }));
    }
    if path == "/api/license/activate" && method == "POST" {
        let token = body.get("token").and_then(|v| v.as_str()).unwrap_or("");
        return match core.licenser.activate(token) {
            Ok(st) => ok_json(json!({
                "ok": true,
                "valid": st.valid,
                "daysLeft": st.days_left,
                "keyId": st.key_id,
                "statusMsg": st.status_msg
            })),
            Err(e) => err_json(400, e.to_string()),
        };
    }

    // === App Settings ===
    if path == "/api/settings/app" {
        if method == "GET" {
            let cfg = core.store.read().unwrap().app_config.clone();
            return ok_json(json!({ "ok": true, "config": cfg }));
        }
        if method == "POST" {
            let mut st = core.store.write().unwrap();
            let c = &mut st.app_config;
            if let Some(v) = body.get("themePreset").and_then(|x| x.as_i64()) { c.theme_preset = v as i32; }
            if let Some(v) = body.get("customAccent").and_then(|x| x.as_str()) { c.custom_accent = v.to_string(); }
            if let Some(v) = body.get("rounding").and_then(|x| x.as_f64()) { c.rounding = v as f32; }
            if let Some(v) = body.get("frameLimit").and_then(|x| x.as_i64()) { c.frame_limit = v as i32; }
            if let Some(v) = body.get("compactRows").and_then(|x| x.as_bool()) { c.compact_rows = v; }
            if let Some(v) = body.get("autoStartFleet").and_then(|x| x.as_bool()) { c.auto_start_fleet = v; }
            if let Some(v) = body.get("hideNonSchematicCoords").and_then(|x| x.as_bool()) { c.hide_non_schematic_coords = v; }
            if let Some(v) = body.get("maxBotsPerProxy").and_then(|x| x.as_i64()) { c.max_bots_per_proxy = v as i32; }
            if let Some(v) = body.get("renderDistanceTarget").and_then(|x| x.as_i64()) { c.render_distance_target = v as i32; }
            if let Some(v) = body.get("discordWebhookUrl").and_then(|x| x.as_str()) { c.discord_webhook_url = v.to_string(); }
            if let Some(v) = body.get("uiScale").and_then(|x| x.as_f64()) { c.ui_scale = (v as f32).clamp(0.75, 1.50); }
            if let Some(v) = body.get("enableAnimations").and_then(|x| x.as_bool()) { c.enable_animations = v; }
            if let Some(v) = body.get("enableIntroAnim").and_then(|x| x.as_bool()) { c.enable_intro_anim = v; }
            if let Some(v) = body.get("sfxEnabled").and_then(|x| x.as_bool()) { c.sfx_enabled = v; }
            if let Some(v) = body.get("sfxVolume").and_then(|x| x.as_f64()) { c.sfx_volume = (v as f32).clamp(0.0, 1.0); }
            if let Some(v) = body.get("defaultSprint").and_then(|x| x.as_bool()) { c.default_sprint = v; }
            if let Some(v) = body.get("rotSpeedDeg").and_then(|x| x.as_f64()) { c.rot_speed_deg = (v as f32).clamp(12.0, 90.0); }
            if let Some(v) = body.get("combatReach").and_then(|x| x.as_f64()) { c.combat_reach = (v as f32).clamp(2.5, 4.5); }
            if let Some(v) = body.get("blockReach").and_then(|x| x.as_f64()) { c.block_reach = (v as f32).clamp(3.0, 5.5); }
            if let Some(v) = body.get("silenceTimeoutSec").and_then(|x| x.as_i64()) { c.silence_timeout_sec = (v as i32).clamp(8, 120); }
            if let Some(v) = body.get("transportPref").and_then(|x| x.as_str()) { c.transport_pref = v.to_string(); }
            if let Some(v) = body.get("teamModeDefault").and_then(|x| x.as_bool()) { c.team_mode_default = v; }
            if let Some(v) = body.get("easyplaceMode").and_then(|x| x.as_str()) { c.easyplace_mode = v.to_string(); }
            if let Some(v) = body.get("autoSellModeDefault").and_then(|x| x.as_str()) { c.auto_sell_mode_default = v.to_string(); }
            if let Some(v) = body.get("autoPacketBatch").and_then(|x| x.as_bool()) { c.auto_packet_batch = v; }
            if let Some(arr) = body.get("friends").and_then(|x| x.as_array()) {
                let list: Vec<String> = arr.iter().filter_map(|x| x.as_str().map(String::from)).collect();
                c.friends = normalize_friends(&list);
            }
            st.save_app_config();
            return ok_json(json!({ "ok": true, "config": st.app_config }));
        }
    }
    if path == "/api/team/status" && method == "GET" {
        return ok_json(json!({ "ok": true, "groups": core.team.snapshot() }));
    }
    if path == "/api/settings/discord/test" && method == "POST" {
        let url = body
            .get("discordWebhookUrl")
            .and_then(|x| x.as_str())
            .map(|s| s.to_string())
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| core.store.read().unwrap().app_config.discord_webhook_url.clone());
        let notifier = std::sync::Arc::clone(&core.notifier);
        let res = core.rt.block_on(async move { notifier.send_test_discord(&url).await });
        return match res {
            Ok(()) => ok_json(json!({ "ok": true })),
            Err(e) => err_json(400, e),
        };
    }

    // === Global Friends ===
    if path == "/api/friends" {
        if method == "GET" {
            let friends = core.store.read().unwrap().app_config.friends.clone();
            return ok_json(json!({ "ok": true, "friends": friends }));
        }
        if method == "POST" {
            let nm = body.get("name").and_then(|v| v.as_str()).unwrap_or("").trim();
            if nm.is_empty() {
                return err_json(400, "Nama teman kosong");
            }
            let friends = core.add_friend(nm);
            return ok_json(json!({ "ok": true, "friends": friends }));
        }
    }
    if let Some(nm) = path.strip_prefix("/api/friends/") {
        if method == "DELETE" {
            let friends = core.remove_friend(&url_decode(nm));
            return ok_json(json!({ "ok": true, "friends": friends }));
        }
    }

    // === Bots List ===
    if path == "/api/bots" && method == "GET" {
        let friends = core.store.read().unwrap().app_config.friends.clone();
        let own = core.own_bot_names();
        let bots = core.bots.read().unwrap();
        let mut arr: Vec<Value> = bots
            .values()
            .map(|b| b.state.lock().unwrap().to_snapshot_json(&friends, &own))
            .collect();
        arr.sort_by(|a, b| {
            a["config"]["username"]
                .as_str()
                .unwrap_or("")
                .cmp(b["config"]["username"].as_str().unwrap_or(""))
        });
        return ok_json(Value::Array(arr));
    }

    // === Account Token Import / Export ===
    if path == "/api/auth/import-token" && method == "POST" {
        let username = body.get("username").and_then(|v| v.as_str()).unwrap_or("").trim();
        let token = body.get("token").or_else(|| body.get("accountToken")).and_then(|v| v.as_str()).unwrap_or("").trim();
        if username.is_empty() || token.is_empty() {
            return err_json(400, "Username dan Account Token wajib diisi");
        }
        return match crate::auth::msa::import_account_token(username, &core.data_dir.join("auth_cache"), token) {
            Ok(()) => ok_json(json!({ "ok": true })),
            Err(e) => err_json(400, e.to_string()),
        };
    }
    if let Some(uname) = path.strip_prefix("/api/auth/export-token/") {
        if method == "GET" {
            let dec = url_decode(uname);
            return match crate::auth::msa::export_account_token(&dec, &core.data_dir.join("auth_cache")) {
                Some(tok) => ok_json(json!({ "ok": true, "token": tok })),
                None => err_json(404, format!("Belum ada cache token tersimpan untuk '{}'", dec)),
            };
        }
    }

    // === Connect New Bot ===
    if path == "/api/bot/connect" && method == "POST" {
        let host = body.get("host").and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
        let username = body.get("username").and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
        if host.is_empty() || username.is_empty() {
            return err_json(400, "Host dan username wajib diisi");
        }
        // Optional pasted account token / live-cache JSON -> import before connecting!
        if let Some(tok) = body.get("accountToken").and_then(|v| v.as_str()).map(|s| s.trim()).filter(|s| !s.is_empty()) {
            if let Err(e) = crate::auth::msa::import_account_token(&username, &core.data_dir.join("auth_cache"), tok) {
                return err_json(400, format!("Token akun tidak valid: {}", e));
            }
        }
        let port = body.get("port").and_then(|v| v.as_u64()).unwrap_or(19132) as u16;
        let version = body
            .get("version")
            .and_then(|v| v.as_str())
            .filter(|s| !s.trim().is_empty())
            .unwrap_or("1.26.60")
            .to_string();
        let offline = body.get("offline").and_then(|v| v.as_bool()).unwrap_or(false);
        let proxy_id = body
            .get("proxyId")
            .and_then(|v| v.as_str())
            .filter(|s| !s.is_empty())
            .map(String::from);
        let req_id = body.get("id").and_then(|v| v.as_str()).filter(|s| !s.is_empty()).map(String::from);

        // Merge with existing saved profile (if any) & auto-save profile unless saveProfile==false
        let existing_prof = core
            .store
            .read()
            .unwrap()
            .find_profile(req_id.as_deref(), &username, &host, port);
        let auto_sell = body
            .get("autoSell")
            .and_then(|v| v.as_bool())
            .unwrap_or_else(|| existing_prof.as_ref().map(|p| p.auto_sell).unwrap_or(false));
        let auto_sell_mode = body
            .get("autoSellMode")
            .and_then(|v| v.as_str())
            .map(String::from)
            .filter(|s| s == "container" || s == "sell_axe")
            .unwrap_or_else(|| existing_prof.as_ref().map(|p| p.auto_sell_mode.clone()).unwrap_or_else(|| "container".into()));
        let auto_pay = body
            .get("autoPay")
            .and_then(|v| v.as_bool())
            .unwrap_or_else(|| existing_prof.as_ref().map(|p| p.auto_pay).unwrap_or(false));
        let auto_pay_target = body
            .get("autoPayTarget")
            .and_then(|v| v.as_str())
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| existing_prof.as_ref().map(|p| p.auto_pay_target.clone()).unwrap_or_default());
        let auto_eat = body
            .get("autoEat")
            .and_then(|v| v.as_bool())
            .unwrap_or_else(|| existing_prof.as_ref().map(|p| p.auto_eat).unwrap_or(true));
        let auto_reconnect = body
            .get("autoReconnect")
            .and_then(|v| v.as_bool())
            .unwrap_or_else(|| existing_prof.as_ref().map(|p| p.auto_reconnect).unwrap_or(true));
        let auto_start = body
            .get("autoStart")
            .and_then(|v| v.as_bool())
            .unwrap_or_else(|| existing_prof.as_ref().map(|p| p.auto_start).unwrap_or(false));
        let prof_name = body
            .get("name")
            .and_then(|v| v.as_str())
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .or_else(|| existing_prof.as_ref().map(|p| p.name.clone()).filter(|s| !s.is_empty()))
            .unwrap_or_else(|| format!("{}@{}", username, host));

        let save_profile = body.get("saveProfile").and_then(|v| v.as_bool()).unwrap_or(true);
        let saved_prof_id = if save_profile {
            let prof = BotProfile {
                id: existing_prof
                    .as_ref()
                    .map(|p| p.id.clone())
                    .or_else(|| req_id.clone())
                    .unwrap_or_default(),
                name: prof_name,
                host: host.clone(),
                port,
                version: version.clone(),
                username: username.clone(),
                offline,
                proxy_id: proxy_id.clone(),
                auto_start,
                auto_reconnect,
                auto_eat,
                afk: existing_prof.as_ref().map(|p| p.afk).unwrap_or(false),
                auto_sell,
                auto_sell_mode: auto_sell_mode.clone(),
                auto_pay,
                auto_pay_target: auto_pay_target.clone(),
                pacing: existing_prof.as_ref().map(|p| p.pacing.clone()).unwrap_or_default(),
                safety: existing_prof.as_ref().map(|p| p.safety.clone()).unwrap_or_default(),
                automation: existing_prof.as_ref().map(|p| p.automation.clone()).unwrap_or_default(),
            };
            Some(core.store.write().unwrap().upsert_profile(prof))
        } else {
            existing_prof.as_ref().map(|p| p.id.clone())
        };

        let cfg = BotConfig {
            username,
            host,
            port,
            version,
            offline,
            proxy_id,
        };
        let use_bot_id = req_id.or_else(|| saved_prof_id.clone());
        return match core.connect_bot(use_bot_id, cfg) {
            Ok(id) => {
                // Apply profile flags (autoSell, autoEat, autoReconnect, pacing, safety, automation) to live bot!
                // NEVER auto-enable auto_pay on first bot launch — keep target pre-filled but OFF until user toggles ON!
                if let Some(bot) = core.bots.read().unwrap().get(&id).cloned() {
                    let mut bs = bot.state.lock().unwrap();
                    bs.auto_sell = auto_sell;
                    bs.auto_sell_mode = auto_sell_mode;
                    bs.auto_pay = false;
                    bs.auto_pay_next_ms = 0;
                    bs.auto_pay_target = auto_pay_target;
                    bs.auto_eat = auto_eat;
                    bs.auto_reconnect = auto_reconnect;
                    if let Some(ref ep) = existing_prof {
                        bs.afk = ep.afk;
                        bs.pacing = ep.pacing.clone();
                        bs.safety = ep.safety.clone();
                        bs.automation = ep.automation.clone();
                    }
                    let global_friends = core.store.read().unwrap().app_config.friends.clone();
                    if bs.safety.whitelist.is_empty() {
                        bs.safety.whitelist = global_friends;
                    }
                }
                ok_json(json!({ "ok": true, "id": id, "profileId": saved_prof_id }))
            }
            Err(e) => err_json(403, e),
        };
    }

    // === Fleet Controls ===
    if path == "/api/fleet/start-all" && method == "POST" {
        let profiles = core.store.read().unwrap().profiles.clone();
        let mut started = 0;
        for p in profiles {
            if !p.auto_start && !body.get("all").and_then(|v| v.as_bool()).unwrap_or(true) {
                continue;
            }
            let cfg = BotConfig {
                username: p.username,
                host: p.host,
                port: p.port,
                version: p.version,
                offline: p.offline,
                proxy_id: p.proxy_id,
            };
            let p_auto_sell = p.auto_sell;
            let p_auto_sell_mode = p.auto_sell_mode.clone();
            let p_auto_pay_target = p.auto_pay_target.clone();
            let p_auto_eat = p.auto_eat;
            let p_auto_reconnect = p.auto_reconnect;
            let p_afk = p.afk;
            let p_pacing = p.pacing.clone();
            let p_safety = p.safety.clone();
            let p_automation = p.automation.clone();
            if let Ok(bid) = core.connect_bot(Some(p.id), cfg) {
                if let Some(bot) = core.bots.read().unwrap().get(&bid).cloned() {
                    let mut bs = bot.state.lock().unwrap();
                    bs.auto_sell = p_auto_sell;
                    bs.auto_sell_mode = p_auto_sell_mode;
                    bs.auto_pay = false; // Never auto-enable Auto-Pay on bot startup
                    bs.auto_pay_next_ms = 0;
                    bs.auto_pay_target = p_auto_pay_target;
                    bs.auto_eat = p_auto_eat;
                    bs.auto_reconnect = p_auto_reconnect;
                    bs.afk = p_afk;
                    bs.pacing = p_pacing;
                    bs.safety = p_safety;
                    bs.automation = p_automation;
                }
                started += 1;
            }
        }
        return ok_json(json!({ "ok": true, "started": started }));
    }
    if path == "/api/fleet/stop-all" && method == "POST" {
        core.stop_all_bots();
        return ok_json(json!({ "ok": true }));
    }

    // === Profiles ===
    if path == "/api/profiles" {
        if method == "GET" {
            let profiles = core.store.read().unwrap().profiles.clone();
            return ok_json(json!({ "ok": true, "profiles": profiles }));
        }
        if method == "POST" {
            let host = body.get("host").and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
            let username = body.get("username").and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
            if host.is_empty() || username.is_empty() {
                return err_json(400, "Host and username are required to save a profile");
            }
            let req_id = body
                .get("id")
                .and_then(|v| v.as_str())
                .filter(|s| !s.trim().is_empty())
                .map(String::from)
                .unwrap_or_default();
            let prof = BotProfile {
                id: req_id,
                name: body.get("name").and_then(|v| v.as_str()).unwrap_or("").trim().to_string(),
                host: host.clone(),
                port: body.get("port").and_then(|v| v.as_u64()).unwrap_or(19132) as u16,
                version: body.get("version").and_then(|v| v.as_str()).unwrap_or("1.26.60").trim().to_string(),
                username: username.clone(),
                offline: body.get("offline").and_then(|v| v.as_bool()).unwrap_or(false),
                proxy_id: body.get("proxyId").and_then(|v| v.as_str()).filter(|s| !s.is_empty()).map(String::from),
                auto_start: body.get("autoStart").and_then(|v| v.as_bool()).unwrap_or(false),
                auto_reconnect: body.get("autoReconnect").and_then(|v| v.as_bool()).unwrap_or(true),
                auto_eat: body.get("autoEat").and_then(|v| v.as_bool()).unwrap_or(true),
                afk: body.get("afk").and_then(|v| v.as_bool()).unwrap_or(false),
                auto_sell: body.get("autoSell").and_then(|v| v.as_bool()).unwrap_or(false),
                auto_sell_mode: body
                    .get("autoSellMode")
                    .and_then(|v| v.as_str())
                    .filter(|s| *s == "container" || *s == "sell_axe")
                    .unwrap_or("container")
                    .to_string(),
                auto_pay: body.get("autoPay").and_then(|v| v.as_bool()).unwrap_or(false),
                auto_pay_target: body.get("autoPayTarget").and_then(|v| v.as_str()).unwrap_or("").trim().to_string(),
                pacing: BotPacing::default(),
                safety: BotSafety::default(),
                automation: BotAutomation::default(),
            };
            let auto_sell = prof.auto_sell;
            let auto_pay = prof.auto_pay;
            let auto_pay_target = prof.auto_pay_target.clone();
            let auto_eat = prof.auto_eat;
            let auto_reconnect = prof.auto_reconnect;
            let id = core.store.write().unwrap().upsert_profile(prof);

            // Sync updated profile settings onto any matching live bot
            let u_low = username.to_ascii_lowercase();
            for b in core.bots.read().unwrap().values() {
                let mut bs = b.state.lock().unwrap();
                if bs.id == id || bs.config.username.to_ascii_lowercase() == u_low {
                    bs.auto_sell = auto_sell;
                    bs.auto_pay = auto_pay;
                    bs.auto_pay_target = auto_pay_target.clone();
                    bs.auto_eat = auto_eat;
                    bs.auto_reconnect = auto_reconnect;
                }
            }
            return ok_json(json!({ "ok": true, "id": id }));
        }
    }
    if let Some(pid) = path.strip_prefix("/api/profiles/") {
        if method == "DELETE" {
            let mut st = core.store.write().unwrap();
            st.profiles.retain(|p| p.id != pid);
            st.save_profiles();
            return ok_json(json!({ "ok": true }));
        }
    }

    // === Proxies ===
    if path == "/api/proxies" {
        if method == "GET" {
            let proxies = core.store.read().unwrap().proxies.clone();
            return ok_json(json!({ "ok": true, "proxies": proxies }));
        }
        if method == "POST" {
            let mut st = core.store.write().unwrap();
            let id = format!("px_{}", &uuid::Uuid::new_v4().to_string()[..8]);
            st.proxies.push(ProxyEntry {
                id: id.clone(),
                host: body.get("host").and_then(|v| v.as_str()).unwrap_or("").trim().to_string(),
                port: body.get("port").and_then(|v| v.as_u64()).unwrap_or(1080) as u16,
                username: body.get("username").and_then(|v| v.as_str()).unwrap_or("").to_string(),
                password: body.get("password").and_then(|v| v.as_str()).unwrap_or("").to_string(),
                status: "Untested".into(),
                ping_ms: -1,
                udp_verified: false,
                assigned_count: 0,
                last_error: String::new(),
            });
            st.save_proxies();
            return ok_json(json!({ "ok": true, "id": id }));
        }
    }
    if path == "/api/proxies/bulk" && method == "POST" {
        let text = body.get("text").and_then(|v| v.as_str()).unwrap_or("");
        let mut st = core.store.write().unwrap();
        let mut added = 0;
        for line in text.lines() {
            let clean = line.trim().trim_start_matches("socks5://");
            if clean.is_empty() { continue; }
            let parts: Vec<&str> = clean.split(':').collect();
            if parts.len() >= 2 {
                if let Ok(port) = parts[1].parse::<u16>() {
                    st.proxies.push(ProxyEntry {
                        id: format!("px_{}", &uuid::Uuid::new_v4().to_string()[..8]),
                        host: parts[0].to_string(),
                        port,
                        username: parts.get(2).copied().unwrap_or("").to_string(),
                        password: parts.get(3).copied().unwrap_or("").to_string(),
                        status: "Untested".into(),
                        ping_ms: -1,
                        udp_verified: false,
                        assigned_count: 0,
                        last_error: String::new(),
                    });
                    added += 1;
                }
            }
        }
        st.save_proxies();
        return ok_json(json!({ "ok": true, "added": added }));
    }
    if path == "/api/proxies/test-all" && method == "POST" {
        let ids: Vec<String> = core.store.read().unwrap().proxies.iter().map(|p| p.id.clone()).collect();
        for pid in ids {
            let _ = core.test_proxy_sync(&pid);
        }
        return ok_json(json!({ "ok": true }));
    }
    if path == "/api/proxies/remove-dead" && method == "POST" {
        let mut st = core.store.write().unwrap();
        st.proxies.retain(|p| p.status != "Dead");
        st.save_proxies();
        return ok_json(json!({ "ok": true }));
    }
    if path == "/api/proxies/auto-assign" && method == "POST" {
        let max_per = body.get("maxPerProxy").and_then(|v| v.as_i64()).unwrap_or(2).max(1) as usize;
        let mut st = core.store.write().unwrap();
        let live_ids: Vec<String> = st
            .proxies
            .iter()
            .filter(|p| p.status != "Dead")
            .map(|p| p.id.clone())
            .collect();
        if !live_ids.is_empty() {
            for (idx, prof) in st.profiles.iter_mut().enumerate() {
                let p_idx = (idx / max_per) % live_ids.len();
                prof.proxy_id = Some(live_ids[p_idx].clone());
            }
            st.save_profiles();
        }
        return ok_json(json!({ "ok": true }));
    }
    if let Some(rest) = path.strip_prefix("/api/proxies/") {
        if let Some(pid) = rest.strip_suffix("/test") {
            if method == "POST" {
                return match core.test_proxy_sync(pid) {
                    Some(p) => ok_json(json!({ "ok": true, "proxy": p })),
                    None => err_json(404, "Proxy tidak ditemukan"),
                };
            }
        } else if method == "DELETE" {
            let mut st = core.store.write().unwrap();
            st.proxies.retain(|p| p.id != rest);
            st.save_proxies();
            return ok_json(json!({ "ok": true }));
        }
    }

    // === Economy ===
    if path == "/api/economy" && method == "GET" {
        let hours = query.get("hours").and_then(|s| s.parse::<i64>().ok()).unwrap_or(24);
        let summary = core.store.read().unwrap().economy_summary_json(hours);
        return ok_json(summary);
    }

    // === Schematics ===
    if path == "/api/schematics" && method == "GET" {
        let files: Vec<Value> = core
            .store
            .read()
            .unwrap()
            .list_schematics()
            .into_iter()
            .map(|f| json!({ "fileName": f }))
            .collect();
        return ok_json(json!({ "ok": true, "files": files }));
    }

    // === Scripts ===
    if path == "/api/scripts" {
        if method == "GET" {
            let files: Vec<Value> = core
                .store
                .read()
                .unwrap()
                .list_scripts()
                .into_iter()
                .map(|(n, c)| json!({ "name": n, "content": c }))
                .collect();
            let state = core.executor.snapshot();
            return ok_json(json!({ "ok": true, "files": files, "state": state }));
        }
        if method == "POST" {
            let name = body.get("name").and_then(|v| v.as_str()).unwrap_or("").trim();
            let content = body.get("content").and_then(|v| v.as_str()).unwrap_or("");
            let Some(safe) = Path::new(name).file_name().and_then(|s| s.to_str()) else {
                return err_json(400, "Nama script tidak valid");
            };
            let full = core.data_dir.join("scripts").join(safe);
            if let Err(e) = fs::write(&full, content) {
                return err_json(500, e.to_string());
            }
            return ok_json(json!({ "ok": true }));
        }
    }
    if path == "/api/scripts/run" && method == "POST" {
        let script_name = body.get("name").and_then(|v| v.as_str()).unwrap_or("inline.rhai").to_string();
        let bot_id = body.get("botId").and_then(|v| v.as_str()).unwrap_or("").to_string();
        let code = if let Some(inline) = body.get("code").or_else(|| body.get("content")).and_then(|v| v.as_str()) {
            inline.to_string()
        } else {
            let Some(safe) = Path::new(&script_name).file_name().and_then(|s| s.to_str()) else {
                return err_json(400, "Invalid script filename");
            };
            let Ok(disk_code) = fs::read_to_string(core.data_dir.join("scripts").join(safe)) else {
                return err_json(404, "Script file not found");
            };
            disk_code
        };
        let bot_opt = core.bots.read().unwrap().get(&bot_id).cloned();
        let bot_name = bot_opt
            .as_ref()
            .map(|b| b.state.lock().unwrap().config.username.clone())
            .unwrap_or_else(|| bot_id.clone());
        let ctx = ScriptContext {
            bot: bot_opt,
            team: std::sync::Arc::clone(&core.team),
            notifier: std::sync::Arc::clone(&core.notifier),
            store: std::sync::Arc::clone(&core.store),
            rt: core.rt.handle().clone(),
        };
        core.executor.start_script(script_name, bot_name, code, ctx);
        return ok_json(json!({ "ok": true }));
    }
    if path == "/api/scripts/stop" && method == "POST" {
        core.executor.stop();
        return ok_json(json!({ "ok": true }));
    }
    if let Some(nm) = path.strip_prefix("/api/scripts/") {
        if method == "DELETE" {
            let dec = url_decode(nm);
            if let Some(safe) = Path::new(&dec).file_name().and_then(|s| s.to_str()) {
                let _ = fs::remove_file(core.data_dir.join("scripts").join(safe));
            }
            return ok_json(json!({ "ok": true }));
        }
    }

    // === Per-Bot Routes: /api/bot/<id>/<action...> ===
    if let Some(rest) = path.strip_prefix("/api/bot/") {
        let (bot_id, sub) = match rest.split_once('/') {
            Some((id, s)) => (id, s),
            None => (rest, ""),
        };

        // Disconnect (stays in list as "offline") vs Remove (deletes from list)
        if sub == "disconnect" && method == "POST" {
            core.disconnect_bot(bot_id);
            return ok_json(json!({ "ok": true }));
        }
        if (sub == "remove" && method == "POST") || (sub.is_empty() && method == "DELETE") {
            core.remove_bot(bot_id);
            return ok_json(json!({ "ok": true }));
        }

        let Some(bot) = core.bots.read().unwrap().get(bot_id).cloned() else {
            return err_json(404, format!("Bot '{}' tidak ditemukan", bot_id));
        };

        // GET worldslice
        if sub == "worldslice" && method == "GET" {
            let hs = query.get("halfSize").and_then(|v| v.parse().ok()).unwrap_or(0);
            let yoff = query.get("yOffset").and_then(|v| v.parse().ok()).unwrap_or(0);
            let fy = query.get("fixedY").and_then(|v| v.parse().ok());
            let friends = core.store.read().unwrap().app_config.friends.clone();
            let own = core.own_bot_names();
            let slice = bot.get_slice_2d(hs, yoff, fy, &friends, &own);
            return ok_json(json!({ "ok": true, "slice": slice }));
        }

        // GET world3d (fallback JSON format; native-ui also has direct binary FFI!)
        if sub == "world3d" && method == "GET" {
            let r = query.get("radius").and_then(|v| v.parse().ok()).unwrap_or(32);
            let yb = query.get("yBelow").and_then(|v| v.parse().ok()).unwrap_or(64);
            let ya = query.get("yAbove").and_then(|v| v.parse().ok()).unwrap_or(64);
            let cy = query.get("cutY").and_then(|v| v.parse().ok());
            let friends = core.store.read().unwrap().app_config.friends.clone();
            let own = core.own_bot_names();
            let w3d = bot.get_world_3d(r, yb, ya, cy, &friends, &own);
            let mut raw = Vec::with_capacity(w3d.voxels.len() * 8);
            for v in &w3d.voxels {
                raw.extend_from_slice(&v.dx.to_le_bytes());
                raw.extend_from_slice(&v.dy.to_le_bytes());
                raw.extend_from_slice(&v.dz.to_le_bytes());
                raw.push(v.mat_id);
                raw.push(v.face_mask);
            }
            let mut meta_val = serde_json::to_value(&w3d.meta).unwrap_or(json!({}));
            if let Some(m) = meta_val.as_object_mut() {
                m.insert("voxelsB64".into(), json!(STANDARD.encode(&raw)));
            }
            return ok_json(json!({ "ok": true, "world3d": meta_val }));
        }

        // GET skin/<username>
        if let Some(uname) = sub.strip_prefix("skin/") {
            if method == "GET" {
                let dec = url_decode(uname);
                let uuid_q = query.get("uuid").map(|s| s.as_str());
                let entry = bot.get_skin(Some(&dec), uuid_q);
                return ok_json(json!({
                    "ok": true,
                    "width": entry.width,
                    "height": entry.height,
                    "hash": entry.hash,
                    "rgbaB64": STANDARD.encode(entry.rgba.as_slice())
                }));
            }
        }

        // POST bot actions
        if method == "POST" {
            match sub {
                "connect" | "reconnect" => {
                    if let Some(host) = body.get("host").and_then(|v| v.as_str()) {
                        let mut st = bot.state.lock().unwrap();
                        if !host.is_empty() { st.config.host = host.to_string(); }
                        if let Some(p) = body.get("port").and_then(|v| v.as_u64()) { st.config.port = p as u16; }
                        if let Some(u) = body.get("username").and_then(|v| v.as_str()) {
                            if !u.is_empty() { st.config.username = u.to_string(); }
                        }
                    }
                    bot.send(BotCmd::Reconnect);
                }
                "pause" => {
                    let p = body.get("paused").and_then(|v| v.as_bool()).unwrap_or(false);
                    bot.state.lock().unwrap().paused = p;
                }
                "respawn" => bot.send(BotCmd::Respawn),
                "chat" => {
                    let msg = body.get("message").and_then(|v| v.as_str()).unwrap_or("").to_string();
                    if !msg.is_empty() { bot.send(BotCmd::Chat(msg)); }
                }
                "move" => {
                    if let Some(dir) = body.get("direction").and_then(|v| v.as_str()) {
                        let active = body.get("active").and_then(|v| v.as_bool()).unwrap_or(true);
                        bot.send(BotCmd::MoveHold { direction: dir.to_string(), active });
                    } else {
                        let x = body.get("x").and_then(|v| v.as_f64()).unwrap_or(0.0);
                        let z = body.get("z").and_then(|v| v.as_f64()).unwrap_or(0.0);
                        let dur = body.get("durationMs").and_then(|v| v.as_u64()).unwrap_or(350);
                        bot.send(BotCmd::Move { x, z, duration_ms: dur });
                    }
                }
                "jump" => bot.send(BotCmd::Jump),
                "look" => {
                    let abs = body.get("absolute").and_then(|v| v.as_bool()).unwrap_or(false);
                    if abs {
                        bot.send(BotCmd::Look {
                            yaw: body.get("yaw").and_then(|v| v.as_f64()).map(|x| x as f32),
                            pitch: body.get("pitch").and_then(|v| v.as_f64()).map(|x| x as f32),
                            dyaw: 0.0,
                            dpitch: 0.0,
                        });
                    } else {
                        let dy = body.get("dyaw").or_else(|| body.get("yaw")).and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
                        let dp = body.get("dpitch").or_else(|| body.get("pitch")).and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
                        bot.send(BotCmd::Look { yaw: None, pitch: None, dyaw: dy, dpitch: dp });
                    }
                }
                "goto" => {
                    let x = body.get("x").and_then(|v| v.as_f64()).unwrap_or(0.0);
                    let y = body.get("y").and_then(|v| v.as_f64()).unwrap_or(64.0);
                    let z = body.get("z").and_then(|v| v.as_f64()).unwrap_or(0.0);
                    bot.send(BotCmd::Goto { x, y, z });
                }
                "break" => {
                    if let Some(hold) = body.get("hold").and_then(|v| v.as_bool()) {
                        if hold {
                            bot.send(BotCmd::BreakCrosshair);
                        } else {
                            bot.send(BotCmd::AbortBreak);
                        }
                    } else if body.get("abort").and_then(|v| v.as_bool()).unwrap_or(false) {
                        bot.send(BotCmd::AbortBreak);
                    } else {
                        let x = body.get("x").and_then(|v| v.as_i64()).unwrap_or(0) as i32;
                        let y = body.get("y").and_then(|v| v.as_i64()).unwrap_or(64) as i32;
                        let z = body.get("z").and_then(|v| v.as_i64()).unwrap_or(0) as i32;
                        bot.send(BotCmd::BreakBlock(x, y, z));
                    }
                }
                "attack" => bot.send(BotCmd::Attack),
                "place" => bot.send(BotCmd::Place),
                "interact" => bot.send(BotCmd::Interact),
                "eat" => bot.send(BotCmd::Eat),
                "drop" => {
                    let sl = body.get("slot").and_then(|v| v.as_u64()).unwrap_or(0) as u8;
                    let cnt = body.get("count").and_then(|v| v.as_u64()).unwrap_or(0) as u8;
                    bot.send(BotCmd::DropSlot { slot: sl, count: cnt });
                }
                "sprint" => {
                    let active = body.get("enabled").or_else(|| body.get("active")).and_then(|v| v.as_bool()).unwrap_or(true);
                    bot.send(BotCmd::MoveHold { direction: "sprint".into(), active });
                }
                "hotbar" => {
                    let sl = body.get("slot").and_then(|v| v.as_u64()).unwrap_or(0) as u8;
                    bot.send(BotCmd::SelectHotbar(sl));
                }
                "swap" => {
                    let sz = body.get("sourceContainer")
                        .or_else(|| body.get("srcZone"))
                        .or_else(|| body.get("fromZone"))
                        .and_then(|v| v.as_str())
                        .unwrap_or("inventory")
                        .to_string();
                    let ss = body.get("sourceSlot")
                        .or_else(|| body.get("srcSlot"))
                        .or_else(|| body.get("fromSlot"))
                        .and_then(|v| v.as_u64())
                        .unwrap_or(0) as u8;
                    let dz = body.get("destContainer")
                        .or_else(|| body.get("dstZone"))
                        .or_else(|| body.get("toZone"))
                        .and_then(|v| v.as_str())
                        .unwrap_or("inventory")
                        .to_string();
                    let ds = body.get("destSlot")
                        .or_else(|| body.get("dstSlot"))
                        .or_else(|| body.get("toSlot"))
                        .and_then(|v| v.as_u64())
                        .unwrap_or(0) as u8;
                    bot.send(BotCmd::SwapSlots { src_zone: sz, src_slot: ss, dst_zone: dz, dst_slot: ds });
                }
                "container/click" => {
                    let sl = body.get("slot").and_then(|v| v.as_u64()).unwrap_or(0) as u8;
                    bot.send(BotCmd::ContainerClick(sl));
                }
                "container/open" => {
                    let cmd = body.get("command").and_then(|v| v.as_str()).unwrap_or("");
                    if !cmd.is_empty() {
                        bot.send(BotCmd::Chat(cmd.to_string()));
                    } else if let (Some(x), Some(y), Some(z)) = (
                        body.get("x").and_then(|v| v.as_i64()),
                        body.get("y").and_then(|v| v.as_i64()),
                        body.get("z").and_then(|v| v.as_i64()),
                    ) {
                        bot.send(BotCmd::OpenContainer(Some((x as i32, y as i32, z as i32))));
                    } else {
                        bot.send(BotCmd::OpenContainer(None));
                    }
                }
                "container/close" => bot.send(BotCmd::ContainerClose),
                "sign" => {
                    if body.get("cancel").and_then(|v| v.as_bool()).unwrap_or(false) {
                        bot.send(BotCmd::SignCancel);
                    } else {
                        let mut lines = [String::new(), String::new(), String::new(), String::new()];
                        if let Some(arr) = body.get("lines").and_then(|v| v.as_array()) {
                            for i in 0..4 {
                                if let Some(s) = arr.get(i).and_then(|x| x.as_str()) {
                                    lines[i] = s.to_string();
                                }
                            }
                        } else if let Some(t) = body.get("text").and_then(|v| v.as_str()) {
                            let st = bot.state.lock().unwrap();
                            lines = st.sign_editor.lines.clone();
                            let idx = st.sign_editor.input_line.clamp(0, 3) as usize;
                            lines[idx] = t.to_string();
                        }
                        bot.send(BotCmd::SignSubmit { lines });
                    }
                }
                "form" => {
                    if body.get("cancel").and_then(|v| v.as_bool()).unwrap_or(false) {
                        bot.send(BotCmd::FormRespond(None));
                    } else if let Some(resp) = body.get("response") {
                        bot.send(BotCmd::FormRespond(Some(resp.to_string())));
                    } else if let Some(idx) = body.get("buttonIndex").and_then(|v| v.as_i64()) {
                        bot.send(BotCmd::FormRespond(Some(idx.to_string())));
                    } else {
                        bot.send(BotCmd::FormRespond(None));
                    }
                }
                "sell" => bot.send(BotCmd::SellOnce),
                "pay" => bot.send(BotCmd::PayOnce),
                "autoreconnect" => {
                    bot.state.lock().unwrap().auto_reconnect = body.get("enabled").and_then(|v| v.as_bool()).unwrap_or(true);
                }
                "autoeat" => {
                    bot.state.lock().unwrap().auto_eat = body.get("enabled").and_then(|v| v.as_bool()).unwrap_or(true);
                }
                "afk" => {
                    bot.state.lock().unwrap().afk = body.get("enabled").and_then(|v| v.as_bool()).unwrap_or(false);
                }
                "autosell" => {
                    let mut st = bot.state.lock().unwrap();
                    if let Some(m) = body.get("mode").and_then(|v| v.as_str()) {
                        if m == "container" || m == "sell_axe" {
                            st.auto_sell_mode = m.to_string();
                        }
                    }
                    let en = body.get("enabled").and_then(|v| v.as_bool()).unwrap_or(st.auto_sell);
                    st.auto_sell = en;
                    st.sell_next_ms = 0;
                    if !en {
                        st.sell_phase = 0;
                        st.sell_session_open = false;
                        st.sell_placed_count = 0;
                        st.sell_next_cont_slot = 0;
                    }
                    let msg = if en {
                        if st.auto_sell_mode == "sell_axe" {
                            "Auto-Sell enabled (Mode 2: Sell Axe Hold + Crouch + Look Up + Offhand Eat)."
                        } else {
                            "Auto-Sell enabled (Mode 1: /sell GUI container)."
                        }
                    } else {
                        "Auto-Sell disabled."
                    };
                    st.push_chat(true, "AutoSell", msg, vec![]);
                }
                "autopay" => {
                    let mut st = bot.state.lock().unwrap();
                    let was_on = st.auto_pay;
                    if let Some(en) = body.get("enabled").and_then(|v| v.as_bool()) {
                        st.auto_pay = en;
                    }
                    if let Some(t) = body.get("target").and_then(|v| v.as_str()) {
                        st.auto_pay_target = t.trim().to_string();
                    }
                    if st.auto_pay && !st.auto_pay_target.is_empty() && (!was_on || st.auto_pay_next_ms == 0) {
                        // Never auto-pay immediately when toggling ON — schedule full 10-minute interval!
                        st.auto_pay_next_ms = chrono::Utc::now().timestamp_millis() + 10 * 60 * 1000;
                    }
                    let msg = if st.auto_pay {
                        if st.auto_pay_target.is_empty() {
                            "Auto-Pay enabled (set target username first).".to_string()
                        } else {
                            format!("Auto-Pay enabled -> {} (every 10m).", st.auto_pay_target)
                        }
                    } else {
                        "Auto-Pay disabled.".to_string()
                    };
                    st.push_chat(true, "AutoPay", &msg, vec![]);
                }
                "proxy" => {
                    let pid = body.get("proxyId").and_then(|v| v.as_str()).filter(|s| !s.is_empty());
                    let (_, label) = core.resolve_proxy(pid);
                    let mut st = bot.state.lock().unwrap();
                    st.proxy_id = pid.unwrap_or("").to_string();
                    st.proxy_label = label;
                    st.config.proxy_id = pid.map(String::from);
                }
                "pacing" => {
                    if let Ok(p) = serde_json::from_value::<BotPacing>(body.clone()) {
                        bot.state.lock().unwrap().pacing = p;
                    }
                }
                "safety" => {
                    if let Ok(sf) = serde_json::from_value::<BotSafety>(body.clone()) {
                        bot.state.lock().unwrap().safety = sf;
                    }
                }
                "automation" => {
                    if let Ok(au) = serde_json::from_value::<BotAutomation>(body.clone()) {
                        bot.state.lock().unwrap().automation = au;
                    }
                }
                "dig" => {
                    let act = body.get("action").and_then(|v| v.as_str()).unwrap_or("start");
                    let mut st = bot.state.lock().unwrap();
                    match act {
                        "pause" => st.quarry.pause("Paused manually"),
                        "resume" => st.quarry.resume(),
                        "stop" => {
                            core.team.leave("quarry", bot_id);
                            st.quarry.stop();
                            st.goto_target = None;
                            st.goto_goal = None;
                            st.path.clear();
                        }
                        _ => {
                            let cfg = serde_json::from_value::<QuarryConfig>(body.clone()).unwrap_or_default();
                            let (bx, by, bz, yaw) = (st.pos_x, st.pos_y, st.pos_z, st.yaw);
                            let (slot, total) = if cfg.team_mode {
                                core.team.join("quarry", bot_id)
                            } else {
                                core.team.leave("quarry", bot_id);
                                (0, 1)
                            };
                            st.goto_target = None;
                            st.goto_goal = None;
                            st.path.clear();
                            st.quarry.start_team(cfg, bx, by, bz, yaw, slot, total);
                        }
                    }
                }
                "autolava/start" => {
                    let cfg = serde_json::from_value::<AutoLavaConfig>(body.clone()).ok();
                    let mut st = bot.state.lock().unwrap();
                    let tm = cfg.as_ref().map(|c| c.team_mode).unwrap_or(st.autolava.config.team_mode);
                    if tm {
                        core.team.join("autolava", bot_id);
                    } else {
                        core.team.leave("autolava", bot_id);
                    }
                    st.goto_target = None;
                    st.goto_goal = None;
                    st.path.clear();
                    st.goto_stuck_ticks = 0;
                    st.goto_no_progress_ticks = 0;
                    st.autolava.start(cfg);
                }
                "autolava/stop" => {
                    core.team.leave("autolava", bot_id);
                    let mut st = bot.state.lock().unwrap();
                    st.autolava.stop();
                    st.goto_target = None;
                    st.goto_goal = None;
                    st.path.clear();
                    st.goto_stuck_ticks = 0;
                    st.goto_no_progress_ticks = 0;
                    st.pending_scoop = None;
                    if matches!(
                        st.auto_order.owner,
                        crate::features::OrderOwner::AutoLavaBucket
                            | crate::features::OrderOwner::AutoLavaDirt
                            | crate::features::OrderOwner::AutoLavaFood
                    ) {
                        st.auto_order.cancel();
                    }
                }
                "autolava/config" => {
                    if let Ok(cfg) = serde_json::from_value::<AutoLavaConfig>(body.clone()) {
                        bot.state.lock().unwrap().autolava.update_config(cfg);
                    }
                }
                "schematic/load" => {
                    let fname = body.get("fileName").and_then(|v| v.as_str()).unwrap_or("");
                    let dir = core.data_dir.join("schematics");
                    if let Err(e) = bot.state.lock().unwrap().schematic.load_file(&dir, fname) {
                        return err_json(400, e);
                    }
                }
                "schematic/rotate" => {
                    let rot = body.get("rotation").and_then(|v| v.as_i64()).unwrap_or(0) as i32;
                    bot.state.lock().unwrap().schematic.set_rotation(rot);
                }
                "schematic/origin" => {
                    let mut st = bot.state.lock().unwrap();
                    let x = body.get("x").and_then(|v| v.as_i64()).unwrap_or(st.pos_x.floor() as i64) as i32;
                    let y = body.get("y").and_then(|v| v.as_i64()).unwrap_or((st.pos_y - 1.62).floor() as i64) as i32;
                    let z = body.get("z").and_then(|v| v.as_i64()).unwrap_or(st.pos_z.floor() as i64) as i32;
                    let anc = body.get("cornerAnchor").and_then(|v| v.as_str()).map(String::from);
                    st.schematic.set_origin(x, y, z, anc);
                }
                "schematic/config" => {
                    if let Ok(cfg) = serde_json::from_value::<EasyPlaceConfig>(body.clone()) {
                        bot.state.lock().unwrap().schematic.update_config(cfg);
                    }
                }
                "schematic/start" => {
                    let mut st = bot.state.lock().unwrap();
                    if let Some(tm) = body.get("teamMode").and_then(|v| v.as_bool()) {
                        st.schematic.easyplace.team_mode = tm;
                    }
                    if st.schematic.easyplace.team_mode {
                        core.team.join("autobuild", bot_id);
                    } else {
                        core.team.leave("autobuild", bot_id);
                    }
                    st.goto_target = None;
                    st.goto_goal = None;
                    st.path.clear();
                    st.goto_stuck_ticks = 0;
                    st.goto_no_progress_ticks = 0;
                    st.autobuild_order_retry_ms = 0;
                    st.schematic.start();
                }
                "schematic/pause" => {
                    let mut st = bot.state.lock().unwrap();
                    st.schematic.pause();
                    st.goto_target = None;
                    st.goto_goal = None;
                    st.path.clear();
                    if st.auto_order.owner == crate::features::OrderOwner::AutoBuilder {
                        st.auto_order.cancel();
                    }
                }
                "schematic/stop" => {
                    core.team.leave("autobuild", bot_id);
                    let mut st = bot.state.lock().unwrap();
                    st.schematic.stop();
                    st.goto_target = None;
                    st.goto_goal = None;
                    st.path.clear();
                    st.pending_place = None;
                    if st.auto_order.owner == crate::features::OrderOwner::AutoBuilder {
                        st.auto_order.cancel();
                    }
                }
                "schematic/scan" | "schematic/materials" => {
                    let mats = bot.state.lock().unwrap().schematic.material_summary();
                    return ok_json(json!({ "ok": true, "materials": mats }));
                }
                _ => return err_json(404, format!("Route bot tidak dikenal: {}", sub)),
            }
            return ok_json(json!({ "ok": true }));
        }
    }

    err_json(404, format!("Route tidak ditemukan: {} {}", method, path))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn api_profile_auto_save_and_dedupe_roundtrip() {
        let dir = std::env::temp_dir().join(format!("isanc_api_prof_{}", uuid::Uuid::new_v4()));
        let core = IsancCore::new(dir.clone()).expect("core init");

        // 1) POST /api/profiles saves a new profile and writes profiles.json
        let p1 = json!({
            "name": "Donut Main",
            "host": "Donutsmp.net",
            "port": 19132,
            "username": "Isan5",
            "version": "1.26.60",
            "autoSell": true,
            "autoPay": true,
            "autoPayTarget": "Sannbets"
        })
        .to_string();
        let (st1, r1) = dispatch(&core, "POST", "/api/profiles", &p1);
        assert_eq!(st1, 200);
        let id1 = serde_json::from_str::<Value>(&r1).unwrap()["id"].as_str().unwrap().to_string();

        // 2) Calling /api/bot/connect with same (username, host, port) updates profile without duplicating
        let c1 = json!({
            "host": "donutsmp.net",
            "port": 19132,
            "username": "isan5",
            "autoSell": false
        })
        .to_string();
        // Note: connect may return 403 if temp dir has no license.dat, yet profile auto-save still runs cleanly!
        let _ = dispatch(&core, "POST", "/api/bot/connect", &c1);

        let (st_get, r_get) = dispatch(&core, "GET", "/api/profiles", "");
        assert_eq!(st_get, 200);
        let v_get: Value = serde_json::from_str(&r_get).unwrap();
        let arr = v_get["profiles"].as_array().unwrap();
        assert_eq!(arr.len(), 1);
        assert_eq!(arr[0]["id"].as_str().unwrap(), id1);
        assert_eq!(arr[0]["autoSell"].as_bool().unwrap(), false);
        assert_eq!(arr[0]["autoPayTarget"].as_str().unwrap(), "Sannbets");

        // 3) Delete cleans up cleanly
        let (st_del, _) = dispatch(&core, "DELETE", &format!("/api/profiles/{}", id1), "");
        assert_eq!(st_del, 200);
        assert!(core.store.read().unwrap().profiles.is_empty());

        core.shutdown();
        let _ = fs::remove_dir_all(&dir);
    }
}
