#pragma once

#include <cstdint>

enum class SfxKind : uint8_t {
    IntroChime = 0,
    Hover,
    Click,
    TabSwitch,
    ToggleOn,
    ToggleOff,
    Success,
    Error,
    Toast,
    Unlock,
    PlanetImpact,
};

class SfxEngine {
public:
    bool init();
    void shutdown();

    void play(SfxKind kind);
    void set_enabled(bool enabled);
    bool enabled() const;
    void set_volume(float vol); // 0.0 .. 1.0
    float volume() const;

private:
    bool initialized_ = false;
    uint32_t dev_id_ = 0;
};

extern SfxEngine g_sfx;
