use crate::auth::crypto::ClientKeypair;
use crate::world::skins::classic_steve_skin_rgba_64;
use anyhow::{bail, Context, Result};
use base64::engine::general_purpose::STANDARD;
use base64::Engine;
use chrono::Utc;
use obfstr::obfstr;
use rand::Rng;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::Path;
use std::time::Duration;
use uuid::Uuid;

// Official Mojang Bedrock root public key (decrypted at runtime from obfstr!)
fn mojang_root_pubkey() -> String {
    obfstr!("MHYwEAYHKoZIzj0CAQYFK4EEACIDYgAECRXueJeTDqNRRgJi/vlRufByu/2G0i2Ebt6YMar5QX/R0DIIyrJMcUpruK4QveTfogST2QrXafnGm7QpSWRivYUuFUic7J4sP25i+51sL2cA6hM/H7C2L24wL2s8zB1M").to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MsaDeviceCode {
    pub user_code: String,
    pub verification_uri: String,
}

#[derive(Debug, Clone)]
pub struct AuthIdentity {
    pub display_name: String,
    pub uuid: String,
    pub xuid: String,
    pub chain: Vec<String>,
    pub client_identity_jwt: String,
    pub multiplayer_token: String,
    pub offline: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct CachedMsaToken {
    refresh_token: String,
    access_token: String,
    expires_at: i64,
    #[serde(default)]
    client_id: String,
}

/// Build an offline Bedrock login chain + self-signed OIDC multiplayerToken (no Microsoft account needed).
pub fn build_offline_auth(username: &str, kp: &ClientKeypair) -> Result<AuthIdentity> {
    let pub_b64 = kp.public_x509_b64()?;
    let uuid = Uuid::new_v3(&Uuid::NAMESPACE_OID, format!("OfflinePlayer:{username}").as_bytes()).to_string();
    let now = Utc::now().timestamp();
    let hdr = serde_json::json!({ "alg": "ES384", "x5u": pub_b64 });

    let legacy_pay = serde_json::json!({
        "nbf": now - 60,
        "exp": now + 86400,
        "iat": now,
        "iss": "self",
        "certificateAuthority": true,
        "identityPublicKey": pub_b64,
        "extraData": {
            "displayName": username,
            "identity": uuid,
            "XUID": "0",
            "titleId": "89692877"
        }
    });
    let legacy_jwt = kp.sign_jwt(&hdr, &legacy_pay)?;

    let oidc_pay = serde_json::json!({
        "nbf": now - 60,
        "exp": now + 3600,
        "iat": now,
        "iss": "self",
        "aud": obfstr!("api://auth-minecraft-services/multiplayer"),
        "cpk": pub_b64,
        "xid": "0",
        "xname": username,
        "identity": uuid,
        "leguuid": uuid,
        "mid": ""
    });
    let multiplayer_token = kp.sign_jwt(&hdr, &oidc_pay)?;

    Ok(AuthIdentity {
        display_name: username.to_string(),
        uuid,
        xuid: "0".into(),
        chain: vec![legacy_jwt.clone()],
        client_identity_jwt: legacy_jwt,
        multiplayer_token,
        offline: true,
    })
}

fn safe_cache_username(username: &str) -> String {
    username
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' || c == '-' {
                c.to_ascii_lowercase()
            } else {
                '_'
            }
        })
        .collect()
}

/// Import an account token pasted by the user into `cache_dir/msa_<user>.json`.
/// Accepts:
/// 1) Native `msa_<user>.json` JSON (`{"refresh_token":"...","access_token":"...","expires_at":...}`)
/// 2) Legacy prismarine-auth `*_live-cache.json` JSON (`{"token":{"refresh_token":"...",...}}`)
/// 3) Raw Microsoft Live `refresh_token` string (e.g. `M.C5...` / `M.R3...`)
/// 4) Base64-encoded JSON of (1) or (2)
pub fn import_account_token(username: &str, cache_dir: &Path, raw_input: &str) -> Result<()> {
    let trimmed = raw_input.trim();
    if trimmed.is_empty() {
        bail!("Account token kosong");
    }

    // Try JSON directly, or base64-decoded JSON
    let parsed_json: Option<serde_json::Value> = serde_json::from_str::<serde_json::Value>(trimmed)
        .ok()
        .or_else(|| {
            STANDARD
                .decode(trimmed.as_bytes())
                .ok()
                .and_then(|bytes| serde_json::from_slice::<serde_json::Value>(&bytes).ok())
        });

    let cached = if let Some(v) = parsed_json {
        let tok = v.get("token").unwrap_or(&v);
        let rt = tok
            .get("refresh_token")
            .or_else(|| tok.get("refreshToken"))
            .and_then(|x| x.as_str())
            .unwrap_or("")
            .trim()
            .to_string();
        let at = tok
            .get("access_token")
            .or_else(|| tok.get("accessToken"))
            .and_then(|x| x.as_str())
            .unwrap_or("")
            .trim()
            .to_string();
        let exp_at = if let Some(ea) = tok.get("expires_at").or_else(|| tok.get("expiresAt")).and_then(|x| x.as_i64()) {
            ea
        } else {
            let exp_in = tok.get("expires_in").and_then(|x| x.as_i64()).unwrap_or(0);
            let obtained_ms = tok.get("obtainedOn").and_then(|x| x.as_i64()).unwrap_or(0);
            if obtained_ms > 0 { obtained_ms / 1000 + exp_in } else { 0 }
        };
        if rt.is_empty() && at.is_empty() {
            bail!("JSON tidak mengandung refresh_token atau access_token");
        }
        let cid = tok
            .get("client_id")
            .or_else(|| tok.get("clientId"))
            .and_then(|x| x.as_str())
            .unwrap_or("")
            .to_string();
        CachedMsaToken {
            refresh_token: rt,
            access_token: at,
            expires_at: exp_at,
            client_id: cid,
        }
    } else {
        // Treat raw single-line string as Microsoft refresh_token
        if trimmed.len() < 16 || trimmed.contains(char::is_whitespace) {
            bail!("Format token tidak dikenal (paste isi JSON live-cache/msa atau refresh_token)");
        }
        CachedMsaToken {
            refresh_token: trimmed.to_string(),
            access_token: String::new(),
            expires_at: 0,
            client_id: String::new(),
        }
    };

    let safe = safe_cache_username(username);
    fs::create_dir_all(cache_dir)?;
    let path = cache_dir.join(format!("msa_{safe}.json"));
    fs::write(&path, serde_json::to_string(&cached)?)?;
    Ok(())
}

/// Export cached Microsoft account token JSON so user can copy/paste it onto another PC.
pub fn export_account_token(username: &str, cache_dir: &Path) -> Option<String> {
    let c = load_cached_msa_token(username, cache_dir)?;
    serde_json::to_string(&c).ok()
}

/// Try reading a cached refresh/access token from either native `auth_cache/msa_<user>.json`
/// OR legacy prismarine-auth `data/auth/<user>/*_live-cache.json` (case-insensitive folder match!).
fn load_cached_msa_token(username: &str, cache_dir: &Path) -> Option<CachedMsaToken> {
    let safe_name = safe_cache_username(username);
    let native_path = cache_dir.join(format!("msa_{safe_name}.json"));
    if let Ok(raw) = fs::read_to_string(&native_path) {
        if let Ok(c) = serde_json::from_str::<CachedMsaToken>(&raw) {
            if !c.refresh_token.is_empty() || !c.access_token.is_empty() {
                return Some(c);
            }
        }
    }

    // Fallback: import legacy prismarine-auth `data/auth/<username>/*_live-cache.json`
    let data_dir = cache_dir.parent()?;
    let legacy_root = data_dir.join("auth");
    let target_low = username.trim().to_ascii_lowercase();
    if let Ok(rd) = fs::read_dir(&legacy_root) {
        for ent in rd.flatten() {
            let p = ent.path();
            if !p.is_dir() {
                continue;
            }
            let dir_nm = p
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            if dir_nm != target_low && dir_nm != safe_name {
                continue;
            }
            if let Ok(files) = fs::read_dir(&p) {
                for f in files.flatten() {
                    let fp = f.path();
                    let fname = fp.file_name().and_then(|s| s.to_str()).unwrap_or("");
                    if !fname.ends_with("_live-cache.json") {
                        continue;
                    }
                    if let Ok(raw) = fs::read_to_string(&fp) {
                        if let Ok(v) = serde_json::from_str::<serde_json::Value>(&raw) {
                            let tok = v.get("token").unwrap_or(&v);
                            let rt = tok.get("refresh_token").and_then(|x| x.as_str()).unwrap_or("");
                            let at = tok.get("access_token").and_then(|x| x.as_str()).unwrap_or("");
                            let exp_in = tok.get("expires_in").and_then(|x| x.as_i64()).unwrap_or(0);
                            let obtained_ms = tok.get("obtainedOn").and_then(|x| x.as_i64()).unwrap_or(0);
                            let expires_at = if obtained_ms > 0 {
                                obtained_ms / 1000 + exp_in
                            } else {
                                0
                            };
                            if !rt.is_empty() || !at.is_empty() {
                                return Some(CachedMsaToken {
                                    refresh_token: rt.to_string(),
                                    access_token: at.to_string(),
                                    expires_at,
                                    // prismarine-auth legacy tokens use Nintendo Switch client ID
                                    client_id: obfstr!("00000000441cc96b").to_string(),
                                });
                            }
                        }
                    }
                }
            }
        }
    }
    None
}

/// POST JSON with automatic retry on transient HTTP 429/5xx or empty/non-JSON responses
/// (avoids opaque reqwest `error decoding response body` on Xbox/PlayFab/Minecraft auth bursts).
async fn post_json_retry(
    http: &reqwest::Client,
    url: &str,
    headers: &[(&str, &str)],
    payload: &serde_json::Value,
    label: &str,
) -> Result<serde_json::Value> {
    let mut last_err = String::new();
    for attempt in 0..3u32 {
        if attempt > 0 {
            tokio::time::sleep(Duration::from_millis(750 * attempt as u64)).await;
        }
        let mut req = http.post(url).json(payload);
        for &(k, v) in headers {
            req = req.header(k, v);
        }
        match req.send().await {
            Ok(resp) => {
                let status = resp.status();
                let text = resp.text().await.unwrap_or_default();
                if let Ok(val) = serde_json::from_str::<serde_json::Value>(&text) {
                    if status.is_success() || (status.as_u16() < 500 && status.as_u16() != 429) {
                        return Ok(val);
                    }
                    last_err = format!("{label} HTTP {status}: {text}");
                } else {
                    let snip: String = text.chars().take(160).collect();
                    last_err = format!("{label} HTTP {status} non-JSON response: {snip}");
                }
            }
            Err(e) => {
                last_err = format!("{label} network error: {e}");
            }
        }
    }
    bail!("{last_err}")
}

async fn request_xsts(
    http: &reqwest::Client,
    xbl_token: &str,
    relying_party: &str,
) -> Result<(String, String)> {
    let payload = serde_json::json!({
        "RelyingParty": relying_party,
        "TokenType": "JWT",
        "Properties": {
            "SandboxId": "RETAIL",
            "UserTokens": [xbl_token]
        }
    });
    let xsts_url = obfstr!("https://xsts.auth.xboxlive.com/xsts/authorize").to_string();
    let xbl_ver_hdr = obfstr!("x-xbl-contract-version").to_string();
    let resp = post_json_retry(
        http,
        &xsts_url,
        &[(xbl_ver_hdr.as_str(), "1")],
        &payload,
        &format!("XSTS ({relying_party})"),
    )
    .await?;
    let token = resp
        .get("Token")
        .and_then(|v| v.as_str())
        .with_context(|| format!("XSTS Token kosong ({relying_party}): {resp}"))?
        .to_string();
    let uhs = resp
        .pointer("/DisplayClaims/xui/0/uhs")
        .and_then(|v| v.as_str())
        .with_context(|| format!("XSTS UHS kosong ({relying_party})"))?
        .to_string();
    Ok((token, uhs))
}

/// Full Microsoft Live Device-Code -> XBL -> XSTS -> PlayFab -> Minecraft Services Multiplayer Token
/// + Legacy Mojang Certificate Chain. Required for Bedrock 1.26.60 & NetherNet HTTP (`a=identity`).
pub async fn authenticate_xbox_live<F>(
    username: &str,
    cache_dir: &Path,
    kp: &ClientKeypair,
    mut on_device_code: F,
) -> Result<AuthIdentity>
where
    F: FnMut(MsaDeviceCode),
{
    let http = reqwest::Client::builder()
        .timeout(Duration::from_secs(20))
        .build()?;

    let safe_name: String = username
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' || c == '-' {
                c.to_ascii_lowercase()
            } else {
                '_'
            }
        })
        .collect();
    let cache_path = cache_dir.join(format!("msa_{safe_name}.json"));

    let client_id_switch = obfstr!("00000000441cc96b").to_string(); // Official Minecraft Nintendo Switch (prismarine-auth compatible!)
    let client_id_bedrock = obfstr!("0000000048183522").to_string(); // Official Minecraft Bedrock Live OAuth
    let client_id = client_id_switch.as_str();
    let scope = obfstr!("service::user.auth.xboxlive.com::MBI_SSL").to_string();
    let live_token_url = obfstr!("https://login.live.com/oauth20_token.srf").to_string();
    let live_connect_url = obfstr!("https://login.live.com/oauth20_connect.srf").to_string();

    let mut msa_access = String::new();
    let now = Utc::now().timestamp();

    // 1) Try cached token (native auth_cache/ OR legacy prismarine-auth data/auth/<user>/)
    if let Some(cached) = load_cached_msa_token(username, cache_dir) {
        if !cached.access_token.is_empty() && cached.expires_at > now + 120 {
            msa_access = cached.access_token;
        } else if !cached.refresh_token.is_empty() {
            // Try saved client_id first, then Nintendo Switch (legacy prismarine-auth) and Bedrock client IDs
            let mut candidates: Vec<&str> = Vec::with_capacity(3);
            if !cached.client_id.is_empty() {
                candidates.push(cached.client_id.as_str());
            }
            if !candidates.contains(&client_id_switch.as_str()) {
                candidates.push(client_id_switch.as_str());
            }
            if !candidates.contains(&client_id_bedrock.as_str()) {
                candidates.push(client_id_bedrock.as_str());
            }
            for cid in candidates {
                let res = http
                    .post(&live_token_url)
                    .form(&[
                        ("client_id", cid),
                        ("grant_type", "refresh_token"),
                        ("refresh_token", cached.refresh_token.as_str()),
                        ("scope", scope.as_str()),
                    ])
                    .send()
                    .await;
                if let Ok(r) = res {
                    if let Ok(j) = r.json::<serde_json::Value>().await {
                        if let Some(at) = j.get("access_token").and_then(|v| v.as_str()) {
                            let rt = j
                                .get("refresh_token")
                                .and_then(|v| v.as_str())
                                .unwrap_or(&cached.refresh_token);
                            let exp_in = j.get("expires_in").and_then(|v| v.as_i64()).unwrap_or(3600);
                            let _ = fs::create_dir_all(cache_dir);
                            let _ = fs::write(
                                &cache_path,
                                serde_json::to_string(&CachedMsaToken {
                                    refresh_token: rt.to_string(),
                                    access_token: at.to_string(),
                                    expires_at: Utc::now().timestamp() + exp_in,
                                    client_id: cid.to_string(),
                                })
                                .unwrap_or_default(),
                            );
                            msa_access = at.to_string();
                            break;
                        }
                    }
                }
            }
        }
    }

    // 2) If no cached token, run Device Code OAuth flow
    if msa_access.is_empty() {
        let dc_resp: serde_json::Value = http
            .post(&live_connect_url)
            .form(&[
                ("client_id", client_id),
                ("scope", scope.as_str()),
                ("response_type", "device_code"),
            ])
            .send()
            .await
            .context("MSA device_code request gagal")?
            .json()
            .await?;

        let device_code = dc_resp
            .get("device_code")
            .and_then(|v| v.as_str())
            .context("MSA tidak mengembalikan device_code")?
            .to_string();
        let user_code = dc_resp
            .get("user_code")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        let verification_uri = dc_resp
            .get("verification_uri")
            .and_then(|v| v.as_str())
            .unwrap_or(obfstr!("https://microsoft.com/link"))
            .to_string();
        let interval = dc_resp
            .get("interval")
            .and_then(|v| v.as_u64())
            .unwrap_or(5)
            .max(3);

        on_device_code(MsaDeviceCode {
            user_code,
            verification_uri,
        });

        let dc_grant = obfstr!("urn:ietf:params:oauth:grant-type:device_code").to_string();
        for _ in 0..60 {
            tokio::time::sleep(Duration::from_secs(interval)).await;
            let poll: serde_json::Value = http
                .post(&live_token_url)
                .form(&[
                    ("client_id", client_id),
                    ("grant_type", dc_grant.as_str()),
                    ("device_code", device_code.as_str()),
                ])
                .send()
                .await?
                .json()
                .await?;
            if let Some(at) = poll.get("access_token").and_then(|v| v.as_str()) {
                let rt = poll
                    .get("refresh_token")
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                let exp_in = poll.get("expires_in").and_then(|v| v.as_i64()).unwrap_or(3600);
                let _ = fs::create_dir_all(cache_dir);
                let _ = fs::write(
                    &cache_path,
                    serde_json::to_string(&CachedMsaToken {
                        refresh_token: rt.to_string(),
                        access_token: at.to_string(),
                        expires_at: Utc::now().timestamp() + exp_in,
                        client_id: client_id.to_string(),
                    })
                    .unwrap_or_default(),
                );
                msa_access = at.to_string();
                break;
            }
            let err_code = poll.get("error").and_then(|v| v.as_str()).unwrap_or("");
            if err_code != "authorization_pending" && err_code != "slow_down" {
                bail!("MSA login gagal: {}", err_code);
            }
        }
        if msa_access.is_empty() {
            bail!("MSA Device Code login timeout");
        }
    }

    // 3) Xbox Live User Token
    let xbl_rp = obfstr!("http://auth.xboxlive.com").to_string();
    let xbl_site = obfstr!("user.auth.xboxlive.com").to_string();
    let xbl_url = obfstr!("https://user.auth.xboxlive.com/user/authenticate").to_string();
    let xbl_hdr = obfstr!("x-xbl-contract-version").to_string();
    let xbl_payload = serde_json::json!({
        "RelyingParty": xbl_rp,
        "TokenType": "JWT",
        "Properties": {
            "AuthMethod": "RPS",
            "SiteName": xbl_site,
            "RpsTicket": format!("t={msa_access}")
        }
    });
    let xbl_resp = post_json_retry(
        &http,
        &xbl_url,
        &[(xbl_hdr.as_str(), "1")],
        &xbl_payload,
        "XBL Authenticate",
    )
    .await?;
    let xbl_token = xbl_resp
        .get("Token")
        .and_then(|v| v.as_str())
        .context("XBL Token kosong")?;

    // 4A) XSTS Token for Minecraft Bedrock Legacy Chain
    let mc_rp = obfstr!("https://multiplayer.minecraft.net/").to_string();
    let (xsts_mc, uhs_mc) = request_xsts(&http, xbl_token, &mc_rp).await?;

    // 5A) Minecraft Bedrock Certificate Chain (/authentication)
    let pub_b64 = kp.public_x509_b64()?;
    let auth_hdr = format!("XBL3.0 x={uhs_mc};{xsts_mc}");
    let mc_auth_url = obfstr!("https://multiplayer.minecraft.net/authentication").to_string();
    let mc_ua = obfstr!("MCPE/UWP").to_string();
    let mc_payload = serde_json::json!({ "identityPublicKey": pub_b64 });
    let mc_resp = post_json_retry(
        &http,
        &mc_auth_url,
        &[
            ("Authorization", auth_hdr.as_str()),
            ("User-Agent", mc_ua.as_str()),
            ("Client-Version", "1.26.60"),
        ],
        &mc_payload,
        "Minecraft Authentication",
    )
    .await?;

    let chain: Vec<String> = mc_resp
        .get("chain")
        .and_then(|v| v.as_array())
        .context("Minecraft authentication tidak mengembalikan chain")?
        .iter()
        .filter_map(|v| v.as_str().map(String::from))
        .collect();
    if chain.is_empty() {
        bail!("Minecraft certificate chain kosong");
    }

    // 4B & 5B) PlayFab + Minecraft Services -> Signed Multiplayer Token (REQUIRED by NetherNet HTTP a=identity!)
    let multiplayer_token = fetch_multiplayer_token(&http, xbl_token, &pub_b64)
        .await
        .unwrap_or_default();

    // Extract gamertag, uuid, xuid from last JWT in chain
    let mut display_name = username.to_string();
    let mut uuid = Uuid::new_v4().to_string();
    let mut xuid = String::new();
    if let Some(last_jwt) = chain.last() {
        let parts: Vec<&str> = last_jwt.split('.').collect();
        if parts.len() >= 2 {
            if let Ok(raw) = base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(parts[1]) {
                if let Ok(pay) = serde_json::from_slice::<serde_json::Value>(&raw) {
                    if let Some(dn) = pay.pointer("/extraData/displayName").and_then(|v| v.as_str()) {
                        display_name = dn.to_string();
                    }
                    if let Some(id) = pay.pointer("/extraData/identity").and_then(|v| v.as_str()) {
                        uuid = id.to_string();
                    }
                    if let Some(x) = pay.pointer("/extraData/XUID").and_then(|v| v.as_str()) {
                        xuid = x.to_string();
                    }
                }
            }
        }
    }

    // Build client identity chain link JWT (matching bedrock-protocol/src/handshake/login.js)
    let hdr = serde_json::json!({ "alg": "ES384", "x5u": pub_b64 });
    let link_pay = serde_json::json!({
        "identityPublicKey": mojang_root_pubkey(),
        "certificateAuthority": true
    });
    let client_identity_jwt = kp.sign_jwt(&hdr, &link_pay)?;

    Ok(AuthIdentity {
        display_name,
        uuid,
        xuid,
        chain,
        client_identity_jwt,
        multiplayer_token,
        offline: false,
    })
}

async fn fetch_multiplayer_token(
    http: &reqwest::Client,
    xbl_token: &str,
    pub_b64: &str,
) -> Result<String> {
    // 1. XSTS for PlayFab
    let pf_rp = obfstr!("https://b980a380.minecraft.playfabapi.com/").to_string();
    let (xsts_pf, uhs_pf) = request_xsts(http, xbl_token, &pf_rp).await?;

    // 2. PlayFab LoginWithXbox -> SessionTicket
    let pf_title = obfstr!("20CA2").to_string();
    let pf_payload = serde_json::json!({
        "CreateAccount": true,
        "EncryptedRequest": null,
        "InfoRequestParameters": {
            "GetCharacterInventories": false,
            "GetCharacterList": false,
            "GetPlayerProfile": true,
            "GetPlayerStatistics": false,
            "GetTitleData": false,
            "GetUserAccountInfo": true,
            "GetUserData": false,
            "GetUserInventory": false,
            "GetUserReadOnlyData": false,
            "GetUserVirtualCurrency": false,
            "PlayerStatisticNames": null,
            "ProfileConstraints": null,
            "TitleDataKeys": null,
            "UserDataKeys": null,
            "UserReadOnlyDataKeys": null
        },
        "PlayerSecret": null,
        "TitleId": pf_title,
        "XboxToken": format!("XBL3.0 x={uhs_pf};{xsts_pf}")
    });
    let pf_url = obfstr!("https://20ca2.playfabapi.com/Client/LoginWithXbox").to_string();
    let pf_resp = post_json_retry(
        http,
        &pf_url,
        &[],
        &pf_payload,
        "PlayFab LoginWithXbox",
    )
    .await?;

    let session_ticket = pf_resp
        .pointer("/data/SessionTicket")
        .and_then(|v| v.as_str())
        .context("PlayFab SessionTicket kosong")?;

    // 3. Minecraft Services session/start -> authorizationHeader (mcToken)
    let mcs_payload = serde_json::json!({
        "device": {
            "applicationType": "MinecraftPE",
            "gameVersion": "1.26.60",
            "id": Uuid::new_v4().to_string(),
            "memory": "8589934592",
            "platform": "Windows10",
            "playFabTitleId": pf_title,
            "storePlatform": "uwp.store",
            "type": "Windows10"
        },
        "user": {
            "token": session_ticket,
            "tokenType": "PlayFab"
        }
    });
    let mcs_session_url = obfstr!("https://authorization.franchise.minecraft-services.net/api/v1.0/session/start").to_string();
    let mcs_resp = post_json_retry(
        http,
        &mcs_session_url,
        &[],
        &mcs_payload,
        "Minecraft Services session/start",
    )
    .await?;

    let mc_token = mcs_resp
        .pointer("/result/authorizationHeader")
        .and_then(|v| v.as_str())
        .context("Minecraft Services authorizationHeader kosong")?;

    // 4. Minecraft Services multiplayer/session/start -> signedToken (multiplayerToken JWT)
    let mp_payload = serde_json::json!({ "publicKey": pub_b64 });
    let mcs_mp_url = obfstr!("https://authorization.franchise.minecraft-services.net/api/v1.0/multiplayer/session/start").to_string();
    let mp_ua = obfstr!("libhttpclient/1.0.0.0").to_string();
    let mp_resp = post_json_retry(
        http,
        &mcs_mp_url,
        &[
            ("Accept", "*/*"),
            ("Authorization", mc_token),
            ("User-Agent", mp_ua.as_str()),
            ("Accept-Language", "en-US"),
        ],
        &mp_payload,
        "Minecraft Services multiplayer/session/start",
    )
    .await?;

    let signed_token = mp_resp
        .pointer("/result/signedToken")
        .or_else(|| mp_resp.get("signedToken"))
        .and_then(|v| v.as_str())
        .context("Minecraft Services multiplayer signedToken kosong")?;

    Ok(signed_token.to_string())
}

/// Build the signed Bedrock `clientData` JWT with a crisp 64x64 Classic Steve skin.
pub fn build_client_data_jwt(
    kp: &ClientKeypair,
    gamertag: &str,
    host: &str,
    port: u16,
    version: &str,
) -> Result<String> {
    let pub_b64 = kp.public_x509_b64()?;
    let skin_rgba = classic_steve_skin_rgba_64();
    let skin_b64 = STANDARD.encode(&skin_rgba);
    let mut rng = rand::thread_rng();
    let client_random_id: i64 = rng.gen_range(1_000_000_000..9_000_000_000);
    let device_id = Uuid::new_v4().to_string();
    let self_signed_id = Uuid::new_v4().to_string();
    let playfab_id = format!("{:016x}", rng.gen::<u64>());

    let hdr = serde_json::json!({ "alg": "ES384", "x5u": pub_b64 });
    let pay = serde_json::json!({
        "AnimatedImageData": [],
        "ArmSize": "wide",
        "CapeData": "",
        "CapeId": "",
        "CapeImageHeight": 0,
        "CapeImageWidth": 0,
        "CapeOnClassicSkin": false,
        "ClientRandomId": client_random_id,
        "CompatibleWithClientSideChunkGen": false,
        "CurrentInputMode": 1,
        "DefaultInputMode": 1,
        "DeviceId": device_id,
        "DeviceModel": "ISANC-Native",
        "DeviceOS": 7,
        "GameVersion": version,
        "GraphicsMode": 1,
        "GuiScale": 0,
        "IsEditorMode": false,
        "LanguageCode": "en_US",
        "MaxViewDistance": 96,
        "MemoryTier": 4,
        "OverrideSkin": false,
        "PersonaPieces": [],
        "PersonaSkin": false,
        "PieceTintColors": [],
        "PlatformOfflineId": "",
        "PlatformOnlineId": "",
        "PlatformType": 0,
        "PlayFabId": playfab_id,
        "PremiumSkin": false,
        "SelfSignedId": self_signed_id,
        "ServerAddress": format!("{host}:{port}"),
        "SkinAnimationData": "",
        "SkinColor": "#c69674",
        "SkinData": skin_b64,
        "SkinGeometryData": STANDARD.encode(r#"{"format_version":"1.12.0","minecraft:geometry":[]}"#),
        "SkinGeometryDataEngineVersion": STANDARD.encode("1.21.0"),
        "SkinId": format!("Custom_{self_signed_id}"),
        "SkinImageHeight": 64,
        "SkinImageWidth": 64,
        "SkinResourcePatch": STANDARD.encode(r#"{"geometry":{"default":"geometry.humanoid.custom"}}"#),
        "ThirdPartyName": gamertag,
        "TrustedSkin": true,
        "UIProfile": 0
    });
    kp.sign_jwt(&hdr, &pay)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn account_token_import_and_export_all_formats() {
        let dir = std::env::temp_dir().join(format!("isanc_tok_test_{}", Uuid::new_v4()));
        // 1. Legacy prismarine live-cache JSON
        let prism = r#"{"token":{"refresh_token":"M.C511_TEST_REFRESH_1","access_token":"EY_ACC_1","expires_in":3600,"obtainedOn":1700000000000}}"#;
        import_account_token("TestUser1", &dir, prism).expect("import prismarine json");
        let exp1 = export_account_token("testuser1", &dir).expect("export 1");
        assert!(exp1.contains("M.C511_TEST_REFRESH_1"));

        // 2. Native JSON roundtrip
        import_account_token("TestUser2", &dir, &exp1).expect("import native json");
        let exp2 = export_account_token("TestUser2", &dir).expect("export 2");
        assert!(exp2.contains("M.C511_TEST_REFRESH_1"));

        // 3. Raw refresh_token string
        import_account_token("TestUser3", &dir, "M.R3_RAW_TOKEN_1234567890").expect("import raw");
        let exp3 = export_account_token("testuser3", &dir).expect("export 3");
        assert!(exp3.contains("M.R3_RAW_TOKEN_1234567890"));

        let _ = fs::remove_dir_all(&dir);
    }
}
