#include "theme.h"
#include "app_state.h"
#include "imgui_internal.h"
#include "isanc_core.h"
#include <algorithm>
#include <cctype>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <fstream>

ThemeColors g_theme;
FontPack g_fonts;

static const ThemePresetInfo kThemePresets[kBuiltinThemeCount + 1] = {
    { "Crimson Red",    ImVec4(0.898f, 0.282f, 0.302f, 1.0f) }, // 0
    { "Ocean Cyan",     ImVec4(0.024f, 0.714f, 0.831f, 1.0f) }, // 1 (Default)
    { "Bubblegum Pink", ImVec4(0.925f, 0.282f, 0.600f, 1.0f) }, // 2
    { "Emerald Mint",   ImVec4(0.063f, 0.725f, 0.506f, 1.0f) }, // 3
    { "Royal Violet",   ImVec4(0.545f, 0.361f, 0.965f, 1.0f) }, // 4
    { "Sunset Gold",    ImVec4(0.961f, 0.620f, 0.043f, 1.0f) }, // 5
    { "Electric Blue",  ImVec4(0.231f, 0.510f, 0.965f, 1.0f) }, // 6
    { "Custom Color",   ImVec4(0.024f, 0.714f, 0.831f, 1.0f) }, // 7
};

const ThemePresetInfo* get_theme_presets() {
    return kThemePresets;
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
    // 1) Try embedded assets inside native binary first (100% standalone!)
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
    // 2) Fallback to external disk folder if present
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
    float title_sz = 20.5f * ui_scale;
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

    g_fonts.regular = add_embedded_or_file_font(io, fonts, {"VarelaRound-Regular.ttf", "Baloo2.ttf", "Inter-Regular.ttf"}, base_sz);
    if (!g_fonts.regular) g_fonts.regular = io.Fonts->AddFontDefault();
    merge_fa(base_sz);

    g_fonts.semibold = add_embedded_or_file_font(io, fonts, {"BubblegumSans.ttf", "Sniglet-ExtraBold.ttf", "Inter-SemiBold.ttf"}, semi_sz);
    if (g_fonts.semibold) {
        merge_fa(semi_sz);
    } else {
        g_fonts.semibold = g_fonts.regular;
    }

    g_fonts.title = add_embedded_or_file_font(io, fonts, {"LilitaOne-Regular.ttf", "Sniglet-ExtraBold.ttf", "BubblegumSans.ttf", "Inter-SemiBold.ttf"}, title_sz);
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
    return ImVec4(a.x + (b.x - a.x) * t, a.y + (b.y - a.y) * t, a.z + (b.z - a.z) * t, 1.0f);
}

void apply_lucifer_theme(int preset, float rounding, const float* custom_rgb) {
    // Determine primary accent first so surfaces get a gentle atmospheric tint
    ImVec4 acc = kThemePresets[1].color; // Ocean Cyan default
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
    g_theme.accent_hover = mix_vec4(acc, ImVec4(1.0f, 1.0f, 1.0f, 1.0f), 0.25f);
    g_theme.accent_dim   = mix_vec4(ImVec4(0.06f, 0.07f, 0.10f, 1.0f), acc, 0.26f);

    // Rich dark game-UI surfaces with subtle accent harmony
    ImVec4 base_root(0.051f, 0.055f, 0.075f, 1.0f);
    ImVec4 base_card(0.086f, 0.098f, 0.135f, 1.0f);
    g_theme.bg_root      = mix_vec4(base_root, acc, 0.025f); // Deep obsidian tinted
    g_theme.bg_nav       = mix_vec4(ImVec4(0.075f, 0.082f, 0.110f, 1.0f), acc, 0.045f);
    g_theme.bg_sidebar   = mix_vec4(ImVec4(0.067f, 0.075f, 0.102f, 1.0f), acc, 0.035f);
    g_theme.bg_card      = mix_vec4(base_card, acc, 0.040f);
    g_theme.bg_input     = ImVec4(0.043f, 0.047f, 0.065f, 1.0f);
    g_theme.border       = mix_vec4(ImVec4(0.145f, 0.168f, 0.232f, 1.0f), acc, 0.14f);
    g_theme.text_primary = ImVec4(0.953f, 0.968f, 0.985f, 1.0f);
    g_theme.text_muted   = ImVec4(0.580f, 0.635f, 0.725f, 1.0f);
    g_theme.online       = ImVec4(0.063f, 0.785f, 0.545f, 1.0f);
    g_theme.warning      = ImVec4(0.980f, 0.660f, 0.080f, 1.0f);
    g_theme.danger       = ImVec4(0.950f, 0.280f, 0.300f, 1.0f);

    ImGuiStyle& s = ImGui::GetStyle();
    s.WindowRounding    = 0.0f;
    s.ChildRounding     = rounding;
    s.FrameRounding     = std::max(5.0f, rounding * 0.85f);
    s.PopupRounding     = rounding + 2.0f;
    s.ScrollbarRounding = 8.0f;
    s.GrabRounding      = std::max(5.0f, rounding * 0.75f);
    s.TabRounding       = rounding * 0.75f;
    s.WindowPadding     = ImVec2(10, 10);
    s.FramePadding      = ImVec2(8, 5);
    s.ItemSpacing       = ImVec2(8, 7);
    s.ScrollbarSize     = 10.0f;
    s.WindowBorderSize  = 0.0f;
    s.ChildBorderSize   = 1.0f;
    s.FrameBorderSize   = 1.0f;

    ImVec4* c = s.Colors;
    c[ImGuiCol_Text]                 = g_theme.text_primary;
    c[ImGuiCol_TextDisabled]         = g_theme.text_muted;
    c[ImGuiCol_WindowBg]             = g_theme.bg_root;
    c[ImGuiCol_ChildBg]              = g_theme.bg_card;
    c[ImGuiCol_PopupBg]              = ImVec4(0.086f, 0.098f, 0.137f, 0.98f);
    c[ImGuiCol_Border]               = g_theme.border;
    c[ImGuiCol_BorderShadow]         = ImVec4(0, 0, 0, 0);
    c[ImGuiCol_FrameBg]              = g_theme.bg_input;
    c[ImGuiCol_FrameBgHovered]       = ImVec4(0.09f, 0.105f, 0.145f, 1.0f);
    c[ImGuiCol_FrameBgActive]        = ImVec4(0.11f, 0.13f, 0.18f, 1.0f);
    c[ImGuiCol_TitleBg]              = g_theme.bg_nav;
    c[ImGuiCol_TitleBgActive]        = g_theme.bg_nav;
    c[ImGuiCol_MenuBarBg]            = g_theme.bg_nav;
    c[ImGuiCol_ScrollbarBg]          = ImVec4(0.05f, 0.055f, 0.07f, 0.5f);
    c[ImGuiCol_ScrollbarGrab]        = ImVec4(0.20f, 0.23f, 0.31f, 1.0f);
    c[ImGuiCol_ScrollbarGrabHovered] = ImVec4(0.28f, 0.32f, 0.42f, 1.0f);
    c[ImGuiCol_ScrollbarGrabActive]  = g_theme.accent;
    c[ImGuiCol_CheckMark]            = g_theme.accent;
    c[ImGuiCol_SliderGrab]           = g_theme.accent;
    c[ImGuiCol_SliderGrabActive]     = g_theme.accent_hover;
    c[ImGuiCol_Button]               = ImVec4(0.125f, 0.145f, 0.200f, 1.0f);
    c[ImGuiCol_ButtonHovered]        = ImVec4(0.165f, 0.192f, 0.263f, 1.0f);
    c[ImGuiCol_ButtonActive]         = g_theme.accent_dim;
    c[ImGuiCol_Header]               = g_theme.accent_dim;
    c[ImGuiCol_HeaderHovered]        = ImVec4(g_theme.accent.x, g_theme.accent.y, g_theme.accent.z, 0.30f);
    c[ImGuiCol_HeaderActive]         = ImVec4(g_theme.accent.x, g_theme.accent.y, g_theme.accent.z, 0.48f);
    c[ImGuiCol_Separator]            = g_theme.border;
    c[ImGuiCol_Tab]                  = ImVec4(0, 0, 0, 0);
    c[ImGuiCol_TabHovered]           = ImVec4(0.12f, 0.14f, 0.19f, 1.0f);
    c[ImGuiCol_TabSelected]          = g_theme.accent_dim;
    c[ImGuiCol_TabSelectedOverline]  = g_theme.accent;
    c[ImGuiCol_TableHeaderBg]        = ImVec4(0.095f, 0.110f, 0.150f, 1.0f);
    c[ImGuiCol_TableBorderStrong]    = g_theme.border;
    c[ImGuiCol_TableBorderLight]     = ImVec4(0.11f, 0.125f, 0.17f, 0.7f);
    c[ImGuiCol_TableRowBg]           = ImVec4(0, 0, 0, 0);
    c[ImGuiCol_TableRowBgAlt]        = ImVec4(1, 1, 1, 0.02f);
}

bool ToggleSwitch(const char* id, bool* v) {
    ImVec2 p = ImGui::GetCursorScreenPos();
    ImDrawList* dl = ImGui::GetWindowDrawList();
    float h = 20.0f;
    float w = 38.0f;
    float r = h * 0.5f;

    ImGui::InvisibleButton(id, ImVec2(w, h));
    bool clicked = ImGui::IsItemClicked();
    if (clicked) *v = !(*v);

    ImU32 bg = *v
        ? ImGui::GetColorU32(g_theme.accent)
        : ImGui::GetColorU32(ImVec4(0.18f, 0.20f, 0.27f, 1.0f));
    dl->AddRectFilled(p, ImVec2(p.x + w, p.y + h), bg, r);
    float knob_x = *v ? (p.x + w - r) : (p.x + r);
    dl->AddCircleFilled(ImVec2(knob_x, p.y + r), r - 2.5f, IM_COL32(255, 255, 255, 255));
    return clicked;
}

void StatusPill(const char* text, ImVec4 color, ImVec4 bg) {
    ImVec2 ts = ImGui::CalcTextSize(text);
    ImVec2 pad(9.0f, 3.5f);
    ImVec2 p = ImGui::GetCursorScreenPos();
    ImVec2 sz(ts.x + pad.x * 2, ts.y + pad.y * 2);
    ImDrawList* dl = ImGui::GetWindowDrawList();
    dl->AddRectFilled(p, ImVec2(p.x + sz.x, p.y + sz.y), ImGui::GetColorU32(bg), 5.0f);
    dl->AddRect(p, ImVec2(p.x + sz.x, p.y + sz.y),
                ImGui::GetColorU32(ImVec4(color.x, color.y, color.z, 0.45f)), 5.0f);
    dl->AddText(ImVec2(p.x + pad.x, p.y + pad.y), ImGui::GetColorU32(color), text);
    ImGui::Dummy(sz);
}

bool AccentButton(const char* label, ImVec2 size) {
    ImGui::PushStyleColor(ImGuiCol_Button, g_theme.accent);
    ImGui::PushStyleColor(ImGuiCol_ButtonHovered, g_theme.accent_hover);
    ImGui::PushStyleColor(ImGuiCol_ButtonActive, g_theme.accent_dim);
    ImGui::PushStyleColor(ImGuiCol_Border, ImVec4(0, 0, 0, 0));
    if (g_fonts.semibold) ImGui::PushFont(g_fonts.semibold);
    bool pressed = ImGui::Button(label, size);
    if (g_fonts.semibold) ImGui::PopFont();
    ImGui::PopStyleColor(4);
    return pressed;
}

bool SubtleButton(const char* label, ImVec2 size) {
    return ImGui::Button(label, size);
}

bool BeginCard(const char* id, const char* title, ImVec2 size) {
    ImGui::PushStyleColor(ImGuiCol_ChildBg, g_theme.bg_card);
    ImGui::PushStyleVar(ImGuiStyleVar_WindowPadding, ImVec2(14, 12));
    ImGuiChildFlags cflags = ImGuiChildFlags_Borders;
    if (size.y == 0.0f) cflags |= ImGuiChildFlags_AutoResizeY;
    bool ok = ImGui::BeginChild(id, size, cflags);
    if (ok && title && title[0]) {
        if (g_fonts.semibold) ImGui::PushFont(g_fonts.semibold);
        ImGui::TextColored(g_theme.text_primary, "%s", title);
        if (g_fonts.semibold) ImGui::PopFont();
        ImGui::Separator();
        ImGui::Spacing();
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
