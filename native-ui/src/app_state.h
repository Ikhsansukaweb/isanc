#pragma once

#include "image_loader.h"
#include "mini_json.h"
#include <cstdint>
#include <deque>
#include <memory>
#include <mutex>
#include <string>
#include <unordered_map>
#include <vector>

struct InvSlot {
    bool empty = true;
    std::string name;
    std::string displayName;
    std::string displayColor;
    std::vector<std::string> lore;
    int count = 0;
    int durability = -1;
    int max_durability = -1;
    int durability_pct = -1;
};

struct NearbyPlayer {
    std::string name;
    double distance = -1.0;
};

struct ChatSegment {
    std::string text;
    std::string color;
    bool bold = false;
    bool italic = false;
};

struct ChatLine {
    bool is_system = false;
    std::string source;
    std::string message;
    std::vector<ChatSegment> segments;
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
    bool autoDropEnabled = false;
    int autoDropIntervalMs = 2500;
    std::string autoDropBlacklist = "cobblestone,cobbled_deepslate,dirt,gravel,andesite,diorite,granite,tuff,netherrack,rotten_flesh,bone,arrow";
    bool autoTotemEnabled = false;
    int autoTotemIntervalMs = 1200;
    bool antiAfkProEnabled = false;
    std::string antiAfkProMode = "strafe_jump";
    int antiAfkProIntervalSec = 45;
    bool antiAfkProJump = true;
    bool antiAfkProSneak = false;
    bool antiAfkProSwing = true;
};

struct SchematicInfo {
    std::string fileName;
    std::string state = "idle";
    std::string statusText;
    int totalBlocks = 0;
    int builtBlocks = 0;
    int wrongBlocks = 0;
    int currentLayerY = 0;
    int totalLayers = 0;
    int rotation = 0;
    int width = 0, height = 0, length = 0;
    bool hasOrigin = false;
    int originX = 0, originY = 0, originZ = 0;
    std::string cornerAnchor = "nw";
    int teamSlot = 0;
    int teamTotal = 1;
    std::string missingMaterial;
    // SeaTech AutoRotate (Verified) + DonutSMP Auto-Order config mirrored from server
    std::string epMode = "autorotate_verified";
    bool epAutoSelect = true;
    bool epTakeFromInv = true;
    bool epAutoSwapBack = true;
    int epReturnSlot = 0;
    bool epBlockWrongFacing = true;
    bool epClearWrong = true;
    bool epLayerByLayer = true;
    bool epTeamMode = false;
    float epMaxReach = 4.35f;
    int epPlaceDelayMs = 210;
    int epPickDelayTicks = 4;
    bool epRefreshHeldSlot = true;
    bool epStrictMaterial = false;
    bool epAutoOrder = true;
    bool epTryAhFirst = true;
    int epOrderMarkupPct = 5;
    int epMaxPrice = 0;
    int epFallbackPrice = 150;
    int epReserveBal = 0;
};

struct QuarryInfo {
    std::string state = "idle";
    std::string mode = "tunnel";
    std::string pauseReason;
    std::string statusText;
    int brokenCount = 0;
    int totalBlocks = 0;
    int currentSliceY = 0;
    int laneCurrent = 0;
    int laneTotal = 0;
    int layerCurrent = 0;
    int layerTotal = 0;
    std::string tunnelDir;
    int tunnelStep = 0;
    int tunnelLength = 0;
    bool hasArea = false;
    bool teamMode = false;
    int teamSlot = 0;
    int teamTotal = 1;
    int durCurrent = 0, durMax = 0, durPct = 0;
};

struct AutoLavaInfo {
    bool running = false;
    std::string state = "idle";
    std::string statusText = "Idle";
    bool teamMode = false;
    int teamSlot = 0;
    int teamTotal = 1;
    int64_t balance = 0;
    int64_t lastMarketBucketPrice = 0;
    int64_t orderPrice = 0;
    int orderedAmount = 0;
    int deliveredCount = 0;
    int ordersPlaced = 0;
    int bucketsCollected = 0;
    int lavaScooped = 0;
    int lavaSold = 0;
    int rtpCount = 0;
    int blocksBridged = 0;
    int dirtStacksBought = 0;
    int foodStacksBought = 0;
    int cyclesCompleted = 0;
    int64_t lastCycleProfit = 0;
    int64_t totalProfitPaid = 0;
    int emptyBuckets = 0;
    int lavaBuckets = 0;
    int bridgeBlocks = 0;
    int foodCount = 0;
    int freeSlots = 0;
};

struct SignEditorInfo {
    bool open = false;
    int x = 0, y = 0, z = 0;
    bool isFront = true;
    std::string lines[4];
    int inputLine = 0;
    int64_t openedAt = 0;
};

struct ModalFormButton {
    int index = 0;
    std::string text;
};

struct ModalFormElement {
    int index = 0;
    std::string type;
    std::string text;
    std::string placeholder;
    std::string defaultStr;
    bool defaultBool = false;
    double defaultNum = 0.0;
    double minVal = 0.0;
    double maxVal = 100.0;
    double stepVal = 1.0;
    std::vector<std::string> options;
};

struct ModalFormInfo {
    bool open = false;
    int formId = 0;
    std::string type;
    std::string title;
    std::string content;
    std::vector<ModalFormButton> buttons;
    std::vector<ModalFormElement> elements;
    int64_t openedAt = 0;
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
    bool sneaking = false;
    bool sprinting = false;
    bool sprintEnabled = true;
    double health = 20.0;
    double food = 20.0;

    bool autoEat = true;
    bool afk = false;
    bool autoSell = false;
    std::string autoSellMode = "container";
    bool autoPay = false;
    std::string autoPayTarget;
    bool autoReconnect = true;

    int selectedHotbarSlot = 0;
    std::vector<InvSlot> inventory;
    std::vector<InvSlot> armor; // 0=Helmet, 1=Chestplate, 2=Leggings, 3=Boots
    InvSlot offhand;
    bool containerOpen = false;
    std::string containerType;
    std::vector<InvSlot> containerSlots;
    SignEditorInfo signEditor;
    ModalFormInfo modalForm;
    std::string scoreboardTitle;
    std::vector<std::string> scoreboardLines;

    std::vector<NearbyPlayer> nearbyPlayers;
    BotPacing pacing;
    BotSafety safety;
    BotAutomation automation;
    SchematicInfo schematic;
    QuarryInfo quarry;
    AutoLavaInfo autoLava;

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
    int halfSize = 64;
    int size = 129;
    int renderDistance = 0;
    float yaw = 0.0f;
    std::vector<int> grid;
    std::vector<WorldSlicePlayer> players;
    std::vector<std::pair<float, float>> path;
};

struct World3DVoxel {
    int16_t dx = 0;
    int16_t dy = 0;
    int16_t dz = 0;
    uint8_t matId = 0;
    uint8_t faceMask = 0;
};

struct World3DPlayer {
    std::string name;
    std::string uuid;
    float dx = 0, dy = 0, dz = 0;
    float yaw = 0;
    bool trusted = false;
    std::string skinHash;
};

struct PlayerSkinPixels {
    std::string key;
    std::string hash;
    int width = 0;
    int height = 0;
    std::vector<uint8_t> rgba;
};

struct World3DVec3 {
    float x = 0, y = 0, z = 0;
};

struct World3DBadge {
    std::string kind;
    std::string label;
    float dx = 0, dy = 0, dz = 0;
    int count = 0;
};

struct World3DSnapshot {
    bool valid = false;
    uint64_t version = 0;
    std::string botId;
    int originX = 0, originY = 0, originZ = 0;
    int radius = 32;
    int minY = 0, maxY = 0;
    int dimension = 0;
    int renderDistance = 0;
    float botX = 0, botY = 0, botZ = 0;
    float yaw = 0, pitch = 0;
    std::string botSkinHash;
    int statChests = 0, statHoppers = 0, statMachines = 0, statCrops = 0, statLava = 0, statWater = 0;
    std::vector<World3DVoxel> voxels;
    std::vector<World3DPlayer> players;
    std::vector<World3DVec3> path;
    std::vector<World3DBadge> badges;
    std::unordered_map<std::string, std::shared_ptr<const PlayerSkinPixels>> skins;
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
    // Extended responsive UI, audio, physics & automation settings
    float uiScale = 1.0f;
    bool enableAnimations = true;
    bool enableIntroAnim = true;
    bool sfxEnabled = true;
    float sfxVolume = 0.55f;
    bool defaultSprint = true;
    float rotSpeedDeg = 36.0f;
    float combatReach = 3.0f;
    float blockReach = 4.5f;
    int silenceTimeoutSec = 18;
    std::string transportPref = "auto";
    bool teamModeDefault = false;
    std::string easyplaceMode = "autorotate_verified";
    std::string autoSellModeDefault = "container";
    bool autoPacketBatch = true;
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
    World3DSnapshot world3d;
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
    char add_token_buf[4096] = "";
    char bulk_accounts_buf[4096] = "";

    // Edit buffers synced from selected bot
    std::string synced_bot_id;
    char say_input[256] = "";
    char logs_say_input[256] = "";
    char autopay_target_buf[64] = "";
    int goto_x = 0, goto_y = 64, goto_z = 0;
    int chest_x = 0, chest_y = 64, chest_z = 0;
    int swap_src_slot = 0;
    std::string swap_src_container = "hotbar_and_inventory";
    bool swap_selecting_dst = false;
    bool swap_has_src = false;

    // Sign Editor & Modal Form edit buffers
    int64_t sign_synced_opened_at = 0;
    std::string sign_synced_bot_id;
    bool sign_focus_line0 = false;
    char sign_lines_buf[4][128] = { "", "", "", "" };

    int64_t form_synced_opened_at = 0;
    std::string form_synced_bot_id;
    bool form_focus_first = false;
    std::vector<std::string> form_input_vals;
    std::vector<bool> form_toggle_vals;
    std::vector<int> form_idx_vals;
    std::vector<float> form_slider_vals;

    // Pacing edit buffers
    BotPacing pacing_edit;
    BotSafety safety_edit;
    char whitelist_add_buf[48] = "";
    char home_cmd_buf[64] = "/home";

    // Automation edit buffers
    BotAutomation auto_edit;
    int auto_sell_mode_idx = 0; // 0:container (/sell GUI), 1:sell_axe (Crouch+LookUp+HoldBreak+OffhandEat)
    char cmd_sched_buf[128] = "/bal";
    char auto_drop_buf[512] = "cobblestone,cobbled_deepslate,dirt,gravel,andesite,diorite,granite,tuff,netherrack,rotten_flesh,bone,arrow";
    int antiafk_mode_idx = 0; // 0:strafe_jump, 1:look_spin, 2:pulse_only

    // Auto-Builder (SeaTech AutoRotate Verified) & Quarry inputs
    int schem_file_idx = 0;
    int schem_orig_x = 0, schem_orig_y = -50, schem_orig_z = 0;
    int schem_anchor_idx = 0;
    int schem_rot_idx = 0;
    char schem_chest_bulk[1024] = "";
    int ep_mode_idx = 0; // 0:autorotate_verified, 1:strict, 2:fast
    bool ep_auto_select = true;
    bool ep_take_inv = true;
    bool ep_swap_back = true;
    int ep_return_slot = 0;
    bool ep_block_wrong = true;
    bool ep_clear_wrong = true;
    bool ep_layer_by_layer = true;
    bool ep_team_mode = false;
    float ep_max_reach = 4.35f;
    int ep_delay_ms = 210;
    int ep_pick_delay_ticks = 4;
    bool ep_refresh_slot = true;
    bool ep_strict_mat = false;
    bool ep_auto_order = true;
    bool ep_try_ah_first = true;
    int ep_order_markup_pct = 5;
    int ep_max_price = 0;
    int ep_fallback_price = 150;
    int ep_reserve_bal = 0;
    int quarry_mode = 0; // 0:Tunnel 3x3x1, 1:Area Box
    int quarry_tunnel_dir = 0; // 0:Facing, 1:North, 2:South, 3:East, 4:West
    int quarry_tunnel_length = 32;
    int quarry_tunnel_width = 3;
    int quarry_tunnel_height = 3;
    bool quarry_shard_pickaxe = true;
    bool quarry_bridge_holes = true;
    bool quarry_stop_lava = true;
    bool quarry_team_mode = false;
    int quarry_x1 = 0, quarry_y1 = -50, quarry_z1 = 0;
    int quarry_x2 = 0, quarry_y2 = -40, quarry_z2 = 0;

    // Auto Lava inputs
    int autolava_markup_pct = 5;
    int autolava_max_price = 0;
    int autolava_max_amount = 0;
    int autolava_reserve_bal = 0;
    int autolava_scan_radius = 96;
    bool autolava_half_inv = true;
    bool autolava_auto_bridge = true;
    bool autolava_auto_buy_dirt = true;
    int autolava_max_dirt_price = 50000;
    bool autolava_auto_buy_food = true;
    int autolava_max_food_price = 120000;
    bool autolava_pay_half_profit = true;
    int autolava_profit_pay_pct = 50;
    bool autolava_team_mode = false;
    char autolava_rtp_cmd[64] = "/rtp nether";

    // Profile tab edit buffers
    std::string prof_synced_id;
    char prof_label[64] = "";
    char prof_host[96] = "Donutsmp.net";
    int prof_port = 19132;
    char prof_version[24] = "1.26.60";
    bool prof_offline = false;
    int prof_proxy_idx = 0;
    bool prof_autostart = false;
    bool prof_autoeat = true;
    bool prof_autoreconnect = true;
    bool prof_autosell = false;
    bool prof_autopay = false;
    char prof_autopay_target[64] = "";

    // Worldview (3D Factorio Isometric, Free 3D Perspective, & 2D Top-Down Textured)
    int world_view_mode = 0; // 0: 3D Isometrik (Factorio), 1: Free 3D (Perspektif), 2: 2D Top-Down (Tekstur Minecraft)
    float world_zoom = 1.0f;
    float world_pan_x = 0.0f;
    float world_pan_y = 0.0f;
    int world_y_offset = 0;
    bool world_lock_y = false;
    int world_locked_y = -59;
    int world_half_size_idx = 0; // 0:Auto (RD), 1:64, 2:96, 3:128, 4:160

    int world3d_radius_idx = 1; // 0:32, 1:64, 2:96, 3:128, 4:160 (Full)
    bool world3d_cut_enabled = false;
    int world3d_cut_y = 80;
    float world3d_yaw = 45.0f;
    float world3d_pitch = 48.0f;
    float world3d_zoom = 38.0f;
    float world3d_pan_x = 0.0f;
    float world3d_pan_y = 0.0f;
    float world3d_pan_z = 0.0f;
    bool world3d_follow_bot = true;
    bool world3d_show_badges = true;
    bool world3d_show_grid = false;
    bool world3d_drawer_open = false;
    float world3d_drawer_anim = 0.0f;
    bool world3d_selecting = false;
    bool world3d_has_sel = false;
    int world3d_sel_a[3] = { 0, 0, 0 };
    int world3d_sel_b[3] = { 0, 0, 0 };
    int world3d_sel_origin[3] = { 0, 0, 0 };

    // Logs & Players filter
    char log_filter[64] = "";
    int log_severity = 0; // 0:All 1:System 2:Chat
    bool log_autoscroll = true;
    char player_search[64] = "";
    char console_search[64] = "";
    bool console_paused = false;

    // Executor (Rhai User Scripting API)
    char script_code[32768] = "";
    char script_name[64] = "auto_patrol.rhai";
    char script_new_name[64] = "";
    char script_filter[64] = "";
    int script_target_bot = 0;
    bool script_loaded_once = false;
    bool show_script_api_docs = true;
    int script_template_idx = 0;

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
    bool replay_intro_requested = false;
    int settings_subtab = 0; // 0:Display & Audio, 1:Physics & Anti-Flag, 2:Automation & Team, 3:Network & Alerts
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
