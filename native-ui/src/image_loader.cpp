#include "image_loader.h"

#include <GL/gl.h>
#include <png.h>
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

bool load_png_texture(const std::string& path, UiTexture& out) {
    FILE* fp = std::fopen(path.c_str(), "rb");
    if (!fp) return false;

    png_structp png = png_create_read_struct(PNG_LIBPNG_VER_STRING, nullptr, nullptr, nullptr);
    if (!png) {
        std::fclose(fp);
        return false;
    }
    png_infop info = png_create_info_struct(png);
    if (!info || setjmp(png_jmpbuf(png))) {
        png_destroy_read_struct(&png, &info, nullptr);
        std::fclose(fp);
        return false;
    }

    png_init_io(png, fp);
    png_read_info(png, info);

    int w = static_cast<int>(png_get_image_width(png, info));
    int h = static_cast<int>(png_get_image_height(png, info));
    png_byte color_type = png_get_color_type(png, info);
    png_byte bit_depth = png_get_bit_depth(png, info);

    if (bit_depth == 16) png_set_strip_16(png);
    if (color_type == PNG_COLOR_TYPE_PALETTE) png_set_palette_to_rgb(png);
    if (color_type == PNG_COLOR_TYPE_GRAY && bit_depth < 8) png_set_expand_gray_1_2_4_to_8(png);
    if (png_get_valid(png, info, PNG_INFO_tRNS)) png_set_tRNS_to_alpha(png);
    if (color_type == PNG_COLOR_TYPE_RGB || color_type == PNG_COLOR_TYPE_GRAY ||
        color_type == PNG_COLOR_TYPE_PALETTE) {
        png_set_filler(png, 0xFF, PNG_FILLER_AFTER);
    }
    if (color_type == PNG_COLOR_TYPE_GRAY || color_type == PNG_COLOR_TYPE_GRAY_ALPHA) {
        png_set_gray_to_rgb(png);
    }
    png_read_update_info(png, info);

    std::vector<uint8_t> rgba(static_cast<size_t>(w) * static_cast<size_t>(h) * 4);
    std::vector<png_bytep> rows(static_cast<size_t>(h));
    for (int y = 0; y < h; ++y) {
        rows[y] = rgba.data() + static_cast<size_t>(y) * static_cast<size_t>(w) * 4;
    }
    png_read_image(png, rows.data());
    png_destroy_read_struct(&png, &info, nullptr);
    std::fclose(fp);

    free_ui_texture(out);
    out.width = w;
    out.height = h;
    out.gl_id = upload_rgba_linear(w, h, rgba.data());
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
    load_png_texture(asset_dir + "/images/isanc_logo.png", logo);
    load_png_texture(asset_dir + "/images/isanc_hero.png", hero_banner);

    namespace fs = std::filesystem;
    if (!project_root.empty() && fs::exists(project_root + "/public/assets/mc-items")) {
        items_dir = project_root + "/public/assets/mc-items";
    } else if (fs::exists(asset_dir + "/mc-items")) {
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
    auto try_key = [&](const std::string& k) -> bool {
        if (k.empty()) return false;
        std::string p = items_dir + "/" + k + ".png";
        return fs::exists(p) && load_png_texture(p, out);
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
