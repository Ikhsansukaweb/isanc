#pragma once

#include "imgui.h"
#include "imgui_internal.h"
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

namespace isanc_clip {

inline bool open_clipboard_with_retry() {
    for (int attempt = 0; attempt < 15; ++attempt) {
        if (OpenClipboard(nullptr)) {
            return true;
        }
        Sleep(5);
    }
    return false;
}

inline void win32_set_clipboard_text(ImGuiContext*, const char* text) {
    if (!text) text = "";
    if (!open_clipboard_with_retry()) return;

    EmptyClipboard();

    int wlen = MultiByteToWideChar(CP_UTF8, 0, text, -1, nullptr, 0);
    if (wlen > 0) {
        HGLOBAL hMem = GlobalAlloc(GMEM_MOVEABLE, static_cast<SIZE_T>(wlen) * sizeof(wchar_t));
        if (hMem) {
            wchar_t* dst = static_cast<wchar_t*>(GlobalLock(hMem));
            if (dst) {
                MultiByteToWideChar(CP_UTF8, 0, text, -1, dst, wlen);
                dst[wlen - 1] = L'\0';
                GlobalUnlock(hMem);
                if (!SetClipboardData(CF_UNICODETEXT, hMem)) {
                    GlobalFree(hMem);
                }
            } else {
                GlobalFree(hMem);
            }
        }
    }
    CloseClipboard();
}

inline const char* win32_get_clipboard_text(ImGuiContext*) {
    static std::string g_clip_utf8;
    g_clip_utf8.clear();

    if (!open_clipboard_with_retry()) {
        return nullptr;
    }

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
    } else if (IsClipboardFormatAvailable(CF_TEXT)) {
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

inline void install_native_clipboard_handlers() {
    ImGuiPlatformIO& pio = ImGui::GetPlatformIO();
    pio.Platform_GetClipboardTextFn = win32_get_clipboard_text;
    pio.Platform_SetClipboardTextFn = win32_set_clipboard_text;
}

} // namespace isanc_clip
#else
namespace isanc_clip {
inline void install_native_clipboard_handlers() {
    // Linux uses SDL2 X11/Wayland clipboard handlers already registered by ImGui_ImplSDL2
}
} // namespace isanc_clip
#endif

namespace isanc_clip {

inline bool paste_into_buffer(char* dst, size_t dst_sz, bool strip_all_ws) {
    if (!dst || dst_sz == 0) return false;
    ImGui::ClearActiveID();
    const char* raw = ImGui::GetClipboardText();
    if (!raw) return false;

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
