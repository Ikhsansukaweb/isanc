#include "image_loader.h"
#include "isanc_core.h"

#ifdef _WIN32
#ifndef WIN32_LEAN_AND_MEAN
#define WIN32_LEAN_AND_MEAN
#endif
#ifndef NOMINMAX
#define NOMINMAX
#endif
#include <windows.h>
#endif
#include <GL/gl.h>

#ifndef GL_CLAMP_TO_EDGE
#define GL_CLAMP_TO_EDGE 0x812F
#endif

#include <cctype>
#include <cstdio>
#include <filesystem>
#include <vector>

static unsigned int upload_rgba_linear(int w, int h, const uint8_t* rgba) {
    GLint prev_tex = 0, prev_align = 4, prev_row_len = 0, prev_skip_pix = 0, prev_skip_rows = 0;
    glGetIntegerv(GL_TEXTURE_BINDING_2D, &prev_tex);
    glGetIntegerv(GL_UNPACK_ALIGNMENT, &prev_align);
    glGetIntegerv(GL_UNPACK_ROW_LENGTH, &prev_row_len);
    glGetIntegerv(GL_UNPACK_SKIP_PIXELS, &prev_skip_pix);
    glGetIntegerv(GL_UNPACK_SKIP_ROWS, &prev_skip_rows);

    GLuint tex = 0;
    glGenTextures(1, &tex);
    glBindTexture(GL_TEXTURE_2D, tex);
    glTexParameteri(GL_TEXTURE_2D, GL_TEXTURE_MIN_FILTER, GL_LINEAR);
    glTexParameteri(GL_TEXTURE_2D, GL_TEXTURE_MAG_FILTER, GL_NEAREST);
    glTexParameteri(GL_TEXTURE_2D, GL_TEXTURE_WRAP_S, GL_CLAMP_TO_EDGE);
    glTexParameteri(GL_TEXTURE_2D, GL_TEXTURE_WRAP_T, GL_CLAMP_TO_EDGE);
    glPixelStorei(GL_UNPACK_ALIGNMENT, 1);
    glPixelStorei(GL_UNPACK_ROW_LENGTH, 0);
    glPixelStorei(GL_UNPACK_SKIP_PIXELS, 0);
    glPixelStorei(GL_UNPACK_SKIP_ROWS, 0);
    glTexImage2D(GL_TEXTURE_2D, 0, GL_RGBA, w, h, 0, GL_RGBA, GL_UNSIGNED_BYTE, rgba);

    glPixelStorei(GL_UNPACK_ALIGNMENT, prev_align);
    glPixelStorei(GL_UNPACK_ROW_LENGTH, prev_row_len);
    glPixelStorei(GL_UNPACK_SKIP_PIXELS, prev_skip_pix);
    glPixelStorei(GL_UNPACK_SKIP_ROWS, prev_skip_rows);
    glBindTexture(GL_TEXTURE_2D, static_cast<GLuint>(prev_tex));
    return static_cast<unsigned int>(tex);
}

static bool load_embedded_png_texture(const char* name, UiTexture& out) {
    int32_t w = 0, h = 0;
    IsancBuffer buf = isanc_decode_embedded_png(name, &w, &h);
    if (!buf.ptr || w <= 0 || h <= 0) {
        if (buf.ptr) isanc_free_buffer(buf);
        return false;
    }
    free_ui_texture(out);
    out.width = w;
    out.height = h;
    out.gl_id = upload_rgba_linear(w, h, buf.ptr);
    isanc_free_buffer(buf);
    return out.gl_id != 0;
}

bool load_png_texture(const std::string& path, UiTexture& out) {
    int32_t w = 0, h = 0;
    IsancBuffer buf = isanc_decode_png_file(path.c_str(), &w, &h);
    if (!buf.ptr || w <= 0 || h <= 0) {
        if (buf.ptr) isanc_free_buffer(buf);
        return false;
    }
    free_ui_texture(out);
    out.width = w;
    out.height = h;
    out.gl_id = upload_rgba_linear(w, h, buf.ptr);
    isanc_free_buffer(buf);
    return out.gl_id != 0;
}

void free_ui_texture(UiTexture& tex) {
    if (tex.gl_id) {
        GLuint id = tex.gl_id;
        glDeleteTextures(1, &id);
        tex.gl_id = 0;
    }
    tex.width = 0;
    tex.height = 0;
}

void UiArtAssets::load(const std::string& asset_dir, const std::string& project_root) {
    // Load from embedded Rust binary assets first (100% standalone, zero external assets folder needed!)
    if (!load_embedded_png_texture("isanc_logo.png", logo)) {
        load_png_texture(asset_dir + "/images/isanc_logo.png", logo);
    }
    if (!load_embedded_png_texture("isanc_hero.png", hero_banner)) {
        load_png_texture(asset_dir + "/images/isanc_hero.png", hero_banner);
    }

    namespace fs = std::filesystem;
    std::error_code ec;
    if (!project_root.empty() && fs::exists(project_root + "/public/assets/mc-items", ec)) {
        items_dir = project_root + "/public/assets/mc-items";
    } else if (!asset_dir.empty() && fs::exists(asset_dir + "/mc-items", ec)) {
        items_dir = asset_dir + "/mc-items";
    }
}

static std::string normalize_item_key(const std::string& raw) {
    std::string s;
    s.reserve(raw.size());
    for (char c : raw) {
        if (c == ' ') s.push_back('_');
        else if (std::isspace(static_cast<unsigned char>(c))) continue;
        else s.push_back(static_cast<char>(std::tolower(static_cast<unsigned char>(c))));
    }
    if (s.rfind("minecraft:", 0) == 0) s = s.substr(10);
    if (s.rfind("item.", 0) == 0) s = s.substr(5);
    return s;
}

static bool try_load_item_variants(const std::string& items_dir, const std::string& key, UiTexture& out) {
    namespace fs = std::filesystem;
    std::error_code ec;
    auto try_key = [&](const std::string& k) -> bool {
        if (k.empty()) return false;
        std::string p = items_dir + "/" + k + ".png";
        return fs::exists(p, ec) && load_png_texture(p, out);
    };
    if (try_key(key)) return true;

    std::string k = key;
    if (k.rfind("lit_", 0) == 0 && try_key(k.substr(4))) return true;
    if (k.rfind("waxed_", 0) == 0 && try_key(k.substr(6))) return true;
    if (k.rfind("hard_", 0) == 0 && try_key(k.substr(5))) return true;

    auto replace_suffix = [&](const std::string& suf, const std::string& repl) -> bool {
        if (k.size() > suf.size() && k.compare(k.size() - suf.size(), suf.size(), suf) == 0) {
            return try_key(k.substr(0, k.size() - suf.size()) + repl);
        }
        return false;
    };
    if (replace_suffix("_wall_sign", "_sign")) return true;
    if (replace_suffix("_standing_sign", "_sign")) return true;
    if (replace_suffix("_double_slab", "")) return true;
    if (replace_suffix("_double_slab", "_planks")) return true;
    if (replace_suffix("_double_slab", "_slab")) return true;
    return false;
}

const UiTexture* UiArtAssets::get_item_icon(const std::string& item_name) {
    if (items_dir.empty() || item_name.empty()) return nullptr;
    std::string key = normalize_item_key(item_name);
    if (key.empty()) return nullptr;

    auto it = item_cache.find(key);
    if (it != item_cache.end()) {
        return it->second.gl_id ? &it->second : nullptr;
    }

    UiTexture tex;
    try_load_item_variants(items_dir, key, tex);
    auto [ins, ok] = item_cache.emplace(std::move(key), tex);
    return ins->second.gl_id ? &ins->second : nullptr;
}

void UiArtAssets::shutdown() {
    free_ui_texture(logo);
    free_ui_texture(hero_banner);
    for (auto& kv : item_cache) {
        free_ui_texture(kv.second);
    }
    item_cache.clear();
}
