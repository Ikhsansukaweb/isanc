use crate::bot::{BotCmd, BotConfig, BotInstance};
use crate::features::executor::ScriptExecutor;
use crate::features::notify::Notifier;
use crate::features::team::TeamCoordinator;
use crate::license::offline_licenser::OfflineLicenser;
use crate::storage::{normalize_friends, DataStore, ProxyEntry};
use crate::transport::socks5_udp::{test_socks5_udp, Socks5Config};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, RwLock};
use tokio::runtime::Runtime;

pub struct IsancCore {
    pub rt: Runtime,
    pub data_dir: PathBuf,
    pub licenser: OfflineLicenser,
    pub store: Arc<RwLock<DataStore>>,
    pub bots: Arc<RwLock<HashMap<String, Arc<BotInstance>>>>,
    pub notifier: Arc<Notifier>,
    pub executor: Arc<ScriptExecutor>,
    pub team: Arc<TeamCoordinator>,
}

impl IsancCore {
    pub fn new(data_dir: PathBuf) -> Result<Self, String> {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(4)
            .enable_all()
            .build()
            .map_err(|e| format!("Tokio runtime init failed: {}", e))?;

        let licenser = OfflineLicenser::new(&data_dir);
        let store = Arc::new(RwLock::new(DataStore::load(&data_dir)));
        let bots = Arc::new(RwLock::new(HashMap::new()));
        let notifier = Arc::new(Notifier::new());
        let executor = Arc::new(ScriptExecutor::new());
        let team = Arc::new(TeamCoordinator::new());

        Ok(Self {
            rt,
            data_dir,
            licenser,
            store,
            bots,
            notifier,
            executor,
            team,
        })
    }

    pub fn own_bot_names(&self) -> Vec<String> {
        self.bots
            .read()
            .unwrap()
            .values()
            .map(|b| b.username.clone())
            .collect()
    }

    pub fn connect_bot(&self, id: Option<String>, cfg: BotConfig) -> Result<String, String> {
        let lic = self.licenser.check();
        if !lic.valid {
            return Err(format!("Lisensi tidak aktif: {}", lic.status_msg));
        }
        let bot_id = id.filter(|s| !s.is_empty()).unwrap_or_else(|| {
            format!("bot_{}", &uuid::Uuid::new_v4().to_string()[..8])
        });

        // Stop any existing bot with the SAME ID or SAME username+host so two sessions never
        // collide on the same Xbox/Minecraft account ("You joined from another location.")!
        let mut stopped_old: Vec<Arc<BotInstance>> = Vec::new();
        {
            let mut map = self.bots.write().unwrap();
            let dup_ids: Vec<String> = map
                .iter()
                .filter(|(k, b)| {
                    *k == &bot_id
                        || (b.username.eq_ignore_ascii_case(&cfg.username)
                            && b.state
                                .lock()
                                .map(|st| st.config.host.eq_ignore_ascii_case(&cfg.host))
                                .unwrap_or(false))
                })
                .map(|(k, _)| k.clone())
                .collect();
            for dk in dup_ids {
                if let Some(old) = map.remove(&dk) {
                    old.send(BotCmd::Remove);
                    stopped_old.push(old);
                }
            }
        }
        // Wait briefly for replaced session(s) to close WebRTC/RakNet sockets before dialing anew
        if !stopped_old.is_empty() {
            for _ in 0..20 {
                let all_closed = stopped_old.iter().all(|b| {
                    b.state
                        .lock()
                        .map(|st| st.status == "offline" || st.status == "error")
                        .unwrap_or(true)
                });
                if all_closed {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(30));
            }
        }

        if lic.max_bots > 0 {
            let cur = self.bots.read().unwrap().len() as i32;
            if cur >= lic.max_bots {
                return Err(format!("Batas lisensi maksimal {} bot aktif tercapai.", lic.max_bots));
            }
        }

        let (proxy_cfg, proxy_label) = self.resolve_proxy(cfg.proxy_id.as_deref());
        let bots_ref = Arc::clone(&self.bots);
        let own_fn: Arc<dyn Fn() -> Vec<String> + Send + Sync> = Arc::new(move || {
            bots_ref
                .read()
                .unwrap()
                .values()
                .map(|b| b.username.clone())
                .collect()
        });

        let inst = BotInstance::spawn(
            self.rt.handle(),
            bot_id.clone(),
            cfg,
            proxy_cfg,
            proxy_label,
            Arc::clone(&self.store),
            Arc::clone(&self.notifier),
            Arc::clone(&self.team),
            self.data_dir.join("auth_cache"),
            own_fn,
        );

        self.bots.write().unwrap().insert(bot_id.clone(), inst);
        Ok(bot_id)
    }

    /// Disconnects a bot cleanly while keeping it in the bot list with status `"offline"`.
    pub fn disconnect_bot(&self, bot_id: &str) -> bool {
        self.team.leave_all(bot_id);
        if let Some(b) = self.bots.read().unwrap().get(bot_id).cloned() {
            {
                let mut st = b.state.lock().unwrap();
                st.status = "offline".into();
                st.ping_ms = -1;
            }
            b.send(BotCmd::Disconnect);
            true
        } else {
            false
        }
    }

    /// Permanently removes a bot from the list and stops its background task.
    pub fn remove_bot(&self, bot_id: &str) -> bool {
        self.team.leave_all(bot_id);
        if let Some(b) = self.bots.write().unwrap().remove(bot_id) {
            b.send(BotCmd::Remove);
            true
        } else {
            false
        }
    }

    /// Disconnects all bots cleanly (status `"offline"`, keeping them in the list).
    pub fn stop_all_bots(&self) {
        let all: Vec<Arc<BotInstance>> = self.bots.read().unwrap().values().cloned().collect();
        for b in all {
            {
                let mut st = b.state.lock().unwrap();
                st.status = "offline".into();
                st.ping_ms = -1;
            }
            b.send(BotCmd::Disconnect);
        }
    }

    pub fn resolve_proxy(&self, proxy_id: Option<&str>) -> (Option<Socks5Config>, String) {
        let Some(pid) = proxy_id.filter(|s| !s.is_empty()) else {
            return (None, "Direct".into());
        };
        let st = self.store.read().unwrap();
        if let Some(p) = st.proxies.iter().find(|x| x.id == pid) {
            let label = format!("{}:{}", p.host, p.port);
            let cfg = Socks5Config {
                host: p.host.clone(),
                port: p.port,
                username: p.username.clone(),
                password: p.password.clone(),
            };
            return (Some(cfg), label);
        }
        (None, "Direct".into())
    }

    pub fn add_friend(&self, name: &str) -> Vec<String> {
        let mut st = self.store.write().unwrap();
        st.app_config.friends.push(name.to_string());
        st.app_config.friends = normalize_friends(&st.app_config.friends);
        st.save_app_config();
        let list = st.app_config.friends.clone();
        drop(st);
        // Sync to all live bots' safety whitelist immediately
        for b in self.bots.read().unwrap().values() {
            let mut bs = b.state.lock().unwrap();
            bs.safety.whitelist = list.clone();
        }
        list
    }

    pub fn remove_friend(&self, name: &str) -> Vec<String> {
        let norm = name.trim().trim_start_matches('.').to_ascii_lowercase();
        let mut st = self.store.write().unwrap();
        st.app_config.friends.retain(|f| {
            f.trim().trim_start_matches('.').to_ascii_lowercase() != norm
        });
        st.save_app_config();
        let list = st.app_config.friends.clone();
        drop(st);
        for b in self.bots.read().unwrap().values() {
            let mut bs = b.state.lock().unwrap();
            bs.safety.whitelist = list.clone();
        }
        list
    }

    pub fn test_proxy_sync(&self, proxy_id: &str) -> Option<ProxyEntry> {
        let entry = {
            let st = self.store.read().unwrap();
            st.proxies.iter().find(|p| p.id == proxy_id).cloned()?
        };
        let cfg = Socks5Config {
            host: entry.host.clone(),
            port: entry.port,
            username: entry.username.clone(),
            password: entry.password.clone(),
        };
        let (ok, ping_ms, udp_ok, err) = self.rt.block_on(test_socks5_udp(&cfg));
        let mut st = self.store.write().unwrap();
        if let Some(p) = st.proxies.iter_mut().find(|x| x.id == proxy_id) {
            p.status = if ok { "Online".into() } else { "Dead".into() };
            p.ping_ms = ping_ms;
            p.udp_verified = udp_ok;
            p.last_error = err;
            let out = p.clone();
            st.save_proxies();
            return Some(out);
        }
        None
    }

    pub fn shutdown(&self) {
        self.executor.stop();
        let all: Vec<Arc<BotInstance>> = self.bots.write().unwrap().drain().map(|(_, v)| v).collect();
        for b in all {
            b.send(BotCmd::Remove);
        }
    }
}
