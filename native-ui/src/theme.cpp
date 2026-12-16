#include "theme.h"
#include "app_state.h"
#include "imgui_internal.h"
#include "isanc_core.h"
#include "sfx_engine.h"

#include <algorithm>
#include <cctype>
#include <cmath>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <fstream>
#include <unordered_map>

ThemeColors g_theme;
FontPack g_fonts;
float g_ui_scale = 1.0f;

namespace {
std::unordered_map<ImGuiID, float> g_toggle_anim;
std::unordered_map<ImGuiID, float> g_hover_anim;
std::unordered_map<ImGuiID, bool>  g_was_hovered;
} // namespace

static const ThemePresetInfo kThemePresets[kBuiltinThemeCount + 1] = {
    { "Crimson Red",    ImVec4(0.920f, 0.275f, 0.320f, 1.0f) }, // 0
    { "Ocean Cyan",     ImVec4(0.035f, 0.745f, 0.875f, 1.0f) }, // 1 (Default)
    { "Bubblegum Pink", ImVec4(0.945f, 0.310f, 0.625f, 1.0f) }, // 2
    { "Emerald Mint",   ImVec4(0.075f, 0.780f, 0.545f, 1.0f) }, // 3
    { "Royal Violet",   ImVec4(0.575f, 0.385f, 0.985f, 1.0f) }, // 4
    { "Sunset Gold",    ImVec4(0.975f, 0.650f, 0.085f, 1.0f) }, // 5
    { "Electric Blue",  ImVec4(0.255f, 0.545f, 0.985f, 1.0f) }, // 6
    { "Custom Color",   ImVec4(0.035f, 0.745f, 0.875f, 1.0f) }, // 7
};

const ThemePresetInfo* get_theme_presets() {
    return kThemePresets;
}

float ease_out_cubic(float t) {
    t = std::clamp(t, 0.0f, 1.0f);
    float u = 1.0f - t;
    return 1.0f - u * u * u;
}

float ease_out_back(float t) {
    t = std::clamp(t, 0.0f, 1.0f);
    constexpr float c1 = 1.70158f;
    constexpr float c3 = c1 + 1.0f;
    float u = t - 1.0f;
    return 1.0f + c3 * u * u * u + c1 * u * u;
}

float anim_damp(float current, float target, float speed, float dt) {
    float f = 1.0f - std::exp(-speed * std::clamp(dt, 0.0f, 0.08f));
    return current + (target - current) * f;
}

bool parse_hex_rgb(const std::string& hex, float out_rgb[3]) {
    if (hex.size() != 7 || hex[0] != '#') return false;
    for (size_t i = 1; i < 7; ++i) {
        if (!std::isxdigit(static_cast<unsigned char>(hex[i]))) return false;
    }
    unsigned long val = std::strtoul(hex.c_str() + 1, nullptr, 16);
    out_rgb[0] = ((val >> 16) & 0xFF) / 255.0f;
    out_rgb[1] = ((val >> 8)  & 0xFF) / 255.0f;
    out_rgb[2] = (val & 0xFF) / 255.0f;
    return true;
}

std::string format_rgb_hex(const float rgb[3]) {
    int r = std::clamp(static_cast<int>(rgb[0] * 255.0f + 0.5f), 0, 255);
    int g = std::clamp(static_cast<int>(rgb[1] * 255.0f + 0.5f), 0, 255);
    int b = std::clamp(static_cast<int>(rgb[2] * 255.0f + 0.5f), 0, 255);
    char buf[16];
    std::snprintf(buf, sizeof(buf), "#%02x%02x%02x", r, g, b);
    return std::string(buf);
}

static bool file_exists(const std::string& p) {
    std::ifstream f(p);
    return f.good();
}

static ImFont* add_embedded_or_file_font(
    ImGuiIO& io,
    const std::string& fonts_dir,
    std::initializer_list<const char*> names,
    float size_px,
    const ImFontConfig* cfg = nullptr,
    const ImWchar* ranges = nullptr
) {
    for (const char* nm : names) {
        IsancBuffer buf = isanc_get_embedded_asset(nm);
        if (buf.ptr && buf.len > 0) {
            void* copy = IM_ALLOC(buf.len);
            if (copy) {
                std::memcpy(copy, buf.ptr, buf.len);
                isanc_free_buffer(buf);
                ImFontConfig fcfg = cfg ? *cfg : ImFontConfig();
                fcfg.FontDataOwnedByAtlas = true;
                return io.Fonts->AddFontFromMemoryTTF(copy, static_cast<int>(buf.len), size_px, &fcfg, ranges);
            }
            isanc_free_buffer(buf);
        }
    }
    for (const char* nm : names) {
        std::string p = fonts_dir + "/" + nm;
        if (file_exists(p)) {
            return io.Fonts->AddFontFromFileTTF(p.c_str(), size_px, cfg, ranges);
        }
    }
    return nullptr;
}

void load_isanc_fonts(const std::string& asset_dir, float ui_scale) {
    ImGuiIO& io = ImGui::GetIO();
    io.Fonts->Clear();

    const std::string fonts = asset_dir + "/fonts";
    static const ImWchar fa_ranges[] = { 0xf000, 0xf8ff, 0 };

    float base_sz  = 15.5f * ui_scale;
    float semi_sz  = 16.5f * ui_scale;
    float title_sz = 22.0f * ui_scale;
    float mono_sz  = 13.5f * ui_scale;

    auto merge_fa = [&](float sz) {
        ImFontConfig cfg;
        cfg.MergeMode = true;
        cfg.PixelSnapH = true;
        cfg.GlyphMinAdvanceX = sz * 0.92f;
        if (!add_embedded_or_file_font(io, fonts, {"icons-nf.ttf"}, sz * 0.84f, &cfg, fa_ranges)) {
            const char* sys_fa = "/usr/share/fonts/TTF/JetBrainsMonoNLNerdFontPropo-Regular.ttf";
            if (file_exists(sys_fa)) {
                io.Fonts->AddFontFromFileTTF(sys_fa, sz * 0.84f, &cfg, fa_ranges);
            }
        }
    };

    g_fonts.regular = add_embedded_or_file_font(io, fonts, {"Inter-Regular.ttf", "VarelaRound-Regular.ttf", "Baloo2.ttf"}, base_sz);
    if (!g_fonts.regular) g_fonts.regular = io.Fonts->AddFontDefault();
    merge_fa(base_sz);

    g_fonts.semibold = add_embedded_or_file_font(io, fonts, {"Inter-SemiBold.ttf", "VarelaRound-Regular.ttf", "BubblegumSans.ttf"}, semi_sz);
    if (g_fonts.semibold) {
        merge_fa(semi_sz);
    } else {
        g_fonts.semibold = g_fonts.regular;
    }

    g_fonts.title = add_embedded_or_file_font(io, fonts, {"LilitaOne-Regular.ttf", "Sniglet-ExtraBold.ttf", "Inter-SemiBold.ttf"}, title_sz);
    if (g_fonts.title) {
        merge_fa(title_sz);
    } else {
        g_fonts.title = g_fonts.semibold;
    }

    g_fonts.mono = add_embedded_or_file_font(io, fonts, {"CascadiaCode.ttf"}, mono_sz);
    if (!g_fonts.mono) g_fonts.mono = g_fonts.regular;

    io.FontDefault = g_fonts.regular;
}

static ImVec4 mix_vec4(const ImVec4& a, const ImVec4& b, float t) {
    return ImVec4(
        a.x + (b.x - a.x) * t,
        a.y + (b.y - a.y) * t,
        a.z + (b.z - a.z) * t,
        a.w + (b.w - a.w) * t
    );
}

void apply_lucifer_theme(int preset, float rounding, const float* custom_rgb) {
    ImVec4 acc = kThemePresets[1].color;
    if (preset >= 0 && preset < kBuiltinThemeCount) {
        acc = kThemePresets[preset].color;
    } else if (preset == kCustomThemeId && custom_rgb) {
        acc = ImVec4(
            std::clamp(custom_rgb[0], 0.05f, 1.0f),
            std::clamp(custom_rgb[1], 0.05f, 1.0f),
            std::clamp(custom_rgb[2], 0.05f, 1.0f),
            1.0f
        );
    }

    g_theme.accent       = acc;
    g_theme.accent_hover = mix_vec4(acc, ImVec4(1.0f, 1.0f, 1.0f, 1.0f), 0.24f);
    g_theme.accent_dim   = mix_vec4(ImVec4(0.055f, 0.065f, 0.095f, 1.0f), acc, 0.22f);

    // Sleek layered obsidian glass palette (crisp contrast & calm visual hierarchy)
    ImVec4 base_root(0.042f, 0.047f, 0.068f, 1.0f);
    ImVec4 base_card(0.075f, 0.086f, 0.122f, 1.0f);
    g_theme.bg_root      = mix_vec4(base_root, acc, 0.020f);
    g_theme.bg_nav       = mix_vec4(ImVec4(0.062f, 0.070f, 0.100f, 1.0f), acc, 0.038f);
    g_theme.bg_sidebar   = mix_vec4(ImVec4(0.056f, 0.064f, 0.092f, 1.0f), acc, 0.030f);
    g_theme.bg_card      = mix_vec4(base_card, acc, 0.032f);
    g_theme.bg_input     = ImVec4(0.036f, 0.042f, 0.060f, 1.0f);
    g_theme.border       = mix_vec4(ImVec4(0.145f, 0.170f, 0.238f, 1.0f), acc, 0.16f);
    g_theme.text_primary = ImVec4(0.955f, 0.970f, 0.990f, 1.0f);
    g_theme.text_muted   = ImVec4(0.565f, 0.628f, 0.730f, 1.0f);
    g_theme.online       = ImVec4(0.075f, 0.820f, 0.565f, 1.0f);
    g_theme.warning      = ImVec4(0.985f, 0.680f, 0.110f, 1.0f);
    g_theme.danger       = ImVec4(0.955f, 0.295f, 0.335f, 1.0f);

    ImGuiStyle& s = ImGui::GetStyle();
    s.WindowRounding    = 0.0f;
    s.ChildRounding     = rounding;
    s.FrameRounding     = std::max(6.0f, rounding * 0.82f);
    s.PopupRounding     = rounding + 3.0f;
    s.ScrollbarRounding = 9.0f;
    s.GrabRounding      = std::max(6.0f, rounding * 0.75f);
    s.TabRounding       = rounding * 0.78f;
    s.WindowPadding     = ImVec2(12, 10);
    s.FramePadding      = ImVec2(9, 5);
    s.ItemSpacing       = ImVec2(8, 7);
    s.ScrollbarSize     = 9.0f;
    s.WindowBorderSize  = 0.0f;
    s.ChildBorderSize   = 1.0f;
    s.FrameBorderSize   = 1.0f;

    ImVec4* c = s.Colors;
    c[ImGuiCol_Text]                 = g_theme.text_primary;
    c[ImGuiCol_TextDisabled]         = g_theme.text_muted;
    c[ImGuiCol_WindowBg]             = g_theme.bg_root;
    c[ImGuiCol_ChildBg]              = g_theme.bg_card;
    c[ImGuiCol_PopupBg]              = ImVec4(0.072f, 0.084f, 0.120f, 0.98f);
    c[ImGuiCol_Border]               = g_theme.border;
    c[ImGuiCol_BorderShadow]         = ImVec4(0, 0, 0, 0);
    c[ImGuiCol_FrameBg]              = g_theme.bg_input;
    c[ImGuiCol_FrameBgHovered]       = ImVec4(0.082f, 0.098f, 0.142f, 1.0f);
    c[ImGuiCol_FrameBgActive]        = ImVec4(0.105f, 0.126f, 0.182f, 1.0f);
    c[ImGuiCol_TitleBg]              = g_theme.bg_nav;
    c[ImGuiCol_TitleBgActive]        = g_theme.bg_nav;
    c[ImGuiCol_MenuBarBg]            = g_theme.bg_nav;
    c[ImGuiCol_ScrollbarBg]          = ImVec4(0.04f, 0.045f, 0.065f, 0.45f);
    c[ImGuiCol_ScrollbarGrab]        = ImVec4(0.20f, 0.24f, 0.33f, 0.90f);
    c[ImGuiCol_ScrollbarGrabHovered] = ImVec4(0.28f, 0.34f, 0.45f, 1.0f);
    c[ImGuiCol_ScrollbarGrabActive]  = g_theme.accent;
    c[ImGuiCol_CheckMark]            = g_theme.accent;
    c[ImGuiCol_SliderGrab]           = g_theme.accent;
    c[ImGuiCol_SliderGrabActive]     = g_theme.accent_hover;
    c[ImGuiCol_Button]               = ImVec4(0.115f, 0.135f, 0.192f, 1.0f);
    c[ImGuiCol_ButtonHovered]        = ImVec4(0.155f, 0.185f, 0.260f, 1.0f);
    c[ImGuiCol_ButtonActive]         = g_theme.accent_dim;
    c[ImGuiCol_Header]               = g_theme.accent_dim;
    c[ImGuiCol_HeaderHovered]        = ImVec4(g_theme.accent.x, g_theme.accent.y, g_theme.accent.z, 0.26f);
    c[ImGuiCol_HeaderActive]         = ImVec4(g_theme.accent.x, g_theme.accent.y, g_theme.accent.z, 0.44f);
    c[ImGuiCol_Separator]            = ImVec4(g_theme.border.x, g_theme.border.y, g_theme.border.z, 0.72f);
    c[ImGuiCol_Tab]                       = ImVec4(0, 0, 0, 0);
    c[ImGuiCol_TabHovered]                = ImVec4(0.12f, 0.145f, 0.21f, 0.90f);
    c[ImGuiCol_TabSelected]               = g_theme.accent_dim;
    c[ImGuiCol_TabSelectedOverline]       = ImVec4(0, 0, 0, 0);
    c[ImGuiCol_TabDimmedSelectedOverline] = ImVec4(0, 0, 0, 0);
    c[ImGuiCol_NavCursor]                 = ImVec4(0, 0, 0, 0);
    c[ImGuiCol_TableHeaderBg]        = ImVec4(0.088f, 0.102f, 0.146f, 1.0f);
    c[ImGuiCol_TableBorderStrong]    = g_theme.border;
    c[ImGuiCol_TableBorderLight]     = ImVec4(0.11f, 0.128f, 0.178f, 0.65f);
    c[ImGuiCol_TableRowBg]           = ImVec4(0, 0, 0, 0);
    c[ImGuiCol_TableRowBgAlt]        = ImVec4(1, 1, 1, 0.022f);
}

void apply_responsive_scale(float scale, float rounding) {
    float s_clamped = std::clamp(scale, 0.68f, 1.50f);
    g_ui_scale = s_clamped;
    ImGuiIO& io = ImGui::GetIO();
    io.FontGlobalScale = s_clamped;
    ImGuiStyle& s = ImGui::GetStyle();
    float r = rounding * s_clamped;
    s.ChildRounding     = r;
    s.FrameRounding     = std::max(4.5f, r * 0.82f);
    s.PopupRounding     = r + 2.5f * s_clamped;
    s.GrabRounding      = std::max(4.5f, r * 0.75f);
    s.TabRounding       = r * 0.78f;
    s.WindowPadding     = ImVec2(std::round(11.0f * s_clamped), std::round(9.0f * s_clamped));
    s.FramePadding      = ImVec2(std::round(8.0f * s_clamped), std::round(4.5f * s_clamped));
    s.ItemSpacing       = ImVec2(std::round(7.0f * s_clamped), std::round(6.0f * s_clamped));
    s.ScrollbarSize     = std::max(7.0f, 9.0f * s_clamped);
}

void RenderAnimatedBackdrop(ImDrawList* dl, ImVec2 pos, ImVec2 size, float time_sec, float intensity) {
    if (!dl || size.x <= 4.0f || size.y <= 4.0f) return;

    // 1. Subtle gradient atmospheric base
    ImU32 top_col = ImGui::GetColorU32(ImVec4(g_theme.bg_root.x * 0.90f, g_theme.bg_root.y * 0.92f, g_theme.bg_root.z * 1.08f, 1.0f));
    ImU32 bot_col = ImGui::GetColorU32(ImVec4(g_theme.bg_root.x * 1.05f, g_theme.bg_root.y * 1.02f, g_theme.bg_root.z * 0.96f, 1.0f));
    dl->AddRectFilledMultiColor(pos, ImVec2(pos.x + size.x, pos.y + size.y), top_col, top_col, bot_col, bot_col);

    // 2. Soft breathing ambient accent orbs
    auto draw_orb = [&](ImVec2 center, float radius, ImVec4 col, float alpha) {
        int layers = 8;
        for (int i = layers; i >= 1; --i) {
            float frac = static_cast<float>(i) / static_cast<float>(layers);
            float a = alpha * (1.0f - frac) * (1.0f - frac) * intensity;
            dl->AddCircleFilled(center, radius * frac, ImGui::GetColorU32(ImVec4(col.x, col.y, col.z, a)), 36);
        }
    };
    ImVec2 orb1(
        pos.x + size.x * (0.28f + 0.06f * std::sin(time_sec * 0.42f)),
        pos.y + size.y * (0.30f + 0.05f * std::cos(time_sec * 0.35f))
    );
    ImVec2 orb2(
        pos.x + size.x * (0.74f + 0.06f * std::cos(time_sec * 0.38f)),
        pos.y + size.y * (0.72f + 0.05f * std::sin(time_sec * 0.45f))
    );
    draw_orb(orb1, std::min(size.x, size.y) * 0.42f, g_theme.accent, 0.14f);
    draw_orb(orb2, std::min(size.x, size.y) * 0.38f, mix_vec4(g_theme.accent, ImVec4(0.55f, 0.35f, 0.98f, 1.0f), 0.5f), 0.11f);

    // 3. Subtle architectural dot grid
    float step = 36.0f;
    ImU32 dot_col = ImGui::GetColorU32(ImVec4(g_theme.accent.x, g_theme.accent.y, g_theme.accent.z, 0.09f * intensity));
    for (float y = pos.y + 18.0f; y < pos.y + size.y; y += step) {
        for (float x = pos.x + 18.0f; x < pos.x + size.x; x += step) {
            dl->AddCircleFilled(ImVec2(x, y), 1.1f, dot_col, 6);
        }
    }

    // 4. Gently drifting floating sparkles
    constexpr int kParticles = 24;
    for (int i = 0; i < kParticles; ++i) {
        float seed = static_cast<float>(i) * 1.6180339f;
        float px = std::fmod(seed * 271.3f + time_sec * (7.0f + (i % 5) * 2.5f), size.x);
        float py = std::fmod(seed * 513.7f - time_sec * (10.0f + (i % 4) * 3.0f), size.y);
        if (px < 0.0f) px += size.x;
        if (py < 0.0f) py += size.y;
        float twinkle = 0.35f + 0.65f * (0.5f + 0.5f * std::sin(time_sec * 2.2f + seed * 4.0f));
        float r = 1.4f + (i % 3) * 0.7f;
        ImU32 pcol = ImGui::GetColorU32(ImVec4(g_theme.accent_hover.x, g_theme.accent_hover.y, g_theme.accent_hover.z, 0.28f * twinkle * intensity));
        dl->AddCircleFilled(ImVec2(pos.x + px, pos.y + py), r, pcol, 10);
    }
}

bool ToggleSwitch(const char* id, bool* v) {
    ImVec2 p = ImGui::GetCursorScreenPos();
    ImDrawList* dl = ImGui::GetWindowDrawList();
    float h = sc(21.0f);
    float w = sc(40.0f);
    float r = h * 0.5f;

    ImGui::InvisibleButton(id, ImVec2(w, h));
    ImGuiID wid = ImGui::GetItemID();
    bool hovered = ImGui::IsItemHovered();
    bool clicked = ImGui::IsItemClicked();
    if (clicked) {
        *v = !(*v);
        g_sfx.play(*v ? SfxKind::ToggleOn : SfxKind::ToggleOff);
    }

    float dt = ImGui::GetIO().DeltaTime;
    float& t = g_toggle_anim[wid];
    if (g_toggle_anim.size() > 512) g_toggle_anim.clear();
    // Initialize immediately on first frame to avoid sliding on first render
    if (t == 0.0f && *v && !clicked && g_was_hovered.find(wid) == g_was_hovered.end()) {
        t = 1.0f;
    }
    t = anim_damp(t, *v ? 1.0f : 0.0f, 16.0f, dt);

    bool& prev_h = g_was_hovered[wid];
    if (hovered && !prev_h) g_sfx.play(SfxKind::Hover);
    prev_h = hovered;

    ImVec4 track_off(0.16f, 0.185f, 0.26f, 1.0f);
    ImVec4 track_col = mix_vec4(track_off, g_theme.accent, t);
    if (hovered) track_col = mix_vec4(track_col, ImVec4(1, 1, 1, 1), 0.10f);

    if (t > 0.05f) {
        dl->AddRect(
            ImVec2(p.x - 1.0f, p.y - 1.0f),
            ImVec2(p.x + w + 1.0f, p.y + h + 1.0f),
            ImGui::GetColorU32(ImVec4(g_theme.accent.x, g_theme.accent.y, g_theme.accent.z, 0.30f * t)),
            r + 1.0f, 0, 1.5f
        );
    }
    dl->AddRectFilled(p, ImVec2(p.x + w, p.y + h), ImGui::GetColorU32(track_col), r);
    float knob_x = (p.x + r) + (w - h) * t;
    float knob_r = r - 2.6f + (hovered ? 0.5f : 0.0f);
    dl->AddCircleFilled(ImVec2(knob_x, p.y + r + 1.0f), knob_r, IM_COL32(0, 0, 0, 65), 20);
    dl->AddCircleFilled(ImVec2(knob_x, p.y + r), knob_r, IM_COL32(255, 255, 255, 255), 20);
    return clicked;
}

void StatusPill(const char* text, ImVec4 color, ImVec4 bg) {
    ImVec2 ts = ImGui::CalcTextSize(text);
    float dot_space = sc(12.0f);
    ImVec2 pad(sc(9.0f), sc(3.5f));
    ImVec2 p = ImGui::GetCursorScreenPos();
    ImVec2 sz(ts.x + pad.x * 2 + dot_space, ts.y + pad.y * 2);
    ImDrawList* dl = ImGui::GetWindowDrawList();
    float rr = sz.y * 0.5f;
    dl->AddRectFilled(p, ImVec2(p.x + sz.x, p.y + sz.y), ImGui::GetColorU32(bg), rr);
    dl->AddRect(p, ImVec2(p.x + sz.x, p.y + sz.y),
                ImGui::GetColorU32(ImVec4(color.x, color.y, color.z, 0.45f)), rr, 0, 1.1f);
    ImVec2 dc(p.x + pad.x + sc(3.5f), p.y + sz.y * 0.5f);
    dl->AddCircleFilled(dc, sc(5.0f), ImGui::GetColorU32(ImVec4(color.x, color.y, color.z, 0.25f)), 14);
    dl->AddCircleFilled(dc, sc(2.8f), ImGui::GetColorU32(color), 14);
    dl->AddText(ImVec2(p.x + pad.x + dot_space, p.y + pad.y), ImGui::GetColorU32(color), text);
    ImGui::Dummy(sz);
}

bool AccentButton(const char* label, ImVec2 size) {
    ImGuiID wid = ImGui::GetID(label);
    float dt = ImGui::GetIO().DeltaTime;
    float& h = g_hover_anim[wid];
    if (g_hover_anim.size() > 1024) g_hover_anim.clear();

    ImVec4 btn_col = mix_vec4(g_theme.accent, g_theme.accent_hover, h);
    ImVec4 txt_col = ImVec4(0.03f, 0.045f, 0.07f, 1.0f);
    // Keep white text on dark/deep accents (red, violet, blue) for readability
    float luma = g_theme.accent.x * 0.299f + g_theme.accent.y * 0.587f + g_theme.accent.z * 0.114f;
    if (luma < 0.52f) txt_col = ImVec4(0.98f, 0.99f, 1.0f, 1.0f);

    ImGui::PushStyleColor(ImGuiCol_Button, btn_col);
    ImGui::PushStyleColor(ImGuiCol_ButtonHovered, g_theme.accent_hover);
    ImGui::PushStyleColor(ImGuiCol_ButtonActive, g_theme.accent_dim);
    ImGui::PushStyleColor(ImGuiCol_Border, ImVec4(1.0f, 1.0f, 1.0f, 0.18f * h));
    ImGui::PushStyleColor(ImGuiCol_Text, txt_col);
    if (g_fonts.semibold) ImGui::PushFont(g_fonts.semibold);
    bool pressed = ImGui::Button(label, size);
    if (g_fonts.semibold) ImGui::PopFont();
    ImGui::PopStyleColor(5);

    bool hovered = ImGui::IsItemHovered();
    h = anim_damp(h, hovered ? 1.0f : 0.0f, 16.0f, dt);

    if (h > 0.04f) {
        ImVec2 rmin = ImGui::GetItemRectMin();
        ImVec2 rmax = ImGui::GetItemRectMax();
        ImGui::GetWindowDrawList()->AddRect(
            ImVec2(rmin.x - 1.5f, rmin.y - 1.5f),
            ImVec2(rmax.x + 1.5f, rmax.y + 1.5f),
            ImGui::GetColorU32(ImVec4(g_theme.accent.x, g_theme.accent.y, g_theme.accent.z, 0.42f * h)),
            ImGui::GetStyle().FrameRounding + 1.5f, 0, 2.0f
        );
    }

    bool& prev_h = g_was_hovered[wid];
    if (hovered && !prev_h) g_sfx.play(SfxKind::Hover);
    prev_h = hovered;
    if (pressed) g_sfx.play(SfxKind::Click);
    return pressed;
}

bool SubtleButton(const char* label, ImVec2 size) {
    ImGuiID wid = ImGui::GetID(label);
    float dt = ImGui::GetIO().DeltaTime;
    float& h = g_hover_anim[wid];

    ImVec4 base(0.112f, 0.132f, 0.188f, 1.0f);
    ImVec4 hov = mix_vec4(ImVec4(0.155f, 0.184f, 0.258f, 1.0f), g_theme.accent, 0.14f);
    ImGui::PushStyleColor(ImGuiCol_Button, mix_vec4(base, hov, h));
    ImGui::PushStyleColor(ImGuiCol_Border, mix_vec4(g_theme.border, g_theme.accent, 0.45f * h));
    bool pressed = ImGui::Button(label, size);
    ImGui::PopStyleColor(2);

    bool hovered = ImGui::IsItemHovered();
    h = anim_damp(h, hovered ? 1.0f : 0.0f, 15.0f, dt);

    bool& prev_h = g_was_hovered[wid];
    if (hovered && !prev_h) g_sfx.play(SfxKind::Hover);
    prev_h = hovered;
    if (pressed) g_sfx.play(SfxKind::Click);
    return pressed;
}

bool BeginCard(const char* id, const char* title, ImVec2 size) {
    ImGui::PushStyleColor(ImGuiCol_ChildBg, g_theme.bg_card);
    ImGui::PushStyleVar(ImGuiStyleVar_WindowPadding, ImVec2(sc(13.0f), sc(11.0f)));
    ImGuiChildFlags cflags = ImGuiChildFlags_Borders | ImGuiChildFlags_AlwaysUseWindowPadding;
    if (size.y == 0.0f) cflags |= ImGuiChildFlags_AutoResizeY;
    bool ok = ImGui::BeginChild(id, size, cflags);
    if (ok && title && title[0]) {
        ImVec2 tp = ImGui::GetCursorScreenPos();
        ImDrawList* dl = ImGui::GetWindowDrawList();
        if (g_fonts.semibold) ImGui::PushFont(g_fonts.semibold);
        float text_h = ImGui::GetTextLineHeight();
        dl->AddRectFilled(
            ImVec2(tp.x, tp.y + 1.5f),
            ImVec2(tp.x + sc(3.5f), tp.y + text_h - 1.5f),
            ImGui::GetColorU32(g_theme.accent),
            2.0f
        );
        ImGui::SetCursorPosX(ImGui::GetCursorPosX() + sc(10.0f));
        ImGui::TextColored(g_theme.text_primary, "%s", title);
        if (g_fonts.semibold) ImGui::PopFont();
        ImGui::Dummy(ImVec2(0, sc(2.0f)));
        ImGui::Separator();
        ImGui::Dummy(ImVec2(0, sc(3.0f)));
    }
    return ok;
}

void EndCard() {
    ImGui::EndChild();
    ImGui::PopStyleVar();
    ImGui::PopStyleColor();
}

void RenderMcChatLine(const std::string& prefix, const ChatLine& cl, ImVec4 fallback_col) {
    if (cl.segments.empty()) {
        ImGui::PushStyleColor(ImGuiCol_Text, fallback_col);
        if (!prefix.empty()) {
            ImGui::TextWrapped("%s%s", prefix.c_str(), cl.message.c_str());
        } else {
            ImGui::TextWrapped("%s", cl.message.c_str());
        }
        ImGui::PopStyleColor();
        return;
    }

    float start_x = ImGui::GetCursorPosX();
    float max_x = start_x + ImGui::GetContentRegionAvail().x;
    bool first_on_line = true;

    auto emit_chunk = [&](const std::string& txt, ImVec4 col) {
        if (txt.empty()) return;
        float w = ImGui::CalcTextSize(txt.c_str()).x;
        if (!first_on_line && ImGui::GetCursorPosX() + w > max_x && ImGui::GetCursorPosX() > start_x + 40.0f) {
            first_on_line = true;
        }
        if (!first_on_line) ImGui::SameLine(0.0f, 0.0f);
        ImGui::PushStyleColor(ImGuiCol_Text, col);
        if (w > (max_x - start_x)) {
            ImGui::PushTextWrapPos(max_x);
            ImGui::TextUnformatted(txt.c_str());
            ImGui::PopTextWrapPos();
            first_on_line = true;
        } else {
            ImGui::TextUnformatted(txt.c_str());
            first_on_line = false;
        }
        ImGui::PopStyleColor();
    };

    if (!prefix.empty()) {
        emit_chunk(prefix, g_theme.text_muted);
    }
    for (const auto& seg : cl.segments) {
        if (seg.text.empty()) continue;
        ImVec4 col = fallback_col;
        float rgb[3] = {};
        if (!seg.color.empty() && parse_hex_rgb(seg.color, rgb)) {
            col = ImVec4(rgb[0], rgb[1], rgb[2], 1.0f);
        }
        emit_chunk(seg.text, col);
    }
}
