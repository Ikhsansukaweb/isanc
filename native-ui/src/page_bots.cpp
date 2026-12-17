#include "app_state.h"
#include "net_client.h"
#include "sfx_engine.h"
#include "theme.h"
#include "world_renderer_3d.h"
#include "imgui.h"
#include <algorithm>
#include <cctype>
#include <cmath>
#include <cstdio>
#include <cstring>
#include <sstream>

static WorldRenderer3D g_world3d_renderer;

static std::string to_lower(const std::string& s) {
    std::string out = s;
    for (char& c : out) c = static_cast<char>(std::tolower(static_cast<unsigned char>(c)));
    return out;
}

static std::string trim_ws(const std::string& s) {
    size_t a = s.find_first_not_of(" \t\r\n");
    if (a == std::string::npos) return "";
    size_t b = s.find_last_not_of(" \t\r\n");
    return s.substr(a, b - a + 1);
}

static bool is_banned(const BotSnapshot& b) {
    std::string k = to_lower(b.kickReason + " " + b.error + " " + b.status);
    return k.find("ban") != std::string::npos;
}

static ImVec4 status_col(const BotSnapshot& b) {
    if (is_banned(b)) return g_theme.danger;
    if (b.status == "spawned") return g_theme.online;
    if (b.status == "connecting" || b.status == "awaiting_auth" || b.status == "authenticated" || b.status == "joined") {
        return g_theme.warning;
    }
    if (b.status == "kicked" || b.status == "error") return g_theme.danger;
    return g_theme.text_muted;
}

static std::string fmt_money(int64_t v) {
    if (v >= 1000000000LL) {
        char buf[32]; std::snprintf(buf, sizeof(buf), "$ %.2fB", v / 1e9); return buf;
    }
    if (v >= 1000000LL) {
        char buf[32]; std::snprintf(buf, sizeof(buf), "$ %.2fM", v / 1e6); return buf;
    }
    if (v >= 1000LL) {
        char buf[32]; std::snprintf(buf, sizeof(buf), "$ %.1fK", v / 1e3); return buf;
    }
    return "$ " + std::to_string(v);
}

static ImVec4 item_category_color(const std::string& lc_name) {
    if (lc_name.find("diamond") != std::string::npos) return ImVec4(0.22f, 0.85f, 0.96f, 1.0f);
    if (lc_name.find("emerald") != std::string::npos || lc_name.find("slime") != std::string::npos) return ImVec4(0.16f, 0.86f, 0.48f, 1.0f);
    if (lc_name.find("netherite") != std::string::npos || lc_name.find("obsidian") != std::string::npos) return ImVec4(0.56f, 0.44f, 0.72f, 1.0f);
    if (lc_name.find("gold") != std::string::npos || lc_name.find("totem") != std::string::npos || lc_name.find("blaze") != std::string::npos) return ImVec4(0.98f, 0.76f, 0.16f, 1.0f);
    if (lc_name.find("redstone") != std::string::npos || lc_name.find("apple") != std::string::npos || lc_name.find("beef") != std::string::npos) return ImVec4(0.94f, 0.34f, 0.34f, 1.0f);
    if (lc_name.find("iron") != std::string::npos || lc_name.find("quartz") != std::string::npos) return ImVec4(0.84f, 0.88f, 0.93f, 1.0f);
    if (lc_name.find("copper") != std::string::npos || lc_name.find("chest") != std::string::npos || lc_name.find("oak") != std::string::npos || lc_name.find("bread") != std::string::npos) return ImVec4(0.88f, 0.56f, 0.28f, 1.0f);
    if (lc_name.find("amethyst") != std::string::npos || lc_name.find("shulker") != std::string::npos || lc_name.find("potion") != std::string::npos) return ImVec4(0.74f, 0.46f, 0.96f, 1.0f);
    if (lc_name.find("cobble") != std::string::npos || lc_name.find("stone") != std::string::npos || lc_name.find("deepslate") != std::string::npos) return ImVec4(0.56f, 0.62f, 0.72f, 1.0f);
    return ImVec4(0.45f, 0.74f, 0.92f, 1.0f);
}

static void draw_vector_item_icon(ImDrawList* dl, ImVec2 c, float r, const std::string& item_name) {
    std::string lc = to_lower(item_name);
    ImVec4 base = item_category_color(lc);
    ImU32 col_main = ImGui::GetColorU32(base);
    ImU32 col_hi = ImGui::GetColorU32(ImVec4(std::min(1.0f, base.x + 0.28f), std::min(1.0f, base.y + 0.28f), std::min(1.0f, base.z + 0.28f), 1.0f));
    ImU32 col_dark = ImGui::GetColorU32(ImVec4(base.x * 0.48f, base.y * 0.48f, base.z * 0.48f, 1.0f));
    ImU32 col_wood = IM_COL32(166, 108, 56, 255);
    ImU32 col_wood_hi = IM_COL32(206, 146, 86, 255);
    ImU32 col_ink = IM_COL32(10, 12, 18, 240);

    if (lc.find("pickaxe") != std::string::npos) {
        // Chunky cartoon pickaxe with outlined handle, curved double blade & specular shine
        dl->AddLine(ImVec2(c.x - r * 0.68f, c.y + r * 0.72f), ImVec2(c.x + r * 0.36f, c.y - r * 0.36f), col_ink, 5.4f);
        dl->AddLine(ImVec2(c.x - r * 0.68f, c.y + r * 0.72f), ImVec2(c.x + r * 0.36f, c.y - r * 0.36f), col_wood, 3.0f);
        dl->AddCircleFilled(ImVec2(c.x - r * 0.68f, c.y + r * 0.72f), 2.3f, col_wood_hi);
        ImVec2 h[5] = {
            ImVec2(c.x - r * 0.38f, c.y - r * 0.86f),
            ImVec2(c.x + r * 0.56f, c.y - r * 0.78f),
            ImVec2(c.x + r * 0.86f, c.y + r * 0.34f),
            ImVec2(c.x + r * 0.42f, c.y - r * 0.08f),
            ImVec2(c.x + r * 0.10f, c.y - r * 0.42f)
        };
        dl->AddTriangleFilled(h[0], h[1], h[4], col_main);
        dl->AddQuadFilled(h[1], h[2], h[3], h[4], col_dark);
        dl->AddLine(h[0], h[1], col_hi, 2.2f);
        dl->AddLine(h[1], h[2], col_hi, 2.2f);
        dl->AddCircleFilled(ImVec2(c.x + r * 0.50f, c.y - r * 0.66f), 2.0f, IM_COL32(255, 255, 255, 220));
    } else if (lc.find("sword") != std::string::npos || lc.find("blade") != std::string::npos) {
        dl->AddLine(ImVec2(c.x - r * 0.72f, c.y + r * 0.72f), ImVec2(c.x + r * 0.76f, c.y - r * 0.76f), col_ink, 6.8f);
        dl->AddLine(ImVec2(c.x - r * 0.22f, c.y + r * 0.22f), ImVec2(c.x + r * 0.72f, c.y - r * 0.72f), col_main, 4.4f);
        dl->AddLine(ImVec2(c.x - r * 0.14f, c.y + r * 0.14f), ImVec2(c.x + r * 0.68f, c.y - r * 0.68f), col_hi, 1.6f);
        dl->AddLine(ImVec2(c.x - r * 0.48f, c.y - r * 0.04f), ImVec2(c.x + r * 0.04f, c.y + r * 0.48f), IM_COL32(248, 200, 72, 255), 3.6f);
        dl->AddLine(ImVec2(c.x - r * 0.68f, c.y + r * 0.68f), ImVec2(c.x - r * 0.26f, c.y + r * 0.26f), col_wood, 3.2f);
        dl->AddCircleFilled(ImVec2(c.x - r * 0.70f, c.y + r * 0.70f), 2.6f, IM_COL32(248, 200, 72, 255));
    } else if (lc.find("axe") != std::string::npos || lc.find("shovel") != std::string::npos || lc.find("hoe") != std::string::npos) {
        dl->AddLine(ImVec2(c.x - r * 0.62f, c.y + r * 0.74f), ImVec2(c.x + r * 0.42f, c.y - r * 0.42f), col_ink, 5.2f);
        dl->AddLine(ImVec2(c.x - r * 0.62f, c.y + r * 0.74f), ImVec2(c.x + r * 0.42f, c.y - r * 0.42f), col_wood, 3.0f);
        dl->AddRectFilled(ImVec2(c.x - r * 0.06f, c.y - r * 0.80f), ImVec2(c.x + r * 0.78f, c.y - r * 0.04f), col_main, 5.0f);
        dl->AddRectFilled(ImVec2(c.x + r * 0.06f, c.y - r * 0.70f), ImVec2(c.x + r * 0.68f, c.y - r * 0.46f), col_hi, 3.0f);
        dl->AddRect(ImVec2(c.x - r * 0.06f, c.y - r * 0.80f), ImVec2(c.x + r * 0.78f, c.y - r * 0.04f), col_ink, 5.0f, 0, 1.5f);
    } else if (lc.find("diamond") != std::string::npos || lc.find("emerald") != std::string::npos ||
               lc.find("amethyst") != std::string::npos || lc.find("quartz") != std::string::npos ||
               lc.find("crystal") != std::string::npos || lc.find("prismarine") != std::string::npos) {
        ImVec2 gem[6] = {
            ImVec2(c.x - r * 0.46f, c.y - r * 0.72f),
            ImVec2(c.x + r * 0.46f, c.y - r * 0.72f),
            ImVec2(c.x + r * 0.84f, c.y - r * 0.14f),
            ImVec2(c.x, c.y + r * 0.86f),
            ImVec2(c.x - r * 0.84f, c.y - r * 0.14f),
            ImVec2(c.x - r * 0.46f, c.y - r * 0.72f)
        };
        dl->AddConvexPolyFilled(gem, 5, col_main);
        dl->AddTriangleFilled(gem[0], gem[1], ImVec2(c.x, c.y - r * 0.12f), col_hi);
        dl->AddTriangleFilled(gem[2], gem[3], ImVec2(c.x, c.y - r * 0.12f), col_dark);
        dl->AddPolyline(gem, 6, col_ink, ImDrawFlags_None, 1.6f);
        dl->AddCircleFilled(ImVec2(c.x - r * 0.25f, c.y - r * 0.42f), 2.1f, IM_COL32(255, 255, 255, 230));
    } else if (lc.find("ingot") != std::string::npos || lc.find("scrap") != std::string::npos) {
        ImVec2 bar[4] = {
            ImVec2(c.x - r * 0.66f, c.y + r * 0.20f),
            ImVec2(c.x - r * 0.26f, c.y - r * 0.50f),
            ImVec2(c.x + r * 0.68f, c.y - r * 0.22f),
            ImVec2(c.x + r * 0.30f, c.y + r * 0.52f)
        };
        dl->AddQuadFilled(bar[0], bar[1], bar[2], bar[3], col_main);
        dl->AddLine(bar[1], bar[2], col_hi, 2.4f);
        dl->AddQuad(bar[0], bar[1], bar[2], bar[3], col_ink, 1.5f);
    } else if (lc.find("apple") != std::string::npos || lc.find("bread") != std::string::npos ||
               lc.find("steak") != std::string::npos || lc.find("beef") != std::string::npos ||
               lc.find("pork") != std::string::npos || lc.find("carrot") != std::string::npos ||
               lc.find("cookie") != std::string::npos || lc.find("melon") != std::string::npos) {
        dl->AddCircleFilled(ImVec2(c.x, c.y + r * 0.08f), r * 0.68f, col_main, 20);
        dl->AddCircleFilled(ImVec2(c.x - r * 0.22f, c.y - r * 0.16f), r * 0.24f, col_hi, 14);
        dl->AddCircle(ImVec2(c.x, c.y + r * 0.08f), r * 0.68f, col_ink, 20, 1.5f);
        dl->AddLine(ImVec2(c.x, c.y - r * 0.54f), ImVec2(c.x + r * 0.18f, c.y - r * 0.88f), IM_COL32(74, 222, 128, 255), 2.2f);
    } else if (lc.find("chest") != std::string::npos || lc.find("shulker") != std::string::npos || lc.find("barrel") != std::string::npos) {
        ImVec2 bmin(c.x - r * 0.72f, c.y - r * 0.56f), bmax(c.x + r * 0.72f, c.y + r * 0.64f);
        dl->AddRectFilled(bmin, bmax, col_main, 4.5f);
        dl->AddRectFilled(bmin, ImVec2(bmax.x, c.y - r * 0.10f), col_hi, 4.5f, ImDrawFlags_RoundCornersTop);
        dl->AddLine(ImVec2(bmin.x, c.y - r * 0.10f), ImVec2(bmax.x, c.y - r * 0.10f), col_ink, 2.0f);
        dl->AddRectFilled(ImVec2(c.x - r * 0.16f, c.y - r * 0.24f), ImVec2(c.x + r * 0.16f, c.y + r * 0.16f), IM_COL32(253, 224, 71, 255), 2.5f);
        dl->AddRect(bmin, bmax, col_ink, 4.5f, 0, 1.5f);
    } else {
        // Layered 3D Isometric Voxel Block with subtle top/side specular contrast
        ImVec2 top(c.x, c.y - r * 0.80f);
        ImVec2 left_t(c.x - r * 0.74f, c.y - r * 0.34f);
        ImVec2 right_t(c.x + r * 0.74f, c.y - r * 0.34f);
        ImVec2 mid(c.x, c.y + r * 0.12f);
        ImVec2 left_b(c.x - r * 0.74f, c.y + r * 0.46f);
        ImVec2 right_b(c.x + r * 0.74f, c.y + r * 0.46f);
        ImVec2 bot(c.x, c.y + r * 0.86f);

        dl->AddQuadFilled(top, right_t, mid, left_t, col_hi);
        dl->AddQuadFilled(left_t, mid, bot, left_b, col_main);
        dl->AddQuadFilled(mid, right_t, right_b, bot, col_dark);
        dl->AddLine(left_t, mid, IM_COL32(255, 255, 255, 55), 1.2f);
        dl->AddLine(mid, right_t, IM_COL32(255, 255, 255, 45), 1.2f);
        dl->AddLine(mid, bot, col_ink, 1.2f);
        ImVec2 poly[7] = { top, right_t, right_b, bot, left_b, left_t, top };
        dl->AddPolyline(poly, 7, col_ink, ImDrawFlags_None, 1.5f);
    }
}

enum class VecGlyph {
    MoveUp, MoveDown, MoveLeft, MoveRight,
    Jump, Sneak, Sprint,
    LookUp, LookDown, LookLeft, LookRight,
    Attack, Place, UseItem
};

static void draw_vec_glyph(ImDrawList* dl, ImVec2 c, float r, VecGlyph g, ImU32 fg, ImU32 acc) {
    ImU32 ink = IM_COL32(10, 12, 18, 220);
    switch (g) {
        case VecGlyph::MoveUp: {
            ImVec2 pts[4] = { ImVec2(c.x, c.y - r * 0.68f), ImVec2(c.x + r * 0.68f, c.y + r * 0.48f), ImVec2(c.x - r * 0.68f, c.y + r * 0.48f), ImVec2(c.x, c.y - r * 0.68f) };
            dl->AddTriangleFilled(pts[0], pts[1], pts[2], fg);
            dl->AddPolyline(pts, 4, ink, ImDrawFlags_None, 1.4f);
            break;
        }
        case VecGlyph::MoveDown: {
            ImVec2 pts[4] = { ImVec2(c.x - r * 0.68f, c.y - r * 0.48f), ImVec2(c.x + r * 0.68f, c.y - r * 0.48f), ImVec2(c.x, c.y + r * 0.68f), ImVec2(c.x - r * 0.68f, c.y - r * 0.48f) };
            dl->AddTriangleFilled(pts[0], pts[1], pts[2], fg);
            dl->AddPolyline(pts, 4, ink, ImDrawFlags_None, 1.4f);
            break;
        }
        case VecGlyph::MoveLeft: {
            ImVec2 pts[4] = { ImVec2(c.x - r * 0.65f, c.y), ImVec2(c.x + r * 0.50f, c.y - r * 0.68f), ImVec2(c.x + r * 0.50f, c.y + r * 0.68f), ImVec2(c.x - r * 0.65f, c.y) };
            dl->AddTriangleFilled(pts[0], pts[1], pts[2], fg);
            dl->AddPolyline(pts, 4, ink, ImDrawFlags_None, 1.4f);
            break;
        }
        case VecGlyph::MoveRight: {
            ImVec2 pts[4] = { ImVec2(c.x + r * 0.65f, c.y), ImVec2(c.x - r * 0.50f, c.y + r * 0.68f), ImVec2(c.x - r * 0.50f, c.y - r * 0.68f), ImVec2(c.x + r * 0.65f, c.y) };
            dl->AddTriangleFilled(pts[0], pts[1], pts[2], fg);
            dl->AddPolyline(pts, 4, ink, ImDrawFlags_None, 1.4f);
            break;
        }
        case VecGlyph::Jump: {
            // Upward leap arrow + solid landing pad base
            dl->AddTriangleFilled(ImVec2(c.x, c.y - r * 0.84f), ImVec2(c.x + r * 0.58f, c.y - r * 0.16f), ImVec2(c.x - r * 0.58f, c.y - r * 0.16f), acc);
            dl->AddRectFilled(ImVec2(c.x - r * 0.22f, c.y - r * 0.20f), ImVec2(c.x + r * 0.22f, c.y + r * 0.36f), acc, 2.0f);
            dl->AddRectFilled(ImVec2(c.x - r * 0.72f, c.y + r * 0.54f), ImVec2(c.x + r * 0.72f, c.y + r * 0.80f), fg, 3.0f);
            break;
        }
        case VecGlyph::Sneak: {
            // Double down crouch chevrons over base bar
            dl->AddLine(ImVec2(c.x - r * 0.56f, c.y - r * 0.52f), ImVec2(c.x, c.y - r * 0.04f), fg, 2.4f);
            dl->AddLine(ImVec2(c.x + r * 0.56f, c.y - r * 0.52f), ImVec2(c.x, c.y - r * 0.04f), fg, 2.4f);
            dl->AddLine(ImVec2(c.x - r * 0.56f, c.y - r * 0.04f), ImVec2(c.x, c.y + r * 0.44f), acc, 2.4f);
            dl->AddLine(ImVec2(c.x + r * 0.56f, c.y - r * 0.04f), ImVec2(c.x, c.y + r * 0.44f), acc, 2.4f);
            dl->AddRectFilled(ImVec2(c.x - r * 0.70f, c.y + r * 0.58f), ImVec2(c.x + r * 0.70f, c.y + r * 0.80f), fg, 3.0f);
            break;
        }
        case VecGlyph::Sprint: {
            // Sharp lightning bolt speed icon
            ImVec2 top_t[3] = {
                ImVec2(c.x + r * 0.22f, c.y - r * 0.84f),
                ImVec2(c.x - r * 0.54f, c.y + r * 0.06f),
                ImVec2(c.x + r * 0.08f, c.y + r * 0.06f)
            };
            ImVec2 bot_t[3] = {
                ImVec2(c.x - r * 0.06f, c.y - r * 0.04f),
                ImVec2(c.x + r * 0.54f, c.y - r * 0.04f),
                ImVec2(c.x - r * 0.22f, c.y + r * 0.86f)
            };
            dl->AddTriangleFilled(top_t[0], top_t[1], top_t[2], fg);
            dl->AddTriangleFilled(bot_t[0], bot_t[1], bot_t[2], acc);
            break;
        }
        case VecGlyph::LookUp: {
            dl->AddLine(ImVec2(c.x, c.y + r * 0.70f), ImVec2(c.x, c.y - r * 0.56f), fg, 2.6f);
            dl->AddLine(ImVec2(c.x - r * 0.50f, c.y - r * 0.14f), ImVec2(c.x, c.y - r * 0.64f), acc, 2.8f);
            dl->AddLine(ImVec2(c.x + r * 0.50f, c.y - r * 0.14f), ImVec2(c.x, c.y - r * 0.64f), acc, 2.8f);
            break;
        }
        case VecGlyph::LookDown: {
            dl->AddLine(ImVec2(c.x, c.y - r * 0.70f), ImVec2(c.x, c.y + r * 0.56f), fg, 2.6f);
            dl->AddLine(ImVec2(c.x - r * 0.50f, c.y + r * 0.14f), ImVec2(c.x, c.y + r * 0.64f), acc, 2.8f);
            dl->AddLine(ImVec2(c.x + r * 0.50f, c.y + r * 0.14f), ImVec2(c.x, c.y + r * 0.64f), acc, 2.8f);
            break;
        }
        case VecGlyph::LookLeft: {
            dl->PathArcTo(c, r * 0.58f, 0.4f, 4.9f, 16);
            dl->PathStroke(fg, 0, 2.6f);
            dl->AddTriangleFilled(ImVec2(c.x - r * 0.78f, c.y - r * 0.10f), ImVec2(c.x - r * 0.30f, c.y - r * 0.56f), ImVec2(c.x - r * 0.28f, c.y + r * 0.12f), acc);
            break;
        }
        case VecGlyph::LookRight: {
            dl->PathArcTo(c, r * 0.58f, 1.4f, 5.9f, 16);
            dl->PathStroke(fg, 0, 2.6f);
            dl->AddTriangleFilled(ImVec2(c.x + r * 0.78f, c.y - r * 0.10f), ImVec2(c.x + r * 0.28f, c.y - r * 0.56f), ImVec2(c.x + r * 0.30f, c.y + r * 0.12f), acc);
            break;
        }
        case VecGlyph::Attack: {
            dl->AddLine(ImVec2(c.x - r * 0.62f, c.y + r * 0.62f), ImVec2(c.x + r * 0.64f, c.y - r * 0.64f), fg, 3.2f);
            dl->AddLine(ImVec2(c.x - r * 0.42f, c.y + r * 0.04f), ImVec2(c.x + r * 0.04f, c.y + r * 0.42f), acc, 2.8f);
            break;
        }
        case VecGlyph::Place: {
            ImVec2 top(c.x, c.y - r * 0.68f), lt(c.x - r * 0.60f, c.y - r * 0.30f), rt(c.x + r * 0.60f, c.y - r * 0.30f);
            ImVec2 mid(c.x, c.y + r * 0.08f), lb(c.x - r * 0.60f, c.y + r * 0.38f), rb(c.x + r * 0.60f, c.y + r * 0.38f), bot(c.x, c.y + r * 0.74f);
            dl->AddQuadFilled(top, rt, mid, lt, fg);
            dl->AddQuadFilled(lt, mid, bot, lb, acc);
            dl->AddQuadFilled(mid, rt, rb, bot, IM_COL32(30, 40, 60, 220));
            break;
        }
        case VecGlyph::UseItem: {
            dl->AddCircleFilled(c, r * 0.26f, acc, 14);
            dl->AddLine(ImVec2(c.x, c.y - r * 0.74f), ImVec2(c.x, c.y + r * 0.74f), fg, 2.2f);
            dl->AddLine(ImVec2(c.x - r * 0.74f, c.y), ImVec2(c.x + r * 0.74f, c.y), fg, 2.2f);
            break;
        }
    }
}

static bool draw_vec_icon_tile(const char* id, VecGlyph glyph, const char* tooltip, ImVec2 size, bool accent_bg = false) {
    ImVec2 p = ImGui::GetCursorScreenPos();
    bool clicked = ImGui::InvisibleButton(id, size);
    bool hov = ImGui::IsItemHovered();
    bool act = ImGui::IsItemActive();
    ImDrawList* dl = ImGui::GetWindowDrawList();

    ImVec4 fill = accent_bg ? g_theme.accent : ImVec4(0.115f, 0.135f, 0.195f, 1.0f);
    if (act) fill = accent_bg ? g_theme.accent_dim : g_theme.accent_dim;
    else if (hov) fill = accent_bg ? g_theme.accent_hover : ImVec4(0.165f, 0.195f, 0.275f, 1.0f);

    ImVec2 pmax(p.x + size.x, p.y + size.y);
    dl->AddRectFilled(p, pmax, ImGui::GetColorU32(fill), 9.0f);
    dl->AddRect(p, pmax, ImGui::GetColorU32((hov || accent_bg) ? g_theme.accent : g_theme.border), 9.0f, 0, (hov || accent_bg) ? 1.6f : 1.0f);

    ImU32 fg = IM_COL32(248, 250, 252, 255);
    ImU32 acc = accent_bg ? IM_COL32(255, 255, 255, 255) : ImGui::GetColorU32(g_theme.accent_hover);
    draw_vec_glyph(dl, ImVec2(p.x + size.x * 0.5f, p.y + size.y * 0.5f), std::min(size.x, size.y) * 0.34f, glyph, fg, acc);

    if (hov && tooltip && tooltip[0]) ImGui::SetTooltip("%s", tooltip);
    return clicked;
}

static bool draw_inventory_slot_box(UiState& ui, const char* id, const InvSlot& sl, ImVec2 size, bool highlighted, const char* empty_label = nullptr) {
    ImVec2 p = ImGui::GetCursorScreenPos();
    bool clicked = ImGui::InvisibleButton(id, size);
    bool hovered = ImGui::IsItemHovered();
    ImDrawList* dl = ImGui::GetWindowDrawList();

    float rad = 9.0f;
    ImVec4 cat = sl.empty ? ImVec4(0.14f, 0.17f, 0.24f, 1.0f) : item_category_color(to_lower(sl.name));
    ImVec4 bg_col = sl.empty
        ? ImVec4(0.055f, 0.062f, 0.090f, 0.96f)
        : ImVec4(0.082f + cat.x * 0.09f, 0.094f + cat.y * 0.09f, 0.130f + cat.z * 0.09f, 0.98f);
    if (highlighted) {
        bg_col = ImVec4(bg_col.x * 0.65f + g_theme.accent_dim.x * 0.55f,
                        bg_col.y * 0.65f + g_theme.accent_dim.y * 0.55f,
                        bg_col.z * 0.65f + g_theme.accent_dim.z * 0.55f, 1.0f);
    }

    ImVec2 p_max(p.x + size.x, p.y + size.y);
    dl->AddRectFilled(p, p_max, ImGui::GetColorU32(bg_col), rad);

    if (sl.empty) {
        dl->AddRect(ImVec2(p.x + 2, p.y + 2), ImVec2(p_max.x - 2, p_max.y - 2), IM_COL32(255, 255, 255, 10), rad - 1.5f);
        if (empty_label && empty_label[0]) {
            ImFont* f = g_fonts.regular ? g_fonts.regular : ImGui::GetFont();
            ImVec2 ts = f->CalcTextSizeA(11.0f, size.x - 6.0f, 0.0f, empty_label);
            dl->AddText(f, 11.0f,
                        ImVec2(p.x + (size.x - ts.x) * 0.5f, p.y + (size.y - ts.y) * 0.5f),
                        IM_COL32(150, 165, 190, 120), empty_label);
        }
    } else {
        dl->AddLine(ImVec2(p.x + 8, p.y + 2), ImVec2(p_max.x - 8, p.y + 2), IM_COL32(255, 255, 255, 36), 1.5f);

        const UiTexture* tex = ui.art.get_item_icon(sl.name);
        if (tex && tex->gl_id != 0) {
            float icon_sz = std::clamp(std::min(size.x, size.y) * 0.66f, 24.0f, 40.0f);
            float cy_off = (sl.durability >= 0 && sl.max_durability > 0) ? -2.0f : 0.0f;
            ImVec2 im_min(p.x + (size.x - icon_sz) * 0.5f, p.y + (size.y - icon_sz) * 0.5f + cy_off);
            ImVec2 im_max(im_min.x + icon_sz, im_min.y + icon_sz);
            dl->AddImage(
                ImTextureRef(static_cast<ImTextureID>(tex->gl_id)),
                im_min, im_max
            );
        } else {
            float icon_r = std::min(size.x, size.y) * 0.25f;
            draw_vector_item_icon(dl, ImVec2(p.x + size.x * 0.5f, p.y + size.y * 0.44f), icon_r, sl.name);
        }

        // Server renamed label (e.g. "Accept") pill at top of slot
        if (!sl.displayName.empty()) {
            ImFont* f = g_fonts.regular ? g_fonts.regular : ImGui::GetFont();
            ImVec4 dcol(0.95f, 0.97f, 1.0f, 1.0f);
            float rgb[3] = {};
            if (!sl.displayColor.empty() && parse_hex_rgb(sl.displayColor, rgb)) {
                dcol = ImVec4(rgb[0], rgb[1], rgb[2], 1.0f);
            }
            std::string short_lbl = sl.displayName;
            if (short_lbl.size() > 10) short_lbl = short_lbl.substr(0, 9) + ".";
            ImVec2 ts = f->CalcTextSizeA(10.0f, size.x - 6.0f, 0.0f, short_lbl.c_str());
            ImVec2 l_min(p.x + 3.0f, p.y + 3.0f);
            ImVec2 l_max(p.x + std::min(size.x - 3.0f, ts.x + 9.0f), p.y + ts.y + 5.0f);
            dl->AddRectFilled(l_min, l_max, IM_COL32(8, 11, 18, 225), 4.0f);
            dl->PushClipRect(l_min, l_max, true);
            dl->AddText(f, 10.0f, ImVec2(l_min.x + 3.5f, l_min.y + 1.0f), ImGui::GetColorU32(dcol), short_lbl.c_str());
            dl->PopClipRect();
        }

        // Durability bar
        if (sl.durability >= 0 && sl.max_durability > 0) {
            float pct = std::clamp(static_cast<float>(sl.durability) / static_cast<float>(sl.max_durability), 0.0f, 1.0f);
            ImVec2 bar_min(p.x + 6, p_max.y - 6), bar_max(p_max.x - 6, p_max.y - 3);
            dl->AddRectFilled(bar_min, bar_max, IM_COL32(15, 18, 25, 220), 2.0f);
            ImU32 dcol = pct > 0.5f ? ImGui::GetColorU32(g_theme.online)
                       : (pct > 0.2f ? ImGui::GetColorU32(g_theme.warning) : ImGui::GetColorU32(g_theme.danger));
            dl->AddRectFilled(bar_min, ImVec2(bar_min.x + (bar_max.x - bar_min.x) * pct, bar_max.y), dcol, 2.0f);
        }

        // Kept Item Count pill in bottom-right corner
        if (sl.count > 0) {
            ImFont* f = g_fonts.regular ? g_fonts.regular : ImGui::GetFont();
            char cbuf[16];
            std::snprintf(cbuf, sizeof(cbuf), "x%d", sl.count);
            ImVec2 cs = f->CalcTextSizeA(11.5f, FLT_MAX, 0.0f, cbuf);
            float by_off = (sl.durability >= 0 && sl.max_durability > 0) ? 7.0f : 4.0f;
            ImVec2 b_max(p_max.x - 4.0f, p_max.y - by_off);
            ImVec2 b_min(b_max.x - cs.x - 8.0f, b_max.y - cs.y - 3.0f);
            dl->AddRectFilled(b_min, b_max, IM_COL32(10, 12, 18, 230), 5.0f);
            dl->AddRect(b_min, b_max, ImGui::GetColorU32(ImVec4(cat.x, cat.y, cat.z, 0.55f)), 5.0f);
            dl->AddText(f, 11.5f, ImVec2(b_min.x + 4.0f, b_min.y + 1.0f), IM_COL32(248, 250, 252, 255), cbuf);
        }
    }

    ImU32 border_col = highlighted ? ImGui::GetColorU32(g_theme.accent)
                    : (hovered ? ImGui::GetColorU32(g_theme.accent_hover) : ImGui::GetColorU32(g_theme.border));
    dl->AddRect(p, p_max, border_col, rad, 0, (highlighted || hovered) ? 1.8f : 1.0f);

    if (hovered && !sl.empty && ImGui::BeginTooltip()) {
        ImVec4 dcol = g_theme.text_primary;
        float rgb[3] = {};
        if (!sl.displayColor.empty() && parse_hex_rgb(sl.displayColor, rgb)) {
            dcol = ImVec4(rgb[0], rgb[1], rgb[2], 1.0f);
        }
        if (!sl.displayName.empty()) {
            ImGui::TextColored(dcol, "%s", sl.displayName.c_str());
            ImGui::TextColored(g_theme.text_muted, "Item: %s  (x%d)", sl.name.c_str(), sl.count);
        } else {
            ImGui::TextColored(dcol, "%s  (x%d)", sl.name.c_str(), sl.count);
        }
        if (sl.durability >= 0 && sl.max_durability > 0) {
            ImGui::Text("Durability: %d / %d (%d%%)", sl.durability, sl.max_durability, sl.durability_pct);
        }
        for (const auto& lr : sl.lore) {
            ImGui::TextColored(g_theme.text_muted, "%s", lr.c_str());
        }
        ImGui::EndTooltip();
    }
    return clicked;
}

static std::string fmt_uptime(int sec) {
    if (sec <= 0) return "0m 0s";
    int h = sec / 3600;
    int m = (sec % 3600) / 60;
    int s = sec % 60;
    char buf[40];
    if (h > 0) std::snprintf(buf, sizeof(buf), "%dh %dm %ds", h, m, s);
    else std::snprintf(buf, sizeof(buf), "%dm %ds", m, s);
    return buf;
}

static void post_bot(const std::string& bot_id, const std::string& ep, const mini_json::Value& body = mini_json::Value::make_obj()) {
    g_backend.post_async("/api/bot/" + bot_id + ep, body);
}

static void sync_bot_edit_buffers(UiState& ui, const BotSnapshot& b, const BackendSnapshot& snap) {
    if (ui.synced_bot_id == b.id) return;
    ui.synced_bot_id = b.id;
    std::snprintf(ui.autopay_target_buf, sizeof(ui.autopay_target_buf), "%s", b.autoPayTarget.c_str());
    ui.pacing_edit = b.pacing;
    ui.safety_edit = b.safety;
    std::snprintf(ui.home_cmd_buf, sizeof(ui.home_cmd_buf), "%s", b.safety.homeCommand.c_str());
    ui.auto_edit = b.automation;
    std::snprintf(ui.cmd_sched_buf, sizeof(ui.cmd_sched_buf), "%s",
                  b.automation.cmdSchedCommand.empty() ? "/bal" : b.automation.cmdSchedCommand.c_str());
    std::snprintf(ui.auto_drop_buf, sizeof(ui.auto_drop_buf), "%s",
                  b.automation.autoDropBlacklist.c_str());
    if (b.automation.antiAfkProMode == "look_spin") ui.antiafk_mode_idx = 1;
    else if (b.automation.antiAfkProMode == "pulse_only") ui.antiafk_mode_idx = 2;
    else ui.antiafk_mode_idx = 0;
    ui.auto_sell_mode_idx = (b.autoSellMode == "sell_axe") ? 1 : 0;

    if (b.schematic.hasOrigin) {
        ui.schem_orig_x = b.schematic.originX;
        ui.schem_orig_y = b.schematic.originY;
        ui.schem_orig_z = b.schematic.originZ;
    }
    ui.ep_mode_idx = (b.schematic.epMode == "strict") ? 1 : ((b.schematic.epMode == "fast") ? 2 : 0);
    ui.ep_auto_select = b.schematic.epAutoSelect;
    ui.ep_take_inv = b.schematic.epTakeFromInv;
    ui.ep_swap_back = b.schematic.epAutoSwapBack;
    ui.ep_return_slot = b.schematic.epReturnSlot;
    ui.ep_block_wrong = b.schematic.epBlockWrongFacing;
    ui.ep_clear_wrong = b.schematic.epClearWrong;
    ui.ep_layer_by_layer = b.schematic.epLayerByLayer;
    ui.ep_team_mode = b.schematic.epTeamMode;
    ui.ep_max_reach = b.schematic.epMaxReach;
    ui.ep_delay_ms = b.schematic.epPlaceDelayMs;
    ui.ep_pick_delay_ticks = b.schematic.epPickDelayTicks;
    ui.ep_refresh_slot = b.schematic.epRefreshHeldSlot;
    ui.ep_strict_mat = b.schematic.epStrictMaterial;
    ui.ep_auto_order = b.schematic.epAutoOrder;
    ui.ep_try_ah_first = b.schematic.epTryAhFirst;
    ui.ep_order_markup_pct = b.schematic.epOrderMarkupPct;
    ui.ep_max_price = b.schematic.epMaxPrice;
    ui.ep_fallback_price = b.schematic.epFallbackPrice;
    ui.ep_reserve_bal = b.schematic.epReserveBal;
    ui.quarry_team_mode = b.quarry.teamMode;
    ui.autolava_team_mode = b.autoLava.teamMode;

    ui.prof_synced_id = b.id;
    std::snprintf(ui.prof_label, sizeof(ui.prof_label), "%s", b.host.c_str());
    std::snprintf(ui.prof_host, sizeof(ui.prof_host), "%s", b.host.c_str());
    ui.prof_port = b.port;
    std::snprintf(ui.prof_version, sizeof(ui.prof_version), "%s", b.version.empty() ? "1.26.60" : b.version.c_str());
    ui.prof_offline = b.offline;
    ui.prof_autostart = false;
    ui.prof_autoeat = b.autoEat;
    ui.prof_autoreconnect = b.autoReconnect;
    ui.prof_autosell = b.autoSell;
    ui.prof_autopay = b.autoPay;
    std::snprintf(ui.prof_autopay_target, sizeof(ui.prof_autopay_target), "%s", b.autoPayTarget.c_str());
    ui.prof_proxy_idx = 0;
    for (size_t pi = 0; pi < snap.proxies.size(); ++pi) {
        if (snap.proxies[pi].id == b.proxyId) { ui.prof_proxy_idx = static_cast<int>(pi) + 1; break; }
    }
    for (const auto& pr : snap.profiles) {
        if (to_lower(pr.username) == to_lower(b.username)) {
            if (!pr.name.empty()) std::snprintf(ui.prof_label, sizeof(ui.prof_label), "%s", pr.name.c_str());
            ui.prof_autostart = pr.autoStart;
            break;
        }
    }
}

static void render_subtab_main(UiState& ui, const BotSnapshot& b, const BackendSnapshot& snap) {
    if (!ImGui::BeginChild("##bot_main_scroll", ImGui::GetContentRegionAvail(), 0)) {
        ImGui::EndChild();
        return;
    }

    float avail_w = ImGui::GetContentRegionAvail().x;
    bool stack_cols = avail_w < sc(640.0f);
    float col_w = stack_cols ? avail_w : (avail_w - sc(10.0f)) * 0.5f;

    // LEFT COLUMN
    ImGui::BeginGroup();

    if (BeginCard("##bot_info_card", FA_ROBOT "  Info", ImVec2(col_w, 0))) {
        if (ImGui::BeginTable("##main_act_btns", 3, ImGuiTableFlags_SizingStretchSame)) {
            ImGui::TableNextRow();
            ImGui::TableNextColumn();
            if (b.status == "offline" || b.status == "disconnected" || b.status == "kicked" || b.status == "error") {
                if (AccentButton(FA_PLAY "  Connect", ImVec2(-1, 30))) {
                    post_bot(b.id, "/connect");
                    ui.show_toast("Reconnecting...");
                }
            } else {
                if (SubtleButton(FA_STOP "  Disconnect", ImVec2(-1, 30))) {
                    g_backend.post_async("/api/bot/" + b.id + "/disconnect");
                    ui.show_toast("Bot disconnected");
                }
            }
            ImGui::TableNextColumn();
            if (SubtleButton(b.paused ? (FA_PLAY "  Resume") : (FA_PAUSE "  Pause"), ImVec2(-1, 30))) {
                auto p = mini_json::Value::make_obj();
                p.obj["paused"] = mini_json::Value::make_bool(!b.paused);
                post_bot(b.id, "/pause", p);
            }
            ImGui::TableNextColumn();
            if (SubtleButton(FA_ROTATE "  Respawn", ImVec2(-1, 30))) {
                post_bot(b.id, "/respawn");
                ui.show_toast("Respawn sent");
            }
            ImGui::EndTable();
        }

        ImGui::Spacing();
        auto kv = [&](const char* k, const std::string& v, ImVec4 vc = g_theme.text_primary) {
            ImGui::TextColored(g_theme.text_muted, "%s", k);
            float vw = ImGui::CalcTextSize(v.c_str()).x;
            float rx = ImGui::GetWindowContentRegionMax().x - vw;
            if (rx > ImGui::GetCursorPosX()) ImGui::SameLine(rx);
            else ImGui::SameLine();
            ImGui::TextColored(vc, "%s", v.c_str());
        };

        kv("Status", b.status + (b.paused ? " (PAUSED)" : ""), status_col(b));
        kv("Account", b.username);
        kv("Server", b.host + ":" + std::to_string(b.port));
        kv("Proxy", b.proxyLabel, b.proxyId.empty() ? g_theme.text_muted : g_theme.online);
        kv("Render Distance", b.renderDistance > 0 ? (std::to_string(b.renderDistance) + " chunk") : "-");
        kv("Ping", b.pingMs >= 0 ? (std::to_string(b.pingMs) + " ms") : "-");

        char hpbuf[64];
        std::snprintf(hpbuf, sizeof(hpbuf), "%.0f/20 HP  |  %.0f/20 Food", b.health, b.food);
        kv("Vitals", hpbuf, b.health > 10 ? g_theme.online : g_theme.danger);
        kv("Movement", b.sneaking ? "Sneaking" : (b.sprinting ? "Sprinting (5.6 m/s)" : (b.sprintEnabled ? "Walk / Auto-Sprint" : "Walk (4.3 m/s)")),
           b.sprinting ? g_theme.accent_hover : g_theme.text_muted);
        kv("Uptime", b.status == "spawned" ? fmt_uptime(b.uptimeSec) : "offline");
        kv("Sold (Session)", fmt_money(b.soldMoney) + " (" + std::to_string(b.soldStacks) + " stk)", g_theme.online);

        if (!ui.coords_hidden_runtime && !ui.app_cfg_edit.hideNonSchematicCoords) {
            char posb[64];
            std::snprintf(posb, sizeof(posb), "%.1f, %.1f, %.1f", b.posX, b.posY, b.posZ);
            kv("Position", posb);
        } else {
            kv("Position", "[Hidden Privacy Mode]", g_theme.text_muted);
        }

        if (!b.error.empty() || !b.kickReason.empty()) {
            ImGui::Spacing();
            ImGui::TextWrapped("%s", (!b.kickReason.empty() ? b.kickReason : b.error).c_str());
        }

        // Quick Proxy Picker
        ImGui::Spacing();
        ImGui::Separator();
        ImGui::TextColored(g_theme.text_muted, "SOCKS5 Proxy");
        ImGui::SetNextItemWidth(ImGui::GetContentRegionAvail().x);
        if (ImGui::BeginCombo("##bot_proxy_sel", b.proxyLabel.c_str())) {
            if (ImGui::Selectable("Direct", b.proxyId.empty())) {
                auto p = mini_json::Value::make_obj();
                p.obj["proxyId"] = mini_json::Value::make_null();
                post_bot(b.id, "/proxy", p);
                ui.show_toast("Proxy set to Direct");
            }
            for (const auto& px : snap.proxies) {
                std::string lbl = px.host + ":" + std::to_string(px.port) + " [" + px.status + "] (" + std::to_string(px.assignedCount) + " bots)";
                if (ImGui::Selectable(lbl.c_str(), b.proxyId == px.id)) {
                    auto p = mini_json::Value::make_obj();
                    p.obj["proxyId"] = mini_json::Value::make_str(px.id);
                    post_bot(b.id, "/proxy", p);
                    ui.show_toast("Proxy updated");
                }
            }
            ImGui::EndCombo();
        }
        if (!b.offline) {
            ImGui::Spacing();
            if (SubtleButton(FA_COPY "  Copy Account Token JSON", ImVec2(-1, 30))) {
                HttpResponse r = g_backend.request_sync("GET", "/api/auth/export-token/" + b.username, "", 0);
                mini_json::Value j;
                if (r.ok && mini_json::parse(r.body, j)) {
                    std::string tok = j.get("token").as_str();
                    if (!tok.empty()) {
                        ImGui::SetClipboardText(tok.c_str());
                        g_sfx.play(SfxKind::Success);
                        ui.show_toast("Account token JSON copied");
                    }
                } else {
                    ui.show_toast(r.error.empty() ? "No cached token found" : r.error.c_str());
                }
            }
        }
    }
    EndCard();

    ImGui::Spacing();

    {
        std::string sb_hdr = std::string(FA_LIST) + "  " + (b.scoreboardTitle.empty() ? "Server Scoreboard" : b.scoreboardTitle);
        if (BeginCard("##bot_scoreboard", sb_hdr.c_str(), ImVec2(col_w, 0))) {
            if (b.scoreboardLines.empty()) {
                ImGui::TextColored(g_theme.text_muted, "No server scoreboard data yet.");
            } else {
                for (const auto& raw_line : b.scoreboardLines) {
                    std::string low = raw_line;
                    for (char& c : low) c = static_cast<char>(std::tolower(static_cast<unsigned char>(c)));
                    ImVec4 col = g_theme.text_primary;
                    if (low.find("money") != std::string::npos || low.find("balance") != std::string::npos || low.find('$') != std::string::npos) {
                        col = g_theme.online;
                    } else if (low.find("shard") != std::string::npos || low.find("coin") != std::string::npos || low.find("gem") != std::string::npos) {
                        col = g_theme.accent_hover;
                    } else if (low.find("death") != std::string::npos) {
                        col = g_theme.danger;
                    } else if (low.find("kill") != std::string::npos || low.find("playtime") != std::string::npos || low.find("time") != std::string::npos) {
                        col = g_theme.warning;
                    }
                    auto sep = raw_line.find(':');
                    if (sep != std::string::npos && sep > 0 && sep + 1 < raw_line.size()) {
                        std::string k = raw_line.substr(0, sep);
                        std::string v = raw_line.substr(sep + 1);
                        while (!v.empty() && v.front() == ' ') v.erase(v.begin());
                        ImGui::TextColored(g_theme.text_muted, "%s", k.c_str());
                        float vw = ImGui::CalcTextSize(v.c_str()).x;
                        float rx = ImGui::GetWindowContentRegionMax().x - vw;
                        if (rx > ImGui::GetCursorPosX()) ImGui::SameLine(rx);
                        else ImGui::SameLine();
                        ImGui::TextColored(col, "%s", v.c_str());
                    } else {
                        ImGui::TextColored(col, "%s", raw_line.c_str());
                    }
                }
            }
        }
        EndCard();
    }

    ImGui::Spacing();

    if (BeginCard("##bot_quick_prefs", FA_GEAR "  Automation", ImVec2(col_w, 0))) {
        float rx = ImGui::GetWindowContentRegionMax().x - 42.0f;
        auto trow = [&](const char* lbl, const char* id, bool val, auto on_toggle) {
            bool tmp = val;
            ImGui::AlignTextToFramePadding();
            ImGui::Text("%s", lbl);
            ImGui::SameLine(rx);
            if (ToggleSwitch(id, &tmp)) on_toggle(tmp);
        };

        trow("Auto Reconnect", "##m_recon", b.autoReconnect, [&](bool v) {
            auto p = mini_json::Value::make_obj(); p.obj["enabled"] = mini_json::Value::make_bool(v);
            post_bot(b.id, "/autoreconnect", p);
        });
        trow("Auto Eat", "##m_eat", b.autoEat, [&](bool v) {
            auto p = mini_json::Value::make_obj(); p.obj["enabled"] = mini_json::Value::make_bool(v);
            post_bot(b.id, "/autoeat", p);
        });
        trow("AFK Anti-Kick", "##m_afk", b.afk, [&](bool v) {
            auto p = mini_json::Value::make_obj(); p.obj["enabled"] = mini_json::Value::make_bool(v);
            post_bot(b.id, "/afk", p);
        });
        trow("Auto Sell", "##m_sell", b.autoSell, [&](bool v) {
            auto p = mini_json::Value::make_obj(); p.obj["enabled"] = mini_json::Value::make_bool(v);
            post_bot(b.id, "/autosell", p);
        });
        trow("Auto Pay", "##m_pay", b.autoPay, [&](bool v) {
            auto p = mini_json::Value::make_obj();
            p.obj["enabled"] = mini_json::Value::make_bool(v);
            p.obj["target"] = mini_json::Value::make_str(ui.autopay_target_buf);
            post_bot(b.id, "/autopay", p);
        });

        ImGui::Spacing();
        ImGui::SetNextItemWidth(std::max(120.0f, ImGui::GetContentRegionAvail().x - 102.0f));
        ImGui::InputTextWithHint("##m_pay_tgt", "Auto-Pay target...", ui.autopay_target_buf, sizeof(ui.autopay_target_buf));
        ImGui::SameLine(0, 6);
        if (SubtleButton("Set & Pay", ImVec2(96, 30))) {
            auto p = mini_json::Value::make_obj();
            p.obj["target"] = mini_json::Value::make_str(ui.autopay_target_buf);
            p.obj["enabled"] = mini_json::Value::make_bool(true);
            post_bot(b.id, "/autopay", p);
            post_bot(b.id, "/pay");
            ui.show_toast("Auto-Pay triggered");
        }
    }
    EndCard();

    ImGui::EndGroup();
    if (stack_cols) {
        ImGui::Spacing();
    } else {
        ImGui::SameLine(0, sc(10.0f));
    }

    // RIGHT COLUMN
    ImGui::BeginGroup();

    if (BeginCard("##bot_movement_card", FA_BOLT "  Movement & Actions", ImVec2(col_w, 0))) {
        auto hold_vec = [&](const char* id, VecGlyph g, const char* tip, const char* dir, ImVec2 sz) {
            draw_vec_icon_tile(id, g, tip, sz, false);
            if (ImGui::IsItemActivated()) {
                auto p = mini_json::Value::make_obj();
                p.obj["direction"] = mini_json::Value::make_str(dir);
                p.obj["active"] = mini_json::Value::make_bool(true);
                post_bot(b.id, "/move", p);
            }
            if (ImGui::IsItemDeactivated()) {
                auto p = mini_json::Value::make_obj();
                p.obj["direction"] = mini_json::Value::make_str(dir);
                p.obj["active"] = mini_json::Value::make_bool(false);
                post_bot(b.id, "/move", p);
            }
        };

        float half_pad = (col_w - sc(34.0f)) * 0.5f;
        const ImVec2 key_sz(std::clamp(half_pad * 0.28f, sc(34.0f), sc(46.0f)), sc(34.0f));

        if (ImGui::BeginTable("##mv_split", 2, ImGuiTableFlags_SizingStretchSame)) {
            ImGui::TableNextRow();
            // LEFT: Movement D-Pad + Sprint + Jump + Sneak (Vector SVGs)
            ImGui::TableNextColumn();
            float dpad_x = ImGui::GetCursorPosX() + std::max(0.0f, (half_pad - (key_sz.x * 3.0f + 12.0f)) * 0.5f);

            ImGui::SetCursorPosX(dpad_x + key_sz.x + 6.0f);
            hold_vec("##mv_f", VecGlyph::MoveUp, "Forward (Hold)", "forward", key_sz);

            ImGui::SetCursorPosX(dpad_x);
            hold_vec("##mv_l", VecGlyph::MoveLeft, "Strafe Left (Hold)", "left", key_sz);
            ImGui::SameLine(0, 6);
            if (draw_vec_icon_tile("##mv_j", VecGlyph::Jump, "Jump", key_sz, true)) post_bot(b.id, "/jump");
            ImGui::SameLine(0, 6);
            hold_vec("##mv_r", VecGlyph::MoveRight, "Strafe Right (Hold)", "right", key_sz);

            ImGui::SetCursorPosX(dpad_x);
            if (draw_vec_icon_tile("##mv_spr", VecGlyph::Sprint, b.sprintEnabled ? "Sprint Mode: ON (Click to disable)" : "Sprint Mode: OFF (Click to enable)", key_sz, b.sprintEnabled || b.sprinting)) {
                auto p = mini_json::Value::make_obj();
                p.obj["enabled"] = mini_json::Value::make_bool(!b.sprintEnabled);
                post_bot(b.id, "/sprint", p);
                g_sfx.play(!b.sprintEnabled ? SfxKind::ToggleOn : SfxKind::ToggleOff);
            }
            ImGui::SameLine(0, 6);
            hold_vec("##mv_b", VecGlyph::MoveDown, "Back (Hold)", "back", key_sz);
            ImGui::SameLine(0, 6);
            if (draw_vec_icon_tile("##mv_snk", VecGlyph::Sneak, b.sneaking ? "Sneak (ON - Click to Stand)" : "Sneak (Toggle)", key_sz, b.sneaking)) {
                auto p = mini_json::Value::make_obj();
                p.obj["direction"] = mini_json::Value::make_str("sneak");
                p.obj["active"] = mini_json::Value::make_bool(!b.sneaking);
                post_bot(b.id, "/move", p);
            }

            // RIGHT: Look Vector SVG Pad + Action Vector Pills
            ImGui::TableNextColumn();
            float lpad_x = ImGui::GetCursorPosX() + std::max(0.0f, (half_pad - (key_sz.x * 3.0f + 12.0f)) * 0.5f);

            ImGui::SetCursorPosX(lpad_x + key_sz.x + 6.0f);
            if (draw_vec_icon_tile("##lk_u", VecGlyph::LookUp, "Look Up", key_sz)) {
                auto p = mini_json::Value::make_obj(); p.obj["yaw"] = mini_json::Value::make_num(0); p.obj["pitch"] = mini_json::Value::make_num(-15);
                post_bot(b.id, "/look", p);
            }

            ImGui::SetCursorPosX(lpad_x);
            if (draw_vec_icon_tile("##lk_l", VecGlyph::LookLeft, "Look Left", key_sz)) {
                auto p = mini_json::Value::make_obj(); p.obj["yaw"] = mini_json::Value::make_num(-30); p.obj["pitch"] = mini_json::Value::make_num(0);
                post_bot(b.id, "/look", p);
            }
            ImGui::SameLine(0, 6);
            if (draw_vec_icon_tile("##lk_d", VecGlyph::LookDown, "Look Down", key_sz)) {
                auto p = mini_json::Value::make_obj(); p.obj["yaw"] = mini_json::Value::make_num(0); p.obj["pitch"] = mini_json::Value::make_num(15);
                post_bot(b.id, "/look", p);
            }
            ImGui::SameLine(0, 6);
            if (draw_vec_icon_tile("##lk_r", VecGlyph::LookRight, "Look Right", key_sz)) {
                auto p = mini_json::Value::make_obj(); p.obj["yaw"] = mini_json::Value::make_num(30); p.obj["pitch"] = mini_json::Value::make_num(0);
                post_bot(b.id, "/look", p);
            }

            ImGui::SetCursorPosX(lpad_x);
            {
                static double s_atk_down_at = -1.0;
                static bool s_atk_holding_break = false;
                static std::string s_atk_bot_id;
                bool atk_clicked = draw_vec_icon_tile("##act_atk", VecGlyph::Attack, "Hit (Click) / Break Block (Hold)", key_sz, true);
                if (ImGui::IsItemActivated()) {
                    s_atk_down_at = ImGui::GetTime();
                    s_atk_holding_break = false;
                    s_atk_bot_id = b.id;
                }
                if (ImGui::IsItemActive() && s_atk_down_at >= 0.0 && !s_atk_holding_break) {
                    if ((ImGui::GetTime() - s_atk_down_at) >= 0.24) {
                        s_atk_holding_break = true;
                        auto p = mini_json::Value::make_obj();
                        p.obj["hold"] = mini_json::Value::make_bool(true);
                        post_bot(b.id, "/break", p);
                    }
                }
                if (ImGui::IsItemDeactivated()) {
                    if (s_atk_holding_break) {
                        auto p = mini_json::Value::make_obj();
                        p.obj["hold"] = mini_json::Value::make_bool(false);
                        post_bot(s_atk_bot_id.empty() ? b.id : s_atk_bot_id, "/break", p);
                    } else if (atk_clicked) {
                        post_bot(b.id, "/attack");
                    }
                    s_atk_down_at = -1.0;
                    s_atk_holding_break = false;
                }
            }
            ImGui::SameLine(0, 6);
            if (draw_vec_icon_tile("##act_plc", VecGlyph::Place, "Place Block", key_sz)) post_bot(b.id, "/place");
            ImGui::SameLine(0, 6);
            if (draw_vec_icon_tile("##act_use", VecGlyph::UseItem, "Use / Interact", key_sz)) post_bot(b.id, "/interact");

            ImGui::EndTable();
        }

        ImGui::Spacing();
        ImGui::SetNextItemWidth(std::max(120.0f, ImGui::GetContentRegionAvail().x - 86.0f));
        bool enter_say = ImGui::InputTextWithHint("##quick_chat", "Chat or /command...", ui.say_input, sizeof(ui.say_input), ImGuiInputTextFlags_EnterReturnsTrue);
        ImGui::SameLine(0, 6);
        if (SubtleButton("Send", ImVec2(80, 30)) || enter_say) {
            if (ui.say_input[0]) {
                auto p = mini_json::Value::make_obj(); p.obj["message"] = mini_json::Value::make_str(ui.say_input);
                post_bot(b.id, "/chat", p);
                ui.say_input[0] = '\0';
            }
        }
    }
    EndCard();

    ImGui::Spacing();

    if (BeginCard("##bot_pacing_card", FA_SHIELD "  Action Pacing", ImVec2(col_w, 0))) {
        if (ImGui::BeginTable("##pac_grid", 2, ImGuiTableFlags_SizingStretchSame)) {
            auto pfield = [&](const char* lbl, const char* id, int* v) {
                ImGui::TableNextColumn();
                ImGui::TextColored(g_theme.text_muted, "%s", lbl);
                ImGui::SetNextItemWidth(-1);
                ImGui::InputInt(id, v, 0, 0);
            };
            ImGui::TableNextRow();
            pfield("Move Min (ms)", "##p1", &ui.pacing_edit.sellMoveMinMs);
            pfield("Move Max (ms)", "##p2", &ui.pacing_edit.sellMoveMaxMs);
            ImGui::TableNextRow();
            pfield("Accept Pre Min (ms)", "##p3", &ui.pacing_edit.sellPreConfirmMinMs);
            pfield("Accept Pre Max (ms)", "##p4", &ui.pacing_edit.sellPreConfirmMaxMs);
            ImGui::TableNextRow();
            pfield("Reset Post Min (ms)", "##p5", &ui.pacing_edit.sellPostConfirmMinMs);
            pfield("Reset Post Max (ms)", "##p6", &ui.pacing_edit.sellPostConfirmMaxMs);
            ImGui::TableNextRow();
            pfield("Reconnect Delay (ms)", "##p7", &ui.pacing_edit.reconnectDelayMs);
            ImGui::TableNextColumn();
            ImGui::EndTable();
        }

        ImGui::Spacing();
        if (AccentButton(FA_CHECK "  Save Pacing", ImVec2(-1, 30))) {
            auto p = mini_json::Value::make_obj();
            p.obj["sellMoveMinMs"] = mini_json::Value::make_num(std::clamp(ui.pacing_edit.sellMoveMinMs, 45, 2000));
            p.obj["sellMoveMaxMs"] = mini_json::Value::make_num(std::clamp(ui.pacing_edit.sellMoveMaxMs, ui.pacing_edit.sellMoveMinMs, 3000));
            p.obj["sellPreConfirmMinMs"] = mini_json::Value::make_num(std::clamp(ui.pacing_edit.sellPreConfirmMinMs, 50, 5000));
            p.obj["sellPreConfirmMaxMs"] = mini_json::Value::make_num(std::clamp(ui.pacing_edit.sellPreConfirmMaxMs, ui.pacing_edit.sellPreConfirmMinMs, 6000));
            p.obj["sellPostConfirmMinMs"] = mini_json::Value::make_num(std::clamp(ui.pacing_edit.sellPostConfirmMinMs, 150, 5000));
            p.obj["sellPostConfirmMaxMs"] = mini_json::Value::make_num(std::clamp(ui.pacing_edit.sellPostConfirmMaxMs, ui.pacing_edit.sellPostConfirmMinMs, 6000));
            p.obj["reconnectDelayMs"] = mini_json::Value::make_num(std::clamp(ui.pacing_edit.reconnectDelayMs, 3000, 120000));
            post_bot(b.id, "/pacing", p);
            ui.show_toast("Action pacing saved");
        }
    }
    EndCard();

    ImGui::EndGroup();
    ImGui::EndChild();
}

static void render_subtab_world(UiState& ui, const BotSnapshot& b, const BackendSnapshot& snap) {
    const World3DSnapshot& w3 = snap.world3d;
    const bool isTop2D = (ui.world_view_mode == 2);
    const bool isFree3D = (ui.world_view_mode == 1);
    ImGuiIO& io = ImGui::GetIO();
    float dt_ui = std::clamp(io.DeltaTime, 0.001f, 0.05f);
    ui.world3d_drawer_anim = anim_damp(ui.world3d_drawer_anim, ui.world3d_drawer_open ? 1.0f : 0.0f, 14.0f, dt_ui);

    ImVec2 p0 = ImGui::GetCursorScreenPos();
    ImVec2 sz = ImGui::GetContentRegionAvail();
    if (sz.x < 160) sz.x = 160;
    if (sz.y < 180) sz.y = 180;
    ImVec2 p1(p0.x + sz.x, p0.y + sz.y);

    const float drawer_full_w = 244.0f;
    const float drawer_vis_w = drawer_full_w * ui.world3d_drawer_anim;
    const ImVec2 fab_center(p1.x - 28.0f - (drawer_vis_w > 1.0f ? (drawer_vis_w + 10.0f) : 0.0f), p0.y + 28.0f);
    const float fab_r = 20.0f;

    ImVec2 mpos = io.MousePos;
    bool over_fab = std::hypot(mpos.x - fab_center.x, mpos.y - fab_center.y) <= (fab_r + 3.0f);
    bool over_drawer = (drawer_vis_w > 4.0f) && (mpos.x >= p1.x - drawer_vis_w - 8.0f && mpos.x <= p1.x && mpos.y >= p0.y && mpos.y <= p1.y);
    bool over_selbar = (ui.world3d_has_sel && mpos.y >= p1.y - 50.0f && mpos.x <= p0.x + 660.0f);

    ImGui::SetNextItemAllowOverlap();
    ImGui::InvisibleButton("##world3dcanvas", sz,
        ImGuiButtonFlags_MouseButtonLeft | ImGuiButtonFlags_MouseButtonRight | ImGuiButtonFlags_MouseButtonMiddle);
    bool hovered = ImGui::IsItemHovered() && !over_fab && !over_drawer && !over_selbar;

    World3DCamera cam;
    cam.yawDeg = ui.world3d_yaw;
    cam.pitchDeg = ui.world3d_pitch;
    cam.zoom = ui.world3d_zoom;
    cam.panX = ui.world3d_pan_x;
    cam.panY = ui.world3d_pan_y;
    cam.panZ = ui.world3d_pan_z;
    cam.perspective = isFree3D;
    cam.topDown2D = isTop2D;
    cam.followBot = ui.world3d_follow_bot;
    cam.showBadges = ui.world3d_show_badges;
    cam.showGrid = ui.world3d_show_grid;

    auto detach_freecam_from_bot = [&]() {
        if (isFree3D && ui.world3d_follow_bot) {
            float yr = ui.world3d_yaw * 3.14159265f / 180.0f;
            float pr = std::clamp(ui.world3d_pitch, -85.0f, 85.0f) * 3.14159265f / 180.0f;
            float cp = std::cos(pr), sp = std::sin(pr);
            ui.world3d_pan_x = (w3.valid ? w3.botX : 0.0f) + ui.world3d_pan_x + std::sin(yr) * cp * 7.5f;
            ui.world3d_pan_y = (w3.valid ? w3.botY : 0.0f) + ui.world3d_pan_y + sp * 7.5f;
            ui.world3d_pan_z = (w3.valid ? w3.botZ : 0.0f) + ui.world3d_pan_z + std::cos(yr) * cp * 7.5f;
            ui.world3d_follow_bot = false;
        }
    };
    auto move_camera_dir = [&](float fwdAmt, float rightAmt, float upAmt) {
        detach_freecam_from_bot();
        float effYaw = isTop2D ? 0.0f : ui.world3d_yaw;
        float yr = effYaw * 3.14159265f / 180.0f;
        float fx = -std::sin(yr), fz = -std::cos(yr);
        float rx = std::cos(yr), rz = -std::sin(yr);
        ui.world3d_pan_x += fx * fwdAmt + rx * rightAmt;
        ui.world3d_pan_z += fz * fwdAmt + rz * rightAmt;
        ui.world3d_pan_y = std::clamp(ui.world3d_pan_y + upAmt, -96.0f, 112.0f);
        ui.world3d_follow_bot = false;
    };

    if (hovered) {
        if (!isFree3D && io.MouseWheel != 0.0f) {
            ui.world3d_zoom = std::clamp(ui.world3d_zoom * (io.MouseWheel > 0 ? 0.85f : 1.17f), 3.0f, 180.0f);
        }
        if (!isTop2D && (ImGui::IsMouseDragging(ImGuiMouseButton_Right) || ImGui::IsMouseDragging(ImGuiMouseButton_Middle))) {
            ImVec2 d = io.MouseDelta;
            float sens = isFree3D ? 0.30f : 0.45f;
            ui.world3d_yaw = std::fmod(ui.world3d_yaw - d.x * sens + 360.0f, 360.0f);
            float minP = isFree3D ? -85.0f : 12.0f;
            float maxP = isFree3D ? 85.0f : 89.0f;
            ui.world3d_pitch = std::clamp(ui.world3d_pitch + d.y * (isFree3D ? 0.28f : 0.38f), minP, maxP);
        }
        if (!io.WantTextInput) {
            float dt = std::clamp(io.DeltaTime, 0.004f, 0.05f);
            float baseSpd = isFree3D ? 15.0f : std::max(12.0f, ui.world3d_zoom * 0.95f);
            float spd = baseSpd * (io.KeyCtrl ? 2.2f : 1.0f) * dt;
            float mf = 0.0f, mr = 0.0f, mu = 0.0f;
            if (ImGui::IsKeyDown(ImGuiKey_W) || ImGui::IsKeyDown(ImGuiKey_UpArrow)) mf += spd;
            if (ImGui::IsKeyDown(ImGuiKey_S) || ImGui::IsKeyDown(ImGuiKey_DownArrow)) mf -= spd;
            if (ImGui::IsKeyDown(ImGuiKey_D) || ImGui::IsKeyDown(ImGuiKey_RightArrow)) mr += spd;
            if (ImGui::IsKeyDown(ImGuiKey_A) || ImGui::IsKeyDown(ImGuiKey_LeftArrow)) mr -= spd;
            if (ImGui::IsKeyDown(ImGuiKey_Space) || ImGui::IsKeyDown(ImGuiKey_PageUp)) mu += spd * (isFree3D ? 0.85f : 0.65f);
            bool shiftDown = (ImGui::IsKeyDown(ImGuiKey_LeftShift) || ImGui::IsKeyDown(ImGuiKey_RightShift))
                             && !ImGui::IsMouseDown(ImGuiMouseButton_Left) && !ui.world3d_selecting;
            if (shiftDown || ImGui::IsKeyDown(ImGuiKey_C) || ImGui::IsKeyDown(ImGuiKey_PageDown)) mu -= spd * (isFree3D ? 0.85f : 0.65f);
            if (mf != 0.0f || mr != 0.0f || mu != 0.0f) move_camera_dir(mf, mr, mu);

            if (!isFree3D) {
                if (ImGui::IsKeyDown(ImGuiKey_Z)) ui.world3d_zoom = std::clamp(ui.world3d_zoom * (1.0f - 1.4f * dt), 3.0f, 180.0f);
                if (ImGui::IsKeyDown(ImGuiKey_X)) ui.world3d_zoom = std::clamp(ui.world3d_zoom * (1.0f + 1.4f * dt), 3.0f, 180.0f);
            }
            if (!isTop2D && ImGui::IsKeyPressed(ImGuiKey_Q)) ui.world3d_yaw = std::fmod(ui.world3d_yaw - 90.0f + 360.0f, 360.0f);
            if (!isTop2D && ImGui::IsKeyPressed(ImGuiKey_E)) ui.world3d_yaw = std::fmod(ui.world3d_yaw + 90.0f, 360.0f);
            if (ImGui::IsKeyPressed(ImGuiKey_F)) {
                ui.world3d_follow_bot = true;
                ui.world3d_pan_x = 0.0f; ui.world3d_pan_y = 0.0f; ui.world3d_pan_z = 0.0f;
            }
            if (ImGui::IsKeyPressed(ImGuiKey_T)) {
                ui.world_view_mode = (ui.world_view_mode == 2) ? 0 : 2;
            }
            if (ImGui::IsKeyPressed(ImGuiKey_R)) {
                ui.world3d_yaw = 45.0f; ui.world3d_pitch = isFree3D ? 38.0f : 48.0f; ui.world3d_zoom = 38.0f;
                ui.world3d_pan_x = 0.0f; ui.world3d_pan_y = 0.0f; ui.world3d_pan_z = 0.0f;
                ui.world3d_follow_bot = true;
            }
            if (ImGui::IsKeyPressed(ImGuiKey_Escape)) {
                ui.world3d_selecting = false;
                ui.world3d_has_sel = false;
            }
        }
    }

    cam.yawDeg = ui.world3d_yaw;
    cam.pitchDeg = ui.world3d_pitch;
    cam.zoom = ui.world3d_zoom;
    cam.panX = ui.world3d_pan_x;
    cam.panY = ui.world3d_pan_y;
    cam.panZ = ui.world3d_pan_z;
    cam.followBot = ui.world3d_follow_bot;
    cam.perspective = (ui.world_view_mode == 1);
    cam.topDown2D = (ui.world_view_mode == 2);

    bool snapOk = (w3.valid && w3.botId == b.id);
    World3DVoxelHit hoverHit;
    if (hovered && snapOk) {
        hoverHit = g_world3d_renderer.raycast(cam, w3, io.MousePos, p0, sz);

        if (io.KeyShift && ImGui::IsMouseClicked(ImGuiMouseButton_Left)) {
            int sx = 0, sy = 0, sz_c = 0;
            if (hoverHit.hit) {
                sx = w3.originX + hoverHit.dx;
                sy = w3.originY + hoverHit.dy;
                sz_c = w3.originZ + hoverHit.dz;
            } else {
                float gx = 0, gz = 0;
                if (g_world3d_renderer.raycastGroundPlane(cam, w3, io.MousePos, p0, sz, 0.0f, gx, gz)) {
                    sx = w3.originX + static_cast<int>(std::floor(gx));
                    sy = w3.originY;
                    sz_c = w3.originZ + static_cast<int>(std::floor(gz));
                }
            }
            ui.world3d_selecting = true;
            ui.world3d_has_sel = true;
            ui.world3d_sel_a[0] = ui.world3d_sel_b[0] = sx;
            ui.world3d_sel_a[1] = ui.world3d_sel_b[1] = sy;
            ui.world3d_sel_a[2] = ui.world3d_sel_b[2] = sz_c;
        } else if (ui.world3d_selecting && ImGui::IsMouseDown(ImGuiMouseButton_Left)) {
            if (hoverHit.hit) {
                ui.world3d_sel_b[0] = w3.originX + hoverHit.dx;
                ui.world3d_sel_b[1] = w3.originY + hoverHit.dy;
                ui.world3d_sel_b[2] = w3.originZ + hoverHit.dz;
            } else {
                float gx = 0, gz = 0;
                if (g_world3d_renderer.raycastGroundPlane(cam, w3, io.MousePos, p0, sz, static_cast<float>(ui.world3d_sel_a[1] - w3.originY), gx, gz)) {
                    ui.world3d_sel_b[0] = w3.originX + static_cast<int>(std::floor(gx));
                    ui.world3d_sel_b[2] = w3.originZ + static_cast<int>(std::floor(gz));
                }
            }
        } else if (ui.world3d_selecting && !ImGui::IsMouseDown(ImGuiMouseButton_Left)) {
            ui.world3d_selecting = false;
        } else if (!io.KeyShift && ImGui::IsMouseDragging(ImGuiMouseButton_Left, 4.0f)) {
            ImVec2 d = io.MouseDelta;
            if (isFree3D) {
                ui.world3d_yaw = std::fmod(ui.world3d_yaw - d.x * 0.30f + 360.0f, 360.0f);
                ui.world3d_pitch = std::clamp(ui.world3d_pitch + d.y * 0.28f, -85.0f, 85.0f);
            } else {
                float effYaw = isTop2D ? 0.0f : ui.world3d_yaw;
                float yawRad = effYaw * 3.14159265f / 180.0f;
                float scale = (ui.world3d_zoom * 2.0f) / std::max(1.0f, sz.y);
                float rightX = std::cos(yawRad);
                float rightZ = -std::sin(yawRad);
                float fwdX = -std::sin(yawRad);
                float fwdZ = -std::cos(yawRad);
                float effPitch = isTop2D ? 89.5f : ui.world3d_pitch;
                float pitchScale = 1.0f / std::max(0.28f, std::sin(effPitch * 3.14159265f / 180.0f));
                ui.world3d_pan_x += (-d.x * rightX + d.y * fwdX * pitchScale) * scale;
                ui.world3d_pan_z += (-d.x * rightZ + d.y * fwdZ * pitchScale) * scale;
                ui.world3d_follow_bot = false;
            }
        } else if (!io.KeyShift && ImGui::IsMouseReleased(ImGuiMouseButton_Left)) {
            ImVec2 drag_d = ImGui::GetMouseDragDelta(ImGuiMouseButton_Left);
            if (std::hypot(drag_d.x, drag_d.y) < 4.0f && hoverHit.hit) {
                int tx = w3.originX + hoverHit.dx;
                int ty = w3.originY + hoverHit.dy + 1;
                int tz = w3.originZ + hoverHit.dz;
                auto p = mini_json::Value::make_obj();
                p.obj["x"] = mini_json::Value::make_num(tx);
                p.obj["y"] = mini_json::Value::make_num(ty);
                p.obj["z"] = mini_json::Value::make_num(tz);
                post_bot(b.id, "/goto", p);
                char msg[96];
                std::snprintf(msg, sizeof(msg), "Walk-To (%d, %d, %d)", tx, ty, tz);
                ui.show_toast(ui.coords_hidden_runtime ? "Walk-To sent" : msg);
            }
        }
    } else if (ui.world3d_selecting && !ImGui::IsMouseDown(ImGuiMouseButton_Left)) {
        ui.world3d_selecting = false;
    }

    cam.panX = ui.world3d_pan_x;
    cam.panY = ui.world3d_pan_y;
    cam.panZ = ui.world3d_pan_z;
    cam.followBot = ui.world3d_follow_bot;

    int sMinX = 0, sMinY = 0, sMinZ = 0, sMaxX = 0, sMaxY = 0, sMaxZ = 0;
    if (ui.world3d_has_sel && snapOk) {
        sMinX = std::min(ui.world3d_sel_a[0], ui.world3d_sel_b[0]) - w3.originX;
        sMinY = std::min(ui.world3d_sel_a[1], ui.world3d_sel_b[1]) - w3.originY;
        sMinZ = std::min(ui.world3d_sel_a[2], ui.world3d_sel_b[2]) - w3.originZ;
        sMaxX = std::max(ui.world3d_sel_a[0], ui.world3d_sel_b[0]) - w3.originX;
        sMaxY = std::max(ui.world3d_sel_a[1], ui.world3d_sel_b[1]) - w3.originY;
        sMaxZ = std::max(ui.world3d_sel_a[2], ui.world3d_sel_b[2]) - w3.originZ;
    }

    uint32_t texId = g_world3d_renderer.render(
        w3, cam,
        static_cast<int>(sz.x), static_cast<int>(sz.y),
        (hovered && hoverHit.hit) ? &hoverHit : nullptr,
        ui.world3d_has_sel && snapOk,
        sMinX, sMinY, sMinZ, sMaxX, sMaxY, sMaxZ,
        g_theme.accent.x, g_theme.accent.y, g_theme.accent.z,
        b.username
    );

    ImDrawList* dl = ImGui::GetWindowDrawList();
    dl->PushClipRect(p0, p1, true);
    if (texId != 0) {
        dl->AddImage(ImTextureRef(static_cast<ImTextureID>(texId)), p0, p1, ImVec2(0, 1), ImVec2(1, 0));
    } else {
        dl->AddRectFilled(p0, p1, IM_COL32(11, 15, 22, 255));
    }
    dl->AddRect(p0, p1, IM_COL32(75, 92, 122, 160), 6.0f, 0, 1.2f);

    if (!snapOk || w3.voxels.empty()) {
        dl->AddText(ImVec2(p0.x + 18, p0.y + 18), IM_COL32(210, 220, 238, 230),
            "Waiting for world chunks...");
    } else {
        auto draw_pill = [&](ImVec2 pos, const char* txt, ImU32 bg, ImU32 border, ImU32 txtCol) {
            ImVec2 ts = ImGui::CalcTextSize(txt);
            ImVec2 a(pos.x - ts.x * 0.5f - 7.0f, pos.y - ts.y * 0.5f - 3.5f);
            ImVec2 c(pos.x + ts.x * 0.5f + 7.0f, pos.y + ts.y * 0.5f + 3.5f);
            dl->AddRectFilled(a, c, bg, 5.0f);
            dl->AddRect(a, c, border, 5.0f, 0, 1.2f);
            dl->AddText(ImVec2(a.x + 7.0f, a.y + 3.5f), txtCol, txt);
        };

        if (ui.world3d_show_badges) {
            for (const auto& bd : w3.badges) {
                ImVec2 sp;
                if (g_world3d_renderer.projectToScreen(cam, w3, bd.dx + 0.5f, bd.dy, bd.dz + 0.5f, p0, sz, sp)) {
                    ImU32 bdr = IM_COL32(245, 158, 11, 220);
                    if (bd.kind == "machine") bdr = IM_COL32(244, 63, 94, 220);
                    else if (bd.kind == "crop") bdr = IM_COL32(34, 197, 94, 220);
                    draw_pill(sp, bd.label.c_str(), IM_COL32(14, 18, 26, 210), bdr, IM_COL32(245, 248, 252, 255));
                }
            }
        }

        auto draw_skin_head = [&](ImVec2 topLeft, float iconSz, uint32_t skinTex, int sw, int sh) {
            if (!skinTex || sw <= 0 || sh <= 0) return;
            ImVec2 br(topLeft.x + iconSz, topLeft.y + iconSz);
            float invW = 1.0f / static_cast<float>(sw);
            float invH = 1.0f / static_cast<float>(sh);
            dl->AddImage(ImTextureRef(static_cast<ImTextureID>(skinTex)), topLeft, br,
                         ImVec2(8.0f * invW, 8.0f * invH), ImVec2(16.0f * invW, 16.0f * invH));
            dl->AddImage(ImTextureRef(static_cast<ImTextureID>(skinTex)),
                         ImVec2(topLeft.x - 1.0f, topLeft.y - 1.0f), ImVec2(br.x + 1.0f, br.y + 1.0f),
                         ImVec2(40.0f * invW, 8.0f * invH), ImVec2(48.0f * invW, 16.0f * invH));
        };

        auto draw_player_pill = [&](ImVec2 pos, const std::string& uname, ImU32 bg, ImU32 border, ImU32 txtCol) {
            uint32_t sTex = 0; int sw = 0, sh = 0;
            bool hasSkin = g_world3d_renderer.getSkinTexture(uname, sTex, sw, sh);
            ImVec2 ts = ImGui::CalcTextSize(uname.c_str());
            float iconSz = hasSkin ? 16.0f : 0.0f;
            float gap = hasSkin ? 5.0f : 0.0f;
            float totalW = iconSz + gap + ts.x;
            float totalH = std::max(ts.y, iconSz);
            ImVec2 a(pos.x - totalW * 0.5f - 6.0f, pos.y - totalH * 0.5f - 3.5f);
            ImVec2 c(pos.x + totalW * 0.5f + 6.0f, pos.y + totalH * 0.5f + 3.5f);
            dl->AddRectFilled(a, c, bg, 5.0f);
            dl->AddRect(a, c, border, 5.0f, 0, 1.2f);
            float xCur = a.x + 6.0f;
            if (hasSkin) {
                draw_skin_head(ImVec2(xCur, a.y + (c.y - a.y - iconSz) * 0.5f), iconSz, sTex, sw, sh);
                xCur += iconSz + gap;
            }
            dl->AddText(ImVec2(xCur, a.y + (c.y - a.y - ts.y) * 0.5f), txtCol, uname.c_str());
        };

        {
            ImVec2 bsp;
            if (g_world3d_renderer.projectToScreen(cam, w3, w3.botX, w3.botY + 2.35f, w3.botZ, p0, sz, bsp)) {
                draw_player_pill(bsp, b.username, IM_COL32(12, 17, 26, 225), ImGui::GetColorU32(g_theme.accent), IM_COL32(255, 255, 255, 255));
            }
        }
        for (const auto& pl : w3.players) {
            ImVec2 psp;
            if (g_world3d_renderer.projectToScreen(cam, w3, pl.dx, pl.dy + 2.3f, pl.dz, p0, sz, psp)) {
                ImU32 bdr = pl.trusted ? IM_COL32(16, 185, 129, 230) : IM_COL32(239, 68, 68, 230);
                draw_player_pill(psp, pl.name, IM_COL32(12, 16, 24, 220), bdr, IM_COL32(248, 250, 252, 255));
            }
        }

        // Top-left Live Stats HUD + Bot Portrait
        {
            uint32_t selfTex = 0; int selfW = 0, selfH = 0;
            bool hasSelfSkin = g_world3d_renderer.getSkinTexture(b.username, selfTex, selfW, selfH);
            char hud[224];
            const char* dimName = (w3.dimension == 1) ? "Nether" : (w3.dimension == 2 ? "End" : "Overworld");
            std::snprintf(hud, sizeof(hud), "%s  |  %zu blocks  |  Chests: %d  |  Farms: %d  |  Lava: %d",
                dimName, w3.voxels.size(), w3.statChests, w3.statMachines + w3.statCrops, w3.statLava);
            ImVec2 ts = ImGui::CalcTextSize(hud);
            float headSz = hasSelfSkin ? 24.0f : 0.0f;
            float padLeft = hasSelfSkin ? (headSz + 16.0f) : 8.0f;
            float boxH = std::max(ts.y + 10.0f, headSz + 10.0f);
            ImVec2 ha(p0.x + 10, p0.y + 10);
            ImVec2 hb(ha.x + padLeft + ts.x + 10.0f, ha.y + boxH);
            dl->AddRectFilled(ha, hb, IM_COL32(12, 16, 24, 215), 6.0f);
            dl->AddRect(ha, hb, IM_COL32(82, 100, 130, 165), 6.0f, 0, 1.0f);
            if (hasSelfSkin) {
                ImVec2 hPos(ha.x + 6.0f, ha.y + (boxH - headSz) * 0.5f);
                draw_skin_head(hPos, headSz, selfTex, selfW, selfH);
                dl->AddRect(ImVec2(hPos.x - 1, hPos.y - 1), ImVec2(hPos.x + headSz + 1, hPos.y + headSz + 1),
                            ImGui::GetColorU32(g_theme.accent), 2.0f, 0, 1.2f);
            }
            dl->AddText(ImVec2(ha.x + padLeft, ha.y + (boxH - ts.y) * 0.5f), IM_COL32(236, 242, 250, 255), hud);
        }

        // Mini Compass: fixed N/E/S/W dial bezel + rotating heading needle (never drags 'N' around!)
        {
            ImVec2 cc(fab_center.x - 48.0f, fab_center.y);
            const float cr = 20.0f;
            dl->AddCircleFilled(cc, cr, IM_COL32(12, 16, 24, 215), 28);
            dl->AddCircle(cc, cr, IM_COL32(90, 108, 138, 185), 28, 1.2f);
            // Subtle fixed E / S / W bezel ticks
            dl->AddLine(ImVec2(cc.x + cr - 4.0f, cc.y), ImVec2(cc.x + cr - 1.5f, cc.y), IM_COL32(140, 156, 180, 165), 1.2f);
            dl->AddLine(ImVec2(cc.x - cr + 1.5f, cc.y), ImVec2(cc.x - cr + 4.0f, cc.y), IM_COL32(140, 156, 180, 165), 1.2f);
            dl->AddLine(ImVec2(cc.x, cc.y + cr - 4.0f), ImVec2(cc.x, cc.y + cr - 1.5f), IM_COL32(140, 156, 180, 165), 1.2f);
            // Fixed 'N' badge centered at top of the dial
            ImFont* f_cmp = g_fonts.semibold ? g_fonts.semibold : ImGui::GetFont();
            ImVec2 n_sz = f_cmp->CalcTextSizeA(10.5f, FLT_MAX, 0.0f, "N");
            dl->AddText(f_cmp, 10.5f, ImVec2(cc.x - n_sz.x * 0.5f, cc.y - cr + 1.5f), IM_COL32(252, 110, 110, 255), "N");
            // Rotating heading needle: yaw=0 -> North (up), yaw=90 -> West (left), yaw=180 -> South (down), yaw=270 -> East (right)
            float yr = (isTop2D ? 0.0f : ui.world3d_yaw) * 3.14159265f / 180.0f;
            float hx = -std::sin(yr) * 10.5f;
            float hy = -std::cos(yr) * 10.5f;
            dl->AddLine(cc, ImVec2(cc.x + hx, cc.y + hy), IM_COL32(239, 68, 68, 255), 2.3f);
            dl->AddLine(cc, ImVec2(cc.x - hx * 0.55f, cc.y - hy * 0.55f), IM_COL32(168, 184, 206, 205), 1.7f);
            dl->AddCircleFilled(cc, 2.2f, IM_COL32(240, 245, 252, 240), 12);
        }

        if (ui.world3d_show_badges && hovered && hoverHit.hit && !ui.world3d_selecting) {
            int hx = w3.originX + hoverHit.dx;
            int hy = w3.originY + hoverHit.dy;
            int hz = w3.originZ + hoverHit.dz;
            if (ui.coords_hidden_runtime) {
                ImGui::SetTooltip("%s", WorldRenderer3D::materialName(hoverHit.matId));
            } else {
                ImGui::SetTooltip("%s  (%d, %d, %d)",
                    WorldRenderer3D::materialName(hoverHit.matId), hx, hy, hz);
            }
        }
    }
    dl->PopClipRect();

    // Circular Floating Toggle Button for Map Sidebar Drawer (dead-center vector gear / X)
    {
        ImGui::SetCursorScreenPos(ImVec2(fab_center.x - fab_r, fab_center.y - fab_r));
        bool fab_clicked = ImGui::InvisibleButton("##w3_drawer_fab", ImVec2(fab_r * 2.0f, fab_r * 2.0f));
        bool fab_hov = ImGui::IsItemHovered();
        if (fab_clicked) {
            ui.world3d_drawer_open = !ui.world3d_drawer_open;
            g_sfx.play(SfxKind::Click);
        }
        ImVec4 bg_c = ui.world3d_drawer_open ? g_theme.accent
                    : (fab_hov ? ImVec4(0.16f, 0.20f, 0.29f, 0.96f) : ImVec4(0.06f, 0.08f, 0.13f, 0.92f));
        ImU32 bdr_c = ImGui::GetColorU32((ui.world3d_drawer_open || fab_hov) ? g_theme.accent_hover : g_theme.border);
        dl->AddCircleFilled(fab_center, fab_r, ImGui::GetColorU32(bg_c), 36);
        dl->AddCircle(fab_center, fab_r, bdr_c, 36, (ui.world3d_drawer_open || fab_hov) ? 2.0f : 1.3f);

        ImU32 ic_col = ui.world3d_drawer_open ? IM_COL32(10, 14, 22, 255) : ImGui::GetColorU32(g_theme.text_primary);
        if (ui.world3d_drawer_open) {
            const float d = 5.5f;
            dl->AddLine(ImVec2(fab_center.x - d, fab_center.y - d), ImVec2(fab_center.x + d, fab_center.y + d), ic_col, 2.3f);
            dl->AddLine(ImVec2(fab_center.x + d, fab_center.y - d), ImVec2(fab_center.x - d, fab_center.y + d), ic_col, 2.3f);
        } else {
            // Mathematically centered 8-tooth vector gear icon
            const float r_ring = 5.4f;
            const float r_in = 6.0f;
            const float r_out = 9.0f;
            for (int t = 0; t < 8; ++t) {
                float a = t * (3.14159265f * 0.25f);
                float ca = std::cos(a), sa = std::sin(a);
                dl->AddLine(
                    ImVec2(fab_center.x + ca * r_in, fab_center.y + sa * r_in),
                    ImVec2(fab_center.x + ca * r_out, fab_center.y + sa * r_out),
                    ic_col, 2.5f
                );
            }
            dl->AddCircle(fab_center, r_ring, ic_col, 24, 2.3f);
            dl->AddCircleFilled(fab_center, 2.1f, ImGui::GetColorU32(bg_c), 16);
        }
        if (fab_hov) ImGui::SetTooltip(ui.world3d_drawer_open ? "Close Map Controls" : "Map Controls");
    }

    // Animated Slide-Out Map Controls Sidebar Drawer
    if (drawer_vis_w > 6.0f) {
        float dr_h = std::max(140.0f, sz.y - 16.0f);
        ImVec2 dr_pos(p1.x - drawer_vis_w - 8.0f, p0.y + 8.0f);
        ImGui::SetCursorScreenPos(dr_pos);
        ImGui::PushStyleVar(ImGuiStyleVar_Alpha, std::clamp(ui.world3d_drawer_anim, 0.0f, 1.0f));
        ImGui::PushStyleColor(ImGuiCol_ChildBg, ImVec4(0.055f, 0.068f, 0.102f, 0.95f));
        ImGui::PushStyleColor(ImGuiCol_Border, ImVec4(g_theme.accent.x, g_theme.accent.y, g_theme.accent.z, 0.55f));
        ImGui::PushStyleVar(ImGuiStyleVar_ChildRounding, 11.0f);
        ImGui::PushStyleVar(ImGuiStyleVar_WindowPadding, ImVec2(12, 12));
        if (ImGui::BeginChild("##w3_sidebar_drawer", ImVec2(drawer_vis_w, dr_h), ImGuiChildFlags_Borders)) {
            if (g_fonts.semibold) ImGui::PushFont(g_fonts.semibold);
            ImGui::TextColored(g_theme.accent_hover, FA_GLOBE "  Map Controls");
            if (g_fonts.semibold) ImGui::PopFont();
            ImGui::Separator();
            ImGui::Spacing();

            // View Mode
            ImGui::TextColored(g_theme.text_muted, "View Mode");
            auto drawer_mode_btn = [&](const char* lbl, int modeId) {
                bool act = (ui.world_view_mode == modeId);
                ImGui::PushStyleColor(ImGuiCol_Button, act ? g_theme.accent : g_theme.bg_card);
                ImGui::PushStyleColor(ImGuiCol_Text, act ? ImVec4(0.04f, 0.06f, 0.09f, 1.0f) : g_theme.text_primary);
                if (ImGui::Button(lbl, ImVec2(-1, 28))) {
                    ui.world_view_mode = modeId;
                    g_sfx.play(SfxKind::Click);
                    if (modeId == 0) {
                        ui.world3d_pitch = std::clamp(ui.world3d_pitch, 12.0f, 78.0f);
                    } else if (modeId == 1) {
                        ui.world3d_pitch = std::clamp(ui.world3d_pitch, -45.0f, 45.0f);
                        if (ui.world3d_pitch > 40.0f) ui.world3d_pitch = 22.0f;
                    }
                }
                ImGui::PopStyleColor(2);
            };
            drawer_mode_btn("3D Isometric##wm0", 0);
            drawer_mode_btn("Free 3D##wm1", 1);
            drawer_mode_btn("Top-Down 2D##wm2", 2);

            ImGui::Spacing();
            ImGui::Separator();
            ImGui::Spacing();

            // Camera Quick Controls (Symmetrical 2x2 Grid)
            ImGui::TextColored(g_theme.text_muted, "Camera");
            if (ImGui::BeginTable("##w3d_cam_grid", 2, ImGuiTableFlags_SizingStretchSame)) {
                if (!isTop2D) {
                    ImGui::TableNextRow();
                    ImGui::TableNextColumn();
                    if (SubtleButton("Low 3D##w3low", ImVec2(-1, 28))) { ui.world3d_pitch = 24.0f; }
                    ImGui::TableNextColumn();
                    if (SubtleButton("Reset##w3rst", ImVec2(-1, 28))) {
                        ui.world3d_yaw = 45.0f; ui.world3d_pitch = isFree3D ? 38.0f : 48.0f; ui.world3d_zoom = 38.0f;
                        ui.world3d_pan_x = 0.0f; ui.world3d_pan_y = 0.0f; ui.world3d_pan_z = 0.0f;
                        ui.world3d_follow_bot = true;
                        ui.world3d_has_sel = false;
                    }
                    ImGui::TableNextRow();
                    ImGui::TableNextColumn();
                    if (SubtleButton("< 90°##w3rl", ImVec2(-1, 28))) { ui.world3d_yaw = std::fmod(ui.world3d_yaw - 90.0f + 360.0f, 360.0f); }
                    ImGui::TableNextColumn();
                    if (SubtleButton("90° >##w3rr", ImVec2(-1, 28))) { ui.world3d_yaw = std::fmod(ui.world3d_yaw + 90.0f, 360.0f); }
                } else {
                    ImGui::TableNextRow();
                    ImGui::TableNextColumn();
                    if (SubtleButton("Reset##w3rst2", ImVec2(-1, 28))) {
                        ui.world3d_zoom = 38.0f;
                        ui.world3d_pan_x = 0.0f; ui.world3d_pan_y = 0.0f; ui.world3d_pan_z = 0.0f;
                        ui.world3d_follow_bot = true;
                        ui.world3d_has_sel = false;
                    }
                    ImGui::TableNextColumn();
                    if (SubtleButton("Center##w3ctr", ImVec2(-1, 28))) {
                        ui.world3d_follow_bot = true;
                        ui.world3d_pan_x = 0.0f; ui.world3d_pan_y = 0.0f; ui.world3d_pan_z = 0.0f;
                    }
                }
                ImGui::EndTable();
            }

            ImGui::Spacing();
            ImGui::TextColored(g_theme.text_muted, "Render Radius");
            const char* r3_opts[] = { "R=32", "R=64", "R=96", "R=128", "R=160" };
            ImGui::SetNextItemWidth(-1);
            ImGui::Combo("##w3rad", &ui.world3d_radius_idx, r3_opts, 5);

            ImGui::Spacing();
            ImGui::Separator();
            ImGui::Spacing();

            // Display Toggles
            float rx = ImGui::GetWindowContentRegionMax().x - 42.0f;
            auto dr_toggle = [&](const char* lbl, const char* id, bool* v) -> bool {
                ImGui::AlignTextToFramePadding();
                ImGui::Text("%s", lbl);
                ImGui::SameLine(rx);
                return ToggleSwitch(id, v);
            };
            if (dr_toggle("Follow Bot", "##w3fol", &ui.world3d_follow_bot) && ui.world3d_follow_bot) {
                ui.world3d_pan_x = 0.0f; ui.world3d_pan_y = 0.0f; ui.world3d_pan_z = 0.0f;
            }
            dr_toggle("Block Labels", "##w3bdg", &ui.world3d_show_badges);
            dr_toggle("Grid", "##w3grd", &ui.world3d_show_grid);
            if (dr_toggle("Cut Y", "##w3cut", &ui.world3d_cut_enabled) && ui.world3d_cut_enabled && w3.valid) {
                ui.world3d_cut_y = w3.originY + 12;
            }
            if (ui.world3d_cut_enabled) {
                ImGui::Spacing();
                if (ImGui::BeginTable("##w3cut_row", 3, ImGuiTableFlags_SizingStretchProp)) {
                    ImGui::TableSetupColumn("##cm", ImGuiTableColumnFlags_WidthFixed, 34.0f);
                    ImGui::TableSetupColumn("##cv", ImGuiTableColumnFlags_WidthStretch, 1.0f);
                    ImGui::TableSetupColumn("##cp", ImGuiTableColumnFlags_WidthFixed, 34.0f);
                    ImGui::TableNextRow();
                    ImGui::TableNextColumn(); if (SubtleButton("-##w3cm", ImVec2(-1, 28))) ui.world3d_cut_y -= 2;
                    ImGui::TableNextColumn(); ImGui::SetNextItemWidth(-1); ImGui::InputInt("##w3cy", &ui.world3d_cut_y, 0, 0);
                    ImGui::TableNextColumn(); if (SubtleButton("+##w3cp", ImVec2(-1, 28))) ui.world3d_cut_y += 2;
                    ImGui::EndTable();
                }
            }
        }
        ImGui::EndChild();
        ImGui::PopStyleVar(3);
        ImGui::PopStyleColor(2);
    }

    // Bottom Selection Action Bar (shown only when a box is selected via Shift+Drag)
    if (ui.world3d_has_sel && snapOk) {
        int ax = std::min(ui.world3d_sel_a[0], ui.world3d_sel_b[0]);
        int ay = std::min(ui.world3d_sel_a[1], ui.world3d_sel_b[1]);
        int az = std::min(ui.world3d_sel_a[2], ui.world3d_sel_b[2]);
        int bx2 = std::max(ui.world3d_sel_a[0], ui.world3d_sel_b[0]);
        int by2 = std::max(ui.world3d_sel_a[1], ui.world3d_sel_b[1]);
        int bz2 = std::max(ui.world3d_sel_a[2], ui.world3d_sel_b[2]);
        int wx_d = bx2 - ax + 1, wy_d = by2 - ay + 1, wz_d = bz2 - az + 1;
        int totalBlk = wx_d * wy_d * wz_d;

        ImVec2 barPos(p0.x + 12.0f, p1.y - 46.0f);
        ImGui::SetCursorScreenPos(barPos);
        ImGui::PushStyleColor(ImGuiCol_ChildBg, ImVec4(0.06f, 0.08f, 0.12f, 0.94f));
        ImGui::PushStyleColor(ImGuiCol_Border, ImVec4(0.98f, 0.82f, 0.18f, 0.90f));
        ImGui::PushStyleVar(ImGuiStyleVar_ChildRounding, 7.0f);
        if (ImGui::BeginChild("##w3selbar", ImVec2(std::min(sz.x - 24.0f, 640.0f), 36.0f), ImGuiChildFlags_Borders)) {
            ImGui::SetCursorPos(ImVec2(10, 9));
            ImGui::TextColored(ImVec4(1.0f, 0.88f, 0.28f, 1.0f), "%d blocks (%dx%dx%d)", totalBlk, wx_d, wy_d, wz_d);
            ImGui::SameLine(0, 12);
            ImGui::SetCursorPosY(4);
            if (SubtleButton("Walk-To##w3sw", ImVec2(82, 26))) {
                auto p = mini_json::Value::make_obj();
                p.obj["x"] = mini_json::Value::make_num((ax + bx2) / 2);
                p.obj["y"] = mini_json::Value::make_num(by2 + 1);
                p.obj["z"] = mini_json::Value::make_num((az + bz2) / 2);
                post_bot(b.id, "/goto", p);
                ui.show_toast("Walking to selection");
            }
            ImGui::SameLine(0, 6);
            if (SubtleButton("Set Quarry##w3sq", ImVec2(92, 26))) {
                ui.quarry_mode = 1;
                ui.quarry_x1 = ax; ui.quarry_y1 = ay; ui.quarry_z1 = az;
                ui.quarry_x2 = bx2; ui.quarry_y2 = by2; ui.quarry_z2 = bz2;
                ui.show_toast("Quarry bounds set");
            }
            ImGui::SameLine(0, 6);
            if (SubtleButton("Set Origin##w3so", ImVec2(88, 26))) {
                ui.schem_orig_x = ax; ui.schem_orig_y = ay; ui.schem_orig_z = az;
                ui.show_toast("Schematic origin set");
            }
            if (totalBlk == 1) {
                ImGui::SameLine(0, 6);
                if (SubtleButton("Break##w3sb", ImVec2(68, 26))) {
                    auto p = mini_json::Value::make_obj();
                    p.obj["x"] = mini_json::Value::make_num(ax);
                    p.obj["y"] = mini_json::Value::make_num(ay);
                    p.obj["z"] = mini_json::Value::make_num(az);
                    post_bot(b.id, "/break", p);
                    ui.show_toast("Breaking block...");
                }
            }
            ImGui::SameLine(0, 6);
            if (SubtleButton("Cancel##w3sx", ImVec2(68, 26))) {
                ui.world3d_has_sel = false;
                ui.world3d_selecting = false;
            }
        }
        ImGui::EndChild();
        ImGui::PopStyleVar();
        ImGui::PopStyleColor(2);
    }
}

static void render_sign_and_form_banner(UiState& ui, const BotSnapshot& b) {
    if (b.signEditor.open) {
        int focus_idx = std::clamp(b.signEditor.inputLine, 0, 3);
        if (ui.sign_synced_opened_at != b.signEditor.openedAt || ui.sign_synced_bot_id != b.id) {
            ui.sign_synced_opened_at = b.signEditor.openedAt;
            ui.sign_synced_bot_id = b.id;
            ui.sign_focus_line0 = true;
            for (int i = 0; i < 4; ++i) {
                std::string line_val = b.signEditor.lines[i];
                if (i == focus_idx && line_val.find_first_not_of(" \t") == std::string::npos) {
                    line_val.clear();
                }
                std::snprintf(ui.sign_lines_buf[i], sizeof(ui.sign_lines_buf[i]), "%s", line_val.c_str());
            }
        }

        ImGui::PushStyleColor(ImGuiCol_ChildBg, ImVec4(0.18f, 0.14f, 0.09f, 0.96f));
        ImGui::PushStyleColor(ImGuiCol_Border, ImVec4(0.84f, 0.62f, 0.28f, 0.95f));
        ImGui::PushStyleVar(ImGuiStyleVar_ChildRounding, 10.0f);
        ImGui::PushStyleVar(ImGuiStyleVar_WindowPadding, ImVec2(14, 12));
        if (ImGui::BeginChild("##sign_editor_banner", ImVec2(0, 218), ImGuiChildFlags_Borders)) {
            ImGui::TextColored(ImVec4(0.98f, 0.80f, 0.42f, 1.0f),
                               "SIGN INPUT  (%d, %d, %d)%s  [Target: Line %d]",
                               b.signEditor.x, b.signEditor.y, b.signEditor.z,
                               b.signEditor.isFront ? "" : " [Back]",
                               focus_idx + 1);
            ImGui::Spacing();

            bool submit_now = false;
            float avail_w = ImGui::GetContentRegionAvail().x;
            for (int i = 0; i < 4; ++i) {
                char lbl[32];
                std::snprintf(lbl, sizeof(lbl), i == focus_idx ? "Line %d *" : "Line %d", i + 1);
                ImGui::AlignTextToFramePadding();
                ImGui::TextColored(i == focus_idx ? ImVec4(0.98f, 0.80f, 0.42f, 1.0f) : g_theme.text_muted, "%s", lbl);
                ImGui::SameLine(72.0f);
                ImGui::SetNextItemWidth(std::max(180.0f, avail_w - 76.0f));
                if (i == focus_idx && ui.sign_focus_line0) {
                    ImGui::SetKeyboardFocusHere();
                    ui.sign_focus_line0 = false;
                }
                char inp_id[32];
                std::snprintf(inp_id, sizeof(inp_id), "##sign_line_%d", i);
                if (ImGui::InputText(inp_id, ui.sign_lines_buf[i], sizeof(ui.sign_lines_buf[i]),
                                     ImGuiInputTextFlags_EnterReturnsTrue)) {
                    submit_now = true;
                }
            }
            ImGui::Spacing();
            if (ImGui::BeginTable("##sign_btns", 2, ImGuiTableFlags_SizingStretchSame)) {
                ImGui::TableNextRow();
                ImGui::TableNextColumn();
                if (AccentButton("Submit Sign", ImVec2(-1, 30)) || submit_now) {
                    auto p = mini_json::Value::make_obj();
                    auto arr = mini_json::Value::make_arr();
                    for (int i = 0; i < 4; ++i) {
                        arr.arr.push_back(mini_json::Value::make_str(ui.sign_lines_buf[i]));
                    }
                    p.obj["lines"] = std::move(arr);
                    post_bot(b.id, "/sign", p);
                    ui.show_toast("Sign submitted");
                }
                ImGui::TableNextColumn();
                if (SubtleButton("Cancel", ImVec2(-1, 30))) {
                    auto p = mini_json::Value::make_obj();
                    p.obj["cancel"] = mini_json::Value::make_bool(true);
                    post_bot(b.id, "/sign", p);
                    ui.show_toast("Sign cancelled");
                }
                ImGui::EndTable();
            }
        }
        ImGui::EndChild();
        ImGui::PopStyleVar(2);
        ImGui::PopStyleColor(2);
        ImGui::Spacing();
    }

    if (b.modalForm.open) {
        if (ui.form_synced_opened_at != b.modalForm.openedAt || ui.form_synced_bot_id != b.id) {
            ui.form_synced_opened_at = b.modalForm.openedAt;
            ui.form_synced_bot_id = b.id;
            ui.form_focus_first = true;
            size_t n = b.modalForm.elements.size();
            ui.form_input_vals.assign(n, "");
            ui.form_toggle_vals.assign(n, false);
            ui.form_idx_vals.assign(n, 0);
            ui.form_slider_vals.assign(n, 0.0f);
            for (size_t i = 0; i < n; ++i) {
                const auto& el = b.modalForm.elements[i];
                ui.form_input_vals[i] = el.defaultStr;
                ui.form_toggle_vals[i] = el.defaultBool;
                ui.form_idx_vals[i] = static_cast<int>(el.defaultNum);
                ui.form_slider_vals[i] = static_cast<float>(el.defaultNum);
            }
        }

        ImGui::PushStyleColor(ImGuiCol_ChildBg, ImVec4(0.10f, 0.14f, 0.20f, 0.96f));
        ImGui::PushStyleColor(ImGuiCol_Border, g_theme.accent);
        ImGui::PushStyleVar(ImGuiStyleVar_ChildRounding, 10.0f);
        ImGui::PushStyleVar(ImGuiStyleVar_WindowPadding, ImVec2(14, 12));
        float est_h = 110.0f + static_cast<float>(b.modalForm.elements.size() + b.modalForm.buttons.size()) * 34.0f;
        est_h = std::clamp(est_h, 130.0f, 320.0f);
        if (ImGui::BeginChild("##modal_form_banner", ImVec2(0, est_h), ImGuiChildFlags_Borders)) {
            ImGui::TextColored(g_theme.accent, "SERVER FORM: %s",
                               b.modalForm.title.empty() ? "Input Form" : b.modalForm.title.c_str());
            if (!b.modalForm.content.empty()) {
                ImGui::TextWrapped("%s", b.modalForm.content.c_str());
            }
            ImGui::Spacing();

            if (b.modalForm.type == "form") {
                for (const auto& btn : b.modalForm.buttons) {
                    char bid[64];
                    std::snprintf(bid, sizeof(bid), "%s##mfbtn%d", btn.text.c_str(), btn.index);
                    if (AccentButton(bid, ImVec2(-1, 28))) {
                        auto p = mini_json::Value::make_obj();
                        p.obj["response"] = mini_json::Value::make_num(btn.index);
                        post_bot(b.id, "/form", p);
                        ui.show_toast("Form option sent");
                    }
                }
            } else if (b.modalForm.type == "modal") {
                std::string b1 = b.modalForm.buttons.size() > 0 ? b.modalForm.buttons[0].text : "Yes";
                std::string b2 = b.modalForm.buttons.size() > 1 ? b.modalForm.buttons[1].text : "No";
                if (AccentButton((b1 + "##mfyes").c_str(), ImVec2(140, 30))) {
                    auto p = mini_json::Value::make_obj();
                    p.obj["response"] = mini_json::Value::make_bool(true);
                    post_bot(b.id, "/form", p);
                }
                ImGui::SameLine(0, 8);
                if (SubtleButton((b2 + "##mfno").c_str(), ImVec2(140, 30))) {
                    auto p = mini_json::Value::make_obj();
                    p.obj["response"] = mini_json::Value::make_bool(false);
                    post_bot(b.id, "/form", p);
                }
            } else if (b.modalForm.type == "custom_form") {
                bool submit_form = false;
                for (size_t i = 0; i < b.modalForm.elements.size(); ++i) {
                    const auto& el = b.modalForm.elements[i];
                    char eid[48];
                    std::snprintf(eid, sizeof(eid), "##mfel_%zu", i);
                    if (el.type == "label") {
                        ImGui::TextWrapped("%s", el.text.c_str());
                    } else if (el.type == "input") {
                        if (!el.text.empty()) ImGui::TextColored(g_theme.text_muted, "%s", el.text.c_str());
                        char tmp[256];
                        std::snprintf(tmp, sizeof(tmp), "%s", ui.form_input_vals[i].c_str());
                        ImGui::SetNextItemWidth(-1);
                        if (ui.form_focus_first) {
                            ImGui::SetKeyboardFocusHere();
                            ui.form_focus_first = false;
                        }
                        if (ImGui::InputTextWithHint(eid, el.placeholder.c_str(), tmp, sizeof(tmp),
                                                     ImGuiInputTextFlags_EnterReturnsTrue)) {
                            submit_form = true;
                        }
                        ui.form_input_vals[i] = tmp;
                    } else if (el.type == "toggle") {
                        bool tv = ui.form_toggle_vals[i];
                        if (ImGui::Checkbox((el.text + eid).c_str(), &tv)) ui.form_toggle_vals[i] = tv;
                    } else if (el.type == "slider") {
                        if (!el.text.empty()) ImGui::TextColored(g_theme.text_muted, "%s", el.text.c_str());
                        ImGui::SetNextItemWidth(-1);
                        ImGui::SliderFloat(eid, &ui.form_slider_vals[i],
                                           static_cast<float>(el.minVal), static_cast<float>(el.maxVal));
                    } else if ((el.type == "dropdown" || el.type == "step_slider") && !el.options.empty()) {
                        if (!el.text.empty()) ImGui::TextColored(g_theme.text_muted, "%s", el.text.c_str());
                        int cur = std::clamp(ui.form_idx_vals[i], 0, static_cast<int>(el.options.size()) - 1);
                        ImGui::SetNextItemWidth(-1);
                        if (ImGui::BeginCombo(eid, el.options[cur].c_str())) {
                            for (int oi = 0; oi < static_cast<int>(el.options.size()); ++oi) {
                                if (ImGui::Selectable(el.options[oi].c_str(), oi == cur)) ui.form_idx_vals[i] = oi;
                            }
                            ImGui::EndCombo();
                        }
                    }
                }
                ImGui::Spacing();
                if (AccentButton("Submit Form", ImVec2(140, 30)) || submit_form) {
                    auto p = mini_json::Value::make_obj();
                    auto arr = mini_json::Value::make_arr();
                    for (size_t i = 0; i < b.modalForm.elements.size(); ++i) {
                        const auto& el = b.modalForm.elements[i];
                        if (el.type == "input") arr.arr.push_back(mini_json::Value::make_str(ui.form_input_vals[i]));
                        else if (el.type == "toggle") arr.arr.push_back(mini_json::Value::make_bool(ui.form_toggle_vals[i]));
                        else if (el.type == "slider") arr.arr.push_back(mini_json::Value::make_num(ui.form_slider_vals[i]));
                        else if (el.type == "dropdown" || el.type == "step_slider") arr.arr.push_back(mini_json::Value::make_num(ui.form_idx_vals[i]));
                        else arr.arr.push_back(mini_json::Value::make_null());
                    }
                    p.obj["response"] = std::move(arr);
                    post_bot(b.id, "/form", p);
                    ui.show_toast("Form submitted");
                }
                ImGui::SameLine(0, 8);
            }
            if (SubtleButton("Close##mfcancel", ImVec2(110, 30))) {
                auto p = mini_json::Value::make_obj();
                p.obj["cancel"] = mini_json::Value::make_bool(true);
                post_bot(b.id, "/form", p);
                ui.show_toast("Form closed");
            }
        }
        ImGui::EndChild();
        ImGui::PopStyleVar(2);
        ImGui::PopStyleColor(2);
        ImGui::Spacing();
    }
}

static void render_subtab_inventory(UiState& ui, const BotSnapshot& b) {
    if (!ImGui::BeginChild("##inv_tab_scroll", ImGui::GetContentRegionAvail(), 0)) {
        ImGui::EndChild();
        return;
    }

    struct DragSlotPayload {
        char container[24];
        int slot;
    };

    auto send_swap = [&](const std::string& srcCont, int srcSlot, const std::string& dstCont, int dstSlot) {
        if (srcCont == dstCont && srcSlot == dstSlot) return;
        auto p = mini_json::Value::make_obj();
        p.obj["sourceSlot"] = mini_json::Value::make_num(srcSlot);
        p.obj["destSlot"] = mini_json::Value::make_num(dstSlot);
        p.obj["sourceContainer"] = mini_json::Value::make_str(srcCont);
        p.obj["destContainer"] = mini_json::Value::make_str(dstCont);
        post_bot(b.id, "/swap", p);
    };

    auto find_empty_inv_slot = [&]() -> int {
        for (int i = 0; i < 36; ++i) {
            if (static_cast<size_t>(i) >= b.inventory.size() || b.inventory[i].empty) return i;
        }
        return -1;
    };

    auto find_empty_container_slot = [&]() -> int {
        if (!b.containerOpen) return -1;
        for (size_t i = 0; i < b.containerSlots.size(); ++i) {
            if (b.containerSlots[i].empty) return static_cast<int>(i);
        }
        return -1;
    };

    auto armor_slot_for_item = [&](const std::string& itemName) -> int {
        std::string nm = to_lower(itemName);
        if (nm.find("helmet") != std::string::npos || nm.find("turtle_shell") != std::string::npos || nm.find("carved_pumpkin") != std::string::npos) return 0;
        if (nm.find("chestplate") != std::string::npos || nm.find("elytra") != std::string::npos) return 1;
        if (nm.find("leggings") != std::string::npos) return 2;
        if (nm.find("boots") != std::string::npos) return 3;
        return -1;
    };

    auto slot_human_label = [&](const std::string& cont, int idx) -> std::string {
        if (cont == "armor") {
            static const char* kA[4] = { "Helm", "Chest", "Legs", "Boots" };
            return (idx >= 0 && idx < 4) ? kA[idx] : "Armor";
        }
        if (cont == "offhand") return "Offhand";
        if (cont == "container") return "Container #" + std::to_string(idx + 1);
        return (idx < 9) ? ("Hotbar #" + std::to_string(idx + 1)) : ("Bag #" + std::to_string(idx + 1));
    };

    auto handle_right_click_quick = [&](const std::string& cont, int idx, const InvSlot& sl) {
        if (sl.empty) return;
        if (cont == "container") {
            int dst = find_empty_inv_slot();
            if (dst >= 0) {
                send_swap("container", idx, "hotbar_and_inventory", dst);
                ui.show_toast("Moved to inventory");
            } else {
                ui.show_toast("Inventory full");
            }
        } else if (cont == "armor" || cont == "offhand") {
            int dst = find_empty_inv_slot();
            if (dst >= 0) {
                send_swap(cont, idx, "hotbar_and_inventory", dst);
                ui.show_toast(cont == "armor" ? "Armor unequipped" : "Moved from offhand");
            } else {
                ui.show_toast("Inventory full");
            }
        } else {
            if (b.containerOpen) {
                int dst = find_empty_container_slot();
                if (dst >= 0) {
                    send_swap("hotbar_and_inventory", idx, "container", dst);
                    ui.show_toast("Moved to container");
                } else {
                    ui.show_toast("Container full");
                }
            } else {
                int aSlot = armor_slot_for_item(sl.name);
                if (aSlot >= 0) {
                    send_swap("hotbar_and_inventory", idx, "armor", aSlot);
                    ui.show_toast("Armor equipped");
                } else {
                    send_swap("hotbar_and_inventory", idx, "offhand", 0);
                    ui.show_toast("Moved to offhand");
                }
            }
        }
    };

    auto draw_interactive_slot = [&](const char* id, const std::string& cont, int idx, const InvSlot& sl, ImVec2 sz, bool extra_hl, const char* empty_label = nullptr) {
        bool is_move_src = (ui.swap_selecting_dst && ui.swap_has_src && ui.swap_src_container == cont && ui.swap_src_slot == idx);
        bool clicked = draw_inventory_slot_box(ui, id, sl, sz, extra_hl || is_move_src, empty_label);

        if (!sl.empty && ImGui::BeginDragDropSource(ImGuiDragDropFlags_SourceAllowNullID)) {
            DragSlotPayload pl{};
            std::snprintf(pl.container, sizeof(pl.container), "%s", cont.c_str());
            pl.slot = idx;
            ImGui::SetDragDropPayload("ISANC_INV_SLOT", &pl, sizeof(pl));
            const UiTexture* tex = ui.art.get_item_icon(sl.name);
            if (tex && tex->gl_id != 0) {
                ImGui::Image(ImTextureRef(static_cast<ImTextureID>(tex->gl_id)), ImVec2(24, 24));
                ImGui::SameLine(0, 6);
            }
            ImGui::Text("%s x%d", sl.displayName.empty() ? sl.name.c_str() : sl.displayName.c_str(), sl.count);
            ImGui::EndDragDropSource();
        }

        if (ImGui::BeginDragDropTarget()) {
            if (const ImGuiPayload* payload = ImGui::AcceptDragDropPayload("ISANC_INV_SLOT")) {
                if (payload->DataSize == static_cast<int>(sizeof(DragSlotPayload))) {
                    const auto* src = static_cast<const DragSlotPayload*>(payload->Data);
                    std::string sCont(src->container);
                    if (!(sCont == cont && src->slot == idx)) {
                        send_swap(sCont, src->slot, cont, idx);
                        ui.show_toast(("Moved " + slot_human_label(sCont, src->slot) + " -> " + slot_human_label(cont, idx)).c_str());
                    }
                }
            }
            ImGui::EndDragDropTarget();
        }

        if (ImGui::IsItemClicked(ImGuiMouseButton_Right)) {
            handle_right_click_quick(cont, idx, sl);
            return;
        }

        if (clicked) {
            if (ui.swap_selecting_dst) {
                if (!ui.swap_has_src) {
                    if (!sl.empty) {
                        ui.swap_src_container = cont;
                        ui.swap_src_slot = idx;
                        ui.swap_has_src = true;
                    }
                } else {
                    if (!(cont == ui.swap_src_container && idx == ui.swap_src_slot)) {
                        send_swap(ui.swap_src_container, ui.swap_src_slot, cont, idx);
                        ui.show_toast(("Moved " + slot_human_label(ui.swap_src_container, ui.swap_src_slot) + " -> " + slot_human_label(cont, idx)).c_str());
                    }
                    ui.swap_has_src = false;
                }
            } else {
                if (cont == "hotbar_and_inventory" && idx >= 0 && idx < 9) {
                    auto p = mini_json::Value::make_obj();
                    p.obj["slot"] = mini_json::Value::make_num(idx);
                    post_bot(b.id, "/hotbar", p);
                } else if (cont == "container") {
                    auto p = mini_json::Value::make_obj();
                    p.obj["slot"] = mini_json::Value::make_num(idx);
                    post_bot(b.id, "/container/click", p);
                } else {
                    if (!sl.empty) {
                        ui.swap_selecting_dst = true;
                        ui.swap_has_src = true;
                        ui.swap_src_container = cont;
                        ui.swap_src_slot = idx;
                    }
                }
            }
        }
    };

    if (ImGui::IsKeyPressed(ImGuiKey_Escape) && ui.swap_selecting_dst) {
        ui.swap_selecting_dst = false;
        ui.swap_has_src = false;
    }

    if (BeginCard("##inv_card", FA_BOX "  Inventory", ImVec2(0, 0))) {
        if (AccentButton("Sell (/sell)", ImVec2(130, 30))) {
            post_bot(b.id, "/sell");
            ui.show_toast("/sell sent");
        }
        ImGui::SameLine(0, 8);
        if (ui.swap_selecting_dst) {
            if (AccentButton("Done (Esc)", ImVec2(130, 30))) {
                ui.swap_selecting_dst = false;
                ui.swap_has_src = false;
            }
            if (ui.swap_has_src) {
                ImGui::SameLine(0, 10);
                ImGui::AlignTextToFramePadding();
                ImGui::TextColored(g_theme.warning, "From: %s",
                                   slot_human_label(ui.swap_src_container, ui.swap_src_slot).c_str());
            }
        } else {
            if (SubtleButton("Move / Swap", ImVec2(130, 30))) {
                ui.swap_selecting_dst = true;
                ui.swap_has_src = false;
            }
        }

        float cell_gap = sc(5.0f);
        float cell_w = std::max(sc(38.0f), (ImGui::GetContentRegionAvail().x - cell_gap * 8.0f) / 9.0f);
        float cell_h = std::clamp(cell_w * 0.82f, sc(38.0f), sc(56.0f));

        ImGui::Spacing();
        ImGui::TextColored(g_theme.text_muted, "Armor & Offhand");
        static const char* kArmorLabels[4] = { "Helm", "Chest", "Legs", "Boots" };
        for (int a = 0; a < 4; ++a) {
            if (a > 0) ImGui::SameLine(0, cell_gap);
            InvSlot sl = (static_cast<size_t>(a) < b.armor.size()) ? b.armor[a] : InvSlot{};
            char id[32];
            std::snprintf(id, sizeof(id), "##armor_slot_%d", a);
            draw_interactive_slot(id, "armor", a, sl, ImVec2(cell_w, cell_h), false, kArmorLabels[a]);
        }
        ImGui::SameLine(0, sc(16.0f));
        draw_interactive_slot("##offhand_slot_0", "offhand", 0, b.offhand, ImVec2(cell_w, cell_h), false, "Offhand");

        ImGui::Spacing();
        ImGui::TextColored(g_theme.text_muted, "Hotbar");
        for (size_t i = 0; i < 9; ++i) {
            if (i > 0) ImGui::SameLine(0, cell_gap);
            InvSlot sl = (i < b.inventory.size()) ? b.inventory[i] : InvSlot{};
            bool active_hb = (static_cast<int>(i) == b.selectedHotbarSlot);
            char id[32];
            std::snprintf(id, sizeof(id), "##inv_slot_%zu", i);
            draw_interactive_slot(id, "hotbar_and_inventory", static_cast<int>(i), sl, ImVec2(cell_w, cell_h), active_hb);
        }

        ImGui::Spacing();
        ImGui::TextColored(g_theme.text_muted, "Storage");
        for (size_t i = 9; i < 36; ++i) {
            if ((i - 9) % 9 != 0) ImGui::SameLine(0, cell_gap);
            InvSlot sl = (i < b.inventory.size()) ? b.inventory[i] : InvSlot{};
            char id[32];
            std::snprintf(id, sizeof(id), "##inv_slot_%zu", i);
            draw_interactive_slot(id, "hotbar_and_inventory", static_cast<int>(i), sl, ImVec2(cell_w, cell_h), false);
        }
    }
    EndCard();

    ImGui::Spacing();

    if (BeginCard("##chest_ctrl", FA_BOX "  Container", ImVec2(0, 0))) {
        if (!b.containerOpen) {
            if (ImGui::BeginTable("##chest_open_row", 5, ImGuiTableFlags_SizingStretchProp)) {
                ImGui::TableSetupColumn("##co1", ImGuiTableColumnFlags_WidthStretch, 0.28f);
                ImGui::TableSetupColumn("##co2", ImGuiTableColumnFlags_WidthStretch, 0.16f);
                ImGui::TableSetupColumn("##co3", ImGuiTableColumnFlags_WidthStretch, 0.16f);
                ImGui::TableSetupColumn("##co4", ImGuiTableColumnFlags_WidthStretch, 0.16f);
                ImGui::TableSetupColumn("##co5", ImGuiTableColumnFlags_WidthStretch, 0.24f);
                ImGui::TableNextRow();
                ImGui::TableNextColumn();
                if (AccentButton("Open Facing", ImVec2(-1, 30))) {
                    post_bot(b.id, "/container/open");
                    ui.show_toast("Opening container...");
                }
                ImGui::TableNextColumn(); ImGui::SetNextItemWidth(-1); ImGui::InputInt("##cx", &ui.chest_x, 0, 0);
                ImGui::TableNextColumn(); ImGui::SetNextItemWidth(-1); ImGui::InputInt("##cy", &ui.chest_y, 0, 0);
                ImGui::TableNextColumn(); ImGui::SetNextItemWidth(-1); ImGui::InputInt("##cz", &ui.chest_z, 0, 0);
                ImGui::TableNextColumn();
                if (SubtleButton("Open Coords", ImVec2(-1, 30))) {
                    auto p = mini_json::Value::make_obj();
                    p.obj["x"] = mini_json::Value::make_num(ui.chest_x);
                    p.obj["y"] = mini_json::Value::make_num(ui.chest_y);
                    p.obj["z"] = mini_json::Value::make_num(ui.chest_z);
                    post_bot(b.id, "/container/open", p);
                }
                ImGui::EndTable();
            }
        } else {
            ImGui::AlignTextToFramePadding();
            ImGui::TextColored(g_theme.online, "%s (%zu slots)",
                               b.containerType.empty() ? "Container" : b.containerType.c_str(),
                               b.containerSlots.size());
            ImGui::SameLine(0, 12);
            if (SubtleButton("Close Container", ImVec2(140, 28))) post_bot(b.id, "/container/close");
            ImGui::Spacing();

            float cell_gap = sc(5.0f);
            float cell_w = std::max(sc(38.0f), (ImGui::GetContentRegionAvail().x - cell_gap * 8.0f) / 9.0f);
            float cell_h = std::clamp(cell_w * 0.82f, sc(38.0f), sc(56.0f));
            for (size_t i = 0; i < b.containerSlots.size(); ++i) {
                if (i % 9 != 0) ImGui::SameLine(0, cell_gap);
                const auto& sl = b.containerSlots[i];
                char cid[32];
                std::snprintf(cid, sizeof(cid), "##cslot%zu", i);
                draw_interactive_slot(cid, "container", static_cast<int>(i), sl, ImVec2(cell_w, cell_h), false);
            }
        }
    }
    EndCard();

    ImGui::EndChild();
}

static void render_subtab_players(UiState& ui, const BotSnapshot& b) {
    if (!ImGui::BeginChild("##players_scroll", ImGui::GetContentRegionAvail(), 0)) {
        ImGui::EndChild();
        return;
    }
    float avail_w = ImGui::GetContentRegionAvail().x;
    bool stack_cols = avail_w < sc(640.0f);
    float col_w = stack_cols ? avail_w : (avail_w - sc(10.0f)) * 0.5f;

    auto add_friend_now = [&](const std::string& rawName) {
        std::string nm = rawName;
        while (!nm.empty() && (nm.front() == ' ' || nm.front() == '\t')) nm.erase(nm.begin());
        while (!nm.empty() && (nm.back() == ' ' || nm.back() == '\t')) nm.pop_back();
        if (nm.empty()) return;
        std::string low = to_lower(nm);
        while (!low.empty() && low.front() == '.') low.erase(low.begin());
        bool exists = false;
        for (const auto& w : ui.safety_edit.whitelist) {
            std::string wl = to_lower(w);
            while (!wl.empty() && wl.front() == '.') wl.erase(wl.begin());
            if (wl == low) { exists = true; break; }
        }
        if (!exists) ui.safety_edit.whitelist.push_back(nm);
        auto p = mini_json::Value::make_obj();
        p.obj["username"] = mini_json::Value::make_str(nm);
        g_backend.post_async("/api/friends", p);
        ui.show_toast((nm + " added to Friends").c_str());
    };

    auto remove_friend_now = [&](size_t idx) {
        if (idx >= ui.safety_edit.whitelist.size()) return;
        std::string nm = ui.safety_edit.whitelist[idx];
        ui.safety_edit.whitelist.erase(ui.safety_edit.whitelist.begin() + static_cast<long>(idx));
        g_backend.del_async("/api/friends/" + nm);
        ui.show_toast((nm + " removed from Friends").c_str());
    };

    auto is_in_friends = [&](const std::string& name) -> bool {
        std::string low = to_lower(name);
        while (!low.empty() && low.front() == '.') low.erase(low.begin());
        auto match_list = [&](const std::vector<std::string>& lst) {
            for (const auto& w : lst) {
                std::string wl = to_lower(w);
                while (!wl.empty() && wl.front() == '.') wl.erase(wl.begin());
                if (!wl.empty() && wl == low) return true;
            }
            return false;
        };
        return match_list(ui.safety_edit.whitelist) || match_list(b.safety.whitelist);
    };

    ImGui::BeginGroup();
    float radar_h = stack_cols ? sc(240.0f) : ImGui::GetContentRegionAvail().y;
    if (BeginCard("##players_radar", FA_USERS "  Nearby Players", ImVec2(col_w, radar_h))) {
        ImGui::SetNextItemWidth(-1);
        ImGui::InputTextWithHint("##pl_search", "Filter players...", ui.player_search, sizeof(ui.player_search));
        ImGui::Spacing();

        std::string fq = to_lower(ui.player_search);
        if (ImGui::BeginTable("##players_tbl", 4,
                ImGuiTableFlags_BordersInnerH | ImGuiTableFlags_RowBg | ImGuiTableFlags_ScrollY,
                ImGui::GetContentRegionAvail())) {
            ImGui::TableSetupColumn("Player", ImGuiTableColumnFlags_WidthStretch);
            ImGui::TableSetupColumn("Dist", ImGuiTableColumnFlags_WidthFixed, 68);
            ImGui::TableSetupColumn("Status", ImGuiTableColumnFlags_WidthFixed, 80);
            ImGui::TableSetupColumn("Action", ImGuiTableColumnFlags_WidthFixed, 96);
            ImGui::TableHeadersRow();

            for (size_t i = 0; i < b.nearbyPlayers.size(); ++i) {
                const auto& pl = b.nearbyPlayers[i];
                if (!fq.empty() && to_lower(pl.name).find(fq) == std::string::npos) continue;
                bool trusted = is_in_friends(pl.name);

                ImGui::TableNextRow();
                ImGui::TableNextColumn(); ImGui::Text("%s", pl.name.c_str());
                ImGui::TableNextColumn();
                if (pl.distance >= 0) ImGui::Text("%.1fm", pl.distance);
                else ImGui::Text("-");
                ImGui::TableNextColumn();
                ImGui::TextColored(trusted ? g_theme.online : g_theme.danger, trusted ? "Friend" : "Stranger");
                ImGui::TableNextColumn();
                ImGui::PushID(static_cast<int>(i));
                if (!trusted) {
                    if (SubtleButton("+ Friend", ImVec2(84, 24))) {
                        add_friend_now(pl.name);
                    }
                } else {
                    ImGui::TextColored(g_theme.online, "Safe");
                }
                ImGui::PopID();
            }
            ImGui::EndTable();
        }
    }
    EndCard();
    ImGui::EndGroup();

    if (stack_cols) ImGui::Spacing(); else ImGui::SameLine(0, sc(10.0f));

    ImGui::BeginGroup();
    if (BeginCard("##friends_card", FA_USERS "  Friends", ImVec2(col_w, 0))) {
        ImGui::SetNextItemWidth(std::max(120.0f, ImGui::GetContentRegionAvail().x - 94.0f));
        bool enter_add = ImGui::InputTextWithHint("##wl_add", "Username...", ui.whitelist_add_buf, sizeof(ui.whitelist_add_buf), ImGuiInputTextFlags_EnterReturnsTrue);
        ImGui::SameLine(0, 6);
        if ((AccentButton("+ Add##wl_btn", ImVec2(88, 30)) || enter_add) && ui.whitelist_add_buf[0]) {
            add_friend_now(ui.whitelist_add_buf);
            ui.whitelist_add_buf[0] = '\0';
        }
        ImGui::Spacing();
        ImGui::TextColored(g_theme.text_muted, "Friends (%zu)", ui.safety_edit.whitelist.size());
        for (size_t i = 0; i < ui.safety_edit.whitelist.size(); ++i) {
            if (i > 0 && i % 3 != 0) ImGui::SameLine(0, 6);
            char wlbl[72];
            std::snprintf(wlbl, sizeof(wlbl), "%s  [x]##wl%zu", ui.safety_edit.whitelist[i].c_str(), i);
            if (SubtleButton(wlbl)) {
                remove_friend_now(i);
                break;
            }
        }
    }
    EndCard();

    ImGui::Spacing();

    if (BeginCard("##safety_shield", FA_SHIELD "  Safety Shield", ImVec2(col_w, 0))) {
        const char* acts[] = { "none", "alert", "pause", "sneak", "home", "disconnect" };
        const char* act_labels[] = {
            "None",
            "Alert (Discord Webhook)",
            "Auto-Pause",
            "Auto-Sneak",
            "Auto /home",
            "Auto-Disconnect"
        };
        int cur_act = 1;
        for (int i = 0; i < 6; ++i) {
            if (ui.safety_edit.strangerAction == acts[i]) { cur_act = i; break; }
        }
        ImGui::TextColored(g_theme.text_muted, "Stranger Action");
        ImGui::SetNextItemWidth(-1);
        if (ImGui::Combo("##sf_act", &cur_act, act_labels, 6)) {
            ui.safety_edit.strangerAction = acts[cur_act];
        }
        if (ImGui::BeginTable("##sf_grid", 2, ImGuiTableFlags_SizingStretchSame)) {
            ImGui::TableNextRow();
            ImGui::TableNextColumn(); ImGui::TextColored(g_theme.text_muted, "Trigger Radius"); ImGui::SetNextItemWidth(-1); ImGui::InputInt("##sf_rad", &ui.safety_edit.strangerRadius, 0, 0);
            ImGui::TableNextColumn(); ImGui::TextColored(g_theme.text_muted, "Home Command"); ImGui::SetNextItemWidth(-1); ImGui::InputText("##sf_home", ui.home_cmd_buf, sizeof(ui.home_cmd_buf));
            ImGui::EndTable();
        }

        ImGui::Separator();
        ImGui::TextColored(g_theme.text_muted, "Min Durability Stop");
        ImGui::SetNextItemWidth(-1);
        ImGui::InputInt("##sf_dur", &ui.safety_edit.minDurabilityStop, 0, 0);
        ImGui::Checkbox("Auto-Switch Pickaxe", &ui.safety_edit.autoSwitchPickaxe);
        ImGui::Checkbox("Low Durability Alert", &ui.safety_edit.alertLowDurability);

        ImGui::Spacing();
        if (AccentButton(FA_CHECK "  Save Safety", ImVec2(-1, 30))) {
            auto p = mini_json::Value::make_obj();
            p.obj["strangerAction"] = mini_json::Value::make_str(ui.safety_edit.strangerAction);
            p.obj["strangerRadius"] = mini_json::Value::make_num(std::clamp(ui.safety_edit.strangerRadius, 4, 128));
            p.obj["homeCommand"] = mini_json::Value::make_str(ui.home_cmd_buf);
            p.obj["minDurabilityStop"] = mini_json::Value::make_num(std::max(0, ui.safety_edit.minDurabilityStop));
            p.obj["autoSwitchPickaxe"] = mini_json::Value::make_bool(ui.safety_edit.autoSwitchPickaxe);
            p.obj["alertLowDurability"] = mini_json::Value::make_bool(ui.safety_edit.alertLowDurability);
            auto arr = mini_json::Value::make_arr();
            for (const auto& w : ui.safety_edit.whitelist) arr.arr.push_back(mini_json::Value::make_str(w));
            p.obj["whitelist"] = arr;
            post_bot(b.id, "/safety", p);
            ui.show_toast("Safety settings saved");
        }
    }
    EndCard();
    ImGui::EndGroup();
    ImGui::EndChild();
}

static void render_subtab_automation(UiState& ui, const BotSnapshot& b, const BackendSnapshot& snap) {
    static const char* AUTO_MODS[11] = {
        "Auto-Sell & Pay", "AFK Miner", "Mob Grinder", "Auto-Place",
        "Auto-Drop", "Auto-Totem", "Anti-AFK Pro", "Scheduler",
        "Auto-Builder", "Quarry 3x3", "Auto Lava"
    };

    ImVec2 avail = ImGui::GetContentRegionAvail();
    float left_w = std::clamp(avail.x * 0.22f, sc(128.0f), sc(172.0f));
    float btn_h = sc(29.0f);

    ImGui::PushStyleColor(ImGuiCol_ChildBg, g_theme.bg_sidebar);
    ImGui::PushStyleVar(ImGuiStyleVar_WindowPadding, ImVec2(sc(7.0f), sc(7.0f)));
    if (ImGui::BeginChild("##auto_menu", ImVec2(left_w, avail.y), ImGuiChildFlags_Borders)) {
        for (int i = 0; i < 11; ++i) {
            bool sel = (ui.auto_subtab == i);
            bool active = (i == 0 && b.autoSell) ||
                          (i == 1 && b.automation.afkMinerEnabled) ||
                          (i == 2 && b.automation.mobGrinderEnabled) ||
                          (i == 3 && b.automation.autoPlaceEnabled) ||
                          (i == 4 && b.automation.autoDropEnabled) ||
                          (i == 5 && b.automation.autoTotemEnabled) ||
                          (i == 6 && b.automation.antiAfkProEnabled) ||
                          (i == 7 && b.automation.cmdSchedEnabled) ||
                          (i == 8 && (b.schematic.state == "building" || b.schematic.state == "restocking")) ||
                          (i == 9 && (b.quarry.state == "running" || b.quarry.state == "mining")) ||
                          (i == 10 && b.autoLava.running);
            ImGui::PushStyleColor(ImGuiCol_Button, sel ? g_theme.accent_dim : ImVec4(0, 0, 0, 0));
            ImGui::PushStyleColor(ImGuiCol_Text, active ? g_theme.online : (sel ? g_theme.text_primary : g_theme.text_muted));
            if (ImGui::Button(AUTO_MODS[i], ImVec2(-1, btn_h))) {
                ui.auto_subtab = i;
                g_sfx.play(SfxKind::TabSwitch);
            }
            ImVec2 a = ImGui::GetItemRectMin(), m = ImGui::GetItemRectMax();
            if (active) {
                ImGui::GetWindowDrawList()->AddCircleFilled(
                    ImVec2(a.x + sc(8.0f), (a.y + m.y) * 0.5f), sc(3.2f), ImGui::GetColorU32(g_theme.online), 12
                );
            }
            ImGui::PopStyleColor(2);
        }
    }
    ImGui::EndChild();
    ImGui::PopStyleVar();
    ImGui::PopStyleColor();

    ImGui::SameLine(0, sc(10.0f));

    if (ImGui::BeginChild("##auto_detail_host", ImVec2(avail.x - left_w - sc(10.0f), avail.y), ImGuiChildFlags_Borders)) {
        float inner_avail = ImGui::GetContentRegionAvail().x;
        float card_w = std::min(sc(640.0f), inner_avail - sc(18.0f));
        ImGui::SetCursorPos(ImVec2(std::max(sc(9.0f), (inner_avail - card_w) * 0.5f), sc(10.0f)));

        if (BeginCard("##auto_inner_card", AUTO_MODS[std::clamp(ui.auto_subtab, 0, 10)], ImVec2(card_w, 0))) {
            auto send_auto = [&]() {
                auto root = mini_json::Value::make_obj();
                auto am = mini_json::Value::make_obj();
                am.obj["enabled"] = mini_json::Value::make_bool(ui.auto_edit.afkMinerEnabled);
                am.obj["intervalMs"] = mini_json::Value::make_num(std::max(200, ui.auto_edit.afkMinerIntervalMs));
                root.obj["afkMiner"] = am;

                auto mg = mini_json::Value::make_obj();
                mg.obj["enabled"] = mini_json::Value::make_bool(ui.auto_edit.mobGrinderEnabled);
                mg.obj["range"] = mini_json::Value::make_num(ui.auto_edit.mobGrinderRange);
                mg.obj["minIntervalMs"] = mini_json::Value::make_num(std::max(520, ui.auto_edit.mobGrinderMinMs));
                mg.obj["maxIntervalMs"] = mini_json::Value::make_num(std::max(ui.auto_edit.mobGrinderMinMs, ui.auto_edit.mobGrinderMaxMs));
                root.obj["mobGrinder"] = mg;

                auto ap = mini_json::Value::make_obj();
                ap.obj["enabled"] = mini_json::Value::make_bool(ui.auto_edit.autoPlaceEnabled);
                ap.obj["intervalMs"] = mini_json::Value::make_num(std::max(250, ui.auto_edit.autoPlaceIntervalMs));
                ap.obj["hotbarSlot"] = mini_json::Value::make_num(std::clamp(ui.auto_edit.autoPlaceSlot, 0, 8));
                root.obj["autoPlace"] = ap;

                auto ad = mini_json::Value::make_obj();
                ad.obj["enabled"] = mini_json::Value::make_bool(ui.auto_edit.autoDropEnabled);
                ad.obj["intervalMs"] = mini_json::Value::make_num(std::max(400, ui.auto_edit.autoDropIntervalMs));
                auto bl_arr = mini_json::Value::make_arr();
                std::stringstream ss(ui.auto_drop_buf);
                std::string tok;
                while (std::getline(ss, tok, ',')) {
                    size_t a = tok.find_first_not_of(" \t\r\n");
                    size_t c = tok.find_last_not_of(" \t\r\n");
                    if (a != std::string::npos && c != std::string::npos) {
                        bl_arr.arr.push_back(mini_json::Value::make_str(to_lower(tok.substr(a, c - a + 1))));
                    }
                }
                ad.obj["blacklist"] = bl_arr;
                root.obj["autoDrop"] = ad;

                auto at = mini_json::Value::make_obj();
                at.obj["enabled"] = mini_json::Value::make_bool(ui.auto_edit.autoTotemEnabled);
                at.obj["intervalMs"] = mini_json::Value::make_num(std::max(300, ui.auto_edit.autoTotemIntervalMs));
                root.obj["autoTotem"] = at;

                static const char* afk_modes[] = { "strafe_jump", "look_spin", "pulse_only" };
                auto aap = mini_json::Value::make_obj();
                aap.obj["enabled"] = mini_json::Value::make_bool(ui.auto_edit.antiAfkProEnabled);
                aap.obj["mode"] = mini_json::Value::make_str(afk_modes[std::clamp(ui.antiafk_mode_idx, 0, 2)]);
                aap.obj["intervalSec"] = mini_json::Value::make_num(std::max(10, ui.auto_edit.antiAfkProIntervalSec));
                aap.obj["jump"] = mini_json::Value::make_bool(ui.auto_edit.antiAfkProJump);
                aap.obj["sneak"] = mini_json::Value::make_bool(ui.auto_edit.antiAfkProSneak);
                aap.obj["swing"] = mini_json::Value::make_bool(ui.auto_edit.antiAfkProSwing);
                root.obj["antiAfkPro"] = aap;

                auto cs = mini_json::Value::make_obj();
                cs.obj["enabled"] = mini_json::Value::make_bool(ui.auto_edit.cmdSchedEnabled);
                cs.obj["command"] = mini_json::Value::make_str(ui.cmd_sched_buf);
                cs.obj["intervalSec"] = mini_json::Value::make_num(std::max(10, ui.auto_edit.cmdSchedIntervalSec));
                cs.obj["jitterSec"] = mini_json::Value::make_num(std::max(0, ui.auto_edit.cmdSchedJitterSec));
                root.obj["commandScheduler"] = cs;

                post_bot(b.id, "/automation", root);
            };

            float toggle_rx = ImGui::GetWindowContentRegionMax().x - sc(44.0f);

            if (ui.auto_subtab == 0) {
                bool s = b.autoSell;
                int mode_idx = (b.autoSellMode == "sell_axe") ? 1 : 0;
                ui.auto_sell_mode_idx = mode_idx;
                ImGui::AlignTextToFramePadding(); ImGui::Text("Auto-Sell");
                ImGui::SameLine(toggle_rx);
                if (ToggleSwitch("##a_sell", &s)) {
                    auto p = mini_json::Value::make_obj();
                    p.obj["enabled"] = mini_json::Value::make_bool(s);
                    p.obj["mode"] = mini_json::Value::make_str(ui.auto_sell_mode_idx == 1 ? "sell_axe" : "container");
                    post_bot(b.id, "/autosell", p);
                }

                const char* sell_modes[] = {
                    "Mode 1: /sell GUI Container",
                    "Mode 2: Sell Axe Hold (Crouch + Look Up + Break + Offhand Eat)"
                };
                ImGui::TextColored(g_theme.text_muted, "Auto-Sell Mode");
                ImGui::SetNextItemWidth(-1);
                if (ImGui::Combo("##a_sell_mode", &ui.auto_sell_mode_idx, sell_modes, 2)) {
                    auto p = mini_json::Value::make_obj();
                    p.obj["enabled"] = mini_json::Value::make_bool(b.autoSell);
                    p.obj["mode"] = mini_json::Value::make_str(ui.auto_sell_mode_idx == 1 ? "sell_axe" : "container");
                    post_bot(b.id, "/autosell", p);
                    ui.show_toast(ui.auto_sell_mode_idx == 1 ? "Auto-Sell: Mode 2 (Sell Axe Hold)" : "Auto-Sell: Mode 1 (/sell GUI)");
                }
                if (ui.auto_sell_mode_idx == 1) {
                    std::string off_lbl = b.offhand.empty ? "Offhand: Empty (auto-equips food)" : ("Offhand: " + b.offhand.name);
                    StatusPill(off_lbl.c_str(), b.offhand.empty ? g_theme.warning : g_theme.online, g_theme.bg_nav);
                }

                ImGui::Spacing();
                ImGui::Separator();
                ImGui::Spacing();

                bool ap = b.autoPay;
                ImGui::AlignTextToFramePadding(); ImGui::Text("Auto-Pay");
                ImGui::SameLine(toggle_rx);
                if (ToggleSwitch("##a_pay", &ap)) {
                    auto p = mini_json::Value::make_obj();
                    p.obj["enabled"] = mini_json::Value::make_bool(ap);
                    p.obj["target"] = mini_json::Value::make_str(ui.autopay_target_buf);
                    post_bot(b.id, "/autopay", p);
                }
                ImGui::TextColored(g_theme.text_muted, "Target Player");
                ImGui::SetNextItemWidth(-1);
                ImGui::InputTextWithHint("##a_pay_t", "Player username...", ui.autopay_target_buf, sizeof(ui.autopay_target_buf));
                ImGui::Spacing();
                if (ImGui::BeginTable("##as_btns", 2, ImGuiTableFlags_SizingStretchSame)) {
                    ImGui::TableNextRow();
                    ImGui::TableNextColumn(); if (AccentButton("Sell Once", ImVec2(-1, btn_h))) post_bot(b.id, "/sell");
                    ImGui::TableNextColumn(); if (SubtleButton("Pay Once", ImVec2(-1, btn_h))) post_bot(b.id, "/pay");
                    ImGui::EndTable();
                }
            } else if (ui.auto_subtab == 1) {
                ImGui::AlignTextToFramePadding(); ImGui::Text("AFK Miner (Hold Break)");
                ImGui::SameLine(toggle_rx);
                if (ToggleSwitch("##a_miner", &ui.auto_edit.afkMinerEnabled)) send_auto();
                ImGui::TextColored(g_theme.text_muted, "Re-acquire Interval (ms)");
                ImGui::SetNextItemWidth(-1);
                ImGui::SliderInt("##afk_mi", &ui.auto_edit.afkMinerIntervalMs, 200, 1500, "%d ms");
                ImGui::Spacing();
                if (AccentButton("Save", ImVec2(-1, btn_h))) { send_auto(); ui.show_toast("AFK Miner saved"); }
            } else if (ui.auto_subtab == 2) {
                ImGui::AlignTextToFramePadding(); ImGui::Text("Mob Grinder");
                ImGui::SameLine(toggle_rx);
                if (ToggleSwitch("##a_mob", &ui.auto_edit.mobGrinderEnabled)) send_auto();
                ImGui::TextColored(g_theme.text_muted, "Attack Range (blocks)");
                float rf = static_cast<float>(ui.auto_edit.mobGrinderRange);
                ImGui::SetNextItemWidth(-1);
                if (ImGui::SliderFloat("##mg_r", &rf, 2.0f, 4.5f, "%.1f m")) ui.auto_edit.mobGrinderRange = rf;
                if (ImGui::BeginTable("##mg_cd", 2, ImGuiTableFlags_SizingStretchSame)) {
                    ImGui::TableNextRow();
                    ImGui::TableNextColumn(); ImGui::TextColored(g_theme.text_muted, "Min Delay (ms)"); ImGui::SetNextItemWidth(-1); ImGui::InputInt("##mg_min", &ui.auto_edit.mobGrinderMinMs, 25, 100);
                    ImGui::TableNextColumn(); ImGui::TextColored(g_theme.text_muted, "Max Delay (ms)"); ImGui::SetNextItemWidth(-1); ImGui::InputInt("##mg_max", &ui.auto_edit.mobGrinderMaxMs, 25, 100);
                    ImGui::EndTable();
                }
                ImGui::Spacing();
                if (AccentButton("Save", ImVec2(-1, btn_h))) { send_auto(); ui.show_toast("Mob Grinder saved"); }
            } else if (ui.auto_subtab == 3) {
                ImGui::AlignTextToFramePadding(); ImGui::Text("Auto-Place");
                ImGui::SameLine(toggle_rx);
                if (ToggleSwitch("##a_place", &ui.auto_edit.autoPlaceEnabled)) send_auto();
                if (ImGui::BeginTable("##ap_cfg", 2, ImGuiTableFlags_SizingStretchSame)) {
                    ImGui::TableNextRow();
                    ImGui::TableNextColumn(); ImGui::TextColored(g_theme.text_muted, "Interval (ms)"); ImGui::SetNextItemWidth(-1); ImGui::InputInt("##ap_i", &ui.auto_edit.autoPlaceIntervalMs, 50, 200);
                    ImGui::TableNextColumn(); ImGui::TextColored(g_theme.text_muted, "Hotbar Slot (0-8)"); ImGui::SetNextItemWidth(-1); ImGui::SliderInt("##ap_s", &ui.auto_edit.autoPlaceSlot, 0, 8);
                    ImGui::EndTable();
                }
                ImGui::Spacing();
                if (AccentButton("Save", ImVec2(-1, btn_h))) { send_auto(); ui.show_toast("Auto-Place saved"); }
            } else if (ui.auto_subtab == 4) {
                ImGui::AlignTextToFramePadding(); ImGui::Text("Auto-Drop");
                ImGui::SameLine(toggle_rx);
                if (ToggleSwitch("##a_drop", &ui.auto_edit.autoDropEnabled)) send_auto();
                ImGui::TextColored(g_theme.text_muted, "Drop Interval (ms)");
                ImGui::SetNextItemWidth(-1); ImGui::SliderInt("##ad", &ui.auto_edit.autoDropIntervalMs, 400, 6000, "%d ms");
                ImGui::TextColored(g_theme.text_muted, "Drop Blacklist (item ID or custom display name, comma-separated)");
                ImGui::SetNextItemWidth(-1); ImGui::InputText("##ad_bl", ui.auto_drop_buf, sizeof(ui.auto_drop_buf));

                // Parse active blacklist tokens for live toggle & chip display
                auto parse_bl = [&]() -> std::vector<std::string> {
                    std::vector<std::string> out;
                    std::string cur;
                    for (const char* p = ui.auto_drop_buf; *p; ++p) {
                        if (*p == ',') {
                            std::string t = trim_ws(cur);
                            if (!t.empty()) out.push_back(t);
                            cur.clear();
                        } else {
                            cur.push_back(*p);
                        }
                    }
                    std::string t = trim_ws(cur);
                    if (!t.empty()) out.push_back(t);
                    return out;
                };
                auto write_bl = [&](const std::vector<std::string>& items) {
                    std::string joined;
                    for (size_t i = 0; i < items.size(); ++i) {
                        if (i > 0) joined += ", ";
                        joined += items[i];
                    }
                    std::snprintf(ui.auto_drop_buf, sizeof(ui.auto_drop_buf), "%s", joined.c_str());
                };
                auto bl_tokens = parse_bl();
                auto is_listed = [&](const std::string& key) -> bool {
                    std::string kl = to_lower(key);
                    for (const auto& t : bl_tokens) {
                        if (to_lower(t) == kl) return true;
                    }
                    return false;
                };
                auto toggle_bl_key = [&](const std::string& key) {
                    std::string kl = to_lower(key);
                    std::vector<std::string> next;
                    bool removed = false;
                    for (const auto& t : bl_tokens) {
                        if (to_lower(t) == kl) { removed = true; continue; }
                        next.push_back(t);
                    }
                    if (!removed) next.push_back(key);
                    write_bl(next);
                    send_auto();
                    std::string tmsg = removed ? ("Removed " + key) : ("Added " + key + " to Auto-Drop");
                    ui.show_toast(tmsg.c_str());
                };

                // Interactive Picker directly from Bot Inventory!
                ImGui::Spacing();
                ImGui::TextColored(g_theme.text_muted, "Pick From Bot Inventory (click to add/remove)");
                struct InvPickEntry {
                    std::string name;
                    std::string displayName;
                    int totalCount = 0;
                };
                std::vector<InvPickEntry> inv_items;
                for (size_t i = 0; i < std::min<size_t>(36, b.inventory.size()); ++i) {
                    const auto& sl = b.inventory[i];
                    if (sl.empty || sl.count <= 0 || sl.name.empty()) continue;
                    bool merged = false;
                    for (auto& e : inv_items) {
                        if (e.name == sl.name && e.displayName == sl.displayName) {
                            e.totalCount += sl.count;
                            merged = true;
                            break;
                        }
                    }
                    if (!merged) inv_items.push_back({ sl.name, sl.displayName, sl.count });
                }

                float pick_h = std::clamp(sc(148.0f), 110.0f, 190.0f);
                ImGui::PushStyleColor(ImGuiCol_ChildBg, g_theme.bg_input);
                if (ImGui::BeginChild("##ad_inv_picker", ImVec2(-1, pick_h), ImGuiChildFlags_Borders)) {
                    if (inv_items.empty()) {
                        ImGui::TextColored(g_theme.text_muted, "Bot inventory is empty.");
                    } else {
                        for (size_t i = 0; i < inv_items.size(); ++i) {
                            const auto& it = inv_items[i];
                            bool by_id = is_listed(it.name);
                            bool has_custom = !it.displayName.empty() && to_lower(it.displayName) != to_lower(it.name);
                            bool by_disp = has_custom && is_listed(it.displayName);
                            ImGui::PushID(static_cast<int>(i));

                            const UiTexture* tex = ui.art.get_item_icon(it.name);
                            float ic = sc(20.0f);
                            if (tex && tex->gl_id != 0) {
                                ImGui::Image(ImTextureRef(static_cast<ImTextureID>(tex->gl_id)), ImVec2(ic, ic));
                                ImGui::SameLine(0, sc(6.0f));
                            }
                            ImGui::AlignTextToFramePadding();
                            if (has_custom) {
                                ImGui::Text("%s (%s) x%d", it.displayName.c_str(), it.name.c_str(), it.totalCount);
                            } else {
                                ImGui::Text("%s x%d", it.name.c_str(), it.totalCount);
                            }
                            float right_x = ImGui::GetContentRegionAvail().x + ImGui::GetCursorPosX();
                            float btn_w_id = sc(76.0f);
                            float btn_w_dn = has_custom ? sc(86.0f) : 0.0f;
                            ImGui::SameLine(std::max(sc(180.0f), right_x - btn_w_id - (has_custom ? btn_w_dn + sc(5.0f) : 0.0f)));
                            if (by_id) {
                                ImGui::PushStyleColor(ImGuiCol_Button, ImVec4(0.45f, 0.14f, 0.18f, 0.90f));
                                if (ImGui::Button("Drop ID##rm", ImVec2(btn_w_id, sc(23.0f)))) toggle_bl_key(it.name);
                                ImGui::PopStyleColor();
                            } else {
                                if (SubtleButton("+ ID##add", ImVec2(btn_w_id, sc(23.0f)))) toggle_bl_key(it.name);
                            }
                            if (has_custom) {
                                ImGui::SameLine(0, sc(5.0f));
                                if (by_disp) {
                                    ImGui::PushStyleColor(ImGuiCol_Button, ImVec4(0.45f, 0.14f, 0.18f, 0.90f));
                                    if (ImGui::Button("Drop Name##rmn", ImVec2(btn_w_dn, sc(23.0f)))) toggle_bl_key(it.displayName);
                                    ImGui::PopStyleColor();
                                } else {
                                    if (SubtleButton("+ Name##addn", ImVec2(btn_w_dn, sc(23.0f)))) toggle_bl_key(it.displayName);
                                }
                            }
                            ImGui::PopID();
                        }
                    }
                }
                ImGui::EndChild();
                ImGui::PopStyleColor();

                ImGui::Spacing();
                if (AccentButton("Save", ImVec2(-1, btn_h))) { send_auto(); ui.show_toast("Auto-Drop saved"); }
            } else if (ui.auto_subtab == 5) {
                ImGui::AlignTextToFramePadding(); ImGui::Text("Auto-Totem (Offhand)");
                ImGui::SameLine(toggle_rx);
                if (ToggleSwitch("##a_totem", &ui.auto_edit.autoTotemEnabled)) send_auto();
                bool has_totem = (!b.offhand.empty && to_lower(b.offhand.name).find("totem") != std::string::npos);
                StatusPill(has_totem ? "Offhand: Totem Armed" : "Offhand: No Totem",
                           has_totem ? g_theme.online : g_theme.warning, g_theme.bg_nav);
                ImGui::Spacing();
                ImGui::TextColored(g_theme.text_muted, "Check Interval (ms)");
                ImGui::SetNextItemWidth(-1); ImGui::SliderInt("##at", &ui.auto_edit.autoTotemIntervalMs, 300, 3000, "%d ms");
                ImGui::Spacing();
                if (AccentButton("Save", ImVec2(-1, btn_h))) { send_auto(); ui.show_toast("Auto-Totem saved"); }
            } else if (ui.auto_subtab == 6) {
                ImGui::AlignTextToFramePadding(); ImGui::Text("Anti-AFK Pro");
                ImGui::SameLine(toggle_rx);
                if (ToggleSwitch("##a_aafk", &ui.auto_edit.antiAfkProEnabled)) send_auto();
                const char* mlabels[] = { "Strafe + Look", "Look Spin", "Pulse Only" };
                if (ImGui::BeginTable("##aap_cfg", 2, ImGuiTableFlags_SizingStretchSame)) {
                    ImGui::TableNextRow();
                    ImGui::TableNextColumn(); ImGui::TextColored(g_theme.text_muted, "Mode"); ImGui::SetNextItemWidth(-1); ImGui::Combo("##aap_m", &ui.antiafk_mode_idx, mlabels, 3);
                    ImGui::TableNextColumn(); ImGui::TextColored(g_theme.text_muted, "Interval (sec)"); ImGui::SetNextItemWidth(-1); ImGui::InputInt("##aap_i", &ui.auto_edit.antiAfkProIntervalSec, 5, 15);
                    ImGui::EndTable();
                }
                ImGui::Checkbox("Jump##aap", &ui.auto_edit.antiAfkProJump); ImGui::SameLine(0, 12);
                ImGui::Checkbox("Sneak##aap", &ui.auto_edit.antiAfkProSneak); ImGui::SameLine(0, 12);
                ImGui::Checkbox("Swing##aap", &ui.auto_edit.antiAfkProSwing);
                ImGui::Spacing();
                if (AccentButton("Save", ImVec2(-1, btn_h))) { send_auto(); ui.show_toast("Anti-AFK Pro saved"); }
            } else if (ui.auto_subtab == 7) {
                ImGui::AlignTextToFramePadding(); ImGui::Text("Command Scheduler");
                ImGui::SameLine(toggle_rx);
                if (ToggleSwitch("##a_sched", &ui.auto_edit.cmdSchedEnabled)) send_auto();
                ImGui::TextColored(g_theme.text_muted, "Command / Message");
                ImGui::SetNextItemWidth(-1);
                ImGui::InputTextWithHint("##cmd_sc", "/bal", ui.cmd_sched_buf, sizeof(ui.cmd_sched_buf));
                if (ImGui::BeginTable("##sc_cfg", 2, ImGuiTableFlags_SizingStretchSame)) {
                    ImGui::TableNextRow();
                    ImGui::TableNextColumn(); ImGui::TextColored(g_theme.text_muted, "Interval (sec)"); ImGui::SetNextItemWidth(-1); ImGui::InputInt("##sc_i", &ui.auto_edit.cmdSchedIntervalSec, 10, 60);
                    ImGui::TableNextColumn(); ImGui::TextColored(g_theme.text_muted, "Jitter (+/- sec)"); ImGui::SetNextItemWidth(-1); ImGui::InputInt("##sc_j", &ui.auto_edit.cmdSchedJitterSec, 5, 15);
                    ImGui::EndTable();
                }
                ImGui::Spacing();
                if (AccentButton("Save", ImVec2(-1, btn_h))) { send_auto(); ui.show_toast("Scheduler saved"); }
            } else if (ui.auto_subtab == 8) {
                // === AUTO-BUILDER (SeaTech EasyPlace V2 Verified Mode + Team Mode) ===
                ImVec4 st_c = (b.schematic.state == "building") ? g_theme.online
                            : ((b.schematic.state == "restocking") ? g_theme.warning : g_theme.text_muted);
                StatusPill(b.schematic.state.c_str(), st_c, g_theme.bg_nav);
                if (b.schematic.epTeamMode || ui.ep_team_mode) {
                    ImGui::SameLine(0, 6);
                    char tbuf[48];
                    std::snprintf(tbuf, sizeof(tbuf), "Team #%d/%d", b.schematic.teamSlot + 1, std::max(1, b.schematic.teamTotal));
                    StatusPill(tbuf, g_theme.accent_hover, g_theme.accent_dim);
                }
                if (!b.schematic.missingMaterial.empty()) {
                    ImGui::SameLine(0, 6);
                    std::string mb = "Missing: " + b.schematic.missingMaterial;
                    StatusPill(mb.c_str(), g_theme.danger, ImVec4(0.24f, 0.08f, 0.10f, 1.0f));
                }
                if (!b.schematic.statusText.empty()) {
                    ImGui::TextColored(g_theme.accent_hover, "%s", b.schematic.statusText.c_str());
                }
                if (b.schematic.totalBlocks > 0) {
                    float pct = std::clamp(static_cast<float>(b.schematic.builtBlocks) / static_cast<float>(b.schematic.totalBlocks), 0.0f, 1.0f);
                    char pb[96];
                    std::snprintf(pb, sizeof(pb), "%d / %d blocks  (Wrong: %d | Y=%d)",
                                  b.schematic.builtBlocks, b.schematic.totalBlocks, b.schematic.wrongBlocks, b.schematic.currentLayerY);
                    ImGui::ProgressBar(pct, ImVec2(-1, sc(20.0f)), pb);
                }
                ImGui::Spacing();

                if (!snap.schematicFiles.empty()) {
                    ui.schem_file_idx = std::clamp(ui.schem_file_idx, 0, static_cast<int>(snap.schematicFiles.size()) - 1);
                    ImGui::SetNextItemWidth(std::max(100.0f, ImGui::GetContentRegionAvail().x - sc(94.0f)));
                    if (ImGui::BeginCombo("##sch_f", snap.schematicFiles[ui.schem_file_idx].c_str())) {
                        for (int i = 0; i < static_cast<int>(snap.schematicFiles.size()); ++i) {
                            if (ImGui::Selectable(snap.schematicFiles[i].c_str(), ui.schem_file_idx == i)) ui.schem_file_idx = i;
                        }
                        ImGui::EndCombo();
                    }
                    ImGui::SameLine(0, 6);
                    if (SubtleButton("Load##ep_ld", ImVec2(sc(86.0f), btn_h))) {
                        auto p = mini_json::Value::make_obj();
                        p.obj["fileName"] = mini_json::Value::make_str(snap.schematicFiles[ui.schem_file_idx]);
                        post_bot(b.id, "/schematic/load", p);
                        ui.show_toast("Loading schematic...");
                    }
                } else {
                    ImGui::TextColored(g_theme.text_muted, "Put .litematic or .schem files in data/schematics/");
                }

                // SeaTech AutoRotate (Verified) Configuration
                ImGui::Spacing();
                const char* ep_modes[] = { "AutoRotate (Verified)", "Strict (Slow/Safe)", "Fast" };
                if (ImGui::BeginTable("##ep_top", 4, ImGuiTableFlags_SizingStretchSame)) {
                    ImGui::TableNextRow();
                    ImGui::TableNextColumn();
                    ImGui::TextColored(g_theme.text_muted, "Placement Mode");
                    ImGui::SetNextItemWidth(-1);
                    ImGui::Combo("##ep_m", &ui.ep_mode_idx, ep_modes, 3);
                    ImGui::TableNextColumn();
                    ImGui::TextColored(g_theme.text_muted, "Delay (ms)");
                    ImGui::SetNextItemWidth(-1);
                    ImGui::InputInt("##ep_dl", &ui.ep_delay_ms, 10, 50);
                    ImGui::TableNextColumn();
                    ImGui::TextColored(g_theme.text_muted, "Pick Delay (ticks)");
                    ImGui::SetNextItemWidth(-1);
                    ImGui::InputInt("##ep_pd", &ui.ep_pick_delay_ticks, 1, 2);
                    ImGui::TableNextColumn();
                    ImGui::TextColored(g_theme.text_muted, "Return Slot");
                    ImGui::SetNextItemWidth(-1);
                    ImGui::SliderInt("##ep_rs", &ui.ep_return_slot, 0, 8);
                    ImGui::EndTable();
                }

                if (ImGui::BeginTable("##ep_chk", 2, ImGuiTableFlags_SizingStretchSame)) {
                    ImGui::TableNextRow();
                    ImGui::TableNextColumn(); ImGui::Checkbox("Auto-Select Material##ep1", &ui.ep_auto_select);
                    ImGui::TableNextColumn(); ImGui::Checkbox("Take From Bag##ep2", &ui.ep_take_inv);
                    ImGui::TableNextRow();
                    ImGui::TableNextColumn(); ImGui::Checkbox("Refresh Held Slot (SlotFlip)##ep_rf", &ui.ep_refresh_slot);
                    ImGui::TableNextColumn(); ImGui::Checkbox("Hotbar Swap Back##ep3", &ui.ep_swap_back);
                    ImGui::TableNextRow();
                    ImGui::TableNextColumn(); ImGui::Checkbox("Block Wrong Facing##ep4", &ui.ep_block_wrong);
                    ImGui::TableNextColumn(); ImGui::Checkbox("Strict Material##ep_sm", &ui.ep_strict_mat);
                    ImGui::TableNextRow();
                    ImGui::TableNextColumn(); ImGui::Checkbox("Clear Wrong Blocks##ep5", &ui.ep_clear_wrong);
                    ImGui::TableNextColumn(); ImGui::Checkbox("Layer-by-Layer##ep6", &ui.ep_layer_by_layer);
                    ImGui::EndTable();
                }
                ImGui::Checkbox("Team Mode (Co-op Strips & Claims)##ep_tm", &ui.ep_team_mode);

                // DonutSMP Auto-Order & Auto-AH Restock (Zero Supply Chests!)
                ImGui::Spacing();
                ImGui::Separator();
                ImGui::Spacing();
                ImGui::TextColored(g_theme.accent_hover, "Auto-Order / Auto-AH Material Restock");
                if (ImGui::BeginTable("##ep_ao_chk", 2, ImGuiTableFlags_SizingStretchSame)) {
                    ImGui::TableNextRow();
                    ImGui::TableNextColumn(); ImGui::Checkbox("Auto-Order Missing##ep_ao1", &ui.ep_auto_order);
                    ImGui::TableNextColumn(); ImGui::Checkbox("Try /ah Instant First##ep_ao2", &ui.ep_try_ah_first);
                    ImGui::EndTable();
                }
                if (ImGui::BeginTable("##ep_ao_num", 4, ImGuiTableFlags_SizingStretchSame)) {
                    ImGui::TableNextRow();
                    ImGui::TableNextColumn(); ImGui::TextColored(g_theme.text_muted, "Markup (%%)"); ImGui::SetNextItemWidth(-1); ImGui::InputInt("##ep_mk", &ui.ep_order_markup_pct, 1, 5);
                    ImGui::TableNextColumn(); ImGui::TextColored(g_theme.text_muted, "Max Price"); ImGui::SetNextItemWidth(-1); ImGui::InputInt("##ep_mp", &ui.ep_max_price, 50, 500);
                    ImGui::TableNextColumn(); ImGui::TextColored(g_theme.text_muted, "Fallback $"); ImGui::SetNextItemWidth(-1); ImGui::InputInt("##ep_fb", &ui.ep_fallback_price, 50, 250);
                    ImGui::TableNextColumn(); ImGui::TextColored(g_theme.text_muted, "Reserve $"); ImGui::SetNextItemWidth(-1); ImGui::InputInt("##ep_rb", &ui.ep_reserve_bal, 1000, 10000);
                    ImGui::EndTable();
                }

                auto send_ep_cfg = [&]() {
                    static const char* mkeys[] = { "autorotate_verified", "strict", "fast" };
                    auto p = mini_json::Value::make_obj();
                    p.obj["mode"] = mini_json::Value::make_str(mkeys[std::clamp(ui.ep_mode_idx, 0, 2)]);
                    p.obj["autoSelectMaterial"] = mini_json::Value::make_bool(ui.ep_auto_select);
                    p.obj["takeFromInventory"] = mini_json::Value::make_bool(ui.ep_take_inv);
                    p.obj["autoSwapBack"] = mini_json::Value::make_bool(ui.ep_swap_back);
                    p.obj["returnHotbarSlot"] = mini_json::Value::make_num(std::clamp(ui.ep_return_slot, 0, 8));
                    p.obj["blockWrongFacing"] = mini_json::Value::make_bool(ui.ep_block_wrong);
                    p.obj["clearWrongBlocks"] = mini_json::Value::make_bool(ui.ep_clear_wrong);
                    p.obj["layerByLayer"] = mini_json::Value::make_bool(ui.ep_layer_by_layer);
                    p.obj["teamMode"] = mini_json::Value::make_bool(ui.ep_team_mode);
                    p.obj["maxReach"] = mini_json::Value::make_num(std::clamp(ui.ep_max_reach, 2.5f, 4.45f));
                    p.obj["placeDelayMs"] = mini_json::Value::make_num(std::clamp(ui.ep_delay_ms, 150, 1000));
                    p.obj["pickDelayTicks"] = mini_json::Value::make_num(std::clamp(ui.ep_pick_delay_ticks, 1, 20));
                    p.obj["refreshHeldSlot"] = mini_json::Value::make_bool(ui.ep_refresh_slot);
                    p.obj["strictMaterial"] = mini_json::Value::make_bool(ui.ep_strict_mat);
                    p.obj["autoOrderEnabled"] = mini_json::Value::make_bool(ui.ep_auto_order);
                    p.obj["tryAhFirst"] = mini_json::Value::make_bool(ui.ep_try_ah_first);
                    p.obj["orderMarkupPct"] = mini_json::Value::make_num(std::max(0, ui.ep_order_markup_pct));
                    p.obj["maxPricePerItem"] = mini_json::Value::make_num(std::max(0, ui.ep_max_price));
                    p.obj["fallbackUnitPrice"] = mini_json::Value::make_num(std::max(1, ui.ep_fallback_price));
                    p.obj["reserveBalance"] = mini_json::Value::make_num(std::max(0, ui.ep_reserve_bal));
                    post_bot(b.id, "/schematic/config", p);
                };

                ImGui::Spacing();
                if (ImGui::BeginTable("##sch_xyz", 3, ImGuiTableFlags_SizingStretchSame)) {
                    ImGui::TableNextRow();
                    ImGui::TableNextColumn(); ImGui::TextColored(g_theme.text_muted, "Origin X"); ImGui::SetNextItemWidth(-1); ImGui::InputInt("##sx", &ui.schem_orig_x, 0, 0);
                    ImGui::TableNextColumn(); ImGui::TextColored(g_theme.text_muted, "Origin Y"); ImGui::SetNextItemWidth(-1); ImGui::InputInt("##sy", &ui.schem_orig_y, 0, 0);
                    ImGui::TableNextColumn(); ImGui::TextColored(g_theme.text_muted, "Origin Z"); ImGui::SetNextItemWidth(-1); ImGui::InputInt("##sz", &ui.schem_orig_z, 0, 0);
                    ImGui::EndTable();
                }
                const char* anchors[] = { "nw", "ne", "sw", "se" };
                const char* rots[] = { "0°", "90°", "180°", "270°" };
                if (ImGui::BeginTable("##sch_ar", 2, ImGuiTableFlags_SizingStretchSame)) {
                    ImGui::TableNextRow();
                    ImGui::TableNextColumn(); ImGui::TextColored(g_theme.text_muted, "Anchor"); ImGui::SetNextItemWidth(-1); ImGui::Combo("##sa", &ui.schem_anchor_idx, anchors, 4);
                    ImGui::TableNextColumn(); ImGui::TextColored(g_theme.text_muted, "Rotation"); ImGui::SetNextItemWidth(-1);
                    if (ImGui::Combo("##sr", &ui.schem_rot_idx, rots, 4)) {
                        auto p = mini_json::Value::make_obj(); p.obj["rotation"] = mini_json::Value::make_num(ui.schem_rot_idx * 90);
                        post_bot(b.id, "/schematic/rotate", p);
                    }
                    ImGui::EndTable();
                }
                ImGui::Spacing();
                if (ImGui::BeginTable("##sch_tools", 2, ImGuiTableFlags_SizingStretchSame)) {
                    ImGui::TableNextRow();
                    ImGui::TableNextColumn();
                    if (SubtleButton("Origin: Bot##epob", ImVec2(-1, btn_h))) {
                        ui.schem_orig_x = static_cast<int>(std::floor(b.posX));
                        ui.schem_orig_y = static_cast<int>(std::floor(b.posY - 1.62 + 0.05));
                        ui.schem_orig_z = static_cast<int>(std::floor(b.posZ));
                        auto p = mini_json::Value::make_obj();
                        p.obj["x"] = mini_json::Value::make_num(ui.schem_orig_x);
                        p.obj["y"] = mini_json::Value::make_num(ui.schem_orig_y);
                        p.obj["z"] = mini_json::Value::make_num(ui.schem_orig_z);
                        p.obj["cornerAnchor"] = mini_json::Value::make_str(anchors[ui.schem_anchor_idx]);
                        post_bot(b.id, "/schematic/origin", p);
                        ui.show_toast("Origin set from bot");
                    }
                    ImGui::TableNextColumn();
                    if (SubtleButton("Set Origin##epos", ImVec2(-1, btn_h))) {
                        auto p = mini_json::Value::make_obj();
                        p.obj["x"] = mini_json::Value::make_num(ui.schem_orig_x);
                        p.obj["y"] = mini_json::Value::make_num(ui.schem_orig_y);
                        p.obj["z"] = mini_json::Value::make_num(ui.schem_orig_z);
                        p.obj["cornerAnchor"] = mini_json::Value::make_str(anchors[ui.schem_anchor_idx]);
                        post_bot(b.id, "/schematic/origin", p);
                        ui.show_toast("Origin applied");
                    }
                    ImGui::EndTable();
                }
                ImGui::Spacing();
                if (ImGui::BeginTable("##sch_run", 4, ImGuiTableFlags_SizingStretchSame)) {
                    ImGui::TableNextRow();
                    ImGui::TableNextColumn();
                    if (AccentButton(FA_PLAY "  Start##eps", ImVec2(-1, btn_h))) {
                        send_ep_cfg();
                        auto p = mini_json::Value::make_obj();
                        p.obj["teamMode"] = mini_json::Value::make_bool(ui.ep_team_mode);
                        post_bot(b.id, "/schematic/start", p);
                        ui.show_toast("Auto-Builder started");
                    }
                    ImGui::TableNextColumn(); if (SubtleButton("Save Cfg##epcfg", ImVec2(-1, btn_h))) { send_ep_cfg(); ui.show_toast("AutoRotate saved"); }
                    ImGui::TableNextColumn(); if (SubtleButton("Pause##epp", ImVec2(-1, btn_h))) post_bot(b.id, "/schematic/pause");
                    ImGui::TableNextColumn(); if (SubtleButton("Stop##epst", ImVec2(-1, btn_h))) post_bot(b.id, "/schematic/stop");
                    ImGui::EndTable();
                }
            } else if (ui.auto_subtab == 9) {
                ImGui::Text("State: %s  |  Mode: %s  |  Dur: %d/%d (%d%%)",
                            b.quarry.state.c_str(), b.quarry.mode.c_str(), b.quarry.durCurrent, b.quarry.durMax, b.quarry.durPct);
                if (b.quarry.teamMode || ui.quarry_team_mode) {
                    char qtb[48];
                    std::snprintf(qtb, sizeof(qtb), "Team #%d/%d", b.quarry.teamSlot + 1, std::max(1, b.quarry.teamTotal));
                    StatusPill(qtb, g_theme.accent_hover, g_theme.accent_dim);
                }
                if (!b.quarry.pauseReason.empty() && b.quarry.state == "paused") {
                    ImGui::TextColored(g_theme.warning, "Paused: %s", b.quarry.pauseReason.c_str());
                }
                if (b.quarry.layerTotal > 0 && (b.quarry.mode == "area" || b.quarry.mode == "box")) {
                    ImGui::TextColored(g_theme.accent_hover, "Lane %d of %d  |  Layer %d of %d  (Y=%d)",
                                       b.quarry.laneCurrent, b.quarry.laneTotal,
                                       b.quarry.layerCurrent, b.quarry.layerTotal,
                                       b.quarry.currentSliceY);
                } else if (!b.quarry.statusText.empty() && b.quarry.state != "idle") {
                    ImGui::TextColored(g_theme.accent_hover, "%s", b.quarry.statusText.c_str());
                } else if (b.quarry.tunnelLength > 0) {
                    ImGui::TextColored(g_theme.text_muted, "Tunnel (%s): Step %d / %d",
                                       b.quarry.tunnelDir.c_str(), b.quarry.tunnelStep, b.quarry.tunnelLength);
                }
                if (b.quarry.totalBlocks > 0) {
                    float pct = std::clamp(static_cast<float>(b.quarry.brokenCount) / static_cast<float>(b.quarry.totalBlocks), 0.0f, 1.0f);
                    char pb[80];
                    if (b.quarry.layerTotal > 0 && (b.quarry.mode == "area" || b.quarry.mode == "box")) {
                        std::snprintf(pb, sizeof(pb), "Lane %d/%d | Layer %d/%d (%d/%d)",
                                      b.quarry.laneCurrent, b.quarry.laneTotal,
                                      b.quarry.layerCurrent, b.quarry.layerTotal,
                                      b.quarry.brokenCount, b.quarry.totalBlocks);
                    } else {
                        std::snprintf(pb, sizeof(pb), "%d / %d blocks", b.quarry.brokenCount, b.quarry.totalBlocks);
                    }
                    ImGui::ProgressBar(pct, ImVec2(-1, sc(20.0f)), pb);
                }
                const char* q_modes[] = { "Tunnel 3x3x1", "Area Mine (Zigzag)" };
                ImGui::TextColored(g_theme.text_muted, "Mode");
                ImGui::SetNextItemWidth(-1);
                ImGui::Combo("##qm", &ui.quarry_mode, q_modes, 2);
                ImGui::Spacing();

                if (ui.quarry_mode == 0) {
                    const char* dlabels[] = { "Facing Bot", "North (-Z)", "South (+Z)", "East (+X)", "West (-X)" };
                    ImGui::TextColored(g_theme.text_muted, "Direction");
                    ImGui::SetNextItemWidth(-1); ImGui::Combo("##qd", &ui.quarry_tunnel_dir, dlabels, 5);
                    if (ImGui::BeginTable("##qt_dim", 3, ImGuiTableFlags_SizingStretchSame)) {
                        ImGui::TableNextRow();
                        ImGui::TableNextColumn(); ImGui::TextColored(g_theme.text_muted, "Length"); ImGui::SetNextItemWidth(-1); ImGui::InputInt("##qlen", &ui.quarry_tunnel_length, 0, 0);
                        ImGui::TableNextColumn(); ImGui::TextColored(g_theme.text_muted, "Width"); ImGui::SetNextItemWidth(-1); ImGui::InputInt("##qwid", &ui.quarry_tunnel_width, 0, 0);
                        ImGui::TableNextColumn(); ImGui::TextColored(g_theme.text_muted, "Height"); ImGui::SetNextItemWidth(-1); ImGui::InputInt("##qhei", &ui.quarry_tunnel_height, 0, 0);
                        ImGui::EndTable();
                    }
                } else {
                    if (ImGui::BeginTable("##q_set_pos", 2, ImGuiTableFlags_SizingStretchSame)) {
                        int bx_i = static_cast<int>(std::floor(b.posX));
                        int by_i = static_cast<int>(std::floor(b.posY - 1.62 + 0.05));
                        int bz_i = static_cast<int>(std::floor(b.posZ));
                        ImGui::TableNextRow();
                        ImGui::TableNextColumn();
                        if (SubtleButton(FA_GLOBE "  Set Pos 1 (Bot)##qsp1", ImVec2(-1, btn_h))) {
                            ui.quarry_x1 = bx_i; ui.quarry_y1 = by_i; ui.quarry_z1 = bz_i;
                            g_sfx.play(SfxKind::Click);
                            ui.show_toast("Pos 1 set from bot");
                        }
                        ImGui::TableNextColumn();
                        if (SubtleButton(FA_GLOBE "  Set Pos 2 (Bot)##qsp2", ImVec2(-1, btn_h))) {
                            ui.quarry_x2 = bx_i; ui.quarry_y2 = by_i; ui.quarry_z2 = bz_i;
                            g_sfx.play(SfxKind::Click);
                            ui.show_toast("Pos 2 set from bot");
                        }
                        ImGui::EndTable();
                    }
                    ImGui::Spacing();
                    if (ImGui::BeginTable("##q_xyz", 3, ImGuiTableFlags_SizingStretchSame)) {
                        ImGui::TableNextRow();
                        ImGui::TableNextColumn(); ImGui::TextColored(g_theme.text_muted, "X1"); ImGui::SetNextItemWidth(-1); ImGui::InputInt("##qx1", &ui.quarry_x1, 0, 0);
                        ImGui::TableNextColumn(); ImGui::TextColored(g_theme.text_muted, "Y1"); ImGui::SetNextItemWidth(-1); ImGui::InputInt("##qy1", &ui.quarry_y1, 0, 0);
                        ImGui::TableNextColumn(); ImGui::TextColored(g_theme.text_muted, "Z1"); ImGui::SetNextItemWidth(-1); ImGui::InputInt("##qz1", &ui.quarry_z1, 0, 0);
                        ImGui::TableNextRow();
                        ImGui::TableNextColumn(); ImGui::TextColored(g_theme.text_muted, "X2"); ImGui::SetNextItemWidth(-1); ImGui::InputInt("##qx2", &ui.quarry_x2, 0, 0);
                        ImGui::TableNextColumn(); ImGui::TextColored(g_theme.text_muted, "Y2"); ImGui::SetNextItemWidth(-1); ImGui::InputInt("##qy2", &ui.quarry_y2, 0, 0);
                        ImGui::TableNextColumn(); ImGui::TextColored(g_theme.text_muted, "Z2"); ImGui::SetNextItemWidth(-1); ImGui::InputInt("##qz2", &ui.quarry_z2, 0, 0);
                        ImGui::EndTable();
                    }
                    int dx_q = std::abs(ui.quarry_x2 - ui.quarry_x1) + 1;
                    int dy_q = std::abs(ui.quarry_y2 - ui.quarry_y1) + 1;
                    int dz_q = std::abs(ui.quarry_z2 - ui.quarry_z1) + 1;
                    ImGui::TextColored(g_theme.text_muted, "Area: %d x %d x %d (%d blocks)", dx_q, dy_q, dz_q, dx_q * dy_q * dz_q);
                }
                if (ImGui::BeginTable("##q_opts", 2, ImGuiTableFlags_SizingStretchSame)) {
                    ImGui::TableNextRow();
                    ImGui::TableNextColumn(); ImGui::Checkbox("Shard 3x3x1##qsh", &ui.quarry_shard_pickaxe);
                    ImGui::TableNextColumn(); ImGui::Checkbox("Auto-Bridge##qbr", &ui.quarry_bridge_holes);
                    ImGui::TableNextRow();
                    ImGui::TableNextColumn(); ImGui::Checkbox("Stop on Lava##qlv", &ui.quarry_stop_lava);
                    ImGui::TableNextColumn(); ImGui::Checkbox("Team Mode (Co-op)##qtm", &ui.quarry_team_mode);
                    ImGui::EndTable();
                }
                ImGui::Spacing();
                if (ImGui::BeginTable("##q_btns", 4, ImGuiTableFlags_SizingStretchSame)) {
                    ImGui::TableNextRow();
                    ImGui::TableNextColumn();
                    if (AccentButton(FA_PLAY "  Start", ImVec2(-1, btn_h))) {
                        auto p = mini_json::Value::make_obj();
                        p.obj["shardPickaxe"] = mini_json::Value::make_bool(ui.quarry_shard_pickaxe);
                        p.obj["bridgeHoles"] = mini_json::Value::make_bool(ui.quarry_bridge_holes);
                        p.obj["stopOnLava"] = mini_json::Value::make_bool(ui.quarry_stop_lava);
                        p.obj["teamMode"] = mini_json::Value::make_bool(ui.quarry_team_mode);
                        if (ui.quarry_mode == 0) {
                            const char* dirs[] = { "facing", "north", "south", "east", "west" };
                            p.obj["mode"] = mini_json::Value::make_str("tunnel");
                            p.obj["dir"] = mini_json::Value::make_str(dirs[std::clamp(ui.quarry_tunnel_dir, 0, 4)]);
                            p.obj["length"] = mini_json::Value::make_num(std::max(1, ui.quarry_tunnel_length));
                            p.obj["width"] = mini_json::Value::make_num(std::clamp(ui.quarry_tunnel_width, 1, 9));
                            p.obj["height"] = mini_json::Value::make_num(std::clamp(ui.quarry_tunnel_height, 1, 6));
                        } else {
                            p.obj["mode"] = mini_json::Value::make_str("area");
                            p.obj["x1"] = mini_json::Value::make_num(ui.quarry_x1);
                            p.obj["y1"] = mini_json::Value::make_num(ui.quarry_y1);
                            p.obj["z1"] = mini_json::Value::make_num(ui.quarry_z1);
                            p.obj["x2"] = mini_json::Value::make_num(ui.quarry_x2);
                            p.obj["y2"] = mini_json::Value::make_num(ui.quarry_y2);
                            p.obj["z2"] = mini_json::Value::make_num(ui.quarry_z2);
                        }
                        post_bot(b.id, "/dig", p);
                    }
                    ImGui::TableNextColumn();
                    if (SubtleButton("Pause##qd", ImVec2(-1, btn_h))) {
                        auto p = mini_json::Value::make_obj(); p.obj["action"] = mini_json::Value::make_str("pause");
                        post_bot(b.id, "/dig", p);
                    }
                    ImGui::TableNextColumn();
                    if (SubtleButton("Resume##qd", ImVec2(-1, btn_h))) {
                        auto p = mini_json::Value::make_obj(); p.obj["action"] = mini_json::Value::make_str("resume");
                        post_bot(b.id, "/dig", p);
                    }
                    ImGui::TableNextColumn();
                    if (SubtleButton("Stop##qd", ImVec2(-1, btn_h))) {
                        auto p = mini_json::Value::make_obj(); p.obj["action"] = mini_json::Value::make_str("stop");
                        post_bot(b.id, "/dig", p);
                    }
                    ImGui::EndTable();
                }
            } else if (ui.auto_subtab == 10) {
                ImVec4 st_col = b.autoLava.running ? g_theme.online : (b.autoLava.state == "error" ? g_theme.danger : g_theme.text_muted);
                StatusPill(b.autoLava.state.c_str(), st_col, g_theme.bg_nav);
                if (b.autoLava.teamMode || ui.autolava_team_mode) {
                    ImGui::SameLine(0, 6);
                    char ltb[48];
                    std::snprintf(ltb, sizeof(ltb), "Team #%d/%d", b.autoLava.teamSlot + 1, std::max(1, b.autoLava.teamTotal));
                    StatusPill(ltb, g_theme.accent_hover, g_theme.accent_dim);
                }
                if (!b.autoLava.statusText.empty()) ImGui::TextWrapped("%s", b.autoLava.statusText.c_str());
                ImGui::Spacing();
                ImGui::TextColored(g_theme.text_muted,
                    "Inv: %d Buckets | %d Lava | %d Dirt | %d Food | %d Free",
                    b.autoLava.emptyBuckets, b.autoLava.lavaBuckets, b.autoLava.bridgeBlocks, b.autoLava.foodCount, b.autoLava.freeSlots);
                ImGui::TextColored(g_theme.text_muted,
                    "Market: %s | Orders: %d/%d | Scoops: %d | Sold: %d | RTP: %d",
                    fmt_money(b.autoLava.lastMarketBucketPrice).c_str(),
                    b.autoLava.deliveredCount, b.autoLava.orderedAmount,
                    b.autoLava.lavaScooped, b.autoLava.lavaSold, b.autoLava.rtpCount);
                ImGui::TextColored(g_theme.online,
                    "Last Profit: %s  |  Paid (%s): %s",
                    fmt_money(b.autoLava.lastCycleProfit).c_str(),
                    b.autoPayTarget.empty() ? "-" : b.autoPayTarget.c_str(),
                    fmt_money(b.autoLava.totalProfitPaid).c_str());
                ImGui::Separator();
                ImGui::Spacing();

                if (ImGui::BeginTable("##al_cfg", 2, ImGuiTableFlags_SizingStretchSame)) {
                    ImGui::TableNextRow();
                    ImGui::TableNextColumn(); ImGui::TextColored(g_theme.text_muted, "Outbid Markup (%%)"); ImGui::SetNextItemWidth(-1); ImGui::InputInt("##al_pct", &ui.autolava_markup_pct, 1, 5);
                    ImGui::TableNextColumn(); ImGui::TextColored(g_theme.text_muted, "Max Price / Bucket"); ImGui::SetNextItemWidth(-1); ImGui::InputInt("##al_maxp", &ui.autolava_max_price, 100, 1000);

                    ImGui::TableNextRow();
                    ImGui::TableNextColumn(); ImGui::TextColored(g_theme.text_muted, "Max Order Amount"); ImGui::SetNextItemWidth(-1); ImGui::InputInt("##al_maxa", &ui.autolava_max_amount, 16, 64);
                    ImGui::TableNextColumn(); ImGui::TextColored(g_theme.text_muted, "Reserve Balance ($)"); ImGui::SetNextItemWidth(-1); ImGui::InputInt("##al_res", &ui.autolava_reserve_bal, 1000, 10000);

                    ImGui::TableNextRow();
                    ImGui::TableNextColumn(); ImGui::TextColored(g_theme.text_muted, "Scan Radius"); ImGui::SetNextItemWidth(-1); ImGui::InputInt("##al_rad", &ui.autolava_scan_radius, 8, 16);
                    ImGui::TableNextColumn(); ImGui::TextColored(g_theme.text_muted, "RTP Command"); ImGui::SetNextItemWidth(-1); ImGui::InputText("##al_rtp", ui.autolava_rtp_cmd, sizeof(ui.autolava_rtp_cmd));

                    ImGui::TableNextRow();
                    ImGui::TableNextColumn(); ImGui::TextColored(g_theme.text_muted, "Max Dirt Price ($)"); ImGui::SetNextItemWidth(-1); ImGui::InputInt("##al_mdp", &ui.autolava_max_dirt_price, 1000, 10000);
                    ImGui::TableNextColumn(); ImGui::TextColored(g_theme.text_muted, "Max Food Price ($)"); ImGui::SetNextItemWidth(-1); ImGui::InputInt("##al_mfp", &ui.autolava_max_food_price, 2000, 10000);

                    ImGui::EndTable();
                }

                if (ImGui::BeginTable("##al_chks", 2, ImGuiTableFlags_SizingStretchSame)) {
                    ImGui::TableNextRow();
                    ImGui::TableNextColumn(); ImGui::Checkbox("Half Inv Collect##al_half", &ui.autolava_half_inv);
                    ImGui::TableNextColumn(); ImGui::Checkbox("Auto-Bridge##al_br", &ui.autolava_auto_bridge);
                    ImGui::TableNextRow();
                    ImGui::TableNextColumn(); ImGui::Checkbox("Auto-Buy Dirt##al_dirt", &ui.autolava_auto_buy_dirt);
                    ImGui::TableNextColumn(); ImGui::Checkbox("Auto-Buy Food##al_food", &ui.autolava_auto_buy_food);
                    ImGui::TableNextRow();
                    ImGui::TableNextColumn(); ImGui::Checkbox("Team Mode (Sectors)##al_tm", &ui.autolava_team_mode);
                    ImGui::TableNextColumn();
                    ImGui::Checkbox("Pay Profit %##al_payp", &ui.autolava_pay_half_profit);
                    ImGui::SameLine(0, 6);
                    ImGui::SetNextItemWidth(sc(64.0f));
                    ImGui::InputInt("##al_ppct", &ui.autolava_profit_pay_pct, 0, 0);
                    ImGui::EndTable();
                }
                ImGui::Spacing();

                auto build_al_cfg = [&]() {
                    auto p = mini_json::Value::make_obj();
                    p.obj["priceMarkupPct"] = mini_json::Value::make_num(std::max(0, ui.autolava_markup_pct));
                    p.obj["priceOffset"] = mini_json::Value::make_num(0);
                    p.obj["maxPricePerBucket"] = mini_json::Value::make_num(std::max(0, ui.autolava_max_price));
                    p.obj["maxOrderAmount"] = mini_json::Value::make_num(std::max(0, ui.autolava_max_amount));
                    p.obj["reserveBalance"] = mini_json::Value::make_num(std::max(0, ui.autolava_reserve_bal));
                    p.obj["scanRadius"] = mini_json::Value::make_num(std::clamp(ui.autolava_scan_radius, 0, 160));
                    p.obj["collectHalfInventory"] = mini_json::Value::make_bool(ui.autolava_half_inv);
                    p.obj["enableAutoBridge"] = mini_json::Value::make_bool(ui.autolava_auto_bridge);
                    p.obj["autoBuyDirt"] = mini_json::Value::make_bool(ui.autolava_auto_buy_dirt);
                    p.obj["maxDirtStackPrice"] = mini_json::Value::make_num(std::max(0, ui.autolava_max_dirt_price));
                    p.obj["autoBuyFood"] = mini_json::Value::make_bool(ui.autolava_auto_buy_food);
                    p.obj["maxFoodStackPrice"] = mini_json::Value::make_num(std::max(0, ui.autolava_max_food_price));
                    p.obj["autoPayHalfProfit"] = mini_json::Value::make_bool(ui.autolava_pay_half_profit);
                    p.obj["profitPayPct"] = mini_json::Value::make_num(std::clamp(ui.autolava_profit_pay_pct, 0, 100));
                    p.obj["teamMode"] = mini_json::Value::make_bool(ui.autolava_team_mode);
                    p.obj["rtpCommand"] = mini_json::Value::make_str(ui.autolava_rtp_cmd);
                    return p;
                };

                if (ImGui::BeginTable("##al_btns", 2, ImGuiTableFlags_SizingStretchSame)) {
                    ImGui::TableNextRow();
                    ImGui::TableNextColumn();
                    if (!b.autoLava.running) {
                        if (AccentButton(FA_PLAY "  Start Auto Lava", ImVec2(-1, btn_h))) {
                            post_bot(b.id, "/autolava/start", build_al_cfg());
                            ui.show_toast("Auto Lava started");
                        }
                    } else {
                        if (SubtleButton(FA_STOP "  Stop Auto Lava", ImVec2(-1, btn_h))) {
                            post_bot(b.id, "/autolava/stop");
                            ui.show_toast("Auto Lava stopped");
                        }
                    }
                    ImGui::TableNextColumn();
                    if (SubtleButton("Save Config##al_save", ImVec2(-1, btn_h))) {
                        post_bot(b.id, "/autolava/config", build_al_cfg());
                        ui.show_toast("Auto Lava config saved");
                    }
                    ImGui::EndTable();
                }
            }
        }
        EndCard();
    }
    ImGui::EndChild();
}

static void render_subtab_profile(UiState& ui, const BotSnapshot& b, const BackendSnapshot& snap) {
    if (!ImGui::BeginChild("##profile_scroll", ImGui::GetContentRegionAvail(), 0)) {
        ImGui::EndChild();
        return;
    }
    float avail_w = ImGui::GetContentRegionAvail().x;
    bool stack_cols = avail_w < sc(680.0f);
    float left_w = stack_cols ? avail_w : std::min(sc(460.0f), (avail_w - sc(10.0f)) * 0.48f);
    float right_w = stack_cols ? avail_w : (avail_w - left_w - sc(10.0f));

    auto build_profile_payload = [&]() {
        auto p = mini_json::Value::make_obj();
        p.obj["name"] = mini_json::Value::make_str(ui.prof_label[0] ? ui.prof_label : ui.prof_host);
        p.obj["username"] = mini_json::Value::make_str(b.username);
        p.obj["host"] = mini_json::Value::make_str(ui.prof_host);
        p.obj["port"] = mini_json::Value::make_num(ui.prof_port);
        p.obj["version"] = mini_json::Value::make_str(ui.prof_version);
        p.obj["offline"] = mini_json::Value::make_bool(ui.prof_offline);
        if (ui.prof_proxy_idx > 0 && ui.prof_proxy_idx <= static_cast<int>(snap.proxies.size())) {
            p.obj["proxyId"] = mini_json::Value::make_str(snap.proxies[ui.prof_proxy_idx - 1].id);
        } else {
            p.obj["proxyId"] = mini_json::Value::make_null();
        }
        p.obj["autoStart"] = mini_json::Value::make_bool(ui.prof_autostart);
        p.obj["autoEat"] = mini_json::Value::make_bool(ui.prof_autoeat);
        p.obj["autoReconnect"] = mini_json::Value::make_bool(ui.prof_autoreconnect);
        p.obj["autoSell"] = mini_json::Value::make_bool(ui.prof_autosell);
        p.obj["autoPay"] = mini_json::Value::make_bool(ui.prof_autopay);
        p.obj["autoPayTarget"] = mini_json::Value::make_str(ui.prof_autopay_target);
        return p;
    };

    if (BeginCard("##bot_profile_save", FA_ROTATE "  Profile Editor", ImVec2(left_w, 0))) {
        ImGui::Text("Account: %s", b.username.c_str());
        ImGui::SameLine(0, 12);
        ImGui::TextColored(g_theme.text_muted, "Uptime: %s", fmt_uptime(b.uptimeSec).c_str());
        ImGui::Spacing();

        ImGui::TextColored(g_theme.text_muted, "Profile Name");
        ImGui::SetNextItemWidth(-1); ImGui::InputText("##pr_lbl", ui.prof_label, sizeof(ui.prof_label));

        if (ImGui::BeginTable("##pr_srv_tbl", 2, ImGuiTableFlags_SizingStretchProp)) {
            ImGui::TableSetupColumn("##ps1", ImGuiTableColumnFlags_WidthStretch, 0.72f);
            ImGui::TableSetupColumn("##ps2", ImGuiTableColumnFlags_WidthStretch, 0.28f);
            ImGui::TableNextRow();
            ImGui::TableNextColumn(); ImGui::TextColored(g_theme.text_muted, "Server Host"); ImGui::SetNextItemWidth(-1); ImGui::InputText("##pr_h", ui.prof_host, sizeof(ui.prof_host));
            ImGui::TableNextColumn(); ImGui::TextColored(g_theme.text_muted, "Port"); ImGui::SetNextItemWidth(-1); ImGui::InputInt("##pr_p", &ui.prof_port, 0, 0);
            ImGui::EndTable();
        }

        ImGui::TextColored(g_theme.text_muted, "Version");
        ImGui::SetNextItemWidth(130); ImGui::InputText("##pr_v", ui.prof_version, sizeof(ui.prof_version));
        ImGui::SameLine(0, 12);
        ImGui::Checkbox("Offline Mode##pr_off", &ui.prof_offline);

        const char* p_preview = (ui.prof_proxy_idx > 0 && ui.prof_proxy_idx <= static_cast<int>(snap.proxies.size()))
            ? snap.proxies[ui.prof_proxy_idx - 1].host.c_str()
            : "Direct";
        ImGui::TextColored(g_theme.text_muted, "Proxy");
        ImGui::SetNextItemWidth(-1);
        if (ImGui::BeginCombo("##pr_px", p_preview)) {
            if (ImGui::Selectable("Direct", ui.prof_proxy_idx == 0)) ui.prof_proxy_idx = 0;
            for (int i = 0; i < static_cast<int>(snap.proxies.size()); ++i) {
                std::string lbl = snap.proxies[i].host + ":" + std::to_string(snap.proxies[i].port);
                if (ImGui::Selectable(lbl.c_str(), ui.prof_proxy_idx == i + 1)) ui.prof_proxy_idx = i + 1;
            }
            ImGui::EndCombo();
        }

        ImGui::Spacing();
        ImGui::Checkbox("Auto-Start##pr_as", &ui.prof_autostart); ImGui::SameLine(0, 12);
        ImGui::Checkbox("Auto-Reconnect##pr_ar", &ui.prof_autoreconnect); ImGui::SameLine(0, 12);
        ImGui::Checkbox("Auto-Eat##pr_ae", &ui.prof_autoeat);
        ImGui::Checkbox("Auto-Sell##pr_asl", &ui.prof_autosell); ImGui::SameLine(0, 14);
        ImGui::Checkbox("Auto-Pay##pr_apy", &ui.prof_autopay);

        ImGui::TextColored(g_theme.text_muted, "Auto-Pay Target");
        ImGui::SetNextItemWidth(-1);
        ImGui::InputTextWithHint("##pr_pt", "Player username...", ui.prof_autopay_target, sizeof(ui.prof_autopay_target));
        ImGui::Spacing();

        if (ImGui::BeginTable("##pr_act_btns", 2, ImGuiTableFlags_SizingStretchSame)) {
            ImGui::TableNextRow();
            ImGui::TableNextColumn();
            if (AccentButton("Save Profile", ImVec2(-1, 30))) {
                auto payload = build_profile_payload();
                for (const auto& pr : snap.profiles) {
                    if (to_lower(pr.username) == to_lower(b.username) &&
                        to_lower(pr.host) == to_lower(ui.prof_host) &&
                        pr.port == ui.prof_port) {
                        payload.obj["id"] = mini_json::Value::make_str(pr.id);
                        break;
                    }
                }
                g_backend.post_async("/api/profiles", payload, [&ui](const HttpResponse& r) {
                    if (r.ok) {
                        ui.show_toast("Profile saved");
                    } else {
                        ui.show_toast(r.error.empty() ? "Failed to save profile" : r.error.c_str());
                    }
                });
            }
            ImGui::TableNextColumn();
            if (SubtleButton("Save & Reconnect", ImVec2(-1, 30))) {
                auto payload = build_profile_payload();
                for (const auto& pr : snap.profiles) {
                    if (to_lower(pr.username) == to_lower(b.username) &&
                        to_lower(pr.host) == to_lower(ui.prof_host) &&
                        pr.port == ui.prof_port) {
                        payload.obj["id"] = mini_json::Value::make_str(pr.id);
                        break;
                    }
                }
                g_backend.post_async("/api/profiles", payload, [&ui](const HttpResponse& r) {
                    if (!r.ok) {
                        ui.show_toast(r.error.empty() ? "Failed to save profile" : r.error.c_str());
                    }
                });
                post_bot(b.id, "/reconnect", payload);
                ui.show_toast("Saving & reconnecting...");
            }
            ImGui::EndTable();
        }
    }
    EndCard();

    if (stack_cols) ImGui::Spacing(); else ImGui::SameLine(0, sc(10.0f));

    float prof_tbl_h = stack_cols ? sc(240.0f) : ImGui::GetContentRegionAvail().y;
    if (BeginCard("##bot_saved_profiles", FA_DATABASE "  Saved Profiles", ImVec2(right_w, prof_tbl_h))) {
        if (ImGui::BeginTable("##prof_tbl", 4, ImGuiTableFlags_BordersInnerH | ImGuiTableFlags_RowBg | ImGuiTableFlags_ScrollY, ImGui::GetContentRegionAvail())) {
            ImGui::TableSetupColumn("Username", ImGuiTableColumnFlags_WidthStretch, 0.28f);
            ImGui::TableSetupColumn("Server", ImGuiTableColumnFlags_WidthStretch, 0.34f);
            ImGui::TableSetupColumn("Auto", ImGuiTableColumnFlags_WidthFixed, 44);
            ImGui::TableSetupColumn("Actions", ImGuiTableColumnFlags_WidthFixed, 174);
            ImGui::TableHeadersRow();
            for (size_t i = 0; i < snap.profiles.size(); ++i) {
                const auto& pr = snap.profiles[i];
                ImGui::PushID(static_cast<int>(i));
                ImGui::TableNextRow();
                ImGui::TableNextColumn(); ImGui::Text("%s", pr.username.c_str());
                ImGui::TableNextColumn(); ImGui::TextColored(g_theme.text_muted, "%s:%d", pr.host.c_str(), pr.port);
                ImGui::TableNextColumn(); ImGui::TextColored(pr.autoStart ? g_theme.online : g_theme.text_muted, pr.autoStart ? "ON" : "-");
                ImGui::TableNextColumn();
                if (AccentButton("Run##pl", ImVec2(52, 24))) {
                    auto p = mini_json::Value::make_obj();
                    p.obj["name"] = mini_json::Value::make_str(pr.name.empty() ? pr.host : pr.name);
                    p.obj["host"] = mini_json::Value::make_str(pr.host);
                    p.obj["port"] = mini_json::Value::make_num(pr.port);
                    p.obj["version"] = mini_json::Value::make_str(pr.version);
                    p.obj["username"] = mini_json::Value::make_str(pr.username);
                    p.obj["offline"] = mini_json::Value::make_bool(pr.offline);
                    if (!pr.proxyId.empty()) p.obj["proxyId"] = mini_json::Value::make_str(pr.proxyId);
                    p.obj["autoSell"] = mini_json::Value::make_bool(pr.autoSell);
                    p.obj["autoPay"] = mini_json::Value::make_bool(false); // Never enable Auto-Pay on initial bot launch
                    p.obj["autoPayTarget"] = mini_json::Value::make_str(pr.autoPayTarget);
                    g_backend.post_async("/api/bot/connect", p);
                    ui.show_toast(("Starting " + pr.username).c_str());
                }
                ImGui::SameLine(0, 4);
                if (SubtleButton("Load##pld", ImVec2(52, 24))) {
                    std::snprintf(ui.prof_label, sizeof(ui.prof_label), "%s", pr.name.c_str());
                    std::snprintf(ui.prof_host, sizeof(ui.prof_host), "%s", pr.host.c_str());
                    ui.prof_port = pr.port;
                    std::snprintf(ui.prof_version, sizeof(ui.prof_version), "%s", pr.version.c_str());
                    ui.prof_offline = pr.offline;
                    ui.prof_autostart = pr.autoStart;
                    ui.prof_autosell = pr.autoSell;
                    ui.prof_autopay = pr.autoPay;
                    std::snprintf(ui.prof_autopay_target, sizeof(ui.prof_autopay_target), "%s", pr.autoPayTarget.c_str());
                    ui.prof_proxy_idx = 0;
                    for (size_t pi = 0; pi < snap.proxies.size(); ++pi) {
                        if (snap.proxies[pi].id == pr.proxyId) { ui.prof_proxy_idx = static_cast<int>(pi) + 1; break; }
                    }
                    ui.show_toast("Profile loaded");
                }
                ImGui::SameLine(0, 4);
                if (SubtleButton("Del##pdel", ImVec2(48, 24))) {
                    g_backend.del_async("/api/profiles/" + pr.id);
                    ui.show_toast("Profile deleted");
                }
                ImGui::PopID();
            }
            ImGui::EndTable();
        }
    }
    EndCard();
    ImGui::EndChild();
}

static void render_subtab_logs(UiState& ui, const BotSnapshot& b) {
    if (ImGui::BeginTable("##log_tabs", 3, ImGuiTableFlags_SizingStretchSame)) {
        ImGui::TableNextRow();
        auto ltab = [&](const char* lbl, int idx) {
            ImGui::TableNextColumn();
            bool act = (ui.logs_subtab == idx);
            ImGui::PushStyleColor(ImGuiCol_Button, act ? g_theme.accent_dim : g_theme.bg_card);
            ImGui::PushStyleColor(ImGuiCol_Text, act ? g_theme.text_primary : g_theme.text_muted);
            if (ImGui::Button(lbl, ImVec2(-1, 28))) ui.logs_subtab = idx;
            ImGui::PopStyleColor(2);
        };
        ltab("All Logs", 0);
        ltab("Server Chat", 1);
        ltab("Packets", 2);
        ImGui::EndTable();
    }
    ImGui::Spacing();

    ImGui::AlignTextToFramePadding(); ImGui::Text("Auto-scroll");
    ImGui::SameLine(0, 6); ToggleSwitch("##bl_auto", &ui.log_autoscroll);
    ImGui::SameLine(0, 12);
    ImGui::SetNextItemWidth(240);
    ImGui::InputTextWithHint("##bl_filter", "Filter logs...", ui.log_filter, sizeof(ui.log_filter));
    ImGui::SameLine(0, 6);
    if (SubtleButton("Clear", ImVec2(72, 28))) ui.log_filter[0] = '\0';

    std::string q = to_lower(ui.log_filter);
    float term_h = std::max(120.0f, ImGui::GetContentRegionAvail().y - 38.0f);

    ImGui::PushStyleColor(ImGuiCol_ChildBg, ImVec4(0.031f, 0.035f, 0.047f, 1.0f));
    if (ImGui::BeginChild("##bot_log_term", ImVec2(-1, term_h), ImGuiChildFlags_Borders)) {
        if (g_fonts.mono) ImGui::PushFont(g_fonts.mono);
        if (ui.logs_subtab == 2) {
            for (const auto& pk : b.packets) {
                if (!q.empty() && to_lower(pk.name + " " + pk.summary).find(q) == std::string::npos) continue;
                ImVec4 c = (pk.dir == "IN") ? g_theme.online : g_theme.accent;
                ImGui::TextColored(c, "[%s] [%s] %s", pk.dir.c_str(), pk.name.c_str(), pk.summary.c_str());
            }
        } else {
            for (const auto& cl : b.chat) {
                if (ui.logs_subtab == 1 && cl.is_system) continue;
                if (!q.empty() && to_lower(cl.message).find(q) == std::string::npos) continue;
                ImVec4 c = cl.is_system ? g_theme.text_muted : ImVec4(0.38f, 0.78f, 0.98f, 1.0f);
                if (cl.message.find("error") != std::string::npos || cl.message.find("ban") != std::string::npos) c = g_theme.danger;
                else if (cl.message.find("success") != std::string::npos || cl.message.find("$") != std::string::npos) c = g_theme.online;
                RenderMcChatLine(cl.is_system ? "[SYS] " : "", cl, c);
            }
        }
        if (ui.log_autoscroll && ImGui::GetScrollY() >= ImGui::GetScrollMaxY() - 25.0f) {
            ImGui::SetScrollHereY(1.0f);
        }
        if (g_fonts.mono) ImGui::PopFont();
    }
    ImGui::EndChild();
    ImGui::PopStyleColor();

    ImGui::Spacing();
    float sw = std::max(100.0f, ImGui::GetContentRegionAvail().x - 86.0f);
    ImGui::SetNextItemWidth(sw);
    bool ent = ImGui::InputTextWithHint("##lsay", "Message or /command...", ui.logs_say_input, sizeof(ui.logs_say_input), ImGuiInputTextFlags_EnterReturnsTrue);
    ImGui::SameLine(0, 6);
    if (AccentButton("Send", ImVec2(80, 30)) || ent) {
        if (ui.logs_say_input[0]) {
            auto p = mini_json::Value::make_obj(); p.obj["message"] = mini_json::Value::make_str(ui.logs_say_input);
            post_bot(b.id, "/chat", p);
            ui.logs_say_input[0] = '\0';
        }
    }
}

void render_page_bots(UiState& ui, const BackendSnapshot& snap) {
    ImVec2 avail = ImGui::GetContentRegionAvail();
    const float sidebar_w = std::clamp(avail.x * 0.21f, sc(172.0f), sc(258.0f));

    ImGui::PushStyleColor(ImGuiCol_ChildBg, g_theme.bg_sidebar);
    ImGui::PushStyleVar(ImGuiStyleVar_WindowPadding, ImVec2(sc(9.0f), sc(9.0f)));
    if (ImGui::BeginChild("##bots_sidebar", ImVec2(sidebar_w, avail.y), ImGuiChildFlags_Borders)) {
        if (AccentButton(FA_PLUS "  Add Bot", ImVec2(-1, sc(31.0f)))) ui.open_add_bot_modal = true;
        ImGui::Spacing();

        ImGui::SetNextItemWidth(std::max(sc(60.0f), sidebar_w - sc(84.0f)));
        ImGui::InputTextWithHint("##bots_filter", "Search...", ui.fleet_search, sizeof(ui.fleet_search));
        ImGui::SameLine(0, sc(5.0f));
        if (SubtleButton("Clr", ImVec2(sc(52.0f), sc(26.0f)))) ui.fleet_search[0] = '\0';

        size_t count = snap.bots.size();
        if (ui.fleet_checked.size() != count) ui.fleet_checked.assign(count, false);

        if (count > 0) {
            bool matched = false;
            for (size_t i = 0; i < count; ++i) {
                if (snap.bots[i].id == ui.active_bot_id) { ui.active_bot_idx = static_cast<int>(i); matched = true; break; }
            }
            if (!matched) {
                ui.active_bot_idx = std::clamp(ui.active_bot_idx, 0, static_cast<int>(count) - 1);
                ui.active_bot_id = snap.bots[ui.active_bot_idx].id;
            }
        }

        int sel_count = 0;
        for (bool c : ui.fleet_checked) if (c) sel_count++;
        if (SubtleButton(sel_count > 0 ? "Clear Sel" : "Select All", ImVec2(92, 24))) {
            std::fill(ui.fleet_checked.begin(), ui.fleet_checked.end(), sel_count == 0);
        }
        ImGui::SameLine(0, 8);
        ImGui::AlignTextToFramePadding();
        ImGui::TextColored(g_theme.text_muted, "%zu bot(s)", count);
        ImGui::Separator();

        std::string fq = to_lower(ui.fleet_search);
        float list_h = std::max(80.0f, ImGui::GetContentRegionAvail().y - 86.0f);
        if (ImGui::BeginChild("##bot_rows", ImVec2(-1, list_h), 0)) {
            if (count == 0) {
                ImGui::Spacing();
                ImGui::TextColored(g_theme.text_muted, "No bots yet");
            }
            for (size_t i = 0; i < count; ++i) {
                const auto& b = snap.bots[i];
                if (!fq.empty() && to_lower(b.username + " " + b.host).find(fq) == std::string::npos) continue;

                bool active = (static_cast<int>(i) == ui.active_bot_idx);
                bool banned = is_banned(b);
                ImGui::PushID(static_cast<int>(i));

                float rw = ImGui::GetContentRegionAvail().x;
                bool chk = ui.fleet_checked[i];
                if (ImGui::Checkbox("##chk", &chk)) ui.fleet_checked[i] = chk;
                ImGui::SameLine(0, 6);

                char row_lbl[96];
                std::snprintf(row_lbl, sizeof(row_lbl), "%s%s###bn", b.username.c_str(), banned ? " (Ban)" : "");
                ImGui::PushStyleColor(ImGuiCol_Text, status_col(b));
                ImGui::PushStyleColor(ImGuiCol_Header, g_theme.accent_dim);
                if (ImGui::Selectable(row_lbl, active, 0, ImVec2(rw - 28.0f, 22.0f))) {
                    ui.active_bot_idx = static_cast<int>(i);
                    ui.active_bot_id = b.id;
                }
                ImGui::PopStyleColor(2);

                if (ImGui::BeginPopupContextItem("##bm")) {
                    if (b.status != "spawned" && ImGui::MenuItem("Connect")) post_bot(b.id, "/connect");
                    if (b.status == "spawned" || b.status == "connecting" || b.status == "awaiting_auth") {
                        if (ImGui::MenuItem("Disconnect")) g_backend.post_async("/api/bot/" + b.id + "/disconnect");
                    }
                    if (ImGui::MenuItem("Remove Bot")) g_backend.post_async("/api/bot/" + b.id + "/remove");
                    ImGui::EndPopup();
                }

                ImGui::PopID();
            }
        }
        ImGui::EndChild();

        ImGui::Separator();
        if (ImGui::BeginTable("##sb_all_btns", 2, ImGuiTableFlags_SizingStretchSame)) {
            ImGui::TableNextRow();
            ImGui::TableNextColumn();
            if (SubtleButton("Start All", ImVec2(-1, 28))) {
                auto p = mini_json::Value::make_obj(); p.obj["includeAll"] = mini_json::Value::make_bool(true);
                g_backend.post_async("/api/fleet/start-all", p);
                ui.show_toast("Starting all profiles...");
            }
            ImGui::TableNextColumn();
            if (SubtleButton("Stop All", ImVec2(-1, 28))) {
                g_backend.post_async("/api/fleet/stop-all");
                ui.show_toast("All bots disconnected");
            }
            ImGui::EndTable();
        }
        ImGui::Spacing();
        if (SubtleButton(FA_TRASH "  Remove Bot", ImVec2(-1, 28))) {
            if (sel_count > 0) {
                for (size_t i = 0; i < count; ++i) {
                    if (ui.fleet_checked[i]) g_backend.post_async("/api/bot/" + snap.bots[i].id + "/remove");
                }
                std::fill(ui.fleet_checked.begin(), ui.fleet_checked.end(), false);
            } else if (!ui.active_bot_id.empty()) {
                g_backend.post_async("/api/bot/" + ui.active_bot_id + "/remove");
            }
        }
    }
    ImGui::EndChild();
    ImGui::PopStyleVar();
    ImGui::PopStyleColor();

    ImGui::SameLine(0, 10.0f);

    // --- RIGHT DETAIL WORKSPACE ---
    if (ImGui::BeginChild("##bots_details", ImVec2(avail.x - sidebar_w - 10.0f, avail.y), 0)) {
        if (snap.bots.empty()) {
            float hw = ImGui::GetContentRegionAvail().x;
            float bh = 128.0f;
            ImVec2 hp = ImGui::GetCursorScreenPos();
            ImDrawList* dl = ImGui::GetWindowDrawList();
            if (ui.art.hero_banner.gl_id != 0) {
                dl->AddImageRounded(
                    ImTextureRef(static_cast<ImTextureID>(ui.art.hero_banner.gl_id)),
                    hp, ImVec2(hp.x + hw, hp.y + bh),
                    ImVec2(0, 0), ImVec2(1, 1),
                    IM_COL32(255, 255, 255, 235), 12.0f
                );
            } else {
                dl->AddRectFilled(hp, ImVec2(hp.x + hw, hp.y + bh), ImGui::GetColorU32(g_theme.bg_card), 12.0f);
            }
            dl->AddRect(hp, ImVec2(hp.x + hw, hp.y + bh), ImGui::GetColorU32(g_theme.border), 12.0f);

            ImGui::SetCursorScreenPos(ImVec2(hp.x + 24, hp.y + 24));
            if (g_fonts.title) ImGui::PushFont(g_fonts.title);
            ImGui::TextColored(g_theme.text_primary, "isanc");
            if (g_fonts.title) ImGui::PopFont();
            ImGui::SetCursorScreenPos(ImVec2(hp.x + 24, hp.y + 66));
            if (AccentButton(FA_PLUS "  Add bot", ImVec2(150, 34))) ui.open_add_bot_modal = true;
            ImGui::EndChild();
            return;
        }

        const BotSnapshot& info = snap.bots[std::clamp(ui.active_bot_idx, 0, static_cast<int>(snap.bots.size()) - 1)];
        sync_bot_edit_buffers(ui, info, snap);

        static const int kWorldRadiusChoices[] = { 0, 64, 96, 128, 160 };
        static const int kWorld3DRadiusChoices[] = { 32, 64, 96, 128, 160 };
        int whs = kWorldRadiusChoices[std::clamp(ui.world_half_size_idx, 0, 4)];
        int w3r = kWorld3DRadiusChoices[std::clamp(ui.world3d_radius_idx, 0, 4)];
        bool on_world_map = (ui.active_top_page == 0 && ui.active_bot_subtab == 1);
        g_backend.set_focus_bot(info.id, ui.world_y_offset, false, whs, ui.world_lock_y, ui.world_locked_y,
                                on_world_map, w3r, ui.world3d_cut_enabled, ui.world3d_cut_y);

        // Clean Layered Bot Header Banner
        float hdr_w = ImGui::GetContentRegionAvail().x;
        float hdr_h = 68.0f;
        ImVec2 hp = ImGui::GetCursorScreenPos();
        ImDrawList* hdl = ImGui::GetWindowDrawList();
        if (ui.art.hero_banner.gl_id != 0) {
            hdl->AddImageRounded(
                ImTextureRef(static_cast<ImTextureID>(ui.art.hero_banner.gl_id)),
                hp, ImVec2(hp.x + hdr_w, hp.y + hdr_h),
                ImVec2(0.0f, 0.0f), ImVec2(1.0f, 1.0f),
                IM_COL32(255, 255, 255, 165), 11.0f
            );
            // Smooth dark scrim so typography is crisp over the banner
            ImU32 sc_l = ImGui::GetColorU32(ImVec4(g_theme.bg_card.x, g_theme.bg_card.y, g_theme.bg_card.z, 0.92f));
            ImU32 sc_r = ImGui::GetColorU32(ImVec4(g_theme.bg_card.x, g_theme.bg_card.y, g_theme.bg_card.z, 0.62f));
            hdl->AddRectFilledMultiColor(hp, ImVec2(hp.x + hdr_w, hp.y + hdr_h), sc_l, sc_r, sc_r, sc_l);
        } else {
            hdl->AddRectFilled(hp, ImVec2(hp.x + hdr_w, hp.y + hdr_h), ImGui::GetColorU32(g_theme.bg_card), 11.0f);
        }
        hdl->AddRect(hp, ImVec2(hp.x + hdr_w, hp.y + hdr_h), ImGui::GetColorU32(g_theme.border), 11.0f);

        if (ui.art.logo.gl_id != 0) {
            ImVec2 mp(hp.x + 12.0f, hp.y + 13.0f);
            hdl->AddImageRounded(
                ImTextureRef(static_cast<ImTextureID>(ui.art.logo.gl_id)),
                mp, ImVec2(mp.x + 42.0f, mp.y + 42.0f),
                ImVec2(0, 0), ImVec2(1, 1),
                IM_COL32(255, 255, 255, 255), 9.0f
            );
        }

        float text_x = hp.x + (ui.art.logo.gl_id ? 66.0f : 16.0f);
        ImGui::SetCursorScreenPos(ImVec2(text_x, hp.y + 10.0f));
        if (g_fonts.title) ImGui::PushFont(g_fonts.title);
        ImGui::Text("%s", info.username.c_str());
        if (g_fonts.title) ImGui::PopFont();
        ImGui::SameLine(0, 10);
        ImGui::SetCursorPosY(ImGui::GetCursorPosY() + 2.0f);
        StatusPill(info.proxyLabel.c_str(), info.proxyId.empty() ? g_theme.text_muted : g_theme.online, g_theme.bg_nav);

        float sw = ImGui::CalcTextSize(info.status.c_str()).x + sc(36.0f);
        ImGui::SetCursorScreenPos(ImVec2(hp.x + hdr_w - sw - sc(14.0f), hp.y + sc(21.0f)));
        ImVec4 st_col = status_col(info);
        StatusPill(info.status.c_str(), st_col, ImVec4(st_col.x * 0.20f, st_col.y * 0.20f, st_col.z * 0.20f, 0.92f));

        ImGui::SetCursorScreenPos(ImVec2(text_x, hp.y + 40.0f));
        ImGui::TextColored(g_theme.text_muted, "%s:%d   •   %s   •   HP %.0f / Food %.0f",
                           info.host.c_str(), info.port, fmt_money(info.soldMoney).c_str(), info.health, info.food);

        ImGui::SetCursorScreenPos(ImVec2(hp.x, hp.y + hdr_h + 10.0f));

        struct SubTab { const char* full; const char* short_lbl; int id; };
        const SubTab subtabs[7] = {
            { FA_HOME " Main",         FA_HOME " Main",   0 },
            { FA_GLOBE " World",       FA_GLOBE " Map",   1 },
            { FA_BOX " Inventory",     FA_BOX " Inv",     2 },
            { FA_USERS " Players",     FA_USERS " Plyr",  3 },
            { FA_GEAR " Automation",   FA_GEAR " Auto",   4 },
            { FA_ROTATE " Profile",    FA_ROTATE " Prof", 5 },
            { FA_TERMINAL " Logs",     FA_TERMINAL " Log",6 },
        };
        bool narrow_tabs = ImGui::GetContentRegionAvail().x < sc(680.0f);
        if (ImGui::BeginTable("##bot_subtabs", 7, ImGuiTableFlags_SizingStretchSame)) {
            ImGui::TableNextRow();
            for (int i = 0; i < 7; ++i) {
                ImGui::TableNextColumn();
                bool act = (ui.active_bot_subtab == subtabs[i].id);
                ImGui::PushStyleColor(ImGuiCol_Button, act ? g_theme.accent_dim : ImVec4(0.08f, 0.095f, 0.135f, 0.55f));
                ImGui::PushStyleColor(ImGuiCol_ButtonHovered, ImVec4(g_theme.accent.x, g_theme.accent.y, g_theme.accent.z, 0.18f));
                ImGui::PushStyleColor(ImGuiCol_Border, act ? ImVec4(g_theme.accent.x, g_theme.accent.y, g_theme.accent.z, 0.65f) : ImVec4(0, 0, 0, 0));
                ImGui::PushStyleColor(ImGuiCol_Text, act ? g_theme.text_primary : g_theme.text_muted);
                ImGui::PushStyleVar(ImGuiStyleVar_FrameRounding, sc(8.5f));
                ImGui::PushStyleVar(ImGuiStyleVar_FramePadding, ImVec2(sc(3.0f), sc(5.0f)));
                if (ImGui::Button(narrow_tabs ? subtabs[i].short_lbl : subtabs[i].full, ImVec2(-1, sc(29.0f)))) {
                    if (ui.active_bot_subtab != subtabs[i].id) {
                        ui.active_bot_subtab = subtabs[i].id;
                        g_sfx.play(SfxKind::TabSwitch);
                    }
                }
                ImGui::PopStyleVar(2);
                ImGui::PopStyleColor(4);
            }
            ImGui::EndTable();
        }
        ImGui::Dummy(ImVec2(0, 3.0f));
        ImGui::Separator();
        ImGui::Dummy(ImVec2(0, 4.0f));

        render_sign_and_form_banner(ui, info);

        switch (ui.active_bot_subtab) {
            case 0: render_subtab_main(ui, info, snap); break;
            case 1: render_subtab_world(ui, info, snap); break;
            case 2: render_subtab_inventory(ui, info); break;
            case 3: render_subtab_players(ui, info); break;
            case 4: render_subtab_automation(ui, info, snap); break;
            case 5: render_subtab_profile(ui, info, snap); break;
            case 6: render_subtab_logs(ui, info); break;
            default: render_subtab_main(ui, info, snap); break;
        }
    }
    ImGui::EndChild();
}
