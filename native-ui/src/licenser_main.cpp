// ISANC v3.0 — Owner Offline Licenser GUI (Linux + Windows .exe)
// Smooth animated dark obsidian UI + Procedural SDL2 SFX + 30-day Ed25519 HWID Keygen

#include "imgui.h"
#include "imgui_impl_opengl3.h"
#include "imgui_impl_sdl2.h"
#include "isanc_keygen.h"
#include "isanc_guard.hpp"
#include "isanc_xorstr.hpp"
#include "sfx_engine.h"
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
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <filesystem>
#include <iostream>
#include <string>
#include <thread>
#include <vector>

namespace fs = std::filesystem;

static float ease_out_cubic_local(float t) {
    t = std::clamp(t, 0.0f, 1.0f);
    float u = 1.0f - t;
    return 1.0f - u * u * u;
}

static float damp_local(float cur, float target, float speed, float dt) {
    return cur + (target - cur) * (1.0f - std::exp(-speed * std::clamp(dt, 0.0f, 0.08f)));
}

static std::string detect_default_master_key() {
    std::error_code ec;
    auto owner_dir = ISANC_XOR_CSTR("isanc-owner");
    auto key_file = ISANC_XOR_CSTR("master.key");
#ifndef _WIN32
    if (const char* home = std::getenv("HOME")) {
        fs::path p = fs::path(home) / ".config" / owner_dir.c_str() / key_file.c_str();
        if (fs::exists(p, ec)) return p.string();
    }
#else
    if (const char* userp = std::getenv("USERPROFILE")) {
        fs::path p = fs::path(userp) / ".config" / owner_dir.c_str() / key_file.c_str();
        if (fs::exists(p, ec)) return p.string();
    }
#endif
    fs::path local = fs::current_path(ec) / key_file.c_str();
    if (fs::exists(local, ec)) return local.string();
#ifndef _WIN32
    if (const char* home = std::getenv("HOME")) {
        return (fs::path(home) / ".config" / owner_dir.c_str() / key_file.c_str()).string();
    }
#endif
    return key_file.str();
}

struct IssuedRecord {
    std::string summary;
    std::string token;
};

static void apply_polished_style() {
    ImGuiStyle& s = ImGui::GetStyle();
    s.WindowRounding = 0.0f;
    s.ChildRounding = 12.0f;
    s.FrameRounding = 8.0f;
    s.GrabRounding = 7.0f;
    s.TabRounding = 8.0f;
    s.WindowPadding = ImVec2(22, 18);
    s.FramePadding = ImVec2(11, 8);
    s.ItemSpacing = ImVec2(10, 10);
    s.ChildBorderSize = 1.0f;
    s.FrameBorderSize = 1.0f;

    ImVec4 accent(0.035f, 0.745f, 0.875f, 1.0f);
    ImVec4 accent_dim(0.06f, 0.24f, 0.30f, 1.0f);

    ImVec4* c = s.Colors;
    c[ImGuiCol_WindowBg]        = ImVec4(0.044f, 0.050f, 0.072f, 1.0f);
    c[ImGuiCol_ChildBg]         = ImVec4(0.075f, 0.086f, 0.124f, 0.94f);
    c[ImGuiCol_Border]          = ImVec4(0.155f, 0.195f, 0.275f, 1.0f);
    c[ImGuiCol_FrameBg]         = ImVec4(0.036f, 0.042f, 0.062f, 1.0f);
    c[ImGuiCol_FrameBgHovered]  = ImVec4(0.082f, 0.102f, 0.150f, 1.0f);
    c[ImGuiCol_FrameBgActive]   = ImVec4(0.105f, 0.132f, 0.192f, 1.0f);
    c[ImGuiCol_Button]          = ImVec4(0.118f, 0.142f, 0.205f, 1.0f);
    c[ImGuiCol_ButtonHovered]   = ImVec4(0.165f, 0.205f, 0.295f, 1.0f);
    c[ImGuiCol_ButtonActive]    = accent_dim;
    c[ImGuiCol_Text]            = ImVec4(0.955f, 0.972f, 0.992f, 1.0f);
    c[ImGuiCol_TextDisabled]    = ImVec4(0.56f, 0.625f, 0.73f, 1.0f);
    c[ImGuiCol_Tab]             = ImVec4(0.07f, 0.085f, 0.125f, 1.0f);
    c[ImGuiCol_TabHovered]      = accent_dim;
    c[ImGuiCol_TabSelected]     = accent;
}

static void draw_backdrop(ImDrawList* dl, ImVec2 pos, ImVec2 size, float t) {
    ImVec4 acc(0.035f, 0.745f, 0.875f, 1.0f);
    for (int i = 6; i >= 1; --i) {
        float frac = static_cast<float>(i) / 6.0f;
        float a = 0.11f * (1.0f - frac) * (1.0f - frac);
        ImVec2 o1(pos.x + size.x * (0.20f + 0.05f * std::sin(t * 0.5f)), pos.y + size.y * (0.22f + 0.05f * std::cos(t * 0.4f)));
        ImVec2 o2(pos.x + size.x * (0.82f + 0.05f * std::cos(t * 0.45f)), pos.y + size.y * (0.78f + 0.05f * std::sin(t * 0.55f)));
        dl->AddCircleFilled(o1, 260.0f * frac, ImGui::GetColorU32(ImVec4(acc.x, acc.y, acc.z, a)), 32);
        dl->AddCircleFilled(o2, 240.0f * frac, ImGui::GetColorU32(ImVec4(0.52f, 0.35f, 0.98f, a * 0.85f)), 32);
    }
    ImU32 dot = ImGui::GetColorU32(ImVec4(acc.x, acc.y, acc.z, 0.08f));
    for (float y = pos.y + 18.0f; y < pos.y + size.y; y += 34.0f) {
        for (float x = pos.x + 18.0f; x < pos.x + size.x; x += 34.0f) {
            dl->AddCircleFilled(ImVec2(x, y), 1.0f, dot, 6);
        }
    }
}

int main(int argc, char** argv) {
    isanc_guard::init(nullptr, reinterpret_cast<const void*>(&isanc_keygen_check_master));
    std::string def_key = detect_default_master_key();

    for (int i = 1; i < argc; ++i) {
        if (std::strcmp(argv[i], "--check") == 0) {
            isanc_guard::tick(20.0);
            char pk[128] = {}, err[256] = {};
            int32_t ok = isanc_keygen_check_master(def_key.c_str(), pk, sizeof(pk), err, sizeof(err));
            std::cout << "ISANC v3.0 Owner Licenser GUI OK (master_key=" << def_key
                      << ", valid=" << ok << ", pubkey=" << pk
                      << ", guard_baseline=" << (isanc_guard::text_baseline_ready() ? "OK" : "SKIP")
                      << ", guard_flags=0x" << std::hex << isanc_guard::last_flags() << std::dec << ")\n";
            return 0;
        }
    }

    if (SDL_Init(SDL_INIT_VIDEO | SDL_INIT_TIMER | SDL_INIT_AUDIO) != 0) {
        if (SDL_Init(SDL_INIT_VIDEO | SDL_INIT_TIMER) != 0) {
            std::cerr << "[ISANC Licenser] SDL_Init error: " << SDL_GetError() << "\n";
            return 1;
        }
    }
    g_sfx.init();
    g_sfx.play(SfxKind::IntroChime);

    const char* glsl_version = "#version 130";
    SDL_GL_SetAttribute(SDL_GL_CONTEXT_PROFILE_MASK, SDL_GL_CONTEXT_PROFILE_CORE);
    SDL_GL_SetAttribute(SDL_GL_CONTEXT_MAJOR_VERSION, 3);
    SDL_GL_SetAttribute(SDL_GL_CONTEXT_MINOR_VERSION, 0);
    SDL_GL_SetAttribute(SDL_GL_DOUBLEBUFFER, 1);

    SDL_Window* window = SDL_CreateWindow(
        "ISANC v3.0 — Owner Offline Licenser",
        SDL_WINDOWPOS_CENTERED,
        SDL_WINDOWPOS_CENTERED,
        780,
        670,
        SDL_WINDOW_OPENGL | SDL_WINDOW_RESIZABLE | SDL_WINDOW_ALLOW_HIGHDPI
    );
    if (!window) {
        std::cerr << "[ISANC Licenser] SDL_CreateWindow error: " << SDL_GetError() << "\n";
        g_sfx.shutdown();
        SDL_Quit();
        return 1;
    }

    SDL_GLContext gl_ctx = SDL_GL_CreateContext(window);
    SDL_GL_MakeCurrent(window, gl_ctx);
    SDL_GL_SetSwapInterval(1);

    IMGUI_CHECKVERSION();
    ImGui::CreateContext();
    ImGuiIO& io = ImGui::GetIO();
    io.IniFilename = nullptr;
    io.FontGlobalScale = 1.15f;
    apply_polished_style();

    ImGui_ImplSDL2_InitForOpenGL(window, gl_ctx);
    isanc_clip::install_native_clipboard_handlers(window);
    ImGui_ImplOpenGL3_Init(glsl_version);

    char key_path_buf[512] = {};
    std::snprintf(key_path_buf, sizeof(key_path_buf), "%s", def_key.c_str());
    char pubkey_buf[128] = {};
    char master_msg[256] = {};
    bool master_ok = isanc_keygen_check_master(key_path_buf, pubkey_buf, sizeof(pubkey_buf), master_msg, sizeof(master_msg)) == 1;

    char hwid_buf[128] = {};
    char custom_id_buf[64] = {};
    int days = 30;
    int max_bots = 0;

    char out_token[2048] = {};
    char out_info[512] = {};
    bool out_ok = false;

    char verify_token_buf[2048] = {};
    char verify_info[512] = {};
    bool verify_ok = false;

    std::vector<IssuedRecord> history;
    std::string toast_msg;
    float toast_timer = 0.0f;
    float toast_slide = 0.0f;
    float intro_t = 0.0f;
    float flash_ok = 0.0f;
    int active_tab = 0;
    float tab_fade = 1.0f;

    bool running = true;
    auto app_start = std::chrono::steady_clock::now();
    auto prev = app_start;

    while (running) {
        auto now = std::chrono::steady_clock::now();
        float dt = std::clamp(std::chrono::duration<float>(now - prev).count(), 0.001f, 0.08f);
        prev = now;
        float time_sec = std::chrono::duration<float>(now - app_start).count();
        isanc_guard::tick(time_sec);

        intro_t = std::min(1.0f, intro_t + dt * 2.2f);
        tab_fade = std::min(1.0f, tab_fade + dt * 5.0f);
        if (toast_timer > 0.0f) toast_timer = std::max(0.0f, toast_timer - dt);
        if (flash_ok > 0.0f) flash_ok = std::max(0.0f, flash_ok - dt * 1.8f);
        toast_slide = damp_local(toast_slide, (toast_timer > 0.0f) ? 1.0f : 0.0f, 14.0f, dt);

        SDL_Event ev;
        while (SDL_PollEvent(&ev)) {
            ImGui_ImplSDL2_ProcessEvent(&ev);
            if (ev.type == SDL_QUIT) running = false;
            if (ev.type == SDL_WINDOWEVENT && ev.window.event == SDL_WINDOWEVENT_CLOSE) running = false;
        }

        ImGui_ImplOpenGL3_NewFrame();
        ImGui_ImplSDL2_NewFrame();
        ImGui::NewFrame();

        const ImGuiViewport* vp = ImGui::GetMainViewport();
        ImGui::SetNextWindowPos(vp->WorkPos);
        ImGui::SetNextWindowSize(vp->WorkSize);
        ImGui::Begin("LicenserRoot", nullptr,
                     ImGuiWindowFlags_NoTitleBar | ImGuiWindowFlags_NoResize |
                     ImGuiWindowFlags_NoMove | ImGuiWindowFlags_NoCollapse);

        ImDrawList* dl = ImGui::GetWindowDrawList();
        draw_backdrop(dl, vp->WorkPos, vp->WorkSize, time_sec);

        float ie = ease_out_cubic_local(intro_t);
        ImGui::PushStyleVar(ImGuiStyleVar_Alpha, ie);
        if (ie < 0.99f) ImGui::SetCursorPosY(ImGui::GetCursorPosY() + (1.0f - ie) * 18.0f);

        ImVec4 cyan(0.035f, 0.745f, 0.875f, 1.0f);
        ImVec4 green(0.075f, 0.820f, 0.565f, 1.0f);
        ImVec4 red(0.955f, 0.300f, 0.335f, 1.0f);
        ImVec4 muted(0.565f, 0.628f, 0.730f, 1.0f);

        // Header
        ImGui::TextColored(cyan, "ISANC v3.0  •  OWNER OFFLINE LICENSER");
        ImGui::SameLine(ImGui::GetContentRegionAvail().x - 88.0f);
        bool sfx_on = g_sfx.enabled();
        if (ImGui::Button(sfx_on ? "SFX: ON" : "SFX: OFF", ImVec2(88.0f, 28.0f))) {
            g_sfx.set_enabled(!sfx_on);
            if (!sfx_on) g_sfx.play(SfxKind::ToggleOn);
        }
        ImGui::Spacing();

        // Master Key Card
        if (ImGui::BeginChild("##MasterCard", ImVec2(-1, 96.0f), ImGuiChildFlags_Borders)) {
            ImGui::TextColored(cyan, "MASTER PRIVATE KEY");
            ImGui::SetNextItemWidth(-122.0f);
            if (ImGui::InputText("##master_key", key_path_buf, sizeof(key_path_buf))) {
                master_ok = isanc_keygen_check_master(key_path_buf, pubkey_buf, sizeof(pubkey_buf), master_msg, sizeof(master_msg)) == 1;
            }
            ImGui::SameLine();
            if (ImGui::Button("Check Key", ImVec2(110.0f, 0))) {
                g_sfx.play(SfxKind::Click);
                master_ok = isanc_keygen_check_master(key_path_buf, pubkey_buf, sizeof(pubkey_buf), master_msg, sizeof(master_msg)) == 1;
                g_sfx.play(master_ok ? SfxKind::Success : SfxKind::Error);
            }
            ImGui::TextColored(master_ok ? green : red, "%s  %s", master_ok ? "[OK]" : "[ERROR]", master_msg);
        }
        ImGui::EndChild();

        ImGui::Spacing();

        // Smooth Segmented Tab Selector
        float tw = (ImGui::GetContentRegionAvail().x - 10.0f) * 0.5f;
        auto seg_btn = [&](const char* lbl, int idx) {
            bool sel = (active_tab == idx);
            ImGui::PushStyleColor(ImGuiCol_Button, sel ? cyan : ImVec4(0.09f, 0.11f, 0.16f, 1.0f));
            ImGui::PushStyleColor(ImGuiCol_Text, sel ? ImVec4(0.03f, 0.05f, 0.08f, 1.0f) : muted);
            if (ImGui::Button(lbl, ImVec2(tw, 34.0f))) {
                if (active_tab != idx) {
                    active_tab = idx;
                    tab_fade = 0.0f;
                    g_sfx.play(SfxKind::TabSwitch);
                }
            }
            ImGui::PopStyleColor(2);
        };
        seg_btn("Generate License Key", 0);
        ImGui::SameLine(0, 10);
        seg_btn("Verify License Key", 1);

        ImGui::Spacing();
        float te = ease_out_cubic_local(tab_fade);
        ImGui::PushStyleVar(ImGuiStyleVar_Alpha, std::max(0.2f, te) * ie);

        if (active_tab == 0) {
            if (ImGui::BeginChild("##IssuePane", ImVec2(-1, -1), ImGuiChildFlags_Borders)) {
                ImGui::TextColored(muted, "Customer HWID");
                ImGui::SetNextItemWidth(-122.0f);
                ImGui::InputText("##hwid", hwid_buf, sizeof(hwid_buf));
                ImGui::SameLine();
                if (ImGui::Button("Paste HWID", ImVec2(110.0f, 0))) {
                    if (isanc_clip::paste_into_buffer(hwid_buf, sizeof(hwid_buf), true)) {
                        g_sfx.play(SfxKind::Click);
                        toast_msg = "HWID pasted";
                    } else {
                        g_sfx.play(SfxKind::Error);
                        toast_msg = "Clipboard is empty";
                    }
                    toast_timer = 2.0f;
                }

                ImGui::TextColored(muted, "Duration (Days)");
                ImGui::SetNextItemWidth(130.0f);
                ImGui::InputInt("##days", &days);
                days = std::clamp(days, 1, 3650);
                auto preset_btn = [&](const char* l, int d) {
                    ImGui::SameLine();
                    bool on = (days == d);
                    ImGui::PushStyleColor(ImGuiCol_Button, on ? ImVec4(0.07f, 0.30f, 0.38f, 1.0f) : ImVec4(0.11f, 0.13f, 0.19f, 1.0f));
                    if (ImGui::Button(l, ImVec2(76.0f, 0))) {
                        days = d;
                        g_sfx.play(SfxKind::Click);
                    }
                    ImGui::PopStyleColor();
                };
                preset_btn("7 Days", 7);
                preset_btn("30 Days", 30);
                preset_btn("90 Days", 90);
                preset_btn("365 Days", 365);

                ImGui::Columns(2, nullptr, false);
                ImGui::TextColored(muted, "Max Bots (0 = Unlimited)");
                ImGui::SetNextItemWidth(-10.0f);
                ImGui::InputInt("##maxbots", &max_bots);
                if (max_bots < 0) max_bots = 0;
                ImGui::NextColumn();
                ImGui::TextColored(muted, "Key ID (Optional)");
                ImGui::SetNextItemWidth(-1.0f);
                ImGui::InputText("##keyid", custom_id_buf, sizeof(custom_id_buf));
                ImGui::Columns(1);

                ImGui::Spacing();
                ImVec4 btn_c = (flash_ok > 0.0f) ? green : cyan;
                ImGui::PushStyleColor(ImGuiCol_Button, btn_c);
                ImGui::PushStyleColor(ImGuiCol_ButtonHovered, ImVec4(0.18f, 0.84f, 0.94f, 1.0f));
                ImGui::PushStyleColor(ImGuiCol_Text, ImVec4(0.03f, 0.05f, 0.08f, 1.0f));
                if (ImGui::Button("GENERATE LICENSE KEY", ImVec2(-1, 40.0f))) {
                    out_ok = isanc_keygen_issue(
                        key_path_buf, hwid_buf, days, max_bots, custom_id_buf,
                        out_token, sizeof(out_token), out_info, sizeof(out_info)
                    ) == 1;
                    if (out_ok) {
                        history.insert(history.begin(), IssuedRecord{ out_info, out_token });
                        if (history.size() > 25) history.pop_back();
                        ImGui::SetClipboardText(out_token);
                        flash_ok = 1.0f;
                        g_sfx.play(SfxKind::Unlock);
                        toast_msg = "Key generated & copied to clipboard";
                        toast_timer = 3.2f;
                    } else {
                        g_sfx.play(SfxKind::Error);
                    }
                }
                ImGui::PopStyleColor(3);

                if (out_info[0]) {
                    ImGui::TextColored(out_ok ? green : red, "%s", out_info);
                }
                if (out_ok && out_token[0]) {
                    ImGui::InputTextMultiline("##out_tok", out_token, sizeof(out_token), ImVec2(-1, 76.0f), ImGuiInputTextFlags_ReadOnly);
                    if (ImGui::Button("Copy License Key", ImVec2(180.0f, 30.0f))) {
                        ImGui::SetClipboardText(out_token);
                        g_sfx.play(SfxKind::Success);
                        toast_msg = "License key copied";
                        toast_timer = 2.4f;
                    }
                }

                if (!history.empty()) {
                    ImGui::Spacing();
                    ImGui::Separator();
                    ImGui::TextColored(cyan, "Session History (%zu)", history.size());
                    if (ImGui::BeginChild("##hist", ImVec2(-1, -1), ImGuiChildFlags_Borders)) {
                        for (size_t i = 0; i < history.size(); ++i) {
                            ImGui::PushID(static_cast<int>(i));
                            if (ImGui::Button("Copy", ImVec2(64, 0))) {
                                ImGui::SetClipboardText(history[i].token.c_str());
                                g_sfx.play(SfxKind::Success);
                                toast_msg = "Key copied";
                                toast_timer = 2.0f;
                            }
                            ImGui::SameLine();
                            ImGui::TextWrapped("%s", history[i].summary.c_str());
                            ImGui::PopID();
                        }
                    }
                    ImGui::EndChild();
                }
            }
            ImGui::EndChild();
        } else {
            if (ImGui::BeginChild("##VerifyPane", ImVec2(-1, -1), ImGuiChildFlags_Borders)) {
                ImGui::TextColored(muted, "License Key");
                ImGui::InputTextMultiline("##ver_tok", verify_token_buf, sizeof(verify_token_buf), ImVec2(-1, 110.0f));
                float vbw = (ImGui::GetContentRegionAvail().x - 10.0f) * 0.5f;
                if (ImGui::Button("Paste", ImVec2(vbw, 34))) {
                    if (isanc_clip::paste_into_buffer(verify_token_buf, sizeof(verify_token_buf), true)) {
                        g_sfx.play(SfxKind::Click);
                        toast_msg = "License key pasted";
                    } else {
                        g_sfx.play(SfxKind::Error);
                        toast_msg = "Clipboard is empty";
                    }
                    toast_timer = 2.0f;
                }
                ImGui::SameLine(0, 10);
                ImGui::PushStyleColor(ImGuiCol_Button, cyan);
                ImGui::PushStyleColor(ImGuiCol_Text, ImVec4(0.03f, 0.05f, 0.08f, 1.0f));
                if (ImGui::Button("Verify Key", ImVec2(vbw, 34))) {
                    verify_ok = isanc_keygen_verify(key_path_buf, verify_token_buf, verify_info, sizeof(verify_info)) == 1;
                    g_sfx.play(verify_ok ? SfxKind::Success : SfxKind::Error);
                }
                ImGui::PopStyleColor(2);
                ImGui::Spacing();
                if (verify_info[0]) {
                    ImGui::TextColored(verify_ok ? green : red, "%s", verify_info);
                }
            }
            ImGui::EndChild();
        }

        ImGui::PopStyleVar(2);

        if (toast_slide > 0.02f && !toast_msg.empty()) {
            float tw_sz = ImGui::CalcTextSize(toast_msg.c_str()).x + 36.0f;
            float slide = (1.0f - toast_slide) * (tw_sz + 24.0f);
            ImGui::SetNextWindowPos(ImVec2(vp->WorkPos.x + vp->WorkSize.x - tw_sz - 16.0f + slide, vp->WorkPos.y + vp->WorkSize.y - 54.0f));
            ImGui::SetNextWindowBgAlpha(0.95f * toast_slide);
            ImGui::PushStyleVar(ImGuiStyleVar_Alpha, toast_slide);
            ImGui::PushStyleVar(ImGuiStyleVar_WindowRounding, 10.0f);
            ImGui::PushStyleColor(ImGuiCol_Border, green);
            ImGui::Begin("##toast", nullptr, ImGuiWindowFlags_NoDecoration | ImGuiWindowFlags_AlwaysAutoResize | ImGuiWindowFlags_NoInputs);
            ImGui::TextColored(green, "%s", toast_msg.c_str());
            ImGui::End();
            ImGui::PopStyleColor();
            ImGui::PopStyleVar(2);
        }

        ImGui::End();

        ImGui::Render();
        glViewport(0, 0, static_cast<int>(io.DisplaySize.x), static_cast<int>(io.DisplaySize.y));
        glClearColor(0.044f, 0.050f, 0.072f, 1.0f);
        glClear(GL_COLOR_BUFFER_BIT);
        ImGui_ImplOpenGL3_RenderDrawData(ImGui::GetDrawData());
        SDL_GL_SwapWindow(window);

        std::this_thread::sleep_for(std::chrono::milliseconds(16));
    }

    ImGui_ImplOpenGL3_Shutdown();
    ImGui_ImplSDL2_Shutdown();
    ImGui::DestroyContext();
    SDL_GL_DeleteContext(gl_ctx);
    SDL_DestroyWindow(window);
    g_sfx.shutdown();
    SDL_Quit();
    return 0;
}
