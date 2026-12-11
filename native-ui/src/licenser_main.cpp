// ISANC v3.0 — Owner Offline Licenser GUI (Linux + Windows .exe)
// Double-click to open! Issues & verifies 30-day Ed25519 HWID-locked license keys offline.

#include "imgui.h"
#include "imgui_impl_opengl3.h"
#include "imgui_impl_sdl2.h"
#include "isanc_keygen.h"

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
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <filesystem>
#include <iostream>
#include <string>
#include <thread>
#include <vector>

namespace fs = std::filesystem;

static std::string detect_default_master_key() {
    std::error_code ec;
#ifndef _WIN32
    if (const char* home = std::getenv("HOME")) {
        fs::path p = fs::path(home) / ".config" / "isanc-owner" / "master.key";
        if (fs::exists(p, ec)) return p.string();
    }
#else
    if (const char* userp = std::getenv("USERPROFILE")) {
        fs::path p = fs::path(userp) / ".config" / "isanc-owner" / "master.key";
        if (fs::exists(p, ec)) return p.string();
    }
#endif
    fs::path local = fs::current_path(ec) / "master.key";
    if (fs::exists(local, ec)) return local.string();
#ifndef _WIN32
    if (const char* home = std::getenv("HOME")) {
        return (fs::path(home) / ".config" / "isanc-owner" / "master.key").string();
    }
#endif
    return "master.key";
}

struct IssuedRecord {
    std::string summary;
    std::string token;
};

static void apply_dark_style() {
    ImGuiStyle& s = ImGui::GetStyle();
    s.WindowRounding = 0.0f;
    s.ChildRounding = 10.0f;
    s.FrameRounding = 7.0f;
    s.GrabRounding = 6.0f;
    s.WindowPadding = ImVec2(18, 16);
    s.FramePadding = ImVec2(10, 7);
    s.ItemSpacing = ImVec2(10, 9);

    ImVec4 accent(0.024f, 0.714f, 0.831f, 1.0f);
    ImVec4 accent_dim(0.05f, 0.25f, 0.30f, 1.0f);

    ImVec4* c = s.Colors;
    c[ImGuiCol_WindowBg]        = ImVec4(0.055f, 0.062f, 0.088f, 1.0f);
    c[ImGuiCol_ChildBg]         = ImVec4(0.085f, 0.098f, 0.138f, 1.0f);
    c[ImGuiCol_Border]          = ImVec4(0.16f, 0.20f, 0.28f, 1.0f);
    c[ImGuiCol_FrameBg]         = ImVec4(0.043f, 0.048f, 0.068f, 1.0f);
    c[ImGuiCol_FrameBgHovered]  = ImVec4(0.09f, 0.11f, 0.16f, 1.0f);
    c[ImGuiCol_FrameBgActive]   = ImVec4(0.11f, 0.14f, 0.20f, 1.0f);
    c[ImGuiCol_Button]          = ImVec4(0.13f, 0.16f, 0.22f, 1.0f);
    c[ImGuiCol_ButtonHovered]   = ImVec4(0.18f, 0.22f, 0.30f, 1.0f);
    c[ImGuiCol_ButtonActive]    = accent_dim;
    c[ImGuiCol_Text]            = ImVec4(0.95f, 0.97f, 0.99f, 1.0f);
    c[ImGuiCol_TextDisabled]    = ImVec4(0.56f, 0.62f, 0.72f, 1.0f);
    c[ImGuiCol_Tab]             = ImVec4(0.08f, 0.10f, 0.14f, 1.0f);
    c[ImGuiCol_TabHovered]      = accent_dim;
    c[ImGuiCol_TabSelected]     = accent;
}

int main(int argc, char** argv) {
    std::string def_key = detect_default_master_key();

    for (int i = 1; i < argc; ++i) {
        if (std::strcmp(argv[i], "--check") == 0) {
            char pk[128] = {}, err[256] = {};
            int32_t ok = isanc_keygen_check_master(def_key.c_str(), pk, sizeof(pk), err, sizeof(err));
            std::cout << "ISANC v3.0 Owner Licenser GUI OK (master_key=" << def_key
                      << ", valid=" << ok << ", pubkey=" << pk << ")\n";
            return 0;
        }
    }

    if (SDL_Init(SDL_INIT_VIDEO | SDL_INIT_TIMER) != 0) {
        std::cerr << "[ISANC Licenser] SDL_Init error: " << SDL_GetError() << "\n";
        return 1;
    }

    const char* glsl_version = "#version 130";
    SDL_GL_SetAttribute(SDL_GL_CONTEXT_PROFILE_MASK, SDL_GL_CONTEXT_PROFILE_CORE);
    SDL_GL_SetAttribute(SDL_GL_CONTEXT_MAJOR_VERSION, 3);
    SDL_GL_SetAttribute(SDL_GL_CONTEXT_MINOR_VERSION, 0);
    SDL_GL_SetAttribute(SDL_GL_DOUBLEBUFFER, 1);

    SDL_Window* window = SDL_CreateWindow(
        "ISANC v3.0 — Owner Offline Licenser",
        SDL_WINDOWPOS_CENTERED,
        SDL_WINDOWPOS_CENTERED,
        740,
        620,
        SDL_WINDOW_OPENGL | SDL_WINDOW_RESIZABLE | SDL_WINDOW_ALLOW_HIGHDPI
    );
    if (!window) {
        std::cerr << "[ISANC Licenser] SDL_CreateWindow error: " << SDL_GetError() << "\n";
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
    apply_dark_style();

    ImGui_ImplSDL2_InitForOpenGL(window, gl_ctx);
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

    bool running = true;
    auto prev = std::chrono::steady_clock::now();

    while (running) {
        auto now = std::chrono::steady_clock::now();
        float dt = std::chrono::duration<float>(now - prev).count();
        prev = now;
        if (toast_timer > 0.0f) toast_timer -= dt;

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

        ImVec4 cyan(0.024f, 0.714f, 0.831f, 1.0f);
        ImVec4 green(0.063f, 0.785f, 0.545f, 1.0f);
        ImVec4 red(0.95f, 0.30f, 0.32f, 1.0f);
        ImVec4 muted(0.58f, 0.64f, 0.74f, 1.0f);

        ImGui::TextColored(cyan, "ISANC v3.0 — OWNER OFFLINE LICENSER (30-DAY Ed25519 + HWID)");
        ImGui::TextColored(muted, "Buat dan verifikasi License Key offline untuk pelanggan ISANC (Linux & Windows).");
        ImGui::Separator();

        // Master Key Bar
        ImGui::TextColored(muted, "Path Master Private Key (RAHASIA — jangan dibagikan):");
        ImGui::SetNextItemWidth(-120.0f);
        if (ImGui::InputText("##master_key", key_path_buf, sizeof(key_path_buf))) {
            master_ok = isanc_keygen_check_master(key_path_buf, pubkey_buf, sizeof(pubkey_buf), master_msg, sizeof(master_msg)) == 1;
        }
        ImGui::SameLine();
        if (ImGui::Button("Cek Key", ImVec2(110.0f, 0))) {
            master_ok = isanc_keygen_check_master(key_path_buf, pubkey_buf, sizeof(pubkey_buf), master_msg, sizeof(master_msg)) == 1;
        }
        ImGui::TextColored(master_ok ? green : red, "%s%s%s",
                           master_ok ? "[OK] " : "[ERROR] ",
                           master_msg,
                           master_ok ? "" : " (Pastikan file master.key tersedia)");

        ImGui::Spacing();
        if (ImGui::BeginTabBar("LicTabs")) {
            // === TAB 1: ISSUE 30-DAY KEY ===
            if (ImGui::BeginTabItem("  Generate Key (30 Hari)  ")) {
                ImGui::Spacing();
                ImGui::TextColored(muted, "HWID Pelanggan (contoh: ISANC-10D0-6F49-A132-D1A3):");
                ImGui::SetNextItemWidth(-120.0f);
                ImGui::InputText("##hwid", hwid_buf, sizeof(hwid_buf));
                ImGui::SameLine();
                if (ImGui::Button("Paste HWID", ImVec2(110.0f, 0))) {
                    if (const char* clip = ImGui::GetClipboardText()) {
                        std::snprintf(hwid_buf, sizeof(hwid_buf), "%s", clip);
                    }
                }

                ImGui::Spacing();
                ImGui::TextColored(muted, "Durasi (Hari):");
                ImGui::SetNextItemWidth(140.0f);
                ImGui::InputInt("##days", &days);
                if (days < 1) days = 1;
                if (days > 3650) days = 3650;
                ImGui::SameLine();
                if (ImGui::Button("7 Hari")) days = 7;
                ImGui::SameLine();
                if (ImGui::Button("30 Hari")) days = 30;
                ImGui::SameLine();
                if (ImGui::Button("90 Hari")) days = 90;
                ImGui::SameLine();
                if (ImGui::Button("365 Hari")) days = 365;

                ImGui::Spacing();
                ImGui::Columns(2, nullptr, false);
                ImGui::TextColored(muted, "Max Bots (0 = Unlimited):");
                ImGui::SetNextItemWidth(-10.0f);
                ImGui::InputInt("##maxbots", &max_bots);
                if (max_bots < 0) max_bots = 0;
                ImGui::NextColumn();
                ImGui::TextColored(muted, "Key ID (opsional, auto jika kosong):");
                ImGui::SetNextItemWidth(-1.0f);
                ImGui::InputText("##keyid", custom_id_buf, sizeof(custom_id_buf));
                ImGui::Columns(1);

                ImGui::Spacing();
                ImGui::PushStyleColor(ImGuiCol_Button, cyan);
                ImGui::PushStyleColor(ImGuiCol_ButtonHovered, ImVec4(0.15f, 0.82f, 0.92f, 1.0f));
                ImGui::PushStyleColor(ImGuiCol_Text, ImVec4(0.03f, 0.05f, 0.08f, 1.0f));
                if (ImGui::Button("GENERATE LICENSE KEY", ImVec2(-1, 38.0f))) {
                    out_ok = isanc_keygen_issue(
                        key_path_buf,
                        hwid_buf,
                        days,
                        max_bots,
                        custom_id_buf,
                        out_token,
                        sizeof(out_token),
                        out_info,
                        sizeof(out_info)
                    ) == 1;
                    if (out_ok) {
                        history.insert(history.begin(), IssuedRecord{ out_info, out_token });
                        if (history.size() > 25) history.pop_back();
                        ImGui::SetClipboardText(out_token);
                        toast_msg = "Key berhasil dibuat & otomatis disalin ke clipboard!";
                        toast_timer = 3.0f;
                    }
                }
                ImGui::PopStyleColor(3);

                ImGui::Spacing();
                if (out_info[0]) {
                    ImGui::TextColored(out_ok ? green : red, "%s", out_info);
                }
                if (out_ok && out_token[0]) {
                    ImGui::TextColored(muted, "License Key (kirim ke pelanggan):");
                    ImGui::InputTextMultiline("##out_tok", out_token, sizeof(out_token), ImVec2(-1, 84.0f), ImGuiInputTextFlags_ReadOnly);
                    if (ImGui::Button("Copy License Key", ImVec2(180.0f, 30.0f))) {
                        ImGui::SetClipboardText(out_token);
                        toast_msg = "License Key disalin ke clipboard!";
                        toast_timer = 2.5f;
                    }
                }

                if (!history.empty()) {
                    ImGui::Spacing();
                    ImGui::Separator();
                    ImGui::TextColored(cyan, "Riwayat Key Sesi Ini (%zu):", history.size());
                    if (ImGui::BeginChild("##hist", ImVec2(-1, -1), ImGuiChildFlags_Borders)) {
                        for (size_t i = 0; i < history.size(); ++i) {
                            ImGui::PushID(static_cast<int>(i));
                            if (ImGui::Button("Copy", ImVec2(58, 0))) {
                                ImGui::SetClipboardText(history[i].token.c_str());
                                toast_msg = "Key dari riwayat disalin!";
                                toast_timer = 2.0f;
                            }
                            ImGui::SameLine();
                            ImGui::TextWrapped("%s", history[i].summary.c_str());
                            ImGui::PopID();
                        }
                    }
                    ImGui::EndChild();
                }

                ImGui::EndTabItem();
            }

            // === TAB 2: VERIFY KEY ===
            if (ImGui::BeginTabItem("  Verify Key  ")) {
                ImGui::Spacing();
                ImGui::TextColored(muted, "Tempel License Key (ISANC.<payload>.<signature>) untuk diperiksa:");
                ImGui::InputTextMultiline("##ver_tok", verify_token_buf, sizeof(verify_token_buf), ImVec2(-1, 100.0f));
                if (ImGui::Button("Paste", ImVec2(100, 32))) {
                    if (const char* clip = ImGui::GetClipboardText()) {
                        std::snprintf(verify_token_buf, sizeof(verify_token_buf), "%s", clip);
                    }
                }
                ImGui::SameLine();
                ImGui::PushStyleColor(ImGuiCol_Button, cyan);
                ImGui::PushStyleColor(ImGuiCol_Text, ImVec4(0.03f, 0.05f, 0.08f, 1.0f));
                if (ImGui::Button("Verifikasi Key", ImVec2(180, 32))) {
                    verify_ok = isanc_keygen_verify(key_path_buf, verify_token_buf, verify_info, sizeof(verify_info)) == 1;
                }
                ImGui::PopStyleColor(2);
                ImGui::Spacing();
                if (verify_info[0]) {
                    ImGui::TextColored(verify_ok ? green : red, "%s", verify_info);
                }
                ImGui::EndTabItem();
            }

            ImGui::EndTabBar();
        }

        if (toast_timer > 0.0f && !toast_msg.empty()) {
            ImGui::SetNextWindowPos(ImVec2(vp->WorkPos.x + 18, vp->WorkPos.y + vp->WorkSize.y - 46));
            ImGui::SetNextWindowBgAlpha(0.95f);
            ImGui::Begin("##toast", nullptr, ImGuiWindowFlags_NoDecoration | ImGuiWindowFlags_AlwaysAutoResize | ImGuiWindowFlags_NoInputs);
            ImGui::TextColored(green, "%s", toast_msg.c_str());
            ImGui::End();
        }

        ImGui::End();

        ImGui::Render();
        glViewport(0, 0, static_cast<int>(io.DisplaySize.x), static_cast<int>(io.DisplaySize.y));
        glClearColor(0.055f, 0.062f, 0.088f, 1.0f);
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
    SDL_Quit();
    return 0;
}
