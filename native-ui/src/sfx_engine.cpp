#include "sfx_engine.h"

#include <SDL.h>
#include <algorithm>
#include <atomic>
#include <cmath>
#include <cstring>
#include <mutex>

SfxEngine g_sfx;

namespace {

constexpr int kSampleRate = 44100;
constexpr int kMaxVoices = 24;
constexpr float kTwoPi = 6.28318530717958647692f;

struct Voice {
    bool active = false;
    float age = 0.0f;
    float delay = 0.0f;
    float duration = 0.1f;
    float attack = 0.005f;
    float freq0 = 440.0f;
    float freq1 = 440.0f;
    float gain = 0.2f;
    float pan = 0.0f;     // -1.0 left .. +1.0 right
    float phase = 0.0f;
    float phase2 = 0.0f;
    float harmonic = 0.0f; // 2nd harmonic blend
    float noise_amt = 0.0f;
    uint32_t rng = 0x12345678u;
};

struct SynthState {
    std::mutex mtx;
    Voice voices[kMaxVoices];
    std::atomic<bool> enabled{true};
    std::atomic<float> volume{0.55f};
    uint32_t last_hover_ms = 0;
};

SynthState g_synth;

inline float fast_noise(uint32_t& s) {
    s ^= s << 13;
    s ^= s >> 17;
    s ^= s << 5;
    return (static_cast<float>(s & 0xFFFF) / 32768.0f) - 1.0f;
}

void spawn_voice_locked(const Voice& v) {
    for (int i = 0; i < kMaxVoices; ++i) {
        if (!g_synth.voices[i].active) {
            g_synth.voices[i] = v;
            g_synth.voices[i].active = true;
            return;
        }
    }
    // Steal oldest voice
    int oldest = 0;
    float best_age = -1.0f;
    for (int i = 0; i < kMaxVoices; ++i) {
        if (g_synth.voices[i].age > best_age) {
            best_age = g_synth.voices[i].age;
            oldest = i;
        }
    }
    g_synth.voices[oldest] = v;
    g_synth.voices[oldest].active = true;
}

void audio_callback(void* /*userdata*/, Uint8* stream, int len) {
    float* out = reinterpret_cast<float*>(stream);
    int frames = len / static_cast<int>(sizeof(float) * 2);
    std::memset(out, 0, static_cast<size_t>(len));

    if (!g_synth.enabled.load(std::memory_order_relaxed)) {
        return;
    }
    float master = g_synth.volume.load(std::memory_order_relaxed);
    if (master <= 0.001f) return;

    std::lock_guard<std::mutex> lk(g_synth.mtx);
    constexpr float dt = 1.0f / static_cast<float>(kSampleRate);

    for (int f = 0; f < frames; ++f) {
        float mix_l = 0.0f;
        float mix_r = 0.0f;

        for (int i = 0; i < kMaxVoices; ++i) {
            Voice& v = g_synth.voices[i];
            if (!v.active) continue;

            if (v.delay > 0.0f) {
                v.delay -= dt;
                continue;
            }

            float t = v.age;
            if (t >= v.duration) {
                v.active = false;
                continue;
            }
            v.age += dt;

            float norm = t / v.duration;
            // Smooth attack + exponential release envelope
            float env = 1.0f;
            if (v.attack > 0.0f && t < v.attack) {
                env = t / v.attack;
            } else {
                float rel_t = (t - v.attack) / std::max(0.001f, v.duration - v.attack);
                env = std::pow(1.0f - std::clamp(rel_t, 0.0f, 1.0f), 2.1f);
            }

            float freq = v.freq0 + (v.freq1 - v.freq0) * (1.0f - std::pow(1.0f - norm, 2.0f));
            v.phase += kTwoPi * freq * dt;
            if (v.phase > kTwoPi) v.phase -= kTwoPi;

            float sample = std::sin(v.phase);
            if (v.harmonic > 0.001f) {
                v.phase2 += kTwoPi * (freq * 2.0f) * dt;
                if (v.phase2 > kTwoPi) v.phase2 -= kTwoPi;
                sample = sample * (1.0f - v.harmonic) + std::sin(v.phase2) * v.harmonic;
            }
            if (v.noise_amt > 0.001f) {
                float n = fast_noise(v.rng);
                sample = sample * (1.0f - v.noise_amt) + n * v.noise_amt;
            }

            float amp = sample * env * v.gain * master;
            float l_gain = std::clamp(0.75f - v.pan * 0.25f, 0.0f, 1.0f);
            float r_gain = std::clamp(0.75f + v.pan * 0.25f, 0.0f, 1.0f);
            mix_l += amp * l_gain;
            mix_r += amp * r_gain;
        }

        // Soft limiter to guarantee zero clipping
        out[f * 2 + 0] = std::tanh(mix_l);
        out[f * 2 + 1] = std::tanh(mix_r);
    }
}

} // namespace

bool SfxEngine::init() {
    if (initialized_) return true;
    if (SDL_InitSubSystem(SDL_INIT_AUDIO) != 0) {
        return false;
    }

    SDL_AudioSpec want{};
    want.freq = kSampleRate;
    want.format = AUDIO_F32SYS;
    want.channels = 2;
    want.samples = 512;
    want.callback = audio_callback;

    SDL_AudioSpec have{};
    SDL_AudioDeviceID dev = SDL_OpenAudioDevice(nullptr, 0, &want, &have, 0);
    if (dev == 0) {
        return false;
    }
    dev_id_ = static_cast<uint32_t>(dev);
    SDL_PauseAudioDevice(dev, 0);
    initialized_ = true;
    return true;
}

void SfxEngine::shutdown() {
    if (!initialized_) return;
    if (dev_id_ != 0) {
        SDL_CloseAudioDevice(static_cast<SDL_AudioDeviceID>(dev_id_));
        dev_id_ = 0;
    }
    initialized_ = false;
}

void SfxEngine::set_enabled(bool enabled) {
    g_synth.enabled.store(enabled, std::memory_order_relaxed);
}

bool SfxEngine::enabled() const {
    return g_synth.enabled.load(std::memory_order_relaxed);
}

void SfxEngine::set_volume(float vol) {
    g_synth.volume.store(std::clamp(vol, 0.0f, 1.0f), std::memory_order_relaxed);
}

float SfxEngine::volume() const {
    return g_synth.volume.load(std::memory_order_relaxed);
}

void SfxEngine::play(SfxKind kind) {
    if (!initialized_ || !g_synth.enabled.load(std::memory_order_relaxed)) return;

    uint32_t now_ms = SDL_GetTicks();
    if (kind == SfxKind::Hover) {
        if (now_ms - g_synth.last_hover_ms < 55) return;
        g_synth.last_hover_ms = now_ms;
    }

    std::lock_guard<std::mutex> lk(g_synth.mtx);
    auto make_note = [](float delay, float dur, float atk, float f0, float f1, float gain, float pan, float harm = 0.2f, float noise = 0.0f) {
        Voice v;
        v.delay = delay;
        v.duration = dur;
        v.attack = atk;
        v.freq0 = f0;
        v.freq1 = f1;
        v.gain = gain;
        v.pan = pan;
        v.harmonic = harm;
        v.noise_amt = noise;
        return v;
    };

    switch (kind) {
        case SfxKind::IntroChime:
            // Rocket thruster ignition whoosh rising into space
            spawn_voice_locked(make_note(0.00f, 1.05f, 0.14f, 95.0f, 360.0f, 0.22f, -0.35f, 0.18f, 0.72f));
            spawn_voice_locked(make_note(0.08f, 0.95f, 0.18f, 180.0f, 640.0f, 0.12f, 0.10f, 0.25f, 0.40f));
            spawn_voice_locked(make_note(0.00f, 1.00f, 0.10f, 68.0f, 120.0f, 0.18f, 0.00f, 0.10f, 0.12f));
            break;

        case SfxKind::PlanetImpact:
            // Dramatic cinematic planet shatter: sub-bass shockwave + debris crackle + crystalline ISANC emerge chord
            spawn_voice_locked(make_note(0.00f, 0.85f, 0.004f, 145.0f, 34.0f, 0.42f,  0.00f, 0.15f, 0.22f)); // sub-bass boom
            spawn_voice_locked(make_note(0.00f, 0.55f, 0.003f, 900.0f, 120.0f, 0.30f, -0.25f, 0.08f, 0.88f)); // shatter burst L
            spawn_voice_locked(make_note(0.02f, 0.62f, 0.005f, 750.0f, 95.0f, 0.28f,  0.25f, 0.08f, 0.88f)); // shatter burst R
            spawn_voice_locked(make_note(0.22f, 1.25f, 0.18f, 261.63f, 261.63f, 0.16f, -0.30f, 0.22f)); // C4 pad
            spawn_voice_locked(make_note(0.30f, 1.25f, 0.12f, 523.25f, 523.25f, 0.15f,  0.30f, 0.28f)); // C5 shimmer
            spawn_voice_locked(make_note(0.38f, 1.30f, 0.10f, 783.99f, 783.99f, 0.14f, -0.18f, 0.30f)); // G5 shimmer
            spawn_voice_locked(make_note(0.46f, 1.35f, 0.10f, 1174.66f, 1174.66f, 0.12f, 0.18f, 0.26f)); // D6 gleam
            break;

        case SfxKind::Hover:
            spawn_voice_locked(make_note(0.00f, 0.035f, 0.003f, 980.0f, 1280.0f, 0.055f, 0.0f, 0.15f));
            break;

        case SfxKind::Click:
            spawn_voice_locked(make_note(0.00f, 0.055f, 0.002f, 640.0f, 920.0f, 0.14f, 0.0f, 0.20f));
            spawn_voice_locked(make_note(0.00f, 0.025f, 0.001f, 2200.0f, 1400.0f, 0.06f, 0.0f, 0.0f, 0.45f));
            break;

        case SfxKind::TabSwitch:
            spawn_voice_locked(make_note(0.00f, 0.11f, 0.015f, 380.0f, 760.0f, 0.11f, -0.15f, 0.20f));
            spawn_voice_locked(make_note(0.03f, 0.12f, 0.012f, 620.0f, 980.0f, 0.09f,  0.15f, 0.25f));
            spawn_voice_locked(make_note(0.00f, 0.08f, 0.010f, 400.0f, 1200.0f, 0.035f, 0.0f, 0.0f, 0.75f));
            break;

        case SfxKind::ToggleOn:
            spawn_voice_locked(make_note(0.00f, 0.085f, 0.004f, 460.0f, 880.0f, 0.15f, 0.10f, 0.22f));
            break;

        case SfxKind::ToggleOff:
            spawn_voice_locked(make_note(0.00f, 0.085f, 0.004f, 760.0f, 410.0f, 0.13f, -0.10f, 0.18f));
            break;

        case SfxKind::Success:
            spawn_voice_locked(make_note(0.00f, 0.28f, 0.008f, 587.33f, 587.33f, 0.18f, -0.25f, 0.25f)); // D5
            spawn_voice_locked(make_note(0.08f, 0.32f, 0.008f, 880.00f, 880.00f, 0.18f,  0.00f, 0.25f)); // A5
            spawn_voice_locked(make_note(0.16f, 0.55f, 0.010f, 1174.66f, 1174.66f, 0.20f, 0.25f, 0.30f)); // D6
            break;

        case SfxKind::Unlock:
            // Grand license unlock chime
            spawn_voice_locked(make_note(0.00f, 0.90f, 0.05f, 196.00f, 196.00f, 0.18f,  0.00f, 0.15f)); // G3
            spawn_voice_locked(make_note(0.00f, 0.35f, 0.01f, 523.25f, 523.25f, 0.17f, -0.30f, 0.25f)); // C5
            spawn_voice_locked(make_note(0.07f, 0.38f, 0.01f, 659.25f, 659.25f, 0.17f, -0.10f, 0.25f)); // E5
            spawn_voice_locked(make_note(0.14f, 0.45f, 0.01f, 783.99f, 783.99f, 0.18f,  0.15f, 0.25f)); // G5
            spawn_voice_locked(make_note(0.22f, 0.85f, 0.01f, 1046.50f, 1046.50f, 0.22f, 0.30f, 0.35f)); // C6
            break;

        case SfxKind::Error:
            spawn_voice_locked(make_note(0.00f, 0.14f, 0.006f, 260.0f, 190.0f, 0.19f, -0.10f, 0.35f));
            spawn_voice_locked(make_note(0.11f, 0.20f, 0.006f, 210.0f, 145.0f, 0.20f,  0.10f, 0.35f));
            break;

        case SfxKind::Toast:
            spawn_voice_locked(make_note(0.00f, 0.22f, 0.006f, 783.99f, 783.99f, 0.12f, -0.15f, 0.22f));
            spawn_voice_locked(make_note(0.07f, 0.30f, 0.008f, 1046.50f, 1046.50f, 0.13f, 0.15f, 0.25f));
            break;
    }
}
