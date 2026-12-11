#include "app_state.h"
#include "net_client.h"
#include "sfx_engine.h"
#include "theme.h"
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
            if (ImGui::BeginTabItem("Single bot")) {
                ImGui::Spacing();
                ImGui::InputText("Label / Server##ab_lbl", ui.add_label, sizeof(ui.add_label));
                ImGui::InputText("Host##ab_h", ui.add_host, sizeof(ui.add_host));
                ImGui::InputInt("Port##ab_p", &ui.add_port, 0, 0);
                ImGui::InputTextWithHint("Username (Xbox/Offline)##ab_u", "mis. Isan5", ui.add_user, sizeof(ui.add_user));
                ImGui::InputText("Version##ab_v", ui.add_version, sizeof(ui.add_version));
                ImGui::Checkbox("Offline Mode (tanpa login Microsoft)##ab_off", &ui.add_offline);

                if (!ui.add_offline) {
                    ImGui::Spacing();
                    ImGui::TextColored(g_theme.accent_hover, FA_KEY "  Account Token / Cache JSON (Opsional — skip login kode)");
                    if (g_fonts.mono) ImGui::PushFont(g_fonts.mono);
                    ImGui::InputTextMultiline("##ab_tok", ui.add_token_buf, sizeof(ui.add_token_buf), ImVec2(-1, 64.0f));
                    if (g_fonts.mono) ImGui::PopFont();
                    if (SubtleButton("Tempel Token##ab_pt", ImVec2(126, 24))) {
                        if (const char* clip = ImGui::GetClipboardText()) {
                            std::snprintf(ui.add_token_buf, sizeof(ui.add_token_buf), "%s", clip);
                            g_sfx.play(SfxKind::Click);
                        }
                    }
                    ImGui::SameLine(0, 6);
                    if (SubtleButton("Clear##ab_ct", ImVec2(72, 24))) {
                        ui.add_token_buf[0] = '\0';
                    }
                    ImGui::SameLine(0, 8);
                    ImGui::TextColored(g_theme.text_muted, "Support JSON live-cache / msa / refresh_token");
                }

                ImGui::Separator();
                std::string px_preview = "Direct (Host IP)";
                if (ui.add_proxy_combo > 0 && ui.add_proxy_combo <= static_cast<int>(snap.proxies.size())) {
                    const auto& px = snap.proxies[ui.add_proxy_combo - 1];
                    px_preview = px.host + ":" + std::to_string(px.port) + " (" + px.status + ")";
                }
                if (ImGui::BeginCombo("SOCKS5 Proxy##ab_px", px_preview.c_str())) {
                    if (ImGui::Selectable("Direct (Host IP)", ui.add_proxy_combo == 0)) ui.add_proxy_combo = 0;
                    for (int i = 0; i < static_cast<int>(snap.proxies.size()); ++i) {
                        const auto& px = snap.proxies[i];
                        std::string lbl = px.host + ":" + std::to_string(px.port) + " [" + px.status + "]";
                        if (ImGui::Selectable(lbl.c_str(), ui.add_proxy_combo == i + 1)) ui.add_proxy_combo = i + 1;
                    }
                    ImGui::EndCombo();
                }

                ImGui::Checkbox("Auto-Sell ON##ab_as", &ui.add_autosell); ImGui::SameLine(0, 18);
                ImGui::Checkbox("Auto-Pay ON##ab_ap", &ui.add_autopay);
                ImGui::InputText("Target Auto-Pay##ab_apt", ui.add_autopay_target, sizeof(ui.add_autopay_target));

                ImGui::Spacing();
                if (SubtleButton("Batal##ab_c", ImVec2(110, 30))) ImGui::CloseCurrentPopup();
                ImGui::SameLine(0, 10);
                if (AccentButton(FA_PLAY "  Connect Bot", ImVec2(180, 30))) {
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
                                ui.show_toast(r.error.empty() ? "Gagal menambah bot" : r.error.c_str());
                            }
                        });
                        ui.add_token_buf[0] = '\0';
                        ui.show_toast("Menghubungkan bot...");
                        ImGui::CloseCurrentPopup();
                    } else {
                        ui.show_toast("Username & Host wajib diisi!");
                    }
                }
                ImGui::EndTabItem();
            }

            if (ImGui::BeginTabItem("Saved Profiles")) {
                ImGui::Spacing();
                if (snap.profiles.empty()) {
                    ImGui::TextColored(g_theme.text_muted, "Belum ada profil tersimpan.");
                } else {
                    float h = std::max(140.0f, ImGui::GetContentRegionAvail().y - 44.0f);
                    if (ImGui::BeginTable("##prof_pick", 3, ImGuiTableFlags_BordersInnerH | ImGuiTableFlags_RowBg | ImGuiTableFlags_ScrollY, ImVec2(-1, h))) {
                        ImGui::TableSetupColumn("Account", ImGuiTableColumnFlags_WidthStretch);
                        ImGui::TableSetupColumn("Server", ImGuiTableColumnFlags_WidthFixed, 150);
                        ImGui::TableSetupColumn("Aksi", ImGuiTableColumnFlags_WidthFixed, 110);
                        ImGui::TableHeadersRow();
                        for (size_t i = 0; i < snap.profiles.size(); ++i) {
                            const auto& pr = snap.profiles[i];
                            ImGui::TableNextRow();
                            ImGui::TableNextColumn(); ImGui::Text("%s", pr.username.c_str());
                            ImGui::TableNextColumn(); ImGui::TextColored(g_theme.text_muted, "%s:%d", pr.host.c_str(), pr.port);
                            ImGui::TableNextColumn();
                            ImGui::PushID(static_cast<int>(i));
                            if (AccentButton("Connect", ImVec2(92, 26))) {
                                auto p = mini_json::Value::make_obj();
                                p.obj["host"] = mini_json::Value::make_str(pr.host);
                                p.obj["port"] = mini_json::Value::make_num(pr.port);
                                p.obj["username"] = mini_json::Value::make_str(pr.username);
                                p.obj["version"] = mini_json::Value::make_str(pr.version);
                                p.obj["offline"] = mini_json::Value::make_bool(pr.offline);
                                if (!pr.proxyId.empty()) p.obj["proxyId"] = mini_json::Value::make_str(pr.proxyId);
                                g_backend.post_async("/api/bot/connect", p);
                                ui.show_toast("Menghubungkan profil...");
                                ImGui::CloseCurrentPopup();
                            }
                            ImGui::PopID();
                        }
                        ImGui::EndTable();
                    }
                }
                if (SubtleButton("Tutup##pr_c", ImVec2(100, 28))) ImGui::CloseCurrentPopup();
                ImGui::EndTabItem();
            }

            if (ImGui::BeginTabItem("Bulk Import")) {
                ImGui::TextColored(g_theme.text_muted, "1 baris = username|host:port|socks5_host:port:user:pass (proxy opsional)");
                ImGui::InputTextMultiline("##bulk_acc", ui.bulk_accounts_buf, sizeof(ui.bulk_accounts_buf), ImVec2(-1, 250));
                if (SubtleButton("Batal##bk_c", ImVec2(100, 28))) ImGui::CloseCurrentPopup();
                ImGui::SameLine(0, 8);
                if (AccentButton("Connect Semua##bk_go", ImVec2(160, 28))) {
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
                    char msg[64]; std::snprintf(msg, sizeof(msg), "%d akun diantrekan ke backend", queued);
                    ui.show_toast(msg);
                    ui.bulk_accounts_buf[0] = '\0';
                    ImGui::CloseCurrentPopup();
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
        ImGui::SetNextItemWidth(210);
        ImGui::InputTextWithHint("##fl_s", "Cari username / host", ui.fleet_search, sizeof(ui.fleet_search));
        ImGui::SameLine(0, 10);
        ImGui::AlignTextToFramePadding(); ImGui::Text("Online only");
        ImGui::SameLine(0, 6); ToggleSwitch("##fl_on", &ui.fleet_online_only);
        ImGui::SameLine(0, 12);
        if (AccentButton(FA_PLUS "  Add bot")) ui.open_add_bot_modal = true;
        ImGui::SameLine(0, 6);
        if (SubtleButton("Start all")) {
            auto p = mini_json::Value::make_obj(); p.obj["includeAll"] = mini_json::Value::make_bool(true);
            g_backend.post_async("/api/fleet/start-all", p);
        }
        ImGui::SameLine(0, 6);
        if (SubtleButton("Stop all")) g_backend.post_async("/api/fleet/stop-all");
        ImGui::SameLine(0, 6);
        if (SubtleButton("Auto-Assign Proxies")) {
            auto p = mini_json::Value::make_obj();
            p.obj["maxPerIp"] = mini_json::Value::make_num(std::max(1, snap.appConfig.maxBotsPerProxy));
            g_backend.post_async("/api/proxies/auto-assign", p);
            ui.show_toast("Proxy dibagi merata ke semua bot");
        }

        ImGui::Spacing();
        if (count == 0) {
            ImGui::TextColored(g_theme.text_muted, "Belum ada bot aktif. Klik '+ Add bot' atau 'Start all'.");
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
// Page: Executor (JS Bot Script Runner)
// ========================================================================= //
void render_page_executor(UiState& ui, const BackendSnapshot& snap) {
    if (!ui.script_loaded_once && !snap.scripts.empty()) {
        std::snprintf(ui.script_name, sizeof(ui.script_name), "%s", snap.scripts[0].name.c_str());
        std::snprintf(ui.script_code, sizeof(ui.script_code), "%s", snap.scripts[0].content.c_str());
        ui.script_loaded_once = true;
    }

    ImVec2 avail = ImGui::GetContentRegionAvail();
    float left_w = 232.0f;

    if (BeginCard("##ex_scripts", FA_CODE "  Scripts", ImVec2(left_w, avail.y))) {
        ImGui::SetNextItemWidth(-1);
        ImGui::InputTextWithHint("##sc_f", "Filter script...", ui.script_filter, sizeof(ui.script_filter));
        ImGui::Spacing();

        float tbl_h = std::max(80.0f, ImGui::GetContentRegionAvail().y - 68.0f);
        std::string fq = tl(ui.script_filter);
        if (ImGui::BeginTable("##sc_tbl", 2, ImGuiTableFlags_BordersInnerH | ImGuiTableFlags_RowBg | ImGuiTableFlags_ScrollY, ImVec2(-1, tbl_h))) {
            ImGui::TableSetupColumn("File", ImGuiTableColumnFlags_WidthStretch);
            ImGui::TableSetupColumn("State", ImGuiTableColumnFlags_WidthFixed, 72);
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
                ImGui::TextColored(is_r ? g_theme.online : g_theme.text_muted, is_r ? "run" : "saved");
            }
            ImGui::EndTable();
        }

        ImGui::Separator();
        ImGui::SetNextItemWidth(left_w - 104.0f);
        ImGui::InputTextWithHint("##new_sc", "script_baru.js", ui.script_new_name, sizeof(ui.script_new_name));
        ImGui::SameLine(0, 6);
        if (SubtleButton("Create", ImVec2(74, 0)) && ui.script_new_name[0]) {
            std::string nm = ui.script_new_name;
            if (nm.size() < 3 || nm.substr(nm.size() - 3) != ".js") nm += ".js";
            const char* tmpl = "// ISANC Bot Script\nlog('Halo', bot.name);\nwhile (!isAborted()) {\n  await sleep(3000);\n}\n";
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

    ImGui::SameLine(0, 10.0f);

    if (BeginCard("##ex_editor", FA_TERMINAL "  JS Script Executor", ImVec2(avail.x - left_w - 10.0f, avail.y))) {
        if (!snap.scriptRunning) {
            if (AccentButton(FA_PLAY "  Run", ImVec2(98, 0))) {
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
            if (SubtleButton(FA_STOP "  Stop", ImVec2(98, 0))) {
                g_backend.post_async("/api/scripts/stop");
            }
        }
        ImGui::SameLine(0, 6);
        if (SubtleButton("Save", ImVec2(76, 0))) {
            auto p = mini_json::Value::make_obj();
            p.obj["name"] = mini_json::Value::make_str(ui.script_name);
            p.obj["content"] = mini_json::Value::make_str(ui.script_code);
            g_backend.post_async("/api/scripts", p);
            ui.show_toast("Script disimpan");
        }
        ImGui::SameLine(0, 6);
        if (SubtleButton("Delete", ImVec2(84, 0))) {
            g_backend.del_async(std::string("/api/scripts/") + ui.script_name);
            ui.show_toast("Script dihapus");
        }
        ImGui::SameLine(0, 12);
        std::string cur_b = snap.bots.empty() ? "None" : snap.bots[std::clamp(ui.script_target_bot, 0, static_cast<int>(snap.bots.size()) - 1)].username;
        ImGui::SetNextItemWidth(150);
        if (ImGui::BeginCombo("Target Bot##ex_bot", cur_b.c_str())) {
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
        ImGui::TextColored(g_theme.text_muted, "Executor Output %s",
                           snap.scriptRunning ? ("(Running: " + snap.runningScriptName + " on " + snap.runningScriptBot + ")").c_str() : "");
        ImGui::PushStyleColor(ImGuiCol_ChildBg, ImVec4(0.031f, 0.035f, 0.047f, 1.0f));
        if (ImGui::BeginChild("##ex_out", ImGui::GetContentRegionAvail(), ImGuiChildFlags_Borders)) {
            if (g_fonts.mono) ImGui::PushFont(g_fonts.mono);
            for (const auto& lg : snap.scriptLogs) {
                ImVec4 c = (lg.level == "ERROR") ? g_theme.danger : ((lg.level == "WARN") ? g_theme.warning : g_theme.text_primary);
                ImGui::TextColored(c, "[%s] [%s] %s", fmt_time_hms(lg.at).c_str(), lg.level.c_str(), lg.message.c_str());
            }
            if (g_fonts.mono) ImGui::PopFont();
        }
        ImGui::EndChild();
        ImGui::PopStyleColor();
    }
    EndCard();
}

// ========================================================================= //
// Page: Proxy (SOCKS5 UDP Pool)
// ========================================================================= //
void render_page_proxy(UiState& ui, const BackendSnapshot& snap) {
    if (BeginCard("ProxyPoolCard", FA_GLOBE "  Proxy", ImGui::GetContentRegionAvail())) {
        ImGui::SetNextItemWidth(270);
        bool enter_add = ImGui::InputTextWithHint("##px_entry", "host:port[:user[:password]]", ui.proxy_input, sizeof(ui.proxy_input), ImGuiInputTextFlags_EnterReturnsTrue);
        ImGui::SameLine(0, 6);
        if (AccentButton("Add proxy") || enter_add) {
            if (ui.proxy_input[0]) {
                auto p = mini_json::Value::make_obj(); p.obj["spec"] = mini_json::Value::make_str(ui.proxy_input);
                g_backend.post_async("/api/proxies", p);
                ui.proxy_input[0] = '\0';
                ui.show_toast("Proxy ditambahkan");
            }
        }
        ImGui::SameLine(0, 6);
        if (SubtleButton("Paste list")) {
            ui.open_proxy_paste_modal = true;
            ImGui::OpenPopup("Import SOCKS5 Proxies##px_paste");
        }
        ImGui::SameLine(0, 6);
        if (SubtleButton("Test all")) {
            g_backend.post_async("/api/proxies/test-all");
            ui.show_toast("Menguji semua proxy (TCP Auth + UDP ASSOCIATE + RakNet Ping)...");
        }
        ImGui::SameLine(0, 6);
        if (SubtleButton("Remove dead")) {
            g_backend.post_async("/api/proxies/remove-dead");
            ui.show_toast("Proxy error dihapus");
        }
        ImGui::SameLine(0, 6);
        if (SubtleButton("Auto-Assign Fleet")) {
            auto p = mini_json::Value::make_obj(); p.obj["maxPerIp"] = mini_json::Value::make_num(std::max(1, snap.appConfig.maxBotsPerProxy));
            g_backend.post_async("/api/proxies/auto-assign", p);
            ui.show_toast("Auto-assign proxy selesai");
        }
        ImGui::SameLine(0, 12);
        ImGui::SetNextItemWidth(140);
        ImGui::InputTextWithHint("##px_f", "Filter...", ui.proxy_filter, sizeof(ui.proxy_filter));
        ImGui::SameLine(0, 8);
        ImGui::Checkbox("Show passwords", &ui.proxy_show_pass);

        if (ImGui::BeginPopupModal("Import SOCKS5 Proxies##px_paste", nullptr, ImGuiWindowFlags_AlwaysAutoResize)) {
            ImGui::TextColored(g_theme.text_muted, "Satu proxy per baris: host:port, host:port:user:pass, atau socks5://user:pass@host:port");
            ImGui::InputTextMultiline("##px_bulk", ui.proxy_paste_buf, sizeof(ui.proxy_paste_buf), ImVec2(480, 200));
            if (SubtleButton("Batal", ImVec2(90, 0))) ImGui::CloseCurrentPopup();
            ImGui::SameLine(0, 8);
            if (AccentButton("Import", ImVec2(140, 0))) {
                auto p = mini_json::Value::make_obj(); p.obj["list"] = mini_json::Value::make_str(ui.proxy_paste_buf);
                g_backend.post_async("/api/proxies/bulk", p);
                ui.proxy_paste_buf[0] = '\0';
                ui.show_toast("Bulk proxy diimport");
                ImGui::CloseCurrentPopup();
            }
            ImGui::EndPopup();
        }

        ImGui::Spacing();
        if (snap.proxies.empty()) {
            ImGui::TextColored(g_theme.text_muted, "Belum ada proxy.");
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
                if (SubtleButton("Test")) {
                    g_backend.post_async("/api/proxies/" + p.id + "/test");
                    ui.show_toast("Menguji proxy...");
                }
                ImGui::SameLine(0, 4);
                if (SubtleButton("Assign") && !ui.active_bot_id.empty()) {
                    auto b = mini_json::Value::make_obj(); b.obj["proxyId"] = mini_json::Value::make_str(p.id);
                    g_backend.post_async("/api/bot/" + ui.active_bot_id + "/proxy", b);
                    ui.show_toast("Proxy di-assign ke bot aktif (reconnect untuk memakai)");
                }
                ImGui::SameLine(0, 4);
                if (SubtleButton("Remove")) g_backend.del_async("/api/proxies/" + p.id);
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
            ImGui::TextColored(g_theme.text_muted, "Pemasukan (12 Jam)");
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
                if (hrs_ago == 0) std::snprintf(hbuf, sizeof(hbuf), "Skrg");
                else std::snprintf(hbuf, sizeof(hbuf), "-%dj", hrs_ago);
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
                    ImGui::SetTooltip("%s: %s", hrs_ago == 0 ? "Jam Ini" : (std::to_string(hrs_ago) + " jam lalu").c_str(),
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
        ImGui::TextColored(g_theme.text_muted, "Histori Event");
        if (ImGui::BeginTable("##eco_recent", 6, ImGuiTableFlags_BordersInnerH | ImGuiTableFlags_RowBg | ImGuiTableFlags_ScrollY, ImGui::GetContentRegionAvail())) {
            ImGui::TableSetupColumn("Waktu", ImGuiTableColumnFlags_WidthFixed, 82);
            ImGui::TableSetupColumn("Tipe", ImGuiTableColumnFlags_WidthFixed, 70);
            ImGui::TableSetupColumn("Bot", ImGuiTableColumnFlags_WidthFixed, 110);
            ImGui::TableSetupColumn("Jumlah", ImGuiTableColumnFlags_WidthFixed, 110);
            ImGui::TableSetupColumn("Target / Stack", ImGuiTableColumnFlags_WidthFixed, 130);
            ImGui::TableSetupColumn("Catatan", ImGuiTableColumnFlags_WidthStretch);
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
            ImGui::InputTextWithHint("##tc_f", "Filter log semua bot...", ui.console_search, sizeof(ui.console_search));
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
    p.obj["autoStartFleet"] = mini_json::Value::make_bool(ui.app_cfg_edit.autoStartFleet);
    p.obj["hideNonSchematicCoords"] = mini_json::Value::make_bool(ui.app_cfg_edit.hideNonSchematicCoords);
    p.obj["maxBotsPerProxy"] = mini_json::Value::make_num(ui.app_cfg_edit.maxBotsPerProxy);
    p.obj["renderDistanceTarget"] = mini_json::Value::make_num(ui.app_cfg_edit.renderDistanceTarget);
    p.obj["discordWebhookUrl"] = mini_json::Value::make_str(ui.discord_url_buf);
    g_backend.post_async("/api/settings/app", p);
}

// ========================================================================= //
// Page: Settings
// ========================================================================= //
void render_page_settings(UiState& ui, const BackendSnapshot& snap) {
    if (!ui.app_cfg_synced && snap.backendOnline) {
        ui.app_cfg_edit = snap.appConfig;
        ui.coords_hidden_runtime = snap.appConfig.hideNonSchematicCoords;
        parse_hex_rgb(snap.appConfig.customAccent, ui.custom_accent_rgb);
        std::snprintf(ui.discord_url_buf, sizeof(ui.discord_url_buf), "%s", snap.appConfig.discordWebhookUrl.c_str());
        ui.app_cfg_synced = true;
    }

    if (!ImGui::BeginChild("##settings_scroll", ImGui::GetContentRegionAvail(), 0)) {
        ImGui::EndChild();
        return;
    }

    float col_w = (ImGui::GetContentRegionAvail().x - 12.0f) * 0.5f;
    bool changed = false;

    ImGui::BeginGroup();

    if (BeginCard("set_perf", FA_BOLT "  Performance & Privacy", ImVec2(col_w, 0))) {
        ImGui::SetNextItemWidth(ImGui::GetContentRegionAvail().x - 110.0f);
        if (ImGui::SliderInt("FPS Limit", &ui.app_cfg_edit.frameLimit, 24, 144, "%d FPS")) changed = true;
        ImGui::TextColored(g_theme.text_muted, "Frame rate aktual: %.0f FPS", ImGui::GetIO().Framerate);
        ImGui::Spacing();
        ImGui::AlignTextToFramePadding();
        ImGui::Text("Sembunyikan Koordinat Non-Schematic");
        ImGui::SameLine(ImGui::GetWindowContentRegionMax().x - 42.0f);
        if (ToggleSwitch("##hide_coords", &ui.app_cfg_edit.hideNonSchematicCoords)) {
            ui.coords_hidden_runtime = ui.app_cfg_edit.hideNonSchematicCoords;
            changed = true;
        }
    }
    EndCard();

    ImGui::Spacing();

    if (BeginCard("set_appear", FA_GEM "  Tema & Tampilan", ImVec2(col_w, 0))) {
        const ThemePresetInfo* presets = get_theme_presets();
        const char* names[kBuiltinThemeCount + 1];
        for (int i = 0; i <= kBuiltinThemeCount; ++i) names[i] = presets[i].name;

        ImGui::SetNextItemWidth(ImGui::GetContentRegionAvail().x - 120.0f);
        if (ImGui::Combo("Theme Preset", &ui.app_cfg_edit.themePreset, names, kBuiltinThemeCount + 1)) {
            changed = true;
            ui.theme_dirty = true;
        }

        ImGui::Spacing();
        ImDrawList* dl = ImGui::GetWindowDrawList();
        for (int k = 0; k < kBuiltinThemeCount; ++k) {
            if (k > 0) ImGui::SameLine(0, 8);
            ImVec2 sp = ImGui::GetCursorScreenPos();
            char cid[32];
            std::snprintf(cid, sizeof(cid), "##set_sw%d", k);
            if (ImGui::InvisibleButton(cid, ImVec2(26, 26))) {
                ui.app_cfg_edit.themePreset = k;
                changed = true;
                ui.theme_dirty = true;
                g_sfx.play(SfxKind::Click);
            }
            ImVec2 c(sp.x + 13.0f, sp.y + 13.0f);
            dl->AddCircleFilled(c, 11.0f, ImGui::GetColorU32(presets[k].color));
            if (ui.app_cfg_edit.themePreset == k || ImGui::IsItemHovered()) {
                dl->AddCircle(c, 12.5f, IM_COL32(255, 255, 255, ui.app_cfg_edit.themePreset == k ? 255 : 150), 20, 2.0f);
            }
            if (ImGui::IsItemHovered()) ImGui::SetTooltip("%s", presets[k].name);
        }

        ImGui::Spacing();
        ImGui::SetNextItemWidth(ImGui::GetContentRegionAvail().x - 140.0f);
        if (ImGui::ColorEdit3("Custom Accent", ui.custom_accent_rgb)) {
            ui.app_cfg_edit.themePreset = kCustomThemeId;
            ui.app_cfg_edit.customAccent = format_rgb_hex(ui.custom_accent_rgb);
            changed = true;
            ui.theme_dirty = true;
        }
        ImGui::SetNextItemWidth(ImGui::GetContentRegionAvail().x - 140.0f);
        if (ImGui::SliderFloat("Corner Rounding", &ui.app_cfg_edit.rounding, 0.0f, 16.0f, "%.0f px")) {
            changed = true;
            ui.theme_dirty = true;
        }
    }
    EndCard();

    ImGui::EndGroup();
    ImGui::SameLine(0, 12.0f);
    ImGui::BeginGroup();

    if (BeginCard("set_discord", FA_SHIELD "  Discord Webhook Alerts", ImVec2(col_w, 0))) {
        bool has_wh = ui.discord_url_buf[0] != '\0';
        StatusPill(has_wh ? "Webhook Aktif" : "Belum Diatur",
                   has_wh ? g_theme.online : g_theme.text_muted,
                   has_wh ? ImVec4(0.06f, 0.20f, 0.15f, 1.0f) : g_theme.bg_nav);
        ImGui::Spacing();
        ImGui::TextWrapped("Semua notifikasi (Stranger terdeteksi, Durability kritis, dll) dikirim penuh melalui Discord Webhook.");
        ImGui::Spacing();
        ImGui::SetNextItemWidth(ImGui::GetContentRegionAvail().x);
        ImGui::InputTextWithHint("##dc_url", "https://discord.com/api/webhooks/...", ui.discord_url_buf, sizeof(ui.discord_url_buf));
        ImGui::Spacing();
        float bw = (ImGui::GetContentRegionAvail().x - 8.0f) * 0.5f;
        if (AccentButton(FA_CHECK "  Simpan Webhook", ImVec2(bw, 30))) {
            ui.app_cfg_edit.discordWebhookUrl = ui.discord_url_buf;
            changed = true;
            ui.show_toast("Discord Webhook disimpan!");
        }
        ImGui::SameLine(0, 8);
        if (SubtleButton(FA_BOLT "  Test Discord", ImVec2(bw, 30))) {
            ui.app_cfg_edit.discordWebhookUrl = ui.discord_url_buf;
            push_app_config_save(ui);
            auto p = mini_json::Value::make_obj();
            p.obj["discordWebhookUrl"] = mini_json::Value::make_str(ui.discord_url_buf);
            g_backend.post_async("/api/settings/discord/test", p, [&ui](const HttpResponse& r) {
                if (r.ok) {
                    ui.show_toast("Test Discord Webhook berhasil terkirim!");
                } else {
                    ui.show_toast(r.error.empty() ? "Gagal kirim test Discord" : r.error.c_str());
                }
            });
        }
    }
    EndCard();

    ImGui::Spacing();

    if (BeginCard("set_fleet", FA_GEAR "  Fleet Defaults", ImVec2(col_w, 0))) {
        ImGui::AlignTextToFramePadding(); ImGui::Text("Auto-Start Fleet saat dibuka");
        ImGui::SameLine(ImGui::GetWindowContentRegionMax().x - 42.0f);
        if (ToggleSwitch("##auto_start_fl", &ui.app_cfg_edit.autoStartFleet)) changed = true;

        ImGui::Spacing();
        ImGui::SetNextItemWidth(140);
        if (ImGui::InputInt("Max Bots per Proxy IP", &ui.app_cfg_edit.maxBotsPerProxy, 1, 2)) {
            ui.app_cfg_edit.maxBotsPerProxy = std::clamp(ui.app_cfg_edit.maxBotsPerProxy, 1, 20);
            changed = true;
        }
        ImGui::SetNextItemWidth(140);
        if (ImGui::InputInt("Target Render Distance (chunk)", &ui.app_cfg_edit.renderDistanceTarget, 4, 8)) {
            ui.app_cfg_edit.renderDistanceTarget = std::clamp(ui.app_cfg_edit.renderDistanceTarget, 4, 96);
            changed = true;
        }
    }
    EndCard();

    ImGui::Spacing();

    if (BeginCard("set_about", FA_ROBOT "  About ISANC v3.0", ImVec2(col_w, 0))) {
        if (ui.art.hero_banner.gl_id != 0) {
            float bw = ImGui::GetContentRegionAvail().x;
            float bh = std::min(88.0f, bw * 0.25f);
            ImVec2 bp = ImGui::GetCursorScreenPos();
            ImDrawList* dl = ImGui::GetWindowDrawList();
            dl->AddImageRounded(
                ImTextureRef(static_cast<ImTextureID>(ui.art.hero_banner.gl_id)),
                bp, ImVec2(bp.x + bw, bp.y + bh),
                ImVec2(0, 0), ImVec2(1, 1),
                IM_COL32(255, 255, 255, 225), 10.0f
            );
            dl->AddRect(bp, ImVec2(bp.x + bw, bp.y + bh), ImGui::GetColorU32(g_theme.border), 10.0f);
            ImGui::Dummy(ImVec2(bw, bh + 6.0f));
        }
        if (g_fonts.semibold) ImGui::PushFont(g_fonts.semibold);
        ImGui::TextColored(g_theme.text_primary, "ISANC v3.0 — Native Bedrock Suite");
        if (g_fonts.semibold) ImGui::PopFont();
        ImGui::TextColored(g_theme.text_muted, "100%% Standalone Native (Rust Core + SDL2/OpenGL • Zero-Port • NetherNet + RakNet)");
    }
    EndCard();

    ImGui::EndGroup();
    ImGui::EndChild();

    if (changed) {
        push_app_config_save(ui);
        if (ui.theme_dirty) {
            apply_lucifer_theme(ui.app_cfg_edit.themePreset, ui.app_cfg_edit.rounding, ui.custom_accent_rgb);
            ui.theme_dirty = false;
        }
    }
}
