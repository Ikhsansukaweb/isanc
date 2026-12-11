// ISANC v3.0 — 100% Standalone Native Desktop App (Linux ELF + Windows PE32+ .exe)
// Zero local IP/port, Zero Node.js runtime — Powered by embedded Rust Bedrock 1.26.60 Core
// + Offline 30-Day Ed25519 HWID Licenser

#include "app_state.h"
#include "imgui.h"
#include "imgui_impl_opengl3.h"
#include "imgui_impl_sdl2.h"
#include "isanc_core.h"
#include "isanc_xorstr.hpp"
#include "net_client.h"
#include "theme.h"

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
#include <chrono>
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
    if (const char* env_d = std::getenv("ISANC_DATA_DIR")) {
        if (env_d[0]) {
            out_project_root = fs::path(env_d).parent_path().string();
            return env_d;
        }
    }
    fs::path exe_dir = get_executable_dir();
    std::error_code ec;
    // Portable mode: check ./data next to executable or parent workspace
    fs::path cur = exe_dir;
    for (int k = 0; k < 4; ++k) {
        if (fs::exists(cur / "data" / "app_config.json", ec) || fs::exists(cur / "data" / "license.dat", ec)) {
            out_project_root = cur.string();
            return (cur / "data").string();
        }
        if (!cur.has_parent_path() || cur == cur.parent_path()) break;
        cur = cur.parent_path();
    }

    // Default user-writable app data folder (safe even if installed to /usr/local/bin or Program Files)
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
    bool show_popup = false;
    double last_check_sec = -10.0;

    void refresh() {
        isanc_license_check(&info);
    }
};

static void render_license_gate(UiState& ui, LicenseUiState& lic) {
    const ImGuiViewport* vp = ImGui::GetMainViewport();
    ImVec2 center(vp->WorkPos.x + vp->WorkSize.x * 0.5f, vp->WorkPos.y + vp->WorkSize.y * 0.5f);
    ImVec2 card_sz(560.0f, 385.0f);
    ImGui::SetCursorPos(ImVec2((vp->WorkSize.x - card_sz.x) * 0.5f, (vp->WorkSize.y - card_sz.y) * 0.5f));

    ImGui::PushStyleColor(ImGuiCol_ChildBg, g_theme.bg_card);
    ImGui::PushStyleColor(ImGuiCol_Border, g_theme.accent);
    ImGui::PushStyleVar(ImGuiStyleVar_ChildRounding, 14.0f);
    ImGui::PushStyleVar(ImGuiStyleVar_WindowPadding, ImVec2(26, 22));
    if (ImGui::BeginChild("##LicenseGateCard", card_sz, ImGuiChildFlags_Borders)) {
        if (ui.art.logo.gl_id != 0) {
            ImVec2 lp = ImGui::GetCursorScreenPos();
            ImDrawList* dl = ImGui::GetWindowDrawList();
            dl->AddImageRounded(
                ImTextureRef(static_cast<ImTextureID>(ui.art.logo.gl_id)),
                lp, ImVec2(lp.x + 42.0f, lp.y + 42.0f),
                ImVec2(0, 0), ImVec2(1, 1),
                IM_COL32(255, 255, 255, 255), 10.0f
            );
            ImGui::Dummy(ImVec2(42.0f, 42.0f));
            ImGui::SameLine(0, 14);
        }
        ImGui::BeginGroup();
        if (g_fonts.title) ImGui::PushFont(g_fonts.title);
        std::string title = ISANC_XORSTR("ISANC v3.0 — Offline Activation");
        ImGui::TextColored(g_theme.accent, "%s", title.c_str());
        if (g_fonts.title) ImGui::PopFont();
        std::string sub = ISANC_XORSTR("Lisensi Offline 30 Hari • Hardware-Locked Ed25519");
        ImGui::TextColored(g_theme.text_muted, "%s", sub.c_str());
        ImGui::EndGroup();

        ImGui::Spacing();
        ImGui::Separator();
        ImGui::Spacing();

        ImGui::TextColored(g_theme.text_muted, "Hardware ID (Kirim ke admin untuk generate key 30 hari):");
        ImGui::SetNextItemWidth(-122.0f);
        ImGui::InputText("##hwid_ro", lic.info.hwid, sizeof(lic.info.hwid), ImGuiInputTextFlags_ReadOnly);
        ImGui::SameLine(0, 8);
        if (SubtleButton("Copy HWID", ImVec2(114.0f, 28.0f))) {
            ImGui::SetClipboardText(lic.info.hwid);
            ui.show_toast("HWID berhasil disalin!");
        }

        ImGui::Spacing();
        ImGui::TextColored(g_theme.text_muted, "Masukkan License Key (ISANC.<payload>.<signature>):");
        ImGui::InputTextMultiline("##lic_key", lic.token_buf, sizeof(lic.token_buf), ImVec2(-1, 86.0f));

        ImGui::Spacing();
        if (lic.feedback_msg[0]) {
            ImGui::TextColored(lic.feedback_is_err ? g_theme.danger : g_theme.online, "%s", lic.feedback_msg);
        } else if (lic.info.status_msg[0]) {
            ImGui::TextColored(g_theme.warning, "%s", lic.info.status_msg);
        }

        ImGui::Spacing();
        std::string btn_lbl = ISANC_XORSTR("Aktivasi Lisensi (30 Hari)");
        if (AccentButton(btn_lbl.c_str(), ImVec2(-1, 36.0f))) {
            char err[256] = {};
            if (isanc_license_activate(lic.token_buf, err, sizeof(err)) == 1) {
                lic.feedback_is_err = false;
                std::snprintf(lic.feedback_msg, sizeof(lic.feedback_msg), "%s", err[0] ? err : "Lisensi aktif!");
                lic.refresh();
                ui.show_toast("Lisensi ISANC v3.0 berhasil diaktivasi!");
            } else {
                lic.feedback_is_err = true;
                std::snprintf(lic.feedback_msg, sizeof(lic.feedback_msg), "%s", err[0] ? err : "Key tidak valid");
            }
        }
    }
    ImGui::EndChild();
    ImGui::PopStyleVar(2);
    ImGui::PopStyleColor(2);
}

static void render_top_navbar(UiState& ui, const BackendSnapshot& snap, LicenseUiState& lic) {
    ImGui::PushStyleColor(ImGuiCol_ChildBg, g_theme.bg_nav);
    ImGui::PushStyleVar(ImGuiStyleVar_WindowPadding, ImVec2(14, 0));
    if (ImGui::BeginChild("TopNavBar", ImVec2(-1, 54), ImGuiChildFlags_Borders)) {
        ImDrawList* dl = ImGui::GetWindowDrawList();
        float cur_x = 14.0f;

        if (ui.art.logo.gl_id != 0) {
            ImGui::SetCursorPos(ImVec2(cur_x, 10.0f));
            ImVec2 lp = ImGui::GetCursorScreenPos();
            ImVec2 lp_max(lp.x + 34.0f, lp.y + 34.0f);
            dl->AddImageRounded(
                ImTextureRef(static_cast<ImTextureID>(ui.art.logo.gl_id)),
                lp, lp_max, ImVec2(0, 0), ImVec2(1, 1),
                IM_COL32(255, 255, 255, 255), 9.0f
            );
            dl->AddRect(lp, lp_max, ImGui::GetColorU32(g_theme.accent), 9.0f, 0, 1.5f);
            ImGui::Dummy(ImVec2(34.0f, 34.0f));
            cur_x += 42.0f;
        }

        ImGui::SetCursorPos(ImVec2(cur_x, 15.0f));
        if (g_fonts.title) ImGui::PushFont(g_fonts.title);
        ImVec2 tsz = ImGui::CalcTextSize("isanc");
        ImGui::TextColored(g_theme.accent, "isanc");
        if (g_fonts.title) ImGui::PopFont();
        cur_x += tsz.x + 22.0f;

        struct NavItem { const char* label; int id; };
        const NavItem navs[] = {
            { FA_ROBOT "  Bots", 0 },
            { FA_LIST "  List", 1 },
            { FA_CODE "  Executor", 2 },
            { FA_GLOBE "  Proxy", 3 },
            { FA_COINS "  Economy", 4 },
            { FA_WRENCH "  Tools", 5 },
        };

        for (size_t ni = 0; ni < 6; ++ni) {
            const auto& n = navs[ni];
            bool active = (ui.active_top_page == n.id);
            ImGui::SetCursorPos(ImVec2(cur_x, 11.0f));
            ImGui::PushStyleColor(ImGuiCol_Button, active ? g_theme.accent_dim : ImVec4(0, 0, 0, 0));
            ImGui::PushStyleColor(ImGuiCol_ButtonHovered, ImVec4(g_theme.accent.x, g_theme.accent.y, g_theme.accent.z, 0.22f));
            ImGui::PushStyleColor(ImGuiCol_ButtonActive, ImVec4(g_theme.accent.x, g_theme.accent.y, g_theme.accent.z, 0.32f));
            ImGui::PushStyleColor(ImGuiCol_Border, active ? g_theme.accent : ImVec4(0, 0, 0, 0));
            ImGui::PushStyleColor(ImGuiCol_Text, active ? g_theme.text_primary : g_theme.text_muted);
            ImGui::PushStyleVar(ImGuiStyleVar_FrameRounding, 9.0f);
            ImGui::PushStyleVar(ImGuiStyleVar_FramePadding, ImVec2(12, 6));

            if (g_fonts.semibold) ImGui::PushFont(g_fonts.semibold);
            float bw = ImGui::CalcTextSize(n.label).x + 24.0f;
            if (ImGui::Button(n.label, ImVec2(bw, 32.0f))) ui.active_top_page = n.id;
            if (g_fonts.semibold) ImGui::PopFont();

            ImGui::PopStyleVar(2);
            ImGui::PopStyleColor(5);
            cur_x += bw + 6.0f;
        }

        // Right-side Quick Theme Swatches + Native Core / License Badge + Settings
        float win_w = ImGui::GetWindowWidth();
        const ThemePresetInfo* presets = get_theme_presets();
        float settings_w = 108.0f;
        char lic_badge[64];
        if (lic.info.valid) {
            std::snprintf(lic_badge, sizeof(lic_badge), "Native • %dd", lic.info.days_left);
        } else {
            std::snprintf(lic_badge, sizeof(lic_badge), "Unlicensed");
        }
        float badge_w = ImGui::CalcTextSize(lic_badge).x + 22.0f;
        float set_x = win_w - settings_w - 14.0f;
        float dmn_x = set_x - badge_w - 12.0f;
        float sw_step = 22.0f;
        float sw_total_w = (kBuiltinThemeCount + 1) * sw_step - 4.0f;
        float sw_start_x = dmn_x - sw_total_w - 14.0f;

        if (sw_start_x > cur_x + 8.0f) {
            for (int k = 0; k < kBuiltinThemeCount + 1; ++k) {
                ImVec4 sw_col = (k < kBuiltinThemeCount)
                    ? presets[k].color
                    : ImVec4(ui.custom_accent_rgb[0], ui.custom_accent_rgb[1], ui.custom_accent_rgb[2], 1.0f);
                bool sel = (ui.app_cfg_edit.themePreset == k);
                ImGui::SetCursorPos(ImVec2(sw_start_x + k * sw_step, 18.0f));
                ImVec2 sp = ImGui::GetCursorScreenPos();
                char sid[32];
                std::snprintf(sid, sizeof(sid), "##tsw%d", k);
                if (ImGui::InvisibleButton(sid, ImVec2(18, 18))) {
                    if (k < kBuiltinThemeCount) {
                        ui.app_cfg_edit.themePreset = k;
                        apply_lucifer_theme(k, ui.app_cfg_edit.rounding, ui.custom_accent_rgb);
                        push_app_config_save(ui);
                    } else {
                        ImGui::OpenPopup("ThemeQuickPopup");
                    }
                }
                ImVec2 c(sp.x + 9.0f, sp.y + 9.0f);
                if (k == kCustomThemeId) {
                    const ImU32 hues[6] = {
                        IM_COL32(239, 68, 68, 255), IM_COL32(245, 158, 11, 255), IM_COL32(16, 185, 129, 255),
                        IM_COL32(6, 182, 212, 255), IM_COL32(139, 92, 246, 255), IM_COL32(236, 72, 153, 255)
                    };
                    for (int h = 0; h < 6; ++h) {
                        float a0 = (h / 6.0f) * 6.2831853f;
                        float a1 = ((h + 1) / 6.0f) * 6.2831853f;
                        dl->PathArcTo(c, 6.8f, a0, a1, 6);
                        dl->PathStroke(hues[h], 0, 2.4f);
                    }
                    dl->AddCircleFilled(c, 3.6f, ImGui::GetColorU32(sw_col), 16);
                } else {
                    dl->AddCircleFilled(c, 7.2f, ImGui::GetColorU32(sw_col), 24);
                    dl->AddCircle(c, 7.2f, IM_COL32(12, 15, 22, 180), 24, 1.0f);
                }
                if (sel || ImGui::IsItemHovered()) {
                    dl->AddCircle(c, 9.2f, IM_COL32(255, 255, 255, sel ? 245 : 145), 24, sel ? 1.8f : 1.2f);
                }
                if (ImGui::IsItemHovered()) {
                    ImGui::SetTooltip("Tema: %s", presets[k].name);
                }
            }
        }

        if (ImGui::BeginPopup("ThemeQuickPopup")) {
            if (g_fonts.semibold) ImGui::PushFont(g_fonts.semibold);
            ImGui::TextColored(g_theme.accent, "Pilih Warna Tema");
            if (g_fonts.semibold) ImGui::PopFont();
            ImGui::Separator();
            if (ImGui::ColorEdit3("Custom Color", ui.custom_accent_rgb, ImGuiColorEditFlags_NoInputs)) {
                ui.app_cfg_edit.themePreset = kCustomThemeId;
                ui.app_cfg_edit.customAccent = format_rgb_hex(ui.custom_accent_rgb);
                apply_lucifer_theme(kCustomThemeId, ui.app_cfg_edit.rounding, ui.custom_accent_rgb);
                push_app_config_save(ui);
            }
            if (ImGui::SliderFloat("Bulat Sudut", &ui.app_cfg_edit.rounding, 0.0f, 16.0f, "%.0f px")) {
                apply_lucifer_theme(ui.app_cfg_edit.themePreset, ui.app_cfg_edit.rounding, ui.custom_accent_rgb);
                push_app_config_save(ui);
            }
            ImGui::EndPopup();
        }

        ImGui::SetCursorPos(ImVec2(dmn_x, 14.0f));
        if (lic.info.valid && snap.backendOnline) {
            StatusPill(lic_badge, g_theme.online, ImVec4(0.08f, 0.22f, 0.16f, 1.0f));
        } else {
            StatusPill(lic_badge, g_theme.danger, ImVec4(0.26f, 0.10f, 0.12f, 1.0f));
        }
        if (ImGui::IsItemClicked()) {
            ImGui::OpenPopup("LicenseInfoPopup");
        }
        if (ImGui::IsItemHovered()) {
            ImGui::SetTooltip("Klik untuk detail Lisensi Offline 30 Hari");
        }

        if (ImGui::BeginPopup("LicenseInfoPopup")) {
            ImGui::TextColored(g_theme.accent, "ISANC v3.0 Offline License");
            ImGui::Separator();
            ImGui::Text("Key ID: %s", lic.info.key_id[0] ? lic.info.key_id : "-");
            ImGui::Text("HWID:   %s", lic.info.hwid);
            ImGui::Text("Sisa:   %d hari", lic.info.days_left);
            ImGui::Text("Status: %s", lic.info.status_msg);
            ImGui::Spacing();
            if (SubtleButton("Copy HWID", ImVec2(110, 26))) {
                ImGui::SetClipboardText(lic.info.hwid);
                ui.show_toast("HWID disalin!");
            }
            ImGui::SameLine(0, 8);
            if (SubtleButton("Ganti Key", ImVec2(110, 26))) {
                isanc_license_clear();
                lic.refresh();
                ImGui::CloseCurrentPopup();
            }
            ImGui::EndPopup();
        }

        ImGui::SetCursorPos(ImVec2(set_x, 11.0f));
        bool set_act = (ui.active_top_page == 6);
        ImGui::PushStyleColor(ImGuiCol_Button, set_act ? g_theme.accent_dim : ImVec4(0, 0, 0, 0));
        ImGui::PushStyleColor(ImGuiCol_ButtonHovered, ImVec4(g_theme.accent.x, g_theme.accent.y, g_theme.accent.z, 0.22f));
        ImGui::PushStyleColor(ImGuiCol_Border, set_act ? g_theme.accent : ImVec4(0, 0, 0, 0));
        ImGui::PushStyleColor(ImGuiCol_Text, set_act ? g_theme.text_primary : g_theme.text_muted);
        ImGui::PushStyleVar(ImGuiStyleVar_FrameRounding, 9.0f);
        if (g_fonts.semibold) ImGui::PushFont(g_fonts.semibold);
        if (ImGui::Button(FA_GEAR "  Settings", ImVec2(settings_w, 32.0f))) ui.active_top_page = 6;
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
            if (ImGui::BeginChild("##msa_bar", ImVec2(-1, 42), ImGuiChildFlags_Borders)) {
                ImGui::AlignTextToFramePadding();
                ImGui::TextColored(g_theme.warning, "[Login Microsoft: %s] Kode: %s  (%s)",
                                   b.username.c_str(), b.msaCode.c_str(),
                                   b.msaUrl.empty() ? "https://microsoft.com/link" : b.msaUrl.c_str());
                ImGui::SameLine(ImGui::GetContentRegionAvail().x - 190.0f);
                if (AccentButton("Copy Kode", ImVec2(92, 24))) {
                    ImGui::SetClipboardText(b.msaCode.c_str());
                    ui.show_toast("Kode login disalin!");
                }
                ImGui::SameLine(0, 6);
                if (SubtleButton("Tutup", ImVec2(64, 24))) {
                    ui.dismissed_msa_code = b.msaCode;
                }
            }
            ImGui::EndChild();
            ImGui::PopStyleColor(2);
            break;
        }
    }
}

static void render_toast_overlay(UiState& ui, float dt) {
    if (ui.toast_timer <= 0.0f || !ui.toast_msg[0]) return;
    ui.toast_timer -= dt;
    const ImGuiViewport* vp = ImGui::GetMainViewport();
    ImVec2 ts = ImGui::CalcTextSize(ui.toast_msg);
    ImVec2 pos(vp->WorkPos.x + vp->WorkSize.x - ts.x - 44.0f, vp->WorkPos.y + vp->WorkSize.y - 52.0f);
    ImGui::SetNextWindowPos(pos);
    ImGui::SetNextWindowBgAlpha(0.95f);
    ImGui::PushStyleVar(ImGuiStyleVar_WindowRounding, 8.0f);
    ImGui::PushStyleColor(ImGuiCol_Border, g_theme.accent);
    if (ImGui::Begin("##toast", nullptr,
                     ImGuiWindowFlags_NoDecoration | ImGuiWindowFlags_AlwaysAutoResize |
                     ImGuiWindowFlags_NoSavedSettings | ImGuiWindowFlags_NoFocusOnAppearing |
                     ImGuiWindowFlags_NoNav | ImGuiWindowFlags_NoInputs)) {
        ImGui::TextColored(g_theme.text_primary, "%s", ui.toast_msg);
    }
    ImGui::End();
    ImGui::PopStyleColor();
    ImGui::PopStyleVar();
}

int main(int argc, char** argv) {
    UiState ui;
    std::string data_dir = detect_data_dir(argc, argv, ui.project_root);
    ui.asset_dir = ui.project_root + "/native-ui/assets";

    // CLI utilities (works headless on Linux & Wine without needing X11/OpenGL!)
    for (int i = 1; i < argc; ++i) {
        if (std::strcmp(argv[i], "--check") == 0) {
            isanc_core_init(data_dir.c_str());
            IsancLicenseInfo info{};
            isanc_license_check(&info);
            std::cout << "ISANC v3.0 Standalone Native Core OK (zero-port, zero-node)\n"
                      << "  data_dir : " << data_dir << "\n"
                      << "  hwid     : " << info.hwid << "\n"
                      << "  licensed : " << (info.valid ? "YES" : "NO")
                      << " (" << info.days_left << "d) - " << info.status_msg << "\n";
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

    if (SDL_Init(SDL_INIT_VIDEO | SDL_INIT_TIMER) != 0) {
        std::cerr << "[ISANC] SDL_Init error: " << SDL_GetError() << "\n";
        g_backend.stop();
        return 1;
    }

    const char* glsl_version = "#version 130";
    SDL_GL_SetAttribute(SDL_GL_CONTEXT_FLAGS, 0);
    SDL_GL_SetAttribute(SDL_GL_CONTEXT_PROFILE_MASK, SDL_GL_CONTEXT_PROFILE_CORE);
    SDL_GL_SetAttribute(SDL_GL_CONTEXT_MAJOR_VERSION, 3);
    SDL_GL_SetAttribute(SDL_GL_CONTEXT_MINOR_VERSION, 0);
    SDL_GL_SetAttribute(SDL_GL_DOUBLEBUFFER, 1);
    SDL_GL_SetAttribute(SDL_GL_DEPTH_SIZE, 24);
    SDL_GL_SetAttribute(SDL_GL_STENCIL_SIZE, 8);

    std::string win_title = ISANC_XORSTR("isanc v3.0");
    SDL_Window* window = SDL_CreateWindow(
        win_title.c_str(),
        SDL_WINDOWPOS_CENTERED,
        SDL_WINDOWPOS_CENTERED,
        1280,
        760,
        SDL_WINDOW_OPENGL | SDL_WINDOW_RESIZABLE | SDL_WINDOW_ALLOW_HIGHDPI
    );
    if (!window) {
        std::cerr << "[ISANC] SDL_CreateWindow error: " << SDL_GetError() << "\n";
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
    ImGui_ImplOpenGL3_Init(glsl_version);
    ui.art.load(ui.asset_dir, ui.project_root);

    bool running = true;
    bool initial_theme_applied = false;
    auto prev_frame = std::chrono::steady_clock::now();
    auto app_start = prev_frame;

    while (running) {
        auto frame_start = std::chrono::steady_clock::now();
        float dt = std::chrono::duration<float>(frame_start - prev_frame).count();
        prev_frame = frame_start;
        double now_sec = std::chrono::duration<double>(frame_start - app_start).count();

        // Periodically re-check offline 30-day license (enforces expiry & anti-rollback live)
        if (now_sec - lic.last_check_sec >= 15.0) {
            lic.last_check_sec = now_sec;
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
            apply_lucifer_theme(snap.appConfig.themePreset, snap.appConfig.rounding, ui.custom_accent_rgb);
            initial_theme_applied = true;
        }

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

        if (!lic.info.valid) {
            render_license_gate(ui, lic);
        } else {
            render_top_navbar(ui, snap, lic);

            ImGui::PushStyleVar(ImGuiStyleVar_WindowPadding, ImVec2(8, 8));
            ImGui::PushStyleColor(ImGuiCol_ChildBg, g_theme.bg_root);
            if (ImGui::BeginChild("PageHost", ImGui::GetContentRegionAvail(), 0)) {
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
            ImGui::PopStyleVar();

            render_add_bot_modal(ui, snap);
        }
        render_toast_overlay(ui, dt);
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
    SDL_Quit();

    g_backend.stop();
    return 0;
}
