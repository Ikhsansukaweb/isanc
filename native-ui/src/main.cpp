// ISANC v2.0 — Pure Native Linux Desktop UI (Lucifer-Style C++17 / Dear ImGui / SDL2 / OpenGL3)
// Architecture: Decoupled Native GUI <-> Node.js ISANC Bedrock Daemon (127.0.0.1:3003)

#include "app_state.h"
#include "imgui.h"
#include "imgui_impl_opengl3.h"
#include "imgui_impl_sdl2.h"
#include "net_client.h"
#include "theme.h"

#include <GL/gl.h>
#include <SDL.h>
#include <chrono>
#include <cstdlib>
#include <cstring>
#include <filesystem>
#include <iostream>
#include <thread>
#include <unistd.h>

namespace fs = std::filesystem;

static std::string detect_project_root(int argc, char** argv) {
    for (int i = 1; i + 1 < argc; ++i) {
        if (std::strcmp(argv[i], "--root") == 0 || std::strcmp(argv[i], "--repo") == 0) {
            return argv[i + 1];
        }
    }
    if (const char* env_r = std::getenv("ISANC_ROOT")) {
        if (env_r[0]) return env_r;
    }
    char exe[1024] = {};
    ssize_t n = ::readlink("/proc/self/exe", exe, sizeof(exe) - 1);
    if (n > 0) {
        fs::path p(exe);
        // Check if running from <root>/native-ui/build/isanc-desktop
        fs::path cur = p.parent_path();
        for (int k = 0; k < 4; ++k) {
            if (fs::exists(cur / "server.js")) return cur.string();
            if (!cur.has_parent_path()) break;
            cur = cur.parent_path();
        }
    }
    return "/home/ikhsan/Documents/isanc";
}

static void render_top_navbar(UiState& ui, const BackendSnapshot& snap) {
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

        // Right-side Quick Theme Swatches + Daemon Status + Settings (strict uniform Y alignment!)
        float win_w = ImGui::GetWindowWidth();
        const ThemePresetInfo* presets = get_theme_presets();
        float settings_w = 108.0f;
        float daemon_w = snap.backendOnline ? 118.0f : 122.0f;
        float set_x = win_w - settings_w - 14.0f;
        float dmn_x = set_x - daemon_w - 12.0f;
        float sw_step = 22.0f;
        float sw_total_w = (kBuiltinThemeCount + 1) * sw_step - 4.0f;
        float sw_start_x = dmn_x - sw_total_w - 14.0f;

        if (sw_start_x > cur_x + 8.0f) {
            for (int k = 0; k < kBuiltinThemeCount + 1; ++k) {
                ImVec4 sw_col = (k < kBuiltinThemeCount)
                    ? presets[k].color
                    : ImVec4(ui.custom_accent_rgb[0], ui.custom_accent_rgb[1], ui.custom_accent_rgb[2], 1.0f);
                bool sel = (ui.app_cfg_edit.themePreset == k);
                // Uniform X/Y positioning per dot so the red dot is level with every other dot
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
                    // Clean 6-hue color wheel ring + center dot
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

        ImGui::SetCursorPos(ImVec2(dmn_x, 15.0f));
        if (snap.backendOnline) {
            StatusPill("Daemon Online", g_theme.online, ImVec4(0.08f, 0.22f, 0.16f, 1.0f));
        } else {
            StatusPill("Daemon Offline", g_theme.danger, ImVec4(0.26f, 0.10f, 0.12f, 1.0f));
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
        if (b.status == "awaiting_auth" && !b.msaCode.empty() && ui.dismissed_msa_code != b.msaCode) {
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
    ui.project_root = detect_project_root(argc, argv);
    ui.asset_dir = ui.project_root + "/native-ui/assets";

    for (int i = 1; i < argc; ++i) {
        if (std::strcmp(argv[i], "--check") == 0) {
            std::cout << "ISANC Native Desktop v2.0 check OK (root=" << ui.project_root << ")\n";
            return 0;
        }
    }

    g_backend.start(ui.project_root);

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

    SDL_Window* window = SDL_CreateWindow(
        "isanc",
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

    while (running) {
        auto frame_start = std::chrono::steady_clock::now();
        float dt = std::chrono::duration<float>(frame_start - prev_frame).count();
        prev_frame = frame_start;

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

        render_top_navbar(ui, snap);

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
