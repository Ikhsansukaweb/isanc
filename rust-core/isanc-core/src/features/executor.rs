use crate::bot::{BotCmd, BotInstance};
use crate::features::notify::Notifier;
use crate::features::quarry::QuarryConfig;
use crate::features::team::TeamCoordinator;
use crate::storage::DataStore;
use rhai::{Engine, Scope};
use serde::Serialize;
use std::collections::VecDeque;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, Mutex, RwLock,
};

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ScriptLogEntry {
    pub at: i64,
    pub level: String,
    pub message: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ScriptRunInfo {
    pub script_name: String,
    pub bot_name: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ScriptStateSnapshot {
    pub running: Option<ScriptRunInfo>,
    pub logs: Vec<ScriptLogEntry>,
}

/// Runtime context passed into user Rhai scripts for full bot, world, inventory, team, and automation control.
pub struct ScriptContext {
    pub bot: Option<Arc<BotInstance>>,
    pub team: Arc<TeamCoordinator>,
    pub notifier: Arc<Notifier>,
    pub store: Arc<RwLock<DataStore>>,
    pub rt: tokio::runtime::Handle,
}

pub struct ScriptExecutor {
    running: Mutex<Option<ScriptRunInfo>>,
    stop_flag: Arc<AtomicBool>,
    logs: Arc<Mutex<VecDeque<ScriptLogEntry>>>,
}

impl Default for ScriptExecutor {
    fn default() -> Self {
        Self::new()
    }
}

impl ScriptExecutor {
    pub fn new() -> Self {
        Self {
            running: Mutex::new(None),
            stop_flag: Arc::new(AtomicBool::new(false)),
            logs: Arc::new(Mutex::new(VecDeque::with_capacity(140))),
        }
    }

    pub fn push_log(&self, level: &str, message: impl Into<String>) {
        let mut lg = self.logs.lock().unwrap();
        lg.push_back(ScriptLogEntry {
            at: chrono::Utc::now().timestamp_millis(),
            level: level.to_string(),
            message: message.into(),
        });
        while lg.len() > 140 {
            lg.pop_front();
        }
    }

    pub fn stop(&self) {
        self.stop_flag.store(true, Ordering::SeqCst);
        *self.running.lock().unwrap() = None;
        self.push_log("info", "Script stopped.");
    }

    pub fn start_script(
        self: &Arc<Self>,
        script_name: String,
        bot_name: String,
        code: String,
        ctx: ScriptContext,
    ) {
        self.stop_flag.store(false, Ordering::SeqCst);
        *self.running.lock().unwrap() = Some(ScriptRunInfo {
            script_name: script_name.clone(),
            bot_name: bot_name.clone(),
        });
        self.push_log(
            "info",
            format!("Running script '{}' on bot '{}'", script_name, bot_name),
        );

        let this = Arc::clone(self);
        let stop_flag = Arc::clone(&self.stop_flag);
        let logs = Arc::clone(&self.logs);
        let bot_arc = ctx.bot;
        let team_arc = ctx.team;
        let notifier_arc = ctx.notifier;
        let store_arc = ctx.store;
        let rt = ctx.rt;
        let bot_id = bot_arc
            .as_ref()
            .map(|b| b.id.clone())
            .unwrap_or_else(|| bot_name.clone());

        std::thread::spawn(move || {
            let mut engine = Engine::new();
            engine.set_max_operations(5_000_000);

            // === Logging & Timing ===
            {
                let l = Arc::clone(&logs);
                engine.register_fn("log", move |msg: &str| push_log_buf(&l, "info", msg));
            }
            {
                let l = Arc::clone(&logs);
                engine.register_fn("warn", move |msg: &str| push_log_buf(&l, "warn", msg));
            }
            {
                let sf = Arc::clone(&stop_flag);
                engine.register_fn("is_aborted", move || sf.load(Ordering::SeqCst));
            }
            {
                let sf = Arc::clone(&stop_flag);
                engine.register_fn("sleep", move |ms: i64| {
                    let mut rem = ms.clamp(0, 120_000);
                    while rem > 0 && !sf.load(Ordering::SeqCst) {
                        let step = rem.min(50);
                        std::thread::sleep(std::time::Duration::from_millis(step as u64));
                        rem -= step;
                    }
                });
            }

            // === Bot State Read API ===
            {
                let b = bot_arc.clone();
                engine.register_fn("pos_x", move || b.as_ref().map(|x| x.state.lock().unwrap().pos_x).unwrap_or(0.0));
            }
            {
                let b = bot_arc.clone();
                engine.register_fn("pos_y", move || b.as_ref().map(|x| x.state.lock().unwrap().pos_y).unwrap_or(0.0));
            }
            {
                let b = bot_arc.clone();
                engine.register_fn("pos_z", move || b.as_ref().map(|x| x.state.lock().unwrap().pos_z).unwrap_or(0.0));
            }
            {
                let b = bot_arc.clone();
                engine.register_fn("yaw", move || b.as_ref().map(|x| x.state.lock().unwrap().yaw as f64).unwrap_or(0.0));
            }
            {
                let b = bot_arc.clone();
                engine.register_fn("pitch", move || b.as_ref().map(|x| x.state.lock().unwrap().pitch as f64).unwrap_or(0.0));
            }
            {
                let b = bot_arc.clone();
                engine.register_fn("health", move || b.as_ref().map(|x| x.state.lock().unwrap().health).unwrap_or(0.0));
            }
            {
                let b = bot_arc.clone();
                engine.register_fn("food", move || b.as_ref().map(|x| x.state.lock().unwrap().food).unwrap_or(0.0));
            }
            {
                let b = bot_arc.clone();
                engine.register_fn("status", move || {
                    b.as_ref()
                        .map(|x| x.state.lock().unwrap().status.clone())
                        .unwrap_or_else(|| "offline".into())
                });
            }
            {
                let b = bot_arc.clone();
                engine.register_fn("is_sprinting", move || b.as_ref().map(|x| x.state.lock().unwrap().sprinting).unwrap_or(false));
            }
            {
                let b = bot_arc.clone();
                engine.register_fn("is_sneaking", move || b.as_ref().map(|x| x.state.lock().unwrap().hold_sneak).unwrap_or(false));
            }
            {
                let b = bot_arc.clone();
                engine.register_fn("is_on_ground", move || b.as_ref().map(|x| x.state.lock().unwrap().on_ground).unwrap_or(false));
            }
            {
                let b = bot_arc.clone();
                engine.register_fn("container_open", move || b.as_ref().map(|x| x.state.lock().unwrap().container_open).unwrap_or(false));
            }
            {
                let b = bot_arc.clone();
                engine.register_fn("offhand_name", move || {
                    b.as_ref()
                        .map(|x| {
                            let st = x.state.lock().unwrap();
                            if st.offhand.empty { String::new() } else { st.offhand.name.clone() }
                        })
                        .unwrap_or_default()
                });
            }
            {
                let b = bot_arc.clone();
                engine.register_fn("inv_count", move |needle: &str| -> i64 {
                    let q = needle.to_ascii_lowercase();
                    b.as_ref()
                        .map(|x| {
                            x.state
                                .lock()
                                .unwrap()
                                .inventory
                                .iter()
                                .filter(|s| !s.empty && s.name.to_ascii_lowercase().contains(&q))
                                .map(|s| s.count as i64)
                                .sum()
                        })
                        .unwrap_or(0)
                });
            }
            {
                let b = bot_arc.clone();
                engine.register_fn("find_item", move |needle: &str| -> i64 {
                    let q = needle.to_ascii_lowercase();
                    b.as_ref()
                        .and_then(|x| {
                            x.state
                                .lock()
                                .unwrap()
                                .inventory
                                .iter()
                                .position(|s| !s.empty && s.name.to_ascii_lowercase().contains(&q))
                                .map(|i| i as i64)
                        })
                        .unwrap_or(-1)
                });
            }
            {
                let b = bot_arc.clone();
                engine.register_fn("block_at", move |x: i64, y: i64, z: i64| -> String {
                    b.as_ref()
                        .map(|inst| inst.state.lock().unwrap().world.get_block_name(x as i32, y as i32, z as i32).to_string())
                        .unwrap_or_else(|| "air".into())
                });
            }
            {
                let b = bot_arc.clone();
                engine.register_fn("is_solid", move |x: i64, y: i64, z: i64| -> bool {
                    b.as_ref()
                        .map(|inst| inst.state.lock().unwrap().world.is_solid(x as i32, y as i32, z as i32))
                        .unwrap_or(false)
                });
            }
            {
                let b = bot_arc.clone();
                engine.register_fn("players_count", move || -> i64 {
                    b.as_ref().map(|x| x.state.lock().unwrap().players.len() as i64).unwrap_or(0)
                });
            }
            {
                let b = bot_arc.clone();
                engine.register_fn("entities_count", move || -> i64 {
                    b.as_ref().map(|x| x.state.lock().unwrap().entities.len() as i64).unwrap_or(0)
                });
            }
            {
                let b = bot_arc.clone();
                engine.register_fn("nearest_player", move || -> String {
                    let Some(ref inst) = b else { return String::new(); };
                    let st = inst.state.lock().unwrap();
                    st.players
                        .values()
                        .map(|p| {
                            let d = ((p.x - st.pos_x).powi(2) + (p.y - st.pos_y).powi(2) + (p.z - st.pos_z).powi(2)).sqrt();
                            (d, p.name.clone())
                        })
                        .min_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal))
                        .map(|(d, nm)| format!("{}:{:.1}", nm, d))
                        .unwrap_or_default()
                });
            }

            // === Bot Control API ===
            {
                let b = bot_arc.clone();
                engine.register_fn("chat", move |msg: &str| {
                    if let Some(ref inst) = b {
                        inst.send(BotCmd::Chat(msg.to_string()));
                    }
                });
            }
            {
                let b = bot_arc.clone();
                engine.register_fn("cmd", move |c: &str| {
                    if let Some(ref inst) = b {
                        let s = if c.starts_with('/') { c.to_string() } else { format!("/{}", c) };
                        inst.send(BotCmd::Chat(s));
                    }
                });
            }
            {
                let b = bot_arc.clone();
                engine.register_fn("walk_to", move |x: f64, y: f64, z: f64| {
                    if let Some(ref inst) = b {
                        inst.send(BotCmd::Goto { x, y, z });
                    }
                });
            }
            {
                let b = bot_arc.clone();
                engine.register_fn("walk_to", move |x: i64, y: i64, z: i64| {
                    if let Some(ref inst) = b {
                        inst.send(BotCmd::Goto { x: x as f64 + 0.5, y: y as f64 + 1.62, z: z as f64 + 0.5 });
                    }
                });
            }
            {
                let b = bot_arc.clone();
                engine.register_fn("move_dir", move |dir: &str, active: bool| {
                    if let Some(ref inst) = b {
                        inst.send(BotCmd::MoveHold { direction: dir.to_string(), active });
                    }
                });
            }
            {
                let b = bot_arc.clone();
                engine.register_fn("sprint", move |on: bool| {
                    if let Some(ref inst) = b {
                        inst.send(BotCmd::MoveHold { direction: "sprint".into(), active: on });
                    }
                });
            }
            {
                let b = bot_arc.clone();
                engine.register_fn("sneak", move |on: bool| {
                    if let Some(ref inst) = b {
                        inst.send(BotCmd::MoveHold { direction: "sneak".into(), active: on });
                    }
                });
            }
            {
                let b = bot_arc.clone();
                engine.register_fn("jump", move || {
                    if let Some(ref inst) = b {
                        inst.send(BotCmd::Jump);
                    }
                });
            }
            {
                let b = bot_arc.clone();
                engine.register_fn("look", move |yaw: f64, pitch: f64| {
                    if let Some(ref inst) = b {
                        inst.send(BotCmd::Look {
                            yaw: Some(yaw as f32),
                            pitch: Some(pitch as f32),
                            dyaw: 0.0,
                            dpitch: 0.0,
                        });
                    }
                });
            }
            {
                let b = bot_arc.clone();
                engine.register_fn("select_slot", move |slot: i64| {
                    if let Some(ref inst) = b {
                        inst.send(BotCmd::SelectHotbar(slot.clamp(0, 8) as u8));
                    }
                });
            }
            {
                let b = bot_arc.clone();
                engine.register_fn("swap_slots", move |z1: &str, s1: i64, z2: &str, s2: i64| {
                    if let Some(ref inst) = b {
                        inst.send(BotCmd::SwapSlots {
                            src_zone: z1.to_string(),
                            src_slot: s1.clamp(0, 53) as u8,
                            dst_zone: z2.to_string(),
                            dst_slot: s2.clamp(0, 53) as u8,
                        });
                    }
                });
            }
            {
                let b = bot_arc.clone();
                engine.register_fn("drop_slot", move |slot: i64, count: i64| {
                    if let Some(ref inst) = b {
                        inst.send(BotCmd::DropSlot {
                            slot: slot.clamp(0, 35) as u8,
                            count: count.clamp(0, 64) as u8,
                        });
                    }
                });
            }
            {
                let b = bot_arc.clone();
                engine.register_fn("open_container", move |x: i64, y: i64, z: i64| {
                    if let Some(ref inst) = b {
                        inst.send(BotCmd::OpenContainer(Some((x as i32, y as i32, z as i32))));
                    }
                });
            }
            {
                let b = bot_arc.clone();
                engine.register_fn("click_container", move |slot: i64| {
                    if let Some(ref inst) = b {
                        inst.send(BotCmd::ContainerClick(slot.clamp(0, 53) as u8));
                    }
                });
            }
            {
                let b = bot_arc.clone();
                engine.register_fn("close_container", move || {
                    if let Some(ref inst) = b {
                        inst.send(BotCmd::ContainerClose);
                    }
                });
            }
            {
                let b = bot_arc.clone();
                engine.register_fn("break_block", move |x: i64, y: i64, z: i64| {
                    if let Some(ref inst) = b {
                        inst.send(BotCmd::BreakBlock(x as i32, y as i32, z as i32));
                    }
                });
            }
            {
                let b = bot_arc.clone();
                engine.register_fn("place_block", move || {
                    if let Some(ref inst) = b {
                        inst.send(BotCmd::Place);
                    }
                });
            }
            {
                let b = bot_arc.clone();
                engine.register_fn("attack", move || {
                    if let Some(ref inst) = b {
                        inst.send(BotCmd::Attack);
                    }
                });
            }
            {
                let b = bot_arc.clone();
                engine.register_fn("interact", move || {
                    if let Some(ref inst) = b {
                        inst.send(BotCmd::Interact);
                    }
                });
            }
            {
                let b = bot_arc.clone();
                engine.register_fn("eat", move || {
                    if let Some(ref inst) = b {
                        inst.send(BotCmd::Eat);
                    }
                });
            }
            {
                let b = bot_arc.clone();
                engine.register_fn("set_auto_sell", move |on: bool, mode: &str| {
                    if let Some(ref inst) = b {
                        let mut st = inst.state.lock().unwrap();
                        if mode == "sell_axe" || mode == "container" {
                            st.auto_sell_mode = mode.to_string();
                        }
                        st.auto_sell = on;
                        st.sell_next_ms = 0;
                    }
                });
            }
            {
                let b = bot_arc.clone();
                let tm = Arc::clone(&team_arc);
                let bid = bot_id.clone();
                engine.register_fn("start_quarry", move |mode: &str, length: i64, team_mode: bool| {
                    if let Some(ref inst) = b {
                        let (slot, total) = if team_mode { tm.join("quarry", &bid) } else { (0, 1) };
                        let mut st = inst.state.lock().unwrap();
                        let cfg = QuarryConfig {
                            mode: mode.to_string(),
                            length: length.clamp(4, 512) as i32,
                            team_mode,
                            ..Default::default()
                        };
                        let (bx, by, bz, yaw) = (st.pos_x, st.pos_y, st.pos_z, st.yaw);
                        st.quarry.start_team(cfg, bx, by, bz, yaw, slot, total);
                    }
                });
            }
            {
                let b = bot_arc.clone();
                let tm = Arc::clone(&team_arc);
                let bid = bot_id.clone();
                engine.register_fn("start_autobuild", move |team_mode: bool| {
                    if let Some(ref inst) = b {
                        if team_mode {
                            tm.join("autobuild", &bid);
                        }
                        let mut st = inst.state.lock().unwrap();
                        st.schematic.easyplace.team_mode = team_mode;
                        st.schematic.start();
                    }
                });
            }
            {
                let b = bot_arc.clone();
                let tm = Arc::clone(&team_arc);
                let bid = bot_id.clone();
                engine.register_fn("stop_all", move || {
                    tm.leave_all(&bid);
                    if let Some(ref inst) = b {
                        let mut st = inst.state.lock().unwrap();
                        st.quarry.stop();
                        st.schematic.stop();
                        st.autolava.stop();
                        st.auto_sell = false;
                        st.goto_target = None;
                        st.goto_goal = None;
                        st.path.clear();
                        st.hold_forward = false;
                        st.hold_back = false;
                        st.hold_left = false;
                        st.hold_right = false;
                        st.hold_sneak = false;
                    }
                });
            }

            // === Team Coordinator API ===
            {
                let tm = Arc::clone(&team_arc);
                let bid = bot_id.clone();
                engine.register_fn("team_join", move |group: &str| -> i64 {
                    tm.join(group, &bid).0 as i64
                });
            }
            {
                let tm = Arc::clone(&team_arc);
                let bid = bot_id.clone();
                engine.register_fn("team_slot", move |group: &str| -> i64 {
                    tm.slot_of(group, &bid).0 as i64
                });
            }
            {
                let tm = Arc::clone(&team_arc);
                let bid = bot_id.clone();
                engine.register_fn("team_total", move |group: &str| -> i64 {
                    tm.slot_of(group, &bid).1 as i64
                });
            }
            {
                let tm = Arc::clone(&team_arc);
                let bid = bot_id.clone();
                engine.register_fn("team_claim", move |group: &str, x: i64, y: i64, z: i64| -> bool {
                    tm.claim_block(group, &bid, (x as i32, y as i32, z as i32), chrono::Utc::now().timestamp_millis())
                });
            }

            // === Discord Notification API ===
            {
                let n = Arc::clone(&notifier_arc);
                let s = Arc::clone(&store_arc);
                let rt_c = rt.clone();
                engine.register_fn("notify", move |title: &str, msg: &str| {
                    let cfg = s.read().unwrap().app_config.clone();
                    let n2 = Arc::clone(&n);
                    let t = title.to_string();
                    let m = msg.to_string();
                    let key = format!("script:{}", t);
                    rt_c.spawn(async move {
                        n2.send_alert(&cfg, &t, &m, &key).await;
                    });
                });
            }

            let sf2 = Arc::clone(&stop_flag);
            engine.on_progress(move |_| {
                if sf2.load(Ordering::SeqCst) {
                    Some(rhai::Dynamic::UNIT)
                } else {
                    None
                }
            });

            let mut scope = Scope::new();
            scope.push("BOT_NAME", bot_name.clone());
            scope.push("BOT_ID", bot_id.clone());

            match engine.eval_with_scope::<rhai::Dynamic>(&mut scope, &code) {
                Ok(_) => this.push_log("info", format!("Script '{}' completed.", script_name)),
                Err(e) => this.push_log("error", format!("Script error: {}", e)),
            }
            *this.running.lock().unwrap() = None;
        });
    }

    pub fn snapshot(&self) -> ScriptStateSnapshot {
        ScriptStateSnapshot {
            running: self.running.lock().unwrap().clone(),
            logs: self.logs.lock().unwrap().iter().cloned().collect(),
        }
    }
}

fn push_log_buf(logs: &Arc<Mutex<VecDeque<ScriptLogEntry>>>, level: &str, msg: &str) {
    let mut lg = logs.lock().unwrap();
    lg.push_back(ScriptLogEntry {
        at: chrono::Utc::now().timestamp_millis(),
        level: level.into(),
        message: msg.to_string(),
    });
    while lg.len() > 140 {
        lg.pop_front();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rhai_user_script_api_runs_and_uses_team_and_logging() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let dir = std::env::temp_dir().join(format!("isanc_exec_{}", uuid::Uuid::new_v4()));
        let store = Arc::new(RwLock::new(DataStore::load(&dir)));
        let team = Arc::new(TeamCoordinator::new());
        let notifier = Arc::new(Notifier::new());
        let exec = Arc::new(ScriptExecutor::new());

        let script = r#"
            let slot = team_join("custom_farm");
            let claimed = team_claim("custom_farm", 10, 64, 20);
            log("slot=" + slot + " claimed=" + claimed + " bot=" + BOT_NAME);
        "#;
        exec.start_script(
            "unit.rhai".into(),
            "TestBot".into(),
            script.into(),
            ScriptContext {
                bot: None,
                team: Arc::clone(&team),
                notifier,
                store,
                rt: rt.handle().clone(),
            },
        );
        for _ in 0..40 {
            std::thread::sleep(std::time::Duration::from_millis(25));
            if exec.snapshot().running.is_none() {
                break;
            }
        }
        let snap = exec.snapshot();
        assert!(snap.running.is_none());
        assert!(snap.logs.iter().any(|l| l.message.contains("slot=0 claimed=true bot=TestBot")));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
