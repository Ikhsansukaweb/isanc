#include "net_client.h"
#include "isanc_core.h"

#include <algorithm>
#include <chrono>
#include <cstdlib>
#include <cstring>

BackendClient g_backend;

BackendClient::BackendClient() = default;

BackendClient::~BackendClient() {
    stop();
}

void BackendClient::start(const std::string& data_dir) {
    if (running_.load()) return;
    data_dir_ = data_dir;
    isanc_core_init(data_dir_.c_str());
    running_.store(true);
    poll_thread_ = std::thread(&BackendClient::poll_loop, this);
    op_thread_ = std::thread(&BackendClient::op_loop, this);
}

void BackendClient::stop() {
    if (!running_.exchange(false)) return;
    op_cv_.notify_all();
    if (poll_thread_.joinable()) poll_thread_.join();
    if (op_thread_.joinable()) op_thread_.join();
    isanc_core_shutdown();
}

BackendSnapshot BackendClient::snapshot() const {
    std::lock_guard<std::mutex> lk(snap_mtx_);
    return snap_;
}

void BackendClient::set_focus_bot(const std::string& bot_id, int world_y_offset, bool fetch_worldslice, int world_half_size, bool world_lock_y, int world_locked_y,
                                  bool fetch_world3d, int world3d_radius, bool world3d_cut_enabled, int world3d_cut_y) {
    std::lock_guard<std::mutex> lk(focus_mtx_);
    focus_bot_id_ = bot_id;
    world_y_offset_ = world_y_offset;
    world_half_size_ = world_half_size;
    world_lock_y_ = world_lock_y;
    world_locked_y_ = world_locked_y;
    fetch_worldslice_ = fetch_worldslice;
    fetch_world3d_ = fetch_world3d;
    world3d_radius_ = world3d_radius;
    world3d_cut_enabled_ = world3d_cut_enabled;
    world3d_cut_y_ = world3d_cut_y;
}

void BackendClient::trigger_refresh() {
    refresh_now_.store(true);
}

void BackendClient::post_async(const std::string& path, const mini_json::Value& body,
                               std::function<void(const HttpResponse&)> cb) {
    std::string payload = mini_json::dump(body);
    {
        std::lock_guard<std::mutex> lk(op_mtx_);
        op_queue_.push(QueuedOp{ "POST", path, std::move(payload), std::move(cb) });
    }
    op_cv_.notify_one();
}

void BackendClient::del_async(const std::string& path, std::function<void(const HttpResponse&)> cb) {
    {
        std::lock_guard<std::mutex> lk(op_mtx_);
        op_queue_.push(QueuedOp{ "DELETE", path, "", std::move(cb) });
    }
    op_cv_.notify_one();
}

HttpResponse BackendClient::request_sync(const std::string& method, const std::string& path,
                                         const std::string& body, int /*timeout_ms*/) {
    HttpResponse res;
    int32_t status = 0;
    char* raw = isanc_core_request(method.c_str(), path.c_str(), body.c_str(), &status);
    if (!raw) {
        res.status = 500;
        res.error = "Native core null response";
        return res;
    }
    res.status = static_cast<int>(status);
    res.body.assign(raw);
    isanc_free_string(raw);
    res.ok = (res.status >= 200 && res.status < 300);
    if (!res.ok) {
        mini_json::Value j;
        if (mini_json::parse(res.body, j)) {
            res.error = j.get("error").as_str("Error " + std::to_string(res.status));
        } else {
            res.error = "Error " + std::to_string(res.status);
        }
    }
    return res;
}

void BackendClient::op_loop() {
    while (running_.load()) {
        QueuedOp op;
        {
            std::unique_lock<std::mutex> lk(op_mtx_);
            op_cv_.wait(lk, [&] { return !running_.load() || !op_queue_.empty(); });
            if (!running_.load()) break;
            op = std::move(op_queue_.front());
            op_queue_.pop();
        }
        HttpResponse r = request_sync(op.method, op.path, op.body, 0);
        if (op.cb) op.cb(r);
        refresh_now_.store(true);
    }
}

void BackendClient::poll_loop() {
    int tick = 0;
    while (running_.load()) {
        BackendSnapshot next = snapshot();
        HttpResponse bots_r = request_sync("GET", "/api/bots", "", 0);
        if (bots_r.ok) {
            next.backendOnline = true;
            next.lastError.clear();
            parse_bots_json(bots_r.body, next.bots);
        } else {
            next.backendOnline = false;
            next.lastError = bots_r.error;
        }

        if (next.backendOnline) {
            std::string fbot;
            int yoff = 0;
            int whs = 0;
            bool lock_y = false;
            int locked_y = 0;
            bool need_ws = false;
            bool need_w3d = false;
            int w3d_rad = 32;
            bool w3d_cut_en = false;
            int w3d_cut_y = 80;
            {
                std::lock_guard<std::mutex> lk(focus_mtx_);
                fbot = focus_bot_id_;
                yoff = world_y_offset_;
                whs = world_half_size_;
                lock_y = world_lock_y_;
                locked_y = world_locked_y_;
                need_ws = fetch_worldslice_;
                need_w3d = fetch_world3d_;
                w3d_rad = world3d_radius_;
                w3d_cut_en = world3d_cut_enabled_;
                w3d_cut_y = world3d_cut_y_;
            }
            if (need_ws && !fbot.empty()) {
                std::string url = "/api/bot/" + fbot + "/worldslice?halfSize=" + std::to_string(whs) + "&yOffset=" + std::to_string(yoff);
                if (lock_y) url += "&fixedY=" + std::to_string(locked_y);
                HttpResponse ws_r = request_sync("GET", url, "", 0);
                if (ws_r.ok) parse_worldslice_json(ws_r.body, fbot, next.worldSlice);
            }
            if (need_w3d && !fbot.empty()) {
                if (fetch_world3d_direct(fbot, w3d_rad, w3d_cut_en, w3d_cut_y, next.world3d)) {
                    std::string bot_uname;
                    for (const auto& b : next.bots) {
                        if (b.id == fbot) { bot_uname = b.username; break; }
                    }
                    sync_world3d_skins(fbot, bot_uname, next.world3d);
                }
            }

            if (tick % 4 == 0 || refresh_now_.exchange(false)) {
                HttpResponse px_r = request_sync("GET", "/api/proxies", "", 0);
                if (px_r.ok) parse_proxies_json(px_r.body, next.proxies);

                HttpResponse pr_r = request_sync("GET", "/api/profiles", "", 0);
                if (pr_r.ok) parse_profiles_json(pr_r.body, next.profiles);

                HttpResponse sc_r = request_sync("GET", "/api/scripts", "", 0);
                if (sc_r.ok) parse_scripts_json(sc_r.body, next);

                HttpResponse ec_r = request_sync("GET", "/api/economy?hours=24", "", 0);
                if (ec_r.ok) parse_economy_json(ec_r.body, next.economy);

                HttpResponse cfg_r = request_sync("GET", "/api/settings/app", "", 0);
                if (cfg_r.ok) parse_app_config_json(cfg_r.body, next.appConfig);

                HttpResponse sch_r = request_sync("GET", "/api/schematics", "", 0);
                if (sch_r.ok) parse_schematics_json(sch_r.body, next.schematicFiles);
            }
        }

        {
            std::lock_guard<std::mutex> lk(snap_mtx_);
            snap_ = std::move(next);
        }

        tick++;
        for (int i = 0; i < 2; ++i) {
            if (!running_.load() || refresh_now_.load()) break;
            std::this_thread::sleep_for(std::chrono::milliseconds(50));
        }
    }
}

bool BackendClient::parse_bots_json(const std::string& body, std::vector<BotSnapshot>& out) {
    mini_json::Value root;
    if (!mini_json::parse(body, root) || !root.is_array()) return false;
    out.clear();
    for (const auto& b : root.arr) {
        BotSnapshot s;
        s.id = b.get("id").as_str();
        const auto& cfg = b.get("config");
        s.username = cfg.get("username").as_str();
        s.host = cfg.get("host").as_str();
        s.port = cfg.get("port").as_int(19132);
        s.version = cfg.get("version").as_str();
        s.offline = cfg.get("offline").as_bool();

        s.status = b.get("status").as_str();
        s.paused = b.get("paused").as_bool();
        s.error = b.get("error").as_str();
        s.kickReason = b.get("kickReason").as_str();
        const auto& msa = b.get("msaCode");
        if (msa.is_object()) {
            s.msaCode = msa.get("user_code").as_str();
            s.msaUrl = msa.get("verification_uri").as_str();
        }
        s.proxyId = b.get("proxyId").as_str();
        s.proxyLabel = b.get("proxyLabel").as_str("Direct");
        s.pingMs = b.get("pingMs").is_number() ? b.get("pingMs").as_int(-1) : -1;
        s.renderDistance = b.get("renderDistance").as_int(0);
        s.uptimeSec = b.get("uptimeSec").as_int(0);

        const auto& pos = b.get("position");
        if (pos.is_object()) {
            s.posX = pos.get("x").as_double(0);
            s.posY = pos.get("y").as_double(64);
            s.posZ = pos.get("z").as_double(0);
        }
        s.yaw = static_cast<float>(b.get("yaw").as_double(0));
        s.pitch = static_cast<float>(b.get("pitch").as_double(0));
        s.onGround = b.get("onGround").as_bool(true);
        s.sneaking = b.get("sneaking").as_bool(false);
        s.sprinting = b.get("sprinting").as_bool(false);
        s.sprintEnabled = b.get("sprintEnabled").as_bool(true);
        s.health = b.get("health").as_double(20.0);
        s.food = b.get("food").as_double(20.0);

        s.autoEat = b.get("autoEat").as_bool(true);
        s.afk = b.get("afk").as_bool();
        s.autoSell = b.get("autoSell").as_bool();
        s.autoSellMode = b.get("autoSellMode").as_str("container");
        if (s.autoSellMode.empty()) s.autoSellMode = "container";
        s.autoPay = b.get("autoPay").as_bool();
        s.autoPayTarget = b.get("autoPayTarget").as_str();
        s.autoReconnect = b.get("autoReconnect").as_bool(true);
        s.selectedHotbarSlot = b.get("selectedHotbarSlot").as_int(0);

        auto parse_slot = [](const mini_json::Value& sl) -> InvSlot {
            InvSlot slot_out;
            if (sl.is_object()) {
                slot_out.empty = false;
                slot_out.name = sl.get("name").as_str();
                slot_out.displayName = sl.get("displayName").as_str();
                slot_out.displayColor = sl.get("displayColor").as_str();
                for (const auto& l : sl.get("lore").arr) {
                    std::string ls = l.as_str();
                    if (!ls.empty()) slot_out.lore.push_back(std::move(ls));
                }
                slot_out.count = sl.get("count").as_int(1);
                slot_out.durability = sl.get("durability").is_number() ? sl.get("durability").as_int(-1) : -1;
                slot_out.max_durability = sl.get("maxDurability").is_number() ? sl.get("maxDurability").as_int(-1) : -1;
                slot_out.durability_pct = sl.get("durabilityPercent").is_number() ? sl.get("durabilityPercent").as_int(-1) : -1;
            }
            return slot_out;
        };

        for (const auto& sl : b.get("inventory").arr) {
            s.inventory.push_back(parse_slot(sl));
        }
        s.armor.clear();
        for (const auto& sl : b.get("armor").arr) {
            s.armor.push_back(parse_slot(sl));
        }
        while (s.armor.size() < 4) s.armor.push_back(InvSlot{});
        s.offhand = parse_slot(b.get("offhand"));

        const auto& cont = b.get("container");
        if (cont.is_object()) {
            s.containerOpen = cont.get("open").as_bool();
            s.containerType = cont.get("windowType").as_str();
            for (const auto& sl : cont.get("slots").arr) {
                s.containerSlots.push_back(parse_slot(sl));
            }
        }

        const auto& se = b.get("signEditor");
        if (se.is_object()) {
            s.signEditor.open = se.get("open").as_bool();
            s.signEditor.isFront = se.get("isFront").as_bool(true);
            s.signEditor.inputLine = std::clamp(se.get("inputLine").as_int(0), 0, 3);
            s.signEditor.openedAt = se.get("openedAt").as_i64(0);
            const auto& sp = se.get("position");
            if (sp.is_object()) {
                s.signEditor.x = sp.get("x").as_int();
                s.signEditor.y = sp.get("y").as_int();
                s.signEditor.z = sp.get("z").as_int();
            }
            const auto& slines = se.get("lines").arr;
            for (size_t i = 0; i < 4 && i < slines.size(); ++i) {
                s.signEditor.lines[i] = slines[i].as_str();
            }
        }

        const auto& sb = b.get("scoreboard");
        if (sb.is_object()) {
            s.scoreboardTitle = sb.get("title").as_str();
            for (const auto& ln : sb.get("lines").arr) {
                std::string txt = ln.is_object() ? ln.get("text").as_str() : ln.as_str();
                if (!txt.empty()) s.scoreboardLines.push_back(std::move(txt));
            }
        }

        const auto& mf = b.get("modalForm");
        if (mf.is_object()) {
            s.modalForm.open = mf.get("open").as_bool();
            s.modalForm.formId = mf.get("formId").as_int();
            s.modalForm.type = mf.get("type").as_str();
            s.modalForm.title = mf.get("title").as_str();
            s.modalForm.content = mf.get("content").as_str();
            s.modalForm.openedAt = mf.get("openedAt").as_i64(0);
            for (const auto& btn : mf.get("buttons").arr) {
                ModalFormButton mb;
                mb.index = btn.get("index").as_int(static_cast<int>(s.modalForm.buttons.size()));
                mb.text = btn.get("text").as_str();
                s.modalForm.buttons.push_back(std::move(mb));
            }
            for (const auto& el : mf.get("elements").arr) {
                ModalFormElement me;
                me.index = el.get("index").as_int(static_cast<int>(s.modalForm.elements.size()));
                me.type = el.get("type").as_str();
                me.text = el.get("text").as_str();
                me.placeholder = el.get("placeholder").as_str();
                const auto& def = el.get("default");
                if (def.is_string()) me.defaultStr = def.as_str();
                else if (def.is_bool()) me.defaultBool = def.as_bool();
                else if (def.is_number()) me.defaultNum = def.as_double();
                me.minVal = el.get("min").as_double(0.0);
                me.maxVal = el.get("max").as_double(100.0);
                me.stepVal = el.get("step").as_double(1.0);
                for (const auto& op : el.get("options").arr) {
                    me.options.push_back(op.as_str());
                }
                s.modalForm.elements.push_back(std::move(me));
            }
        }

        for (const auto& np : b.get("nearbyPlayers").arr) {
            NearbyPlayer p;
            p.name = np.get("name").as_str();
            p.distance = np.get("distance").is_number() ? np.get("distance").as_double(-1.0) : -1.0;
            s.nearbyPlayers.push_back(std::move(p));
        }

        const auto& pc = b.get("pacing");
        if (pc.is_object()) {
            s.pacing.sellMoveMinMs = pc.get("sellMoveMinMs").as_int(180);
            s.pacing.sellMoveMaxMs = pc.get("sellMoveMaxMs").as_int(300);
            s.pacing.sellMicroPauseProb = pc.get("sellMicroPauseProb").as_double(0.1);
            s.pacing.sellPreConfirmMinMs = pc.get("sellPreConfirmMinMs").as_int(500);
            s.pacing.sellPreConfirmMaxMs = pc.get("sellPreConfirmMaxMs").as_int(900);
            s.pacing.sellPostConfirmMinMs = pc.get("sellPostConfirmMinMs").as_int(1000);
            s.pacing.sellPostConfirmMaxMs = pc.get("sellPostConfirmMaxMs").as_int(1700);
            s.pacing.reconnectDelayMs = pc.get("reconnectDelayMs").as_int(10000);
        }

        const auto& sf = b.get("safety");
        if (sf.is_object()) {
            for (const auto& w : sf.get("whitelist").arr) {
                s.safety.whitelist.push_back(w.as_str());
            }
            s.safety.strangerAction = sf.get("strangerAction").as_str("alert");
            s.safety.strangerRadius = sf.get("strangerRadius").as_int(24);
            s.safety.homeCommand = sf.get("homeCommand").as_str("/home");
            s.safety.minDurabilityStop = sf.get("minDurabilityStop").as_int(15);
            s.safety.autoSwitchPickaxe = sf.get("autoSwitchPickaxe").as_bool(true);
            s.safety.alertLowDurability = sf.get("alertLowDurability").as_bool(true);
        }

        const auto& au = b.get("automation");
        if (au.is_object()) {
            s.automation.afkMinerEnabled = au.get("afkMiner").get("enabled").as_bool();
            s.automation.afkMinerIntervalMs = au.get("afkMiner").get("intervalMs").as_int(260);
            s.automation.mobGrinderEnabled = au.get("mobGrinder").get("enabled").as_bool();
            s.automation.mobGrinderRange = au.get("mobGrinder").get("range").as_double(4.0);
            s.automation.mobGrinderMinMs = au.get("mobGrinder").get("minIntervalMs").as_int(650);
            s.automation.mobGrinderMaxMs = au.get("mobGrinder").get("maxIntervalMs").as_int(1100);
            s.automation.cmdSchedEnabled = au.get("commandScheduler").get("enabled").as_bool();
            s.automation.cmdSchedCommand = au.get("commandScheduler").get("command").as_str("/bal");
            s.automation.cmdSchedIntervalSec = au.get("commandScheduler").get("intervalSec").as_int(300);
            s.automation.cmdSchedJitterSec = au.get("commandScheduler").get("jitterSec").as_int(30);
            s.automation.autoPlaceEnabled = au.get("autoPlace").get("enabled").as_bool();
            s.automation.autoPlaceIntervalMs = au.get("autoPlace").get("intervalMs").as_int(1200);
            s.automation.autoPlaceSlot = au.get("autoPlace").get("hotbarSlot").as_int(0);
            const auto& ad = au.get("autoDrop");
            if (ad.is_object()) {
                s.automation.autoDropEnabled = ad.get("enabled").as_bool();
                s.automation.autoDropIntervalMs = ad.get("intervalMs").as_int(2500);
                std::string bl;
                for (const auto& item : ad.get("blacklist").arr) {
                    if (!bl.empty()) bl += ",";
                    bl += item.as_str();
                }
                if (!bl.empty()) s.automation.autoDropBlacklist = std::move(bl);
            }
            const auto& at = au.get("autoTotem");
            if (at.is_object()) {
                s.automation.autoTotemEnabled = at.get("enabled").as_bool();
                s.automation.autoTotemIntervalMs = at.get("intervalMs").as_int(1200);
            }
            const auto& aap = au.get("antiAfkPro");
            if (aap.is_object()) {
                s.automation.antiAfkProEnabled = aap.get("enabled").as_bool();
                std::string md = aap.get("mode").as_str();
                if (!md.empty()) s.automation.antiAfkProMode = std::move(md);
                s.automation.antiAfkProIntervalSec = aap.get("intervalSec").as_int(45);
                s.automation.antiAfkProJump = aap.get("jump").as_bool(true);
                s.automation.antiAfkProSneak = aap.get("sneak").as_bool(false);
                s.automation.antiAfkProSwing = aap.get("swing").as_bool(true);
            }
        }

        const auto& sc = b.get("schematic");
        if (sc.is_object()) {
            s.schematic.fileName = sc.get("fileName").as_str();
            s.schematic.state = sc.get("state").as_str("idle");
            s.schematic.statusText = sc.get("statusText").as_str();
            s.schematic.rotation = sc.get("rotation").as_int(0);
            s.schematic.cornerAnchor = sc.get("cornerAnchor").as_str("nw");
            s.schematic.width = sc.get("width").as_int(0);
            s.schematic.height = sc.get("height").as_int(0);
            s.schematic.length = sc.get("length").as_int(0);
            s.schematic.teamSlot = sc.get("teamSlot").as_int(0);
            s.schematic.teamTotal = std::max(1, sc.get("teamTotal").as_int(1));
            s.schematic.missingMaterial = sc.get("missingMaterial").as_str();
            const auto& stats = sc.get("stats");
            if (stats.is_object()) {
                s.schematic.totalBlocks = stats.get("totalBlocks").as_int(0);
                s.schematic.builtBlocks = stats.get("builtBlocks").as_int(0);
                s.schematic.wrongBlocks = stats.get("wrongBlocks").as_int(0);
                s.schematic.currentLayerY = stats.get("currentLayerY").as_int(0);
                s.schematic.totalLayers = stats.get("totalLayers").as_int(0);
            }
            const auto& ep = sc.get("easyplace");
            if (ep.is_object()) {
                s.schematic.epMode = ep.get("mode").as_str("autorotate_verified");
                s.schematic.epAutoSelect = ep.get("autoSelectMaterial").as_bool(true);
                s.schematic.epTakeFromInv = ep.get("takeFromInventory").as_bool(true);
                s.schematic.epAutoSwapBack = ep.get("autoSwapBack").as_bool(true);
                s.schematic.epReturnSlot = ep.get("returnHotbarSlot").as_int(0);
                s.schematic.epBlockWrongFacing = ep.get("blockWrongFacing").as_bool(true);
                s.schematic.epClearWrong = ep.get("clearWrongBlocks").as_bool(true);
                s.schematic.epLayerByLayer = ep.get("layerByLayer").as_bool(true);
                s.schematic.epTeamMode = ep.get("teamMode").as_bool(false);
                s.schematic.epMaxReach = static_cast<float>(ep.get("maxReach").as_double(4.35));
                s.schematic.epPlaceDelayMs = ep.get("placeDelayMs").as_int(210);
                s.schematic.epPickDelayTicks = ep.get("pickDelayTicks").as_int(4);
                s.schematic.epRefreshHeldSlot = ep.get("refreshHeldSlot").as_bool(true);
                s.schematic.epStrictMaterial = ep.get("strictMaterial").as_bool(false);
                s.schematic.epAutoOrder = ep.get("autoOrderEnabled").as_bool(true);
                s.schematic.epTryAhFirst = ep.get("tryAhFirst").as_bool(true);
                s.schematic.epOrderMarkupPct = static_cast<int>(ep.get("orderMarkupPct").as_double(5.0));
                s.schematic.epMaxPrice = ep.get("maxPricePerItem").as_int(0);
                s.schematic.epFallbackPrice = ep.get("fallbackUnitPrice").as_int(150);
                s.schematic.epReserveBal = ep.get("reserveBalance").as_int(0);
            }
            const auto& org = sc.get("origin");
            if (org.is_object()) {
                s.schematic.hasOrigin = true;
                s.schematic.originX = org.get("x").as_int(0);
                s.schematic.originY = org.get("y").as_int(-50);
                s.schematic.originZ = org.get("z").as_int(0);
            }
        }

        const auto& qr = b.get("quarry");
        if (qr.is_object()) {
            s.quarry.state = qr.get("state").as_str("idle");
            s.quarry.mode = qr.get("mode").as_str("tunnel");
            s.quarry.pauseReason = qr.get("pauseReason").as_str();
            s.quarry.statusText = qr.get("statusText").as_str();
            s.quarry.currentSliceY = qr.get("currentSliceY").as_int(0);
            s.quarry.laneCurrent = qr.get("laneCurrent").as_int(0);
            s.quarry.laneTotal = qr.get("laneTotal").as_int(0);
            s.quarry.layerCurrent = qr.get("layerCurrent").as_int(0);
            s.quarry.layerTotal = qr.get("layerTotal").as_int(0);
            s.quarry.teamMode = qr.get("teamMode").as_bool(false);
            s.quarry.teamSlot = qr.get("teamSlot").as_int(0);
            s.quarry.teamTotal = std::max(1, qr.get("teamTotal").as_int(1));
            const auto& tn = qr.get("tunnel");
            if (tn.is_object()) {
                s.quarry.tunnelDir = tn.get("dir").as_str();
                s.quarry.tunnelStep = tn.get("step").as_int(0);
                s.quarry.tunnelLength = tn.get("length").as_int(0);
            }
            const auto& qs = qr.get("stats");
            if (qs.is_object()) {
                s.quarry.brokenCount = qs.get("brokenCount").as_int(0);
                s.quarry.totalBlocks = qs.get("totalBlocks").as_int(0);
                const auto& dur = qs.get("durability");
                if (dur.is_object()) {
                    s.quarry.durCurrent = dur.get("current").as_int(0);
                    s.quarry.durMax = dur.get("max").as_int(0);
                    s.quarry.durPct = dur.get("percent").as_int(0);
                }
            }
        }

        const auto& al = b.get("autoLava");
        if (al.is_object()) {
            s.autoLava.running = al.get("running").as_bool();
            s.autoLava.state = al.get("state").as_str("idle");
            s.autoLava.statusText = al.get("statusText").as_str("Idle");
            s.autoLava.teamMode = al.get("teamMode").as_bool(false);
            s.autoLava.teamSlot = al.get("teamSlot").as_int(0);
            s.autoLava.teamTotal = std::max(1, al.get("teamTotal").as_int(1));
            const auto& als = al.get("stats");
            if (als.is_object()) {
                s.autoLava.balance = als.get("balance").as_i64(0);
                s.autoLava.lastMarketBucketPrice = als.get("lastMarketBucketPrice").as_i64(0);
                s.autoLava.orderPrice = als.get("orderPrice").as_i64(0);
                s.autoLava.orderedAmount = als.get("orderedAmount").as_int(0);
                s.autoLava.deliveredCount = als.get("deliveredCount").as_int(0);
                s.autoLava.ordersPlaced = als.get("ordersPlaced").as_int(0);
                s.autoLava.bucketsCollected = als.get("bucketsCollected").as_int(0);
                s.autoLava.lavaScooped = als.get("lavaScooped").as_int(0);
                s.autoLava.lavaSold = als.get("lavaSold").as_int(0);
                s.autoLava.rtpCount = als.get("rtpCount").as_int(0);
                s.autoLava.blocksBridged = als.get("blocksBridged").as_int(0);
                s.autoLava.dirtStacksBought = als.get("dirtStacksBought").as_int(0);
                s.autoLava.foodStacksBought = als.get("foodStacksBought").as_int(0);
                s.autoLava.cyclesCompleted = als.get("cyclesCompleted").as_int(0);
                s.autoLava.lastCycleProfit = als.get("lastCycleProfit").as_i64(0);
                s.autoLava.totalProfitPaid = als.get("totalProfitPaid").as_i64(0);
            }
            const auto& ali = al.get("inventory");
            if (ali.is_object()) {
                s.autoLava.emptyBuckets = ali.get("emptyBuckets").as_int(0);
                s.autoLava.lavaBuckets = ali.get("lavaBuckets").as_int(0);
                s.autoLava.bridgeBlocks = ali.get("bridgeBlocks").as_int(0);
                s.autoLava.foodCount = ali.get("foodCount").as_int(0);
                s.autoLava.freeSlots = ali.get("freeSlots").as_int(0);
            }
        }

        const auto& st = b.get("stats");
        if (st.is_object()) {
            s.soldMoney = st.get("soldMoney").as_i64(0);
            s.soldStacks = st.get("soldStacks").as_int(0);
            s.sellRuns = st.get("sellRuns").as_int(0);
            s.paidMoney = st.get("paidMoney").as_i64(0);
            s.payCount = st.get("payCount").as_int(0);
        }

        for (const auto& c : b.get("chat").arr) {
            ChatLine cl;
            cl.is_system = c.get("system").as_bool();
            cl.source = c.get("source").as_str();
            cl.message = c.get("message").as_str();
            cl.at = c.get("at").as_i64(0);
            for (const auto& sg : c.get("segments").arr) {
                ChatSegment seg;
                seg.text = sg.get("text").as_str();
                seg.color = sg.get("color").as_str();
                seg.bold = sg.get("bold").as_bool(false);
                seg.italic = sg.get("italic").as_bool(false);
                if (!seg.text.empty()) cl.segments.push_back(std::move(seg));
            }
            s.chat.push_back(std::move(cl));
        }
        for (const auto& p : b.get("packetLogs").arr) {
            PacketEntry pe;
            pe.at = p.get("at").as_i64(0);
            pe.dir = p.get("dir").as_str();
            pe.name = p.get("name").as_str();
            pe.summary = p.get("summary").as_str();
            s.packets.push_back(std::move(pe));
        }

        out.push_back(std::move(s));
    }
    return true;
}

bool BackendClient::parse_proxies_json(const std::string& body, std::vector<ProxyItem>& out) {
    mini_json::Value root;
    if (!mini_json::parse(body, root)) return false;
    out.clear();
    for (const auto& p : root.get("proxies").arr) {
        ProxyItem item;
        item.id = p.get("id").as_str();
        item.host = p.get("host").as_str();
        item.port = p.get("port").as_int(1080);
        item.username = p.get("username").as_str();
        item.password = p.get("password").as_str();
        item.status = p.get("status").as_str("Untested");
        item.pingMs = p.get("pingMs").as_int(-1);
        item.udpVerified = p.get("udpVerified").as_bool();
        item.assignedCount = p.get("assignedCount").as_int(0);
        item.lastError = p.get("lastError").as_str();
        out.push_back(std::move(item));
    }
    return true;
}

bool BackendClient::parse_profiles_json(const std::string& body, std::vector<ProfileItem>& out) {
    mini_json::Value root;
    if (!mini_json::parse(body, root)) return false;
    out.clear();
    for (const auto& p : root.get("profiles").arr) {
        ProfileItem it;
        it.id = p.get("id").as_str();
        it.name = p.get("name").as_str();
        it.host = p.get("host").as_str();
        it.port = p.get("port").as_int(19132);
        it.version = p.get("version").as_str();
        it.username = p.get("username").as_str();
        it.offline = p.get("offline").as_bool();
        it.proxyId = p.get("proxyId").as_str();
        it.autoStart = p.get("autoStart").as_bool();
        it.autoSell = p.get("autoSell").as_bool();
        it.autoPay = p.get("autoPay").as_bool();
        it.autoPayTarget = p.get("autoPayTarget").as_str();
        out.push_back(std::move(it));
    }
    return true;
}

bool BackendClient::parse_scripts_json(const std::string& body, BackendSnapshot& dst) {
    mini_json::Value root;
    if (!mini_json::parse(body, root)) return false;
    dst.scripts.clear();
    for (const auto& f : root.get("files").arr) {
        dst.scripts.push_back({ f.get("name").as_str(), f.get("content").as_str() });
    }
    const auto& st = root.get("state");
    const auto& run = st.get("running");
    dst.scriptRunning = run.is_object();
    if (dst.scriptRunning) {
        dst.runningScriptName = run.get("scriptName").as_str();
        dst.runningScriptBot = run.get("botName").as_str();
    } else {
        dst.runningScriptName.clear();
        dst.runningScriptBot.clear();
    }
    dst.scriptLogs.clear();
    for (const auto& lg : st.get("logs").arr) {
        dst.scriptLogs.push_back({ lg.get("at").as_i64(0), lg.get("level").as_str(), lg.get("message").as_str() });
    }
    return true;
}

bool BackendClient::parse_economy_json(const std::string& body, EconomySummary& out) {
    mini_json::Value root;
    if (!mini_json::parse(body, root)) return false;
    const auto& t = root.get("totals");
    out.sellTotal = t.get("sellTotal").as_i64(0);
    out.sellStacks = t.get("sellStacks").as_int(0);
    out.sellCount = t.get("sellCount").as_int(0);
    out.payTotal = t.get("payTotal").as_i64(0);
    out.payCount = t.get("payCount").as_int(0);
    out.lastHourSell = t.get("lastHourSell").as_i64(0);
    out.lastHourStacks = t.get("lastHourStacks").as_int(0);

    out.bots.clear();
    for (const auto& b : root.get("bots").arr) {
        out.bots.push_back({
            b.get("bot").as_str(),
            b.get("sellTotal").as_i64(0),
            b.get("sellStacks").as_int(0),
            b.get("sellCount").as_int(0),
            b.get("payTotal").as_i64(0),
            b.get("payCount").as_int(0)
        });
    }
    out.hourlySell.clear();
    for (const auto& h : root.get("hourly").arr) {
        out.hourlySell.push_back(h.get("sell").as_i64(0));
    }
    out.recent.clear();
    for (const auto& ev : root.get("recent").arr) {
        out.recent.push_back({
            ev.get("at").as_i64(0),
            ev.get("type").as_str(),
            ev.get("bot").as_str(),
            ev.get("target").as_str(),
            ev.get("amount").as_i64(0),
            ev.get("stacks").as_int(0),
            ev.get("note").as_str()
        });
    }
    return true;
}

bool BackendClient::parse_app_config_json(const std::string& body, AppConfigData& out) {
    mini_json::Value root;
    if (!mini_json::parse(body, root)) return false;
    const auto& c = root.get("config");
    if (!c.is_object()) return false;
    out.themePreset = c.get("themePreset").as_int(1);
    std::string ca = c.get("customAccent").as_str();
    out.customAccent = ca.empty() ? "#06b6d4" : ca;
    out.rounding = static_cast<float>(c.get("rounding").as_double(11.0));
    out.frameLimit = c.get("frameLimit").as_int(60);
    out.compactRows = c.get("compactRows").as_bool(false);
    out.autoStartFleet = c.get("autoStartFleet").as_bool(false);
    out.hideNonSchematicCoords = c.get("hideNonSchematicCoords").as_bool(true);
    out.maxBotsPerProxy = c.get("maxBotsPerProxy").as_int(2);
    out.renderDistanceTarget = c.get("renderDistanceTarget").as_int(96);
    out.discordWebhookUrl = c.get("discordWebhookUrl").as_str();
    out.uiScale = static_cast<float>(c.get("uiScale").as_double(1.0));
    out.enableAnimations = c.get("enableAnimations").as_bool(true);
    out.enableIntroAnim = c.get("enableIntroAnim").as_bool(true);
    out.sfxEnabled = c.get("sfxEnabled").as_bool(true);
    out.sfxVolume = static_cast<float>(c.get("sfxVolume").as_double(0.55));
    out.defaultSprint = c.get("defaultSprint").as_bool(true);
    out.rotSpeedDeg = static_cast<float>(c.get("rotSpeedDeg").as_double(36.0));
    out.combatReach = static_cast<float>(c.get("combatReach").as_double(3.0));
    out.blockReach = static_cast<float>(c.get("blockReach").as_double(4.5));
    out.silenceTimeoutSec = c.get("silenceTimeoutSec").as_int(18);
    std::string tp = c.get("transportPref").as_str();
    out.transportPref = tp.empty() ? "auto" : tp;
    out.teamModeDefault = c.get("teamModeDefault").as_bool(false);
    std::string epm = c.get("easyplaceMode").as_str();
    out.easyplaceMode = (epm.empty() || epm == "verified") ? "autorotate_verified" : epm;
    std::string asm_def = c.get("autoSellModeDefault").as_str();
    out.autoSellModeDefault = asm_def.empty() ? "container" : asm_def;
    out.autoPacketBatch = c.get("autoPacketBatch").as_bool(true);
    return true;
}

bool BackendClient::parse_schematics_json(const std::string& body, std::vector<std::string>& out) {
    mini_json::Value root;
    if (!mini_json::parse(body, root)) return false;
    out.clear();
    for (const auto& f : root.get("files").arr) {
        std::string nm = f.get("fileName").as_str();
        if (!nm.empty()) out.push_back(std::move(nm));
    }
    return true;
}

bool BackendClient::parse_worldslice_json(const std::string& body, const std::string& bot_id, WorldSlice& out) {
    mini_json::Value root;
    if (!mini_json::parse(body, root)) return false;
    const auto& sl = root.get("slice");
    if (!sl.is_object()) return false;
    out.valid = true;
    out.botId = bot_id;
    out.centerX = sl.get("centerX").as_int(0);
    out.centerY = sl.get("centerY").as_int(0);
    out.centerZ = sl.get("centerZ").as_int(0);
    out.halfSize = sl.get("halfSize").as_int(64);
    out.size = sl.get("size").as_int(129);
    out.renderDistance = sl.get("renderDistance").as_int(0);
    out.yaw = static_cast<float>(sl.get("yaw").as_double(0));
    out.grid.clear();
    for (const auto& cell : sl.get("grid").arr) {
        out.grid.push_back(cell.as_int(0));
    }
    out.players.clear();
    for (const auto& p : sl.get("players").arr) {
        out.players.push_back({
            p.get("name").as_str(),
            static_cast<float>(p.get("dx").as_double(0)),
            static_cast<float>(p.get("dz").as_double(0)),
            p.get("trusted").as_bool(false)
        });
    }
    out.path.clear();
    for (const auto& wp : sl.get("path").arr) {
        out.path.emplace_back(static_cast<float>(wp.get("dx").as_double(0)), static_cast<float>(wp.get("dz").as_double(0)));
    }
    return true;
}

bool BackendClient::fetch_world3d_direct(const std::string& bot_id, int radius, bool cut_enabled, int cut_y, World3DSnapshot& out) {
    char* meta_raw = nullptr;
    IsancBuffer buf = isanc_core_get_world3d_raw(
        bot_id.c_str(),
        radius,
        64,
        64,
        cut_enabled ? 1 : 0,
        cut_y,
        &meta_raw
    );
    if (!meta_raw) {
        if (buf.ptr) isanc_free_buffer(buf);
        return false;
    }

    mini_json::Value w;
    bool parsed = mini_json::parse(meta_raw, w) && w.is_object();
    isanc_free_string(meta_raw);
    if (!parsed) {
        if (buf.ptr) isanc_free_buffer(buf);
        return false;
    }

    out.valid = true;
    out.version = ++world3d_ver_counter_;
    out.botId = bot_id;
    out.originX = w.get("originX").as_int(0);
    out.originY = w.get("originY").as_int(0);
    out.originZ = w.get("originZ").as_int(0);
    out.radius = w.get("radius").as_int(32);
    out.minY = w.get("minY").as_int(0);
    out.maxY = w.get("maxY").as_int(0);
    out.dimension = w.get("dimension").as_int(0);
    out.renderDistance = w.get("renderDistance").as_int(0);
    out.botX = static_cast<float>(w.get("botX").as_double(0));
    out.botY = static_cast<float>(w.get("botY").as_double(0));
    out.botZ = static_cast<float>(w.get("botZ").as_double(0));
    out.yaw = static_cast<float>(w.get("yaw").as_double(0));
    out.pitch = static_cast<float>(w.get("pitch").as_double(0));
    out.botSkinHash = w.get("botSkinHash").as_str();

    const auto& st = w.get("stats");
    out.statChests = st.get("chests").as_int(0);
    out.statHoppers = st.get("hoppers").as_int(0);
    out.statMachines = st.get("machines").as_int(0);
    out.statCrops = st.get("crops").as_int(0);
    out.statLava = st.get("lava").as_int(0);
    out.statWater = st.get("water").as_int(0);

    out.voxels.clear();
    if (buf.ptr && buf.len >= 8) {
        size_t n = buf.len / 8;
        out.voxels.resize(n);
        for (size_t i = 0; i < n; ++i) {
            const uint8_t* p = buf.ptr + i * 8;
            out.voxels[i].dx = static_cast<int16_t>(static_cast<uint16_t>(p[0]) | (static_cast<uint16_t>(p[1]) << 8));
            out.voxels[i].dy = static_cast<int16_t>(static_cast<uint16_t>(p[2]) | (static_cast<uint16_t>(p[3]) << 8));
            out.voxels[i].dz = static_cast<int16_t>(static_cast<uint16_t>(p[4]) | (static_cast<uint16_t>(p[5]) << 8));
            out.voxels[i].matId = p[6];
            out.voxels[i].faceMask = p[7];
        }
    }
    if (buf.ptr) isanc_free_buffer(buf);

    out.players.clear();
    for (const auto& p : w.get("players").arr) {
        World3DPlayer wp;
        wp.name = p.get("name").as_str();
        wp.uuid = p.get("uuid").as_str();
        wp.dx = static_cast<float>(p.get("dx").as_double(0));
        wp.dy = static_cast<float>(p.get("dy").as_double(0));
        wp.dz = static_cast<float>(p.get("dz").as_double(0));
        wp.yaw = static_cast<float>(p.get("yaw").as_double(0));
        wp.trusted = p.get("trusted").as_bool(false);
        wp.skinHash = p.get("skinHash").as_str();
        out.players.push_back(std::move(wp));
    }

    out.path.clear();
    for (const auto& wp : w.get("path").arr) {
        out.path.push_back({
            static_cast<float>(wp.get("dx").as_double(0)),
            static_cast<float>(wp.get("dy").as_double(0)),
            static_cast<float>(wp.get("dz").as_double(0))
        });
    }

    out.badges.clear();
    for (const auto& bd : w.get("badges").arr) {
        out.badges.push_back({
            bd.get("kind").as_str(),
            bd.get("label").as_str(),
            static_cast<float>(bd.get("dx").as_double(0)),
            static_cast<float>(bd.get("dy").as_double(0)),
            static_cast<float>(bd.get("dz").as_double(0)),
            bd.get("count").as_int(0)
        });
    }
    return true;
}

static std::string to_lower_ascii(const std::string& s) {
    std::string out = s;
    for (char& c : out) {
        if (c >= 'A' && c <= 'Z') c = static_cast<char>(c - 'A' + 'a');
    }
    return out;
}

void BackendClient::sync_world3d_skins(const std::string& bot_id, const std::string& bot_username, World3DSnapshot& w3d) {
    struct SkinReq {
        std::string name;
        std::string uuid;
        std::string hash;
    };
    std::vector<SkinReq> reqs;
    reqs.reserve(w3d.players.size() + 1);
    if (!bot_username.empty() && !w3d.botSkinHash.empty()) {
        reqs.push_back({ bot_username, "", w3d.botSkinHash });
    }
    for (const auto& pl : w3d.players) {
        if (!pl.name.empty() && !pl.skinHash.empty()) {
            reqs.push_back({ pl.name, pl.uuid, pl.skinHash });
        }
    }

    w3d.skins.clear();
    for (const auto& r : reqs) {
        std::string key = to_lower_ascii(r.name);
        auto it = skin_cache_.find(key);
        bool need_fetch = (it == skin_cache_.end() || !it->second || it->second->hash != r.hash);
        if (need_fetch) {
            int32_t w = 0, h = 0;
            char hash_buf[64] = {};
            IsancBuffer sb = isanc_core_get_skin_rgba(
                bot_id.c_str(),
                r.name.c_str(),
                r.uuid.c_str(),
                &w,
                &h,
                hash_buf,
                sizeof(hash_buf)
            );
            if (sb.ptr && w > 0 && h > 0 && sb.len >= static_cast<size_t>(w) * static_cast<size_t>(h) * 4u) {
                auto sp = std::make_shared<PlayerSkinPixels>();
                sp->key = key;
                sp->hash = hash_buf[0] ? std::string(hash_buf) : r.hash;
                sp->width = w;
                sp->height = h;
                sp->rgba.assign(sb.ptr, sb.ptr + sb.len);
                skin_cache_[key] = sp;
                it = skin_cache_.find(key);
            }
            if (sb.ptr) isanc_free_buffer(sb);
        }
        if (it != skin_cache_.end() && it->second) {
            w3d.skins[key] = it->second;
        }
    }

    if (skin_cache_.size() > 256) {
        for (auto it = skin_cache_.begin(); it != skin_cache_.end() && skin_cache_.size() > 192; ) {
            if (w3d.skins.find(it->first) == w3d.skins.end()) {
                it = skin_cache_.erase(it);
            } else {
                ++it;
            }
        }
    }
}
