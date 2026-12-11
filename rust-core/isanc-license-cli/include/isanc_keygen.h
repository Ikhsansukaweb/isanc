#pragma once

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

// Returns 1 on success (writes hex pubkey into out_pubkey), 0 on error (writes message to out_err).
int32_t isanc_keygen_check_master(
    const char* key_path,
    char* out_pubkey,
    size_t out_pubkey_len,
    char* out_err,
    size_t out_err_len
);

// Issues an offline Ed25519 license key.
// Returns 1 on success (writes ISANC.<payload>.<sig> into out_token & summary into out_info), 0 on error.
int32_t isanc_keygen_issue(
    const char* key_path,
    const char* hwid,
    int32_t days,
    int32_t max_bots,
    const char* custom_id,
    char* out_token,
    size_t out_token_len,
    char* out_info,
    size_t out_info_len
);

// Verifies an ISANC.<payload>.<sig> token using the master key.
// Returns 1 if valid (writes details to out_info), 0 if invalid/error (writes reason to out_info).
int32_t isanc_keygen_verify(
    const char* key_path,
    const char* token,
    char* out_info,
    size_t out_info_len
);

#ifdef __cplusplus
}
#endif
