#pragma once

#include "image_loader.h"
#include "mini_json.h"
#include <cstdint>
#include <deque>
#include <mutex>
#include <string>
#include <vector>

struct InvSlot {
    bool empty = true;
    std::string name;
    int count = 0;
    int durability = -1;
    int max_durability = -1;
    int durability_pct = -1;
};

struct NearbyPlayer {
    std::string name;
    double distance = -1.0;
};

struct ChatLine {
    bool is_system = false;
    std::string source;
    std::string message;
    int64_t at = 0;
};

struct PacketEntry {
    int64_t at = 0;
    std::string dir;
    std::string name;
    std::string summary;
};

struct BotPacing {
    int sellMoveMinMs = 180;
    int sellMoveMaxMs = 300;
    double sellMicroPauseProb = 0.1;
    int sellMicroPauseMinMs = 150;
    int sellMicroPauseMaxMs = 300;
    int sellPreConfirmMinMs = 500;
    int sellPreConfirmMaxMs = 900;
    int sellPostConfirmMinMs = 1000;
    int sellPostConfirmMaxMs = 1700;
    int attackMinMs = 550;
    int attackMaxMs = 900;
    int reconnectDelayMs = 10000;
};

struct BotSafety {
    std::vector<std::string> whitelist;
    std::string strangerAction = "alert";
    int strangerRadius = 24;
    std::string homeCommand = "/home";
    int minDurabilityStop = 15;
    bool autoSwitchPickaxe = true;
    bool alertLowDurability = true;
};

struct BotAutomation {
    bool afkMinerEnabled = false;
    int afkMinerIntervalMs = 260;
    bool mobGrinderEnabled = false;
    double mobGrinderRange = 4.0;
    int mobGrinderMinMs = 650;
    int mobGrinderMaxMs = 1100;
    bool cmdSchedEnabled = false;
    std::string cmdSchedCommand = "/bal";
    int cmdSchedIntervalSec = 300;
    int cmdSchedJitterSec = 30;
    bool autoPlaceEnabled = false;
    int autoPlaceIntervalMs = 1200;
    int autoPlaceSlot = 0;
};

struct SchematicInfo {
    std::string fileName;
    std::string state = "idle";
    int totalBlocks = 0;
    int builtBlocks = 0;
    int rotation = 0;
    int width = 0, height = 0, length = 0;
    bool hasOrigin = false;
    int originX = 0, originY = 0, originZ = 0;
    std::string cornerAnchor = "nw";
    int chestCount = 0;
};

struct QuarryInfo {
    std::string state = "idle";
    std::string pauseReason;
    int brokenCount = 0;
    int totalBlocks = 0;
    int currentSliceY = 0;
    bool hasArea = false;
    int durCurrent = 0, durMax = 0, durPct = 0;
};

struct BotSnapshot {
    std::string id;
    std::string username;
    std::string host;
    int port = 19132;
    std::string version;
    bool offline = false;

    std::string status;
    bool paused = false;
    std::string error;
    std::string kickReason;
    std::string msaCode;
    std::string msaUrl;

    std::string proxyId;
    std::string proxyLabel = "Direct";
    int pingMs = -1;
    int renderDistance = 0;
    int uptimeSec = 0;

    double posX = 0, posY = 64, posZ = 0;
    float yaw = 0, pitch = 0;
    bool onGround = true;
    double health = 20.0;
    double food = 20.0;

    bool autoEat = true;
    bool afk = false;
    bool autoSell = false;
    bool autoPay = false;
    std::string autoPayTarget;
    bool autoReconnect = true;

    int selectedHotbarSlot = 0;
    std::vector<InvSlot> inventory;
    bool containerOpen = false;
    std::string containerType;
    std::vector<InvSlot> containerSlots;

    std::vector<NearbyPlayer> nearbyPlayers;
    BotPacing pacing;
    BotSafety safety;
    BotAutomation automation;
    SchematicInfo schematic;
    QuarryInfo quarry;

    int64_t soldMoney = 0;
    int soldStacks = 0;
    int sellRuns = 0;
    int64_t paidMoney = 0;
    int payCount = 0;

    std::vector<ChatLine> chat;
    std::vector<PacketEntry> packets;
};

struct WorldSlicePlayer {
    std::string name;
    float dx = 0;
    float dz = 0;
    bool trusted = false;
};

struct WorldSlice {
    bool valid = false;
    std::string botId;
    int centerX = 0, centerY = 0, centerZ = 0;
    int halfSize = 18;
    int size = 37;
    float yaw = 0.0f;
    std::vector<int> grid;
    std::vector<WorldSlicePlayer> players;
    std::vector<std::pair<float, float>> path;
};

struct ProxyItem {
    std::string id;
    std::string host;
    int port = 1080;
    std::string username;
    std::string password;
    std::string status = "Untested";
    int pingMs = -1;
    bool udpVerified = false;
    int assignedCount = 0;
    std::string lastError;
};

struct ProfileItem {
    std::string id;
    std::string name;
    std::string host;
    int port = 19132;
    std::string version;
    std::string username;
    bool offline = false;
    std::string proxyId;
    bool autoStart = false;
    bool autoSell = false;
    bool autoPay = false;
    std::string autoPayTarget;
};

struct ScriptFileItem {
    std::string name;
    std::string content;
};

struct ScriptLogEntry {
    int64_t at = 0;
    std::string level;
    std::string message;
};

struct EconomyBotRow {
    std::string bot;
    int64_t sellTotal = 0;
    int sellStacks = 0;
    int sellCount = 0;
    int64_t payTotal = 0;
    int payCount = 0;
};

struct EconomyEventRow {
    int64_t at = 0;
    std::string type;
    std::string bot;
    std::string target;
    int64_t amount = 0;
    int stacks = 0;
    std::string note;
};

struct EconomySummary {
    int64_t sellTotal = 0;
    int sellStacks = 0;
    int sellCount = 0;
    int64_t payTotal = 0;
    int payCount = 0;
    int64_t lastHourSell = 0;
    int lastHourStacks = 0;
    std::vector<EconomyBotRow> bots;
    std::vector<int64_t> hourlySell;
    std::vector<EconomyEventRow> recent;
};

struct AppConfigData {
    int themePreset = 1;
    std::string customAccent = "#06b6d4";
    float rounding = 11.0f;
    int frameLimit = 60;
    bool compactRows = false;
    bool autoStartFleet = false;
    bool hideNonSchematicCoords = true;
    int maxBotsPerProxy = 2;
    int renderDistanceTarget = 96;
    std::string discordWebhookUrl;
};

struct BackendSnapshot {
    bool backendOnline = false;
    std::string lastError;
    std::vector<BotSnapshot> bots;
    std::vector<ProxyItem> proxies;
    std::vector<ProfileItem> profiles;
    std::vector<ScriptFileItem> scripts;
    bool scriptRunning = false;
    std::string runningScriptName;
    std::string runningScriptBot;
    std::vector<ScriptLogEntry> scriptLogs;
    std::vector<std::string> schematicFiles;
    EconomySummary economy;
    AppConfigData appConfig;
    WorldSlice worldSlice;
};

struct UiState {
    int active_top_page = 0; // 0:Bots 1:List 2:Executor 3:Proxy 4:Economy 5:Tools 6:Settings
    int active_bot_idx = 0;
    std::string active_bot_id;
    int active_bot_subtab = 0; // 0:Main 1:World 2:Inventory 3:Players 4:Automation 5:Profile 6:Logs
    int auto_subtab = 0; // 0:AutoSell&Pay 1:AFK Miner 2:Mob Grinder 3:Auto-Place 4:Scheduler 5:Schematic 6:Quarry
    int world_subtab = 0; // 0:Worldview 1:Containers
    int logs_subtab = 0; // 0:All 1:Chat 2:Packets
    int tools_subtab = 0; // 0:Console 1:Packets 2:Profiles

    // Fleet sidebar
    char fleet_search[64] = "";
    bool fleet_online_only = false;
    std::vector<bool> fleet_checked;

    // Add Bot modal
    bool open_add_bot_modal = false;
    int add_modal_tab = 0;
    char add_label[64] = "DonutSMP";
    char add_host[96] = "Donutsmp.net";
    int add_port = 19132;
    char add_user[48] = "";
    char add_version[24] = "1.26.60";
    bool add_offline = false;
    int add_proxy_combo = 0; // 0 = Direct
    bool add_autosell = true;
    bool add_autopay = true;
    char add_autopay_target[48] = "Sannbets";
    char bulk_accounts_buf[4096] = "";

    // Edit buffers synced from selected bot
    std::string synced_bot_id;
    char say_input[256] = "";
    char logs_say_input[256] = "";
    char autopay_target_buf[64] = "";
    int goto_x = 0, goto_y = 64, goto_z = 0;
    int chest_x = 0, chest_y = 64, chest_z = 0;
    int swap_src_slot = 0;
    bool swap_selecting_dst = false;

    // Pacing edit buffers
    BotPacing pacing_edit;
    BotSafety safety_edit;
    char whitelist_add_buf[48] = "";
    char home_cmd_buf[64] = "/home";

    // Automation edit buffers
    BotAutomation auto_edit;
    char cmd_sched_buf[128] = "/bal";

    // Schematic & Quarry inputs
    int schem_file_idx = 0;
    int schem_orig_x = 0, schem_orig_y = -50, schem_orig_z = 0;
    int schem_anchor_idx = 0;
    int schem_rot_idx = 0;
    char schem_chest_bulk[1024] = "";
    int quarry_x1 = 0, quarry_y1 = -50, quarry_z1 = 0;
    int quarry_x2 = 0, quarry_y2 = -40, quarry_z2 = 0;

    // Worldview
    float world_zoom = 1.0f;
    float world_pan_x = 0.0f;
    float world_pan_y = 0.0f;
    int world_y_offset = 0;

    // Logs & Players filter
    char log_filter[64] = "";
    int log_severity = 0; // 0:All 1:System 2:Chat
    bool log_autoscroll = true;
    char player_search[64] = "";
    char console_search[64] = "";
    bool console_paused = false;

    // Executor
    char script_code[32768] = "";
    char script_name[64] = "cobble_afk_guard.js";
    char script_new_name[64] = "";
    char script_filter[64] = "";
    int script_target_bot = 0;
    bool script_loaded_once = false;

    // Proxy page
    char proxy_input[256] = "";
    char proxy_paste_buf[8192] = "";
    char proxy_filter[64] = "";
    bool proxy_show_pass = false;
    bool open_proxy_paste_modal = false;

    // Settings & Theme
    AppConfigData app_cfg_edit;
    bool app_cfg_synced = false;
    bool theme_dirty = false;
    float custom_accent_rgb[3] = { 0.024f, 0.714f, 0.831f };
    char discord_url_buf[256] = "";
    bool coords_hidden_runtime = true;

    // Loaded cartoon art textures (GL)
    UiArtAssets art;

    // MSA modal dismiss tracking
    std::string dismissed_msa_code;

    // Toast
    char toast_msg[280] = "";
    float toast_timer = 0.0f;

    std::string project_root;
    std::string asset_dir;

    void show_toast(const char* msg) {
        std::snprintf(toast_msg, sizeof(toast_msg), "%s", msg ? msg : "");
        toast_timer = 3.2f;
    }
};

void push_app_config_save(UiState& ui);

void render_page_bots(UiState& ui, const BackendSnapshot& snap);
void render_page_list(UiState& ui, const BackendSnapshot& snap);
void render_page_executor(UiState& ui, const BackendSnapshot& snap);
void render_page_proxy(UiState& ui, const BackendSnapshot& snap);
void render_page_economy(UiState& ui, const BackendSnapshot& snap);
void render_page_tools(UiState& ui, const BackendSnapshot& snap);
void render_page_settings(UiState& ui, const BackendSnapshot& snap);
void render_add_bot_modal(UiState& ui, const BackendSnapshot& snap);
