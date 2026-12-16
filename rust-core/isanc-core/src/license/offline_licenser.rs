use crate::license::hwid::compute_hwid;
use anyhow::{bail, Context, Result};
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use chacha20poly1305::aead::{Aead, KeyInit};
use chacha20poly1305::{ChaCha20Poly1305, Nonce};
use chrono::Utc;
use ed25519_dalek::{Signature, Verifier, VerifyingKey};
use obfstr::obfstr;
use rand::RngCore;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LicensePayload {
    pub id: String,
    pub hwid: String,
    pub iat: i64,
    pub exp: i64,
    #[serde(default)]
    pub max_bots: u32,
    #[serde(default = "default_v")]
    pub v: u8,
}

fn default_v() -> u8 {
    1
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct StoredLicenseRecord {
    token: String,
    last_seen_utc: i64,
}

#[derive(Debug, Clone)]
pub struct LicenseStatus {
    pub valid: bool,
    pub issued_at: i64,
    pub expires_at: i64,
    pub days_left: i32,
    pub max_bots: i32,
    pub key_id: String,
    pub hwid: String,
    pub status_msg: String,
}

fn master_verifying_key() -> Result<VerifyingKey> {
    // Public key Ed25519 terenkripsi compile-time (private key TIDAK pernah ada di binary client)
    let hex_str = obfstr!("45095c40f767b780d8fe3bcce38f013a20fe40d75d36494fe58b059e8f90b048").to_string();
    let raw = hex::decode(&hex_str).context("pk decode")?;
    let mut arr: [u8; 32] = raw.try_into().map_err(|_| anyhow::anyhow!("pk len"))?;
    // Silent tampering poison: clean mask == 0 leaves key untouched; non-zero silently corrupts key
    let pmask = crate::security::poison_mask();
    if pmask != 0 {
        let pb = pmask.to_le_bytes();
        for (i, b) in arr.iter_mut().enumerate() {
            *b ^= pb[i & 7];
        }
    }
    VerifyingKey::from_bytes(&arr).context("invalid pk")
}

fn derive_local_aead_key(hwid: &str) -> [u8; 32] {
    let mut hasher = Sha256::new();
    hasher.update(obfstr!("ISANC_LIC_LOCAL_AEAD_V3:"));
    hasher.update(hwid.as_bytes());
    let pmask = crate::security::poison_mask();
    if pmask != 0 {
        hasher.update(pmask.to_le_bytes());
    }
    let d = hasher.finalize();
    let mut k = [0u8; 32];
    k.copy_from_slice(&d[..32]);
    k
}

pub struct OfflineLicenser {
    store_path: PathBuf,
    hwid: String,
}

impl OfflineLicenser {
    pub fn new(data_dir: &Path) -> Self {
        Self {
            store_path: data_dir.join(obfstr!("license.dat")),
            hwid: compute_hwid(),
        }
    }

    pub fn hwid(&self) -> &str {
        &self.hwid
    }

    pub fn verify_token_with_key(
        token: &str,
        expected_hwid: &str,
        now_utc: i64,
        last_seen_utc: Option<i64>,
        vk: &VerifyingKey,
    ) -> Result<LicensePayload> {
        let trimmed = token.trim();
        let parts: Vec<&str> = trimmed.split('.').collect();
        if parts.len() != 3 || parts[0] != obfstr!("ISANC") {
            bail!("{}", obfstr!("Invalid License Key format (expected ISANC.<payload>.<signature>)"));
        }
        let payload_bytes = URL_SAFE_NO_PAD
            .decode(parts[1])
            .with_context(|| obfstr!("Corrupted license payload").to_string())?;
        let sig_bytes = URL_SAFE_NO_PAD
            .decode(parts[2])
            .with_context(|| obfstr!("Corrupted license signature").to_string())?;
        let sig_arr: [u8; 64] = sig_bytes
            .try_into()
            .map_err(|_| anyhow::anyhow!("{}", obfstr!("Ed25519 signature must be 64 bytes")))?;
        vk.verify(&payload_bytes, &Signature::from_bytes(&sig_arr))
            .map_err(|_| anyhow::anyhow!("{}", obfstr!("Invalid or forged license signature")))?;

        let payload: LicensePayload = serde_json::from_slice(&payload_bytes)
            .with_context(|| obfstr!("Malformed license payload JSON").to_string())?;
        if payload.hwid.trim().to_ascii_uppercase() != expected_hwid.trim().to_ascii_uppercase() {
            bail!("{}", obfstr!("License Key does not match this device HWID"));
        }
        if payload.exp <= payload.iat {
            bail!("{}", obfstr!("Invalid license validity window"));
        }
        // Anti-clock-rollback guard (> 10 minutes rollback rejected)
        if let Some(prev) = last_seen_utc {
            if now_utc + 600 < prev {
                bail!("{}", obfstr!("System clock rollback detected — sync your PC clock"));
            }
        }
        if now_utc < payload.iat - 3600 {
            bail!("{}", obfstr!("System clock is earlier than license issue date"));
        }
        if now_utc >= payload.exp {
            bail!("{}", obfstr!("License Key expired (30 days elapsed)"));
        }
        Ok(payload)
    }

    fn load_record(&self) -> Option<StoredLicenseRecord> {
        let blob = fs::read(&self.store_path).ok()?;
        if blob.len() <= 12 {
            return None;
        }
        let key = derive_local_aead_key(&self.hwid);
        let cipher = ChaCha20Poly1305::new((&key).into());
        let nonce = Nonce::from_slice(&blob[..12]);
        let plain = cipher.decrypt(nonce, &blob[12..]).ok()?;
        serde_json::from_slice(&plain).ok()
    }

    fn save_record(&self, rec: &StoredLicenseRecord) -> Result<()> {
        if let Some(parent) = self.store_path.parent() {
            fs::create_dir_all(parent)?;
        }
        let plain = serde_json::to_vec(rec)?;
        let key = derive_local_aead_key(&self.hwid);
        let cipher = ChaCha20Poly1305::new((&key).into());
        let mut nonce_bytes = [0u8; 12];
        rand::thread_rng().fill_bytes(&mut nonce_bytes);
        let ct = cipher
            .encrypt(Nonce::from_slice(&nonce_bytes), plain.as_ref())
            .map_err(|_| anyhow::anyhow!("encrypt license failed"))?;
        let mut out = Vec::with_capacity(12 + ct.len());
        out.extend_from_slice(&nonce_bytes);
        out.extend_from_slice(&ct);
        fs::write(&self.store_path, out)?;
        Ok(())
    }

    pub fn activate(&self, token: &str) -> Result<LicenseStatus> {
        let _ = crate::security::run_runtime_sweep();
        let vk = master_verifying_key()?;
        let now = Utc::now().timestamp();
        let prev_seen = self.load_record().map(|r| r.last_seen_utc);
        let payload = Self::verify_token_with_key(token, &self.hwid, now, prev_seen, &vk)?;
        let next_seen = prev_seen.map(|p| p.max(now)).unwrap_or(now);
        self.save_record(&StoredLicenseRecord {
            token: token.trim().to_string(),
            last_seen_utc: next_seen,
        })?;
        Ok(self.make_ok_status(&payload, now))
    }

    pub fn check(&self) -> LicenseStatus {
        let _ = crate::security::run_runtime_sweep();
        let now = Utc::now().timestamp();
        let Some(mut rec) = self.load_record() else {
            return LicenseStatus {
                valid: false,
                issued_at: 0,
                expires_at: 0,
                days_left: 0,
                max_bots: 0,
                key_id: String::new(),
                hwid: self.hwid.clone(),
                status_msg: obfstr!("No active License Key. Send your HWID to obtain a 30-day key.")
                    .to_string(),
            };
        };
        let Ok(vk) = master_verifying_key() else {
            return LicenseStatus {
                valid: false,
                issued_at: 0,
                expires_at: 0,
                days_left: 0,
                max_bots: 0,
                key_id: String::new(),
                hwid: self.hwid.clone(),
                status_msg: obfstr!("Internal verification key corrupted.").to_string(),
            };
        };
        match Self::verify_token_with_key(&rec.token, &self.hwid, now, Some(rec.last_seen_utc), &vk) {
            Ok(payload) => {
                if now > rec.last_seen_utc + 60 {
                    rec.last_seen_utc = now;
                    let _ = self.save_record(&rec);
                }
                self.make_ok_status(&payload, now)
            }
            Err(err) => LicenseStatus {
                valid: false,
                issued_at: 0,
                expires_at: 0,
                days_left: 0,
                max_bots: 0,
                key_id: String::new(),
                hwid: self.hwid.clone(),
                status_msg: err.to_string(),
            },
        }
    }

    pub fn clear(&self) {
        let _ = fs::remove_file(&self.store_path);
    }

    fn make_ok_status(&self, p: &LicensePayload, now: i64) -> LicenseStatus {
        let rem = (p.exp - now).max(0);
        let days_left = ((rem as f64) / 86_400.0).ceil() as i32;
        LicenseStatus {
            valid: true,
            issued_at: p.iat,
            expires_at: p.exp,
            days_left,
            max_bots: p.max_bots as i32,
            key_id: p.id.clone(),
            hwid: self.hwid.clone(),
            status_msg: format!("{} ({days_left} {})", obfstr!("License active"), obfstr!("days left")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ed25519_dalek::{Signer, SigningKey};
    use rand::rngs::OsRng;

    fn sign_test_token(sk: &SigningKey, hwid: &str, iat: i64, exp: i64) -> String {
        let p = LicensePayload {
            id: "T-01".to_string(),
            hwid: hwid.to_string(),
            iat,
            exp,
            max_bots: 5,
            v: 1,
        };
        let bytes = serde_json::to_vec(&p).unwrap();
        let sig = sk.sign(&bytes);
        format!(
            "ISANC.{}.{}",
            URL_SAFE_NO_PAD.encode(&bytes),
            URL_SAFE_NO_PAD.encode(sig.to_bytes())
        )
    }

    #[test]
    fn offline_ed25519_30day_license_validation() {
        let sk = SigningKey::generate(&mut OsRng);
        let vk = sk.verifying_key();
        let hwid = "ISANC-AAAA-BBBB-CCCC-DDDD";
        let now = 1_800_000_000i64;
        let tok = sign_test_token(&sk, hwid, now - 10, now + 30 * 86_400);

        // 1) Valid 30-day key
        let ok = OfflineLicenser::verify_token_with_key(&tok, hwid, now, Some(now - 5), &vk);
        assert!(ok.is_ok());

        // 2) Wrong HWID rejected
        let bad_hwid = OfflineLicenser::verify_token_with_key(&tok, "ISANC-9999-9999-9999-9999", now, None, &vk);
        assert!(bad_hwid.is_err());

        // 3) Expired after 30 days rejected
        let expired = OfflineLicenser::verify_token_with_key(&tok, hwid, now + 31 * 86_400, None, &vk);
        assert!(expired.is_err());

        // 4) Tampered token rejected
        let tampered = format!("{tok}X");
        assert!(OfflineLicenser::verify_token_with_key(&tampered, hwid, now, None, &vk).is_err());

        // 5) System clock rollback rejected
        let rollback = OfflineLicenser::verify_token_with_key(&tok, hwid, now, Some(now + 3600), &vk);
        assert!(rollback.is_err());
    }
}
