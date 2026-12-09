#pragma once

#include <string>
#include <unordered_map>

struct UiTexture {
    unsigned int gl_id = 0;
    int width = 0;
    int height = 0;
};

struct UiArtAssets {
    UiTexture logo;
    UiTexture hero_banner;
    std::string items_dir;
    std::unordered_map<std::string, UiTexture> item_cache;

    void load(const std::string& asset_dir, const std::string& project_root = "");
    const UiTexture* get_item_icon(const std::string& item_name);
    void shutdown();
};

bool load_png_texture(const std::string& path, UiTexture& out);
void free_ui_texture(UiTexture& tex);
