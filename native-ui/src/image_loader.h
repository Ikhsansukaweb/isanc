#pragma once

#include <string>

struct UiTexture {
    unsigned int gl_id = 0;
    int width = 0;
    int height = 0;
};

struct UiArtAssets {
    UiTexture logo;
    UiTexture hero_banner;

    void load(const std::string& asset_dir);
    void shutdown();
};

bool load_png_texture(const std::string& path, UiTexture& out);
void free_ui_texture(UiTexture& tex);
