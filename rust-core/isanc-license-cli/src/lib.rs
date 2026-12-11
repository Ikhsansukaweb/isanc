use anyhow::{bail, Context, Result};
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use chrono::{TimeZone, Utc};
use ed25519_dalek::{Signature, Signer, SigningKey, Verifier, VerifyingKey};
use serde::{Deserialize, Serialize};
use std::ffi::CStr;
use std::fs;
use std::os::raw::c_char;
use std::ptr;

#[derive(Debug, Serialize, Deserialize)]
pub struct LicensePayload {
    pub id: String,
    pub hwid: String,
    pub iat: i64,
    pub exp: i64,
    pub max_bots: u32,
    pub v: u8,
}

pub fn load_signing_key(path: &str) -> Result<SigningKey> {
    let raw = fs::read_to_string(path).with_context(|| format!("Gagal baca master.key: {path}"))?;
    let bytes = hex::decode(raw.trim()).context("Format hex master.key tidak valid")?;
    let arr: [u8; 32] = bytes
        .try_into()
        .map_err(|_| anyhow::anyhow!("Private key harus 32 byte (64 hex char)"))?;
    Ok(SigningKey::from_bytes(&arr))
}

pub fn issue_token(
    key_path: &str,
    hwid_raw: &str,
    days: i64,
    max_bots: u32,
    custom_id: Option<&str>,
) -> Result<(String, String)> {
    let hwid = hwid_raw.trim().to_ascii_uppercase();
    if hwid.len() < 8 {
        bail!("HWID tidak valid (contoh: ISANC-XXXX-XXXX-XXXX-XXXX)");
    }
    if !(1..=3650).contains(&days) {
        bail!("Durasi hari harus antara 1..3650 (default 30 hari)");
    }
    let sk = load_signing_key(key_path)?;
    let now = Utc::now().timestamp();
    let id = custom_id
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .map(String::from)
        .unwrap_or_else(|| format!("K{:X}", now as u64 & 0xFFFF_FFFF));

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
    let info = format!(
        "Key ID: {} | HWID: {} | {} hari (Exp: {} UTC) | Max Bots: {}",
        id,
        hwid,
        days,
        exp_dt.format("%Y-%m-%d %H:%M"),
        if max_bots == 0 {
            "Unlimited".to_string()
        } else {
            max_bots.to_string()
        }
    );
    Ok((token, info))
}

pub fn verify_token(key_path: &str, token: &str) -> Result<String> {
    let sk = load_signing_key(key_path)?;
    let vk: VerifyingKey = sk.verifying_key();
    let parts: Vec<&str> = token.trim().split('.').collect();
    if parts.len() != 3 || parts[0] != "ISANC" {
        bail!("Format token salah (harus ISANC.<payload>.<sig>)");
    }
    let payload_bytes = URL_SAFE_NO_PAD
        .decode(parts[1])
        .context("Payload Base64 tidak valid")?;
    let sig_bytes = URL_SAFE_NO_PAD
        .decode(parts[2])
        .context("Signature Base64 tidak valid")?;
    let sig_arr: [u8; 64] = sig_bytes
        .try_into()
        .map_err(|_| anyhow::anyhow!("Signature harus 64 byte"))?;
    vk.verify(&payload_bytes, &Signature::from_bytes(&sig_arr))
        .context("Signature Ed25519 TIDAK VALID")?;
    let p: LicensePayload = serde_json::from_slice(&payload_bytes)?;
    let now = Utc::now().timestamp();
    let days_left = ((p.exp - now) as f64 / 86_400.0).ceil() as i64;
    let exp_dt = Utc.timestamp_opt(p.exp, 0).single().unwrap();
    Ok(format!(
        "VALID! ID={} | HWID={} | Sisa {} hari (Exp: {} UTC) | Max Bots={}",
        p.id,
        p.hwid,
        days_left,
        exp_dt.format("%Y-%m-%d %H:%M"),
        if p.max_bots == 0 {
            "Unlimited".to_string()
        } else {
            p.max_bots.to_string()
        }
    ))
}

fn cstr<'a>(p: *const c_char) -> &'a str {
    if p.is_null() {
        return "";
    }
    unsafe { CStr::from_ptr(p).to_str().unwrap_or("") }
}

fn write_buf(src: &str, dst: *mut c_char, cap: usize) {
    if dst.is_null() || cap == 0 {
        return;
    }
    let b = src.as_bytes();
    let n = b.len().min(cap - 1);
    unsafe {
        ptr::copy_nonoverlapping(b.as_ptr(), dst as *mut u8, n);
        *dst.add(n) = 0;
    }
}

#[no_mangle]
pub extern "C" fn isanc_keygen_check_master(
    key_path: *const c_char,
    out_pubkey: *mut c_char,
    out_pubkey_len: usize,
    out_err: *mut c_char,
    out_err_len: usize,
) -> i32 {
    match load_signing_key(cstr(key_path)) {
        Ok(sk) => {
            let pk = hex::encode(sk.verifying_key().to_bytes());
            write_buf(&pk, out_pubkey, out_pubkey_len);
            write_buf("Master key valid & siap digunakan", out_err, out_err_len);
            1
        }
        Err(e) => {
            write_buf("", out_pubkey, out_pubkey_len);
            write_buf(&e.to_string(), out_err, out_err_len);
            0
        }
    }
}

#[no_mangle]
pub extern "C" fn isanc_keygen_issue(
    key_path: *const c_char,
    hwid: *const c_char,
    days: i32,
    max_bots: i32,
    custom_id: *const c_char,
    out_token: *mut c_char,
    out_token_len: usize,
    out_info: *mut c_char,
    out_info_len: usize,
) -> i32 {
    let cid = cstr(custom_id);
    let cid_opt = if cid.trim().is_empty() { None } else { Some(cid) };
    match issue_token(cstr(key_path), cstr(hwid), days as i64, max_bots.max(0) as u32, cid_opt) {
        Ok((tok, info)) => {
            write_buf(&tok, out_token, out_token_len);
            write_buf(&info, out_info, out_info_len);
            1
        }
        Err(e) => {
            write_buf("", out_token, out_token_len);
            write_buf(&e.to_string(), out_info, out_info_len);
            0
        }
    }
}

#[no_mangle]
pub extern "C" fn isanc_keygen_verify(
    key_path: *const c_char,
    token: *const c_char,
    out_info: *mut c_char,
    out_info_len: usize,
) -> i32 {
    match verify_token(cstr(key_path), cstr(token)) {
        Ok(info) => {
            write_buf(&info, out_info, out_info_len);
            1
        }
        Err(e) => {
            write_buf(&e.to_string(), out_info, out_info_len);
            0
        }
    }
}
