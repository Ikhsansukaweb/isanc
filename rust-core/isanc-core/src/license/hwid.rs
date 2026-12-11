use obfstr::obfstr;
use sha2::{Digest, Sha256};

#[cfg(target_os = "linux")]
fn collect_machine_seed() -> String {
    let mut parts = Vec::new();
    if let Ok(mid) = std::fs::read_to_string(obfstr!("/etc/machine-id")) {
        parts.push(mid.trim().to_string());
    } else if let Ok(mid) = std::fs::read_to_string(obfstr!("/var/lib/dbus/machine-id")) {
        parts.push(mid.trim().to_string());
    }
    if let Ok(uuid) = std::fs::read_to_string(obfstr!("/sys/class/dmi/id/product_uuid")) {
        parts.push(uuid.trim().to_string());
    }
    if let Ok(cpu) = std::fs::read_to_string(obfstr!("/proc/cpuinfo")) {
        for line in cpu.lines() {
            if line.starts_with("model name") {
                parts.push(line.trim().to_string());
                break;
            }
        }
    }
    if let Ok(host) = std::fs::read_to_string(obfstr!("/etc/hostname")) {
        parts.push(host.trim().to_string());
    }
    if parts.is_empty() {
        parts.push(std::env::var("USER").unwrap_or_else(|_| "linux".to_string()));
    }
    parts.join("|")
}

#[cfg(target_os = "windows")]
fn collect_machine_seed() -> String {
    use std::process::Command;
    let mut parts = Vec::new();
    if let Ok(out) = Command::new("reg")
        .args([
            "query",
            r"HKLM\SOFTWARE\Microsoft\Cryptography",
            "/v",
            "MachineGuid",
        ])
        .output()
    {
        let txt = String::from_utf8_lossy(&out.stdout);
        for line in txt.lines() {
            if line.contains("MachineGuid") {
                if let Some(val) = line.split_whitespace().last() {
                    parts.push(val.trim().to_string());
                }
            }
        }
    }
    if let Ok(comp) = std::env::var("COMPUTERNAME") {
        parts.push(comp);
    }
    if let Ok(proc_id) = std::env::var("PROCESSOR_IDENTIFIER") {
        parts.push(proc_id);
    }
    if let Ok(rev) = std::env::var("PROCESSOR_REVISION") {
        parts.push(rev);
    }
    if parts.is_empty() {
        parts.push("windows-default".to_string());
    }
    parts.join("|")
}

#[cfg(not(any(target_os = "linux", target_os = "windows")))]
fn collect_machine_seed() -> String {
    std::env::var("USER").unwrap_or_else(|_| "generic".to_string())
}

/// Deterministic machine HWID formatted as `ISANC-XXXX-XXXX-XXXX-XXXX`.
pub fn compute_hwid() -> String {
    let seed = collect_machine_seed();
    let mut hasher = Sha256::new();
    hasher.update(obfstr!("ISANC_V3_HWID_SALT_2026:"));
    hasher.update(seed.as_bytes());
    let digest = hasher.finalize();
    let hx = hex::encode_upper(&digest[..8]); // 16 hex chars
    format!(
        "ISANC-{}-{}-{}-{}",
        &hx[0..4],
        &hx[4..8],
        &hx[8..12],
        &hx[12..16]
    )
}
