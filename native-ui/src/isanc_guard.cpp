// ISANC v3.0 — Selective Hardened Guard Core (isanc_guard static library)
// Layer 1: Selective OLLVM annotations (fla/bcf/sub) + hand-crafted CFF, MBA, opaque predicates
// Layer 2: Compile-time stack-zeroed string encryption (ISANC_XOR_CSTR)
// Layer 3: NTAPI NtQueryInformationProcess (0x07/0x1E/0x1F), PEB read, Linux TracerPid,
//          CPU RDTSC single-step timing trap, PE .text self-integrity hash & 0xCC scan,
//          silent delayed key poisoning (no immediate exit(0)).

#include "isanc_guard.hpp"
#include "isanc_xorstr.hpp"

#include <atomic>
#include <cstddef>
#include <cstdint>
#include <cstring>

#ifdef _WIN32
#ifndef WIN32_LEAN_AND_MEAN
#define WIN32_LEAN_AND_MEAN
#endif
#ifndef NOMINMAX
#define NOMINMAX
#endif
#include <windows.h>
#include <intrin.h>
#else
#include <cstdio>
#include <cstdlib>
#if defined(__x86_64__) || defined(__i386__)
#include <x86intrin.h>
#endif
#endif

// Selective OLLVM / Hikari / Pluto function annotation (applied ONLY to this static library)
#if defined(__clang__)
#define ISANC_PROTECT __attribute__((noinline, used, annotate("fla"), annotate("bcf"), annotate("sub")))
#elif defined(__GNUC__)
#define ISANC_PROTECT __attribute__((noinline, used))
#else
#define ISANC_PROTECT
#endif

namespace isanc_guard {
namespace {

// Runtime-seeded volatile anchors so compilers cannot constant-fold opaque predicates
volatile uint32_t g_opaque_seed = 0x5A3C96E1u;
volatile uint64_t g_sink = 0;

// Masked baseline state (never stored in plaintext)
std::atomic<uint64_t> g_hash_mask{0xA7C9E1534B2D8F61ull};
std::atomic<uint64_t> g_text_hash_masked{0};
std::atomic<uintptr_t> g_text_base_masked{0};
std::atomic<size_t> g_text_size{0};
std::atomic<bool> g_baseline_ok{false};

std::atomic<uint64_t> g_poison_masked{0x6E3B91C4D5A2087Full};
constexpr uint64_t kPoisonKey = 0x6E3B91C4D5A2087Full;
std::atomic<uint32_t> g_last_flags{0};
std::atomic<double> g_last_tick_sec{-30.0};
std::atomic<double> g_fault_deadline_sec{-1.0};
std::atomic<uint32_t> g_rdtsc_strike{0};
std::atomic<TamperCallback> g_tamper_cb{nullptr};
std::atomic<const void*> g_watch_fn{nullptr};

// ========================================================================= //
// Layer 1: Mixed-Boolean-Arithmetic (MBA) & Opaque Predicates
// ========================================================================= //

ISANC_PROTECT uint32_t mba_add(uint32_t a, uint32_t b) noexcept {
    // Equivalent to (a + b) via bitwise identity: (a ^ b) + 2*(a & b)
    uint32_t x = a ^ b;
    uint32_t c = (a & b) << 1;
    uint32_t r = (x | c) + (x & c);
    return r;
}

ISANC_PROTECT uint32_t mba_xor(uint32_t a, uint32_t b) noexcept {
    // Equivalent to (a ^ b): (a | b) - (a & b)
    return (a | b) - (a & b);
}

ISANC_PROTECT bool opaque_always_true() noexcept {
    uint32_t x = g_opaque_seed;
    // Product of two consecutive integers is always even
    return ((x * mba_add(x, 1u)) & 1u) == 0u;
}

ISANC_PROTECT uint64_t read_tsc_counter() noexcept {
#if defined(_WIN32) && (defined(_M_X64) || defined(__x86_64__) || defined(_M_IX86) || defined(__i386__))
    return static_cast<uint64_t>(__rdtsc());
#elif defined(__x86_64__) || defined(__i386__)
    return static_cast<uint64_t>(__rdtsc());
#else
    return 0ull;
#endif
}

// ========================================================================= //
// Layer 3A: Direct NTAPI / PEB Anti-Debug (Windows) & TracerPid (Linux)
// ========================================================================= //

#ifdef _WIN32
using FnNtQueryInformationProcess = LONG(NTAPI*)(
    HANDLE ProcessHandle,
    ULONG ProcessInformationClass,
    PVOID ProcessInformation,
    ULONG ProcessInformationLength,
    PULONG ReturnLength
);

ISANC_PROTECT uint32_t check_win_anti_debug() noexcept {
    uint32_t flags = 0;

    // 1. Direct PEB->BeingDebugged check (no static IsDebuggerPresent import!)
#if defined(_M_X64) || defined(__x86_64__)
    const uint8_t* peb = reinterpret_cast<const uint8_t*>(__readgsqword(0x60));
    if (peb && peb[0x02] != 0) {
        flags |= 0x08u;
    }
#endif

    // 2. Dynamic ntdll!NtQueryInformationProcess lookup (strings encrypted at compile time & zeroed on scope exit)
    auto ntdll_name = ISANC_XOR_CSTR("ntdll.dll");
    HMODULE h_ntdll = GetModuleHandleA(ntdll_name.c_str());
    if (!h_ntdll) {
        return flags;
    }
    auto fn_name = ISANC_XOR_CSTR("NtQueryInformationProcess");
    auto fn_ntq = reinterpret_cast<FnNtQueryInformationProcess>(
        reinterpret_cast<void*>(GetProcAddress(h_ntdll, fn_name.c_str())));
    if (!fn_ntq) {
        return flags;
    }

    HANDLE cur_proc = reinterpret_cast<HANDLE>(static_cast<intptr_t>(-1));

    // ProcessDebugPort (0x07): non-zero when attached to a user-mode debugger
    ULONG_PTR debug_port = 0;
    ULONG ret_len = 0;
    LONG st_port = fn_ntq(cur_proc, 0x07u, &debug_port, sizeof(debug_port), &ret_len);
    if (st_port == 0 && debug_port != 0) {
        flags |= 0x01u;
    }

    // ProcessDebugObjectHandle (0x1E): STATUS_SUCCESS (0) + non-null handle means debug object exists
    HANDLE debug_obj = nullptr;
    ret_len = 0;
    LONG st_obj = fn_ntq(cur_proc, 0x1Eu, &debug_obj, sizeof(debug_obj), &ret_len);
    if (st_obj == 0 && debug_obj != nullptr) {
        flags |= 0x02u;
    }

    // ProcessDebugFlags (0x1F): 0 means NoDebugInherit is cleared (debugger attached); 1 = clean
    ULONG debug_flags = 1u;
    ret_len = 0;
    LONG st_flg = fn_ntq(cur_proc, 0x1Fu, &debug_flags, sizeof(debug_flags), &ret_len);
    if (st_flg == 0 && ret_len >= sizeof(ULONG) && debug_flags == 0u) {
        flags |= 0x04u;
    }

    return flags;
}
#else
ISANC_PROTECT uint32_t check_linux_anti_debug() noexcept {
    uint32_t flags = 0;
    auto path = ISANC_XOR_CSTR("/proc/self/status");
    FILE* f = std::fopen(path.c_str(), "r");
    if (!f) {
        return 0;
    }
    auto key = ISANC_XOR_CSTR("TracerPid:");
    char line[256] = {};
    while (std::fgets(line, sizeof(line), f)) {
        if (std::strncmp(line, key.c_str(), key.size()) == 0) {
            long pid = std::strtol(line + key.size(), nullptr, 10);
            if (pid > 0) {
                flags |= 0x01u;
            }
            break;
        }
    }
    std::fclose(f);
    isanc_sec::secure_zero(line, sizeof(line));
    return flags;
}
#endif

// ========================================================================= //
// Layer 3B: RDTSC Single-Step Timing Trap
// ========================================================================= //

ISANC_PROTECT uint32_t check_rdtsc_timing() noexcept {
#if defined(__x86_64__) || defined(_M_X64) || defined(__i386__) || defined(_M_IX86)
    uint64_t t0 = read_tsc_counter();
    uint32_t acc = g_opaque_seed ^ 0x13579BDFu;
    for (uint32_t i = 0; i < 128u; ++i) {
        acc = mba_add(mba_xor(acc, i * 0x9E3779B9u), (acc >> 5) | (acc << 27));
    }
    g_sink = acc;
    uint64_t t1 = read_tsc_counter();
    uint64_t delta = (t1 >= t0) ? (t1 - t0) : 0ull;

    // 128 integer ops take ~1k-15k cycles; 500M cycles (~150-250ms) only occurs when single-stepping
    // Require 2 consecutive spikes to avoid false positives from OS thread preemption or VM pause
    if (delta > 500000000ull) {
        uint32_t strikes = g_rdtsc_strike.fetch_add(1u, std::memory_order_relaxed) + 1u;
        if (strikes >= 2u) {
            return 0x40u;
        }
    } else {
        g_rdtsc_strike.store(0u, std::memory_order_relaxed);
    }
#endif
    return 0u;
}

// ========================================================================= //
// Layer 3C: .text Self-Integrity Hash & Software Breakpoint (0xCC) Scan
// ========================================================================= //

ISANC_PROTECT uint64_t fnv1a_region(const uint8_t* ptr, size_t len) noexcept {
    // Fast streaming FNV-1a 64-bit over executable code section
    uint64_t h = 0xCBF29CE484222325ull;
    // Step by 1 byte up to 4MB, or strided if larger to keep tick < 2ms
    size_t stride = (len > (4u * 1024u * 1024u)) ? 4u : 1u;
    for (size_t i = 0; i < len; i += stride) {
        h ^= static_cast<uint64_t>(ptr[i]);
        h *= 0x100000001B3ull;
    }
    return h;
}

ISANC_PROTECT bool has_int3_breakpoint(const void* fn_ptr, size_t scan_bytes) noexcept {
    if (!fn_ptr) return false;
    const auto* p = reinterpret_cast<const uint8_t*>(fn_ptr);
    for (size_t i = 0; i < scan_bytes; ++i) {
        // Check prologue for INT3 (0xCC) software breakpoints
        if (p[i] == 0xCCu) {
            return true;
        }
    }
    return false;
}

ISANC_PROTECT bool locate_text_section(uintptr_t& out_base, size_t& out_size) noexcept {
#ifdef _WIN32
    HMODULE mod = GetModuleHandleA(nullptr);
    if (!mod) return false;
    const auto* base = reinterpret_cast<const uint8_t*>(mod);
    const auto* dos = reinterpret_cast<const IMAGE_DOS_HEADER*>(base);
    if (dos->e_magic != IMAGE_DOS_SIGNATURE) return false;
    const auto* nt = reinterpret_cast<const IMAGE_NT_HEADERS*>(base + dos->e_lfanew);
    if (nt->Signature != IMAGE_NT_SIGNATURE) return false;

    auto target_sec = ISANC_XOR_CSTR(".text");
    const auto* sec = IMAGE_FIRST_SECTION(nt);
    const WORD nsec = nt->FileHeader.NumberOfSections;
    for (WORD i = 0; i < nsec; ++i) {
        if (std::strncmp(reinterpret_cast<const char*>(sec[i].Name), target_sec.c_str(), 5) == 0) {
            size_t sz = sec[i].Misc.VirtualSize ? sec[i].Misc.VirtualSize : sec[i].SizeOfRawData;
            if (sz > 64u) {
                out_base = reinterpret_cast<uintptr_t>(base + sec[i].VirtualAddress);
                out_size = sz;
                return true;
            }
        }
    }
    return false;
#else
    // On Linux ELF, hash a deterministic code window covering our guarded security routines
    out_base = reinterpret_cast<uintptr_t>(&fnv1a_region);
    out_size = 256u;
    return out_base != 0;
#endif
}

ISANC_PROTECT uint32_t check_code_integrity() noexcept {
    uint32_t flags = 0;
    if (g_baseline_ok.load(std::memory_order_acquire)) {
        uint64_t mask = g_hash_mask.load(std::memory_order_relaxed);
        uintptr_t base = g_text_base_masked.load(std::memory_order_relaxed) ^ static_cast<uintptr_t>(mask);
        size_t sz = g_text_size.load(std::memory_order_relaxed);
        if (base != 0 && sz > 0) {
            uint64_t cur = fnv1a_region(reinterpret_cast<const uint8_t*>(base), sz);
            uint64_t expected = g_text_hash_masked.load(std::memory_order_relaxed) ^ mask;
            if (cur != expected) {
                flags |= 0x10u;
            }
        }
    }

    // Check first 8 bytes (prologue) of critical routines for 0xCC (INT 3) breakpoints
    const void* watched = g_watch_fn.load(std::memory_order_acquire);
    if (has_int3_breakpoint(reinterpret_cast<const void*>(&check_rdtsc_timing), 8u) ||
        (watched && has_int3_breakpoint(watched, 8u))) {
        flags |= 0x20u;
    }

    return flags;
}

// ========================================================================= //
// Layer 1 + Layer 3D: Control-Flow-Flattened Orchestrator & Delayed Poisoning
// ========================================================================= //

ISANC_PROTECT uint32_t run_flattened_sweep(bool is_init, double now_sec) noexcept {
    // Hand-crafted Control Flow Flattening state machine (further amplified if OLLVM -fla is enabled)
    const uint32_t key = mba_xor(g_opaque_seed, 0x2F4A7C19u);
    constexpr uint32_t S_INIT_BASE = 0x11u;
    constexpr uint32_t S_DBG       = 0x22u;
    constexpr uint32_t S_TIMING    = 0x33u;
    constexpr uint32_t S_INTEGRITY = 0x44u;
    constexpr uint32_t S_POISON    = 0x55u;
    constexpr uint32_t S_BOGUS     = 0x66u;
    constexpr uint32_t S_DONE      = 0x77u;

    uint32_t state = mba_xor(is_init ? S_INIT_BASE : S_DBG, key);
    uint32_t acc_flags = 0u;
    int guard_iters = 0;

    while (guard_iters++ < 16) {
        uint32_t cur = mba_xor(state, key);
        switch (cur) {
            case S_INIT_BASE: {
                uintptr_t base = 0;
                size_t sz = 0;
                if (locate_text_section(base, sz)) {
                    uint64_t mask = (read_tsc_counter() ^ 0xA7C9E1534B2D8F61ull) | 1ull;
                    uint64_t h = fnv1a_region(reinterpret_cast<const uint8_t*>(base), sz);
                    g_hash_mask.store(mask, std::memory_order_relaxed);
                    g_text_base_masked.store(base ^ static_cast<uintptr_t>(mask), std::memory_order_relaxed);
                    g_text_size.store(sz, std::memory_order_relaxed);
                    g_text_hash_masked.store(h ^ mask, std::memory_order_relaxed);
                    g_baseline_ok.store(true, std::memory_order_release);
                }
                state = mba_xor(opaque_always_true() ? S_DBG : S_BOGUS, key);
                break;
            }
            case S_DBG: {
#ifdef _WIN32
                acc_flags |= check_win_anti_debug();
#else
                acc_flags |= check_linux_anti_debug();
#endif
                state = mba_xor(opaque_always_true() ? S_TIMING : S_BOGUS, key);
                break;
            }
            case S_TIMING: {
                acc_flags |= check_rdtsc_timing();
                state = mba_xor(S_INTEGRITY, key);
                break;
            }
            case S_INTEGRITY: {
                acc_flags |= check_code_integrity();
                state = mba_xor(S_POISON, key);
                break;
            }
            case S_POISON: {
                g_last_flags.store(acc_flags, std::memory_order_relaxed);
                if (acc_flags != 0u) {
                    // Silent key poisoning (do NOT call exit(0)!)
                    uint64_t cur_p = g_poison_masked.load(std::memory_order_relaxed) ^ kPoisonKey;
                    uint64_t next_p = cur_p |
                        (static_cast<uint64_t>(acc_flags) * 0x9E3779B97F4A7C15ull) | 1ull;
                    g_poison_masked.store(next_p ^ kPoisonKey, std::memory_order_release);
                    if (TamperCallback cb = g_tamper_cb.load(std::memory_order_acquire)) {
                        cb(next_p);
                    }

                    // Arm delayed silent fault 45-120s in the future so call stack cannot be traced to check
                    double cur_dl = g_fault_deadline_sec.load(std::memory_order_relaxed);
                    if (cur_dl < 0.0 && now_sec >= 0.0) {
                        double delay = 45.0 + static_cast<double>(read_tsc_counter() % 75ull);
                        g_fault_deadline_sec.store(now_sec + delay, std::memory_order_release);
                    }
                }
                state = mba_xor(S_DONE, key);
                break;
            }
            case S_BOGUS: {
                // Opaque bogus control-flow block (never executed at runtime, complicates decompilers)
                uint32_t decoy = mba_add(acc_flags, 0xDEADBEEFu);
                g_sink = mba_xor(decoy, key);
                state = mba_xor(S_DONE, key);
                break;
            }
            case S_DONE:
            default:
                return acc_flags;
        }
    }
    return acc_flags;
}

} // namespace

ISANC_PROTECT void init(TamperCallback on_tamper, const void* watch_fn) noexcept {
    g_tamper_cb.store(on_tamper, std::memory_order_release);
    g_watch_fn.store(watch_fn, std::memory_order_release);
    // Stir runtime seed from TSC so opaque constants vary per launch
    uint64_t tsc = read_tsc_counter();
    g_opaque_seed = static_cast<uint32_t>((tsc ^ (tsc >> 32)) | 1u);
    (void)run_flattened_sweep(true, 0.0);
}

ISANC_PROTECT void tick(double now_sec) noexcept {
    // Check if delayed silent fault has matured
    double dl = g_fault_deadline_sec.load(std::memory_order_acquire);
    if (dl > 0.0 && now_sec >= dl) {
        // Delayed unrecoverable trap (detached from detection site by 45-120s)
#if defined(__clang__) || defined(__GNUC__)
        __builtin_trap();
#else
        volatile int* p = nullptr;
        *p = 0;
#endif
    }

    double last = g_last_tick_sec.load(std::memory_order_relaxed);
    if (now_sec - last < 15.0) {
        return;
    }
    g_last_tick_sec.store(now_sec, std::memory_order_relaxed);
    (void)run_flattened_sweep(false, now_sec);
}

ISANC_PROTECT uint64_t poison_mask() noexcept {
    return g_poison_masked.load(std::memory_order_acquire) ^ kPoisonKey;
}

uint32_t last_flags() noexcept {
    return g_last_flags.load(std::memory_order_relaxed);
}

bool text_baseline_ready() noexcept {
    return g_baseline_ok.load(std::memory_order_acquire);
}

} // namespace isanc_guard
