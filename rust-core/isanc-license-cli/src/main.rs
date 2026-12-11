use anyhow::{bail, Context, Result};
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use chrono::{TimeZone, Utc};
use ed25519_dalek::{Signature, Signer, SigningKey, Verifier, VerifyingKey};
use rand::rngs::OsRng;
use serde::{Deserialize, Serialize};
use std::env;
use std::fs;
use std::path::PathBuf;

#[derive(Debug, Serialize, Deserialize)]
struct LicensePayload {
    id: String,
    hwid: String,
    iat: i64,
    exp: i64,
    max_bots: u32,
    v: u8,
}

fn usage() {
    eprintln!(
        "ISANC v3.0 Offline License Keygen CLI (30-Day Ed25519 + HWID)\n\n\
         Commands:\n\
           keygen-master [--out master.key]\n\
           issue --key master.key --hwid <HWID> [--days 30] [--max-bots 0] [--id K-001]\n\
           verify --key master.key --token <ISANC.xxx.yyy>\n"
    );
}

fn arg_val(args: &[String], flag: &str) -> Option<String> {
    for i in 0..args.len() {
        if args[i] == flag && i + 1 < args.len() {
            return Some(args[i + 1].clone());
        }
    }
    None
}

fn load_signing_key(path: &str) -> Result<SigningKey> {
    let raw = fs::read_to_string(path).with_context(|| format!("Gagal baca private key: {path}"))?;
    let bytes = hex::decode(raw.trim()).context("Format hex private key tidak valid")?;
    let arr: [u8; 32] = bytes
        .try_into()
        .map_err(|_| anyhow::anyhow!("Private key harus 32 byte (64 hex char)"))?;
    Ok(SigningKey::from_bytes(&arr))
}

fn main() -> Result<()> {
    let args: Vec<String> = env::args().skip(1).collect();
    let Some(cmd) = args.first().map(|s| s.as_str()) else {
        usage();
        return Ok(());
    };

    match cmd {
        "keygen-master" => {
            let out = arg_val(&args, "--out").unwrap_or_else(|| "isanc_master.key".to_string());
            let sk = SigningKey::generate(&mut OsRng);
            let vk = sk.verifying_key();
            let path = PathBuf::from(&out);
            if let Some(parent) = path.parent() {
                if !parent.as_os_str().is_empty() {
                    fs::create_dir_all(parent)?;
                }
            }
            fs::write(&path, format!("{}\n", hex::encode(sk.to_bytes())))?;
            println!("Master Private Key disimpan di: {} (RAHASIA — JANGAN BAGIKAN!)", path.display());
            println!("Master Public Key (hex)       : {}", hex::encode(vk.to_bytes()));
            println!("Embed array di offline_licenser.rs:");
            println!("  const MASTER_PUBKEY_HEX: &str = \"{}\";", hex::encode(vk.to_bytes()));
        }
        "issue" => {
            let key_path = arg_val(&args, "--key").unwrap_or_else(|| "isanc_master.key".to_string());
            let hwid = arg_val(&args, "--hwid")
                .ok_or_else(|| anyhow::anyhow!("--hwid wajib diisi (mis. ISANC-XXXX-XXXX-XXXX-XXXX)"))?
                .trim()
                .to_ascii_uppercase();
            let days: i64 = arg_val(&args, "--days")
                .and_then(|s| s.parse().ok())
                .unwrap_or(30);
            if days <= 0 || days > 3650 {
                bail!("--days harus antara 1..3650 (default 30 hari)");
            }
            let max_bots: u32 = arg_val(&args, "--max-bots")
                .and_then(|s| s.parse().ok())
                .unwrap_or(0);
            let now = Utc::now().timestamp();
            let id = arg_val(&args, "--id").unwrap_or_else(|| format!("K{:X}", now as u64 & 0xFFFF_FFFF));

            let sk = load_signing_key(&key_path)?;
            let payload = LicensePayload {
                id: id.clone(),
                hwid: hwid.clone(),
                iat: now,
                exp: now + days * 86_400,
                max_bots,
                v: 1,
            };
            let payload_json = serde_json::to_vec(&payload)?;
            let sig: Signature = sk.sign(&payload_json);
            let token = format!(
                "ISANC.{}.{}",
                URL_SAFE_NO_PAD.encode(&payload_json),
                URL_SAFE_NO_PAD.encode(sig.to_bytes())
            );
            let exp_dt = Utc.timestamp_opt(payload.exp, 0).single().unwrap();
            println!("=== ISANC 3.0 OFFLINE LICENSE KEY ===");
            println!("Key ID   : {}", id);
            println!("HWID     : {}", hwid);
            println!("Durasi   : {} hari (Exp: {})", days, exp_dt.format("%Y-%m-%d %H:%M UTC"));
            println!("Max Bots : {}", if max_bots == 0 { "Unlimited".to_string() } else { max_bots.to_string() });
            println!("Token    :\n{}", token);
        }
        "verify" => {
            let key_path = arg_val(&args, "--key").unwrap_or_else(|| "isanc_master.key".to_string());
            let token = arg_val(&args, "--token").ok_or_else(|| anyhow::anyhow!("--token wajib diisi"))?;
            let sk = load_signing_key(&key_path)?;
            let vk: VerifyingKey = sk.verifying_key();
            let parts: Vec<&str> = token.trim().split('.').collect();
            if parts.len() != 3 || parts[0] != "ISANC" {
                bail!("Format token salah (harus ISANC.<payload>.<sig>)");
            }
            let payload_bytes = URL_SAFE_NO_PAD.decode(parts[1])?;
            let sig_bytes = URL_SAFE_NO_PAD.decode(parts[2])?;
            let sig_arr: [u8; 64] = sig_bytes
                .try_into()
                .map_err(|_| anyhow::anyhow!("Signature harus 64 byte"))?;
            vk.verify(&payload_bytes, &Signature::from_bytes(&sig_arr))
                .context("Signature Ed25519 TIDAK VALID")?;
            let p: LicensePayload = serde_json::from_slice(&payload_bytes)?;
            let now = Utc::now().timestamp();
            let days_left = ((p.exp - now) as f64 / 86400.0).ceil() as i64;
            println!("VALID! id={} hwid={} days_left={} max_bots={}", p.id, p.hwid, days_left, p.max_bots);
        }
        _ => usage(),
    }
    Ok(())
}
