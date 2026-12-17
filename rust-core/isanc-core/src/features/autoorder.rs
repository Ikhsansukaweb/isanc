//! Shared DonutSMP `/order` & `/ah` Auto-Order / Auto-Buy / Collect state machine.
//!
//! Used by both:
//! - **Auto-Lava**: checks `/bal`, scans `/order buckets` market price (+markup%), creates a real
//!   `New Order` via `Your Orders` -> `Item` -> `Search` (Sign) -> `Amount` (Sign) -> `Price` (Sign) -> `Confirm`,
//!   waits for `"Players delivered you X"` notifications / periodic `Your Orders` polling, collects
//!   empty buckets (half-inventory option), and buys cheapest `dirt` & `golden_carrot` stacks via `/ah`.
//! - **Auto-Builder**: automatically restocks any missing schematic material without supply chests —
//!   optionally trying `/ah <item>` first for instant stacks, then seamlessly placing & collecting a
//!   `/order` for the exact remaining schematic quantity!

use serde::{Deserialize, Serialize};

pub const DONUT_ORDER_TAX_RATE: f64 = 0.02;

#[derive(Debug, Clone)]
pub struct GuiSlotView {
    pub slot: usize,
    pub empty: bool,
    pub name: String,
    pub display_name: String,
    pub count: i32,
    pub lore: Vec<String>,
}

#[derive(Debug, Clone, Default)]
pub struct AutoOrderInvSummary {
    pub target_count: i32,
    pub target_slots: i32,
    pub free_slots: i32,
    pub reserve_extra_slots: i32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OrderOwner {
    None,
    AutoLavaBucket,
    AutoLavaDirt,
    AutoLavaFood,
    AutoBuilder,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OrderJobConfig {
    pub item_id: String,
    /// Query used for `/order <query>` or `/ah <query>` (spaces instead of underscores)
    pub market_query: String,
    /// Query typed into Sign Editor during `New Order -> Search`
    pub sign_search_query: String,
    /// Desired quantity to order (0 = use full affordable balance up to `max_order_amount`)
    pub desired_amount: i32,
    pub min_order_amount: i32,
    pub max_order_amount: i32,
    pub markup_pct: f64,
    pub price_offset: i64,
    pub max_price_per_item: i64,
    pub fallback_unit_price: i64,
    pub reserve_balance: i64,
    /// Half-inventory cap (true for AutoLava buckets so lava_bucket slots stay open)
    pub collect_half_inventory: bool,
    /// Maximum total price for a single `/ah` listing (0 = unlimited)
    pub max_ah_listing_price: i64,
    /// Minimum stack size preferred on `/ah` before falling back to smaller listings
    pub preferred_ah_stack: i32,
    /// Try `/ah` instant buy first before falling back to `/order`
    pub try_ah_first: bool,
    /// Only try `/ah` (never place `/order`, e.g., dirt/food quick restock)
    pub ah_only: bool,
}

#[derive(Debug, Clone)]
pub enum AutoOrderAction {
    Idle,
    SendCommand(String),
    /// Left-click a GUI menu button (`container -> cursor#0`, container_id=59, works even with full inventory!).
    ClickGuiButton(u8),
    /// Take an actual item from Collect storage into player inventory (`container -> hotbar_and_inventory`).
    TakeStorageItem(u8),
    CloseContainer,
    SubmitSign(String),
    CancelSign,
    Log(String),
    Finished {
        owner: OrderOwner,
        item_id: String,
        ok: bool,
        acquired: i32,
        spent_est: i64,
        message: String,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum OrderPhase {
    Idle,
    // --- Shared pre-close ---
    PreClose,
    // --- /ah instant buy pipeline ---
    AhSendCmd,
    AhWaitOpen,
    AhSortLowest,
    AhScanPage,
    AhWaitConfirmGui,
    AhWaitBuyResult,
    // --- /order market + create + wait + collect pipeline ---
    OrderCheckBal,
    OrderWaitBal,
    OrderOpenMarket,
    OrderWaitMarketOpen,
    OrderScanMarketPage,
    OrderOpenYourOrders,
    OrderWaitYourOrders,
    OrderInspectYourOrders,
    // New Order creation wizard
    OrderWaitNewOrderScreen,
    OrderWaitItemSelectScreen,
    OrderWaitSearchSign,
    OrderWaitSearchResults,
    OrderWaitAfterPickItem,
    OrderWaitAmountSign,
    OrderWaitAfterAmount,
    OrderWaitPriceSign,
    OrderWaitAfterPrice,
    OrderWaitConfirmResult,
    // Delivery wait
    OrderWaitingDelivery,
    // Collect delivered items from Your Orders
    CollectOpenOrderCmd,
    CollectWaitOrderOpen,
    CollectWaitYourOrders,
    CollectClickOrderSlot,
    CollectWaitOrderDetail,
    CollectWaitStorageOpen,
    CollectTakeItems,
    // Final cleanup close
    PostClose,
}

pub struct AutoOrderEngine {
    pub owner: OrderOwner,
    pub job: Option<OrderJobConfig>,
    phase: OrderPhase,
    pub status_text: String,

    // Shared runtime context
    pub last_balance: i64,
    pub last_balance_ms: i64,
    pub last_market_price: i64,
    pub active_order_price: i64,
    pub ordered_amount: i32,
    pub delivered_count: i32,
    pub orders_placed: i32,
    pub items_collected: i32,

    // Step bookkeeping
    phase_since_ms: i64,
    next_act_ms: i64,
    prev_fp: String,
    page_num: i32,
    sort_clicks: i32,
    highest_market_price: i64,
    cur_order_amount: i32,
    order_confirm_attempt: u8,
    ah_round: u8,
    before_item_count: i32,
    acquired_total: i32,
    spent_est: i64,
    last_delivery_chat_ms: i64,
    last_recheck_ms: i64,
    collect_steps: i32,
    detail_retries: u8,
    finish_ok: bool,
    finish_msg: String,

    // Chat event flags
    chat_order_confirmed: bool,
    chat_no_money: bool,
    chat_already_bought: bool,
    pending_log: Option<String>,
}

impl Default for AutoOrderEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl AutoOrderEngine {
    pub fn new() -> Self {
        Self {
            owner: OrderOwner::None,
            job: None,
            phase: OrderPhase::Idle,
            status_text: "Idle".into(),
            last_balance: 0,
            last_balance_ms: 0,
            last_market_price: 0,
            active_order_price: 0,
            ordered_amount: 0,
            delivered_count: 0,
            orders_placed: 0,
            items_collected: 0,
            phase_since_ms: 0,
            next_act_ms: 0,
            prev_fp: String::new(),
            page_num: 1,
            sort_clicks: 0,
            highest_market_price: 0,
            cur_order_amount: 0,
            order_confirm_attempt: 0,
            ah_round: 0,
            before_item_count: 0,
            acquired_total: 0,
            spent_est: 0,
            last_delivery_chat_ms: 0,
            last_recheck_ms: 0,
            collect_steps: 0,
            detail_retries: 0,
            finish_ok: false,
            finish_msg: String::new(),
            chat_order_confirmed: false,
            chat_no_money: false,
            chat_already_bought: false,
            pending_log: None,
        }
    }

    pub fn is_active(&self) -> bool {
        self.phase != OrderPhase::Idle && self.job.is_some()
    }

    pub fn is_waiting_delivery(&self) -> bool {
        self.phase == OrderPhase::OrderWaitingDelivery
    }

    pub fn phase_label(&self) -> &'static str {
        match self.phase {
            OrderPhase::Idle => "idle",
            OrderPhase::PreClose | OrderPhase::PostClose => "closing_gui",
            OrderPhase::AhSendCmd
            | OrderPhase::AhWaitOpen
            | OrderPhase::AhSortLowest
            | OrderPhase::AhScanPage
            | OrderPhase::AhWaitConfirmGui
            | OrderPhase::AhWaitBuyResult => "buying_ah",
            OrderPhase::OrderCheckBal | OrderPhase::OrderWaitBal => "checking_balance",
            OrderPhase::OrderOpenMarket
            | OrderPhase::OrderWaitMarketOpen
            | OrderPhase::OrderScanMarketPage => "checking_price",
            OrderPhase::OrderOpenYourOrders
            | OrderPhase::OrderWaitYourOrders
            | OrderPhase::OrderInspectYourOrders
            | OrderPhase::OrderWaitNewOrderScreen
            | OrderPhase::OrderWaitItemSelectScreen
            | OrderPhase::OrderWaitSearchSign
            | OrderPhase::OrderWaitSearchResults
            | OrderPhase::OrderWaitAfterPickItem
            | OrderPhase::OrderWaitAmountSign
            | OrderPhase::OrderWaitAfterAmount
            | OrderPhase::OrderWaitPriceSign
            | OrderPhase::OrderWaitAfterPrice
            | OrderPhase::OrderWaitConfirmResult => "creating_order",
            OrderPhase::OrderWaitingDelivery => "waiting_delivery",
            OrderPhase::CollectOpenOrderCmd
            | OrderPhase::CollectWaitOrderOpen
            | OrderPhase::CollectWaitYourOrders
            | OrderPhase::CollectClickOrderSlot
            | OrderPhase::CollectWaitOrderDetail
            | OrderPhase::CollectWaitStorageOpen
            | OrderPhase::CollectTakeItems => "collecting_order",
        }
    }

    pub fn cancel(&mut self) {
        self.owner = OrderOwner::None;
        self.job = None;
        self.phase = OrderPhase::Idle;
        self.status_text = "Idle".into();
        self.pending_log = None;
    }

    pub fn start_job(&mut self, owner: OrderOwner, cfg: OrderJobConfig, now_ms: i64, current_count: i32) {
        self.owner = owner;
        self.status_text = if cfg.ah_only || cfg.try_ah_first {
            format!("Restocking {} via /ah...", cfg.item_id)
        } else {
            format!("Starting /order for {}...", cfg.item_id)
        };
        self.job = Some(cfg);
        self.phase = OrderPhase::PreClose;
        self.phase_since_ms = now_ms;
        self.next_act_ms = now_ms;
        self.prev_fp.clear();
        self.page_num = 1;
        self.sort_clicks = 0;
        self.highest_market_price = 0;
        self.cur_order_amount = 0;
        self.order_confirm_attempt = 0;
        self.ah_round = 0;
        self.before_item_count = current_count;
        self.acquired_total = 0;
        self.spent_est = 0;
        self.collect_steps = 0;
        self.detail_retries = 0;
        self.finish_ok = false;
        self.finish_msg.clear();
        self.chat_order_confirmed = false;
        self.chat_no_money = false;
        self.chat_already_bought = false;
        self.pending_log = None;
    }

    pub fn on_balance(&mut self, bal: i64, now_ms: i64) {
        self.last_balance = bal;
        self.last_balance_ms = now_ms;
    }

    pub fn on_chat(&mut self, plain: &str, now_ms: i64) {
        let low = plain.to_ascii_lowercase();
        if let Some(pos) = low.find("delivered you") {
            let after = &plain[(pos + "delivered you".len()).min(plain.len())..];
            let num: i32 = after
                .split_whitespace()
                .find_map(|w| w.trim_matches(|c: char| !c.is_ascii_digit()).parse::<i32>().ok())
                .unwrap_or(1);
            self.delivered_count = self.delivered_count.saturating_add(num.max(1));
            self.last_delivery_chat_ms = now_ms;
            if self.phase == OrderPhase::OrderWaitingDelivery {
                self.status_text = format!(
                    "Order filled {}/{} — preparing collect...",
                    self.delivered_count,
                    self.ordered_amount.max(self.delivered_count)
                );
            }
        }
        if low.contains("order is complete") {
            let target = self.ordered_amount.max(self.cur_order_amount).max(1);
            self.delivered_count = self.delivered_count.max(target);
            self.last_delivery_chat_ms = now_ms;
            if self.phase == OrderPhase::OrderWaitingDelivery {
                self.status_text = format!(
                    "Order complete ({}/{}) — collecting now!",
                    self.delivered_count, target
                );
            }
        }
        if low.contains("you ordered ") {
            self.chat_order_confirmed = true;
        }
        if low.contains("enough money") || low.contains("cannot afford") || low.contains("insufficient") {
            self.chat_no_money = true;
        }
        if low.contains("already bought") || low.contains("no longer available") || low.contains("expired") {
            self.chat_already_bought = true;
        }
    }

    fn set_phase(&mut self, next: OrderPhase, now_ms: i64, delay_ms: i64, status: impl Into<String>) {
        self.phase = next;
        self.phase_since_ms = now_ms;
        self.next_act_ms = now_ms + delay_ms;
        self.status_text = status.into();
    }

    fn finish_now(&mut self, ok: bool, msg: impl Into<String>, now_ms: i64) {
        self.finish_ok = ok;
        self.finish_msg = msg.into();
        self.set_phase(OrderPhase::PostClose, now_ms, 120, self.finish_msg.clone());
    }

    /// Main non-blocking state-machine tick. Called every bot tick when `is_active()` is true.
    #[allow(clippy::too_many_arguments)]
    pub fn tick(
        &mut self,
        now_ms: i64,
        container_open: bool,
        container_synced: bool,
        container_slots: &[GuiSlotView],
        sign_open: bool,
        sign_has_text: bool,
        inv: &AutoOrderInvSummary,
        can_send_cmd: bool,
    ) -> AutoOrderAction {
        if let Some(msg) = self.pending_log.take() {
            return AutoOrderAction::Log(msg);
        }
        let Some(cfg) = self.job.clone() else {
            self.phase = OrderPhase::Idle;
            return AutoOrderAction::Idle;
        };
        if now_ms < self.next_act_ms {
            return AutoOrderAction::Idle;
        }

        let cont_ready = container_open
            && container_synced
            && container_slots.iter().any(|s| !s.empty);
        let fp = container_fingerprint(container_slots);
        let elapsed = now_ms.saturating_sub(self.phase_since_ms);

        match self.phase {
            OrderPhase::Idle => AutoOrderAction::Idle,

            OrderPhase::PreClose => {
                if sign_open {
                    self.next_act_ms = now_ms + 260;
                    return AutoOrderAction::CancelSign;
                }
                if container_open {
                    self.next_act_ms = now_ms + 320;
                    return AutoOrderAction::CloseContainer;
                }
                if cfg.ah_only || cfg.try_ah_first {
                    self.set_phase(OrderPhase::AhSendCmd, now_ms, 100, format!("Opening /ah {}...", cfg.market_query));
                } else {
                    self.set_phase(OrderPhase::OrderCheckBal, now_ms, 100, "Checking balance (/bal)...".to_string());
                }
                AutoOrderAction::Idle
            }

            // =================================================================
            // /ah INSTANT BUY PIPELINE
            // =================================================================
            OrderPhase::AhSendCmd => {
                if !can_send_cmd {
                    return AutoOrderAction::Idle;
                }
                self.before_item_count = inv.target_count;
                self.page_num = 1;
                self.sort_clicks = 0;
                self.chat_no_money = false;
                self.chat_already_bought = false;
                let cmd = format!("/ah {}", cfg.market_query);
                self.set_phase(OrderPhase::AhWaitOpen, now_ms, 300, format!("Waiting for {}...", cmd));
                AutoOrderAction::SendCommand(cmd)
            }

            OrderPhase::AhWaitOpen => {
                if cont_ready {
                    self.set_phase(OrderPhase::AhSortLowest, now_ms, 320, format!("Sorting /ah {} by lowest price...", cfg.item_id));
                    return AutoOrderAction::Idle;
                }
                if elapsed > 10_000 {
                    if !cfg.ah_only {
                        self.pending_log = Some(format!("/ah {} did not open — switching to /order.", cfg.market_query));
                        self.set_phase(OrderPhase::OrderCheckBal, now_ms, 200, "Switching to /order...".to_string());
                    } else {
                        self.finish_now(false, format!("Failed to open /ah {}", cfg.market_query), now_ms);
                    }
                }
                AutoOrderAction::Idle
            }

            OrderPhase::AhSortLowest => {
                if !container_open {
                    self.fallback_or_fail_ah(&cfg, now_ms, "AH window closed unexpectedly");
                    return AutoOrderAction::Idle;
                }
                if !cont_ready {
                    return AutoOrderAction::Idle;
                }
                // Wait for container content to refresh after clicking the Filter button before re-checking!
                if !self.prev_fp.is_empty() && fp == self.prev_fp && elapsed < 1800 {
                    return AutoOrderAction::Idle;
                }
                self.prev_fp.clear();
                if self.sort_clicks < 5 {
                    if let Some(sort_slot) = find_ah_sort_button(container_slots) {
                        if !is_lowest_price_active(&sort_slot.lore) {
                            self.prev_fp = fp;
                            self.sort_clicks += 1;
                            self.phase_since_ms = now_ms;
                            self.next_act_ms = now_ms + 320;
                            return AutoOrderAction::ClickGuiButton(sort_slot.slot as u8);
                        }
                    }
                }
                self.set_phase(OrderPhase::AhScanPage, now_ms, 260, format!("Scanning /ah {} page 1...", cfg.item_id));
                AutoOrderAction::Idle
            }

            OrderPhase::AhScanPage => {
                if !container_open {
                    self.fallback_or_fail_ah(&cfg, now_ms, "AH closed during scan");
                    return AutoOrderAction::Idle;
                }
                if !cont_ready {
                    return AutoOrderAction::Idle;
                }
                if !self.prev_fp.is_empty() && fp == self.prev_fp && elapsed < 4500 {
                    return AutoOrderAction::Idle;
                }
                self.prev_fp.clear();

                let min_pref = cfg.preferred_ah_stack.max(1);
                let mut matches = find_cheapest_ah_listings(container_slots, &cfg.item_id, cfg.max_ah_listing_price, min_pref);
                if matches.is_empty() && self.page_num < 5 {
                    if let Some(next_slot) = find_next_page_button(container_slots) {
                        self.prev_fp = fp;
                        self.page_num += 1;
                        self.phase_since_ms = now_ms;
                        self.next_act_ms = now_ms + 320;
                        self.status_text = format!("Scanning /ah {} page {}...", cfg.item_id, self.page_num);
                        return AutoOrderAction::ClickGuiButton(next_slot as u8);
                    }
                }
                if matches.is_empty() {
                    // For ah_only bulk supplies (e.g., golden_carrot food / dirt), never pay stack price for 1x item!
                    let fallback_min_cnt = if cfg.ah_only && cfg.preferred_ah_stack >= 8 {
                        (cfg.preferred_ah_stack / 2).max(4)
                    } else {
                        1
                    };
                    matches = find_cheapest_ah_listings(container_slots, &cfg.item_id, cfg.max_ah_listing_price, fallback_min_cnt);
                }
                let pick_idx = (self.ah_round as usize).min(matches.len().saturating_sub(1));
                if let Some(best) = matches.get(pick_idx) {
                    self.prev_fp = fp;
                    self.spent_est = best.price;
                    self.pending_log = Some(format!(
                        "Buying {} x{} on /ah for ${}...",
                        cfg.item_id, best.count, best.price
                    ));
                    self.set_phase(
                        OrderPhase::AhWaitConfirmGui,
                        now_ms,
                        320,
                        format!("Confirming /ah {} x{} (${})...", cfg.item_id, best.count, best.price),
                    );
                    return AutoOrderAction::ClickGuiButton(best.slot as u8);
                }

                self.fallback_or_fail_ah(&cfg, now_ms, &format!("No affordable {} on /ah", cfg.item_id));
                AutoOrderAction::Idle
            }

            OrderPhase::AhWaitConfirmGui => {
                if !container_open {
                    self.set_phase(OrderPhase::AhWaitBuyResult, now_ms, 250, "Checking purchase result...".to_string());
                    return AutoOrderAction::Idle;
                }
                if cont_ready && (fp != self.prev_fp || elapsed > 1200) {
                    if let Some(conf) = find_confirm_button(container_slots) {
                        self.set_phase(OrderPhase::AhWaitBuyResult, now_ms, 320, "Waiting for /ah item delivery...".to_string());
                        return AutoOrderAction::ClickGuiButton(conf as u8);
                    }
                }
                if elapsed > 6000 {
                    self.fallback_or_fail_ah(&cfg, now_ms, "AH confirm button timeout");
                }
                AutoOrderAction::Idle
            }

            OrderPhase::AhWaitBuyResult => {
                let gained = inv.target_count - self.before_item_count;
                if gained > 0 {
                    self.acquired_total += gained;
                    self.items_collected += gained;
                    self.finish_now(true, format!("Bought +{} {} from /ah (${})", gained, cfg.item_id, self.spent_est), now_ms);
                    return AutoOrderAction::Idle;
                }
                if self.chat_already_bought && self.ah_round < 2 {
                    self.chat_already_bought = false;
                    self.ah_round += 1;
                    self.set_phase(OrderPhase::PreClose, now_ms, 250, "Listing already bought — trying next /ah listing...".to_string());
                    return AutoOrderAction::Idle;
                }
                if self.chat_no_money || elapsed > 3200 {
                    let reason = if self.chat_no_money {
                        "Not enough balance for /ah listing"
                    } else {
                        "AH purchase did not complete"
                    };
                    self.fallback_or_fail_ah(&cfg, now_ms, reason);
                }
                AutoOrderAction::Idle
            }

            // =================================================================
            // /order FULL DONUTSMP PIPELINE (Market Scan -> Your Orders -> New Order -> Wait -> Collect!)
            // =================================================================
            OrderPhase::OrderCheckBal => {
                if container_open {
                    self.next_act_ms = now_ms + 300;
                    return AutoOrderAction::CloseContainer;
                }
                // Reuse fresh balance (<25s old) if we already have one > 0
                if self.last_balance > 0 && now_ms - self.last_balance_ms < 25_000 {
                    self.set_phase(OrderPhase::OrderOpenMarket, now_ms, 120, format!("Checking /order {} price...", cfg.market_query));
                    return AutoOrderAction::Idle;
                }
                if !can_send_cmd {
                    return AutoOrderAction::Idle;
                }
                self.set_phase(OrderPhase::OrderWaitBal, now_ms, 300, "Waiting for /bal response...".to_string());
                AutoOrderAction::SendCommand("/bal".into())
            }

            OrderPhase::OrderWaitBal => {
                if now_ms - self.last_balance_ms < 5_000 || elapsed > 4_000 {
                    self.set_phase(OrderPhase::OrderOpenMarket, now_ms, 150, format!("Opening /order {}...", cfg.market_query));
                }
                AutoOrderAction::Idle
            }

            OrderPhase::OrderOpenMarket => {
                if container_open {
                    self.next_act_ms = now_ms + 300;
                    return AutoOrderAction::CloseContainer;
                }
                if !can_send_cmd {
                    return AutoOrderAction::Idle;
                }
                self.page_num = 1;
                self.highest_market_price = 0;
                self.prev_fp.clear();
                let cmd = format!("/order {}", cfg.market_query);
                self.set_phase(OrderPhase::OrderWaitMarketOpen, now_ms, 320, format!("Scanning {}...", cmd));
                AutoOrderAction::SendCommand(cmd)
            }

            OrderPhase::OrderWaitMarketOpen => {
                if cont_ready {
                    self.set_phase(OrderPhase::OrderScanMarketPage, now_ms, 300, format!("Scanning market orders for {} (p1)...", cfg.item_id));
                    return AutoOrderAction::Idle;
                }
                if elapsed > 10_000 {
                    self.highest_market_price = cfg.fallback_unit_price.max(1);
                    self.compute_target_order_price(&cfg);
                    self.set_phase(OrderPhase::OrderOpenYourOrders, now_ms, 200, "Using fallback price -> opening /order...".to_string());
                }
                AutoOrderAction::Idle
            }

            OrderPhase::OrderScanMarketPage => {
                if !container_open {
                    self.compute_target_order_price(&cfg);
                    self.set_phase(OrderPhase::OrderOpenYourOrders, now_ms, 200, "Opening /order -> Your Orders...".to_string());
                    return AutoOrderAction::Idle;
                }
                if !cont_ready {
                    return AutoOrderAction::Idle;
                }
                if !self.prev_fp.is_empty() && fp == self.prev_fp && elapsed < 5000 {
                    return AutoOrderAction::Idle;
                }
                self.prev_fp.clear();

                for s in container_slots.iter().filter(|s| s.slot < 45 && !s.empty) {
                    if item_matches_target(&s.name, &s.display_name, &cfg.item_id) {
                        if let Some(p) = parse_order_each_price(&s.lore) {
                            if p > self.highest_market_price {
                                self.highest_market_price = p;
                            }
                        }
                    }
                }

                if self.highest_market_price > 0 || self.page_num >= 10 {
                    self.compute_target_order_price(&cfg);
                    self.pending_log = Some(format!(
                        "Market {} price: ${}/ea -> target bid ${}/ea (+{}%)",
                        cfg.item_id, self.last_market_price, self.active_order_price, cfg.markup_pct as i32
                    ));
                    self.set_phase(OrderPhase::OrderOpenYourOrders, now_ms, 220, "Opening Your Orders...".to_string());
                    return AutoOrderAction::Idle;
                }

                if let Some(next_slot) = find_next_page_button(container_slots) {
                    self.prev_fp = fp;
                    self.page_num += 1;
                    self.phase_since_ms = now_ms;
                    self.next_act_ms = now_ms + 320;
                    self.status_text = format!("Scanning {} orders (page {})...", cfg.item_id, self.page_num);
                    return AutoOrderAction::ClickGuiButton(next_slot as u8);
                }

                self.compute_target_order_price(&cfg);
                self.set_phase(OrderPhase::OrderOpenYourOrders, now_ms, 220, "Opening Your Orders...".to_string());
                AutoOrderAction::Idle
            }

            OrderPhase::OrderOpenYourOrders => {
                if container_open {
                    if !cont_ready {
                        return AutoOrderAction::Idle;
                    }
                    if find_new_order_button(container_slots).is_some() {
                        self.set_phase(OrderPhase::OrderInspectYourOrders, now_ms, 260, "Checking Your Orders...".to_string());
                        return AutoOrderAction::Idle;
                    }
                    if let Some(yo_slot) = find_your_orders_button(container_slots) {
                        self.prev_fp = fp;
                        self.set_phase(OrderPhase::OrderWaitYourOrders, now_ms, 320, "Entering Your Orders...".to_string());
                        return AutoOrderAction::ClickGuiButton(yo_slot as u8);
                    }
                    self.next_act_ms = now_ms + 300;
                    return AutoOrderAction::CloseContainer;
                }
                if !can_send_cmd {
                    return AutoOrderAction::Idle;
                }
                self.set_phase(OrderPhase::OrderWaitYourOrders, now_ms, 350, "Opening /order...".to_string());
                AutoOrderAction::SendCommand("/order".into())
            }

            OrderPhase::OrderWaitYourOrders => {
                if cont_ready {
                    if find_new_order_button(container_slots).is_some()
                        || (self.prev_fp != fp && find_your_orders_button(container_slots).is_none())
                    {
                        self.set_phase(OrderPhase::OrderInspectYourOrders, now_ms, 300, "Inspecting Your Orders...".to_string());
                        return AutoOrderAction::Idle;
                    }
                    if let Some(yo_slot) = find_your_orders_button(container_slots) {
                        if elapsed > 380 {
                            self.prev_fp = fp;
                            self.phase_since_ms = now_ms;
                            self.next_act_ms = now_ms + 340;
                            return AutoOrderAction::ClickGuiButton(yo_slot as u8);
                        }
                    }
                }
                if elapsed > 10_000 {
                    self.finish_now(false, "Failed to open Your Orders menu", now_ms);
                }
                AutoOrderAction::Idle
            }

            OrderPhase::OrderInspectYourOrders => {
                if !container_open {
                    self.finish_now(false, "Your Orders closed unexpectedly", now_ms);
                    return AutoOrderAction::Idle;
                }
                if !cont_ready {
                    return AutoOrderAction::Idle;
                }
                if let Some((slot_idx, del_opt)) = find_existing_order_slot(container_slots, &cfg.item_id) {
                    if let Some((del, tot)) = del_opt {
                        self.delivered_count = del;
                        self.ordered_amount = tot;
                        if del > 0 {
                            self.pending_log = Some(format!(
                                "Found existing {} order ({}/{} delivered) — collecting!",
                                cfg.item_id, del, tot
                            ));
                            self.prev_fp = fp;
                            self.detail_retries = 0;
                            self.set_phase(OrderPhase::CollectWaitOrderDetail, now_ms, 380, format!("Opening {} order detail...", cfg.item_id));
                            return AutoOrderAction::ClickGuiButton(slot_idx as u8);
                        }
                    }
                    self.pending_log = Some(format!("Existing {} order active — waiting for delivery...", cfg.item_id));
                    self.last_recheck_ms = now_ms;
                    self.set_phase(
                        OrderPhase::OrderWaitingDelivery,
                        now_ms,
                        400,
                        format!("Waiting for {} delivery ({}/{})...", cfg.item_id, self.delivered_count, self.ordered_amount.max(1)),
                    );
                    return AutoOrderAction::CloseContainer;
                }

                let amount = calculate_order_amount(
                    self.last_balance,
                    self.active_order_price,
                    cfg.reserve_balance,
                    cfg.desired_amount,
                    cfg.max_order_amount,
                    DONUT_ORDER_TAX_RATE,
                );
                if amount < cfg.min_order_amount.max(1) {
                    self.finish_now(
                        false,
                        format!(
                            "Insufficient balance (${}) to order {} @ ${}/ea (+2% tax)",
                            self.last_balance, cfg.item_id, self.active_order_price
                        ),
                        now_ms,
                    );
                    return AutoOrderAction::Idle;
                }
                self.cur_order_amount = amount;
                self.order_confirm_attempt = 0;

                if let Some(new_btn) = find_new_order_button(container_slots) {
                    self.prev_fp = fp;
                    self.set_phase(
                        OrderPhase::OrderWaitNewOrderScreen,
                        now_ms,
                        320,
                        format!("Creating order: {}x {} @ ${}...", amount, cfg.item_id, self.active_order_price),
                    );
                    return AutoOrderAction::ClickGuiButton(new_btn as u8);
                }

                self.finish_now(false, "No empty New Order slot available in Your Orders", now_ms);
                AutoOrderAction::Idle
            }

            OrderPhase::OrderWaitNewOrderScreen => {
                if !container_open {
                    if elapsed > 7_000 {
                        self.finish_now(false, "New Order screen closed", now_ms);
                    }
                    return AutoOrderAction::Idle;
                }
                if cont_ready && (fp != self.prev_fp || elapsed > 1200) {
                    if let Some(item_btn) = find_new_order_item_btn(container_slots) {
                        self.prev_fp = fp;
                        self.set_phase(OrderPhase::OrderWaitItemSelectScreen, now_ms, 320, "Selecting order item...".to_string());
                        return AutoOrderAction::ClickGuiButton(item_btn as u8);
                    }
                }
                if elapsed > 8_000 {
                    self.finish_now(false, "New Order Item button not found", now_ms);
                }
                AutoOrderAction::Idle
            }

            OrderPhase::OrderWaitItemSelectScreen => {
                if !container_open {
                    if elapsed > 7_000 {
                        self.finish_now(false, "Item selector screen closed", now_ms);
                    }
                    return AutoOrderAction::Idle;
                }
                if cont_ready && (fp != self.prev_fp || elapsed > 1200) {
                    if let Some(direct) = find_search_result_slot(container_slots, &cfg.item_id) {
                        self.prev_fp = fp;
                        self.set_phase(OrderPhase::OrderWaitAfterPickItem, now_ms, 320, format!("Picked {}...", cfg.item_id));
                        return AutoOrderAction::ClickGuiButton(direct as u8);
                    }
                    if let Some(search_btn) = find_search_button(container_slots) {
                        self.set_phase(OrderPhase::OrderWaitSearchSign, now_ms, 280, format!("Searching '{}'...", cfg.sign_search_query));
                        return AutoOrderAction::ClickGuiButton(search_btn as u8);
                    }
                }
                if elapsed > 8_000 {
                    self.finish_now(false, "Search button not found in item selector", now_ms);
                }
                AutoOrderAction::Idle
            }

            OrderPhase::OrderWaitSearchSign => {
                // Wait for BLOCK_ENTITY_DATA sign text (or opened_at fallback from bot.rs) so server-targeted line (e.g. Line 4) is known!
                if sign_open && sign_has_text {
                    self.prev_fp = fp;
                    self.set_phase(OrderPhase::OrderWaitSearchResults, now_ms, 380, format!("Submitting search '{}'...", cfg.sign_search_query));
                    return AutoOrderAction::SubmitSign(cfg.sign_search_query.clone());
                }
                if elapsed > 8_500 {
                    self.finish_now(false, "Search Sign Editor did not open", now_ms);
                }
                AutoOrderAction::Idle
            }

            OrderPhase::OrderWaitSearchResults => {
                if cont_ready && elapsed > 280 {
                    if let Some(choice) = find_search_result_slot(container_slots, &cfg.item_id) {
                        self.prev_fp = fp;
                        self.set_phase(OrderPhase::OrderWaitAfterPickItem, now_ms, 340, format!("Selected {}...", cfg.item_id));
                        return AutoOrderAction::ClickGuiButton(choice as u8);
                    }
                    if elapsed > 4_500 {
                        self.finish_now(false, format!("Item '{}' not found in /order search results", cfg.item_id), now_ms);
                        return AutoOrderAction::Idle;
                    }
                }
                if elapsed > 9_500 {
                    self.finish_now(false, "Order search results did not open", now_ms);
                }
                AutoOrderAction::Idle
            }

            OrderPhase::OrderWaitAfterPickItem => {
                if cont_ready && (fp != self.prev_fp || elapsed > 1200) {
                    if let Some(amt_btn) = find_amount_button(container_slots) {
                        self.set_phase(
                            OrderPhase::OrderWaitAmountSign,
                            now_ms,
                            280,
                            format!("Setting amount {}...", self.cur_order_amount),
                        );
                        return AutoOrderAction::ClickGuiButton(amt_btn as u8);
                    }
                }
                if elapsed > 8_500 {
                    self.finish_now(false, "Amount button not found on New Order screen", now_ms);
                }
                AutoOrderAction::Idle
            }

            OrderPhase::OrderWaitAmountSign => {
                if sign_open && sign_has_text {
                    let s = self.cur_order_amount.to_string();
                    self.prev_fp = fp;
                    self.set_phase(OrderPhase::OrderWaitAfterAmount, now_ms, 380, format!("Submitted amount {}...", s));
                    return AutoOrderAction::SubmitSign(s);
                }
                if elapsed > 8_500 {
                    self.finish_now(false, "Amount Sign Editor did not open", now_ms);
                }
                AutoOrderAction::Idle
            }

            OrderPhase::OrderWaitAfterAmount => {
                if cont_ready && elapsed > 280 {
                    if self.order_confirm_attempt == 0 {
                        if let Some(price_btn) = find_price_button(container_slots) {
                            self.set_phase(
                                OrderPhase::OrderWaitPriceSign,
                                now_ms,
                                280,
                                format!("Setting price ${}...", self.active_order_price),
                            );
                            return AutoOrderAction::ClickGuiButton(price_btn as u8);
                        }
                    } else if let Some(conf_btn) = find_order_confirm_button(container_slots) {
                        self.chat_order_confirmed = false;
                        self.chat_no_money = false;
                        self.delivered_count = 0;
                        self.last_delivery_chat_ms = 0;
                        self.set_phase(OrderPhase::OrderWaitConfirmResult, now_ms, 360, "Confirming adjusted order...".to_string());
                        return AutoOrderAction::ClickGuiButton(conf_btn as u8);
                    }
                }
                if elapsed > 9_500 {
                    self.finish_now(false, "Container did not return after Amount sign", now_ms);
                }
                AutoOrderAction::Idle
            }

            OrderPhase::OrderWaitPriceSign => {
                if sign_open && sign_has_text {
                    let s = self.active_order_price.to_string();
                    self.prev_fp = fp;
                    self.set_phase(OrderPhase::OrderWaitAfterPrice, now_ms, 380, format!("Submitted price ${}...", s));
                    return AutoOrderAction::SubmitSign(s);
                }
                if elapsed > 8_500 {
                    self.finish_now(false, "Price Sign Editor did not open", now_ms);
                }
                AutoOrderAction::Idle
            }

            OrderPhase::OrderWaitAfterPrice => {
                if cont_ready && elapsed > 280 {
                    if let Some(conf_btn) = find_order_confirm_button(container_slots) {
                        self.chat_order_confirmed = false;
                        self.chat_no_money = false;
                        self.delivered_count = 0;
                        self.last_delivery_chat_ms = 0;
                        self.set_phase(
                            OrderPhase::OrderWaitConfirmResult,
                            now_ms,
                            360,
                            format!("Confirming order {}x {} @ ${}...", self.cur_order_amount, cfg.item_id, self.active_order_price),
                        );
                        return AutoOrderAction::ClickGuiButton(conf_btn as u8);
                    }
                }
                if elapsed > 9_500 {
                    self.finish_now(false, "Confirm button not found after Price sign", now_ms);
                }
                AutoOrderAction::Idle
            }

            OrderPhase::OrderWaitConfirmResult => {
                if self.chat_no_money {
                    self.chat_no_money = false;
                    if self.order_confirm_attempt == 0 && self.cur_order_amount > 1 {
                        self.order_confirm_attempt += 1;
                        self.cur_order_amount = ((self.cur_order_amount as f64 * 0.95).floor() as i32).max(1);
                        self.pending_log = Some(format!(
                            "Balance slightly tight on confirm — retrying with amount {}...",
                            self.cur_order_amount
                        ));
                        self.set_phase(OrderPhase::OrderWaitAfterPickItem, now_ms, 350, "Retrying with lower amount...".to_string());
                        return AutoOrderAction::Idle;
                    }
                    self.finish_now(false, "Not enough balance to place order", now_ms);
                    return AutoOrderAction::Idle;
                }
                if self.chat_order_confirmed || !container_open || elapsed > 3_500 {
                    // IMPORTANT: Preserve `delivered_count` & `last_delivery_chat_ms` here!
                    // On DonutSMP, players often fill cheap orders within 100ms of clicking Confirm
                    // (BEFORE OrderWaitConfirmResult's 360ms tick fires!). Wiping them here caused
                    // AutoOrder to miss instant deliveries and stall for 30s!
                    self.ordered_amount = self.cur_order_amount;
                    self.orders_placed += 1;
                    self.last_recheck_ms = now_ms;
                    let est = ((self.cur_order_amount as f64) * (self.active_order_price as f64) * (1.0 + DONUT_ORDER_TAX_RATE)).ceil() as i64;
                    self.spent_est = est;
                    self.pending_log = Some(format!(
                        "Order placed: {}x {} @ ${}/ea (est. ${} incl. 2% tax).",
                        self.cur_order_amount, cfg.item_id, self.active_order_price, est
                    ));
                    self.set_phase(
                        OrderPhase::OrderWaitingDelivery,
                        now_ms,
                        500,
                        format!("Waiting delivery: {}/{} {}...", self.delivered_count, self.ordered_amount, cfg.item_id),
                    );
                    if container_open {
                        return AutoOrderAction::CloseContainer;
                    }
                    return AutoOrderAction::Idle;
                }
                AutoOrderAction::Idle
            }

            // =================================================================
            // WAIT FOR DELIVERY & PERIODIC YOUR-ORDERS POLLING
            // =================================================================
            OrderPhase::OrderWaitingDelivery => {
                if container_open {
                    self.next_act_ms = now_ms + 300;
                    return AutoOrderAction::CloseContainer;
                }
                let fully_delivered = self.ordered_amount > 0 && self.delivered_count >= self.ordered_amount;
                let partial_idle = self.delivered_count > 0
                    && self.last_delivery_chat_ms > 0
                    && now_ms - self.last_delivery_chat_ms >= 14_000;
                let periodic_poll = now_ms - self.last_recheck_ms >= 30_000;

                if fully_delivered || partial_idle || periodic_poll {
                    self.last_recheck_ms = now_ms;
                    self.set_phase(
                        OrderPhase::CollectOpenOrderCmd,
                        now_ms,
                        120,
                        format!("Checking Your Orders to collect {}...", cfg.item_id),
                    );
                    return AutoOrderAction::Idle;
                }
                self.status_text = format!(
                    "Waiting delivery: {}/{} {} @ ${}",
                    self.delivered_count,
                    self.ordered_amount.max(1),
                    cfg.item_id,
                    self.active_order_price
                );
                self.next_act_ms = now_ms + 900;
                AutoOrderAction::Idle
            }

            // =================================================================
            // COLLECT DELIVERED ITEMS FROM YOUR ORDERS
            // =================================================================
            OrderPhase::CollectOpenOrderCmd => {
                if container_open {
                    self.next_act_ms = now_ms + 280;
                    return AutoOrderAction::CloseContainer;
                }
                if !can_send_cmd {
                    return AutoOrderAction::Idle;
                }
                self.prev_fp.clear();
                self.set_phase(OrderPhase::CollectWaitOrderOpen, now_ms, 320, "Opening /order to collect...".to_string());
                AutoOrderAction::SendCommand("/order".into())
            }

            OrderPhase::CollectWaitOrderOpen => {
                if cont_ready {
                    if find_new_order_button(container_slots).is_some() {
                        self.set_phase(OrderPhase::CollectClickOrderSlot, now_ms, 350, "Finding active order...".to_string());
                        return AutoOrderAction::Idle;
                    }
                    if let Some(yo) = find_your_orders_button(container_slots) {
                        self.prev_fp = fp;
                        self.set_phase(OrderPhase::CollectWaitYourOrders, now_ms, 340, "Opening Your Orders...".to_string());
                        return AutoOrderAction::ClickGuiButton(yo as u8);
                    }
                }
                if elapsed > 9_000 {
                    self.set_phase(OrderPhase::OrderWaitingDelivery, now_ms, 2000, "Retry waiting delivery...".to_string());
                }
                AutoOrderAction::Idle
            }

            OrderPhase::CollectWaitYourOrders => {
                if cont_ready && (fp != self.prev_fp || elapsed > 1200) {
                    self.set_phase(OrderPhase::CollectClickOrderSlot, now_ms, 420, "Opening order detail...".to_string());
                    return AutoOrderAction::Idle;
                }
                if elapsed > 8_000 {
                    self.set_phase(OrderPhase::OrderWaitingDelivery, now_ms, 2000, "Your Orders timeout, retrying...".to_string());
                }
                AutoOrderAction::Idle
            }

            OrderPhase::CollectClickOrderSlot => {
                if !container_open {
                    self.set_phase(OrderPhase::OrderWaitingDelivery, now_ms, 2000, "Waiting delivery...".to_string());
                    return AutoOrderAction::Idle;
                }
                if !cont_ready {
                    return AutoOrderAction::Idle;
                }
                if let Some((slot_idx, del_opt)) = find_existing_order_slot(container_slots, &cfg.item_id) {
                    if let Some((del, tot)) = del_opt {
                        self.delivered_count = del;
                        self.ordered_amount = tot;
                        if del == 0 {
                            self.last_recheck_ms = now_ms;
                            self.set_phase(
                                OrderPhase::OrderWaitingDelivery,
                                now_ms,
                                500,
                                format!("Waiting delivery: 0/{} {}...", tot.max(1), cfg.item_id),
                            );
                            return AutoOrderAction::CloseContainer;
                        }
                    }
                    self.prev_fp = fp;
                    self.detail_retries = 0;
                    self.set_phase(OrderPhase::CollectWaitOrderDetail, now_ms, 380, format!("Opening {} collect menu...", cfg.item_id));
                    return AutoOrderAction::ClickGuiButton(slot_idx as u8);
                }
                if self.acquired_total > 0 {
                    self.finish_now(true, format!("Collected {} {}", self.acquired_total, cfg.item_id), now_ms);
                } else {
                    self.set_phase(OrderPhase::OrderCheckBal, now_ms, 400, "Order gone — rechecking...".to_string());
                }
                AutoOrderAction::Idle
            }

            OrderPhase::CollectWaitOrderDetail => {
                if !container_open {
                    self.set_phase(OrderPhase::OrderWaitingDelivery, now_ms, 1500, "Order detail closed, retrying...".to_string());
                    return AutoOrderAction::Idle;
                }
                if cont_ready && fp != self.prev_fp {
                    if let Some(collect_btn) = find_collect_button(container_slots) {
                        self.prev_fp = fp;
                        self.before_item_count = inv.target_count;
                        self.collect_steps = 0;
                        self.set_phase(OrderPhase::CollectWaitStorageOpen, now_ms, 340, format!("Collecting {}...", cfg.item_id));
                        return AutoOrderAction::ClickGuiButton(collect_btn as u8);
                    }
                }
                if elapsed > 2_500 && self.detail_retries < 2 {
                    self.detail_retries += 1;
                    if let Some((slot_idx, _)) = find_existing_order_slot(container_slots, &cfg.item_id) {
                        self.phase_since_ms = now_ms;
                        self.next_act_ms = now_ms + 380;
                        return AutoOrderAction::ClickGuiButton(slot_idx as u8);
                    }
                }
                if elapsed > 7_000 {
                    self.set_phase(OrderPhase::OrderWaitingDelivery, now_ms, 2000, "Collect screen timeout, retrying...".to_string());
                }
                AutoOrderAction::Idle
            }

            OrderPhase::CollectWaitStorageOpen => {
                if cont_ready && (fp != self.prev_fp || elapsed > 1200) {
                    self.set_phase(OrderPhase::CollectTakeItems, now_ms, 260, format!("Taking {} into inventory...", cfg.item_id));
                    return AutoOrderAction::Idle;
                }
                if elapsed > 7_000 {
                    self.set_phase(OrderPhase::OrderWaitingDelivery, now_ms, 2000, "Collect storage timeout".to_string());
                }
                AutoOrderAction::Idle
            }

            OrderPhase::CollectTakeItems => {
                if !container_open {
                    let gained = (inv.target_count - self.before_item_count).max(0);
                    self.acquired_total += gained;
                    self.items_collected += gained;
                    self.finish_now(self.acquired_total > 0, format!("Collected {} {}", self.acquired_total, cfg.item_id), now_ms);
                    return AutoOrderAction::Idle;
                }

                let usable = (inv.free_slots + inv.target_slots - inv.reserve_extra_slots).max(2);
                let max_target_slots = if cfg.collect_half_inventory {
                    (usable / 2).max(1)
                } else {
                    (usable - 1).max(1)
                };
                let min_keep_free = if cfg.collect_half_inventory {
                    (usable / 2).max(1)
                } else {
                    1
                };

                if inv.target_slots >= max_target_slots || inv.free_slots <= min_keep_free || self.collect_steps >= 45 {
                    let gained = (inv.target_count - self.before_item_count).max(0);
                    self.acquired_total += gained;
                    self.items_collected += gained;
                    self.finish_now(
                        self.acquired_total > 0 || inv.target_count > 0,
                        format!("Collected {} {} (inv now {})", self.acquired_total, cfg.item_id, inv.target_count),
                        now_ms,
                    );
                    return AutoOrderAction::Idle;
                }

                if let Some(s) = container_slots
                    .iter()
                    .find(|s| s.slot < 45 && !s.empty && item_matches_target(&s.name, &s.display_name, &cfg.item_id))
                {
                    self.collect_steps += 1;
                    self.next_act_ms = now_ms + 240;
                    return AutoOrderAction::TakeStorageItem(s.slot as u8);
                }

                // No more matching items in storage right now
                let gained = (inv.target_count - self.before_item_count).max(0);
                self.acquired_total += gained;
                self.items_collected += gained;
                if self.acquired_total > 0 || inv.target_count > 0 {
                    self.finish_now(true, format!("Collected {} {}", self.acquired_total, cfg.item_id), now_ms);
                } else {
                    // Storage empty -> reset delivered counter so OrderWaitingDelivery actually waits for
                    // new deliveries / periodic poll instead of spinning every 2s!
                    self.delivered_count = 0;
                    self.last_delivery_chat_ms = 0;
                    self.last_recheck_ms = now_ms;
                    self.set_phase(
                        OrderPhase::OrderWaitingDelivery,
                        now_ms,
                        600,
                        format!("Storage empty — waiting more {}...", cfg.item_id),
                    );
                    return AutoOrderAction::CloseContainer;
                }
                AutoOrderAction::Idle
            }

            OrderPhase::PostClose => {
                if sign_open {
                    self.next_act_ms = now_ms + 240;
                    return AutoOrderAction::CancelSign;
                }
                if container_open {
                    self.next_act_ms = now_ms + 260;
                    return AutoOrderAction::CloseContainer;
                }
                let owner = self.owner.clone();
                let item_id = cfg.item_id.clone();
                let ok = self.finish_ok;
                let acq = self.acquired_total;
                let spent = self.spent_est;
                let msg = self.finish_msg.clone();
                self.owner = OrderOwner::None;
                self.job = None;
                self.phase = OrderPhase::Idle;
                self.status_text = msg.clone();
                AutoOrderAction::Finished {
                    owner,
                    item_id,
                    ok,
                    acquired: acq,
                    spent_est: spent,
                    message: msg,
                }
            }
        }
    }

    fn fallback_or_fail_ah(&mut self, cfg: &OrderJobConfig, now_ms: i64, reason: &str) {
        if !cfg.ah_only {
            self.pending_log = Some(format!("{} — switching to /order for {}!", reason, cfg.item_id));
            self.set_phase(OrderPhase::OrderCheckBal, now_ms, 260, format!("Switching to /order {}...", cfg.item_id));
        } else {
            self.finish_now(false, reason.to_string(), now_ms);
        }
    }

    fn compute_target_order_price(&mut self, cfg: &OrderJobConfig) {
        let market = if self.highest_market_price > 0 {
            self.highest_market_price
        } else {
            cfg.fallback_unit_price.max(1)
        };
        self.last_market_price = market;
        let markup = cfg.markup_pct.clamp(0.0, 200.0);
        let mut target = ((market as f64) * (1.0 + markup / 100.0)).ceil() as i64 + cfg.price_offset;
        target = target.max(1);
        if cfg.max_price_per_item > 0 {
            target = target.min(cfg.max_price_per_item);
        }
        self.active_order_price = target;
    }
}

// =========================================================================
// Pure Parsing & Matching Helpers (Unit-Tested!)
// =========================================================================

pub fn strip_mc_colors(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        if c == '§' {
            let _ = chars.next();
            continue;
        }
        out.push(c);
    }
    out
}

pub fn parse_money_text(text: &str) -> Option<i64> {
    let clean = strip_mc_colors(text);
    let bytes = clean.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'$' {
            i += 1;
            while i < bytes.len() && bytes[i].is_ascii_whitespace() {
                i += 1;
            }
            let start = i;
            let mut num = String::new();
            while i < bytes.len() {
                let c = bytes[i] as char;
                if c.is_ascii_digit() || c == '.' || c == ',' {
                    if c != ',' {
                        num.push(c);
                    }
                    i += 1;
                } else {
                    break;
                }
            }
            if i > start {
                if let Ok(mut val) = num.parse::<f64>() {
                    if i < bytes.len() {
                        match (bytes[i] as char).to_ascii_lowercase() {
                            'k' => val *= 1_000.0,
                            'm' => val *= 1_000_000.0,
                            'b' => val *= 1_000_000_000.0,
                            't' => val *= 1_000_000_000_000.0,
                            _ => {}
                        }
                    }
                    if val.is_finite() && val >= 0.0 {
                        return Some(val.round() as i64);
                    }
                }
            }
        } else {
            i += 1;
        }
    }
    None
}

pub fn parse_order_each_price(lore: &[String]) -> Option<i64> {
    for line in lore {
        let low = strip_mc_colors(line).to_ascii_lowercase();
        if low.contains("each") || low.contains("per ") {
            if let Some(p) = parse_money_text(line) {
                if p > 0 {
                    return Some(p);
                }
            }
        }
    }
    for line in lore {
        if let Some(p) = parse_money_text(line) {
            if p > 0 {
                return Some(p);
            }
        }
    }
    None
}

pub fn parse_delivered_lore(lore: &[String]) -> Option<(i32, i32)> {
    for line in lore {
        let clean = strip_mc_colors(line);
        let low = clean.to_ascii_lowercase();
        if low.contains("delivered") || low.contains('/') {
            // Find `N/M` token (allowing commas like `1,000/2,000`)
            for tok in clean.split_whitespace() {
                if let Some((a, b)) = tok.split_once('/') {
                    let da: String = a.chars().filter(|c| c.is_ascii_digit()).collect();
                    let db: String = b.chars().filter(|c| c.is_ascii_digit()).collect();
                    if let (Ok(del), Ok(tot)) = (da.parse::<i32>(), db.parse::<i32>()) {
                        if tot > 0 {
                            return Some((del, tot));
                        }
                    }
                }
            }
        }
    }
    None
}

pub fn calculate_order_amount(
    balance: i64,
    price_per_item: i64,
    reserve_balance: i64,
    desired_amount: i32,
    max_order_amount: i32,
    tax_rate: f64,
) -> i32 {
    let price = price_per_item.max(1) as f64;
    let usable = (balance - reserve_balance.max(0) - 1).max(0) as f64;
    let raw_max = (usable / (price * (1.0 + tax_rate.max(0.0)))).floor() as i32;
    let mut amt = raw_max.max(0);
    if desired_amount > 0 {
        amt = amt.min(desired_amount);
    }
    if max_order_amount > 0 {
        amt = amt.min(max_order_amount);
    }
    amt.max(0)
}

pub fn search_query_for_item(item_id: &str) -> (String, String) {
    let clean = item_id
        .strip_prefix("minecraft:")
        .unwrap_or(item_id)
        .trim()
        .to_ascii_lowercase();
    if clean == "bucket" {
        return ("buckets".into(), "bucket".into());
    }
    let spaced = clean.replace('_', " ");
    (spaced.clone(), spaced)
}

pub fn item_matches_target(slot_name: &str, display_name: &str, target_item: &str) -> bool {
    let s_nm = slot_name.strip_prefix("minecraft:").unwrap_or(slot_name).trim().to_ascii_lowercase();
    let d_nm = strip_mc_colors(display_name).trim().to_ascii_lowercase();
    let tgt = target_item.strip_prefix("minecraft:").unwrap_or(target_item).trim().to_ascii_lowercase();
    if tgt.is_empty() || s_nm.is_empty() {
        return false;
    }
    // Strict guard for plain empty bucket — NEVER match lava_bucket / water_bucket / milk_bucket / etc.!
    if tgt == "bucket" {
        return s_nm == "bucket" && !d_nm.contains("lava") && !d_nm.contains("water") && !d_nm.contains("milk");
    }
    if s_nm == tgt {
        return true;
    }
    // Match Bedrock/Java aliases (e.g. `stone_bricks` <-> `stonebrick`, `redstone_wire` <-> `redstone`, etc.)
    let s_norm = crate::features::schematic::normalize_block_id(&s_nm);
    let t_norm = crate::features::schematic::normalize_block_id(&tgt);
    if s_norm == t_norm {
        return true;
    }
    // Check display name exact spaced match (NEVER loose ends_with — avoids `stone` matching `end stone` / `smooth stone`!)
    let tgt_spaced = tgt.replace('_', " ");
    let d_clean = d_nm.trim_start_matches(|c: char| c.is_ascii_digit() || c == 'x' || c == ' ');
    d_nm == tgt_spaced || d_clean == tgt_spaced
}

#[derive(Debug, Clone)]
pub struct AhListing {
    pub slot: usize,
    pub count: i32,
    pub price: i64,
    pub unit_price: f64,
}

pub fn find_cheapest_ah_listings(
    slots: &[GuiSlotView],
    target_item: &str,
    max_price: i64,
    min_stack: i32,
) -> Vec<AhListing> {
    let mut out = Vec::new();
    for s in slots.iter().filter(|x| x.slot < 45 && !x.empty) {
        if !item_matches_target(&s.name, &s.display_name, target_item) {
            continue;
        }
        let cnt = s.count.max(1);
        if cnt < min_stack {
            continue;
        }
        let mut price: Option<i64> = None;
        for line in &s.lore {
            let clean = strip_mc_colors(line).to_ascii_lowercase();
            if (clean.contains("price") || clean.trim_start().starts_with('$')) && !clean.contains("each") {
                if let Some(p) = parse_money_text(line) {
                    if p > 0 {
                        price = Some(p);
                        break;
                    }
                }
            }
        }
        if price.is_none() {
            for line in &s.lore {
                if let Some(p) = parse_money_text(line) {
                    if p > 0 {
                        price = Some(p);
                        break;
                    }
                }
            }
        }
        let Some(p) = price else { continue };
        if max_price > 0 && p > max_price {
            continue;
        }
        out.push(AhListing {
            slot: s.slot,
            count: cnt,
            price: p,
            unit_price: (p as f64) / (cnt as f64),
        });
    }
    out.sort_by(|a, b| {
        a.unit_price
            .partial_cmp(&b.unit_price)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then(a.price.cmp(&b.price))
            .then(b.count.cmp(&a.count))
    });
    out
}

fn container_fingerprint(slots: &[GuiSlotView]) -> String {
    let mut out = String::new();
    for s in slots.iter().filter(|x| !x.empty).take(24) {
        let l0 = s.lore.first().map(|x| x.as_str()).unwrap_or("");
        out.push_str(&format!("{}:{}:{}:{}:{}|", s.slot, s.name, s.count, s.display_name, l0));
    }
    out
}

fn find_next_page_button(slots: &[GuiSlotView]) -> Option<usize> {
    slots
        .iter()
        .find(|s| s.slot >= 45 && !s.empty && strip_mc_colors(&s.display_name).to_ascii_lowercase().contains("next"))
        .or_else(|| slots.iter().find(|s| s.slot == 53 && !s.empty && s.name.contains("arrow")))
        .map(|s| s.slot)
}

fn find_your_orders_button(slots: &[GuiSlotView]) -> Option<usize> {
    slots
        .iter()
        .find(|s| s.slot >= 45 && !s.empty && strip_mc_colors(&s.display_name).to_ascii_lowercase().contains("your order"))
        .or_else(|| slots.iter().find(|s| s.slot == 51 && !s.empty && s.name.contains("chest")))
        .map(|s| s.slot)
}

fn find_new_order_button(slots: &[GuiSlotView]) -> Option<usize> {
    slots
        .iter()
        .find(|s| s.slot < 45 && !s.empty && strip_mc_colors(&s.display_name).to_ascii_lowercase().contains("new order"))
        .map(|s| s.slot)
}

fn find_existing_order_slot(slots: &[GuiSlotView], target_item: &str) -> Option<(usize, Option<(i32, i32)>)> {
    for s in slots.iter().filter(|x| x.slot < 45 && !x.empty) {
        let low_d = strip_mc_colors(&s.display_name).to_ascii_lowercase();
        if low_d.contains("new order") {
            continue;
        }
        if item_matches_target(&s.name, &s.display_name, target_item) {
            return Some((s.slot, parse_delivered_lore(&s.lore)));
        }
    }
    None
}

fn find_new_order_item_btn(slots: &[GuiSlotView]) -> Option<usize> {
    if slots.len() > 27 {
        return None;
    }
    slots
        .iter()
        .find(|s| !s.empty && strip_mc_colors(&s.display_name).trim().eq_ignore_ascii_case("item"))
        .or_else(|| slots.iter().find(|s| s.slot == 12 && !s.empty))
        .map(|s| s.slot)
}

fn find_search_button(slots: &[GuiSlotView]) -> Option<usize> {
    slots
        .iter()
        .find(|s| {
            s.slot >= 45
                && !s.empty
                && (strip_mc_colors(&s.display_name).to_ascii_lowercase().contains("search")
                    || s.name.contains("oak_sign")
                    || s.name.contains("sign"))
        })
        .map(|s| s.slot)
}

fn find_search_result_slot(slots: &[GuiSlotView], target_item: &str) -> Option<usize> {
    slots
        .iter()
        .find(|s| s.slot < 45 && !s.empty && item_matches_target(&s.name, &s.display_name, target_item))
        .map(|s| s.slot)
}

fn find_amount_button(slots: &[GuiSlotView]) -> Option<usize> {
    if slots.len() > 27 {
        return None;
    }
    slots
        .iter()
        .find(|s| !s.empty && strip_mc_colors(&s.display_name).to_ascii_lowercase().contains("amount"))
        .or_else(|| slots.iter().find(|s| s.slot == 13 && !s.empty))
        .map(|s| s.slot)
}

fn find_price_button(slots: &[GuiSlotView]) -> Option<usize> {
    if slots.len() > 27 {
        return None;
    }
    slots
        .iter()
        .find(|s| !s.empty && strip_mc_colors(&s.display_name).to_ascii_lowercase().contains("price"))
        .or_else(|| slots.iter().find(|s| s.slot == 14 && !s.empty))
        .map(|s| s.slot)
}

fn find_order_confirm_button(slots: &[GuiSlotView]) -> Option<usize> {
    if slots.len() > 27 {
        return None;
    }
    slots
        .iter()
        .find(|s| !s.empty && strip_mc_colors(&s.display_name).to_ascii_lowercase().contains("confirm"))
        .or_else(|| slots.iter().find(|s| !s.empty && s.name.contains("lime_stained_glass_pane")))
        .or_else(|| slots.iter().find(|s| s.slot == 16 && !s.empty))
        .map(|s| s.slot)
}

fn find_confirm_button(slots: &[GuiSlotView]) -> Option<usize> {
    slots
        .iter()
        .find(|s| {
            !s.empty && {
                let d = strip_mc_colors(&s.display_name).to_ascii_lowercase();
                d.contains("confirm") || d.contains("buy") || d.contains("purchase")
            }
        })
        .or_else(|| slots.iter().find(|s| !s.empty && s.name.contains("lime_stained_glass_pane")))
        .map(|s| s.slot)
}

fn find_collect_button(slots: &[GuiSlotView]) -> Option<usize> {
    slots
        .iter()
        .find(|s| {
            !s.empty && {
                let d = strip_mc_colors(&s.display_name).to_ascii_lowercase();
                d.contains("collect") || d.contains("claim") || d.contains("drop")
            }
        })
        .or_else(|| slots.iter().find(|s| s.slot == 14 && !s.empty && !s.name.contains("red_stained_glass_pane")))
        .or_else(|| slots.iter().find(|s| !s.empty && (s.name == "chest" || s.name == "hopper")))
        .map(|s| s.slot)
}

fn find_ah_sort_button(slots: &[GuiSlotView]) -> Option<&GuiSlotView> {
    slots.iter().find(|s| {
        s.slot >= 45
            && !s.empty
            && s.lore
                .iter()
                .any(|l| strip_mc_colors(l).to_ascii_lowercase().contains("lowest price"))
    })
}

fn is_lowest_price_active(lore: &[String]) -> bool {
    lore.iter().any(|l| {
        let low = strip_mc_colors(l).to_ascii_lowercase();
        if !low.contains("lowest price") {
            return false;
        }
        // On DonutSMP, ALL filter options carry the `▪` bullet:
        //   inactive = `§r§8▪ Lowest Price` (dark gray §8 or gray §7)
        //   active   = `§r§f▪ Lowest Price` (bright white §f, green §a, aqua §b, yellow §e, or ✔/»)
        let raw_low = l.to_ascii_lowercase();
        let is_dim = raw_low.contains("§8") || raw_low.contains("§7");
        !is_dim
            && (raw_low.contains("§f")
                || raw_low.contains("§a")
                || raw_low.contains("§b")
                || raw_low.contains("§e")
                || raw_low.contains("§d")
                || l.contains('»')
                || l.contains('✔'))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_donut_money_and_order_lore() {
        assert_eq!(parse_money_text("§a$ 5K each"), Some(5000));
        assert_eq!(parse_money_text("Price: $12,450"), Some(12450));
        assert_eq!(parse_money_text("$1.5M"), Some(1_500_000));
        assert_eq!(parse_order_each_price(&["§7Price: §a$ 2.5K each".into()]), Some(2500));
        assert_eq!(parse_delivered_lore(&["§a16/64 Delivered".into()]), Some((16, 64)));
    }

    #[test]
    fn computes_tax_safe_order_amount() {
        // $100,000 balance, $2,500/ea, 2% tax => $2,550 effective => floor(99999 / 2550) = 39
        assert_eq!(calculate_order_amount(100_000, 2_500, 0, 0, 0, DONUT_ORDER_TAX_RATE), 39);
        // Capped by desired_amount for Auto-Builder
        assert_eq!(calculate_order_amount(100_000, 2_500, 0, 12, 0, DONUT_ORDER_TAX_RATE), 12);
    }

    #[test]
    fn bucket_matcher_rejects_lava_and_water_buckets() {
        assert!(item_matches_target("bucket", "Bucket", "bucket"));
        assert!(!item_matches_target("lava_bucket", "Lava Bucket", "bucket"));
        assert!(!item_matches_target("water_bucket", "Water Bucket", "bucket"));
    }

    #[test]
    fn finds_cheapest_ah_listing_by_unit_price() {
        let slots = vec![
            GuiSlotView {
                slot: 0, empty: false, name: "dirt".into(), display_name: "Dirt".into(), count: 16,
                lore: vec!["Price: $10,000".into()],
            },
            GuiSlotView {
                slot: 1, empty: false, name: "dirt".into(), display_name: "Dirt".into(), count: 64,
                lore: vec!["Price: $24,000".into()],
            },
        ];
        let best = find_cheapest_ah_listings(&slots, "dirt", 50_000, 1);
        assert_eq!(best.len(), 2);
        assert_eq!(best[0].slot, 1);
        assert_eq!(best[0].count, 64);
    }

    #[test]
    fn autoorder_waits_for_container_sync_and_sign_text_and_clicks_gui_via_cursor() {
        let mut eng = AutoOrderEngine::new();
        let job = OrderJobConfig {
            item_id: "bucket".into(),
            market_query: "buckets".into(),
            sign_search_query: "bucket".into(),
            desired_amount: 16,
            min_order_amount: 1,
            max_order_amount: 64,
            markup_pct: 5.0,
            price_offset: 0,
            max_price_per_item: 5000,
            fallback_unit_price: 2000,
            reserve_balance: 0,
            collect_half_inventory: false,
            max_ah_listing_price: 0,
            preferred_ah_stack: 16,
            try_ah_first: false,
            ah_only: false,
        };
        eng.start_job(OrderOwner::AutoLavaBucket, job, 1000, 0);
        // Advance straight into OrderWaitSearchSign to test sign_has_text gating
        eng.phase = OrderPhase::OrderWaitSearchSign;
        eng.phase_since_ms = 2000;
        eng.next_act_ms = 2000;
        let inv = AutoOrderInvSummary { target_count: 0, target_slots: 0, free_slots: 10, reserve_extra_slots: 0 };

        // Sign opened BEFORE BLOCK_ENTITY_DATA arrived (sign_has_text = false) -> MUST wait (Idle)!
        let act1 = eng.tick(2100, false, false, &[], true, false, &inv, true);
        assert!(matches!(act1, AutoOrderAction::Idle), "must wait for sign text before submitting");

        // Once BLOCK_ENTITY_DATA populates sign text (sign_has_text = true) -> submits immediately!
        let act2 = eng.tick(2150, false, false, &[], true, true, &inv, true);
        assert!(matches!(act2, AutoOrderAction::SubmitSign(ref s) if s == "bucket"));

        // GUI menu clicks wait for container_synced == true and emit ClickGuiButton (cursor=59)!
        eng.phase = OrderPhase::OrderWaitAfterPickItem;
        eng.phase_since_ms = 3000;
        eng.next_act_ms = 3000;
        eng.prev_fp.clear();
        let slots = vec![GuiSlotView {
            slot: 13, empty: false, name: "paper".into(), display_name: "§eAmount".into(), count: 1, lore: vec![],
        }];
        let unsynced = eng.tick(3100, true, false, &slots, false, false, &inv, true);
        assert!(matches!(unsynced, AutoOrderAction::Idle), "must not click unsynced container");
        let synced = eng.tick(3150, true, true, &slots, false, false, &inv, true);
        assert!(matches!(synced, AutoOrderAction::ClickGuiButton(13)), "GUI buttons must use ClickGuiButton");
    }

    #[test]
    fn donutsmp_filter_trillion_exact_item_and_delivery_parser() {
        // 1) DonutSMP Filter #47 active white (§f) vs inactive gray (§8)
        let inactive_lore = vec![
            "§7Click to change".into(),
            "".into(),
            "§r§8▪ Lowest Price".into(),
            "§r§f▪ Highest Price".into(),
            "§r§8▪ Recently Listed".into(),
        ];
        let active_lore = vec![
            "§7Click to change".into(),
            "".into(),
            "§r§f▪ Lowest Price".into(),
            "§r§8▪ Highest Price".into(),
            "§r§8▪ Recently Listed".into(),
        ];
        assert!(!is_lowest_price_active(&inactive_lore));
        assert!(is_lowest_price_active(&active_lore));

        // 2) Trillion prices on DonutSMP /ah ("$ 1T") must NOT parse as $1!
        assert_eq!(parse_money_text("§r§2$§f 1T"), Some(1_000_000_000_000));
        assert_eq!(parse_money_text("§r§2$§f 9.3K"), Some(9_300));

        // 3) Exact item matcher rejects substring traps (stone != end_stone / smooth_stone / cobblestone)
        assert!(item_matches_target("stone", "Stone", "stone"));
        assert!(!item_matches_target("end_stone", "End Stone", "stone"));
        assert!(!item_matches_target("smooth_stone", "Smooth Stone", "stone"));
        assert!(!item_matches_target("cobblestone", "Cobblestone", "stone"));

        // 4) Delivery chat parser ignores digits inside player usernames!
        let mut eng = AutoOrderEngine::new();
        eng.on_chat("silbro400 delivered you 5 Buckets", 1000);
        assert_eq!(eng.delivered_count, 5);
        eng.on_chat("DyThien1303 delivered you 2 Cobblestone", 2000);
        assert_eq!(eng.delivered_count, 7);
    }
}
