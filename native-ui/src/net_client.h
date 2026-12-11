#pragma once

#include "app_state.h"
#include <atomic>
#include <condition_variable>
#include <functional>
#include <mutex>
#include <queue>
#include <string>
#include <thread>

struct HttpResponse {
    bool ok = false;
    int status = 0;
    std::string body;
    std::string error;
};

// ISANC v3.0: 100% Zero-Port In-Process Native Bridge (Direct C-FFI to Rust libisanc_core.a)
// ZERO local TCP/UDP ports, ZERO HTTP, ZERO Node.js runtime!
class BackendClient {
public:
    BackendClient();
    ~BackendClient();

    void start(const std::string& data_dir);
    void stop();

    BackendSnapshot snapshot() const;
    void set_focus_bot(const std::string& bot_id, int world_y_offset = 0, bool fetch_worldslice = false, int world_half_size = 0, bool world_lock_y = false, int world_locked_y = 0,
                       bool fetch_world3d = false, int world3d_radius = 32, bool world3d_cut_enabled = false, int world3d_cut_y = 80);
    void trigger_refresh();

    void post_async(const std::string& path, const mini_json::Value& body = mini_json::Value::make_obj(),
                    std::function<void(const HttpResponse&)> cb = nullptr);
    void del_async(const std::string& path, std::function<void(const HttpResponse&)> cb = nullptr);

    HttpResponse request_sync(const std::string& method, const std::string& path,
                              const std::string& body = "", int timeout_ms = 2500);

private:
    std::string data_dir_;
    std::atomic<bool> running_{false};
    std::atomic<bool> refresh_now_{false};

    mutable std::mutex snap_mtx_;
    BackendSnapshot snap_;

    std::mutex focus_mtx_;
    std::string focus_bot_id_;
    int world_y_offset_ = 0;
    int world_half_size_ = 0;
    bool world_lock_y_ = false;
    int world_locked_y_ = 0;
    bool fetch_worldslice_ = false;
    bool fetch_world3d_ = false;
    int world3d_radius_ = 32;
    bool world3d_cut_enabled_ = false;
    int world3d_cut_y_ = 80;
    uint64_t world3d_ver_counter_ = 0;
    std::unordered_map<std::string, std::shared_ptr<const PlayerSkinPixels>> skin_cache_;

    struct QueuedOp {
        std::string method;
        std::string path;
        std::string body;
        std::function<void(const HttpResponse&)> cb;
    };
    std::mutex op_mtx_;
    std::condition_variable op_cv_;
    std::queue<QueuedOp> op_queue_;

    std::thread poll_thread_;
    std::thread op_thread_;

    void poll_loop();
    void op_loop();
    bool parse_bots_json(const std::string& body, std::vector<BotSnapshot>& out);
    bool parse_proxies_json(const std::string& body, std::vector<ProxyItem>& out);
    bool parse_profiles_json(const std::string& body, std::vector<ProfileItem>& out);
    bool parse_scripts_json(const std::string& body, BackendSnapshot& dst);
    bool parse_economy_json(const std::string& body, EconomySummary& out);
    bool parse_app_config_json(const std::string& body, AppConfigData& out);
    bool parse_schematics_json(const std::string& body, std::vector<std::string>& out);
    bool parse_worldslice_json(const std::string& body, const std::string& bot_id, WorldSlice& out);
    bool fetch_world3d_direct(const std::string& bot_id, int radius, bool cut_enabled, int cut_y, World3DSnapshot& out);
    void sync_world3d_skins(const std::string& bot_id, const std::string& bot_username, World3DSnapshot& w3d);
};

extern BackendClient g_backend;
