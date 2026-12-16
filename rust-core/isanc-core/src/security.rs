//! Runtime Anti-Debug, RDTSC Timing Guard, and Silent Key Poisoning (Layer 3 — Rust Core).
//!
//! Design principles:
//! - Zero static `IsDebuggerPresent` imports on Windows (dynamic `ntdll!NtQueryInformationProcess`
//!   for `ProcessDebugPort (0x07)`, `ProcessDebugObjectHandle (0x1E)`, `ProcessDebugFlags (0x1F)`).
//! - Linux `/proc/self/status` `TracerPid` inspection with compile-time encrypted strings (`obfstr!`).
//! - CPU `RDTSC` timing check around MBA-obfuscated arithmetic (high threshold + 2 strikes = zero false positives).
//! - Silent key poisoning (`poison_mask()`) instead of immediate `exit(0)`:
//!   when tampering is detected, license Ed25519 verification & local AEAD keys silently diverge.

use obfstr::obfstr;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};

const POISON_KEY: u64 = 0x5B9E_3A71_C24D_810F;
static POISON_MASKED: AtomicU64 = AtomicU64::new(POISON_KEY);
static RDTSC_STRIKES: AtomicU32 = AtomicU32::new(0);
static LAST_FLAGS: AtomicU32 = AtomicU32::new(0);

#[inline(never)]
fn mba_add(a: u32, b: u32) -> u32 {
    let x = a ^ b;
    let c = (a & b) << 1;
    (x | c).wrapping_add(x & c)
}

#[inline(never)]
fn mba_xor(a: u32, b: u32) -> u32 {
    (a | b).wrapping_sub(a & b)
}

#[cfg(any(target_arch = "x86_64", target_arch = "x86"))]
#[inline(never)]
fn read_rdtsc() -> u64 {
    #[cfg(target_arch = "x86_64")]
    unsafe {
        core::arch::x86_64::_rdtsc()
    }
    #[cfg(target_arch = "x86")]
    unsafe {
        core::arch::x86::_rdtsc()
    }
}

#[cfg(not(any(target_arch = "x86_64", target_arch = "x86")))]
fn read_rdtsc() -> u64 {
    0
}

#[cfg(target_os = "windows")]
#[inline(never)]
fn probe_os_debugger() -> u32 {
    use std::ffi::{c_void, CString};

    type Hmodule = *mut c_void;
    type Farproc = *const c_void;
    type Handle = *mut c_void;
    type FnNtQueryInfoProc = unsafe extern "system" fn(
        process_handle: Handle,
        info_class: u32,
        info_buf: *mut c_void,
        info_len: u32,
        ret_len: *mut u32,
    ) -> i32;

    extern "system" {
        fn GetModuleHandleA(module_name: *const i8) -> Hmodule;
        fn GetProcAddress(module: Hmodule, proc_name: *const i8) -> Farproc;
    }

    let mut flags = 0u32;
    let Ok(ntdll_c) = CString::new(obfstr!("ntdll.dll")) else {
        return 0;
    };
    let Ok(fn_c) = CString::new(obfstr!("NtQueryInformationProcess")) else {
        return 0;
    };

    unsafe {
        let h_ntdll = GetModuleHandleA(ntdll_c.as_ptr());
        if h_ntdll.is_null() {
            return 0;
        }
        let raw_fn = GetProcAddress(h_ntdll, fn_c.as_ptr());
        if raw_fn.is_null() {
            return 0;
        }
        let nt_query: FnNtQueryInfoProc = std::mem::transmute(raw_fn);
        let cur_proc = (-1isize) as Handle;

        // ProcessDebugPort (0x07)
        let mut debug_port: usize = 0;
        let mut ret_len: u32 = 0;
        let st_port = nt_query(
            cur_proc,
            0x07,
            (&mut debug_port as *mut usize).cast::<c_void>(),
            std::mem::size_of::<usize>() as u32,
            &mut ret_len,
        );
        if st_port == 0 && debug_port != 0 {
            flags |= 0x01;
        }

        // ProcessDebugObjectHandle (0x1E)
        let mut debug_obj: Handle = std::ptr::null_mut();
        ret_len = 0;
        let st_obj = nt_query(
            cur_proc,
            0x1E,
            (&mut debug_obj as *mut Handle).cast::<c_void>(),
            std::mem::size_of::<Handle>() as u32,
            &mut ret_len,
        );
        if st_obj == 0 && !debug_obj.is_null() {
            flags |= 0x02;
        }

        // ProcessDebugFlags (0x1F): 0 indicates NoDebugInherit cleared (debugged); 1 = normal
        let mut debug_flags: u32 = 1;
        ret_len = 0;
        let st_flg = nt_query(
            cur_proc,
            0x1F,
            (&mut debug_flags as *mut u32).cast::<c_void>(),
            std::mem::size_of::<u32>() as u32,
            &mut ret_len,
        );
        if st_flg == 0 && ret_len >= 4 && debug_flags == 0 {
            flags |= 0x04;
        }
    }
    flags
}

#[cfg(target_os = "linux")]
#[inline(never)]
fn probe_os_debugger() -> u32 {
    let Ok(status) = std::fs::read_to_string(obfstr!("/proc/self/status")) else {
        return 0;
    };
    let key = obfstr!("TracerPid:").to_string();
    for line in status.lines() {
        if let Some(rest) = line.strip_prefix(key.as_str()) {
            if let Ok(pid) = rest.trim().parse::<i32>() {
                if pid > 0 {
                    return 0x01;
                }
            }
            break;
        }
    }
    0
}

#[cfg(not(any(target_os = "windows", target_os = "linux")))]
fn probe_os_debugger() -> u32 {
    0
}

#[inline(never)]
fn probe_rdtsc_timing() -> u32 {
    let t0 = read_rdtsc();
    let mut acc = ((t0 as u32) ^ 0xA5A5_5A5A) | 1;
    for i in 0u32..128 {
        acc = mba_add(mba_xor(acc, i.wrapping_mul(0x9E37_79B9)), acc.rotate_right(5));
    }
    std::hint::black_box(acc);
    let t1 = read_rdtsc();
    let delta = t1.saturating_sub(t0);
    if delta > 500_000_000 {
        let strikes = RDTSC_STRIKES.fetch_add(1, Ordering::Relaxed) + 1;
        if strikes >= 2 {
            return 0x40;
        }
    } else {
        RDTSC_STRIKES.store(0, Ordering::Relaxed);
    }
    0
}

/// Run a runtime security sweep (called on core init & during license checks).
#[inline(never)]
pub fn run_runtime_sweep() -> u32 {
    if cfg!(test) {
        return 0;
    }
    let flags = probe_os_debugger() | probe_rdtsc_timing();
    LAST_FLAGS.store(flags, Ordering::Relaxed);
    if flags != 0 {
        let derived = (flags as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
        report_external_tamper(derived);
    }
    flags
}

/// Called by the C++ `isanc_guard` static library when `.text` tampering, `0xCC` breakpoint,
/// PEB/NTAPI debugger, or RDTSC single-stepping is detected.
#[inline(never)]
pub fn report_external_tamper(mask: u64) {
    if mask == 0 {
        return;
    }
    let cur = POISON_MASKED.load(Ordering::Acquire) ^ POISON_KEY;
    let next = cur | mask;
    POISON_MASKED.store(next ^ POISON_KEY, Ordering::Release);
}

/// Current silent key-poisoning mask (0 when clean, non-zero when tampered).
/// Mixed into license Ed25519 pubkey & local ChaCha20-Poly1305 AEAD key derivation.
#[inline(never)]
pub fn poison_mask() -> u64 {
    if cfg!(test) {
        return 0;
    }
    POISON_MASKED.load(Ordering::Acquire) ^ POISON_KEY
}

/// Diagnostic bitmask for `--check` (0 = clean).
pub fn last_flags() -> u64 {
    (LAST_FLAGS.load(Ordering::Relaxed) as u64) | poison_mask()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mba_arithmetic_matches_standard_ops() {
        for &(a, b) in &[
            (0u32, 0u32),
            (1, 2),
            (0x1234_5678, 0x9ABC_DEF0),
            (u32::MAX, 1),
            (0xFFFF_0000, 0x0000_FFFF),
        ] {
            assert_eq!(mba_add(a, b), a.wrapping_add(b));
            assert_eq!(mba_xor(a, b), a ^ b);
        }
    }

    #[test]
    fn clean_baseline_and_tamper_mask_storage() {
        // Under #[cfg(test)], poison_mask() stays clean (0) so license tests remain deterministic
        assert_eq!(poison_mask(), 0);
        // Raw masked storage toggles cleanly
        let before = POISON_MASKED.load(Ordering::Acquire) ^ POISON_KEY;
        report_external_tamper(0xDEAD_BEEF);
        let after = POISON_MASKED.load(Ordering::Acquire) ^ POISON_KEY;
        assert_eq!(after & 0xDEAD_BEEF, 0xDEAD_BEEF);
        // Restore state for other unit tests
        POISON_MASKED.store(before ^ POISON_KEY, Ordering::Release);
    }
}
