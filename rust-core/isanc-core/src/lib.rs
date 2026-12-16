#![recursion_limit = "256"]

pub mod api;
pub mod assets;
pub mod auth;
pub mod bedrock;
pub mod bot;
pub mod features;
pub mod license;
pub mod manager;
pub mod security;
pub mod storage;
pub mod transport;
pub mod world;

use crate::license::hwid::compute_hwid;
use crate::manager::IsancCore;
use once_cell::sync::OnceCell;
use std::ffi::{CStr, CString};
use std::os::raw::c_char;
use std::path::PathBuf;
use std::ptr;

static CORE: OnceCell<IsancCore> = OnceCell::new();

#[repr(C)]
pub struct IsancLicenseInfo {
    pub valid: i32,
    pub issued_at: i64,
    pub expires_at: i64,
    pub days_left: i32,
    pub max_bots: i32,
    pub key_id: [c_char; 64],
    pub hwid: [c_char; 64],
    pub status_msg: [c_char; 256],
}

#[repr(C)]
pub struct IsancBuffer {
    pub ptr: *mut u8,
    pub len: usize,
    pub cap: usize,
}

impl IsancBuffer {
    fn empty() -> Self {
        Self {
            ptr: ptr::null_mut(),
            len: 0,
            cap: 0,
        }
    }

    fn from_vec(mut v: Vec<u8>) -> Self {
        let len = v.len();
        let cap = v.capacity();
        let ptr = v.as_mut_ptr();
        std::mem::forget(v);
        Self { ptr, len, cap }
    }
}

fn cstr_to_str<'a>(p: *const c_char) -> &'a str {
    if p.is_null() {
        return "";
    }
    unsafe { CStr::from_ptr(p).to_str().unwrap_or("") }
}

fn copy_str_to_fixed<const N: usize>(src: &str, dst: &mut [c_char; N]) {
    dst.fill(0);
    let bytes = src.as_bytes();
    let max_copy = bytes.len().min(N.saturating_sub(1));
    for i in 0..max_copy {
        dst[i] = bytes[i] as c_char;
    }
}

fn write_str_to_buf(src: &str, out_buf: *mut c_char, out_len: usize) -> i32 {
    if out_buf.is_null() || out_len == 0 {
        return 0;
    }
    let bytes = src.as_bytes();
    let n = bytes.len().min(out_len - 1);
    unsafe {
        ptr::copy_nonoverlapping(bytes.as_ptr(), out_buf as *mut u8, n);
        *out_buf.add(n) = 0;
    }
    n as i32
}

fn alloc_cstring(s: &str) -> *mut c_char {
    CString::new(s.replace('\0', " "))
        .map(|cs| cs.into_raw())
        .unwrap_or(ptr::null_mut())
}

#[no_mangle]
pub extern "C" fn isanc_core_init(data_dir: *const c_char) -> i32 {
    let _ = crate::security::run_runtime_sweep();
    if CORE.get().is_some() {
        return 1;
    }
    let dir_str = cstr_to_str(data_dir);
    let path = if dir_str.is_empty() {
        PathBuf::from("data")
    } else {
        PathBuf::from(dir_str)
    };
    match IsancCore::new(path) {
        Ok(core) => {
            let _ = CORE.set(core);
            1
        }
        Err(_) => 0,
    }
}

#[no_mangle]
pub extern "C" fn isanc_core_shutdown() {
    if let Some(core) = CORE.get() {
        core.shutdown();
    }
}

#[no_mangle]
pub extern "C" fn isanc_free_string(ptr: *mut c_char) {
    if !ptr.is_null() {
        unsafe {
            let _ = CString::from_raw(ptr);
        }
    }
}

#[no_mangle]
pub extern "C" fn isanc_free_buffer(buf: IsancBuffer) {
    if !buf.ptr.is_null() && buf.cap > 0 {
        unsafe {
            let _ = Vec::from_raw_parts(buf.ptr, buf.len, buf.cap);
        }
    }
}

#[no_mangle]
pub extern "C" fn isanc_security_report_tamper(poison_mask: u64) {
    crate::security::report_external_tamper(poison_mask);
}

#[no_mangle]
pub extern "C" fn isanc_security_status() -> u64 {
    crate::security::last_flags()
}

#[no_mangle]
pub extern "C" fn isanc_license_get_hwid(out_buf: *mut c_char, out_len: usize) -> i32 {
    let hwid = CORE
        .get()
        .map(|c| c.licenser.hwid().to_string())
        .unwrap_or_else(compute_hwid);
    write_str_to_buf(&hwid, out_buf, out_len)
}

#[no_mangle]
pub extern "C" fn isanc_license_check(out_info: *mut IsancLicenseInfo) {
    if out_info.is_null() {
        return;
    }
    let info = unsafe { &mut *out_info };
    if let Some(core) = CORE.get() {
        let st = core.licenser.check();
        info.valid = if st.valid { 1 } else { 0 };
        info.issued_at = st.issued_at;
        info.expires_at = st.expires_at;
        info.days_left = st.days_left;
        info.max_bots = st.max_bots;
        copy_str_to_fixed(&st.key_id, &mut info.key_id);
        copy_str_to_fixed(&st.hwid, &mut info.hwid);
        copy_str_to_fixed(&st.status_msg, &mut info.status_msg);
    } else {
        info.valid = 0;
        info.issued_at = 0;
        info.expires_at = 0;
        info.days_left = 0;
        info.max_bots = 0;
        copy_str_to_fixed("", &mut info.key_id);
        copy_str_to_fixed(&compute_hwid(), &mut info.hwid);
        copy_str_to_fixed("Core belum diinisialisasi", &mut info.status_msg);
    }
}

#[no_mangle]
pub extern "C" fn isanc_license_activate(
    token: *const c_char,
    err_buf: *mut c_char,
    err_len: usize,
) -> i32 {
    let tok = cstr_to_str(token);
    let Some(core) = CORE.get() else {
        write_str_to_buf("Core belum diinisialisasi", err_buf, err_len);
        return 0;
    };
    match core.licenser.activate(tok) {
        Ok(st) => {
            write_str_to_buf(&st.status_msg, err_buf, err_len);
            1
        }
        Err(e) => {
            write_str_to_buf(&e.to_string(), err_buf, err_len);
            0
        }
    }
}

#[no_mangle]
pub extern "C" fn isanc_license_clear() {
    if let Some(core) = CORE.get() {
        core.licenser.clear();
    }
}

#[no_mangle]
pub extern "C" fn isanc_decode_png_file(
    path: *const c_char,
    out_w: *mut i32,
    out_h: *mut i32,
) -> IsancBuffer {
    let p = cstr_to_str(path);
    match assets::decode_png_file(p) {
        Some((rgba, w, h)) => {
            if !out_w.is_null() {
                unsafe { *out_w = w as i32; }
            }
            if !out_h.is_null() {
                unsafe { *out_h = h as i32; }
            }
            IsancBuffer::from_vec(rgba)
        }
        None => IsancBuffer::empty(),
    }
}

#[no_mangle]
pub extern "C" fn isanc_get_embedded_asset(name: *const c_char) -> IsancBuffer {
    let nm = cstr_to_str(name);
    match assets::get_embedded_asset(nm) {
        Some(bytes) => IsancBuffer::from_vec(bytes.to_vec()),
        None => IsancBuffer::empty(),
    }
}

#[no_mangle]
pub extern "C" fn isanc_decode_embedded_png(
    name: *const c_char,
    out_w: *mut i32,
    out_h: *mut i32,
) -> IsancBuffer {
    let nm = cstr_to_str(name);
    match assets::decode_embedded_png(nm) {
        Some((rgba, w, h)) => {
            if !out_w.is_null() {
                unsafe { *out_w = w as i32; }
            }
            if !out_h.is_null() {
                unsafe { *out_h = h as i32; }
            }
            IsancBuffer::from_vec(rgba)
        }
        None => IsancBuffer::empty(),
    }
}

#[no_mangle]
pub extern "C" fn isanc_core_request(
    method: *const c_char,
    path: *const c_char,
    body: *const c_char,
    out_status: *mut i32,
) -> *mut c_char {
    let m = cstr_to_str(method);
    let p = cstr_to_str(path);
    let b = cstr_to_str(body);
    let (status, resp) = match CORE.get() {
        Some(core) => api::dispatch(core, m, p, b),
        None => (503, r#"{"ok":false,"error":"Core not initialized"}"#.to_string()),
    };
    if !out_status.is_null() {
        unsafe { *out_status = status; }
    }
    alloc_cstring(&resp)
}

#[no_mangle]
pub extern "C" fn isanc_core_get_world3d_raw(
    bot_id: *const c_char,
    radius: i32,
    y_below: i32,
    y_above: i32,
    has_cut_y: i32,
    cut_y: i32,
    out_meta_json: *mut *mut c_char,
) -> IsancBuffer {
    let Some(core) = CORE.get() else {
        return IsancBuffer::empty();
    };
    let bid = cstr_to_str(bot_id);
    let Some(bot) = core.bots.read().unwrap().get(bid).cloned() else {
        return IsancBuffer::empty();
    };
    let friends = core.store.read().unwrap().app_config.friends.clone();
    let own = core.own_bot_names();
    let cy = if has_cut_y != 0 { Some(cut_y) } else { None };
    let res = bot.get_world_3d(radius, y_below, y_above, cy, &friends, &own);
    if !out_meta_json.is_null() {
        let meta_s = serde_json::to_string(&res.meta).unwrap_or_else(|_| "{}".to_string());
        unsafe { *out_meta_json = alloc_cstring(&meta_s); }
    }
    let mut raw = Vec::with_capacity(res.voxels.len() * 8);
    for v in &res.voxels {
        raw.extend_from_slice(&v.dx.to_le_bytes());
        raw.extend_from_slice(&v.dy.to_le_bytes());
        raw.extend_from_slice(&v.dz.to_le_bytes());
        raw.push(v.mat_id);
        raw.push(v.face_mask);
    }
    IsancBuffer::from_vec(raw)
}

#[no_mangle]
pub extern "C" fn isanc_core_get_skin_rgba(
    bot_id: *const c_char,
    username: *const c_char,
    uuid: *const c_char,
    out_w: *mut i32,
    out_h: *mut i32,
    out_hash_buf: *mut c_char,
    out_hash_len: usize,
) -> IsancBuffer {
    let Some(core) = CORE.get() else {
        return IsancBuffer::empty();
    };
    let bid = cstr_to_str(bot_id);
    let Some(bot) = core.bots.read().unwrap().get(bid).cloned() else {
        return IsancBuffer::empty();
    };
    let un = cstr_to_str(username);
    let uu = cstr_to_str(uuid);
    let entry = bot.get_skin(
        if un.is_empty() { None } else { Some(un) },
        if uu.is_empty() { None } else { Some(uu) },
    );
    if !out_w.is_null() {
        unsafe { *out_w = entry.width as i32; }
    }
    if !out_h.is_null() {
        unsafe { *out_h = entry.height as i32; }
    }
    write_str_to_buf(&entry.hash, out_hash_buf, out_hash_len);
    IsancBuffer::from_vec(entry.rgba.as_ref().clone())
}
