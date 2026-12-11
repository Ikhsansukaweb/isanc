use aes::cipher::{BlockDecryptMut, BlockEncryptMut, KeyIvInit};
use aes::Aes256;
use anyhow::{bail, Context, Result};
use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use base64::Engine;
use flate2::read::DeflateDecoder;
use flate2::write::DeflateEncoder;
use flate2::Compression;
use p384::ecdsa::{signature::Signer, Signature, SigningKey};
use p384::pkcs8::{DecodePublicKey, EncodePublicKey};
use p384::{PublicKey, SecretKey};
use rand::rngs::OsRng;
use sha2::{Digest, Sha256};
use std::io::{Read, Write};

type Aes256Cfb8Enc = cfb8::Encryptor<Aes256>;
type Aes256Cfb8Dec = cfb8::Decryptor<Aes256>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CompressionAlg {
    None,
    Flate,
    Snappy,
}

impl CompressionAlg {
    pub fn from_u16(v: u16) -> Self {
        match v {
            0 => CompressionAlg::Flate,
            1 => CompressionAlg::Snappy,
            _ => CompressionAlg::None,
        }
    }

    pub fn id_byte(self) -> u8 {
        match self {
            CompressionAlg::Flate => 0x00,
            CompressionAlg::Snappy => 0x01,
            CompressionAlg::None => 0xff,
        }
    }
}

/// Bedrock P-384 client identity keypair (used for JWT Login + ECDH handshake).
pub struct ClientKeypair {
    pub secret: SecretKey,
    pub public: PublicKey,
}

impl ClientKeypair {
    pub fn generate() -> Self {
        let secret = SecretKey::random(&mut OsRng);
        let public = secret.public_key();
        Self { secret, public }
    }

    /// Standard X.509 SPKI DER base64 string used in JWT `x5u` and `identityPublicKey`.
    pub fn public_x509_b64(&self) -> Result<String> {
        let der = self.public.to_public_key_der()?;
        Ok(STANDARD.encode(der.as_bytes()))
    }

    /// Sign a Bedrock ES384 JWT (header + payload JSON -> `hdr.pay.sig`).
    pub fn sign_jwt(&self, header: &serde_json::Value, payload: &serde_json::Value) -> Result<String> {
        let h_b64 = URL_SAFE_NO_PAD.encode(serde_json::to_vec(header)?);
        let p_b64 = URL_SAFE_NO_PAD.encode(serde_json::to_vec(payload)?);
        let signing_input = format!("{h_b64}.{p_b64}");
        let sk = SigningKey::from(&self.secret);
        let sig: Signature = sk.sign(signing_input.as_bytes());
        let s_b64 = URL_SAFE_NO_PAD.encode(sig.to_bytes());
        Ok(format!("{signing_input}.{s_b64}"))
    }

    /// Detached compact ES384 JWS (`header..signature`) required by NetherNet SDP `a=identity`.
    pub fn sign_detached_es384(&self, payload_bytes: &[u8]) -> Result<String> {
        let h_b64 = URL_SAFE_NO_PAD.encode(br#"{"alg":"ES384"}"#);
        let p_b64 = URL_SAFE_NO_PAD.encode(payload_bytes);
        let signing_input = format!("{h_b64}.{p_b64}");
        let sk = SigningKey::from(&self.secret);
        let sig: Signature = sk.sign(signing_input.as_bytes());
        let s_b64 = URL_SAFE_NO_PAD.encode(sig.to_bytes());
        Ok(format!("{h_b64}..{s_b64}"))
    }

    /// Derive Bedrock AES-256-CFB8 key from server's `server_to_client_handshake` JWT.
    pub fn derive_session_cipher(&self, server_handshake_jwt: &str) -> Result<BedrockCipher> {
        let parts: Vec<&str> = server_handshake_jwt.split('.').collect();
        if parts.len() < 2 {
            bail!("Handshake JWT tidak valid");
        }
        let hdr_json: serde_json::Value = serde_json::from_slice(&URL_SAFE_NO_PAD.decode(parts[0])?)?;
        let pay_json: serde_json::Value = serde_json::from_slice(&URL_SAFE_NO_PAD.decode(parts[1])?)?;
        let x5u = hdr_json
            .get("x5u")
            .and_then(|v| v.as_str())
            .context("Handshake JWT tidak punya x5u")?;
        let salt_b64 = pay_json
            .get("salt")
            .and_then(|v| v.as_str())
            .context("Handshake JWT tidak punya salt")?;

        let server_der = STANDARD.decode(x5u).context("decode server x5u")?;
        let server_pub = PublicKey::from_public_key_der(&server_der).context("parse server P-384 pubkey")?;
        let salt = STANDARD.decode(salt_b64).context("decode handshake salt")?;

        let shared = p384::ecdh::diffie_hellman(self.secret.to_nonzero_scalar(), server_pub.as_affine());
        let mut hasher = Sha256::new();
        hasher.update(&salt);
        hasher.update(shared.raw_secret_bytes());
        let key_digest = hasher.finalize();
        let mut key = [0u8; 32];
        key.copy_from_slice(&key_digest[..32]);
        Ok(BedrockCipher::new(key))
    }
}

/// Bedrock AES-256-CFB8 session encryption with 64-bit packet counter SHA-256 checksum.
pub struct BedrockCipher {
    key: [u8; 32],
    enc: Aes256Cfb8Enc,
    dec: Aes256Cfb8Dec,
    send_counter: u64,
    recv_counter: u64,
}

impl BedrockCipher {
    pub fn new(key: [u8; 32]) -> Self {
        // Bedrock AES-256-CFB8 uses key[0..16] as IV (or GCM-style 12-byte IV + 0x00000002;
        // Bedrock 1.16.220+ uses AES-256-CFB8 with 16-byte IV = key[0..16])
        let mut iv = [0u8; 16];
        iv.copy_from_slice(&key[..16]);
        Self {
            key,
            enc: Aes256Cfb8Enc::new((&key).into(), (&iv).into()),
            dec: Aes256Cfb8Dec::new((&key).into(), (&iv).into()),
            send_counter: 0,
            recv_counter: 0,
        }
    }

    fn compute_checksum(counter: u64, payload: &[u8], key: &[u8; 32]) -> [u8; 8] {
        let mut h = Sha256::new();
        h.update(counter.to_le_bytes());
        h.update(payload);
        h.update(key);
        let d = h.finalize();
        let mut out = [0u8; 8];
        out.copy_from_slice(&d[..8]);
        out
    }

    pub fn encrypt(&mut self, plaintext: &[u8]) -> Vec<u8> {
        let csum = Self::compute_checksum(self.send_counter, plaintext, &self.key);
        self.send_counter = self.send_counter.wrapping_add(1);
        let mut buf = Vec::with_capacity(plaintext.len() + 8);
        buf.extend_from_slice(plaintext);
        buf.extend_from_slice(&csum);
        for b in &mut buf {
            self.enc.encrypt_block_mut(std::slice::from_mut(b).into());
        }
        buf
    }

    pub fn decrypt(&mut self, ciphertext: &[u8]) -> Result<Vec<u8>> {
        if ciphertext.len() < 8 {
            bail!("Ciphertext terlalu pendek ({})", ciphertext.len());
        }
        let mut buf = ciphertext.to_vec();
        for b in &mut buf {
            self.dec.decrypt_block_mut(std::slice::from_mut(b).into());
        }
        let data_len = buf.len() - 8;
        let expected = Self::compute_checksum(self.recv_counter, &buf[..data_len], &self.key);
        self.recv_counter = self.recv_counter.wrapping_add(1);
        if buf[data_len..] != expected {
            bail!("Bedrock AES-CFB8 checksum mismatch (counter={})", self.recv_counter - 1);
        }
        buf.truncate(data_len);
        Ok(buf)
    }
}

pub fn compress_batch(raw_batch: &[u8], alg: CompressionAlg, threshold: usize, use_alg_header: bool) -> Result<Vec<u8>> {
    let mut out = Vec::with_capacity(raw_batch.len() + 4);
    let actual_alg = if raw_batch.len() < threshold {
        CompressionAlg::None
    } else {
        alg
    };
    if use_alg_header {
        out.push(actual_alg.id_byte());
    }
    match actual_alg {
        CompressionAlg::None => out.extend_from_slice(raw_batch),
        CompressionAlg::Flate => {
            let mut enc = DeflateEncoder::new(Vec::new(), Compression::fast());
            enc.write_all(raw_batch)?;
            out.extend_from_slice(&enc.finish()?);
        }
        CompressionAlg::Snappy => {
            let mut enc = snap::raw::Encoder::new();
            let comp = enc.compress_vec(raw_batch)?;
            out.extend_from_slice(&comp);
        }
    }
    Ok(out)
}

pub fn decompress_batch(payload: &[u8], default_alg: CompressionAlg, has_alg_header: bool) -> Result<Vec<u8>> {
    if payload.is_empty() {
        return Ok(Vec::new());
    }
    let (alg, body) = if has_alg_header {
        match payload[0] {
            0x00 => (CompressionAlg::Flate, &payload[1..]),
            0x01 => (CompressionAlg::Snappy, &payload[1..]),
            0xff => (CompressionAlg::None, &payload[1..]),
            _ => (default_alg, payload),
        }
    } else {
        (default_alg, payload)
    };

    match alg {
        CompressionAlg::None => Ok(body.to_vec()),
        CompressionAlg::Flate => {
            let mut dec = DeflateDecoder::new(body);
            let mut out = Vec::new();
            dec.read_to_end(&mut out).context("raw deflate decompress")?;
            Ok(out)
        }
        CompressionAlg::Snappy => {
            let mut dec = snap::raw::Decoder::new();
            dec.decompress_vec(body).context("snappy decompress")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aes_cfb8_and_compression_roundtrip() {
        let key = [0x42u8; 32];
        let mut c_send = BedrockCipher::new(key);
        let mut c_recv = BedrockCipher::new(key);
        let msg = b"bedrock 1.26.60 encrypted packet payload test";
        let enc = c_send.encrypt(msg);
        assert_ne!(&enc[..msg.len()], msg);
        let dec = c_recv.decrypt(&enc).expect("decrypt ok");
        assert_eq!(dec, msg);

        let comp = compress_batch(msg, CompressionAlg::Flate, 1, true).unwrap();
        let decomp = decompress_batch(&comp, CompressionAlg::Flate, true).unwrap();
        assert_eq!(decomp, msg);

        let scomp = compress_batch(msg, CompressionAlg::Snappy, 1, true).unwrap();
        let sdecomp = decompress_batch(&scomp, CompressionAlg::Snappy, true).unwrap();
        assert_eq!(sdecomp, msg);
    }

    #[test]
    fn ecdsa_p384_jwt_and_ecdh_key_derivation() {
        let client = ClientKeypair::generate();
        let server = ClientKeypair::generate();
        let hdr = serde_json::json!({ "alg": "ES384", "x5u": server.public_x509_b64().unwrap() });
        let pay = serde_json::json!({ "salt": STANDARD.encode([1u8; 16]) });
        let jwt = server.sign_jwt(&hdr, &pay).unwrap();
        let mut cipher = client.derive_session_cipher(&jwt).expect("derive");
        let ct = cipher.encrypt(b"ping");
        assert_eq!(ct.len(), 12);
    }
}
