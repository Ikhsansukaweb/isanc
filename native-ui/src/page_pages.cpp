#include "app_state.h"
#include "net_client.h"
#include "sfx_engine.h"
#include "theme.h"
#include "win32_clipboard.hpp"
#include "imgui.h"
#include <algorithm>
#include <cctype>
#include <cmath>
#include <cstdio>
#include <cstring>
#include <ctime>
#include <sstream>

static std::string tl(const std::string& s) {
    std::string out = s;
    for (char& c : out) c = static_cast<char>(std::tolower(static_cast<unsigned char>(c)));
    return out;
}

static std::string fmt_money_s(int64_t v) {
    if (v >= 1000000000LL) { char b[32]; std::snprintf(b, sizeof(b), "$ %.2fB", v / 1e9); return b; }
    if (v >= 1000000LL) { char b[32]; std::snprintf(b, sizeof(b), "$ %.2fM", v / 1e6); return b; }
    if (v >= 1000LL) { char b[32]; std::snprintf(b, sizeof(b), "$ %.1fK", v / 1e3); return b; }
    return "$ " + std::to_string(v);
}

static std::string fmt_time_hms(int64_t ms) {
    if (ms <= 0) return "--:--:--";
    std::time_t t = static_cast<std::time_t>(ms / 1000);
    std::tm tm_v{};
#ifdef _WIN32
    localtime_s(&tm_v, &t);
#else
    localtime_r(&t, &tm_v);
#endif
    char buf[16];
    std::snprintf(buf, sizeof(buf), "%02d:%02d:%02d", tm_v.tm_hour, tm_v.tm_min, tm_v.tm_sec);
    return buf;
}

// ========================================================================= //
// Modal: Add Bot (Single Bot | Saved Profiles | Bulk Import)
// ========================================================================= //
void render_add_bot_modal(UiState& ui, const BackendSnapshot& snap) {
    if (ui.open_add_bot_modal) {
        ImGui::OpenPopup("Add bot##isanc_add_modal");
        ui.open_add_bot_modal = false;
    }

    ImVec2 center = ImGui::GetMainViewport()->GetCenter();
    ImGui::SetNextWindowPos(center, ImGuiCond_Appearing, ImVec2(0.5f, 0.5f));
    ImGui::SetNextWindowSize(ImVec2(540, 565), ImGuiCond_Appearing);

    if (ImGui::BeginPopupModal("Add bot##isanc_add_modal", nullptr, ImGuiWindowFlags_NoResize)) {
        if (ImGui::BeginTabBar("##add_tabs")) {
            if (ImGui::BeginTabItem("Single Bot")) {
                ImGui::Spacing();
                ImGui::TextColored(g_theme.text_muted, "Label");
                ImGui::SetNextItemWidth(-1); ImGui::InputText("##ab_lbl", ui.add_label, sizeof(ui.add_label));
                if (ImGui::BeginTable("##ab_hp", 2, ImGuiTableFlags_SizingStretchProp)) {
                    ImGui::TableSetupColumn("##h", ImGuiTableColumnFlags_WidthStretch, 0.72f);
                    ImGui::TableSetupColumn("##p", ImGuiTableColumnFlags_WidthStretch, 0.28f);
                    ImGui::TableNextRow();
                    ImGui::TableNextColumn(); ImGui::TextColored(g_theme.text_muted, "Host"); ImGui::SetNextItemWidth(-1); ImGui::InputText("##ab_h", ui.add_host, sizeof(ui.add_host));
                    ImGui::TableNextColumn(); ImGui::TextColored(g_theme.text_muted, "Port"); ImGui::SetNextItemWidth(-1); ImGui::InputInt("##ab_p", &ui.add_port, 0, 0);
                    ImGui::EndTable();
                }
                if (ImGui::BeginTable("##ab_uv", 2, ImGuiTableFlags_SizingStretchProp)) {
                    ImGui::TableSetupColumn("##u", ImGuiTableColumnFlags_WidthStretch, 0.65f);
                    ImGui::TableSetupColumn("##v", ImGuiTableColumnFlags_WidthStretch, 0.35f);
                    ImGui::TableNextRow();
                    ImGui::TableNextColumn(); ImGui::TextColored(g_theme.text_muted, "Username"); ImGui::SetNextItemWidth(-1); ImGui::InputTextWithHint("##ab_u", "e.g. Isan5", ui.add_user, sizeof(ui.add_user));
                    ImGui::TableNextColumn(); ImGui::TextColored(g_theme.text_muted, "Version"); ImGui::SetNextItemWidth(-1); ImGui::InputText("##ab_v", ui.add_version, sizeof(ui.add_version));
                    ImGui::EndTable();
                }
                ImGui::Checkbox("Offline Mode##ab_off", &ui.add_offline);

                if (!ui.add_offline) {
                    ImGui::Spacing();
                    ImGui::TextColored(g_theme.accent_hover, FA_KEY "  Account Token JSON (Optional)");
                    if (g_fonts.mono) ImGui::PushFont(g_fonts.mono);
                    ImGui::InputTextMultiline("##ab_tok", ui.add_token_buf, sizeof(ui.add_token_buf), ImVec2(-1, 58.0f));
                    if (g_fonts.mono) ImGui::PopFont();
                    if (ImGui::BeginTable("##ab_tbtns", 2, ImGuiTableFlags_SizingStretchSame)) {
                        ImGui::TableNextRow();
                        ImGui::TableNextColumn();
                        if (SubtleButton("Paste Token##ab_pt", ImVec2(-1, 26))) {
                            if (isanc_clip::paste_into_buffer(ui.add_token_buf, sizeof(ui.add_token_buf), false)) {
                                g_sfx.play(SfxKind::Click);
                            }
                        }
                        ImGui::TableNextColumn();
                        if (SubtleButton("Clear##ab_ct", ImVec2(-1, 26))) {
                            ui.add_token_buf[0] = '\0';
                        }
                        ImGui::EndTable();
                    }
                }

                ImGui::Separator();
                std::string px_preview = "Direct";
                if (ui.add_proxy_combo > 0 && ui.add_proxy_combo <= static_cast<int>(snap.proxies.size())) {
                    const auto& px = snap.proxies[ui.add_proxy_combo - 1];
                    px_preview = px.host + ":" + std::to_string(px.port) + " (" + px.status + ")";
                }
                ImGui::TextColored(g_theme.text_muted, "SOCKS5 Proxy");
                ImGui::SetNextItemWidth(-1);
                if (ImGui::BeginCombo("##ab_px", px_preview.c_str())) {
                    if (ImGui::Selectable("Direct", ui.add_proxy_combo == 0)) ui.add_proxy_combo = 0;
                    for (int i = 0; i < static_cast<int>(snap.proxies.size()); ++i) {
                        const auto& px = snap.proxies[i];
                        std::string lbl = px.host + ":" + std::to_string(px.port) + " [" + px.status + "]";
                        if (ImGui::Selectable(lbl.c_str(), ui.add_proxy_combo == i + 1)) ui.add_proxy_combo = i + 1;
                    }
                    ImGui::EndCombo();
                }

                ImGui::Checkbox("Auto-Sell##ab_as", &ui.add_autosell); ImGui::SameLine(0, 18);
                ImGui::Checkbox("Auto-Pay##ab_ap", &ui.add_autopay);
                ImGui::TextColored(g_theme.text_muted, "Auto-Pay Target");
                ImGui::SetNextItemWidth(-1);
                ImGui::InputText("##ab_apt", ui.add_autopay_target, sizeof(ui.add_autopay_target));

                ImGui::Spacing();
                if (ImGui::BeginTable("##ab_act", 2, ImGuiTableFlags_SizingStretchSame)) {
                    ImGui::TableNextRow();
                    ImGui::TableNextColumn();
                    if (SubtleButton("Cancel##ab_c", ImVec2(-1, 32))) ImGui::CloseCurrentPopup();
                    ImGui::TableNextColumn();
                    if (AccentButton(FA_PLAY "  Connect Bot", ImVec2(-1, 32))) {
                        if (ui.add_user[0] && ui.add_host[0]) {
                            auto p = mini_json::Value::make_obj();
                            p.obj["name"] = mini_json::Value::make_str(ui.add_label);
                            p.obj["host"] = mini_json::Value::make_str(ui.add_host);
                            p.obj["port"] = mini_json::Value::make_num(ui.add_port > 0 ? ui.add_port : 19132);
                            p.obj["username"] = mini_json::Value::make_str(ui.add_user);
                            p.obj["version"] = mini_json::Value::make_str(ui.add_version);
                            p.obj["offline"] = mini_json::Value::make_bool(ui.add_offline);
                            p.obj["autoSell"] = mini_json::Value::make_bool(ui.add_autosell);
                            p.obj["autoPay"] = mini_json::Value::make_bool(ui.add_autopay);
                            p.obj["autoPayTarget"] = mini_json::Value::make_str(ui.add_autopay_target);
                            if (!ui.add_offline && ui.add_token_buf[0]) {
                                p.obj["accountToken"] = mini_json::Value::make_str(ui.add_token_buf);
                            }
                            if (ui.add_proxy_combo > 0 && ui.add_proxy_combo <= static_cast<int>(snap.proxies.size())) {
                                p.obj["proxyId"] = mini_json::Value::make_str(snap.proxies[ui.add_proxy_combo - 1].id);
                            }
                            g_backend.post_async("/api/bot/connect", p, [&ui](const HttpResponse& r) {
                                if (!r.ok) {
                                    ui.show_toast(r.error.empty() ? "Failed to add bot" : r.error.c_str());
                                }
                            });
                            ui.add_token_buf[0] = '\0';
                            ui.show_toast("Connecting bot...");
                            ImGui::CloseCurrentPopup();
                        } else {
                            ui.show_toast("Username & Host are required");
                        }
                    }
                    ImGui::EndTable();
                }
                ImGui::EndTabItem();
            }

            if (ImGui::BeginTabItem("Saved Profiles")) {
                ImGui::Spacing();
                if (snap.profiles.empty()) {
                    ImGui::TextColored(g_theme.text_muted, "No saved profiles.");
                } else {
                    float h = std::max(140.0f, ImGui::GetContentRegionAvail().y - 44.0f);
                    if (ImGui::BeginTable("##prof_pick", 3, ImGuiTableFlags_BordersInnerH | ImGuiTableFlags_RowBg | ImGuiTableFlags_ScrollY, ImVec2(-1, h))) {
                        ImGui::TableSetupColumn("Account", ImGuiTableColumnFlags_WidthStretch);
                        ImGui::TableSetupColumn("Server", ImGuiTableColumnFlags_WidthFixed, 160);
                        ImGui::TableSetupColumn("Action", ImGuiTableColumnFlags_WidthFixed, 108);
                        ImGui::TableHeadersRow();
                        for (size_t i = 0; i < snap.profiles.size(); ++i) {
                            const auto& pr = snap.profiles[i];
                            ImGui::TableNextRow();
                            ImGui::TableNextColumn(); ImGui::Text("%s", pr.username.c_str());
                            ImGui::TableNextColumn(); ImGui::TextColored(g_theme.text_muted, "%s:%d", pr.host.c_str(), pr.port);
                            ImGui::TableNextColumn();
                            ImGui::PushID(static_cast<int>(i));
                            if (AccentButton("Connect", ImVec2(96, 26))) {
                                auto p = mini_json::Value::make_obj();
                                p.obj["host"] = mini_json::Value::make_str(pr.host);
                                p.obj["port"] = mini_json::Value::make_num(pr.port);
                                p.obj["username"] = mini_json::Value::make_str(pr.username);
                                p.obj["version"] = mini_json::Value::make_str(pr.version);
                                p.obj["offline"] = mini_json::Value::make_bool(pr.offline);
                                if (!pr.proxyId.empty()) p.obj["proxyId"] = mini_json::Value::make_str(pr.proxyId);
                                g_backend.post_async("/api/bot/connect", p);
                                ui.show_toast("Connecting profile...");
                                ImGui::CloseCurrentPopup();
                            }
                            ImGui::PopID();
                        }
                        ImGui::EndTable();
                    }
                }
                if (SubtleButton("Close##pr_c", ImVec2(-1, 30))) ImGui::CloseCurrentPopup();
                ImGui::EndTabItem();
            }

            if (ImGui::BeginTabItem("Bulk Import")) {
                ImGui::Spacing();
                ImGui::InputTextMultiline("##bulk_acc", ui.bulk_accounts_buf, sizeof(ui.bulk_accounts_buf), ImVec2(-1, 310));
                ImGui::Spacing();
                if (ImGui::BeginTable("##bk_btns", 2, ImGuiTableFlags_SizingStretchSame)) {
                    ImGui::TableNextRow();
                    ImGui::TableNextColumn();
                    if (SubtleButton("Cancel##bk_c", ImVec2(-1, 30))) ImGui::CloseCurrentPopup();
                    ImGui::TableNextColumn();
                    if (AccentButton("Connect All##bk_go", ImVec2(-1, 30))) {
                        std::stringstream ss(ui.bulk_accounts_buf);
                        std::string ln;
                        int queued = 0;
                        while (std::getline(ss, ln)) {
                            if (ln.empty()) continue;
                            std::stringstream ls(ln);
                            std::string user, hp, px;
                            std::getline(ls, user, '|');
                            std::getline(ls, hp, '|');
                            std::getline(ls, px, '|');
                            if (user.empty()) continue;
                            std::string h = hp.empty() ? "Donutsmp.net" : hp;
                            int pt = 19132;
                            auto cpos = h.rfind(':');
                            if (cpos != std::string::npos) {
                                pt = std::atoi(h.substr(cpos + 1).c_str());
                                h = h.substr(0, cpos);
                            }
                            auto p = mini_json::Value::make_obj();
                            p.obj["username"] = mini_json::Value::make_str(user);
                            p.obj["host"] = mini_json::Value::make_str(h);
                            p.obj["port"] = mini_json::Value::make_num(pt > 0 ? pt : 19132);
                            p.obj["version"] = mini_json::Value::make_str(ui.add_version);
                            if (!px.empty()) p.obj["proxySpec"] = mini_json::Value::make_str(px);
                            g_backend.post_async("/api/bot/connect", p);
                            queued++;
                        }
                        char msg[64]; std::snprintf(msg, sizeof(msg), "%d accounts queued", queued);
                        ui.show_toast(msg);
                        ui.bulk_accounts_buf[0] = '\0';
                        ImGui::CloseCurrentPopup();
                    }
                    ImGui::EndTable();
                }
                ImGui::EndTabItem();
            }
            ImGui::EndTabBar();
        }
        ImGui::EndPopup();
    }
}

// ========================================================================= //
// Page: List (Fleet Overview)
// ========================================================================= //
void render_page_list(UiState& ui, const BackendSnapshot& snap) {
    size_t count = snap.bots.size();
    size_t online_cnt = 0;
    int64_t session_sold = 0;
    for (const auto& b : snap.bots) {
        if (b.status == "spawned") online_cnt++;
        session_sold += b.soldMoney;
    }

    if (BeginCard("FleetOverview", FA_LIST "  Fleet", ImGui::GetContentRegionAvail())) {
        char sb[64];
        std::snprintf(sb, sizeof(sb), "Online: %zu", online_cnt);
        StatusPill(sb, g_theme.online, ImVec4(0.08f, 0.22f, 0.16f, 1.0f));
        ImGui::SameLine(0, 8);
        std::snprintf(sb, sizeof(sb), "Offline: %zu", count - online_cnt);
        StatusPill(sb, g_theme.text_muted, g_theme.bg_input);
        ImGui::SameLine(0, 8);
        std::snprintf(sb, sizeof(sb), "Profiles: %zu", snap.profiles.size());
        StatusPill(sb, g_theme.text_primary, g_theme.bg_input);
        ImGui::SameLine(0, 8);
        StatusPill(("Session Sold: " + fmt_money_s(session_sold)).c_str(), g_theme.online, ImVec4(0.08f, 0.22f, 0.16f, 1.0f));

        ImGui::Spacing();
        ImGui::SetNextItemWidth(220);
        ImGui::InputTextWithHint("##fl_s", "Search username / host...", ui.fleet_search, sizeof(ui.fleet_search));
        ImGui::SameLine(0, 10);
        ImGui::AlignTextToFramePadding(); ImGui::Text("Online only");
        ImGui::SameLine(0, 6); ToggleSwitch("##fl_on", &ui.fleet_online_only);
        ImGui::SameLine(0, 12);
        if (AccentButton(FA_PLUS "  Add Bot", ImVec2(110, 28))) ui.open_add_bot_modal = true;
        ImGui::SameLine(0, 6);
        if (SubtleButton("Start All", ImVec2(92, 28))) {
            auto p = mini_json::Value::make_obj(); p.obj["includeAll"] = mini_json::Value::make_bool(true);
            g_backend.post_async("/api/fleet/start-all", p);
        }
        ImGui::SameLine(0, 6);
        if (SubtleButton("Stop All", ImVec2(92, 28))) g_backend.post_async("/api/fleet/stop-all");
        ImGui::SameLine(0, 6);
        if (SubtleButton("Auto-Assign Proxies", ImVec2(156, 28))) {
            auto p = mini_json::Value::make_obj();
            p.obj["maxPerIp"] = mini_json::Value::make_num(std::max(1, snap.appConfig.maxBotsPerProxy));
            g_backend.post_async("/api/proxies/auto-assign", p);
            ui.show_toast("Proxies assigned across fleet");
        }

        ImGui::Spacing();
        if (count == 0) {
            ImGui::TextColored(g_theme.text_muted, "No active bots.");
        } else if (ImGui::BeginTable("##fleet_tbl", 9,
                ImGuiTableFlags_BordersInnerH | ImGuiTableFlags_RowBg | ImGuiTableFlags_ScrollY | ImGuiTableFlags_Resizable,
                ImGui::GetContentRegionAvail())) {
            ImGui::TableSetupColumn("Account", ImGuiTableColumnFlags_WidthStretch);
            ImGui::TableSetupColumn("Server", ImGuiTableColumnFlags_WidthFixed, 150);
            ImGui::TableSetupColumn("Status", ImGuiTableColumnFlags_WidthFixed, 115);
            ImGui::TableSetupColumn("Proxy", ImGuiTableColumnFlags_WidthFixed, 160);
            ImGui::TableSetupColumn("Ping", ImGuiTableColumnFlags_WidthFixed, 78);
            ImGui::TableSetupColumn("HP / Food", ImGuiTableColumnFlags_WidthFixed, 108);
            ImGui::TableSetupColumn("AutoSell", ImGuiTableColumnFlags_WidthFixed, 88);
            ImGui::TableSetupColumn("AutoPay", ImGuiTableColumnFlags_WidthFixed, 110);
            ImGui::TableSetupColumn("Sold", ImGuiTableColumnFlags_WidthFixed, 106);
            ImGui::TableHeadersRow();

            std::string q = tl(ui.fleet_search);
            for (size_t i = 0; i < count; ++i) {
                const auto& b = snap.bots[i];
                if (ui.fleet_online_only && b.status != "spawned") continue;
                if (!q.empty() && tl(b.username + " " + b.host).find(q) == std::string::npos) continue;

                ImGui::TableNextRow();
                ImGui::TableNextColumn();
                if (ImGui::Selectable((b.username + "##flr" + std::to_string(i)).c_str(),
                                      b.id == ui.active_bot_id, ImGuiSelectableFlags_SpanAllColumns)) {
                    ui.active_bot_idx = static_cast<int>(i);
                    ui.active_bot_id = b.id;
                    ui.active_top_page = 0;
                }
                ImGui::TableNextColumn(); ImGui::Text("%s:%d", b.host.c_str(), b.port);
                ImGui::TableNextColumn();
                ImGui::TextColored(b.status == "spawned" ? g_theme.online : g_theme.text_muted, "%s", b.status.c_str());
                ImGui::TableNextColumn(); ImGui::Text("%s", b.proxyLabel.c_str());
                ImGui::TableNextColumn();
                if (b.pingMs >= 0) ImGui::Text("%d ms", b.pingMs);
                else ImGui::TextColored(g_theme.text_muted, "-");
                ImGui::TableNextColumn(); ImGui::Text("%.0f / %.0f", b.health, b.food);
                ImGui::TableNextColumn();
                ImGui::TextColored(b.autoSell ? g_theme.online : g_theme.text_muted, b.autoSell ? "ON" : "OFF");
                ImGui::TableNextColumn();
                ImGui::Text("%s", b.autoPay ? b.autoPayTarget.c_str() : "OFF");
                ImGui::TableNextColumn();
                ImGui::TextColored(g_theme.online, "%s", fmt_money_s(b.soldMoney).c_str());
            }
            ImGui::EndTable();
        }
    }
    EndCard();
}

// ========================================================================= //
// Page: Executor (ISANC Rhai User Scripting API)
// ========================================================================= //
void render_page_executor(UiState& ui, const BackendSnapshot& snap) {
    static const char* kTemplateNames[4] = {
        "Patrol & Sprint",
        "Vitals & Totem Guard",
        "Area Block Scanner",
        "Team Co-op Helper"
    };
    static const char* kTemplates[4] = {
        "// ISANC Rhai Script: Patrol & Sprint\n"
        "log(\"Starting patrol on \" + BOT_NAME);\n"
        "sprint(true);\n"
        "let sx = pos_x();\n"
        "let sy = pos_y();\n"
        "let sz = pos_z();\n"
        "while !is_aborted() {\n"
        "    walk_to(sx + 8.0, sy, sz);\n"
        "    sleep(2500);\n"
        "    walk_to(sx, sy, sz);\n"
        "    sleep(2500);\n"
        "}\n",

        "// ISANC Rhai Script: Vitals & Totem Watch\n"
        "log(\"Vitals Guard armed for \" + BOT_NAME);\n"
        "while !is_aborted() {\n"
        "    if health() < 12.0 && offhand_name() != \"totem_of_undying\" {\n"
        "        let t = find_item(\"totem\");\n"
        "        if t >= 0 { swap_slots(\"hotbar_and_inventory\", t, \"offhand\", 1); }\n"
        "        notify(\"Low HP\", BOT_NAME + \" HP=\" + health());\n"
        "    }\n"
        "    if food() < 15.0 { eat(); }\n"
        "    sleep(1000);\n"
        "}\n",

        "// ISANC Rhai Script: Nearby Block Scanner\n"
        "let bx = pos_x().to_int();\n"
        "let by = pos_y().to_int() - 2;\n"
        "let bz = pos_z().to_int();\n"
        "log(\"Floor block under bot: \" + block_at(bx, by, bz));\n"
        "log(\"Nearby players: \" + players_count() + \" nearest=\" + nearest_player());\n"
        "log(\"Mobs tracked: \" + entities_count() + \" diamonds=\" + inv_count(\"diamond\"));\n",

        "// ISANC Rhai Script: Team Coordinator Example\n"
        "let my_slot = team_join(\"custom_squad\");\n"
        "let total = team_total(\"custom_squad\");\n"
        "log(BOT_NAME + \" joined team slot #\" + (my_slot + 1) + \" / \" + total);\n"
        "if team_claim(\"custom_squad\", pos_x().to_int(), pos_y().to_int(), pos_z().to_int()) {\n"
        "    log(\"Claimed sector cleanly!\");\n"
        "}\n"
    };

    if (!ui.script_loaded_once) {
        if (!snap.scripts.empty()) {
            std::snprintf(ui.script_name, sizeof(ui.script_name), "%s", snap.scripts[0].name.c_str());
            std::snprintf(ui.script_code, sizeof(ui.script_code), "%s", snap.scripts[0].content.c_str());
        } else {
            std::snprintf(ui.script_name, sizeof(ui.script_name), "patrol.rhai");
            std::snprintf(ui.script_code, sizeof(ui.script_code), "%s", kTemplates[0]);
        }
        ui.script_loaded_once = true;
    }

    ImVec2 avail = ImGui::GetContentRegionAvail();
    float left_w = std::clamp(avail.x * 0.20f, sc(168.0f), sc(230.0f));
    bool show_docs = ui.show_script_api_docs && avail.x >= sc(860.0f);
    float docs_w = show_docs ? std::clamp(avail.x * 0.25f, sc(210.0f), sc(280.0f)) : 0.0f;
    float mid_w = avail.x - left_w - sc(10.0f) - (show_docs ? (docs_w + sc(10.0f)) : 0.0f);
    float btn_h = sc(28.0f);

    if (BeginCard("##ex_scripts", FA_CODE "  Scripts", ImVec2(left_w, avail.y))) {
        ImGui::SetNextItemWidth(-1);
        ImGui::InputTextWithHint("##sc_f", "Filter...", ui.script_filter, sizeof(ui.script_filter));
        ImGui::Spacing();

        float tbl_h = std::max(sc(80.0f), ImGui::GetContentRegionAvail().y - sc(108.0f));
        std::string fq = tl(ui.script_filter);
        if (ImGui::BeginTable("##sc_tbl", 2, ImGuiTableFlags_BordersInnerH | ImGuiTableFlags_RowBg | ImGuiTableFlags_ScrollY, ImVec2(-1, tbl_h))) {
            ImGui::TableSetupColumn("File", ImGuiTableColumnFlags_WidthStretch);
            ImGui::TableSetupColumn("State", ImGuiTableColumnFlags_WidthFixed, sc(52.0f));
            ImGui::TableHeadersRow();
            for (const auto& f : snap.scripts) {
                if (!fq.empty() && tl(f.name).find(fq) == std::string::npos) continue;
                bool sel = (std::strcmp(ui.script_name, f.name.c_str()) == 0);
                ImGui::TableNextRow();
                ImGui::TableNextColumn();
                if (ImGui::Selectable(f.name.c_str(), sel, ImGuiSelectableFlags_SpanAllColumns)) {
                    std::snprintf(ui.script_name, sizeof(ui.script_name), "%s", f.name.c_str());
                    std::snprintf(ui.script_code, sizeof(ui.script_code), "%s", f.content.c_str());
                }
                ImGui::TableNextColumn();
                bool is_r = snap.scriptRunning && snap.runningScriptName == f.name;
                ImGui::TextColored(is_r ? g_theme.online : g_theme.text_muted, is_r ? "run" : "ok");
            }
            ImGui::EndTable();
        }

        ImGui::Separator();
        ImGui::TextColored(g_theme.text_muted, "Templates");
        ImGui::SetNextItemWidth(-1);
        if (ImGui::Combo("##sc_tmpl", &ui.script_template_idx, kTemplateNames, 4)) {
            std::snprintf(ui.script_code, sizeof(ui.script_code), "%s", kTemplates[std::clamp(ui.script_template_idx, 0, 3)]);
            ui.show_toast("Template loaded into editor");
        }
        ImGui::SetNextItemWidth(std::max(sc(60.0f), ImGui::GetContentRegionAvail().x - sc(64.0f)));
        ImGui::InputTextWithHint("##new_sc", "bot.rhai", ui.script_new_name, sizeof(ui.script_new_name));
        ImGui::SameLine(0, sc(5.0f));
        if (SubtleButton("New", ImVec2(sc(58.0f), btn_h)) && ui.script_new_name[0]) {
            std::string nm = ui.script_new_name;
            if (nm.find('.') == std::string::npos) nm += ".rhai";
            const char* tmpl = kTemplates[std::clamp(ui.script_template_idx, 0, 3)];
            std::snprintf(ui.script_name, sizeof(ui.script_name), "%s", nm.c_str());
            std::snprintf(ui.script_code, sizeof(ui.script_code), "%s", tmpl);
            auto p = mini_json::Value::make_obj();
            p.obj["name"] = mini_json::Value::make_str(nm);
            p.obj["content"] = mini_json::Value::make_str(tmpl);
            g_backend.post_async("/api/scripts", p);
            ui.script_new_name[0] = '\0';
        }
    }
    EndCard();

    ImGui::SameLine(0, sc(10.0f));

    if (BeginCard("##ex_editor", FA_TERMINAL "  ISANC Scripting API (Rhai)", ImVec2(mid_w, avail.y))) {
        if (!snap.scriptRunning) {
            if (AccentButton(FA_PLAY " Run", ImVec2(sc(76.0f), btn_h))) {
                std::string bid;
                if (!snap.bots.empty()) {
                    ui.script_target_bot = std::clamp(ui.script_target_bot, 0, static_cast<int>(snap.bots.size()) - 1);
                    bid = snap.bots[ui.script_target_bot].id;
                }
                auto p = mini_json::Value::make_obj();
                p.obj["botId"] = mini_json::Value::make_str(bid);
                p.obj["code"] = mini_json::Value::make_str(ui.script_code);
                p.obj["name"] = mini_json::Value::make_str(ui.script_name);
                g_backend.post_async("/api/scripts/run", p);
            }
        } else {
            if (SubtleButton(FA_STOP " Stop", ImVec2(sc(76.0f), btn_h))) {
                g_backend.post_async("/api/scripts/stop");
            }
        }
        ImGui::SameLine(0, sc(5.0f));
        if (SubtleButton("Save", ImVec2(sc(64.0f), btn_h))) {
            auto p = mini_json::Value::make_obj();
            p.obj["name"] = mini_json::Value::make_str(ui.script_name);
            p.obj["content"] = mini_json::Value::make_str(ui.script_code);
            g_backend.post_async("/api/scripts", p);
            ui.show_toast("Script saved");
        }
        ImGui::SameLine(0, sc(5.0f));
        if (SubtleButton("Del", ImVec2(sc(54.0f), btn_h))) {
            g_backend.del_async(std::string("/api/scripts/") + ui.script_name);
            ui.show_toast("Script deleted");
        }
        ImGui::SameLine(0, sc(5.0f));
        if (SubtleButton(ui.show_script_api_docs ? "Hide API" : "API Docs", ImVec2(sc(78.0f), btn_h))) {
            ui.show_script_api_docs = !ui.show_script_api_docs;
        }
        ImGui::SameLine(0, sc(8.0f));
        std::string cur_b = snap.bots.empty() ? "None" : snap.bots[std::clamp(ui.script_target_bot, 0, static_cast<int>(snap.bots.size()) - 1)].username;
        ImGui::SetNextItemWidth(std::max(sc(96.0f), ImGui::GetContentRegionAvail().x));
        if (ImGui::BeginCombo("##ex_bot", cur_b.c_str())) {
            for (int i = 0; i < static_cast<int>(snap.bots.size()); ++i) {
                if (ImGui::Selectable(snap.bots[i].username.c_str(), ui.script_target_bot == i)) ui.script_target_bot = i;
            }
            ImGui::EndCombo();
        }

        ImGui::Spacing();
        float body_h = ImGui::GetContentRegionAvail().y;
        if (g_fonts.mono) ImGui::PushFont(g_fonts.mono);
        ImGui::InputTextMultiline("##ex_code", ui.script_code, sizeof(ui.script_code),
                                  ImVec2(-1, body_h * 0.62f), ImGuiInputTextFlags_AllowTabInput);
        if (g_fonts.mono) ImGui::PopFont();

        ImGui::Spacing();
        ImGui::TextColored(g_theme.text_muted, "Output %s",
                           snap.scriptRunning ? ("(" + snap.runningScriptName + " -> " + snap.runningScriptBot + ")").c_str() : "");
        ImGui::PushStyleColor(ImGuiCol_ChildBg, ImVec4(0.031f, 0.035f, 0.047f, 1.0f));
        if (ImGui::BeginChild("##ex_out", ImGui::GetContentRegionAvail(), ImGuiChildFlags_Borders)) {
            if (g_fonts.mono) ImGui::PushFont(g_fonts.mono);
            for (const auto& lg : snap.scriptLogs) {
                ImVec4 c = (lg.level == "error" || lg.level == "ERROR") ? g_theme.danger
                         : ((lg.level == "warn" || lg.level == "WARN") ? g_theme.warning : g_theme.text_primary);
                ImGui::TextColored(c, "[%s] [%s] %s", fmt_time_hms(lg.at).c_str(), lg.level.c_str(), lg.message.c_str());
            }
            if (g_fonts.mono) ImGui::PopFont();
        }
        ImGui::EndChild();
        ImGui::PopStyleColor();
    }
    EndCard();

    if (show_docs) {
        ImGui::SameLine(0, sc(10.0f));
        if (BeginCard("##ex_api_docs", FA_KEY "  API Reference", ImVec2(docs_w, avail.y))) {
            if (ImGui::BeginChild("##api_doc_scroll", ImGui::GetContentRegionAvail(), 0)) {
                auto sec = [&](const char* title, const char* body) {
                    if (g_fonts.semibold) ImGui::PushFont(g_fonts.semibold);
                    ImGui::TextColored(g_theme.accent_hover, "%s", title);
                    if (g_fonts.semibold) ImGui::PopFont();
                    if (g_fonts.mono) ImGui::PushFont(g_fonts.mono);
                    ImGui::TextWrapped("%s", body);
                    if (g_fonts.mono) ImGui::PopFont();
                    ImGui::Spacing();
                };
                sec("Bot State", "BOT_NAME, BOT_ID\npos_x() pos_y() pos_z()\nyaw() pitch() status()\nhealth() food()\nis_sprinting() is_sneaking()\nis_on_ground() is_aborted()");
                sec("World & Entities", "block_at(x, y, z)\nis_solid(x, y, z)\nplayers_count()\nnearest_player()\nentities_count()");
                sec("Inventory", "inv_count(\"item\")\nfind_item(\"item\")\noffhand_name()\nselect_slot(0..8)\nswap_slots(z1,s1,z2,s2)\ndrop_slot(slot, count)\nopen_container(x,y,z)\nclick_container(slot)\nclose_container()");
                sec("Control & Actions", "chat(msg) / cmd(\"/bal\")\nwalk_to(x, y, z)\nmove_dir(dir, on)\nsprint(on) / sneak(on)\njump() / look(yaw, pitch)\nbreak_block(x, y, z)\nplace_block() / attack()\ninteract() / eat()");
                sec("Automation & Team", "set_auto_sell(on, mode)\nstart_quarry(mode,len,tm)\nstart_autobuild(team)\nstop_all()\nteam_join(group)\nteam_slot(g) team_total(g)\nteam_claim(g, x, y, z)\nnotify(title, msg)\nsleep(ms) / log(msg)");
            }
            ImGui::EndChild();
        }
        EndCard();
    }
}

// ========================================================================= //
// Page: Proxy (SOCKS5 UDP Pool)
// ========================================================================= //
void render_page_proxy(UiState& ui, const BackendSnapshot& snap) {
    if (BeginCard("ProxyPoolCard", FA_GLOBE "  Proxy", ImGui::GetContentRegionAvail())) {
        ImGui::SetNextItemWidth(240);
        bool enter_add = ImGui::InputTextWithHint("##px_entry", "host:port[:user[:password]]", ui.proxy_input, sizeof(ui.proxy_input), ImGuiInputTextFlags_EnterReturnsTrue);
        ImGui::SameLine(0, 6);
        if (AccentButton("Add Proxy", ImVec2(100, 28)) || enter_add) {
            if (ui.proxy_input[0]) {
                auto p = mini_json::Value::make_obj(); p.obj["spec"] = mini_json::Value::make_str(ui.proxy_input);
                g_backend.post_async("/api/proxies", p);
                ui.proxy_input[0] = '\0';
                ui.show_toast("Proxy added");
            }
        }
        ImGui::SameLine(0, 6);
        if (SubtleButton("Paste List", ImVec2(96, 28))) {
            ui.open_proxy_paste_modal = true;
            ImGui::OpenPopup("Import SOCKS5 Proxies##px_paste");
        }
        ImGui::SameLine(0, 6);
        if (SubtleButton("Test All", ImVec2(88, 28))) {
            g_backend.post_async("/api/proxies/test-all");
            ui.show_toast("Testing all proxies...");
        }
        ImGui::SameLine(0, 6);
        if (SubtleButton("Remove Dead", ImVec2(114, 28))) {
            g_backend.post_async("/api/proxies/remove-dead");
            ui.show_toast("Dead proxies removed");
        }
        ImGui::SameLine(0, 6);
        if (SubtleButton("Auto-Assign", ImVec2(108, 28))) {
            auto p = mini_json::Value::make_obj(); p.obj["maxPerIp"] = mini_json::Value::make_num(std::max(1, snap.appConfig.maxBotsPerProxy));
            g_backend.post_async("/api/proxies/auto-assign", p);
            ui.show_toast("Auto-assign complete");
        }
        ImGui::SameLine(0, 10);
        ImGui::SetNextItemWidth(130);
        ImGui::InputTextWithHint("##px_f", "Filter...", ui.proxy_filter, sizeof(ui.proxy_filter));
        ImGui::SameLine(0, 8);
        ImGui::Checkbox("Show Passwords", &ui.proxy_show_pass);

        if (ImGui::BeginPopupModal("Import SOCKS5 Proxies##px_paste", nullptr, ImGuiWindowFlags_AlwaysAutoResize)) {
            ImGui::InputTextMultiline("##px_bulk", ui.proxy_paste_buf, sizeof(ui.proxy_paste_buf), ImVec2(480, 200));
            ImGui::Spacing();
            if (ImGui::BeginTable("##pxm_btns", 2, ImGuiTableFlags_SizingStretchSame)) {
                ImGui::TableNextRow();
                ImGui::TableNextColumn();
                if (SubtleButton("Cancel", ImVec2(-1, 30))) ImGui::CloseCurrentPopup();
                ImGui::TableNextColumn();
                if (AccentButton("Import", ImVec2(-1, 30))) {
                    auto p = mini_json::Value::make_obj(); p.obj["list"] = mini_json::Value::make_str(ui.proxy_paste_buf);
                    g_backend.post_async("/api/proxies/bulk", p);
                    ui.proxy_paste_buf[0] = '\0';
                    ui.show_toast("Proxies imported");
                    ImGui::CloseCurrentPopup();
                }
                ImGui::EndTable();
            }
            ImGui::EndPopup();
        }

        ImGui::Spacing();
        if (snap.proxies.empty()) {
            ImGui::TextColored(g_theme.text_muted, "No proxies added.");
        } else if (ImGui::BeginTable("##px_tbl", 8,
                ImGuiTableFlags_BordersInnerH | ImGuiTableFlags_RowBg | ImGuiTableFlags_ScrollY,
                ImGui::GetContentRegionAvail())) {
            ImGui::TableSetupColumn("IP / Host", ImGuiTableColumnFlags_WidthStretch);
            ImGui::TableSetupColumn("Port", ImGuiTableColumnFlags_WidthFixed, 72);
            ImGui::TableSetupColumn("UDP Check", ImGuiTableColumnFlags_WidthFixed, 155);
            ImGui::TableSetupColumn("Username", ImGuiTableColumnFlags_WidthFixed, 105);
            ImGui::TableSetupColumn("Password", ImGuiTableColumnFlags_WidthFixed, 96);
            ImGui::TableSetupColumn("Latency", ImGuiTableColumnFlags_WidthFixed, 84);
            ImGui::TableSetupColumn("Assigned", ImGuiTableColumnFlags_WidthFixed, 84);
            ImGui::TableSetupColumn("Actions", ImGuiTableColumnFlags_WidthFixed, 232);
            ImGui::TableHeadersRow();

            std::string fq = tl(ui.proxy_filter);
            for (size_t i = 0; i < snap.proxies.size(); ++i) {
                const auto& p = snap.proxies[i];
                if (!fq.empty() && tl(p.host + " " + p.status).find(fq) == std::string::npos) continue;

                ImGui::TableNextRow();
                ImGui::TableNextColumn(); ImGui::Text("%s", p.host.c_str());
                ImGui::TableNextColumn(); ImGui::Text("%d", p.port);
                ImGui::TableNextColumn();
                ImVec4 scol = (p.status == "RAKNET_UDP_OK" || p.status == "UDP_ASSOC_OK") ? g_theme.online
                            : (p.status == "ERROR" ? g_theme.danger : (p.udpVerified ? g_theme.online : g_theme.warning));
                if (p.status == "Untested") scol = g_theme.text_muted;
                ImGui::TextColored(scol, "%s", p.status.c_str());
                if (!p.lastError.empty() && ImGui::IsItemHovered()) ImGui::SetTooltip("%s", p.lastError.c_str());

                ImGui::TableNextColumn(); ImGui::Text("%s", p.username.empty() ? "-" : p.username.c_str());
                ImGui::TableNextColumn(); ImGui::Text("%s", p.password.empty() ? "-" : (ui.proxy_show_pass ? p.password.c_str() : "hidden"));
                ImGui::TableNextColumn();
                if (p.pingMs >= 0) ImGui::Text("%d ms", p.pingMs);
                else ImGui::TextColored(g_theme.text_muted, "-");
                ImGui::TableNextColumn();
                ImGui::Text("%d / %d", p.assignedCount, snap.appConfig.maxBotsPerProxy);
                ImGui::TableNextColumn();
                ImGui::PushID(static_cast<int>(i));
                if (SubtleButton("Test", ImVec2(58, 24))) {
                    g_backend.post_async("/api/proxies/" + p.id + "/test");
                    ui.show_toast("Testing proxy...");
                }
                ImGui::SameLine(0, 4);
                if (SubtleButton("Assign", ImVec2(66, 24)) && !ui.active_bot_id.empty()) {
                    auto b = mini_json::Value::make_obj(); b.obj["proxyId"] = mini_json::Value::make_str(p.id);
                    g_backend.post_async("/api/bot/" + ui.active_bot_id + "/proxy", b);
                    ui.show_toast("Proxy assigned (reconnect to apply)");
                }
                ImGui::SameLine(0, 4);
                if (SubtleButton("Remove", ImVec2(72, 24))) g_backend.del_async("/api/proxies/" + p.id);
                ImGui::PopID();
            }
            ImGui::EndTable();
        }
    }
    EndCard();
}

// ========================================================================= //
// Page: Economy (24h Ledger + Hourly Chart)
// ========================================================================= //
void render_page_economy(UiState& ui, const BackendSnapshot& snap) {
    if (BeginCard("EcoCard", FA_COINS "  Economy", ImGui::GetContentRegionAvail())) {
        const auto& ec = snap.economy;
        StatusPill(("Sold 24h: " + fmt_money_s(ec.sellTotal)).c_str(), g_theme.online, ImVec4(0.08f, 0.22f, 0.16f, 1.0f));
        ImGui::SameLine(0, 8);
        StatusPill(("Last 1h: " + fmt_money_s(ec.lastHourSell)).c_str(), g_theme.accent, g_theme.accent_dim);
        ImGui::SameLine(0, 8);
        StatusPill(("Stacks Sold: " + std::to_string(ec.sellStacks)).c_str(), g_theme.text_primary, g_theme.bg_input);
        ImGui::SameLine(0, 8);
        StatusPill(("Paid 24h: " + fmt_money_s(ec.payTotal)).c_str(), ImVec4(0.38f, 0.78f, 0.98f, 1.0f), ImVec4(0.08f, 0.16f, 0.24f, 1.0f));

        ImGui::Spacing();

        // Sleek 12-hour Analytics Chart (Slim pill columns + smooth trend line + Y/X ticks & tooltip)
        if (!ec.hourlySell.empty()) {
            ImGui::TextColored(g_theme.text_muted, "Income (12h)");
            ImVec2 cp0 = ImGui::GetCursorScreenPos();
            float cw = ImGui::GetContentRegionAvail().x;
            float ch = 172.0f;
            ImVec2 cp1(cp0.x + cw, cp0.y + ch);
            ImDrawList* dl = ImGui::GetWindowDrawList();
            dl->AddRectFilled(cp0, cp1, IM_COL32(11, 14, 21, 255), 10.0f);
            dl->AddRect(cp0, cp1, ImGui::GetColorU32(g_theme.border), 10.0f);

            const float pad_l = 64.0f, pad_r = 22.0f, pad_t = 22.0f, pad_b = 28.0f;
            float plot_x0 = cp0.x + pad_l;
            float plot_x1 = cp1.x - pad_r;
            float plot_y0 = cp0.y + pad_t;
            float plot_y1 = cp1.y - pad_b;
            float plot_w = std::max(40.0f, plot_x1 - plot_x0);
            float plot_h = std::max(30.0f, plot_y1 - plot_y0);

            int64_t mx = 1;
            for (int64_t v : ec.hourlySell) if (v > mx) mx = v;

            ImFont* f = g_fonts.regular ? g_fonts.regular : ImGui::GetFont();
            // Horizontal reference lines + Y-axis labels
            for (int g = 0; g <= 2; ++g) {
                float frac = g * 0.5f;
                float gy = plot_y1 - frac * plot_h;
                dl->AddLine(ImVec2(plot_x0, gy), ImVec2(plot_x1, gy), IM_COL32(255, 255, 255, g == 0 ? 35 : 18), 1.0f);
                int64_t tv = static_cast<int64_t>(mx * frac);
                std::string ts = fmt_money_s(tv);
                dl->AddText(f, 11.5f, ImVec2(cp0.x + 10.0f, gy - 6.0f), ImGui::GetColorU32(g_theme.text_muted), ts.c_str());
            }

            size_t n = ec.hourlySell.size();
            float slot_w = plot_w / static_cast<float>(n);
            float bar_w = std::clamp(slot_w * 0.28f, 8.0f, 18.0f);
            ImU32 acc_col = ImGui::GetColorU32(g_theme.accent);
            ImU32 acc_hi = ImGui::GetColorU32(g_theme.accent_hover);
            ImU32 bar_top = ImGui::GetColorU32(ImVec4(g_theme.accent.x, g_theme.accent.y, g_theme.accent.z, 0.58f));
            ImU32 bar_bot = ImGui::GetColorU32(ImVec4(g_theme.accent.x, g_theme.accent.y, g_theme.accent.z, 0.08f));

            std::vector<ImVec2> pts;
            pts.reserve(n);
            for (size_t i = 0; i < n; ++i) {
                float cx = plot_x0 + (static_cast<float>(i) + 0.5f) * slot_w;
                float frac = static_cast<float>(ec.hourlySell[i]) / static_cast<float>(mx);
                float bh = frac * plot_h;
                float py = plot_y1 - bh;
                pts.push_back(ImVec2(cx, py));

                if (ec.hourlySell[i] > 0) {
                    dl->AddRectFilledMultiColor(
                        ImVec2(cx - bar_w * 0.5f, py),
                        ImVec2(cx + bar_w * 0.5f, plot_y1),
                        bar_top, bar_top, bar_bot, bar_bot
                    );
                    dl->AddLine(ImVec2(cx - bar_w * 0.5f, py), ImVec2(cx + bar_w * 0.5f, py), acc_hi, 2.0f);
                } else {
                    dl->AddRectFilled(
                        ImVec2(cx - bar_w * 0.5f, plot_y1 - 2.0f),
                        ImVec2(cx + bar_w * 0.5f, plot_y1),
                        IM_COL32(255, 255, 255, 25), 2.0f
                    );
                }

                // Hour label under axis
                int hrs_ago = static_cast<int>(n - 1 - i);
                char hbuf[16];
                if (hrs_ago == 0) std::snprintf(hbuf, sizeof(hbuf), "Now");
                else std::snprintf(hbuf, sizeof(hbuf), "-%dh", hrs_ago);
                ImVec2 hs = f->CalcTextSizeA(11.0f, FLT_MAX, 0.0f, hbuf);
                dl->AddText(f, 11.0f, ImVec2(cx - hs.x * 0.5f, plot_y1 + 6.0f), ImGui::GetColorU32(g_theme.text_muted), hbuf);
            }

            // Smooth area fill & connected trend curve
            for (size_t i = 0; i + 1 < pts.size(); ++i) {
                ImU32 area_c = ImGui::GetColorU32(ImVec4(g_theme.accent.x, g_theme.accent.y, g_theme.accent.z, 0.14f));
                ImU32 area_0 = ImGui::GetColorU32(ImVec4(g_theme.accent.x, g_theme.accent.y, g_theme.accent.z, 0.01f));
                dl->AddQuadFilled(pts[i], pts[i + 1], ImVec2(pts[i + 1].x, plot_y1), ImVec2(pts[i].x, plot_y1), area_c);
                (void)area_0;
            }
            if (pts.size() >= 2) {
                dl->AddPolyline(pts.data(), static_cast<int>(pts.size()), acc_hi, ImDrawFlags_None, 2.6f);
            }

            // Interactive data nodes + value tag on non-zero peaks
            ImGui::InvisibleButton("##eco_chart_hit", ImVec2(cw, ch));
            bool chov = ImGui::IsItemHovered();
            ImVec2 mpos = ImGui::GetIO().MousePos;
            for (size_t i = 0; i < pts.size(); ++i) {
                bool near_pt = chov && std::abs(mpos.x - pts[i].x) <= slot_w * 0.5f;
                if (ec.hourlySell[i] > 0 || near_pt) {
                    dl->AddCircleFilled(pts[i], near_pt ? 5.6f : 4.2f, acc_col, 16);
                    dl->AddCircleFilled(pts[i], near_pt ? 2.5f : 1.8f, IM_COL32(255, 255, 255, 255), 12);
                }
                if (ec.hourlySell[i] > 0) {
                    std::string vs = fmt_money_s(ec.hourlySell[i]);
                    ImVec2 vt = f->CalcTextSizeA(11.0f, FLT_MAX, 0.0f, vs.c_str());
                    dl->AddText(f, 11.0f, ImVec2(pts[i].x - vt.x * 0.5f, pts[i].y - 16.0f), IM_COL32(241, 245, 249, 235), vs.c_str());
                }
                if (near_pt) {
                    dl->AddLine(ImVec2(pts[i].x, plot_y0), ImVec2(pts[i].x, plot_y1), IM_COL32(255, 255, 255, 45), 1.0f);
                    int hrs_ago = static_cast<int>(n - 1 - i);
                    ImGui::SetTooltip("%s: %s", hrs_ago == 0 ? "This Hour" : (std::to_string(hrs_ago) + "h ago").c_str(),
                                      fmt_money_s(ec.hourlySell[i]).c_str());
                }
            }
            ImGui::Spacing();
        }

        float avail_h = ImGui::GetContentRegionAvail().y;
        float top_h = std::min(180.0f, avail_h * 0.42f);

        if (ImGui::BeginTable("##eco_bots", 5, ImGuiTableFlags_BordersInnerH | ImGuiTableFlags_RowBg | ImGuiTableFlags_ScrollY, ImVec2(-1, top_h))) {
            ImGui::TableSetupColumn("Bot", ImGuiTableColumnFlags_WidthStretch);
            ImGui::TableSetupColumn("Sell Runs", ImGuiTableColumnFlags_WidthFixed, 90);
            ImGui::TableSetupColumn("Stacks", ImGuiTableColumnFlags_WidthFixed, 95);
            ImGui::TableSetupColumn("Sold 24h", ImGuiTableColumnFlags_WidthFixed, 120);
            ImGui::TableSetupColumn("Paid 24h", ImGuiTableColumnFlags_WidthFixed, 120);
            ImGui::TableHeadersRow();
            for (const auto& r : ec.bots) {
                ImGui::TableNextRow();
                ImGui::TableNextColumn(); ImGui::Text("%s", r.bot.c_str());
                ImGui::TableNextColumn(); ImGui::Text("%d", r.sellCount);
                ImGui::TableNextColumn(); ImGui::Text("%d", r.sellStacks);
                ImGui::TableNextColumn(); ImGui::TextColored(g_theme.online, "%s", fmt_money_s(r.sellTotal).c_str());
                ImGui::TableNextColumn(); ImGui::Text("%s (%dx)", fmt_money_s(r.payTotal).c_str(), r.payCount);
            }
            ImGui::EndTable();
        }

        ImGui::Spacing();
        ImGui::TextColored(g_theme.text_muted, "Event History");
        if (ImGui::BeginTable("##eco_recent", 6, ImGuiTableFlags_BordersInnerH | ImGuiTableFlags_RowBg | ImGuiTableFlags_ScrollY, ImGui::GetContentRegionAvail())) {
            ImGui::TableSetupColumn("Time", ImGuiTableColumnFlags_WidthFixed, 82);
            ImGui::TableSetupColumn("Type", ImGuiTableColumnFlags_WidthFixed, 70);
            ImGui::TableSetupColumn("Bot", ImGuiTableColumnFlags_WidthFixed, 110);
            ImGui::TableSetupColumn("Amount", ImGuiTableColumnFlags_WidthFixed, 110);
            ImGui::TableSetupColumn("Target / Stacks", ImGuiTableColumnFlags_WidthFixed, 130);
            ImGui::TableSetupColumn("Note", ImGuiTableColumnFlags_WidthStretch);
            ImGui::TableHeadersRow();
            for (const auto& ev : ec.recent) {
                ImGui::TableNextRow();
                ImGui::TableNextColumn(); ImGui::TextColored(g_theme.text_muted, "%s", fmt_time_hms(ev.at).c_str());
                ImGui::TableNextColumn();
                ImVec4 c = (ev.type == "sell") ? g_theme.online : ((ev.type == "pay") ? g_theme.accent : g_theme.danger);
                ImGui::TextColored(c, "%s", ev.type.c_str());
                ImGui::TableNextColumn(); ImGui::Text("%s", ev.bot.c_str());
                ImGui::TableNextColumn(); ImGui::Text("%s", ev.amount > 0 ? fmt_money_s(ev.amount).c_str() : "-");
                ImGui::TableNextColumn();
                if (!ev.target.empty()) ImGui::Text("%s", ev.target.c_str());
                else if (ev.stacks > 0) ImGui::Text("%d stack", ev.stacks);
                else ImGui::Text("-");
                ImGui::TableNextColumn(); ImGui::Text("%s", ev.note.c_str());
            }
            ImGui::EndTable();
        }
    }
    EndCard();
}

// ========================================================================= //
// Page: Tools (Global Console & Packets & Quick Profiles)
// ========================================================================= //
void render_page_tools(UiState& ui, const BackendSnapshot& snap) {
    if (ImGui::BeginTabBar("##tools_bar")) {
        if (ImGui::BeginTabItem(FA_TERMINAL "  Global Console")) {
            ImGui::Spacing();
            ImGui::SetNextItemWidth(260);
            ImGui::InputTextWithHint("##tc_f", "Filter logs...", ui.console_search, sizeof(ui.console_search));
            ImGui::SameLine(0, 10);
            ImGui::AlignTextToFramePadding(); ImGui::Text("Pause");
            ImGui::SameLine(0, 6); ToggleSwitch("##tc_p", &ui.console_paused);
            ImGui::Spacing();

            std::string fq = tl(ui.console_search);
            ImGui::PushStyleColor(ImGuiCol_ChildBg, ImVec4(0.031f, 0.035f, 0.047f, 1.0f));
            if (ImGui::BeginChild("##tc_log", ImGui::GetContentRegionAvail(), ImGuiChildFlags_Borders)) {
                if (g_fonts.mono) ImGui::PushFont(g_fonts.mono);
                for (const auto& b : snap.bots) {
                    for (const auto& cl : b.chat) {
                        if (!fq.empty() && tl(b.username + " " + cl.message).find(fq) == std::string::npos) continue;
                        ImVec4 c = cl.is_system ? g_theme.text_muted : ImVec4(0.38f, 0.78f, 0.98f, 1.0f);
                        if (cl.message.find("ban") != std::string::npos || cl.message.find("error") != std::string::npos) c = g_theme.danger;
                        else if (cl.message.find("sukses") != std::string::npos || cl.message.find("$") != std::string::npos) c = g_theme.online;
                        std::string pfx = "[" + fmt_time_hms(cl.at) + "] [" + b.username + "] ";
                        RenderMcChatLine(pfx, cl, c);
                    }
                }
                if (g_fonts.mono) ImGui::PopFont();
            }
            ImGui::EndChild();
            ImGui::PopStyleColor();
            ImGui::EndTabItem();
        }

        if (ImGui::BeginTabItem(FA_PLUG "  Packet Inspector")) {
            ImGui::Spacing();
            if (ImGui::BeginTable("##gl_pkts", 4, ImGuiTableFlags_BordersInnerH | ImGuiTableFlags_RowBg | ImGuiTableFlags_ScrollY, ImGui::GetContentRegionAvail())) {
                ImGui::TableSetupColumn("Time", ImGuiTableColumnFlags_WidthFixed, 82);
                ImGui::TableSetupColumn("Bot", ImGuiTableColumnFlags_WidthFixed, 100);
                ImGui::TableSetupColumn("Dir / Type", ImGuiTableColumnFlags_WidthFixed, 170);
                ImGui::TableSetupColumn("Summary", ImGuiTableColumnFlags_WidthStretch);
                ImGui::TableHeadersRow();
                if (g_fonts.mono) ImGui::PushFont(g_fonts.mono);
                for (const auto& b : snap.bots) {
                    for (size_t i = b.packets.size(); i > 0; --i) {
                        const auto& pk = b.packets[i - 1];
                        ImGui::TableNextRow();
                        ImGui::TableNextColumn(); ImGui::TextColored(g_theme.text_muted, "%s", fmt_time_hms(pk.at).c_str());
                        ImGui::TableNextColumn(); ImGui::Text("%s", b.username.c_str());
                        ImGui::TableNextColumn(); ImGui::TextColored(pk.dir == "IN" ? g_theme.online : g_theme.accent, "[%s] %s", pk.dir.c_str(), pk.name.c_str());
                        ImGui::TableNextColumn(); ImGui::Text("%s", pk.summary.c_str());
                    }
                }
                if (g_fonts.mono) ImGui::PopFont();
                ImGui::EndTable();
            }
            ImGui::EndTabItem();
        }
        ImGui::EndTabBar();
    }
}

void push_app_config_save(UiState& ui) {
    auto p = mini_json::Value::make_obj();
    p.obj["themePreset"] = mini_json::Value::make_num(ui.app_cfg_edit.themePreset);
    p.obj["customAccent"] = mini_json::Value::make_str(ui.app_cfg_edit.customAccent);
    p.obj["rounding"] = mini_json::Value::make_num(ui.app_cfg_edit.rounding);
    p.obj["frameLimit"] = mini_json::Value::make_num(ui.app_cfg_edit.frameLimit);
    p.obj["compactRows"] = mini_json::Value::make_bool(ui.app_cfg_edit.compactRows);
    p.obj["autoStartFleet"] = mini_json::Value::make_bool(ui.app_cfg_edit.autoStartFleet);
    p.obj["hideNonSchematicCoords"] = mini_json::Value::make_bool(ui.app_cfg_edit.hideNonSchematicCoords);
    p.obj["maxBotsPerProxy"] = mini_json::Value::make_num(ui.app_cfg_edit.maxBotsPerProxy);
    p.obj["renderDistanceTarget"] = mini_json::Value::make_num(ui.app_cfg_edit.renderDistanceTarget);
    p.obj["discordWebhookUrl"] = mini_json::Value::make_str(ui.discord_url_buf);
    p.obj["uiScale"] = mini_json::Value::make_num(ui.app_cfg_edit.uiScale);
    p.obj["enableAnimations"] = mini_json::Value::make_bool(ui.app_cfg_edit.enableAnimations);
    p.obj["enableIntroAnim"] = mini_json::Value::make_bool(ui.app_cfg_edit.enableIntroAnim);
    p.obj["sfxEnabled"] = mini_json::Value::make_bool(ui.app_cfg_edit.sfxEnabled);
    p.obj["sfxVolume"] = mini_json::Value::make_num(ui.app_cfg_edit.sfxVolume);
    p.obj["defaultSprint"] = mini_json::Value::make_bool(ui.app_cfg_edit.defaultSprint);
    p.obj["rotSpeedDeg"] = mini_json::Value::make_num(ui.app_cfg_edit.rotSpeedDeg);
    p.obj["combatReach"] = mini_json::Value::make_num(ui.app_cfg_edit.combatReach);
    p.obj["blockReach"] = mini_json::Value::make_num(ui.app_cfg_edit.blockReach);
    p.obj["silenceTimeoutSec"] = mini_json::Value::make_num(ui.app_cfg_edit.silenceTimeoutSec);
    p.obj["transportPref"] = mini_json::Value::make_str(ui.app_cfg_edit.transportPref);
    p.obj["teamModeDefault"] = mini_json::Value::make_bool(ui.app_cfg_edit.teamModeDefault);
    p.obj["easyplaceMode"] = mini_json::Value::make_str(ui.app_cfg_edit.easyplaceMode);
    p.obj["autoSellModeDefault"] = mini_json::Value::make_str(ui.app_cfg_edit.autoSellModeDefault);
    p.obj["autoPacketBatch"] = mini_json::Value::make_bool(ui.app_cfg_edit.autoPacketBatch);
    g_backend.post_async("/api/settings/app", p);
}

// ========================================================================= //
// Page: Expanded Responsive Settings (Display, Physics, Automation, Network)
// ========================================================================= //
void render_page_settings(UiState& ui, const BackendSnapshot& snap) {
    if (!ui.app_cfg_synced && snap.backendOnline) {
        ui.app_cfg_edit = snap.appConfig;
        ui.coords_hidden_runtime = snap.appConfig.hideNonSchematicCoords;
        parse_hex_rgb(snap.appConfig.customAccent, ui.custom_accent_rgb);
        std::snprintf(ui.discord_url_buf, sizeof(ui.discord_url_buf), "%s", snap.appConfig.discordWebhookUrl.c_str());
        ui.app_cfg_synced = true;
    }

    static const char* kSetTabs[4] = {
        FA_GEM "  Display & Audio",
        FA_BOLT "  Physics & Anti-Flag",
        FA_GEAR "  Automation & Team",
        FA_SHIELD "  Network & Alerts"
    };
    if (ImGui::BeginTable("##set_subtabs", 4, ImGuiTableFlags_SizingStretchSame)) {
        ImGui::TableNextRow();
        for (int i = 0; i < 4; ++i) {
            ImGui::TableNextColumn();
            bool act = (ui.settings_subtab == i);
            ImGui::PushStyleColor(ImGuiCol_Button, act ? g_theme.accent_dim : g_theme.bg_card);
            ImGui::PushStyleColor(ImGuiCol_Text, act ? g_theme.text_primary : g_theme.text_muted);
            ImGui::PushStyleColor(ImGuiCol_Border, act ? g_theme.accent : g_theme.border);
            if (ImGui::Button(kSetTabs[i], ImVec2(-1, sc(32.0f)))) {
                if (ui.settings_subtab != i) {
                    ui.settings_subtab = i;
                    g_sfx.play(SfxKind::TabSwitch);
                }
            }
            ImGui::PopStyleColor(3);
        }
        ImGui::EndTable();
    }
    ImGui::Spacing();

    if (!ImGui::BeginChild("##settings_scroll", ImGui::GetContentRegionAvail(), 0)) {
        ImGui::EndChild();
        return;
    }

    float avail_w = ImGui::GetContentRegionAvail().x;
    bool stack_cols = avail_w < sc(680.0f);
    float col_w = stack_cols ? avail_w : (avail_w - sc(12.0f)) * 0.5f;
    float btn_h = sc(30.0f);
    bool changed = false;

    auto toggle_row = [&](const char* lbl, const char* id, bool* v) -> bool {
        ImGui::AlignTextToFramePadding();
        ImGui::Text("%s", lbl);
        ImGui::SameLine(ImGui::GetWindowContentRegionMax().x - sc(44.0f));
        return ToggleSwitch(id, v);
    };

    if (ui.settings_subtab == 0) {
        // === TAB 0: DISPLAY, RESPONSIVE SCALE & AUDIO ===
        ImGui::BeginGroup();
        if (BeginCard("set_appear", FA_GEM "  Theme & Responsive UI", ImVec2(col_w, 0))) {
            const ThemePresetInfo* presets = get_theme_presets();
            const char* names[kBuiltinThemeCount + 1];
            for (int i = 0; i <= kBuiltinThemeCount; ++i) names[i] = presets[i].name;

            ImGui::TextColored(g_theme.text_muted, "Theme Preset");
            ImGui::SetNextItemWidth(-1);
            if (ImGui::Combo("##theme_pre", &ui.app_cfg_edit.themePreset, names, kBuiltinThemeCount + 1)) {
                changed = true; ui.theme_dirty = true;
            }
            ImGui::Spacing();
            ImDrawList* dl = ImGui::GetWindowDrawList();
            for (int k = 0; k < kBuiltinThemeCount; ++k) {
                if (k > 0) ImGui::SameLine(0, sc(7.0f));
                ImVec2 sp = ImGui::GetCursorScreenPos();
                char cid[32];
                std::snprintf(cid, sizeof(cid), "##set_sw%d", k);
                float sw = sc(25.0f);
                if (ImGui::InvisibleButton(cid, ImVec2(sw, sw))) {
                    ui.app_cfg_edit.themePreset = k;
                    changed = true; ui.theme_dirty = true;
                    g_sfx.play(SfxKind::Click);
                }
                ImVec2 c(sp.x + sw * 0.5f, sp.y + sw * 0.5f);
                dl->AddCircleFilled(c, sw * 0.42f, ImGui::GetColorU32(presets[k].color));
                if (ui.app_cfg_edit.themePreset == k || ImGui::IsItemHovered()) {
                    dl->AddCircle(c, sw * 0.48f, IM_COL32(255, 255, 255, ui.app_cfg_edit.themePreset == k ? 255 : 150), 20, 2.0f);
                }
                if (ImGui::IsItemHovered()) ImGui::SetTooltip("%s", presets[k].name);
            }

            ImGui::Spacing();
            ImGui::TextColored(g_theme.text_muted, "Custom Accent");
            ImGui::SetNextItemWidth(-1);
            if (ImGui::ColorEdit3("##cust_acc", ui.custom_accent_rgb)) {
                ui.app_cfg_edit.themePreset = kCustomThemeId;
                ui.app_cfg_edit.customAccent = format_rgb_hex(ui.custom_accent_rgb);
                changed = true; ui.theme_dirty = true;
            }
            ImGui::TextColored(g_theme.text_muted, "UI Scale Multiplier  (Auto-scales on resize)");
            ImGui::SetNextItemWidth(-1);
            if (ImGui::SliderFloat("##ui_scl", &ui.app_cfg_edit.uiScale, 0.75f, 1.40f, "%.2fx")) {
                changed = true;
            }
            ImGui::TextColored(g_theme.text_muted, "Corner Rounding");
            ImGui::SetNextItemWidth(-1);
            if (ImGui::SliderFloat("##rnd_sl", &ui.app_cfg_edit.rounding, 0.0f, 16.0f, "%.0f px")) {
                changed = true; ui.theme_dirty = true;
            }
            ImGui::TextColored(g_theme.text_muted, "FPS Limit  (Current: %.0f FPS)", ImGui::GetIO().Framerate);
            ImGui::SetNextItemWidth(-1);
            if (ImGui::SliderInt("##fps_lim", &ui.app_cfg_edit.frameLimit, 24, 144, "%d FPS")) changed = true;
        }
        EndCard();
        ImGui::EndGroup();

        if (stack_cols) ImGui::Spacing(); else ImGui::SameLine(0, sc(12.0f));

        ImGui::BeginGroup();
        if (BeginCard("set_ux_audio", FA_VOLUME_ON "  Animations, SFX & Privacy", ImVec2(col_w, 0))) {
            if (toggle_row("Smooth UI Animations", "##set_anim", &ui.app_cfg_edit.enableAnimations)) changed = true;
            if (toggle_row("Rocket Planet Intro on Boot", "##set_intro", &ui.app_cfg_edit.enableIntroAnim)) changed = true;
            if (toggle_row("Compact Table Rows", "##set_cmp", &ui.app_cfg_edit.compactRows)) changed = true;
            if (toggle_row("Hide Non-Schematic Coords", "##hide_coords", &ui.app_cfg_edit.hideNonSchematicCoords)) {
                ui.coords_hidden_runtime = ui.app_cfg_edit.hideNonSchematicCoords;
                changed = true;
            }
            ImGui::Separator();
            if (toggle_row("UI Sound Effects (SFX)", "##set_sfx_en", &ui.app_cfg_edit.sfxEnabled)) {
                g_sfx.set_enabled(ui.app_cfg_edit.sfxEnabled);
                changed = true;
            }
            ImGui::TextColored(g_theme.text_muted, "SFX Volume");
            ImGui::SetNextItemWidth(-1);
            if (ImGui::SliderFloat("##set_sfx_vol", &ui.app_cfg_edit.sfxVolume, 0.0f, 1.0f, "%.0f%%")) {
                g_sfx.set_volume(ui.app_cfg_edit.sfxVolume);
                changed = true;
            }
            ImGui::Spacing();
            if (AccentButton(FA_PLAY "  Replay Rocket Planet Intro", ImVec2(-1, btn_h))) {
                ui.replay_intro_requested = true;
            }
        }
        EndCard();
        ImGui::EndGroup();
    } else if (ui.settings_subtab == 1) {
        // === TAB 1: PHYSICS, SPRINT & ANTI-FLAG ===
        ImGui::BeginGroup();
        if (BeginCard("set_phys", FA_BOLT "  Movement & Sprint", ImVec2(col_w, 0))) {
            if (toggle_row("Default Sprint Mode (5.61 m/s)", "##set_def_spr", &ui.app_cfg_edit.defaultSprint)) changed = true;
            if (toggle_row("Lightweight Packet Batching", "##set_pbatch", &ui.app_cfg_edit.autoPacketBatch)) changed = true;
            ImGui::Spacing();
            ImGui::TextColored(g_theme.text_muted, "Max Head Rotation Speed (deg/tick)");
            ImGui::SetNextItemWidth(-1);
            if (ImGui::SliderFloat("##set_rot", &ui.app_cfg_edit.rotSpeedDeg, 12.0f, 90.0f, "%.0f deg/t")) changed = true;
        }
        EndCard();
        ImGui::EndGroup();

        if (stack_cols) ImGui::Spacing(); else ImGui::SameLine(0, sc(12.0f));

        ImGui::BeginGroup();
        if (BeginCard("set_reach", FA_SHIELD "  Interaction & Reach Limits", ImVec2(col_w, 0))) {
            ImGui::TextColored(g_theme.text_muted, "Survival Combat Reach (Geyser safe: 3.0m)");
            ImGui::SetNextItemWidth(-1);
            if (ImGui::SliderFloat("##set_creach", &ui.app_cfg_edit.combatReach, 2.5f, 4.5f, "%.2f m")) changed = true;

            ImGui::TextColored(g_theme.text_muted, "Block Break / Place Reach (Geyser safe: 4.5m)");
            ImGui::SetNextItemWidth(-1);
            if (ImGui::SliderFloat("##set_breach", &ui.app_cfg_edit.blockReach, 3.0f, 5.5f, "%.2f m")) changed = true;
        }
        EndCard();
        ImGui::EndGroup();
    } else if (ui.settings_subtab == 2) {
        // === TAB 2: AUTOMATION & TEAM DEFAULTS ===
        ImGui::BeginGroup();
        if (BeginCard("set_auto_def", FA_GEAR "  Automation Defaults", ImVec2(col_w, 0))) {
            if (toggle_row("Enable Team Mode by Default", "##set_tm_def", &ui.app_cfg_edit.teamModeDefault)) changed = true;

            const char* ep_modes[] = { "autorotate_verified", "strict", "fast" };
            const char* ep_labels[] = { "AutoRotate (Verified)", "Strict (Slow/Safe)", "Fast" };
            int ep_i = (ui.app_cfg_edit.easyplaceMode == "strict") ? 1 : ((ui.app_cfg_edit.easyplaceMode == "fast") ? 2 : 0);
            ImGui::TextColored(g_theme.text_muted, "Default Auto-Builder Mode");
            ImGui::SetNextItemWidth(-1);
            if (ImGui::Combo("##set_ep_m", &ep_i, ep_labels, 3)) {
                ui.app_cfg_edit.easyplaceMode = ep_modes[ep_i];
                changed = true;
            }

            const char* sell_modes[] = { "container", "sell_axe" };
            const char* sell_labels[] = { "Mode 1: /sell GUI Container", "Mode 2: Sell Axe Hold + Offhand Eat" };
            int sm_i = (ui.app_cfg_edit.autoSellModeDefault == "sell_axe") ? 1 : 0;
            ImGui::TextColored(g_theme.text_muted, "Default Auto-Sell Mode");
            ImGui::SetNextItemWidth(-1);
            if (ImGui::Combo("##set_sm_def", &sm_i, sell_labels, 2)) {
                ui.app_cfg_edit.autoSellModeDefault = sell_modes[sm_i];
                changed = true;
            }
        }
        EndCard();
        ImGui::EndGroup();

        if (stack_cols) ImGui::Spacing(); else ImGui::SameLine(0, sc(12.0f));

        ImGui::BeginGroup();
        if (BeginCard("set_fleet", FA_USERS "  Fleet & World Defaults", ImVec2(col_w, 0))) {
            if (toggle_row("Auto-Start Fleet on Launch", "##auto_start_fl", &ui.app_cfg_edit.autoStartFleet)) changed = true;
            ImGui::Spacing();
            if (ImGui::BeginTable("##fl_def_tbl", 2, ImGuiTableFlags_SizingStretchSame)) {
                ImGui::TableNextRow();
                ImGui::TableNextColumn();
                ImGui::TextColored(g_theme.text_muted, "Max Bots / Proxy");
                ImGui::SetNextItemWidth(-1);
                if (ImGui::InputInt("##max_bpx", &ui.app_cfg_edit.maxBotsPerProxy, 1, 2)) {
                    ui.app_cfg_edit.maxBotsPerProxy = std::clamp(ui.app_cfg_edit.maxBotsPerProxy, 1, 20);
                    changed = true;
                }
                ImGui::TableNextColumn();
                ImGui::TextColored(g_theme.text_muted, "Render Distance");
                ImGui::SetNextItemWidth(-1);
                if (ImGui::InputInt("##rd_tgt", &ui.app_cfg_edit.renderDistanceTarget, 4, 8)) {
                    ui.app_cfg_edit.renderDistanceTarget = std::clamp(ui.app_cfg_edit.renderDistanceTarget, 4, 96);
                    changed = true;
                }
                ImGui::EndTable();
            }
        }
        EndCard();
        ImGui::EndGroup();
    } else {
        // === TAB 3: NETWORK, WATCHDOG, DISCORD WEBHOOK & ABOUT ===
        ImGui::BeginGroup();
        if (BeginCard("set_net", FA_GLOBE "  Network & Watchdog", ImVec2(col_w, 0))) {
            const char* tp_vals[] = { "auto", "nethernet", "raknet" };
            const char* tp_lbls[] = { "Auto (NetherNet -> RakNet)", "NetherNet Only (WebRTC)", "RakNet Only (UDP)" };
            int tp_i = (ui.app_cfg_edit.transportPref == "nethernet") ? 1 : ((ui.app_cfg_edit.transportPref == "raknet") ? 2 : 0);
            ImGui::TextColored(g_theme.text_muted, "Transport Preference");
            ImGui::SetNextItemWidth(-1);
            if (ImGui::Combo("##set_tp", &tp_i, tp_lbls, 3)) {
                ui.app_cfg_edit.transportPref = tp_vals[tp_i];
                changed = true;
            }
            ImGui::Spacing();
            ImGui::TextColored(g_theme.text_muted, "Disconnect Silence Watchdog (seconds)");
            ImGui::SetNextItemWidth(-1);
            if (ImGui::SliderInt("##set_wd", &ui.app_cfg_edit.silenceTimeoutSec, 8, 90, "%d sec")) changed = true;
        }
        EndCard();

        ImGui::Spacing();
        if (BeginCard("set_about", FA_ROBOT "  About", ImVec2(col_w, 0))) {
            if (ui.art.hero_banner.gl_id != 0) {
                float bw = ImGui::GetContentRegionAvail().x;
                float bh = std::min(sc(86.0f), bw * 0.25f);
                ImVec2 bp = ImGui::GetCursorScreenPos();
                ImDrawList* dl = ImGui::GetWindowDrawList();
                dl->AddImageRounded(
                    ImTextureRef(static_cast<ImTextureID>(ui.art.hero_banner.gl_id)),
                    bp, ImVec2(bp.x + bw, bp.y + bh),
                    ImVec2(0, 0), ImVec2(1, 1),
                    IM_COL32(255, 255, 255, 225), sc(9.0f)
                );
                dl->AddRect(bp, ImVec2(bp.x + bw, bp.y + bh), ImGui::GetColorU32(g_theme.border), sc(9.0f));
                ImGui::Dummy(ImVec2(bw, bh + sc(6.0f)));
            }
            if (g_fonts.semibold) ImGui::PushFont(g_fonts.semibold);
            ImGui::TextColored(g_theme.text_primary, "ISANC v3.0 — Native Bedrock 1.26.60 Suite");
            if (g_fonts.semibold) ImGui::PopFont();
            ImGui::TextColored(g_theme.text_muted, "Rust Native Protocol Core • SeaTech AutoRotate (Verified) • Team Co-op • Rhai API");
        }
        EndCard();
        ImGui::EndGroup();

        if (stack_cols) ImGui::Spacing(); else ImGui::SameLine(0, sc(12.0f));

        ImGui::BeginGroup();
        if (BeginCard("set_discord", FA_SHIELD "  Discord Webhook", ImVec2(col_w, 0))) {
            bool has_wh = ui.discord_url_buf[0] != '\0';
            StatusPill(has_wh ? "Active" : "Not Set",
                       has_wh ? g_theme.online : g_theme.text_muted,
                       has_wh ? ImVec4(0.06f, 0.20f, 0.15f, 1.0f) : g_theme.bg_nav);
            ImGui::Spacing();
            ImGui::SetNextItemWidth(-1);
            ImGui::InputTextWithHint("##dc_url", "https://discord.com/api/webhooks/...", ui.discord_url_buf, sizeof(ui.discord_url_buf));
            ImGui::Spacing();
            if (ImGui::BeginTable("##dc_btns", 2, ImGuiTableFlags_SizingStretchSame)) {
                ImGui::TableNextRow();
                ImGui::TableNextColumn();
                if (AccentButton(FA_CHECK "  Save", ImVec2(-1, btn_h))) {
                    ui.app_cfg_edit.discordWebhookUrl = ui.discord_url_buf;
                    changed = true;
                    ui.show_toast("Discord webhook saved");
                }
                ImGui::TableNextColumn();
                if (SubtleButton(FA_BOLT "  Test", ImVec2(-1, btn_h))) {
                    ui.app_cfg_edit.discordWebhookUrl = ui.discord_url_buf;
                    push_app_config_save(ui);
                    auto p = mini_json::Value::make_obj();
                    p.obj["discordWebhookUrl"] = mini_json::Value::make_str(ui.discord_url_buf);
                    g_backend.post_async("/api/settings/discord/test", p, [&ui](const HttpResponse& r) {
                        if (r.ok) {
                            ui.show_toast("Test webhook sent");
                        } else {
                            ui.show_toast(r.error.empty() ? "Webhook test failed" : r.error.c_str());
                        }
                    });
                }
                ImGui::EndTable();
            }
        }
        EndCard();
        ImGui::EndGroup();
    }

    ImGui::EndChild();

    if (changed) {
        push_app_config_save(ui);
        if (ui.theme_dirty) {
            apply_lucifer_theme(ui.app_cfg_edit.themePreset, ui.app_cfg_edit.rounding, ui.custom_accent_rgb);
            apply_responsive_scale(g_ui_scale, ui.app_cfg_edit.rounding);
            ui.theme_dirty = false;
        }
    }
}
