#pragma once
// ISANC v3.0 — Selective Hardened Runtime Guard Static Library (Layer 1 + Layer 3)
// Compiled as its own static library (isanc_guard) so OLLVM/Hikari/Pluto passes
// (-fla -bcf -sub) apply ONLY to security-critical code without slowing UI/OpenGL.

#include <cstdint>

namespace isanc_guard {

using TamperCallback = void (*)(uint64_t poison_mask);

// Initialize startup .text integrity baseline & run initial anti-debug/RDTSC checks.
// Safe on Linux, native Windows, and Wine (zero false positives).
void init(TamperCallback on_tamper = nullptr, const void* watch_fn = nullptr) noexcept;

// Periodic runtime integrity & anti-debug tick (call from main loop; internally throttled ~15s).
// On tampering: silently poisons license verification keys via callback and arms delayed fault (45-120s).
void tick(double now_sec) noexcept;

// Current tamper poison mask (0 = clean, non-zero = tampered/debugged).
uint64_t poison_mask() noexcept;

// Diagnostic bitmask breakdown for --check / internal verification (0 = clean).
uint32_t last_flags() noexcept;

// Whether startup .text self-integrity baseline was established.
bool text_baseline_ready() noexcept;

} // namespace isanc_guard
