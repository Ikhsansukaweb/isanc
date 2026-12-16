#pragma once

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

// Packed 8-byte 3D voxel matching World3DVoxel in native-ui/src/app_state.h
typedef struct IsancVoxel3D {
    int16_t dx;
    int16_t dy;
    int16_t dz;
    uint8_t mat_id;
    uint8_t face_mask;
} IsancVoxel3D;

typedef struct IsancLicenseInfo {
    int32_t valid;          // 1 = valid & active, 0 = locked/expired/invalid
    int64_t issued_at;      // unix seconds
    int64_t expires_at;     // unix seconds
    int32_t days_left;      // ceiling days remaining
    int32_t max_bots;       // licensed max concurrent bots (0 = unlimited)
    char key_id[64];
    char hwid[64];
    char status_msg[256];
} IsancLicenseInfo;

typedef struct IsancBuffer {
    uint8_t* ptr;
    size_t len;
    size_t cap;
} IsancBuffer;

// Lifecycle (zero local TCP/UDP ports, zero Node.js)
int32_t isanc_core_init(const char* data_dir);
void isanc_core_shutdown(void);

// Memory free helpers for buffers/strings returned by Rust
void isanc_free_string(char* ptr);
void isanc_free_buffer(IsancBuffer buf);

// Offline 30-day Ed25519 + HWID Licenser
int32_t isanc_license_get_hwid(char* out_buf, size_t out_len);
void isanc_license_check(IsancLicenseInfo* out_info);
int32_t isanc_license_activate(const char* token, char* err_buf, size_t err_len);
void isanc_license_clear(void);

// Runtime anti-tamper / anti-debug bridge (silently poisons crypto/license keys on tamper)
void isanc_security_report_tamper(uint64_t poison_mask);
uint64_t isanc_security_status(void);

// Embedded assets & PNG decoder (eliminates external libpng16 DLL & assets folder dependency!)
// Returns RGBA8888 buffer (len = width * height * 4); free with isanc_free_buffer.
IsancBuffer isanc_decode_png_file(const char* path, int32_t* out_w, int32_t* out_h);
IsancBuffer isanc_get_embedded_asset(const char* name);
IsancBuffer isanc_decode_embedded_png(const char* name, int32_t* out_w, int32_t* out_h);

// Unified in-process RPC (direct memory call — replaces HTTP 127.0.0.1:3003!)
// method: "GET" | "POST" | "DELETE"
// path:   same API routes ("/api/bots", "/api/bot/<id>/connect", "/api/friends", etc.)
// body:   JSON string or empty
// Returns heap-allocated JSON string (free with isanc_free_string), writes HTTP-like status to *out_status.
char* isanc_core_request(const char* method, const char* path, const char* body, int32_t* out_status);

// Direct Zero-Copy-Style Binary Voxels & Skin RGBA Fetchers (no Base64 overhead!)
// Returns packed IsancVoxel3D array in IsancBuffer (count = len / 8), plus metadata JSON in *out_meta_json.
IsancBuffer isanc_core_get_world3d_raw(
    const char* bot_id,
    int32_t radius,
    int32_t y_below,
    int32_t y_above,
    int32_t has_cut_y,
    int32_t cut_y,
    char** out_meta_json
);

// Returns raw RGBA pixels (width * height * 4) for player/bot skin; writes hash to out_hash_buf.
IsancBuffer isanc_core_get_skin_rgba(
    const char* bot_id,
    const char* username,
    const char* uuid,
    int32_t* out_w,
    int32_t* out_h,
    char* out_hash_buf,
    size_t out_hash_len
);

#ifdef __cplusplus
}
#endif
