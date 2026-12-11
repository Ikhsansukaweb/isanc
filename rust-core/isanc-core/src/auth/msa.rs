use crate::auth::crypto::ClientKeypair;
use crate::world::skins::classic_steve_skin_rgba_64;
use anyhow::{bail, Context, Result};
use base64::engine::general_purpose::STANDARD;
use base64::Engine;
use chrono::Utc;
use rand::Rng;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::Path;
use std::time::Duration;
use uuid::Uuid;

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
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct CachedMsaToken {
    refresh_token: String,
    access_token: String,
    expires_at: i64,
}

/// Build an offline Bedrock login chain + clientData JWT (no Microsoft account needed).
pub fn build_offline_auth(username: &str, kp: &ClientKeypair) -> Result<AuthIdentity> {
    let pub_b64 = kp.public_x509_b64()?;
    let uuid = Uuid::new_v3(&Uuid::NAMESPACE_OID, format!("OfflinePlayer:{username}").as_bytes()).to_string();
    let now = Utc::now().timestamp();
    let hdr = serde_json::json!({ "alg": "ES384", "x5u": pub_b64 });
    let pay = serde_json::json!({
        "nbf": now - 60,
        "exp": now + 86400,
        "iat": now,
        "identityPublicKey": pub_b64,
        "extraData": {
            "displayName": username,
            "identity": uuid,
            "XUID": "",
            "titleId": "896928775"
        }
    });
    let jwt = kp.sign_jwt(&hdr, &pay)?;
    Ok(AuthIdentity {
        display_name: username.to_string(),
        uuid,
        xuid: String::new(),
        chain: vec![jwt],
    })
}

/// Full Microsoft Live Device-Code -> XBL -> XSTS -> Minecraft Bedrock Certificate Chain.
/// Surfaces MSA device code via `on_device_code` callback for the desktop UI banner!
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
        .map(|c| if c.is_ascii_alphanumeric() || c == '_' || c == '-' { c.to_ascii_lowercase() } else { '_' })
        .collect();
    let cache_path = cache_dir.join(format!("msa_{safe_name}.json"));

    let client_id = "0000000048183522"; // Official Minecraft Nintendo/Bedrock Live OAuth client ID
    let scope = "service::user.auth.xboxlive.com::MBI_SSL";

    let mut msa_access = String::new();
    let now = Utc::now().timestamp();

    // 1) Try cached refresh token first
    if let Ok(raw) = fs::read_to_string(&cache_path) {
        if let Ok(cached) = serde_json::from_str::<CachedMsaToken>(&raw) {
            if !cached.access_token.is_empty() && cached.expires_at > now + 120 {
                msa_access = cached.access_token;
            } else if !cached.refresh_token.is_empty() {
                let res = http
                    .post("https://login.live.com/oauth20_token.srf")
                    .form(&[
                        ("client_id", client_id),
                        ("grant_type", "refresh_token"),
                        ("refresh_token", cached.refresh_token.as_str()),
                        ("scope", scope),
                    ])
                    .send()
                    .await;
                if let Ok(r) = res {
                    if let Ok(j) = r.json::<serde_json::Value>().await {
                        if let Some(at) = j.get("access_token").and_then(|v| v.as_str()) {
                            let rt = j.get("refresh_token").and_then(|v| v.as_str()).unwrap_or(&cached.refresh_token);
                            let exp_in = j.get("expires_in").and_then(|v| v.as_i64()).unwrap_or(3600);
                            let _ = fs::create_dir_all(cache_dir);
                            let _ = fs::write(
                                &cache_path,
                                serde_json::to_string(&CachedMsaToken {
                                    refresh_token: rt.to_string(),
                                    access_token: at.to_string(),
                                    expires_at: Utc::now().timestamp() + exp_in,
                                })
                                .unwrap_or_default(),
                            );
                            msa_access = at.to_string();
                        }
                    }
                }
            }
        }
    }

    // 2) If no cached token, run Device Code OAuth flow
    if msa_access.is_empty() {
        let dc_resp: serde_json::Value = http
            .post("https://login.live.com/oauth20_connect.srf")
            .form(&[
                ("client_id", client_id),
                ("scope", scope),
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
            .unwrap_or("https://microsoft.com/link")
            .to_string();
        let interval = dc_resp.get("interval").and_then(|v| v.as_u64()).unwrap_or(5).max(3);

        on_device_code(MsaDeviceCode {
            user_code,
            verification_uri,
        });

        for _ in 0..60 {
            tokio::time::sleep(Duration::from_secs(interval)).await;
            let poll: serde_json::Value = http
                .post("https://login.live.com/oauth20_token.srf")
                .form(&[
                    ("client_id", client_id),
                    ("grant_type", "urn:ietf:params:oauth:grant-type:device_code"),
                    ("device_code", device_code.as_str()),
                ])
                .send()
                .await?
                .json()
                .await?;
            if let Some(at) = poll.get("access_token").and_then(|v| v.as_str()) {
                let rt = poll.get("refresh_token").and_then(|v| v.as_str()).unwrap_or("");
                let exp_in = poll.get("expires_in").and_then(|v| v.as_i64()).unwrap_or(3600);
                let _ = fs::create_dir_all(cache_dir);
                let _ = fs::write(
                    &cache_path,
                    serde_json::to_string(&CachedMsaToken {
                        refresh_token: rt.to_string(),
                        access_token: at.to_string(),
                        expires_at: Utc::now().timestamp() + exp_in,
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
    let xbl_resp: serde_json::Value = http
        .post("https://user.auth.xboxlive.com/user/authenticate")
        .header("x-xbl-contract-version", "1")
        .json(&serde_json::json!({
            "RelyingParty": "http://auth.xboxlive.com",
            "TokenType": "JWT",
            "Properties": {
                "AuthMethod": "RPS",
                "SiteName": "user.auth.xboxlive.com",
                "RpsTicket": format!("t={msa_access}")
            }
        }))
        .send()
        .await?
        .json()
        .await?;
    let xbl_token = xbl_resp
        .get("Token")
        .and_then(|v| v.as_str())
        .context("XBL Token kosong")?;

    // 4) XSTS Token for Minecraft Bedrock Multiplayer
    let xsts_resp: serde_json::Value = http
        .post("https://xsts.auth.xboxlive.com/xsts/authorize")
        .header("x-xbl-contract-version", "1")
        .json(&serde_json::json!({
            "RelyingParty": "https://multiplayer.minecraft.net/",
            "TokenType": "JWT",
            "Properties": {
                "SandboxId": "RETAIL",
                "UserTokens": [xbl_token]
            }
        }))
        .send()
        .await?
        .json()
        .await?;
    let xsts_token = xsts_resp
        .get("Token")
        .and_then(|v| v.as_str())
        .context("XSTS Token kosong")?;
    let uhs = xsts_resp
        .pointer("/DisplayClaims/xui/0/uhs")
        .and_then(|v| v.as_str())
        .context("XSTS UHS kosong")?;

    // 5) Minecraft Bedrock Certificate Chain (/authentication)
    let pub_b64 = kp.public_x509_b64()?;
    let mc_resp: serde_json::Value = http
        .post("https://multiplayer.minecraft.net/authentication")
        .header("Authorization", format!("XBL3.0 x={uhs};{xsts_token}"))
        .header("User-Agent", "MCPE/UWP")
        .header("Client-Version", "1.26.60")
        .json(&serde_json::json!({ "identityPublicKey": pub_b64 }))
        .send()
        .await?
        .json()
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

    Ok(AuthIdentity {
        display_name,
        uuid,
        xuid,
        chain,
    })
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
    let rand_id: i64 = rand::thread_rng().gen_range(1_000_000..9_000_000_000);
    let dev_id = Uuid::new_v4().to_string();
    let self_signed_id = Uuid::new_v4().to_string();
    let playfab_id: String = Uuid::new_v4().simple().to_string().chars().take(16).collect();
    let geom_patch = STANDARD.encode(r#"{"geometry":{"default":"geometry.humanoid.custom"}}"#);

    let hdr = serde_json::json!({ "alg": "ES384", "x5u": pub_b64 });
    let pay = serde_json::json!({
        "AnimatedImageData": [],
        "ArmSize": "wide",
        "CapeData": "",
        "CapeId": "",
        "CapeImageHeight": 0,
        "CapeImageWidth": 0,
        "CapeOnClassicSkin": false,
        "ClientRandomId": rand_id,
        "CompatibleWithClientSideChunkGen": false,
        "CurrentInputMode": 1,
        "DefaultInputMode": 1,
        "DeviceId": dev_id,
        "DeviceModel": "PC",
        "DeviceOS": 7,
        "FilterProfanity": false,
        "GameVersion": version,
        "GraphicsMode": 1,
        "GuiScale": -1,
        "IsEditorMode": false,
        "LanguageCode": "en_US",
        "MaxViewDistance": 0,
        "MemoryTier": 0,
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
        "SkinColor": "#0",
        "SkinData": skin_b64,
        "SkinGeometryData": "",
        "SkinGeometryDataEngineVersion": STANDARD.encode("1.14.0"),
        "SkinId": format!("isanc_steve_{playfab_id}"),
        "SkinImageHeight": 64,
        "SkinImageWidth": 64,
        "SkinResourcePatch": geom_patch,
        "ThirdPartyName": gamertag,
        "TrustedSkin": true,
        "UIProfile": 0
    });

    kp.sign_jwt(&hdr, &pay)
}
