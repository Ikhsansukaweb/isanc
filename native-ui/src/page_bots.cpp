#include "app_state.h"
#include "net_client.h"
#include "theme.h"
#include "imgui.h"
#include <algorithm>
#include <cctype>
#include <cmath>
#include <cstdio>
#include <cstring>
#include <sstream>

static std::string to_lower(const std::string& s) {
    std::string out = s;
    for (char& c : out) c = static_cast<char>(std::tolower(static_cast<unsigned char>(c)));
    return out;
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
    Jump, Sneak,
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

static bool draw_inventory_slot_box(const char* id, const InvSlot& sl, ImVec2 size, bool highlighted) {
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
        // Subtle recessed inner bevel, ZERO tile numbers!
        dl->AddRect(ImVec2(p.x + 2, p.y + 2), ImVec2(p_max.x - 2, p_max.y - 2), IM_COL32(255, 255, 255, 10), rad - 1.5f);
    } else {
        // Top highlight strip + vector icon + short name + item count badge
        dl->AddLine(ImVec2(p.x + 8, p.y + 2), ImVec2(p_max.x - 8, p.y + 2), IM_COL32(255, 255, 255, 36), 1.5f);

        float icon_r = std::min(size.x, size.y) * 0.23f;
        draw_vector_item_icon(dl, ImVec2(p.x + size.x * 0.5f, p.y + size.y * 0.36f), icon_r, sl.name);

        // Short clean item name centered below icon (clipped safely)
        std::string short_nm = sl.name;
        if (short_nm.size() > 10) short_nm = short_nm.substr(0, 9) + ".";
        float font_sz = 11.5f;
        ImFont* f = g_fonts.regular ? g_fonts.regular : ImGui::GetFont();
        ImVec2 ts = f->CalcTextSizeA(font_sz, FLT_MAX, 0.0f, short_nm.c_str());
        float tx = p.x + std::max(4.0f, (size.x - ts.x) * 0.5f);
        float ty = p.y + size.y * 0.64f;
        dl->PushClipRect(ImVec2(p.x + 3, p.y + 3), ImVec2(p_max.x - 3, p_max.y - 3), true);
        dl->AddText(f, font_sz, ImVec2(tx, ty), ImGui::GetColorU32(g_theme.text_muted), short_nm.c_str());
        dl->PopClipRect();

        // Durability bar
        if (sl.durability >= 0 && sl.max_durability > 0) {
            float pct = std::clamp(static_cast<float>(sl.durability) / static_cast<float>(sl.max_durability), 0.0f, 1.0f);
            ImVec2 bar_min(p.x + 6, p_max.y - 6), bar_max(p_max.x - 6, p_max.y - 3);
            dl->AddRectFilled(bar_min, bar_max, IM_COL32(15, 18, 25, 220), 2.0f);
            ImU32 dcol = pct > 0.5f ? ImGui::GetColorU32(g_theme.online)
                       : (pct > 0.2f ? ImGui::GetColorU32(g_theme.warning) : ImGui::GetColorU32(g_theme.danger));
            dl->AddRectFilled(bar_min, ImVec2(bar_min.x + (bar_max.x - bar_min.x) * pct, bar_max.y), dcol, 2.0f);
        }

        // Kept Item Count pill in top-right corner
        if (sl.count > 0) {
            char cbuf[16];
            std::snprintf(cbuf, sizeof(cbuf), "x%d", sl.count);
            ImVec2 cs = f->CalcTextSizeA(11.5f, FLT_MAX, 0.0f, cbuf);
            ImVec2 b_max(p_max.x - 4.0f, p.y + 4.0f + cs.y + 3.0f);
            ImVec2 b_min(b_max.x - cs.x - 8.0f, p.y + 4.0f);
            dl->AddRectFilled(b_min, b_max, IM_COL32(10, 12, 18, 225), 5.0f);
            dl->AddRect(b_min, b_max, ImGui::GetColorU32(ImVec4(cat.x, cat.y, cat.z, 0.55f)), 5.0f);
            dl->AddText(f, 11.5f, ImVec2(b_min.x + 4.0f, b_min.y + 1.5f), IM_COL32(248, 250, 252, 255), cbuf);
        }
    }

    ImU32 border_col = highlighted ? ImGui::GetColorU32(g_theme.accent)
                    : (hovered ? ImGui::GetColorU32(g_theme.accent_hover) : ImGui::GetColorU32(g_theme.border));
    dl->AddRect(p, p_max, border_col, rad, 0, (highlighted || hovered) ? 1.8f : 1.0f);

    if (hovered && !sl.empty) {
        if (sl.durability >= 0) {
            ImGui::SetTooltip("%s\nJumlah: %d\nDurability: %d / %d (%d%%)",
                              sl.name.c_str(), sl.count, sl.durability, sl.max_durability, sl.durability_pct);
        } else {
            ImGui::SetTooltip("%s\nJumlah: %d", sl.name.c_str(), sl.count);
        }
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

static void sync_bot_edit_buffers(UiState& ui, const BotSnapshot& b) {
    if (ui.synced_bot_id == b.id) return;
    ui.synced_bot_id = b.id;
    std::snprintf(ui.autopay_target_buf, sizeof(ui.autopay_target_buf), "%s", b.autoPayTarget.c_str());
    ui.pacing_edit = b.pacing;
    ui.safety_edit = b.safety;
    std::snprintf(ui.home_cmd_buf, sizeof(ui.home_cmd_buf), "%s", b.safety.homeCommand.c_str());
    ui.auto_edit = b.automation;
    std::snprintf(ui.cmd_sched_buf, sizeof(ui.cmd_sched_buf), "%s",
                  b.automation.cmdSchedCommand.empty() ? "/bal" : b.automation.cmdSchedCommand.c_str());
    if (b.schematic.hasOrigin) {
        ui.schem_orig_x = b.schematic.originX;
        ui.schem_orig_y = b.schematic.originY;
        ui.schem_orig_z = b.schematic.originZ;
    }
}

static void render_subtab_main(UiState& ui, const BotSnapshot& b, const BackendSnapshot& snap) {
    if (!ImGui::BeginChild("##bot_main_scroll", ImGui::GetContentRegionAvail(), 0)) {
        ImGui::EndChild();
        return;
    }

    float avail_w = ImGui::GetContentRegionAvail().x;
    float col_w = (avail_w - 10.0f) * 0.5f;

    // LEFT COLUMN
    ImGui::BeginGroup();

    if (BeginCard("##bot_info_card", FA_ROBOT "  Info", ImVec2(col_w, 0))) {
        if (b.status == "disconnected" || b.status == "kicked" || b.status == "error") {
            if (AccentButton(FA_PLAY "  Connect", ImVec2(118, 30))) {
                post_bot(b.id, "/connect");
                ui.show_toast("Menghubungkan ulang...");
            }
        } else {
            if (SubtleButton(FA_STOP "  Disconnect", ImVec2(124, 30))) {
                g_backend.post_async("/api/bot/" + b.id + "/disconnect");
                ui.show_toast("Bot diputuskan");
            }
        }
        ImGui::SameLine(0, 6);
        if (SubtleButton(b.paused ? FA_PLAY " Resume" : FA_PAUSE " Pause", ImVec2(98, 30))) {
            auto p = mini_json::Value::make_obj();
            p.obj["paused"] = mini_json::Value::make_bool(!b.paused);
            post_bot(b.id, "/pause", p);
        }
        ImGui::SameLine(0, 6);
        if (SubtleButton(FA_ROTATE " Respawn", ImVec2(102, 30))) {
            post_bot(b.id, "/respawn");
            ui.show_toast("Respawn terkirim");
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
            if (ImGui::Selectable("Direct (No Proxy)", b.proxyId.empty())) {
                auto p = mini_json::Value::make_obj();
                p.obj["proxyId"] = mini_json::Value::make_null();
                post_bot(b.id, "/proxy", p);
                ui.show_toast("Proxy diset ke Direct (reconnect untuk menerapkan)");
            }
            for (const auto& px : snap.proxies) {
                std::string lbl = px.host + ":" + std::to_string(px.port) + " [" + px.status + "] (" + std::to_string(px.assignedCount) + " bot)";
                if (ImGui::Selectable(lbl.c_str(), b.proxyId == px.id)) {
                    auto p = mini_json::Value::make_obj();
                    p.obj["proxyId"] = mini_json::Value::make_str(px.id);
                    post_bot(b.id, "/proxy", p);
                    ui.show_toast("Proxy diperbarui (reconnect untuk menerapkan)");
                }
            }
            ImGui::EndCombo();
        }
    }
    EndCard();

    ImGui::Spacing();

    if (BeginCard("##bot_quick_prefs", FA_GEAR "  Automation", ImVec2(col_w, 0))) {
        float rx = col_w - 64.0f;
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
        trow("Auto Sell (Stay Container)", "##m_sell", b.autoSell, [&](bool v) {
            auto p = mini_json::Value::make_obj(); p.obj["enabled"] = mini_json::Value::make_bool(v);
            post_bot(b.id, "/autosell", p);
        });
        trow("Auto Pay (10m Cycle)", "##m_pay", b.autoPay, [&](bool v) {
            auto p = mini_json::Value::make_obj();
            p.obj["enabled"] = mini_json::Value::make_bool(v);
            p.obj["target"] = mini_json::Value::make_str(ui.autopay_target_buf);
            post_bot(b.id, "/autopay", p);
        });

        ImGui::Spacing();
        ImGui::SetNextItemWidth(col_w - 120.0f);
        ImGui::InputTextWithHint("##m_pay_tgt", "Target Auto-Pay (mis. Sannbets)", ui.autopay_target_buf, sizeof(ui.autopay_target_buf));
        ImGui::SameLine(0, 6);
        if (SubtleButton("Set & Pay", ImVec2(84, 0))) {
            auto p = mini_json::Value::make_obj();
            p.obj["target"] = mini_json::Value::make_str(ui.autopay_target_buf);
            p.obj["enabled"] = mini_json::Value::make_bool(true);
            post_bot(b.id, "/autopay", p);
            post_bot(b.id, "/pay");
            ui.show_toast("Auto-Pay sekarang dijalankan");
        }
    }
    EndCard();

    ImGui::EndGroup();
    ImGui::SameLine(0, 10.0f);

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

        float half_pad = (col_w - 34.0f) * 0.5f;
        const ImVec2 key_sz(52.0f, 40.0f);

        if (ImGui::BeginTable("##mv_split", 2, ImGuiTableFlags_SizingStretchSame)) {
            ImGui::TableNextRow();
            // LEFT: Movement D-Pad + Jump + Sneak (Vector SVGs)
            ImGui::TableNextColumn();
            float dpad_x = ImGui::GetCursorPosX() + std::max(0.0f, (half_pad - (key_sz.x * 3.0f + 12.0f)) * 0.5f);

            ImGui::SetCursorPosX(dpad_x + key_sz.x + 6.0f);
            hold_vec("##mv_f", VecGlyph::MoveUp, "Maju (Tahan)", "forward", key_sz);

            ImGui::SetCursorPosX(dpad_x);
            hold_vec("##mv_l", VecGlyph::MoveLeft, "Geser Kiri (Tahan)", "left", key_sz);
            ImGui::SameLine(0, 6);
            if (draw_vec_icon_tile("##mv_j", VecGlyph::Jump, "Jump / Lompat", key_sz, true)) post_bot(b.id, "/jump");
            ImGui::SameLine(0, 6);
            hold_vec("##mv_r", VecGlyph::MoveRight, "Geser Kanan (Tahan)", "right", key_sz);

            ImGui::SetCursorPosX(dpad_x);
            ImGui::Dummy(key_sz);
            ImGui::SameLine(0, 6);
            hold_vec("##mv_b", VecGlyph::MoveDown, "Mundur (Tahan)", "back", key_sz);
            ImGui::SameLine(0, 6);
            hold_vec("##mv_snk", VecGlyph::Sneak, "Sneak / Jongkok (Tahan)", "sneak", key_sz);

            // RIGHT: Look Vector SVG Pad + Action Vector Pills
            ImGui::TableNextColumn();
            float lpad_x = ImGui::GetCursorPosX() + std::max(0.0f, (half_pad - (key_sz.x * 3.0f + 12.0f)) * 0.5f);

            ImGui::SetCursorPosX(lpad_x + key_sz.x + 6.0f);
            if (draw_vec_icon_tile("##lk_u", VecGlyph::LookUp, "Look Up (Pitch -15)", key_sz)) {
                auto p = mini_json::Value::make_obj(); p.obj["yaw"] = mini_json::Value::make_num(0); p.obj["pitch"] = mini_json::Value::make_num(-15);
                post_bot(b.id, "/look", p);
            }

            ImGui::SetCursorPosX(lpad_x);
            if (draw_vec_icon_tile("##lk_l", VecGlyph::LookLeft, "Look Left (Yaw -30)", key_sz)) {
                auto p = mini_json::Value::make_obj(); p.obj["yaw"] = mini_json::Value::make_num(-30); p.obj["pitch"] = mini_json::Value::make_num(0);
                post_bot(b.id, "/look", p);
            }
            ImGui::SameLine(0, 6);
            if (draw_vec_icon_tile("##lk_d", VecGlyph::LookDown, "Look Down (Pitch +15)", key_sz)) {
                auto p = mini_json::Value::make_obj(); p.obj["yaw"] = mini_json::Value::make_num(0); p.obj["pitch"] = mini_json::Value::make_num(15);
                post_bot(b.id, "/look", p);
            }
            ImGui::SameLine(0, 6);
            if (draw_vec_icon_tile("##lk_r", VecGlyph::LookRight, "Look Right (Yaw +30)", key_sz)) {
                auto p = mini_json::Value::make_obj(); p.obj["yaw"] = mini_json::Value::make_num(30); p.obj["pitch"] = mini_json::Value::make_num(0);
                post_bot(b.id, "/look", p);
            }

            ImGui::SetCursorPosX(lpad_x);
            if (draw_vec_icon_tile("##act_atk", VecGlyph::Attack, "Pukul / Attack / Break", key_sz, true)) post_bot(b.id, "/attack");
            ImGui::SameLine(0, 6);
            if (draw_vec_icon_tile("##act_plc", VecGlyph::Place, "Taruh Blok (Place)", key_sz)) post_bot(b.id, "/place");
            ImGui::SameLine(0, 6);
            if (draw_vec_icon_tile("##act_use", VecGlyph::UseItem, "Klik Kanan / Gunakan", key_sz)) post_bot(b.id, "/interact");

            ImGui::EndTable();
        }

        ImGui::Spacing();
        ImGui::SetNextItemWidth(col_w - 110.0f);
        bool enter_say = ImGui::InputTextWithHint("##quick_chat", "Kirim chat atau /command...", ui.say_input, sizeof(ui.say_input), ImGuiInputTextFlags_EnterReturnsTrue);
        ImGui::SameLine(0, 6);
        if (SubtleButton("Send", ImVec2(76, 0)) || enter_say) {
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
        if (AccentButton(FA_CHECK "  Simpan Pacing Anti-Ban", ImVec2(-1, 30))) {
            auto p = mini_json::Value::make_obj();
            p.obj["sellMoveMinMs"] = mini_json::Value::make_num(std::clamp(ui.pacing_edit.sellMoveMinMs, 45, 2000));
            p.obj["sellMoveMaxMs"] = mini_json::Value::make_num(std::clamp(ui.pacing_edit.sellMoveMaxMs, ui.pacing_edit.sellMoveMinMs, 3000));
            p.obj["sellPreConfirmMinMs"] = mini_json::Value::make_num(std::clamp(ui.pacing_edit.sellPreConfirmMinMs, 50, 5000));
            p.obj["sellPreConfirmMaxMs"] = mini_json::Value::make_num(std::clamp(ui.pacing_edit.sellPreConfirmMaxMs, ui.pacing_edit.sellPreConfirmMinMs, 6000));
            p.obj["sellPostConfirmMinMs"] = mini_json::Value::make_num(std::clamp(ui.pacing_edit.sellPostConfirmMinMs, 150, 5000));
            p.obj["sellPostConfirmMaxMs"] = mini_json::Value::make_num(std::clamp(ui.pacing_edit.sellPostConfirmMaxMs, ui.pacing_edit.sellPostConfirmMinMs, 6000));
            p.obj["reconnectDelayMs"] = mini_json::Value::make_num(std::clamp(ui.pacing_edit.reconnectDelayMs, 3000, 120000));
            post_bot(b.id, "/pacing", p);
            ui.show_toast("Action Pacing disimpan & langsung aktif");
        }
    }
    EndCard();

    ImGui::EndGroup();
    ImGui::EndChild();
}

static void render_subtab_world(UiState& ui, const BotSnapshot& b, const BackendSnapshot& snap) {
    float avail_w = ImGui::GetContentRegionAvail().x;
    float half_w = (avail_w - 6.0f) * 0.5f;

    auto wtab = [&](const char* lbl, int idx) {
        bool act = (ui.world_subtab == idx);
        ImGui::PushStyleColor(ImGuiCol_Button, act ? g_theme.accent_dim : g_theme.bg_card);
        ImGui::PushStyleColor(ImGuiCol_Text, act ? g_theme.text_primary : g_theme.text_muted);
        if (ImGui::Button(lbl, ImVec2(half_w, 28))) ui.world_subtab = idx;
        if (act) {
            ImVec2 a = ImGui::GetItemRectMin(), m = ImGui::GetItemRectMax();
            ImGui::GetWindowDrawList()->AddRectFilled(ImVec2(a.x, m.y - 2.0f), m, ImGui::GetColorU32(g_theme.accent));
        }
        ImGui::PopStyleColor(2);
    };
    wtab("Worldview (2D Minimap)", 0);
    ImGui::SameLine(0, 6);
    wtab("Containers / Chest GUI", 1);
    ImGui::Spacing();

    if (ui.world_subtab == 0) {
        if (SubtleButton("Y -1")) ui.world_y_offset = std::clamp(ui.world_y_offset - 1, -16, 16);
        ImGui::SameLine(0, 6);
        ImGui::Text("Slice Y Offset: %+d", ui.world_y_offset);
        ImGui::SameLine(0, 6);
        if (SubtleButton("Y +1")) ui.world_y_offset = std::clamp(ui.world_y_offset + 1, -16, 16);
        ImGui::SameLine(0, 14);
        if (SubtleButton("-##wz")) ui.world_zoom = std::clamp(ui.world_zoom * 0.85f, 0.6f, 4.0f);
        ImGui::SameLine(0, 4);
        ImGui::Text("%d%%", static_cast<int>(ui.world_zoom * 100));
        ImGui::SameLine(0, 4);
        if (SubtleButton("+##wz")) ui.world_zoom = std::clamp(ui.world_zoom * 1.18f, 0.6f, 4.0f);

        const WorldSlice& ws = snap.worldSlice;
        ImVec2 p0 = ImGui::GetCursorScreenPos();
        ImVec2 sz = ImGui::GetContentRegionAvail();
        if (sz.x < 120) sz.x = 120;
        if (sz.y < 140) sz.y = 140;
        ImVec2 p1(p0.x + sz.x, p0.y + sz.y);

        ImGui::InvisibleButton("##worldcanvas", sz,
                               ImGuiButtonFlags_MouseButtonLeft | ImGuiButtonFlags_MouseButtonRight);
        bool hovered = ImGui::IsItemHovered();
        if (hovered) {
            float wheel = ImGui::GetIO().MouseWheel;
            if (wheel != 0.0f) ui.world_zoom = std::clamp(ui.world_zoom * (wheel > 0 ? 1.15f : 0.87f), 0.6f, 4.0f);
            if (ImGui::IsMouseDragging(ImGuiMouseButton_Right)) {
                ImVec2 d = ImGui::GetIO().MouseDelta;
                ui.world_pan_x += d.x;
                ui.world_pan_y += d.y;
            }
        }

        ImDrawList* dl = ImGui::GetWindowDrawList();
        dl->PushClipRect(p0, p1, true);
        dl->AddRectFilled(p0, p1, IM_COL32(11, 14, 21, 255));

        if (!ws.valid || ws.botId != b.id || ws.grid.empty()) {
            dl->AddText(ImVec2(p0.x + 20, p0.y + 20), IM_COL32(160, 170, 190, 255),
                        "Menunggu data chunk dari worldTracker...");
        } else {
            int n = ws.size;
            float base_t = std::min(sz.x / static_cast<float>(n), sz.y / static_cast<float>(n));
            float tsz = base_t * ui.world_zoom;
            float ox = p0.x + (sz.x - n * tsz) * 0.5f + ui.world_pan_x;
            float oy = p0.y + (sz.y - n * tsz) * 0.5f + ui.world_pan_y;

            auto tile_color = [](int code) -> ImU32 {
                switch (code) {
                    case 0: return IM_COL32(16, 18, 25, 255);    // air/void
                    case 1: return IM_COL32(36, 44, 58, 255);    // walkable floor
                    case 2: return IM_COL32(102, 112, 133, 255); // solid block
                    case 3: return IM_COL32(56, 189, 248, 255);  // ore/precious
                    case 4: return IM_COL32(37, 99, 235, 255);   // water
                    case 5: return IM_COL32(239, 68, 68, 255);   // lava/hazard
                    case 6: return IM_COL32(245, 158, 11, 255);  // chest/shulker
                    case 7: return IM_COL32(88, 28, 135, 255);   // obsidian/bedrock
                    default: return IM_COL32(30, 34, 44, 255);
                }
            };

            for (int dz = 0; dz < n; ++dz) {
                float y = oy + dz * tsz;
                if (y + tsz < p0.y || y > p1.y) continue;
                for (int dx = 0; dx < n; ++dx) {
                    float x = ox + dx * tsz;
                    if (x + tsz < p0.x || x > p1.x) continue;
                    size_t idx = static_cast<size_t>(dz * n + dx);
                    if (idx >= ws.grid.size()) continue;
                    dl->AddRectFilled(ImVec2(x, y), ImVec2(x + tsz - 1.0f, y + tsz - 1.0f), tile_color(ws.grid[idx]));
                }
            }

            // A* path
            if (ws.path.size() >= 2) {
                for (size_t i = 0; i + 1 < ws.path.size(); ++i) {
                    ImVec2 a(ox + (ws.path[i].first + ws.halfSize + 0.5f) * tsz, oy + (ws.path[i].second + ws.halfSize + 0.5f) * tsz);
                    ImVec2 c(ox + (ws.path[i + 1].first + ws.halfSize + 0.5f) * tsz, oy + (ws.path[i + 1].second + ws.halfSize + 0.5f) * tsz);
                    dl->AddLine(a, c, ImGui::GetColorU32(g_theme.accent), 2.2f);
                }
            }

            // Players around
            for (const auto& pl : ws.players) {
                float px = ox + (pl.dx + ws.halfSize + 0.5f) * tsz;
                float py = oy + (pl.dz + ws.halfSize + 0.5f) * tsz;
                ImU32 pcol = pl.trusted ? IM_COL32(16, 185, 129, 255) : IM_COL32(239, 68, 68, 255);
                dl->AddCircleFilled(ImVec2(px, py), std::max(4.5f, tsz * 0.36f), pcol);
                dl->AddText(ImVec2(px + 6, py - 7), IM_COL32(240, 244, 248, 240), pl.name.c_str());
            }

            // Bot marker + facing arrow at center
            float bx = ox + (ws.halfSize + 0.5f) * tsz;
            float by = oy + (ws.halfSize + 0.5f) * tsz;
            float rad = ws.yaw * 3.14159265f / 180.0f;
            float fx = -std::sin(rad) * std::max(10.0f, tsz * 0.8f);
            float fz = std::cos(rad) * std::max(10.0f, tsz * 0.8f);
            dl->AddLine(ImVec2(bx, by), ImVec2(bx + fx, by + fz), ImGui::GetColorU32(g_theme.accent), 2.5f);
            dl->AddCircleFilled(ImVec2(bx, by), std::max(5.5f, tsz * 0.42f), IM_COL32(248, 250, 252, 255));
            dl->AddCircle(ImVec2(bx, by), std::max(5.5f, tsz * 0.42f), ImGui::GetColorU32(g_theme.accent), 0, 2.0f);

            if (hovered) {
                ImVec2 mp = ImGui::GetIO().MousePos;
                int gx = static_cast<int>((mp.x - ox) / tsz);
                int gz = static_cast<int>((mp.y - oy) / tsz);
                if (gx >= 0 && gz >= 0 && gx < n && gz < n) {
                    ImVec2 hp(ox + gx * tsz, oy + gz * tsz);
                    dl->AddRect(hp, ImVec2(hp.x + tsz, hp.y + tsz), ImGui::GetColorU32(g_theme.accent), 0.0f, 0, 2.0f);
                    if (ImGui::IsMouseClicked(ImGuiMouseButton_Left)) {
                        int tx = ws.centerX + (gx - ws.halfSize);
                        int tz = ws.centerZ + (gz - ws.halfSize);
                        auto p = mini_json::Value::make_obj();
                        p.obj["x"] = mini_json::Value::make_num(tx);
                        p.obj["y"] = mini_json::Value::make_num(ws.centerY);
                        p.obj["z"] = mini_json::Value::make_num(tz);
                        post_bot(b.id, "/goto", p);
                        ui.show_toast("Walk-to dikirim");
                    }
                }
            }
        }
        dl->PopClipRect();
    } else {
        // Containers Tab
        if (BeginCard("##chest_ctrl", FA_BOX "  Container", ImGui::GetContentRegionAvail())) {
            if (!b.containerOpen) {
                if (AccentButton("Buka Chest / Block di Depan", ImVec2(220, 30))) {
                    post_bot(b.id, "/container/open");
                    ui.show_toast("Mencoba buka chest di depan...");
                }
                ImGui::Spacing();
                ImGui::SetNextItemWidth(130); ImGui::InputInt("X##cx", &ui.chest_x, 0, 0); ImGui::SameLine(0, 8);
                ImGui::SetNextItemWidth(130); ImGui::InputInt("Y##cy", &ui.chest_y, 0, 0); ImGui::SameLine(0, 8);
                ImGui::SetNextItemWidth(130); ImGui::InputInt("Z##cz", &ui.chest_z, 0, 0); ImGui::SameLine(0, 10);
                if (SubtleButton("Buka Koordinat", ImVec2(148, 0))) {
                    auto p = mini_json::Value::make_obj();
                    p.obj["x"] = mini_json::Value::make_num(ui.chest_x);
                    p.obj["y"] = mini_json::Value::make_num(ui.chest_y);
                    p.obj["z"] = mini_json::Value::make_num(ui.chest_z);
                    post_bot(b.id, "/container/open", p);
                }
            } else {
                ImGui::TextColored(g_theme.online, "Container terbuka: %s (%zu slot)",
                                   b.containerType.empty() ? "chest" : b.containerType.c_str(),
                                   b.containerSlots.size());
                ImGui::SameLine();
                if (SubtleButton("Tutup Container")) post_bot(b.id, "/container/close");
                ImGui::Spacing();

                float cell_w = std::max(68.0f, (ImGui::GetContentRegionAvail().x - 48.0f) / 9.0f);
                for (size_t i = 0; i < b.containerSlots.size(); ++i) {
                    if (i % 9 != 0) ImGui::SameLine(0, 5);
                    const auto& sl = b.containerSlots[i];
                    char cid[32];
                    std::snprintf(cid, sizeof(cid), "##cslot%zu", i);
                    if (draw_inventory_slot_box(cid, sl, ImVec2(cell_w, 56.0f), false)) {
                        auto p = mini_json::Value::make_obj();
                        p.obj["slot"] = mini_json::Value::make_num(static_cast<double>(i));
                        post_bot(b.id, "/container/click", p);
                    }
                }
            }
        }
        EndCard();
    }
}

static void render_subtab_inventory(UiState& ui, const BotSnapshot& b) {
    if (BeginCard("##inv_card", FA_BOX "  Inventory", ImGui::GetContentRegionAvail())) {
        if (AccentButton("Jual (/sell)")) {
            post_bot(b.id, "/sell");
            ui.show_toast("/sell dikirim");
        }
        ImGui::SameLine(0, 10);
        if (SubtleButton(ui.swap_selecting_dst ? "Batal Swap" : "Swap Item")) {
            ui.swap_selecting_dst = !ui.swap_selecting_dst;
        }
        if (ui.swap_selecting_dst) {
            ImGui::SameLine(0, 8);
            ImGui::TextColored(g_theme.warning, "Pilih tujuan...");
        }

        ImGui::Spacing();
        ImGui::TextColored(g_theme.text_muted, "Hotbar");
        float cell_w = std::max(74.0f, (ImGui::GetContentRegionAvail().x - 48.0f) / 9.0f);

        auto draw_slot = [&](size_t idx) {
            InvSlot sl;
            if (idx < b.inventory.size()) sl = b.inventory[idx];
            bool active_hb = (static_cast<int>(idx) == b.selectedHotbarSlot);
            bool is_swap_src = (ui.swap_selecting_dst && static_cast<int>(idx) == ui.swap_src_slot);

            char id[32];
            std::snprintf(id, sizeof(id), "##inv_slot_%zu", idx);
            if (draw_inventory_slot_box(id, sl, ImVec2(cell_w, 60.0f), active_hb || is_swap_src)) {
                if (ui.swap_selecting_dst) {
                    if (static_cast<int>(idx) != ui.swap_src_slot) {
                        auto p = mini_json::Value::make_obj();
                        p.obj["sourceSlot"] = mini_json::Value::make_num(ui.swap_src_slot);
                        p.obj["destSlot"] = mini_json::Value::make_num(static_cast<double>(idx));
                        post_bot(b.id, "/swap", p);
                        ui.show_toast("Swap item dikirim");
                    }
                    ui.swap_selecting_dst = false;
                } else {
                    ui.swap_src_slot = static_cast<int>(idx);
                    if (idx < 9) {
                        auto p = mini_json::Value::make_obj();
                        p.obj["slot"] = mini_json::Value::make_num(static_cast<double>(idx));
                        post_bot(b.id, "/hotbar", p);
                    }
                }
            }
        };

        for (size_t i = 0; i < 9; ++i) {
            if (i > 0) ImGui::SameLine(0, 5);
            draw_slot(i);
        }

        ImGui::Spacing();
        ImGui::TextColored(g_theme.text_muted, "Tas");
        for (size_t i = 9; i < 36; ++i) {
            if ((i - 9) % 9 != 0) ImGui::SameLine(0, 5);
            draw_slot(i);
        }
    }
    EndCard();
}

static void render_subtab_players(UiState& ui, const BotSnapshot& b) {
    float avail_w = ImGui::GetContentRegionAvail().x;
    float col_w = (avail_w - 10.0f) * 0.5f;

    ImGui::BeginGroup();
    if (BeginCard("##players_radar", FA_USERS "  Players", ImVec2(col_w, ImGui::GetContentRegionAvail().y))) {
        ImGui::SetNextItemWidth(-1);
        ImGui::InputTextWithHint("##pl_search", "Filter nama player...", ui.player_search, sizeof(ui.player_search));
        ImGui::Spacing();

        std::string fq = to_lower(ui.player_search);
        if (ImGui::BeginTable("##players_tbl", 4,
                ImGuiTableFlags_BordersInnerH | ImGuiTableFlags_RowBg | ImGuiTableFlags_ScrollY,
                ImGui::GetContentRegionAvail())) {
            ImGui::TableSetupColumn("Player", ImGuiTableColumnFlags_WidthStretch);
            ImGui::TableSetupColumn("Jarak", ImGuiTableColumnFlags_WidthFixed, 76);
            ImGui::TableSetupColumn("Status", ImGuiTableColumnFlags_WidthFixed, 86);
            ImGui::TableSetupColumn("Aksi", ImGuiTableColumnFlags_WidthFixed, 114);
            ImGui::TableHeadersRow();

            for (size_t i = 0; i < b.nearbyPlayers.size(); ++i) {
                const auto& pl = b.nearbyPlayers[i];
                if (!fq.empty() && to_lower(pl.name).find(fq) == std::string::npos) continue;
                bool trusted = false;
                for (const auto& wl : ui.safety_edit.whitelist) {
                    if (to_lower(wl) == to_lower(pl.name)) { trusted = true; break; }
                }

                ImGui::TableNextRow();
                ImGui::TableNextColumn(); ImGui::Text("%s", pl.name.c_str());
                ImGui::TableNextColumn();
                if (pl.distance >= 0) ImGui::Text("%.1fm", pl.distance);
                else ImGui::Text("-");
                ImGui::TableNextColumn();
                ImGui::TextColored(trusted ? g_theme.online : g_theme.danger, trusted ? "Friend" : "Stranger");
                ImGui::TableNextColumn();
                ImGui::PushID(static_cast<int>(i));
                if (!trusted && SubtleButton("+Whitelist")) {
                    ui.safety_edit.whitelist.push_back(pl.name);
                }
                ImGui::PopID();
            }
            ImGui::EndTable();
        }
    }
    EndCard();
    ImGui::EndGroup();

    ImGui::SameLine(0, 10.0f);

    ImGui::BeginGroup();
    if (BeginCard("##safety_shield", FA_SHIELD "  Safety", ImVec2(col_w, 0))) {
        const char* acts[] = { "none", "alert", "pause", "sneak", "home", "disconnect" };
        const char* act_labels[] = {
            "None (Abaikan)",
            "Alert Only (Telegram & Log)",
            "Auto-Pause Farm & AutoSell",
            "Auto-Sneak (Jongkok)",
            "Auto /home Command",
            "Auto-Disconnect Aman"
        };
        int cur_act = 1;
        for (int i = 0; i < 6; ++i) {
            if (ui.safety_edit.strangerAction == acts[i]) { cur_act = i; break; }
        }
        ImGui::SetNextItemWidth(-1);
        if (ImGui::Combo("Reaksi Stranger##sf_act", &cur_act, act_labels, 6)) {
            ui.safety_edit.strangerAction = acts[cur_act];
        }
        ImGui::SetNextItemWidth(160);
        ImGui::InputInt("Radius Trigger (blok)##sf_rad", &ui.safety_edit.strangerRadius, 0, 0);
        ImGui::SetNextItemWidth(220);
        ImGui::InputText("Home Command##sf_home", ui.home_cmd_buf, sizeof(ui.home_cmd_buf));

        ImGui::Separator();
        ImGui::SetNextItemWidth(160);
        ImGui::InputInt("Stop Durability <=##sf_dur", &ui.safety_edit.minDurabilityStop, 0, 0);
        ImGui::Checkbox("Auto-Switch Pickaxe Cadangan", &ui.safety_edit.autoSwitchPickaxe);
        ImGui::Checkbox("Alert Telegram saat Durability Kritis", &ui.safety_edit.alertLowDurability);

        ImGui::Separator();
        ImGui::Text("Whitelist Teman (%zu)", ui.safety_edit.whitelist.size());
        ImGui::SetNextItemWidth(col_w - 132.0f);
        ImGui::InputTextWithHint("##wl_add", "Username teman...", ui.whitelist_add_buf, sizeof(ui.whitelist_add_buf));
        ImGui::SameLine(0, 6);
        if (SubtleButton("Tambah##wl_btn", ImVec2(92, 0)) && ui.whitelist_add_buf[0]) {
            ui.safety_edit.whitelist.push_back(ui.whitelist_add_buf);
            ui.whitelist_add_buf[0] = '\0';
        }
        for (size_t i = 0; i < ui.safety_edit.whitelist.size(); ++i) {
            if (i > 0 && i % 3 != 0) ImGui::SameLine(0, 6);
            char wlbl[64];
            std::snprintf(wlbl, sizeof(wlbl), "%s [x]##wl%zu", ui.safety_edit.whitelist[i].c_str(), i);
            if (SubtleButton(wlbl)) {
                ui.safety_edit.whitelist.erase(ui.safety_edit.whitelist.begin() + static_cast<long>(i));
                break;
            }
        }

        ImGui::Spacing();
        if (AccentButton(FA_CHECK "  Simpan Safety Shield", ImVec2(-1, 28))) {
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
            ui.show_toast("Safety Shield disimpan");
        }
    }
    EndCard();
    ImGui::EndGroup();
}

static void render_subtab_automation(UiState& ui, const BotSnapshot& b, const BackendSnapshot& snap) {
    static const char* AUTO_MODS[7] = {
        "Auto-Sell & Pay", "AFK Miner", "Mob Grinder", "Auto-Place", "Scheduler", "Schematic", "Quarry 3x2"
    };

    ImVec2 avail = ImGui::GetContentRegionAvail();
    float left_w = 156.0f;

    ImGui::PushStyleColor(ImGuiCol_ChildBg, g_theme.bg_sidebar);
    ImGui::PushStyleVar(ImGuiStyleVar_WindowPadding, ImVec2(8, 8));
    if (ImGui::BeginChild("##auto_menu", ImVec2(left_w, avail.y), ImGuiChildFlags_Borders)) {
        for (int i = 0; i < 7; ++i) {
            bool sel = (ui.auto_subtab == i);
            bool active = (i == 0 && b.autoSell) ||
                          (i == 1 && b.automation.afkMinerEnabled) ||
                          (i == 2 && b.automation.mobGrinderEnabled) ||
                          (i == 3 && b.automation.autoPlaceEnabled) ||
                          (i == 4 && b.automation.cmdSchedEnabled) ||
                          (i == 5 && b.schematic.state == "building") ||
                          (i == 6 && b.quarry.state == "mining");
            ImGui::PushStyleColor(ImGuiCol_Button, sel ? g_theme.accent_dim : ImVec4(0, 0, 0, 0));
            ImGui::PushStyleColor(ImGuiCol_Text, active ? g_theme.online : (sel ? g_theme.text_primary : g_theme.text_muted));
            if (ImGui::Button(AUTO_MODS[i], ImVec2(-1, 30))) ui.auto_subtab = i;
            if (sel) {
                ImVec2 a = ImGui::GetItemRectMin(), m = ImGui::GetItemRectMax();
                ImGui::GetWindowDrawList()->AddRectFilled(ImVec2(a.x + 18, m.y - 2), ImVec2(m.x - 18, m.y), ImGui::GetColorU32(g_theme.accent));
            }
            ImGui::PopStyleColor(2);
        }
    }
    ImGui::EndChild();
    ImGui::PopStyleVar();
    ImGui::PopStyleColor();

    ImGui::SameLine(0, 10.0f);

    if (ImGui::BeginChild("##auto_detail_host", ImVec2(avail.x - left_w - 10.0f, avail.y), ImGuiChildFlags_Borders)) {
        float card_w = std::min(580.0f, ImGui::GetContentRegionAvail().x - 24.0f);
        ImGui::SetCursorPos(ImVec2(std::max(12.0f, (ImGui::GetContentRegionAvail().x - card_w) * 0.5f), 12.0f));

        if (BeginCard("##auto_inner_card", AUTO_MODS[ui.auto_subtab], ImVec2(card_w, 0))) {
            auto send_auto = [&]() {
                auto root = mini_json::Value::make_obj();
                auto am = mini_json::Value::make_obj();
                am.obj["enabled"] = mini_json::Value::make_bool(ui.auto_edit.afkMinerEnabled);
                am.obj["intervalMs"] = mini_json::Value::make_num(std::max(120, ui.auto_edit.afkMinerIntervalMs));
                root.obj["afkMiner"] = am;

                auto mg = mini_json::Value::make_obj();
                mg.obj["enabled"] = mini_json::Value::make_bool(ui.auto_edit.mobGrinderEnabled);
                mg.obj["range"] = mini_json::Value::make_num(ui.auto_edit.mobGrinderRange);
                mg.obj["minIntervalMs"] = mini_json::Value::make_num(std::max(250, ui.auto_edit.mobGrinderMinMs));
                mg.obj["maxIntervalMs"] = mini_json::Value::make_num(std::max(ui.auto_edit.mobGrinderMinMs, ui.auto_edit.mobGrinderMaxMs));
                root.obj["mobGrinder"] = mg;

                auto ap = mini_json::Value::make_obj();
                ap.obj["enabled"] = mini_json::Value::make_bool(ui.auto_edit.autoPlaceEnabled);
                ap.obj["intervalMs"] = mini_json::Value::make_num(std::max(250, ui.auto_edit.autoPlaceIntervalMs));
                ap.obj["hotbarSlot"] = mini_json::Value::make_num(std::clamp(ui.auto_edit.autoPlaceSlot, 0, 8));
                root.obj["autoPlace"] = ap;

                auto cs = mini_json::Value::make_obj();
                cs.obj["enabled"] = mini_json::Value::make_bool(ui.auto_edit.cmdSchedEnabled);
                cs.obj["command"] = mini_json::Value::make_str(ui.cmd_sched_buf);
                cs.obj["intervalSec"] = mini_json::Value::make_num(std::max(5, ui.auto_edit.cmdSchedIntervalSec));
                cs.obj["jitterSec"] = mini_json::Value::make_num(std::max(0, ui.auto_edit.cmdSchedJitterSec));
                root.obj["commandScheduler"] = cs;

                post_bot(b.id, "/automation", root);
            };

            if (ui.auto_subtab == 0) {
                bool s = b.autoSell;
                ImGui::AlignTextToFramePadding(); ImGui::Text("Auto-Sell");
                ImGui::SameLine(card_w - 64.0f);
                if (ToggleSwitch("##a_sell", &s)) {
                    auto p = mini_json::Value::make_obj(); p.obj["enabled"] = mini_json::Value::make_bool(s);
                    post_bot(b.id, "/autosell", p);
                }
                bool ap = b.autoPay;
                ImGui::AlignTextToFramePadding(); ImGui::Text("Auto-Pay");
                ImGui::SameLine(card_w - 64.0f);
                if (ToggleSwitch("##a_pay", &ap)) {
                    auto p = mini_json::Value::make_obj();
                    p.obj["enabled"] = mini_json::Value::make_bool(ap);
                    p.obj["target"] = mini_json::Value::make_str(ui.autopay_target_buf);
                    post_bot(b.id, "/autopay", p);
                }
                ImGui::SetNextItemWidth(-1);
                ImGui::InputTextWithHint("##a_pay_t", "Target (Sannbets)", ui.autopay_target_buf, sizeof(ui.autopay_target_buf));
                ImGui::Spacing();
                if (AccentButton("Sell Once", ImVec2(140, 28))) post_bot(b.id, "/sell");
                ImGui::SameLine();
                if (SubtleButton("Pay Once", ImVec2(140, 28))) post_bot(b.id, "/pay");
            } else if (ui.auto_subtab == 1) {
                ImGui::AlignTextToFramePadding(); ImGui::Text("AFK Miner");
                ImGui::SameLine(card_w - 64.0f);
                if (ToggleSwitch("##a_miner", &ui.auto_edit.afkMinerEnabled)) send_auto();
                ImGui::SetNextItemWidth(160);
                ImGui::InputInt("Interval Pukul (ms)", &ui.auto_edit.afkMinerIntervalMs, 0, 0);
                if (AccentButton("Simpan", ImVec2(-1, 30))) { send_auto(); ui.show_toast("AFK Miner diperbarui"); }
            } else if (ui.auto_subtab == 2) {
                ImGui::AlignTextToFramePadding(); ImGui::Text("Mob Grinder");
                ImGui::SameLine(card_w - 64.0f);
                if (ToggleSwitch("##a_mob", &ui.auto_edit.mobGrinderEnabled)) send_auto();
                double r = ui.auto_edit.mobGrinderRange;
                float rf = static_cast<float>(r);
                if (ImGui::SliderFloat("Jarak Serang (blok)", &rf, 2.0f, 4.8f, "%.1fm")) ui.auto_edit.mobGrinderRange = rf;
                ImGui::SetNextItemWidth(160); ImGui::InputInt("Min Cooldown (ms)", &ui.auto_edit.mobGrinderMinMs, 0, 0);
                ImGui::SetNextItemWidth(160); ImGui::InputInt("Max Cooldown (ms)", &ui.auto_edit.mobGrinderMaxMs, 0, 0);
                if (AccentButton("Simpan", ImVec2(-1, 30))) { send_auto(); ui.show_toast("Mob Grinder diperbarui"); }
            } else if (ui.auto_subtab == 3) {
                ImGui::AlignTextToFramePadding(); ImGui::Text("Auto-Place");
                ImGui::SameLine(card_w - 64.0f);
                if (ToggleSwitch("##a_place", &ui.auto_edit.autoPlaceEnabled)) send_auto();
                ImGui::SetNextItemWidth(160); ImGui::InputInt("Interval (ms)", &ui.auto_edit.autoPlaceIntervalMs, 0, 0);
                ImGui::SetNextItemWidth(160); ImGui::InputInt("Hotbar Slot (0-8)", &ui.auto_edit.autoPlaceSlot, 0, 0);
                if (AccentButton("Simpan", ImVec2(-1, 30))) { send_auto(); ui.show_toast("Auto-Place diperbarui"); }
            } else if (ui.auto_subtab == 4) {
                ImGui::AlignTextToFramePadding(); ImGui::Text("Scheduler");
                ImGui::SameLine(card_w - 64.0f);
                if (ToggleSwitch("##a_sched", &ui.auto_edit.cmdSchedEnabled)) send_auto();
                ImGui::SetNextItemWidth(-1);
                ImGui::InputTextWithHint("##cmd_sc", "/bal", ui.cmd_sched_buf, sizeof(ui.cmd_sched_buf));
                ImGui::SetNextItemWidth(160); ImGui::InputInt("Interval (detik)", &ui.auto_edit.cmdSchedIntervalSec, 0, 0);
                ImGui::SetNextItemWidth(160); ImGui::InputInt("Jitter (detik)", &ui.auto_edit.cmdSchedJitterSec, 0, 0);
                if (AccentButton("Simpan", ImVec2(-1, 30))) { send_auto(); ui.show_toast("Scheduler diperbarui"); }
            } else if (ui.auto_subtab == 5) {
                // Schematic Builder (koordinat schematic tetap ditampilkan)
                ImGui::Text("Status: %s  |  File: %s", b.schematic.state.c_str(),
                            b.schematic.fileName.empty() ? "-" : b.schematic.fileName.c_str());
                if (b.schematic.totalBlocks > 0) {
                    float pct = static_cast<float>(b.schematic.builtBlocks) / static_cast<float>(b.schematic.totalBlocks);
                    char pb[48]; std::snprintf(pb, sizeof(pb), "%d / %d blok", b.schematic.builtBlocks, b.schematic.totalBlocks);
                    ImGui::ProgressBar(pct, ImVec2(-1, 20), pb);
                }
                ImGui::Spacing();
                if (!snap.schematicFiles.empty()) {
                    ui.schem_file_idx = std::clamp(ui.schem_file_idx, 0, static_cast<int>(snap.schematicFiles.size()) - 1);
                    ImGui::SetNextItemWidth(card_w - 134.0f);
                    if (ImGui::BeginCombo("##sch_f", snap.schematicFiles[ui.schem_file_idx].c_str())) {
                        for (int i = 0; i < static_cast<int>(snap.schematicFiles.size()); ++i) {
                            if (ImGui::Selectable(snap.schematicFiles[i].c_str(), ui.schem_file_idx == i)) ui.schem_file_idx = i;
                        }
                        ImGui::EndCombo();
                    }
                    ImGui::SameLine();
                    if (SubtleButton("Muat File", ImVec2(98, 0))) {
                        auto p = mini_json::Value::make_obj();
                        p.obj["fileName"] = mini_json::Value::make_str(snap.schematicFiles[ui.schem_file_idx]);
                        post_bot(b.id, "/schematic/load", p);
                        ui.show_toast("Memuat schematic...");
                    }
                }
                if (ImGui::BeginTable("##sch_xyz", 3, ImGuiTableFlags_SizingStretchSame)) {
                    ImGui::TableNextRow();
                    ImGui::TableNextColumn(); ImGui::TextColored(g_theme.text_muted, "X Pojok"); ImGui::SetNextItemWidth(-1); ImGui::InputInt("##sx", &ui.schem_orig_x, 0, 0);
                    ImGui::TableNextColumn(); ImGui::TextColored(g_theme.text_muted, "Y Bawah"); ImGui::SetNextItemWidth(-1); ImGui::InputInt("##sy", &ui.schem_orig_y, 0, 0);
                    ImGui::TableNextColumn(); ImGui::TextColored(g_theme.text_muted, "Z Pojok"); ImGui::SetNextItemWidth(-1); ImGui::InputInt("##sz", &ui.schem_orig_z, 0, 0);
                    ImGui::EndTable();
                }
                const char* anchors[] = { "nw", "ne", "sw", "se" };
                const char* rots[] = { "0°", "90°", "180°", "270°" };
                ImGui::SetNextItemWidth(130); ImGui::Combo("Anchor##sa", &ui.schem_anchor_idx, anchors, 4); ImGui::SameLine(0, 12);
                ImGui::SetNextItemWidth(130);
                if (ImGui::Combo("Rotasi##sr", &ui.schem_rot_idx, rots, 4)) {
                    auto p = mini_json::Value::make_obj(); p.obj["rotation"] = mini_json::Value::make_num(ui.schem_rot_idx * 90);
                    post_bot(b.id, "/schematic/rotate", p);
                }
                if (SubtleButton("Set Origin Pojok", ImVec2(150, 28))) {
                    auto p = mini_json::Value::make_obj();
                    p.obj["x"] = mini_json::Value::make_num(ui.schem_orig_x);
                    p.obj["y"] = mini_json::Value::make_num(ui.schem_orig_y);
                    p.obj["z"] = mini_json::Value::make_num(ui.schem_orig_z);
                    p.obj["anchor"] = mini_json::Value::make_str(anchors[ui.schem_anchor_idx]);
                    post_bot(b.id, "/schematic/origin", p);
                }
                ImGui::SameLine();
                if (SubtleButton("Scan Area", ImVec2(106, 28))) post_bot(b.id, "/schematic/scan");
                ImGui::SameLine();
                if (SubtleButton("Cek Bahan", ImVec2(106, 28))) post_bot(b.id, "/schematic/materials");
                ImGui::Spacing();
                if (AccentButton(FA_PLAY "  Mulai Auto-Build", ImVec2(175, 30))) post_bot(b.id, "/schematic/start");
                ImGui::SameLine();
                if (SubtleButton("Pause", ImVec2(90, 30))) post_bot(b.id, "/schematic/pause");
                ImGui::SameLine();
                if (SubtleButton("Stop", ImVec2(90, 30))) post_bot(b.id, "/schematic/stop");
            } else {
                // Quarry 3x2
                ImGui::Text("State: %s  |  Durability: %d/%d (%d%%)",
                            b.quarry.state.c_str(), b.quarry.durCurrent, b.quarry.durMax, b.quarry.durPct);
                if (b.quarry.totalBlocks > 0) {
                    float pct = static_cast<float>(b.quarry.brokenCount) / static_cast<float>(b.quarry.totalBlocks);
                    char pb[48]; std::snprintf(pb, sizeof(pb), "%d / %d blok", b.quarry.brokenCount, b.quarry.totalBlocks);
                    ImGui::ProgressBar(pct, ImVec2(-1, 20), pb);
                }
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
                ImGui::Spacing();
                if (AccentButton(FA_PLAY "  Mulai Quarry 3x2", ImVec2(175, 30))) {
                    auto p = mini_json::Value::make_obj();
                    p.obj["x1"] = mini_json::Value::make_num(ui.quarry_x1);
                    p.obj["y1"] = mini_json::Value::make_num(ui.quarry_y1);
                    p.obj["z1"] = mini_json::Value::make_num(ui.quarry_z1);
                    p.obj["x2"] = mini_json::Value::make_num(ui.quarry_x2);
                    p.obj["y2"] = mini_json::Value::make_num(ui.quarry_y2);
                    p.obj["z2"] = mini_json::Value::make_num(ui.quarry_z2);
                    post_bot(b.id, "/dig", p);
                }
                ImGui::SameLine();
                if (SubtleButton("Pause##qd", ImVec2(86, 30))) {
                    auto p = mini_json::Value::make_obj(); p.obj["action"] = mini_json::Value::make_str("pause");
                    post_bot(b.id, "/dig", p);
                }
                ImGui::SameLine();
                if (SubtleButton("Resume##qd", ImVec2(96, 30))) {
                    auto p = mini_json::Value::make_obj(); p.obj["action"] = mini_json::Value::make_str("resume");
                    post_bot(b.id, "/dig", p);
                }
                ImGui::SameLine();
                if (SubtleButton("Stop##qd", ImVec2(84, 30))) {
                    auto p = mini_json::Value::make_obj(); p.obj["action"] = mini_json::Value::make_str("stop");
                    post_bot(b.id, "/dig", p);
                }
            }
        }
        EndCard();
    }
    ImGui::EndChild();
}

static void render_subtab_profile(UiState& ui, const BotSnapshot& b, const BackendSnapshot& snap) {
    if (BeginCard("##bot_profile_save", FA_ROTATE "  Profile", ImVec2(520, 0))) {
        bool found_auto_start = false;
        for (const auto& pr : snap.profiles) {
            if (to_lower(pr.username) == to_lower(b.username)) {
                found_auto_start = pr.autoStart;
                break;
            }
        }
        ImGui::Text("Akun: %s (%s:%d)", b.username.c_str(), b.host.c_str(), b.port);
        ImGui::Text("Proxy terpasang: %s", b.proxyLabel.c_str());
        ImGui::Text("Auto-Sell: %s  |  Auto-Pay: %s (%s)",
                    b.autoSell ? "ON" : "OFF",
                    b.autoPay ? "ON" : "OFF",
                    b.autoPayTarget.c_str());
        ImGui::Spacing();
        if (ToggleSwitch("##prof_autostart", &found_auto_start)) {
            auto p = mini_json::Value::make_obj();
            p.obj["username"] = mini_json::Value::make_str(b.username);
            p.obj["host"] = mini_json::Value::make_str(b.host);
            p.obj["port"] = mini_json::Value::make_num(b.port);
            p.obj["version"] = mini_json::Value::make_str(b.version);
            p.obj["offline"] = mini_json::Value::make_bool(b.offline);
            p.obj["proxyId"] = b.proxyId.empty() ? mini_json::Value::make_null() : mini_json::Value::make_str(b.proxyId);
            p.obj["autoStart"] = mini_json::Value::make_bool(found_auto_start);
            p.obj["autoSell"] = mini_json::Value::make_bool(b.autoSell);
            p.obj["autoPay"] = mini_json::Value::make_bool(b.autoPay);
            p.obj["autoPayTarget"] = mini_json::Value::make_str(b.autoPayTarget);
            g_backend.post_async("/api/profiles", p);
            ui.show_toast("Auto-Start profil diperbarui");
        }
        ImGui::SameLine(0, 8);
        ImGui::AlignTextToFramePadding();
        ImGui::Text("Auto-Start");
    }
    EndCard();
}

static void render_subtab_logs(UiState& ui, const BotSnapshot& b) {
    float avail_w = ImGui::GetContentRegionAvail().x;
    float third_w = (avail_w - 12.0f) / 3.0f;

    auto ltab = [&](const char* lbl, int idx) {
        bool act = (ui.logs_subtab == idx);
        ImGui::PushStyleColor(ImGuiCol_Button, act ? g_theme.accent_dim : g_theme.bg_card);
        ImGui::PushStyleColor(ImGuiCol_Text, act ? g_theme.text_primary : g_theme.text_muted);
        if (ImGui::Button(lbl, ImVec2(third_w, 26))) ui.logs_subtab = idx;
        if (act) {
            ImVec2 a = ImGui::GetItemRectMin(), m = ImGui::GetItemRectMax();
            ImGui::GetWindowDrawList()->AddRectFilled(ImVec2(a.x, m.y - 2.0f), m, ImGui::GetColorU32(g_theme.accent));
        }
        ImGui::PopStyleColor(2);
    };
    ltab("All Logs", 0); ImGui::SameLine(0, 6);
    ltab("Server Chat", 1); ImGui::SameLine(0, 6);
    ltab("Packets / Traffic", 2);
    ImGui::Spacing();

    ImGui::AlignTextToFramePadding(); ImGui::Text("Auto scroll");
    ImGui::SameLine(0, 6); ToggleSwitch("##bl_auto", &ui.log_autoscroll);
    ImGui::SameLine(0, 10);
    ImGui::SetNextItemWidth(240);
    ImGui::InputTextWithHint("##bl_filter", "Cari pesan / paket...", ui.log_filter, sizeof(ui.log_filter));
    ImGui::SameLine(0, 6);
    if (SubtleButton("Clear Filter")) ui.log_filter[0] = '\0';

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
                else if (cl.message.find("sukses") != std::string::npos || cl.message.find("$") != std::string::npos) c = g_theme.online;
                ImGui::TextColored(c, "%s%s", cl.is_system ? "[SYS] " : "", cl.message.c_str());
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
    float sw = std::max(100.0f, ImGui::GetContentRegionAvail().x - 74.0f);
    ImGui::SetNextItemWidth(sw);
    bool ent = ImGui::InputTextWithHint("##lsay", "Say atau /command...", ui.logs_say_input, sizeof(ui.logs_say_input), ImGuiInputTextFlags_EnterReturnsTrue);
    ImGui::SameLine(0, 6);
    if (AccentButton("Send", ImVec2(68, 0)) || ent) {
        if (ui.logs_say_input[0]) {
            auto p = mini_json::Value::make_obj(); p.obj["message"] = mini_json::Value::make_str(ui.logs_say_input);
            post_bot(b.id, "/chat", p);
            ui.logs_say_input[0] = '\0';
        }
    }
}

void render_page_bots(UiState& ui, const BackendSnapshot& snap) {
    ImVec2 avail = ImGui::GetContentRegionAvail();
    const float sidebar_w = 264.0f;

    // --- LEFT FLEET SIDEBAR (Lucifer style) ---
    ImGui::PushStyleColor(ImGuiCol_ChildBg, g_theme.bg_sidebar);
    ImGui::PushStyleVar(ImGuiStyleVar_WindowPadding, ImVec2(10, 10));
    if (ImGui::BeginChild("##bots_sidebar", ImVec2(sidebar_w, avail.y), ImGuiChildFlags_Borders)) {
        if (AccentButton(FA_PLUS "  Add bot", ImVec2(-1, 32))) ui.open_add_bot_modal = true;
        ImGui::Spacing();

        ImGui::SetNextItemWidth(sidebar_w - 94.0f);
        ImGui::InputTextWithHint("##bots_filter", "Search bots", ui.fleet_search, sizeof(ui.fleet_search));
        ImGui::SameLine(0, 6);
        if (SubtleButton("Clear", ImVec2(64, 0))) ui.fleet_search[0] = '\0';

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
        if (SubtleButton(sel_count > 0 ? "Clear sel" : "Select all", ImVec2(0, 22))) {
            std::fill(ui.fleet_checked.begin(), ui.fleet_checked.end(), sel_count == 0);
        }
        ImGui::SameLine(0, 8);
        ImGui::TextColored(g_theme.text_muted, "%zu bot(s)", count);
        ImGui::Separator();

        std::string fq = to_lower(ui.fleet_search);
        float list_h = std::max(80.0f, ImGui::GetContentRegionAvail().y - 72.0f);
        if (ImGui::BeginChild("##bot_rows", ImVec2(-1, list_h), 0)) {
            if (count == 0) {
                ImGui::Spacing();
                ImGui::TextColored(g_theme.text_muted, "Belum ada bot aktif");
            }
            for (size_t i = 0; i < count; ++i) {
                const auto& b = snap.bots[i];
                if (!fq.empty() && to_lower(b.username + " " + b.host).find(fq) == std::string::npos) continue;

                bool active = (static_cast<int>(i) == ui.active_bot_idx);
                bool banned = is_banned(b);
                ImGui::PushID(static_cast<int>(i));

                ImVec2 rp = ImGui::GetCursorScreenPos();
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

                if (active) {
                    ImGui::GetWindowDrawList()->AddRectFilled(
                        ImVec2(rp.x + rw - 3.0f, rp.y), ImVec2(rp.x + rw, rp.y + 24.0f),
                        ImGui::GetColorU32(g_theme.accent));
                }

                if (ImGui::BeginPopupContextItem("##bm")) {
                    if (b.status != "spawned" && ImGui::MenuItem("Connect")) post_bot(b.id, "/connect");
                    if (ImGui::MenuItem("Disconnect / Remove")) g_backend.post_async("/api/bot/" + b.id + "/disconnect");
                    ImGui::EndPopup();
                }

                ImGui::PopID();
            }
        }
        ImGui::EndChild();

        ImGui::Separator();
        float half = (sidebar_w - 26.0f) * 0.5f;
        if (SubtleButton("Start all", ImVec2(half, 26))) {
            auto p = mini_json::Value::make_obj(); p.obj["includeAll"] = mini_json::Value::make_bool(true);
            g_backend.post_async("/api/fleet/start-all", p);
            ui.show_toast("Menyalakan semua profil...");
        }
        ImGui::SameLine(0, 6);
        if (SubtleButton("Stop all", ImVec2(half, 26))) {
            g_backend.post_async("/api/fleet/stop-all");
            ui.show_toast("Semua bot diputus");
        }
        ImGui::Spacing();
        if (SubtleButton(FA_TRASH "  Remove bot", ImVec2(-1, 26))) {
            if (sel_count > 0) {
                for (size_t i = 0; i < count; ++i) {
                    if (ui.fleet_checked[i]) g_backend.post_async("/api/bot/" + snap.bots[i].id + "/disconnect");
                }
                std::fill(ui.fleet_checked.begin(), ui.fleet_checked.end(), false);
            } else if (!ui.active_bot_id.empty()) {
                g_backend.post_async("/api/bot/" + ui.active_bot_id + "/disconnect");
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
        sync_bot_edit_buffers(ui, info);

        bool need_ws = (ui.active_top_page == 0 && ui.active_bot_subtab == 1 && ui.world_subtab == 0);
        g_backend.set_focus_bot(info.id, ui.world_y_offset, need_ws);

        // Simple Minimal Header Strip
        float hdr_w = ImGui::GetContentRegionAvail().x;
        float hdr_h = 58.0f;
        ImVec2 hp = ImGui::GetCursorScreenPos();
        ImDrawList* hdl = ImGui::GetWindowDrawList();
        if (ui.art.hero_banner.gl_id != 0) {
            hdl->AddImageRounded(
                ImTextureRef(static_cast<ImTextureID>(ui.art.hero_banner.gl_id)),
                hp, ImVec2(hp.x + hdr_w, hp.y + hdr_h),
                ImVec2(0.0f, 0.0f), ImVec2(1.0f, 1.0f),
                IM_COL32(255, 255, 255, 210), 10.0f
            );
        } else {
            hdl->AddRectFilled(hp, ImVec2(hp.x + hdr_w, hp.y + hdr_h), ImGui::GetColorU32(g_theme.bg_card), 10.0f);
        }
        hdl->AddRect(hp, ImVec2(hp.x + hdr_w, hp.y + hdr_h), ImGui::GetColorU32(g_theme.border), 10.0f);

        if (ui.art.logo.gl_id != 0) {
            ImVec2 mp(hp.x + 10.0f, hp.y + 9.0f);
            hdl->AddImageRounded(
                ImTextureRef(static_cast<ImTextureID>(ui.art.logo.gl_id)),
                mp, ImVec2(mp.x + 40.0f, mp.y + 40.0f),
                ImVec2(0, 0), ImVec2(1, 1),
                IM_COL32(255, 255, 255, 255), 8.0f
            );
        }

        ImGui::SetCursorScreenPos(ImVec2(hp.x + (ui.art.logo.gl_id ? 62.0f : 14.0f), hp.y + 9.0f));
        if (g_fonts.title) ImGui::PushFont(g_fonts.title);
        ImGui::Text("%s", info.username.c_str());
        if (g_fonts.title) ImGui::PopFont();
        ImGui::SameLine(0, 10);
        StatusPill(info.proxyLabel.c_str(), info.proxyId.empty() ? g_theme.text_muted : g_theme.online, g_theme.bg_nav);

        float sw = ImGui::CalcTextSize(info.status.c_str()).x + 28.0f;
        ImGui::SetCursorScreenPos(ImVec2(hp.x + hdr_w - sw - 12.0f, hp.y + 16.0f));
        ImVec4 sc = status_col(info);
        StatusPill(info.status.c_str(), sc, ImVec4(sc.x * 0.2f, sc.y * 0.2f, sc.z * 0.2f, 0.9f));

        ImGui::SetCursorScreenPos(ImVec2(hp.x + (ui.art.logo.gl_id ? 62.0f : 14.0f), hp.y + 34.0f));
        ImGui::TextColored(g_theme.text_muted, "%s:%d  |  %s",
                           info.host.c_str(), info.port, fmt_money(info.soldMoney).c_str());

        ImGui::SetCursorScreenPos(ImVec2(hp.x, hp.y + hdr_h + 8.0f));

        struct SubTab { const char* label; int id; };
        const SubTab subtabs[7] = {
            { FA_HOME "  Main", 0 },
            { FA_GLOBE "  World", 1 },
            { FA_BOX "  Inventory", 2 },
            { FA_USERS "  Players", 3 },
            { FA_GEAR "  Automation", 4 },
            { FA_ROTATE "  Profile", 5 },
            { FA_TERMINAL "  Logs", 6 },
        };
        float tab_w = (ImGui::GetContentRegionAvail().x - 24.0f) / 7.0f;
        for (int i = 0; i < 7; ++i) {
            if (i > 0) ImGui::SameLine(0, 4);
            bool act = (ui.active_bot_subtab == subtabs[i].id);
            ImGui::PushStyleColor(ImGuiCol_Button, act ? g_theme.accent_dim : ImVec4(0, 0, 0, 0));
            ImGui::PushStyleColor(ImGuiCol_Text, act ? g_theme.text_primary : g_theme.text_muted);
            if (ImGui::Button(subtabs[i].label, ImVec2(tab_w, 28))) ui.active_bot_subtab = subtabs[i].id;
            if (act) {
                ImVec2 a = ImGui::GetItemRectMin(), m = ImGui::GetItemRectMax();
                ImGui::GetWindowDrawList()->AddRectFilled(ImVec2(a.x + 12, m.y - 2), ImVec2(m.x - 12, m.y), ImGui::GetColorU32(g_theme.accent));
            }
            ImGui::PopStyleColor(2);
        }
        ImGui::Separator();
        ImGui::Spacing();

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
