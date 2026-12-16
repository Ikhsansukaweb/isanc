// ISANC v3.0 — 100% Standalone Native Desktop App (Linux ELF + Windows PE32+ .exe)
// Zero local IP/port, Zero Node.js runtime — Powered by embedded Rust Bedrock 1.26.60 Core
// + Offline 30-Day Ed25519 HWID Licenser + Procedural SDL2 SFX + Smooth Animations

#include "app_state.h"
#include "imgui.h"
#include "imgui_impl_opengl3.h"
#include "imgui_impl_sdl2.h"
#include "isanc_core.h"
#include "isanc_guard.hpp"
#include "isanc_xorstr.hpp"
#include "net_client.h"
#include "sfx_engine.h"
#include "theme.h"
#include "win32_clipboard.hpp"

#ifdef _WIN32
#ifndef WIN32_LEAN_AND_MEAN
#define WIN32_LEAN_AND_MEAN
#endif
#ifndef NOMINMAX
#define NOMINMAX
#endif
#include <windows.h>
#else
#include <unistd.h>
#endif

#include <GL/gl.h>
#include <SDL.h>
#include <algorithm>
#include <chrono>
#include <cmath>
#include <cstdlib>
#include <cstring>
#include <filesystem>
#include <iostream>
#include <thread>

namespace fs = std::filesystem;

static fs::path get_executable_dir() {
#ifdef _WIN32
    char buf[MAX_PATH] = {};
    DWORD n = GetModuleFileNameA(nullptr, buf, MAX_PATH);
    if (n > 0 && n < MAX_PATH) {
        return fs::path(buf).parent_path();
    }
#else
    char buf[1024] = {};
    ssize_t n = ::readlink("/proc/self/exe", buf, sizeof(buf) - 1);
    if (n > 0) {
        buf[n] = '\0';
        return fs::path(buf).parent_path();
    }
#endif
    return fs::current_path();
}

static std::string detect_data_dir(int argc, char** argv, std::string& out_project_root) {
    for (int i = 1; i + 1 < argc; ++i) {
        if (std::strcmp(argv[i], "--data") == 0 || std::strcmp(argv[i], "--data-dir") == 0) {
            out_project_root = fs::path(argv[i + 1]).parent_path().string();
            return argv[i + 1];
        }
        if (std::strcmp(argv[i], "--root") == 0 || std::strcmp(argv[i], "--repo") == 0) {
            out_project_root = argv[i + 1];
            return (fs::path(out_project_root) / "data").string();
        }
    }
    if (const char* env_d = std::getenv(ISANC_XOR_CSTR("ISANC_DATA_DIR").c_str())) {
        if (env_d[0]) {
            out_project_root = fs::path(env_d).parent_path().string();
            return env_d;
        }
    }
    fs::path exe_dir = get_executable_dir();
    std::error_code ec;
    fs::path cur = exe_dir;
    auto cfg_name = ISANC_XOR_CSTR("app_config.json");
    auto lic_name = ISANC_XOR_CSTR("license.dat");
    for (int k = 0; k < 4; ++k) {
        if (fs::exists(cur / "data" / cfg_name.c_str(), ec) || fs::exists(cur / "data" / lic_name.c_str(), ec)) {
            out_project_root = cur.string();
            return (cur / "data").string();
        }
        if (!cur.has_parent_path() || cur == cur.parent_path()) break;
        cur = cur.parent_path();
    }

#ifdef _WIN32
    if (const char* appdata = std::getenv("LOCALAPPDATA")) {
        if (appdata[0]) {
            fs::path p = fs::path(appdata) / "isanc";
            out_project_root = p.string();
            return (p / "data").string();
        }
    }
#else
    if (const char* home = std::getenv("HOME")) {
        if (home[0]) {
            fs::path p = fs::path(home) / ".local" / "share" / "isanc";
            out_project_root = p.string();
            return (p / "data").string();
        }
    }
#endif
    out_project_root = exe_dir.string();
    return (exe_dir / "data").string();
}

struct LicenseUiState {
    IsancLicenseInfo info{};
    char token_buf[2048] = {};
    char feedback_msg[256] = {};
    bool feedback_is_err = false;
    double last_check_sec = -10.0;

    // Smooth UI animations
    float enter_t = 0.0f;
    float shake_t = 0.0f;
    float copied_timer = 0.0f;
    float unlock_anim_t = -1.0f; // >= 0 during 0.75s celebration before entering app

    void refresh() {
        isanc_license_check(&info);
    }
};

struct AppAnimState {
    float splash_t = 0.0f;
    bool splash_done = false;
    bool splash_chime_played = false;
    bool splash_impact_played = false;

    int prev_page = 0;
    float page_fade_t = 1.0f;

    // Smooth sliding pill indicator in top navbar
    float nav_pill_x = 0.0f;
    float nav_pill_w = 0.0f;
    bool nav_pill_init = false;

    // Animated toast state
    float toast_slide = 0.0f;
    std::string last_toast_msg;
};

static bool looks_like_license_token(const char* raw) {
    if (!raw) return false;
    std::string s(raw);
    while (!s.empty() && std::isspace(static_cast<unsigned char>(s.front()))) s.erase(s.begin());
    while (!s.empty() && std::isspace(static_cast<unsigned char>(s.back()))) s.pop_back();
    if (s.rfind(ISANC_XOR_CSTR("ISANC.").c_str(), 0) != 0) return false;
    size_t p1 = s.find('.', 6);
    return p1 != std::string::npos && p1 > 10 && s.size() - p1 > 30;
}

// ========================================================================= //
// Cinematic 3-Act Boot Intro: Rocket Smashes Planet -> Shatters -> ISANC Emerges
// (~2.75s, skippable on click / Space / Enter, replayable from Settings)
// ========================================================================= //
static void render_boot_splash(UiState& ui, AppAnimState& anim, float time_sec, float dt) {
    constexpr float kImpactAt = 1.05f;
    constexpr float kSplashDuration = 2.75f;
    anim.splash_t += dt;
    if (!anim.splash_chime_played) {
        anim.splash_chime_played = true;
        g_sfx.play(SfxKind::IntroChime);
    }
    if (!anim.splash_impact_played && anim.splash_t >= kImpactAt) {
        anim.splash_impact_played = true;
        g_sfx.play(SfxKind::PlanetImpact);
    }

    if (ImGui::IsMouseClicked(0) || ImGui::IsKeyPressed(ImGuiKey_Space) || ImGui::IsKeyPressed(ImGuiKey_Enter)) {
        if (anim.splash_t > 0.25f) {
            anim.splash_t = std::max(anim.splash_t, kSplashDuration - 0.16f);
        }
    }
    if (anim.splash_t >= kSplashDuration) {
        anim.splash_done = true;
        return;
    }

    const ImGuiViewport* vp = ImGui::GetMainViewport();
    ImDrawList* dl = ImGui::GetWindowDrawList();
    ImVec2 wp = vp->WorkPos;
    ImVec2 ws = vp->WorkSize;
    float unit = std::clamp(std::min(ws.x / 1280.0f, ws.y / 760.0f), 0.62f, 1.35f);

    float p = anim.splash_t / kSplashDuration;
    float fade_out = (p > 0.86f) ? (1.0f - (p - 0.86f) / 0.14f) : 1.0f;
    float global_a = std::clamp(fade_out, 0.0f, 1.0f);

    // Impact camera screen-shake
    float shake_x = 0.0f, shake_y = 0.0f;
    if (anim.splash_t >= kImpactAt && anim.splash_t < kImpactAt + 0.52f) {
        float st = (anim.splash_t - kImpactAt) / 0.52f;
        float mag = (1.0f - st) * (1.0f - st) * 18.0f * unit;
        shake_x = std::sin(anim.splash_t * 118.0f) * mag;
        shake_y = std::cos(anim.splash_t * 94.0f) * mag * 0.8f;
    }

    ImVec2 center(wp.x + ws.x * 0.5f + shake_x, wp.y + ws.y * 0.5f - 12.0f * unit + shake_y);

    // Deep cosmos gradient background + starfield
    dl->AddRectFilledMultiColor(
        wp, ImVec2(wp.x + ws.x, wp.y + ws.y),
        IM_COL32(5, 8, 18, 255), IM_COL32(9, 13, 28, 255),
        IM_COL32(6, 10, 22, 255), IM_COL32(3, 5, 13, 255)
    );
    RenderAnimatedBackdrop(dl, wp, ws, time_sec, 0.75f * global_a);

    // Crisp twinkling deep-space stars
    for (int i = 0; i < 64; ++i) {
        float fi = static_cast<float>(i);
        float sx = wp.x + std::fmod(fi * 173.3f + 41.0f, 1.0f) * ws.x;
        float sy = wp.y + std::fmod(fi * 317.7f + 19.0f, 1.0f) * ws.y;
        float tw = 0.30f + 0.70f * (0.5f + 0.5f * std::sin(time_sec * (2.5f + (i % 5)) + fi * 2.1f));
        float sr = (0.9f + (i % 3) * 0.65f) * unit;
        dl->AddCircleFilled(ImVec2(sx, sy), sr, IM_COL32(225, 238, 255, static_cast<int>(195 * tw * global_a)), 8);
    }

    float planet_r = 66.0f * unit;
    ImVec2 p_pos(center.x, center.y - 6.0f * unit);

    // Helper: draw rotated quad/triangle around a pivot
    auto rot_pt = [](ImVec2 orig, float ca, float sa, float lx, float ly) -> ImVec2 {
        return ImVec2(orig.x + lx * ca - ly * sa, orig.y + lx * sa + ly * ca);
    };

    // ===================== ACT 1: PLANET + INCOMING ROCKET =====================
    if (anim.splash_t < kImpactAt) {
        float t1 = anim.splash_t / kImpactAt;
        // Ease-in acceleration into planet!
        float fly = t1 * t1 * (1.55f - 0.55f * t1);
        fly = std::clamp(fly, 0.0f, 1.0f);

        // Planetary back ring (tilted ellipse arc behind planet)
        const int ring_segs = 32;
        float rx_r = planet_r * 1.92f;
        float ry_r = planet_r * 0.44f;
        float tilt = -0.34f;
        float ct = std::cos(tilt), st_r = std::sin(tilt);
        auto ring_pt = [&](float ang) {
            float ex = std::cos(ang) * rx_r;
            float ey = std::sin(ang) * ry_r;
            return ImVec2(p_pos.x + ex * ct - ey * st_r, p_pos.y + ex * st_r + ey * ct);
        };
        for (int s = 0; s < ring_segs / 2; ++s) {
            float a0 = 3.14159265f + (s / static_cast<float>(ring_segs / 2)) * 3.14159265f;
            float a1 = 3.14159265f + ((s + 1) / static_cast<float>(ring_segs / 2)) * 3.14159265f;
            dl->AddLine(ring_pt(a0), ring_pt(a1), ImGui::GetColorU32(ImVec4(g_theme.accent.x, g_theme.accent.y, g_theme.accent.z, 0.45f * global_a)), 4.0f * unit);
        }

        // Planet atmosphere halo
        for (int i = 5; i >= 1; --i) {
            float hr = planet_r + i * 9.0f * unit;
            float ha = (0.045f * (6 - i)) * global_a;
            dl->AddCircleFilled(p_pos, hr, ImGui::GetColorU32(ImVec4(0.18f, 0.52f, 0.96f, ha)), 48);
        }

        // Shaded exoplanet body
        dl->AddCircleFilled(p_pos, planet_r, IM_COL32(28, 52, 108, static_cast<int>(255 * global_a)), 56);
        // Sunlit crescent highlight on upper-left
        dl->AddCircleFilled(ImVec2(p_pos.x - planet_r * 0.16f, p_pos.y - planet_r * 0.16f), planet_r * 0.80f, IM_COL32(46, 98, 178, static_cast<int>(210 * global_a)), 48);
        dl->AddCircleFilled(ImVec2(p_pos.x - planet_r * 0.28f, p_pos.y - planet_r * 0.28f), planet_r * 0.46f, IM_COL32(82, 174, 232, static_cast<int>(155 * global_a)), 36);
        // Subtle craters & magma stress fractures just before impact
        dl->AddCircleFilled(ImVec2(p_pos.x + planet_r * 0.24f, p_pos.y + planet_r * 0.18f), planet_r * 0.17f, IM_COL32(18, 34, 74, static_cast<int>(190 * global_a)), 24);
        dl->AddCircleFilled(ImVec2(p_pos.x - planet_r * 0.30f, p_pos.y + planet_r * 0.26f), planet_r * 0.11f, IM_COL32(20, 38, 82, static_cast<int>(180 * global_a)), 20);
        dl->AddCircleFilled(ImVec2(p_pos.x + planet_r * 0.14f, p_pos.y - planet_r * 0.32f), planet_r * 0.13f, IM_COL32(22, 46, 96, static_cast<int>(170 * global_a)), 20);
        dl->AddCircle(p_pos, planet_r, ImGui::GetColorU32(ImVec4(0.45f, 0.84f, 1.0f, 0.65f * global_a)), 56, 2.0f * unit);

        // Planetary front ring arc
        for (int s = 0; s < ring_segs / 2; ++s) {
            float a0 = (s / static_cast<float>(ring_segs / 2)) * 3.14159265f;
            float a1 = ((s + 1) / static_cast<float>(ring_segs / 2)) * 3.14159265f;
            dl->AddLine(ring_pt(a0), ring_pt(a1), ImGui::GetColorU32(ImVec4(g_theme.accent_hover.x, g_theme.accent_hover.y, g_theme.accent_hover.z, 0.78f * global_a)), 4.5f * unit);
        }

        // Rocket curved trajectory from bottom-left directly into planet core!
        ImVec2 r_start(wp.x + ws.x * 0.08f, wp.y + ws.y * 0.86f);
        ImVec2 r_ctrl(wp.x + ws.x * 0.28f, wp.y + ws.y * 0.34f);
        ImVec2 r_end(p_pos.x - planet_r * 0.12f, p_pos.y + planet_r * 0.06f);
        auto bez = [&](float u) -> ImVec2 {
            float inv = 1.0f - u;
            return ImVec2(
                inv * inv * r_start.x + 2.0f * inv * u * r_ctrl.x + u * u * r_end.x,
                inv * inv * r_start.y + 2.0f * inv * u * r_ctrl.y + u * u * r_end.y
            );
        };

        // Glowing exhaust trail particles behind rocket
        for (int k = 1; k <= 24; ++k) {
            float u = fly - k * 0.017f;
            if (u < 0.0f) continue;
            ImVec2 tp = bez(u);
            float frac = 1.0f - static_cast<float>(k) / 24.0f;
            float pr = (3.0f + (1.0f - frac) * 11.0f) * unit;
            ImVec4 col = (k < 6)
                ? ImVec4(1.0f, 0.85f, 0.30f, 0.85f * frac * global_a)
                : (k < 13)
                    ? ImVec4(1.0f, 0.42f, 0.12f, 0.58f * frac * global_a)
                    : ImVec4(g_theme.accent.x, g_theme.accent.y, g_theme.accent.z, 0.32f * frac * global_a);
            dl->AddCircleFilled(tp, pr, ImGui::GetColorU32(col), 14);
        }

        // Rocket heading tangent
        ImVec2 rpos = bez(fly);
        ImVec2 rprev = bez(std::max(0.0f, fly - 0.012f));
        float ang = std::atan2(rpos.y - rprev.y, rpos.x - rprev.x);
        float ca = std::cos(ang), sa = std::sin(ang);
        float rs = 26.0f * unit;

        // Animated plasma flame cone
        float flick = 0.82f + 0.32f * std::sin(time_sec * 55.0f);
        dl->AddTriangleFilled(
            rot_pt(rpos, ca, sa, -rs * 0.85f, -rs * 0.28f),
            rot_pt(rpos, ca, sa, -rs * 0.85f,  rs * 0.28f),
            rot_pt(rpos, ca, sa, -rs * (1.85f + 0.45f * flick), 0.0f),
            IM_COL32(255, 118, 24, static_cast<int>(240 * global_a))
        );
        dl->AddTriangleFilled(
            rot_pt(rpos, ca, sa, -rs * 0.85f, -rs * 0.15f),
            rot_pt(rpos, ca, sa, -rs * 0.85f,  rs * 0.15f),
            rot_pt(rpos, ca, sa, -rs * (1.42f + 0.28f * flick), 0.0f),
            IM_COL32(255, 245, 165, static_cast<int>(255 * global_a))
        );

        // Rocket swept fins
        ImU32 fin_col = ImGui::GetColorU32(ImVec4(g_theme.accent.x, g_theme.accent.y, g_theme.accent.z, global_a));
        dl->AddTriangleFilled(
            rot_pt(rpos, ca, sa, -rs * 0.88f, -rs * 0.30f),
            rot_pt(rpos, ca, sa, -rs * 0.18f, -rs * 0.30f),
            rot_pt(rpos, ca, sa, -rs * 1.05f, -rs * 0.78f),
            fin_col
        );
        dl->AddTriangleFilled(
            rot_pt(rpos, ca, sa, -rs * 0.88f,  rs * 0.30f),
            rot_pt(rpos, ca, sa, -rs * 0.18f,  rs * 0.30f),
            rot_pt(rpos, ca, sa, -rs * 1.05f,  rs * 0.78f),
            fin_col
        );

        // Rocket sleek fuselage body
        dl->AddQuadFilled(
            rot_pt(rpos, ca, sa, -rs * 0.86f, -rs * 0.32f),
            rot_pt(rpos, ca, sa,  rs * 0.50f, -rs * 0.30f),
            rot_pt(rpos, ca, sa,  rs * 0.50f,  rs * 0.30f),
            rot_pt(rpos, ca, sa, -rs * 0.86f,  rs * 0.32f),
            IM_COL32(236, 242, 252, static_cast<int>(255 * global_a))
        );
        // Pointed nose cone
        dl->AddTriangleFilled(
            rot_pt(rpos, ca, sa, rs * 0.48f, -rs * 0.30f),
            rot_pt(rpos, ca, sa, rs * 0.48f,  rs * 0.30f),
            rot_pt(rpos, ca, sa, rs * 1.24f,  0.0f),
            IM_COL32(246, 72, 86, static_cast<int>(255 * global_a))
        );
        // Glowing cockpit porthole
        ImVec2 win_c = rot_pt(rpos, ca, sa, rs * 0.08f, 0.0f);
        dl->AddCircleFilled(win_c, rs * 0.18f, IM_COL32(18, 28, 48, 255), 16);
        dl->AddCircleFilled(win_c, rs * 0.13f, ImGui::GetColorU32(g_theme.accent_hover), 16);
    }

    // ===================== ACT 2: PLANET SHATTER & SHOCKWAVES =====================
    if (anim.splash_t >= kImpactAt) {
        float et = anim.splash_t - kImpactAt;

        // Blinding impact core flash (fades over 0.42s)
        if (et < 0.45f) {
            float fl = 1.0f - (et / 0.45f);
            float fl_r = (planet_r * 1.2f + ease_out_cubic(et / 0.45f) * 260.0f * unit);
            dl->AddCircleFilled(p_pos, fl_r, IM_COL32(255, 246, 220, static_cast<int>(215 * fl * fl * global_a)), 48);
            dl->AddCircleFilled(p_pos, fl_r * 0.55f, ImGui::GetColorU32(ImVec4(g_theme.accent_hover.x, g_theme.accent_hover.y, g_theme.accent_hover.z, 0.85f * fl * global_a)), 48);
        }

        // Triple expanding shockwave rings
        auto draw_wave = [&](float delay, float dur, float max_r, ImVec4 col, float thick) {
            if (et < delay || et > delay + dur) return;
            float u = (et - delay) / dur;
            float eu = ease_out_cubic(u);
            float a = (1.0f - u) * col.w * global_a;
            dl->AddCircle(p_pos, 22.0f * unit + eu * max_r * unit, ImGui::GetColorU32(ImVec4(col.x, col.y, col.z, a)), 72, thick * (1.15f - 0.5f * u) * unit);
        };
        draw_wave(0.00f, 0.95f, 360.0f, ImVec4(1.0f, 0.92f, 0.72f, 0.88f), 4.5f);
        draw_wave(0.06f, 1.10f, 440.0f, ImVec4(g_theme.accent.x, g_theme.accent.y, g_theme.accent.z, 0.82f), 3.2f);
        draw_wave(0.14f, 1.15f, 520.0f, ImVec4(1.0f, 0.46f, 0.18f, 0.55f), 2.2f);

        // 28 Shattered glowing planet rock/magma shards flying outward!
        float shard_fade = std::clamp(1.0f - (et / 1.55f), 0.0f, 1.0f);
        if (shard_fade > 0.01f) {
            constexpr int kShards = 28;
            for (int i = 0; i < kShards; ++i) {
                float fi = static_cast<float>(i);
                float a = (fi / static_cast<float>(kShards)) * 6.2831853f + std::sin(fi * 3.7f) * 0.22f;
                float speed = (155.0f + std::fmod(fi * 83.0f, 260.0f)) * unit;
                float dist = ease_out_cubic(std::min(1.0f, et / 1.35f)) * speed + et * 48.0f * unit;
                ImVec2 sc_pos(p_pos.x + std::cos(a) * dist, p_pos.y + std::sin(a) * dist);
                float spin = fi * 1.1f + et * (2.6f + (i % 5) * 1.3f) * ((i % 2 == 0) ? 1.0f : -1.0f);
                float cs = std::cos(spin), ss = std::sin(spin);
                float sz = (8.0f + (i % 5) * 3.6f) * unit * (0.45f + 0.55f * shard_fade);

                ImVec2 q[4] = {
                    rot_pt(sc_pos, cs, ss, -sz * 0.95f, -sz * 0.42f),
                    rot_pt(sc_pos, cs, ss,  sz * 0.35f, -sz * 0.82f),
                    rot_pt(sc_pos, cs, ss,  sz * 1.02f,  sz * 0.32f),
                    rot_pt(sc_pos, cs, ss, -sz * 0.38f,  sz * 0.78f)
                };
                bool magma = (i % 3 == 0);
                ImU32 body_c = magma
                    ? IM_COL32(235, 92, 34, static_cast<int>(235 * shard_fade * global_a))
                    : IM_COL32(42, 86, 158, static_cast<int>(235 * shard_fade * global_a));
                ImU32 edge_c = magma
                    ? IM_COL32(255, 224, 120, static_cast<int>(240 * shard_fade * global_a))
                    : ImGui::GetColorU32(ImVec4(g_theme.accent_hover.x, g_theme.accent_hover.y, g_theme.accent_hover.z, 0.85f * shard_fade * global_a));
                dl->AddQuadFilled(q[0], q[1], q[2], q[3], body_c);
                dl->AddQuad(q[0], q[1], q[2], q[3], edge_c, 1.4f * unit);
            }
        }

        // 40 Flying golden & cyan spark streaks
        float spark_fade = std::clamp(1.0f - (et / 1.25f), 0.0f, 1.0f);
        if (spark_fade > 0.01f) {
            for (int i = 0; i < 40; ++i) {
                float fi = static_cast<float>(i);
                float a = fi * 2.39996f;
                float spd = (220.0f + std::fmod(fi * 119.0f, 340.0f)) * unit;
                float d0 = ease_out_cubic(std::min(1.0f, et / 1.05f)) * spd;
                float d1 = std::max(0.0f, d0 - (14.0f + (i % 4) * 6.0f) * unit * spark_fade);
                ImVec2 s0(p_pos.x + std::cos(a) * d0, p_pos.y + std::sin(a) * d0);
                ImVec2 s1(p_pos.x + std::cos(a) * d1, p_pos.y + std::sin(a) * d1);
                ImU32 sc_col = (i % 2 == 0)
                    ? IM_COL32(255, 214, 96, static_cast<int>(235 * spark_fade * global_a))
                    : ImGui::GetColorU32(ImVec4(g_theme.accent_hover.x, g_theme.accent_hover.y, g_theme.accent_hover.z, 0.90f * spark_fade * global_a));
                dl->AddLine(s1, s0, sc_col, 2.0f * unit);
            }
        }
    }

    // ===================== ACT 3: ISANC EMERGES FROM THE SHATTERED CORE =====================
    if (anim.splash_t >= kImpactAt + 0.18f) {
        float rev_t = std::clamp((anim.splash_t - (kImpactAt + 0.18f)) / 0.62f, 0.0f, 1.0f);
        float pop = ease_out_back(rev_t);
        float rev_a = ease_out_cubic(rev_t) * global_a;

        // Radiant core aura
        for (int i = 4; i >= 1; --i) {
            float rr = (48.0f + i * 22.0f) * unit * pop;
            float aa = (0.055f * (5 - i)) * rev_a;
            dl->AddCircleFilled(p_pos, rr, ImGui::GetColorU32(ImVec4(g_theme.accent.x, g_theme.accent.y, g_theme.accent.z, aa)), 48);
        }

        // Logo icon pop
        float logo_sz = 88.0f * unit * std::max(0.01f, pop);
        ImVec2 lmin(p_pos.x - logo_sz * 0.5f, p_pos.y - logo_sz * 0.5f - 18.0f * unit);
        ImVec2 lmax(lmin.x + logo_sz, lmin.y + logo_sz);
        if (ui.art.logo.gl_id != 0) {
            dl->AddImageRounded(
                ImTextureRef(static_cast<ImTextureID>(ui.art.logo.gl_id)),
                lmin, lmax, ImVec2(0, 0), ImVec2(1, 1),
                IM_COL32(255, 255, 255, static_cast<int>(255 * rev_a)),
                18.0f * unit * pop
            );
        } else {
            dl->AddRectFilled(lmin, lmax, ImGui::GetColorU32(ImVec4(g_theme.accent.x, g_theme.accent.y, g_theme.accent.z, rev_a)), 18.0f * unit);
        }
        dl->AddRect(lmin, lmax, ImGui::GetColorU32(ImVec4(g_theme.accent_hover.x, g_theme.accent_hover.y, g_theme.accent_hover.z, 0.90f * rev_a)), 18.0f * unit * pop, 0, 2.2f * unit);

        // Huge glowing ISANC wordmark
        ImFont* tf = g_fonts.title ? g_fonts.title : ImGui::GetFont();
        float title_px = 46.0f * unit * (0.85f + 0.15f * pop);
        const char* brand = "I S A N C";
        ImVec2 bsz = tf->CalcTextSizeA(title_px, FLT_MAX, 0.0f, brand);
        float ty = lmax.y + 18.0f * unit + (1.0f - ease_out_cubic(rev_t)) * 18.0f * unit;
        // Neon bloom shadow
        dl->AddText(tf, title_px, ImVec2(p_pos.x - bsz.x * 0.5f + 2.0f, ty + 2.0f),
                    ImGui::GetColorU32(ImVec4(g_theme.accent.x, g_theme.accent.y, g_theme.accent.z, 0.45f * rev_a)), brand);
        dl->AddText(tf, title_px, ImVec2(p_pos.x - bsz.x * 0.5f, ty),
                    ImGui::GetColorU32(ImVec4(g_theme.text_primary.x, g_theme.text_primary.y, g_theme.text_primary.z, rev_a)), brand);

        // Subtitle + progress bar
        float sub_t = ease_out_cubic(std::clamp((anim.splash_t - (kImpactAt + 0.42f)) / 0.45f, 0.0f, 1.0f));
        const char* sub = "NATIVE BEDROCK SUITE  •  v3.0";
        ImVec2 ssz = ImGui::CalcTextSize(sub);
        dl->AddText(
            ImVec2(p_pos.x - ssz.x * 0.5f, ty + bsz.y + 8.0f * unit),
            ImGui::GetColorU32(ImVec4(g_theme.accent_hover.x, g_theme.accent_hover.y, g_theme.accent_hover.z, sub_t * global_a)),
            sub
        );

        float bar_w = 270.0f * unit;
        float bar_h = 5.0f * unit;
        ImVec2 bmin(p_pos.x - bar_w * 0.5f, ty + bsz.y + 34.0f * unit);
        ImVec2 bmax(p_pos.x + bar_w * 0.5f, bmin.y + bar_h);
        dl->AddRectFilled(bmin, bmax, ImGui::GetColorU32(ImVec4(0.14f, 0.17f, 0.25f, 0.85f * rev_a)), 3.0f);
        float fill_frac = ease_out_cubic(std::min(1.0f, anim.splash_t / (kSplashDuration * 0.88f)));
        dl->AddRectFilled(
            bmin, ImVec2(bmin.x + bar_w * fill_frac, bmax.y),
            ImGui::GetColorU32(ImVec4(g_theme.accent.x, g_theme.accent.y, g_theme.accent.z, rev_a)), 3.0f
        );
    }
}

// ========================================================================= //
// Polished, Animated, Tidy Offline License Gate UI
// ========================================================================= //
static void render_license_gate(UiState& ui, LicenseUiState& lic, float time_sec, float dt) {
    const ImGuiViewport* vp = ImGui::GetMainViewport();
    ImDrawList* bg_dl = ImGui::GetWindowDrawList();
    RenderAnimatedBackdrop(bg_dl, vp->WorkPos, vp->WorkSize, time_sec, 1.0f);

    lic.enter_t = std::min(1.0f, lic.enter_t + dt * 2.4f);
    if (lic.shake_t > 0.0f) lic.shake_t = std::max(0.0f, lic.shake_t - dt);
    if (lic.copied_timer > 0.0f) lic.copied_timer = std::max(0.0f, lic.copied_timer - dt);

    // Unlock celebration animation!
    if (lic.unlock_anim_t >= 0.0f) {
        lic.unlock_anim_t += dt;
        float t = std::clamp(lic.unlock_anim_t / 0.78f, 0.0f, 1.0f);
        float pop = ease_out_back(std::min(1.0f, lic.unlock_anim_t / 0.40f));
        ImVec2 c(vp->WorkPos.x + vp->WorkSize.x * 0.5f, vp->WorkPos.y + vp->WorkSize.y * 0.5f);

        // Expanding emerald burst rings
        float br = 36.0f + ease_out_cubic(t) * 180.0f;
        bg_dl->AddCircle(c, br, ImGui::GetColorU32(ImVec4(g_theme.online.x, g_theme.online.y, g_theme.online.z, (1.0f - t) * 0.75f)), 64, 3.0f);
        bg_dl->AddCircleFilled(c, 52.0f * pop, ImGui::GetColorU32(ImVec4(g_theme.online.x, g_theme.online.y, g_theme.online.z, 0.22f)), 48);
        bg_dl->AddCircle(c, 52.0f * pop, ImGui::GetColorU32(g_theme.online), 48, 2.5f);

        if (g_fonts.title) ImGui::PushFont(g_fonts.title);
        const char* ck = FA_UNLOCK;
        ImVec2 csz = ImGui::CalcTextSize(ck);
        bg_dl->AddText(ImVec2(c.x - csz.x * 0.5f, c.y - csz.y * 0.5f), ImGui::GetColorU32(g_theme.online), ck);
        const char* msg = "LICENSE ACTIVE  •  30 DAYS";
        ImVec2 msz = ImGui::CalcTextSize(msg);
        bg_dl->AddText(ImVec2(c.x - msz.x * 0.5f, c.y + 72.0f), ImGui::GetColorU32(g_theme.text_primary), msg);
        if (g_fonts.title) ImGui::PopFont();

        if (lic.unlock_anim_t >= 0.78f) {
            lic.unlock_anim_t = -1.0f;
            lic.refresh();
        }
        return;
    }

    float e = ease_out_cubic(lic.enter_t);
    float shake_x = (lic.shake_t > 0.0f) ? (std::sin(lic.shake_t * 52.0f) * lic.shake_t * 22.0f) : 0.0f;
    float slide_y = (1.0f - e) * 28.0f;

    ImVec2 card_sz(
        std::min(sc(610.0f), vp->WorkSize.x - 24.0f),
        std::min(sc(508.0f), vp->WorkSize.y - 24.0f)
    );
    ImVec2 card_pos(
        (vp->WorkSize.x - card_sz.x) * 0.5f + shake_x,
        (vp->WorkSize.y - card_sz.y) * 0.5f + slide_y
    );
    ImVec2 abs_min(vp->WorkPos.x + card_pos.x, vp->WorkPos.y + card_pos.y);
    ImVec2 abs_max(abs_min.x + card_sz.x, abs_min.y + card_sz.y);

    // Outer ambient shadow + subtle breathing neon frame glow
    float pulse = 0.55f + 0.45f * std::sin(time_sec * 2.4f);
    bg_dl->AddRectFilled(
        ImVec2(abs_min.x - 2.0f, abs_min.y + 10.0f),
        ImVec2(abs_max.x + 2.0f, abs_max.y + 16.0f),
        IM_COL32(0, 0, 0, static_cast<int>(125 * e)),
        18.0f
    );
    bg_dl->AddRect(
        ImVec2(abs_min.x - 1.5f, abs_min.y - 1.5f),
        ImVec2(abs_max.x + 1.5f, abs_max.y + 1.5f),
        ImGui::GetColorU32(ImVec4(g_theme.accent.x, g_theme.accent.y, g_theme.accent.z, (0.28f + 0.22f * pulse) * e)),
        17.5f, 0, 2.2f
    );

    ImGui::SetCursorPos(card_pos);
    ImGui::PushStyleVar(ImGuiStyleVar_Alpha, e);
    ImGui::PushStyleColor(ImGuiCol_ChildBg, ImVec4(g_theme.bg_card.x, g_theme.bg_card.y, g_theme.bg_card.z, 0.96f));
    ImGui::PushStyleColor(ImGuiCol_Border, ImVec4(g_theme.accent.x, g_theme.accent.y, g_theme.accent.z, 0.55f));
    ImGui::PushStyleVar(ImGuiStyleVar_ChildRounding, 16.0f);
    ImGui::PushStyleVar(ImGuiStyleVar_WindowPadding, ImVec2(28, 24));

    if (ImGui::BeginChild("##LicenseGateCard", card_sz, ImGuiChildFlags_Borders)) {
        ImDrawList* dl = ImGui::GetWindowDrawList();

        // Top glowing gradient strip inside card
        ImVec2 cwp = ImGui::GetWindowPos();
        dl->AddRectFilledMultiColor(
            ImVec2(cwp.x + 2, cwp.y + 1),
            ImVec2(cwp.x + card_sz.x - 2, cwp.y + 4.5f),
            ImGui::GetColorU32(g_theme.accent),
            ImGui::GetColorU32(g_theme.accent_hover),
            ImGui::GetColorU32(g_theme.accent_hover),
            ImGui::GetColorU32(g_theme.accent)
        );

        // Header Row: Logo + Brand + Status Pill
        if (ui.art.logo.gl_id != 0) {
            ImVec2 lp = ImGui::GetCursorScreenPos();
            ImVec2 lc(lp.x + 24.0f, lp.y + 24.0f);
            dl->AddCircle(lc, 27.5f + 2.0f * pulse, ImGui::GetColorU32(ImVec4(g_theme.accent.x, g_theme.accent.y, g_theme.accent.z, 0.35f)), 32, 1.6f);
            dl->AddImageRounded(
                ImTextureRef(static_cast<ImTextureID>(ui.art.logo.gl_id)),
                lp, ImVec2(lp.x + 48.0f, lp.y + 48.0f),
                ImVec2(0, 0), ImVec2(1, 1),
                IM_COL32(255, 255, 255, 255), 12.0f
            );
            ImGui::Dummy(ImVec2(48.0f, 48.0f));
            ImGui::SameLine(0, 16);
        }

        ImGui::BeginGroup();
        if (g_fonts.title) ImGui::PushFont(g_fonts.title);
        std::string title = ISANC_XORSTR("ISANC v3.0");
        ImGui::TextColored(g_theme.text_primary, "%s", title.c_str());
        if (g_fonts.title) ImGui::PopFont();
        std::string sub = ISANC_XORSTR("Offline License  •  30 Days");
        ImGui::TextColored(g_theme.text_muted, "%s", sub.c_str());
        ImGui::EndGroup();

        ImGui::SameLine(card_sz.x - 168.0f);
        ImGui::SetCursorPosY(ImGui::GetCursorPosY() + 8.0f);
        StatusPill("Locked", g_theme.warning, ImVec4(0.24f, 0.16f, 0.05f, 1.0f));

        ImGui::Spacing();
        ImGui::Spacing();
        ImGui::Separator();
        ImGui::Spacing();

        // STEP 1: HWID Card
        ImGui::PushStyleColor(ImGuiCol_ChildBg, ImVec4(0.045f, 0.052f, 0.075f, 0.92f));
        ImGui::PushStyleVar(ImGuiStyleVar_ChildRounding, 11.0f);
        ImGui::PushStyleVar(ImGuiStyleVar_WindowPadding, ImVec2(14, 12));
        if (ImGui::BeginChild("##Step1Hwid", ImVec2(-1, 84.0f), ImGuiChildFlags_Borders)) {
            if (g_fonts.semibold) ImGui::PushFont(g_fonts.semibold);
            ImGui::TextColored(g_theme.accent_hover, FA_SHIELD "  STEP 1 — HARDWARE ID");
            if (g_fonts.semibold) ImGui::PopFont();
            ImGui::Spacing();

            if (g_fonts.mono) ImGui::PushFont(g_fonts.mono);
            ImGui::SetNextItemWidth(-128.0f);
            ImGui::InputText("##hwid_ro", lic.info.hwid, sizeof(lic.info.hwid), ImGuiInputTextFlags_ReadOnly);
            if (g_fonts.mono) ImGui::PopFont();

            ImGui::SameLine(0, 8);
            if (lic.copied_timer > 0.0f) {
                ImGui::PushStyleColor(ImGuiCol_Button, ImVec4(0.08f, 0.30f, 0.22f, 1.0f));
                ImGui::PushStyleColor(ImGuiCol_Text, g_theme.online);
                ImGui::Button(FA_CHECK " Copied", ImVec2(120.0f, 29.0f));
                ImGui::PopStyleColor(2);
            } else if (SubtleButton(FA_COPY "  Copy HWID", ImVec2(120.0f, 29.0f))) {
                ImGui::SetClipboardText(lic.info.hwid);
                lic.copied_timer = 1.8f;
                g_sfx.play(SfxKind::Success);
                ui.show_toast("HWID copied to clipboard");
            }
        }
        ImGui::EndChild();
        ImGui::PopStyleVar(2);
        ImGui::PopStyleColor();

        ImGui::Spacing();

        // STEP 2: License Key Card
        bool fmt_ok = looks_like_license_token(lic.token_buf);
        ImGui::PushStyleColor(ImGuiCol_ChildBg, ImVec4(0.045f, 0.052f, 0.075f, 0.92f));
        ImGui::PushStyleVar(ImGuiStyleVar_ChildRounding, 11.0f);
        ImGui::PushStyleVar(ImGuiStyleVar_WindowPadding, ImVec2(14, 12));
        if (ImGui::BeginChild("##Step2Key", ImVec2(-1, 178.0f), ImGuiChildFlags_Borders)) {
            if (g_fonts.semibold) ImGui::PushFont(g_fonts.semibold);
            ImGui::TextColored(g_theme.accent_hover, FA_KEY "  STEP 2 — LICENSE KEY");
            if (g_fonts.semibold) ImGui::PopFont();

            ImGui::SameLine(ImGui::GetContentRegionAvail().x - 102.0f);
            if (fmt_ok) {
                ImGui::TextColored(g_theme.online, FA_CHECK " Valid Format");
            } else if (lic.token_buf[0]) {
                ImGui::TextColored(g_theme.warning, "Invalid Format");
            } else {
                ImGui::TextColored(g_theme.text_muted, "ISANC.xxx.yyy");
            }

            ImGui::Spacing();
            if (g_fonts.mono) ImGui::PushFont(g_fonts.mono);
            ImGui::InputTextMultiline("##lic_key", lic.token_buf, sizeof(lic.token_buf), ImVec2(-1, 74.0f));
            if (g_fonts.mono) ImGui::PopFont();

            ImGui::Spacing();
            float kbw = (ImGui::GetContentRegionAvail().x - 8.0f) * 0.5f;
            if (SubtleButton("Paste Key", ImVec2(kbw, 30.0f))) {
                if (isanc_clip::paste_into_buffer(lic.token_buf, sizeof(lic.token_buf), true)) {
                    g_sfx.play(SfxKind::Click);
                    ui.show_toast("License key pasted");
                } else {
                    g_sfx.play(SfxKind::Error);
                    ui.show_toast("Clipboard is empty");
                }
            }
            ImGui::SameLine(0, 8);
            if (SubtleButton("Clear", ImVec2(kbw, 30.0f))) {
                lic.token_buf[0] = '\0';
                lic.feedback_msg[0] = '\0';
            }
        }
        ImGui::EndChild();
        ImGui::PopStyleVar(2);
        ImGui::PopStyleColor();

        ImGui::Spacing();
        if (lic.feedback_msg[0]) {
            ImGui::TextColored(lic.feedback_is_err ? g_theme.danger : g_theme.online, "%s  %s",
                               lic.feedback_is_err ? FA_XMARK : FA_CHECK, lic.feedback_msg);
        } else if (lic.info.status_msg[0]) {
            ImGui::TextColored(g_theme.text_muted, "%s", lic.info.status_msg);
        }

        ImGui::Spacing();
        std::string btn_lbl = ISANC_XORSTR(FA_UNLOCK "  ACTIVATE LICENSE");
        if (AccentButton(btn_lbl.c_str(), ImVec2(-1, 42.0f))) {
            char err[256] = {};
            if (isanc_license_activate(lic.token_buf, err, sizeof(err)) == 1) {
                lic.feedback_is_err = false;
                std::snprintf(lic.feedback_msg, sizeof(lic.feedback_msg), "%s", err[0] ? err : "License active");
                lic.unlock_anim_t = 0.0f; // Trigger celebration burst!
                g_sfx.play(SfxKind::Unlock);
                ui.show_toast("License activated");
            } else {
                lic.feedback_is_err = true;
                std::snprintf(lic.feedback_msg, sizeof(lic.feedback_msg), "%s", err[0] ? err : "Invalid license key");
                lic.shake_t = 0.45f; // Smooth error shake!
                g_sfx.play(SfxKind::Error);
            }
        }
    }
    ImGui::EndChild();
    ImGui::PopStyleVar(3);
    ImGui::PopStyleColor(2);
}

// ========================================================================= //
// Responsive Top Navbar with Sliding Glowing Pill + Audio SFX Mute Toggle
// ========================================================================= //
static void render_top_navbar(UiState& ui, const BackendSnapshot& snap, LicenseUiState& lic, AppAnimState& anim, float dt) {
    float nav_h = sc(56.0f);
    float win_w_est = ImGui::GetMainViewport()->WorkSize.x;
    bool narrow = win_w_est < 920.0f;
    bool ultra_narrow = win_w_est < 740.0f;

    ImGui::PushStyleColor(ImGuiCol_ChildBg, g_theme.bg_nav);
    ImGui::PushStyleVar(ImGuiStyleVar_WindowPadding, ImVec2(sc(12.0f), 0));
    if (ImGui::BeginChild("TopNavBar", ImVec2(-1, nav_h), ImGuiChildFlags_Borders)) {
        ImDrawList* dl = ImGui::GetWindowDrawList();
        ImVec2 nav_origin = ImGui::GetWindowPos();
        float cur_x = sc(14.0f);
        float logo_d = sc(34.0f);

        if (ui.art.logo.gl_id != 0) {
            ImGui::SetCursorPos(ImVec2(cur_x, (nav_h - logo_d) * 0.5f));
            ImVec2 lp = ImGui::GetCursorScreenPos();
            ImVec2 lp_max(lp.x + logo_d, lp.y + logo_d);
            dl->AddImageRounded(
                ImTextureRef(static_cast<ImTextureID>(ui.art.logo.gl_id)),
                lp, lp_max, ImVec2(0, 0), ImVec2(1, 1),
                IM_COL32(255, 255, 255, 255), sc(9.0f)
            );
            dl->AddRect(lp, lp_max, ImGui::GetColorU32(g_theme.accent), sc(9.0f), 0, 1.5f);
            ImGui::Dummy(ImVec2(logo_d, logo_d));
            cur_x += logo_d + sc(8.0f);
        }

        if (!ultra_narrow) {
            if (g_fonts.title) ImGui::PushFont(g_fonts.title);
            ImVec2 tsz = ImGui::CalcTextSize("isanc");
            ImGui::SetCursorPos(ImVec2(cur_x, (nav_h - tsz.y) * 0.5f));
            ImGui::TextColored(g_theme.accent, "isanc");
            if (g_fonts.title) ImGui::PopFont();
            cur_x += tsz.x + sc(16.0f);
        }

        struct NavItem { const char* full; const char* compact; int id; };
        const NavItem navs[] = {
            { FA_ROBOT "  Bots",     FA_ROBOT " Bots",  0 },
            { FA_LIST "  List",      FA_LIST " List",   1 },
            { FA_CODE "  Executor",  FA_CODE " API",    2 },
            { FA_GLOBE "  Proxy",    FA_GLOBE " Proxy", 3 },
            { FA_COINS "  Economy",  FA_COINS " Eco",   4 },
            { FA_WRENCH "  Tools",   FA_WRENCH " Tools",5 },
        };

        float btn_h = sc(32.0f);
        float btn_y = (nav_h - btn_h) * 0.5f;
        float btn_x[6] = {};
        float btn_w[6] = {};
        float target_x = cur_x;
        float target_w = sc(72.0f);
        bool active_in_main = false;

        if (g_fonts.semibold) ImGui::PushFont(g_fonts.semibold);
        float scan_x = cur_x;
        for (size_t ni = 0; ni < 6; ++ni) {
            const char* lbl = narrow ? navs[ni].compact : navs[ni].full;
            btn_x[ni] = scan_x;
            btn_w[ni] = ImGui::CalcTextSize(lbl).x + (narrow ? sc(14.0f) : sc(22.0f));
            if (ui.active_top_page == navs[ni].id) {
                target_x = btn_x[ni];
                target_w = btn_w[ni];
                active_in_main = true;
            }
            scan_x += btn_w[ni] + sc(4.0f);
        }
        if (g_fonts.semibold) ImGui::PopFont();

        if (active_in_main) {
            if (!anim.nav_pill_init || !ui.app_cfg_edit.enableAnimations) {
                anim.nav_pill_x = target_x;
                anim.nav_pill_w = target_w;
                anim.nav_pill_init = true;
            } else {
                anim.nav_pill_x = anim_damp(anim.nav_pill_x, target_x, 18.0f, dt);
                anim.nav_pill_w = anim_damp(anim.nav_pill_w, target_w, 18.0f, dt);
            }
            ImVec2 pmin(nav_origin.x + anim.nav_pill_x, nav_origin.y + btn_y);
            ImVec2 pmax(pmin.x + anim.nav_pill_w, nav_origin.y + btn_y + btn_h);
            dl->AddRectFilled(pmin, pmax, ImGui::GetColorU32(g_theme.accent_dim), sc(9.0f));
            dl->AddRect(pmin, pmax, ImGui::GetColorU32(ImVec4(g_theme.accent.x, g_theme.accent.y, g_theme.accent.z, 0.72f)), sc(9.0f), 0, 1.3f);
            dl->AddRectFilled(
                ImVec2(pmin.x + sc(10.0f), pmax.y - 2.5f),
                ImVec2(pmax.x - sc(10.0f), pmax.y),
                ImGui::GetColorU32(g_theme.accent),
                2.0f
            );
        }

        for (size_t ni = 0; ni < 6; ++ni) {
            const auto& n = navs[ni];
            const char* lbl = narrow ? n.compact : n.full;
            bool active = (ui.active_top_page == n.id);
            ImGui::SetCursorPos(ImVec2(btn_x[ni], btn_y));
            ImGui::PushStyleColor(ImGuiCol_Button, ImVec4(0, 0, 0, 0));
            ImGui::PushStyleColor(ImGuiCol_ButtonHovered, ImVec4(g_theme.accent.x, g_theme.accent.y, g_theme.accent.z, 0.14f));
            ImGui::PushStyleColor(ImGuiCol_ButtonActive, ImVec4(g_theme.accent.x, g_theme.accent.y, g_theme.accent.z, 0.24f));
            ImGui::PushStyleColor(ImGuiCol_Border, ImVec4(0, 0, 0, 0));
            ImGui::PushStyleColor(ImGuiCol_Text, active ? g_theme.text_primary : g_theme.text_muted);
            ImGui::PushStyleVar(ImGuiStyleVar_FrameRounding, sc(9.0f));
            ImGui::PushStyleVar(ImGuiStyleVar_FramePadding, ImVec2(sc(8.0f), sc(4.0f)));

            if (g_fonts.semibold) ImGui::PushFont(g_fonts.semibold);
            if (ImGui::Button(lbl, ImVec2(btn_w[ni], btn_h))) {
                if (ui.active_top_page != n.id) {
                    ui.active_top_page = n.id;
                    g_sfx.play(SfxKind::TabSwitch);
                }
            }
            if (g_fonts.semibold) ImGui::PopFont();

            ImGui::PopStyleVar(2);
            ImGui::PopStyleColor(5);
        }
        cur_x = scan_x;

        // Right-side Quick Theme Swatches + SFX Mute + License Pill + Settings
        float win_w = ImGui::GetWindowWidth();
        const ThemePresetInfo* presets = get_theme_presets();
        const char* set_lbl = ultra_narrow ? FA_GEAR "##set" : (FA_GEAR "  Settings");
        if (g_fonts.semibold) ImGui::PushFont(g_fonts.semibold);
        float settings_w = ultra_narrow ? sc(36.0f) : std::max(sc(96.0f), ImGui::CalcTextSize(set_lbl).x + sc(22.0f));
        if (g_fonts.semibold) ImGui::PopFont();
        float sfx_w = sc(34.0f);
        char lic_badge[64];
        if (lic.info.valid) {
            std::snprintf(lic_badge, sizeof(lic_badge), narrow ? "%dd" : "Native • %dd", lic.info.days_left);
        } else {
            std::snprintf(lic_badge, sizeof(lic_badge), "Locked");
        }
        float badge_w = ImGui::CalcTextSize(lic_badge).x + sc(30.0f);
        float set_x = win_w - settings_w - sc(12.0f);
        float sfx_x = set_x - sfx_w - sc(6.0f);
        float dmn_x = sfx_x - badge_w - sc(8.0f);
        bool show_badge = (dmn_x > cur_x + sc(6.0f));
        float sw_step = sc(20.0f);
        float sw_total_w = (kBuiltinThemeCount + 1) * sw_step - sc(4.0f);
        float sw_start_x = (show_badge ? dmn_x : sfx_x) - sw_total_w - sc(12.0f);

        if (sw_start_x > cur_x + sc(8.0f)) {
            for (int k = 0; k < kBuiltinThemeCount + 1; ++k) {
                ImVec4 sw_col = (k < kBuiltinThemeCount)
                    ? presets[k].color
                    : ImVec4(ui.custom_accent_rgb[0], ui.custom_accent_rgb[1], ui.custom_accent_rgb[2], 1.0f);
                bool sel = (ui.app_cfg_edit.themePreset == k);
                ImGui::SetCursorPos(ImVec2(sw_start_x + k * sw_step, (nav_h - sc(18.0f)) * 0.5f));
                ImVec2 sp = ImGui::GetCursorScreenPos();
                char sid[32];
                std::snprintf(sid, sizeof(sid), "##tsw%d", k);
                if (ImGui::InvisibleButton(sid, ImVec2(sc(18.0f), sc(18.0f)))) {
                    g_sfx.play(SfxKind::Click);
                    if (k < kBuiltinThemeCount) {
                        ui.app_cfg_edit.themePreset = k;
                        apply_lucifer_theme(k, ui.app_cfg_edit.rounding, ui.custom_accent_rgb);
                        push_app_config_save(ui);
                    } else {
                        ImGui::OpenPopup("ThemeQuickPopup");
                    }
                }
                ImVec2 c(sp.x + sc(9.0f), sp.y + sc(9.0f));
                if (k == kCustomThemeId) {
                    const ImU32 hues[6] = {
                        IM_COL32(239, 68, 68, 255), IM_COL32(245, 158, 11, 255), IM_COL32(16, 185, 129, 255),
                        IM_COL32(6, 182, 212, 255), IM_COL32(139, 92, 246, 255), IM_COL32(236, 72, 153, 255)
                    };
                    for (int h = 0; h < 6; ++h) {
                        float a0 = (h / 6.0f) * 6.2831853f;
                        float a1 = ((h + 1) / 6.0f) * 6.2831853f;
                        dl->PathArcTo(c, sc(6.5f), a0, a1, 6);
                        dl->PathStroke(hues[h], 0, sc(2.2f));
                    }
                    dl->AddCircleFilled(c, sc(3.4f), ImGui::GetColorU32(sw_col), 16);
                } else {
                    dl->AddCircleFilled(c, sc(6.8f), ImGui::GetColorU32(sw_col), 24);
                    dl->AddCircle(c, sc(6.8f), IM_COL32(12, 15, 22, 180), 24, 1.0f);
                }
                if (sel || ImGui::IsItemHovered()) {
                    dl->AddCircle(c, sc(8.8f), IM_COL32(255, 255, 255, sel ? 245 : 145), 24, sel ? 1.8f : 1.2f);
                }
                if (ImGui::IsItemHovered()) {
                    ImGui::SetTooltip("Theme: %s", presets[k].name);
                }
            }
        }

        if (ImGui::BeginPopup("ThemeQuickPopup")) {
            if (g_fonts.semibold) ImGui::PushFont(g_fonts.semibold);
            ImGui::TextColored(g_theme.accent, "Custom Theme");
            if (g_fonts.semibold) ImGui::PopFont();
            ImGui::Separator();
            if (ImGui::ColorEdit3("Accent", ui.custom_accent_rgb, ImGuiColorEditFlags_NoInputs)) {
                ui.app_cfg_edit.themePreset = kCustomThemeId;
                ui.app_cfg_edit.customAccent = format_rgb_hex(ui.custom_accent_rgb);
                apply_lucifer_theme(kCustomThemeId, ui.app_cfg_edit.rounding, ui.custom_accent_rgb);
                push_app_config_save(ui);
            }
            if (ImGui::SliderFloat("Rounding", &ui.app_cfg_edit.rounding, 0.0f, 16.0f, "%.0f px")) {
                apply_lucifer_theme(ui.app_cfg_edit.themePreset, ui.app_cfg_edit.rounding, ui.custom_accent_rgb);
                push_app_config_save(ui);
            }
            ImGui::EndPopup();
        }

        // License Status Pill
        if (show_badge) {
            ImGui::SetCursorPos(ImVec2(dmn_x, (nav_h - sc(26.0f)) * 0.5f));
            if (lic.info.valid && snap.backendOnline) {
                StatusPill(lic_badge, g_theme.online, ImVec4(0.06f, 0.20f, 0.15f, 1.0f));
            } else {
                StatusPill(lic_badge, g_theme.danger, ImVec4(0.24f, 0.09f, 0.11f, 1.0f));
            }
            if (ImGui::IsItemClicked()) {
                g_sfx.play(SfxKind::Click);
                ImGui::OpenPopup("LicenseInfoPopup");
            }
            if (ImGui::IsItemHovered()) {
                ImGui::SetTooltip("License details");
            }
        }

        if (ImGui::BeginPopup("LicenseInfoPopup")) {
            if (g_fonts.semibold) ImGui::PushFont(g_fonts.semibold);
            ImGui::TextColored(g_theme.accent, FA_SHIELD "  ISANC v3.0 License");
            if (g_fonts.semibold) ImGui::PopFont();
            ImGui::Separator();
            ImGui::Text("Key ID : %s", lic.info.key_id[0] ? lic.info.key_id : "-");
            ImGui::Text("HWID   : %s", lic.info.hwid);
            ImGui::TextColored(g_theme.online, "Left   : %d days", lic.info.days_left);
            ImGui::TextColored(g_theme.text_muted, "%s", lic.info.status_msg);
            ImGui::Spacing();
            if (SubtleButton(FA_COPY " Copy HWID", ImVec2(sc(124), sc(28)))) {
                ImGui::SetClipboardText(lic.info.hwid);
                g_sfx.play(SfxKind::Success);
                ui.show_toast("HWID copied");
            }
            ImGui::SameLine(0, 8);
            if (SubtleButton(FA_KEY " Change Key", ImVec2(sc(124), sc(28)))) {
                isanc_license_clear();
                lic.enter_t = 0.0f;
                lic.token_buf[0] = '\0';
                lic.feedback_msg[0] = '\0';
                lic.refresh();
                ImGui::CloseCurrentPopup();
            }
            ImGui::EndPopup();
        }

        // Audio SFX Toggle Button
        ImGui::SetCursorPos(ImVec2(sfx_x, btn_y));
        bool sfx_on = g_sfx.enabled();
        ImGui::PushStyleColor(ImGuiCol_Button, sfx_on ? ImVec4(g_theme.accent.x, g_theme.accent.y, g_theme.accent.z, 0.16f) : ImVec4(0.11f, 0.13f, 0.18f, 0.9f));
        ImGui::PushStyleColor(ImGuiCol_Border, sfx_on ? ImVec4(g_theme.accent.x, g_theme.accent.y, g_theme.accent.z, 0.55f) : g_theme.border);
        ImGui::PushStyleColor(ImGuiCol_Text, sfx_on ? g_theme.accent_hover : g_theme.text_muted);
        ImGui::PushStyleVar(ImGuiStyleVar_FrameRounding, sc(8.5f));
        if (ImGui::Button(sfx_on ? FA_VOLUME_ON "##sfx" : FA_VOLUME_OFF "##sfx", ImVec2(sfx_w, btn_h))) {
            g_sfx.set_enabled(!sfx_on);
            ui.app_cfg_edit.sfxEnabled = !sfx_on;
            push_app_config_save(ui);
            if (!sfx_on) g_sfx.play(SfxKind::ToggleOn);
        }
        ImGui::PopStyleVar();
        ImGui::PopStyleColor(3);
        if (ImGui::IsItemHovered()) {
            ImGui::SetTooltip(sfx_on ? "SFX: On" : "SFX: Muted");
        }

        // Settings Button
        ImGui::SetCursorPos(ImVec2(set_x, btn_y));
        bool set_act = (ui.active_top_page == 6);
        ImGui::PushStyleColor(ImGuiCol_Button, set_act ? g_theme.accent_dim : ImVec4(0, 0, 0, 0));
        ImGui::PushStyleColor(ImGuiCol_ButtonHovered, ImVec4(g_theme.accent.x, g_theme.accent.y, g_theme.accent.z, 0.20f));
        ImGui::PushStyleColor(ImGuiCol_Border, set_act ? g_theme.accent : ImVec4(0, 0, 0, 0));
        ImGui::PushStyleColor(ImGuiCol_Text, set_act ? g_theme.text_primary : g_theme.text_muted);
        ImGui::PushStyleVar(ImGuiStyleVar_FrameRounding, sc(9.0f));
        if (g_fonts.semibold) ImGui::PushFont(g_fonts.semibold);
        if (ImGui::Button(set_lbl, ImVec2(settings_w, btn_h))) {
            if (ui.active_top_page != 6) {
                ui.active_top_page = 6;
                g_sfx.play(SfxKind::TabSwitch);
            }
        }
        if (g_fonts.semibold) ImGui::PopFont();
        ImGui::PopStyleVar();
        ImGui::PopStyleColor(4);
    }
    ImGui::EndChild();
    ImGui::PopStyleVar();
    ImGui::PopStyleColor();
}

static void render_msa_banner_if_needed(UiState& ui, const BackendSnapshot& snap) {
    for (const auto& b : snap.bots) {
        if (!b.msaCode.empty() && ui.dismissed_msa_code != b.msaCode) {
            ImGui::PushStyleColor(ImGuiCol_ChildBg, ImVec4(0.24f, 0.16f, 0.05f, 1.0f));
            ImGui::PushStyleColor(ImGuiCol_Border, g_theme.warning);
            if (ImGui::BeginChild("##msa_bar", ImVec2(-1, 44), ImGuiChildFlags_Borders)) {
                ImGui::AlignTextToFramePadding();
                ImGui::TextColored(g_theme.warning, "[Microsoft Auth: %s] Code: %s  (%s)",
                                   b.username.c_str(), b.msaCode.c_str(),
                                   b.msaUrl.empty() ? ISANC_XOR_CSTR("https://microsoft.com/link").c_str() : b.msaUrl.c_str());
                ImGui::SameLine(ImGui::GetContentRegionAvail().x - 208.0f);
                if (AccentButton("Copy Code", ImVec2(100, 28))) {
                    ImGui::SetClipboardText(b.msaCode.c_str());
                    g_sfx.play(SfxKind::Success);
                    ui.show_toast("Auth code copied");
                }
                ImGui::SameLine(0, 8);
                if (SubtleButton("Dismiss", ImVec2(80, 28))) {
                    ui.dismissed_msa_code = b.msaCode;
                }
            }
            ImGui::EndChild();
            ImGui::PopStyleColor(2);
            break;
        }
    }
}

static void render_toast_overlay(UiState& ui, AppAnimState& anim, float dt) {
    bool active = (ui.toast_timer > 0.0f && ui.toast_msg[0] != '\0');
    if (active) {
        if (anim.last_toast_msg != ui.toast_msg) {
            anim.last_toast_msg = ui.toast_msg;
            g_sfx.play(SfxKind::Toast);
        }
        ui.toast_timer = std::max(0.0f, ui.toast_timer - dt);
    } else {
        anim.last_toast_msg.clear();
    }

    anim.toast_slide = anim_damp(anim.toast_slide, active ? 1.0f : 0.0f, 14.0f, dt);
    if (anim.toast_slide < 0.02f || !ui.toast_msg[0]) return;

    const ImGuiViewport* vp = ImGui::GetMainViewport();
    ImVec2 ts = ImGui::CalcTextSize(ui.toast_msg);
    float box_w = ts.x + 48.0f;
    float slide_offset = (1.0f - anim.toast_slide) * (box_w + 30.0f);
    ImVec2 pos(vp->WorkPos.x + vp->WorkSize.x - box_w - 18.0f + slide_offset, vp->WorkPos.y + vp->WorkSize.y - 58.0f);

    ImGui::SetNextWindowPos(pos);
    ImGui::SetNextWindowBgAlpha(0.94f * anim.toast_slide);
    ImGui::PushStyleVar(ImGuiStyleVar_Alpha, anim.toast_slide);
    ImGui::PushStyleVar(ImGuiStyleVar_WindowRounding, 11.0f);
    ImGui::PushStyleVar(ImGuiStyleVar_WindowPadding, ImVec2(14, 10));
    ImGui::PushStyleColor(ImGuiCol_WindowBg, g_theme.bg_card);
    ImGui::PushStyleColor(ImGuiCol_Border, g_theme.accent);
    if (ImGui::Begin("##toast", nullptr,
                     ImGuiWindowFlags_NoDecoration | ImGuiWindowFlags_AlwaysAutoResize |
                     ImGuiWindowFlags_NoSavedSettings | ImGuiWindowFlags_NoFocusOnAppearing |
                     ImGuiWindowFlags_NoNav | ImGuiWindowFlags_NoInputs)) {
        ImGui::TextColored(g_theme.accent, FA_CHECK);
        ImGui::SameLine(0, 8);
        ImGui::TextColored(g_theme.text_primary, "%s", ui.toast_msg);
    }
    ImGui::End();
    ImGui::PopStyleColor(2);
    ImGui::PopStyleVar(3);
}

int main(int argc, char** argv) {
    isanc_guard::init(&isanc_security_report_tamper, reinterpret_cast<const void*>(&isanc_license_check));

    UiState ui;
    std::string data_dir = detect_data_dir(argc, argv, ui.project_root);
    ui.asset_dir = ui.project_root + "/native-ui/assets";

    // CLI utilities (headless on Linux & Wine)
    for (int i = 1; i < argc; ++i) {
        if (std::strcmp(argv[i], "--check") == 0) {
            isanc_core_init(data_dir.c_str());
            isanc_guard::tick(20.0);
            IsancLicenseInfo info{};
            isanc_license_check(&info);
            std::cout << "ISANC v3.0 Standalone Native Core OK (zero-port, zero-node)\n"
                      << "  data_dir : " << data_dir << "\n"
                      << "  hwid     : " << info.hwid << "\n"
                      << "  licensed : " << (info.valid ? "YES" : "NO")
                      << " (" << info.days_left << "d) - " << info.status_msg << "\n"
                      << "  guard    : baseline=" << (isanc_guard::text_baseline_ready() ? "OK" : "SKIP")
                      << ", flags=0x" << std::hex << isanc_guard::last_flags()
                      << ", core_sec=0x" << isanc_security_status() << std::dec << "\n";
            isanc_core_shutdown();
            return 0;
        }
        if (std::strcmp(argv[i], "--license-info") == 0) {
            isanc_core_init(data_dir.c_str());
            IsancLicenseInfo info{};
            isanc_license_check(&info);
            std::cout << "HWID=" << info.hwid << "\n"
                      << "VALID=" << info.valid << "\n"
                      << "DAYS_LEFT=" << info.days_left << "\n"
                      << "KEY_ID=" << info.key_id << "\n"
                      << "STATUS=" << info.status_msg << "\n";
            isanc_core_shutdown();
            return 0;
        }
        if (std::strcmp(argv[i], "--activate") == 0 && i + 1 < argc) {
            isanc_core_init(data_dir.c_str());
            char err[256] = {};
            int32_t ok = isanc_license_activate(argv[i + 1], err, sizeof(err));
            std::cout << (ok ? "ACTIVATED: " : "FAILED: ") << err << "\n";
            isanc_core_shutdown();
            return ok ? 0 : 1;
        }
    }

    g_backend.start(data_dir);

    LicenseUiState lic;
    lic.refresh();

    if (SDL_Init(SDL_INIT_VIDEO | SDL_INIT_TIMER | SDL_INIT_AUDIO) != 0) {
        // Fallback if audio device unavailable
        if (SDL_Init(SDL_INIT_VIDEO | SDL_INIT_TIMER) != 0) {
            std::cerr << "[ISANC] SDL_Init error: " << SDL_GetError() << "\n";
            g_backend.stop();
            return 1;
        }
    }
    g_sfx.init();

    const char* glsl_version = "#version 130";
    SDL_GL_SetAttribute(SDL_GL_CONTEXT_FLAGS, 0);
    SDL_GL_SetAttribute(SDL_GL_CONTEXT_PROFILE_MASK, SDL_GL_CONTEXT_PROFILE_CORE);
    SDL_GL_SetAttribute(SDL_GL_CONTEXT_MAJOR_VERSION, 3);
    SDL_GL_SetAttribute(SDL_GL_CONTEXT_MINOR_VERSION, 0);
    SDL_GL_SetAttribute(SDL_GL_DOUBLEBUFFER, 1);
    SDL_GL_SetAttribute(SDL_GL_DEPTH_SIZE, 24);
    SDL_GL_SetAttribute(SDL_GL_STENCIL_SIZE, 8);

    std::string win_title = ISANC_XORSTR("ISANC v3.0 — Native Bedrock Suite");
    SDL_Window* window = SDL_CreateWindow(
        win_title.c_str(),
        SDL_WINDOWPOS_CENTERED,
        SDL_WINDOWPOS_CENTERED,
        1300,
        780,
        SDL_WINDOW_OPENGL | SDL_WINDOW_RESIZABLE | SDL_WINDOW_ALLOW_HIGHDPI
    );
    if (!window) {
        std::cerr << "[ISANC] SDL_CreateWindow error: " << SDL_GetError() << "\n";
        g_sfx.shutdown();
        SDL_Quit();
        g_backend.stop();
        return 1;
    }

    SDL_GLContext gl_ctx = SDL_GL_CreateContext(window);
    SDL_GL_MakeCurrent(window, gl_ctx);
    SDL_GL_SetSwapInterval(1);

    IMGUI_CHECKVERSION();
    ImGui::CreateContext();
    ImGuiIO& io = ImGui::GetIO();
    io.ConfigFlags |= ImGuiConfigFlags_NavEnableKeyboard;
    io.IniFilename = nullptr;

    load_isanc_fonts(ui.asset_dir, 1.0f);
    apply_lucifer_theme(ui.app_cfg_edit.themePreset, ui.app_cfg_edit.rounding, ui.custom_accent_rgb);

    ImGui_ImplSDL2_InitForOpenGL(window, gl_ctx);
    isanc_clip::install_native_clipboard_handlers(window);
    ImGui_ImplOpenGL3_Init(glsl_version);
    ui.art.load(ui.asset_dir, ui.project_root);

    AppAnimState anim;
    bool running = true;
    bool initial_theme_applied = false;
    auto prev_frame = std::chrono::steady_clock::now();
    auto app_start = prev_frame;

    while (running) {
        auto frame_start = std::chrono::steady_clock::now();
        float dt = std::clamp(std::chrono::duration<float>(frame_start - prev_frame).count(), 0.001f, 0.08f);
        prev_frame = frame_start;
        float time_sec = std::chrono::duration<float>(frame_start - app_start).count();

        if (time_sec - lic.last_check_sec >= 15.0 && lic.unlock_anim_t < 0.0f) {
            lic.last_check_sec = time_sec;
            isanc_guard::tick(time_sec);
            lic.refresh();
        }

        SDL_Event event;
        while (SDL_PollEvent(&event)) {
            ImGui_ImplSDL2_ProcessEvent(&event);
            if (event.type == SDL_QUIT) running = false;
            if (event.type == SDL_WINDOWEVENT &&
                event.window.event == SDL_WINDOWEVENT_CLOSE &&
                event.window.windowID == SDL_GetWindowID(window)) {
                running = false;
            }
        }

        BackendSnapshot snap = g_backend.snapshot();
        if (!initial_theme_applied && snap.backendOnline) {
            ui.app_cfg_edit = snap.appConfig;
            ui.coords_hidden_runtime = snap.appConfig.hideNonSchematicCoords;
            parse_hex_rgb(snap.appConfig.customAccent, ui.custom_accent_rgb);
            std::snprintf(ui.discord_url_buf, sizeof(ui.discord_url_buf), "%s", snap.appConfig.discordWebhookUrl.c_str());
            ui.app_cfg_synced = true;
            g_sfx.set_enabled(snap.appConfig.sfxEnabled);
            g_sfx.set_volume(snap.appConfig.sfxVolume);
            if (!snap.appConfig.enableIntroAnim) {
                anim.splash_done = true;
            }
            apply_lucifer_theme(snap.appConfig.themePreset, snap.appConfig.rounding, ui.custom_accent_rgb);
            initial_theme_applied = true;
        }
        if (ui.replay_intro_requested) {
            ui.replay_intro_requested = false;
            anim.splash_t = 0.0f;
            anim.splash_done = false;
            anim.splash_chime_played = false;
            anim.splash_impact_played = false;
        }

        // Dynamic responsive scaling when window is resized (keeps buttons & fonts crisp & never clipped!)
        {
            int cur_w = 1300, cur_h = 780;
            SDL_GetWindowSize(window, &cur_w, &cur_h);
            float win_scale = std::clamp(std::min(cur_w / 1280.0f, cur_h / 760.0f), 0.72f, 1.25f);
            float eff_scale = std::clamp(win_scale * std::clamp(ui.app_cfg_edit.uiScale, 0.75f, 1.50f), 0.70f, 1.45f);
            if (std::fabs(eff_scale - g_ui_scale) > 0.01f) {
                apply_responsive_scale(eff_scale, ui.app_cfg_edit.rounding);
            }
        }

        // Detect page switches to trigger silky page fade-in + gentle slide
        if (ui.active_top_page != anim.prev_page) {
            anim.prev_page = ui.active_top_page;
            anim.page_fade_t = ui.app_cfg_edit.enableAnimations ? 0.0f : 1.0f;
        }
        anim.page_fade_t = ui.app_cfg_edit.enableAnimations
            ? std::min(1.0f, anim.page_fade_t + dt * 5.2f)
            : 1.0f;

        ImGui_ImplOpenGL3_NewFrame();
        ImGui_ImplSDL2_NewFrame();
        ImGui::NewFrame();

        const ImGuiViewport* vp = ImGui::GetMainViewport();
        ImGui::SetNextWindowPos(vp->WorkPos);
        ImGui::SetNextWindowSize(vp->WorkSize);
        ImGui::PushStyleVar(ImGuiStyleVar_WindowPadding, ImVec2(0, 0));
        ImGui::Begin("IsancRoot", nullptr,
                     ImGuiWindowFlags_NoTitleBar | ImGuiWindowFlags_NoResize |
                     ImGuiWindowFlags_NoMove | ImGuiWindowFlags_NoCollapse |
                     ImGuiWindowFlags_NoBringToFrontOnFocus | ImGuiWindowFlags_NoNavFocus);
        ImGui::PopStyleVar();

        if (!anim.splash_done) {
            render_boot_splash(ui, anim, time_sec, dt);
        } else if (!lic.info.valid || lic.unlock_anim_t >= 0.0f) {
            render_license_gate(ui, lic, time_sec, dt);
        } else {
            render_top_navbar(ui, snap, lic, anim, dt);

            float pe = ease_out_cubic(anim.page_fade_t);
            float page_slide = (1.0f - pe) * 10.0f;

            ImGui::PushStyleVar(ImGuiStyleVar_Alpha, std::max(0.15f, pe));
            ImGui::PushStyleVar(ImGuiStyleVar_WindowPadding, ImVec2(14, 12));
            ImGui::PushStyleColor(ImGuiCol_ChildBg, g_theme.bg_root);
            if (ImGui::BeginChild("PageHost", ImGui::GetContentRegionAvail(), ImGuiChildFlags_AlwaysUseWindowPadding)) {
                if (page_slide > 0.25f) ImGui::SetCursorPosY(ImGui::GetCursorPosY() + page_slide);
                render_msa_banner_if_needed(ui, snap);
                switch (ui.active_top_page) {
                    case 0: render_page_bots(ui, snap); break;
                    case 1: render_page_list(ui, snap); break;
                    case 2: render_page_executor(ui, snap); break;
                    case 3: render_page_proxy(ui, snap); break;
                    case 4: render_page_economy(ui, snap); break;
                    case 5: render_page_tools(ui, snap); break;
                    case 6: render_page_settings(ui, snap); break;
                    default: render_page_bots(ui, snap); break;
                }
            }
            ImGui::EndChild();
            ImGui::PopStyleColor();
            ImGui::PopStyleVar(2);

            render_add_bot_modal(ui, snap);
        }
        render_toast_overlay(ui, anim, dt);
        ImGui::End();

        ImGui::Render();
        glViewport(0, 0, static_cast<int>(io.DisplaySize.x), static_cast<int>(io.DisplaySize.y));
        glClearColor(g_theme.bg_root.x, g_theme.bg_root.y, g_theme.bg_root.z, 1.0f);
        glClear(GL_COLOR_BUFFER_BIT);
        ImGui_ImplOpenGL3_RenderDrawData(ImGui::GetDrawData());
        SDL_GL_SwapWindow(window);

        int fps = ui.app_cfg_edit.frameLimit >= 24 ? ui.app_cfg_edit.frameLimit : 60;
        auto target_dt = std::chrono::microseconds(1000000 / fps);
        auto elapsed = std::chrono::steady_clock::now() - frame_start;
        if (elapsed < target_dt) {
            std::this_thread::sleep_for(target_dt - elapsed);
        }
    }

    ui.art.shutdown();
    ImGui_ImplOpenGL3_Shutdown();
    ImGui_ImplSDL2_Shutdown();
    ImGui::DestroyContext();
    SDL_GL_DeleteContext(gl_ctx);
    SDL_DestroyWindow(window);
    g_sfx.shutdown();
    SDL_Quit();

    g_backend.stop();
    return 0;
}
