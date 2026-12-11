use rhai::{Engine, Scope};
use serde::Serialize;
use std::collections::VecDeque;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, Mutex,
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
            logs: Arc::new(Mutex::new(VecDeque::with_capacity(120))),
        }
    }

    pub fn push_log(&self, level: &str, message: impl Into<String>) {
        let mut lg = self.logs.lock().unwrap();
        lg.push_back(ScriptLogEntry {
            at: chrono::Utc::now().timestamp_millis(),
            level: level.to_string(),
            message: message.into(),
        });
        while lg.len() > 100 {
            lg.pop_front();
        }
    }

    pub fn stop(&self) {
        self.stop_flag.store(true, Ordering::SeqCst);
        *self.running.lock().unwrap() = None;
        self.push_log("info", "Script dihentikan.");
    }

    pub fn start_script<F>(
        self: &Arc<Self>,
        script_name: String,
        bot_name: String,
        code: String,
        on_chat: F,
    ) where
        F: Fn(String) + Send + Sync + 'static,
    {
        self.stop_flag.store(false, Ordering::SeqCst);
        *self.running.lock().unwrap() = Some(ScriptRunInfo {
            script_name: script_name.clone(),
            bot_name: bot_name.clone(),
        });
        self.push_log(
            "info",
            format!("Menjalankan script '{}' pada bot '{}'", script_name, bot_name),
        );

        let this = Arc::clone(self);
        let stop_flag = Arc::clone(&self.stop_flag);
        let logs = Arc::clone(&self.logs);
        let on_chat = Arc::new(on_chat);

        std::thread::spawn(move || {
            let mut engine = Engine::new();
            engine.set_max_operations(500_000);
            let logs_c = Arc::clone(&logs);
            engine.register_fn("log", move |msg: &str| {
                let mut lg = logs_c.lock().unwrap();
                lg.push_back(ScriptLogEntry {
                    at: chrono::Utc::now().timestamp_millis(),
                    level: "info".into(),
                    message: msg.to_string(),
                });
                while lg.len() > 100 {
                    lg.pop_front();
                }
            });
            let chat_c = Arc::clone(&on_chat);
            engine.register_fn("chat", move |msg: &str| {
                chat_c(msg.to_string());
            });
            let sf = Arc::clone(&stop_flag);
            engine.register_fn("sleep", move |ms: i64| {
                let mut rem = ms.clamp(0, 60_000);
                while rem > 0 && !sf.load(Ordering::SeqCst) {
                    let step = rem.min(100);
                    std::thread::sleep(std::time::Duration::from_millis(step as u64));
                    rem -= step;
                }
            });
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

            match engine.eval_with_scope::<rhai::Dynamic>(&mut scope, &code) {
                Ok(_) => this.push_log("info", format!("Script '{}' selesai.", script_name)),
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
