#pragma once
// Compile-time constexpr string encryption (header-only C++17, zero plaintext in binary .rodata)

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
    return static_cast<uint8_t>((x & 0xFFu) | 1u);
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

private:
    std::array<uint8_t, N> data_;
};

} // namespace isanc_sec

#define ISANC_XORSTR(lit)                                                                        \
    ([]() -> std::string {                                                                       \
        constexpr uint32_t _seed =                                                               \
            isanc_sec::fnv_seed(__TIME__, 2166136261u ^ (static_cast<uint32_t>(__LINE__) * 2654435761u) ^ (static_cast<uint32_t>(__COUNTER__) * 40503u)); \
        constexpr isanc_sec::XorStr<sizeof(lit), _seed> _enc(lit);                               \
        return _enc.decrypt();                                                                   \
    }())
