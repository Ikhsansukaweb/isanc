#pragma once

#include "imgui.h"
#include <string>

// TrueType NerdFont / FontAwesome Solid UTF-8 codepoints (verified against icons-nf.ttf)
#define FA_ROBOT        "\xef\x86\xb2"
#define FA_LIST         "\xef\x80\xba"
#define FA_CODE         "\xef\x84\xa1"
#define FA_SHIELD       "\xef\x84\xb2"
#define FA_DATABASE     "\xef\x87\x80"
#define FA_WRENCH       "\xef\x82\xad"
#define FA_GEAR         "\xef\x80\x93"
#define FA_PLUS         "\xef\x81\xa7"
#define FA_PLAY         "\xef\x81\x8b"
#define FA_STOP         "\xef\x81\x8d"
#define FA_PAUSE        "\xef\x81\x8c"
#define FA_TRASH        "\xef\x87\xb8"
#define FA_GLOBE        "\xef\x82\xac"
#define FA_BOX          "\xef\x91\xa6"
#define FA_USERS        "\xef\x83\x80"
#define FA_BOLT         "\xef\x83\xa7"
#define FA_ROTATE       "\xef\x8b\xb1"
#define FA_TERMINAL     "\xef\x84\xa0"
#define FA_GEM          "\xef\x88\x99"
#define FA_SEARCH       "\xef\x80\x82"
#define FA_HOME         "\xef\x80\x95"
#define FA_CHECK        "\xef\x80\x8c"
#define FA_XMARK        "\xef\x80\x8d"
#define FA_PLUG         "\xef\x87\xa6"
#define FA_COINS        "\xef\x94\x9e"
#define FA_EYE          "\xef\x81\xae"
#define FA_LAYER        "\xef\x97\xbd"
#define FA_KEY          "\xef\x82\x84"
#define FA_LOCK         "\xef\x80\xa3"
#define FA_UNLOCK       "\xef\x82\x9c"
#define FA_COPY         "\xef\x83\x85"
#define FA_VOLUME_ON    "\xef\x80\xa8"
#define FA_VOLUME_OFF   "\xef\x80\xa6"

struct ThemeColors {
    ImVec4 bg_root;
    ImVec4 bg_nav;
    ImVec4 bg_sidebar;
    ImVec4 bg_card;
    ImVec4 bg_input;
    ImVec4 border;
    ImVec4 accent;
    ImVec4 accent_hover;
    ImVec4 accent_dim;
    ImVec4 text_primary;
    ImVec4 text_muted;
    ImVec4 online;
    ImVec4 warning;
    ImVec4 danger;
};

struct FontPack {
    ImFont* regular = nullptr;
    ImFont* semibold = nullptr;
    ImFont* title = nullptr;
    ImFont* mono = nullptr;
};

struct ThemePresetInfo {
    const char* name;
    ImVec4 color;
};

constexpr int kBuiltinThemeCount = 7;
constexpr int kCustomThemeId = 7;

extern ThemeColors g_theme;
extern FontPack g_fonts;
extern float g_ui_scale;
inline float sc(float px) { return px * g_ui_scale; }

const ThemePresetInfo* get_theme_presets();
bool parse_hex_rgb(const std::string& hex, float out_rgb[3]);
std::string format_rgb_hex(const float rgb[3]);

// Smooth animation helpers
float ease_out_cubic(float t);
float ease_out_back(float t);
float anim_damp(float current, float target, float speed, float dt);

void load_isanc_fonts(const std::string& asset_dir, float ui_scale = 1.0f);
void apply_lucifer_theme(int preset, float rounding = 11.0f, const float* custom_rgb = nullptr);
void apply_responsive_scale(float scale, float rounding = 11.0f);
void RenderAnimatedBackdrop(ImDrawList* dl, ImVec2 pos, ImVec2 size, float time_sec, float intensity = 1.0f);

struct ChatLine;

bool ToggleSwitch(const char* id, bool* v);
void StatusPill(const char* text, ImVec4 color, ImVec4 bg);
bool AccentButton(const char* label, ImVec2 size = ImVec2(0, 0));
bool SubtleButton(const char* label, ImVec2 size = ImVec2(0, 0));
bool BeginCard(const char* id, const char* title, ImVec2 size = ImVec2(0, 0));
void EndCard();
void RenderMcChatLine(const std::string& prefix, const ChatLine& cl, ImVec4 fallback_col);
