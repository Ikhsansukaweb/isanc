#pragma once
// Compile-time constexpr string encryption (header-only C++17)
// - Zero plaintext in binary .rodata (encrypted with per-site build-time keystream)
// - ScopedXorStr decrypts on the stack and securely zeroes memory on destruction

#include <array>
#include <cstddef>
#include <cstdint>
#include <string>

namespace isanc_sec {

constexpr uint32_t fnv_seed(const char* s, uint32_t init) {
    uint32_t h = init;
    for (size_t i = 0; s[i] != '\0'; ++i) {
        h ^= static_cast<uint8_t>(s[i]);
        h *= 16777619u;
    }
    return h;
}

constexpr uint8_t key_byte(uint32_t seed, size_t idx) {
    uint32_t x = seed ^ (static_cast<uint32_t>(idx) * 0x9E3779B9u + 0x7F4A7C15u);
    x ^= x >> 16;
    x *= 0x85EBCA6Bu;
    x ^= x >> 13;
    x *= 0xC2B2AE35u;
    x ^= x >> 16;
    return static_cast<uint8_t>((x & 0xFFu) | 1u);
}

inline void secure_zero(void* ptr, size_t len) noexcept {
    volatile uint8_t* p = static_cast<volatile uint8_t*>(ptr);
    for (size_t i = 0; i < len; ++i) {
        p[i] = 0u;
    }
}

template <size_t N, uint32_t Seed>
class XorStr {
public:
    constexpr XorStr(const char (&plain)[N]) : data_{} {
        for (size_t i = 0; i < N; ++i) {
            data_[i] = static_cast<uint8_t>(plain[i]) ^ key_byte(Seed, i);
        }
    }

    std::string decrypt() const {
        std::string out(N > 0 ? N - 1 : 0, '\0');
        for (size_t i = 0; i + 1 < N; ++i) {
            out[i] = static_cast<char>(data_[i] ^ key_byte(Seed, i));
        }
        return out;
    }

    constexpr const std::array<uint8_t, N>& raw() const noexcept { return data_; }

private:
    std::array<uint8_t, N> data_;
};

// Stack-allocated RAII decrypted string that scrubs itself when leaving scope
template <size_t N, uint32_t Seed>
class ScopedXorStr {
public:
    explicit ScopedXorStr(const XorStr<N, Seed>& enc) noexcept {
        const auto& raw = enc.raw();
        for (size_t i = 0; i < N; ++i) {
            volatile uint8_t b = raw[i];
            buf_[i] = static_cast<char>(b ^ key_byte(Seed, i));
        }
        if (N > 0) buf_[N - 1] = '\0';
    }

    ~ScopedXorStr() noexcept {
        secure_zero(buf_, N);
    }

    ScopedXorStr(const ScopedXorStr&) = delete;
    ScopedXorStr& operator=(const ScopedXorStr&) = delete;

    const char* c_str() const noexcept { return buf_; }
    constexpr size_t size() const noexcept { return N > 0 ? N - 1 : 0; }
    std::string str() const { return std::string(buf_, size()); }

private:
    char buf_[N];
};

} // namespace isanc_sec

#define ISANC_XOR_SEED_DETAIL()                                                                  \
    (isanc_sec::fnv_seed(                                                                        \
        __TIME__,                                                                                \
        isanc_sec::fnv_seed(                                                                     \
            __DATE__,                                                                            \
            2166136261u ^ (static_cast<uint32_t>(__LINE__) * 2654435761u) ^                      \
                (static_cast<uint32_t>(__COUNTER__) * 40503u))))

#define ISANC_XORSTR(lit)                                                                        \
    ([]() -> std::string {                                                                       \
        constexpr uint32_t _seed = ISANC_XOR_SEED_DETAIL();                                      \
        constexpr isanc_sec::XorStr<sizeof(lit), _seed> _enc(lit);                               \
        return _enc.decrypt();                                                                   \
    }())

// Stack-decrypted, auto-zeroed RAII string (usage: auto s = ISANC_XOR_SCOPED("ntdll.dll"); s.c_str())
#define ISANC_XOR_SCOPED(lit)                                                                    \
    ([]() noexcept {                                                                             \
        constexpr uint32_t _seed = ISANC_XOR_SEED_DETAIL();                                      \
        constexpr isanc_sec::XorStr<sizeof(lit), _seed> _enc(lit);                               \
        return _enc;                                                                             \
    }())

// Convenience macro that evaluates to a temporary ScopedXorStr (valid for full expression)
#define ISANC_XOR_CSTR(lit)                                                                      \
    ([&]() noexcept {                                                                            \
        constexpr uint32_t _seed = ISANC_XOR_SEED_DETAIL();                                      \
        constexpr isanc_sec::XorStr<sizeof(lit), _seed> _enc(lit);                               \
        return isanc_sec::ScopedXorStr<sizeof(lit), _seed>(_enc);                                \
    }())
