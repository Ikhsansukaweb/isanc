#pragma once

#include "imgui.h"
#include "imgui_internal.h"
#include <SDL.h>
#include <cctype>
#include <cstdio>
#include <cstring>
#include <string>

#ifdef _WIN32
#ifndef WIN32_LEAN_AND_MEAN
#define WIN32_LEAN_AND_MEAN
#endif
#ifndef NOMINMAX
#define NOMINMAX
#endif
#include <windows.h>
#include <SDL_syswm.h>

namespace isanc_clip {

inline HWND& owner_hwnd() {
    static HWND g_hwnd = nullptr;
    return g_hwnd;
}

inline HWND resolve_hwnd() {
    if (owner_hwnd() && IsWindow(owner_hwnd())) return owner_hwnd();
    if (HWND a = GetActiveWindow()) return a;
    if (HWND f = GetForegroundWindow()) return f;
    return nullptr;
}

inline bool open_clipboard_with_retry() {
    HWND hw = resolve_hwnd();
    for (int attempt = 0; attempt < 15; ++attempt) {
        if (OpenClipboard(hw)) {
            return true;
        }
        if (hw != nullptr && OpenClipboard(nullptr)) {
            return true;
        }
        Sleep(5);
    }
    return false;
}

inline void win32_set_clipboard_text(ImGuiContext*, const char* text) {
    if (!text) text = "";
    bool ok = false;
    if (open_clipboard_with_retry()) {
        if (EmptyClipboard()) {
            // Put UTF-16LE (CF_UNICODETEXT) — canonical format for Windows & Wine X11 bridge
            int wlen = MultiByteToWideChar(CP_UTF8, 0, text, -1, nullptr, 0);
            if (wlen > 0) {
                HGLOBAL hMem = GlobalAlloc(GMEM_MOVEABLE, static_cast<SIZE_T>(wlen) * sizeof(wchar_t));
                if (hMem) {
                    wchar_t* dst = static_cast<wchar_t*>(GlobalLock(hMem));
                    if (dst) {
                        MultiByteToWideChar(CP_UTF8, 0, text, -1, dst, wlen);
                        dst[wlen - 1] = L'\0';
                        GlobalUnlock(hMem);
                        if (SetClipboardData(CF_UNICODETEXT, hMem)) {
                            ok = true;
                        } else {
                            GlobalFree(hMem);
                        }
                    } else {
                        GlobalFree(hMem);
                    }
                }
            }
            // Also provide CF_TEXT for older apps / Wine X11 STRING selection fallback
            size_t alen = std::strlen(text) + 1;
            HGLOBAL hAnsi = GlobalAlloc(GMEM_MOVEABLE, alen);
            if (hAnsi) {
                char* adst = static_cast<char*>(GlobalLock(hAnsi));
                if (adst) {
                    std::memcpy(adst, text, alen);
                    GlobalUnlock(hAnsi);
                    if (!SetClipboardData(CF_TEXT, hAnsi)) {
                        GlobalFree(hAnsi);
                    }
                } else {
                    GlobalFree(hAnsi);
                }
            }
        }
        CloseClipboard();
    }
    if (!ok) {
        SDL_SetClipboardText(text);
    }
}

inline const char* win32_get_clipboard_text(ImGuiContext*) {
    static std::string g_clip_utf8;
    g_clip_utf8.clear();

    if (open_clipboard_with_retry()) {
        if (IsClipboardFormatAvailable(CF_UNICODETEXT)) {
            HANDLE hData = GetClipboardData(CF_UNICODETEXT);
            if (hData) {
                const wchar_t* wstr = static_cast<const wchar_t*>(GlobalLock(hData));
                if (wstr) {
                    int u8len = WideCharToMultiByte(CP_UTF8, 0, wstr, -1, nullptr, 0, nullptr, nullptr);
                    if (u8len > 1) {
                        g_clip_utf8.resize(static_cast<size_t>(u8len - 1));
                        WideCharToMultiByte(CP_UTF8, 0, wstr, -1, g_clip_utf8.data(), u8len, nullptr, nullptr);
                    }
                    GlobalUnlock(hData);
                }
            }
        }
        if (g_clip_utf8.empty() && IsClipboardFormatAvailable(CF_TEXT)) {
            HANDLE hData = GetClipboardData(CF_TEXT);
            if (hData) {
                const char* astr = static_cast<const char*>(GlobalLock(hData));
                if (astr) {
                    int wlen = MultiByteToWideChar(CP_ACP, 0, astr, -1, nullptr, 0);
                    if (wlen > 1) {
                        std::wstring tmp(static_cast<size_t>(wlen), L'\0');
                        MultiByteToWideChar(CP_ACP, 0, astr, -1, tmp.data(), wlen);
                        int u8len = WideCharToMultiByte(CP_UTF8, 0, tmp.c_str(), -1, nullptr, 0, nullptr, nullptr);
                        if (u8len > 1) {
                            g_clip_utf8.resize(static_cast<size_t>(u8len - 1));
                            WideCharToMultiByte(CP_UTF8, 0, tmp.c_str(), -1, g_clip_utf8.data(), u8len, nullptr, nullptr);
                        }
                    }
                    GlobalUnlock(hData);
                }
            }
        }
        CloseClipboard();
    }

    // Fallback to SDL clipboard if Win32 returned empty
    if (g_clip_utf8.empty()) {
        if (char* sdl_txt = SDL_GetClipboardText()) {
            if (sdl_txt[0] != '\0') {
                g_clip_utf8 = sdl_txt;
            }
            SDL_free(sdl_txt);
        }
    }

    // Strip UTF-8 BOM if present
    if (g_clip_utf8.size() >= 3 &&
        static_cast<unsigned char>(g_clip_utf8[0]) == 0xEF &&
        static_cast<unsigned char>(g_clip_utf8[1]) == 0xBB &&
        static_cast<unsigned char>(g_clip_utf8[2]) == 0xBF) {
        g_clip_utf8.erase(0, 3);
    }

    // Normalize CRLF / CR -> LF cleanly for Dear ImGui
    std::string clean;
    clean.reserve(g_clip_utf8.size());
    for (size_t i = 0; i < g_clip_utf8.size(); ++i) {
        char c = g_clip_utf8[i];
        if (c == '\r') {
            if (i + 1 < g_clip_utf8.size() && g_clip_utf8[i + 1] == '\n') continue;
            clean.push_back('\n');
        } else {
            clean.push_back(c);
        }
    }
    g_clip_utf8.swap(clean);
    return g_clip_utf8.c_str();
}

inline void install_native_clipboard_handlers(SDL_Window* window = nullptr) {
    if (window) {
        SDL_SysWMinfo wm{};
        SDL_VERSION(&wm.version);
        if (SDL_GetWindowWMInfo(window, &wm)) {
            owner_hwnd() = wm.info.win.window;
        }
    }
    ImGuiPlatformIO& pio = ImGui::GetPlatformIO();
    pio.Platform_GetClipboardTextFn = win32_get_clipboard_text;
    pio.Platform_SetClipboardTextFn = win32_set_clipboard_text;
}

} // namespace isanc_clip
#else
#include <fcntl.h>
#include <sys/wait.h>
#include <unistd.h>

namespace isanc_clip {

// Mirror Linux clipboard to xclip/wl-copy (non-blocking) so copied keys persist after closing
// AND sync cleanly across Wayland <-> XWayland <-> Wine!
inline void linux_mirror_set_clipboard(const char* text) {
    if (!text) return;
    const size_t len = std::strlen(text);
    const char* cmds[][5] = {
        { "xclip", "-selection", "clipboard", "-i", nullptr },
        { "wl-copy", nullptr, nullptr, nullptr, nullptr },
    };
    for (int ci = 0; ci < 2; ++ci) {
        int fds[2];
        if (pipe(fds) != 0) continue;
        pid_t pid = fork();
        if (pid == 0) {
            // Double-fork so xclip/wl-copy daemon is reaped cleanly without zombies
            pid_t pid2 = fork();
            if (pid2 == 0) {
                dup2(fds[0], STDIN_FILENO);
                close(fds[0]);
                close(fds[1]);
                int devnull = open("/dev/null", O_RDWR);
                if (devnull >= 0) {
                    dup2(devnull, STDOUT_FILENO);
                    dup2(devnull, STDERR_FILENO);
                    close(devnull);
                }
                execvp(cmds[ci][0], const_cast<char* const*>(cmds[ci]));
                _exit(127);
            }
            _exit(0);
        } else if (pid > 0) {
            close(fds[0]);
            size_t off = 0;
            while (off < len) {
                ssize_t w = write(fds[1], text + off, len - off);
                if (w <= 0) break;
                off += static_cast<size_t>(w);
            }
            close(fds[1]);
            int st = 0;
            waitpid(pid, &st, 0);
        } else {
            close(fds[0]);
            close(fds[1]);
        }
    }
}

inline std::string linux_read_cmd_stdout(const char* cmd) {
    std::string out;
    FILE* f = popen(cmd, "r");
    if (!f) return out;
    char buf[512];
    while (size_t n = std::fread(buf, 1, sizeof(buf), f)) {
        out.append(buf, n);
        if (out.size() > 65536) break;
    }
    pclose(f);
    return out;
}

inline void linux_set_clipboard_text(ImGuiContext*, const char* text) {
    if (!text) text = "";
    SDL_SetClipboardText(text);
    linux_mirror_set_clipboard(text);
}

inline const char* linux_get_clipboard_text(ImGuiContext*) {
    static std::string g_clip;
    g_clip.clear();
    if (char* sdl_txt = SDL_GetClipboardText()) {
        if (sdl_txt[0] != '\0') g_clip = sdl_txt;
        SDL_free(sdl_txt);
    }
    if (g_clip.empty()) {
        g_clip = linux_read_cmd_stdout("xclip -selection clipboard -o 2>/dev/null");
    }
    if (g_clip.empty()) {
        g_clip = linux_read_cmd_stdout("wl-paste -n 2>/dev/null");
    }
    return g_clip.c_str();
}

inline void install_native_clipboard_handlers(SDL_Window* = nullptr) {
    ImGuiPlatformIO& pio = ImGui::GetPlatformIO();
    pio.Platform_GetClipboardTextFn = linux_get_clipboard_text;
    pio.Platform_SetClipboardTextFn = linux_set_clipboard_text;
}

} // namespace isanc_clip
#endif

namespace isanc_clip {

inline bool paste_into_buffer(char* dst, size_t dst_sz, bool strip_all_ws) {
    if (!dst || dst_sz == 0) return false;
    ImGui::ClearActiveID();
    const char* raw = ImGui::GetClipboardText();
    if (!raw || raw[0] == '\0') return false;

    std::string s(raw);
    if (s.size() >= 3 &&
        static_cast<unsigned char>(s[0]) == 0xEF &&
        static_cast<unsigned char>(s[1]) == 0xBB &&
        static_cast<unsigned char>(s[2]) == 0xBF) {
        s.erase(0, 3);
    }

    std::string out;
    out.reserve(s.size());
    if (strip_all_ws) {
        for (unsigned char c : s) {
            if (!std::isspace(c)) out.push_back(static_cast<char>(c));
        }
    } else {
        size_t a = 0;
        while (a < s.size() && std::isspace(static_cast<unsigned char>(s[a]))) ++a;
        size_t b = s.size();
        while (b > a && std::isspace(static_cast<unsigned char>(s[b - 1]))) --b;
        for (size_t i = a; i < b; ++i) {
            if (s[i] != '\r') out.push_back(s[i]);
        }
    }

    size_t n = out.size() < (dst_sz - 1) ? out.size() : (dst_sz - 1);
    if (n > 0) std::memcpy(dst, out.data(), n);
    dst[n] = '\0';
    return n > 0;
}

} // namespace isanc_clip
