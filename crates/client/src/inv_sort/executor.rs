//! The executor (EXT-SORT-3; design 8.3 to 8.6): sends the clicks of a plan, follows the server's confirmations and re-plans when the
//! server disagrees. It owns no connection: it works on the [`SandboxPlayer`] (`click_open_menu` / `click_player_menu` apply a click locally
//! with the ported menu and queue the packet 102 with the window's counter, so the prediction, the id and the local state are the vanilla
//! client's), and it observes what comes back (`observe_*`, called by `SandboxPlayer::slot_content` / `net_items` / `net_confirm` / ...).
//!
//! ```text
//! Idle --request--> Running --no step left & nothing in flight--> Idle
//!                     |  106 refused                        -> Resync
//!                     |  103 / 104 of the window, or the live state differs from the plan's -> Draining
//!                     |  window closed or changed           -> Idle (nothing to undo)
//! Draining: send nothing; when nothing is in flight, send the resync click -> Resync
//! Resync:   send nothing; wait for the 104 of the window (the cursor's 103 follows it) -> plan again (at most 2 times)
//! give up (plans used up, or no confirmation for 100 ticks): the cursor is put down (8.5) -> Idle
//! ```
//!
//! A vanilla server suppresses the echoes of the clicker's own clicks (`useItemCooldown`), so a 103 or 104 of the window during a sort is
//! always somebody else's change (a hopper, another player). X clicks (mode 2) are never refused, so after a foreign change the client's
//! idea of the window may be wrong without any refusal: the resync click (slot -1, a stack the server cannot agree with) makes the server
//! refuse and send its whole window and the cursor before the executor plans again.

use super::trigger::{self, same_option};
use crate::player::{NetOut, SandboxPlayer};
use mc_core::inv_sort::{assist, plan, DepositMode, Order, PlanOpts, Step};
use mc_net::sort_channel as chan;
use mc_core::item::ItemStack;
use std::collections::VecDeque;

/// Ticks without any answer after which a sort gives up.
pub const GIVE_UP_TICKS: u64 = 100;
/// Ticks an Apply may wait for its answer before the clicks take over.
const APPLY_TIMEOUT: u64 = 40;
/// How many times a sort is planned again after the first plan.
pub const MAX_REPLANS: u8 = 2;
/// Ticks the executor waits for the cursor's 103 after the window's 104.
const CURSOR_WAIT: u64 = 3;

/// How fast the clicks go out (`inv_sort_speed`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Speed {
    /// 16 clicks a tick, 32 in flight.
    #[default]
    Fast,
    /// 4 clicks a tick, 8 in flight (80 clicks a second).
    Normal,
    /// One click every second tick, one in flight (stop and wait; for servers that limit clicks).
    Slow,
}

impl Speed {
    pub fn parse(v: &str) -> Option<Speed> {
        match v {
            "fast" => Some(Speed::Fast),
            "normal" => Some(Speed::Normal),
            "slow" => Some(Speed::Slow),
            _ => None,
        }
    }

    /// `(clicks per tick, clicks in flight, ticks between sends)`.
    pub fn limits(self) -> (usize, usize, u64) {
        match self {
            Speed::Fast => (16, 32, 1),
            Speed::Normal => (4, 8, 1),
            Speed::Slow => (1, 1, 2),
        }
    }
}

/// Which part of the window is sorted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    /// The container's own slots.
    Container,
    /// The player's main inventory (of the open window, or of window 0).
    Player,
    /// The Deposit bind (EXT-SORT-9): the player's items that are not in a kept slot go into the open container (the stacks the container already
    /// holds an item or group of, or all of them), and the container and the stacks that took part are laid out for it.
    Deposit(DepositMode),
    /// Quick Stack (EXT-SORT-7, Shift + the sort key over the container): the main-inventory stacks whose item the container already holds move
    /// into it, and the container is laid out afresh.
    QuickStack,
    /// Restock (EXT-SORT-7, Shift + the sort key over the player's part): the ruled hotbar slots that are empty or not full take stacks from the
    /// container (the layout of the sorter's `layout`).
    Restock,
}

/// A sort asked for.
#[derive(Clone, Debug)]
pub struct Request {
    pub part: Part,
    /// The chest layout (also the main inventory's, until the player layouts of EXT-SORT-5).
    pub order: Order,
    pub speed: Speed,
    /// The window slots to sort, rows of nine in the order of the layout; `None`: the part's own section (`trigger::container_section` /
    /// `player_section`). A section with the hotbar in it makes the plan use hotbar swaps (the layouts of EXT-SORT-5, the tests).
    pub section: Option<Vec<usize>>,
    /// `kept[i]` for the Deposit bind: the layout's slots that never move (0..9 the hotbar, 9..36 the main inventory; empty: none).
    pub kept: Vec<bool>,
    /// The layout remembered for the open container (EXT-SORT-7, design 6.3): `remembered[i]` is the `(id, meta)` slot `i` of the container should
    /// hold. Read from the file at the key press; `None`: the container is laid out with `order` alone.
    pub remembered: Option<Vec<Option<(i32, i32)>>>,
}

impl Request {
    /// A request for `part` with nothing else asked.
    pub fn new(part: Part, order: Order, speed: Speed) -> Request {
        Request { part, order, speed, section: None, kept: Vec::new(), remembered: None }
    }
}

/// What the connection told the executor since its last tick.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Obs {
    /// 106: the server processed click `id` of `window` and accepted or refused it.
    Confirm { window: i32, id: i16, accepted: bool },
    /// 103: `window` -1 is the cursor.
    Slot { window: i32, slot: i32 },
    /// 104: every slot of the window.
    Items { window: i32 },
    /// 101: the server closed the window.
    Closed,
    /// 100: the server opened another window.
    Opened,
    /// `MCRS|Sort` Done (EXT-SORT-8): the Apply `txn` was carried out (its slot packets came before).
    SortDone { txn: u16 },
    /// `MCRS|Sort` Refused: the Apply `txn` changed nothing (`reason` is `assist::Reason`'s byte).
    SortRefused { txn: u16, reason: u8 },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
enum State {
    #[default]
    Idle,
    Running,
    Draining,
    Resync,
    /// An Apply (`MCRS|Sort`) is out: nothing is sent until Done or Refused (EXT-SORT-8).
    Applying,
}

#[derive(Clone, Copy, Debug)]
struct InFlight {
    id: i16,
    action: i32,
}

#[derive(Debug)]
struct Run {
    req: Request,
    window: i32,
    section: Vec<usize>,
    target: Vec<Option<ItemStack>>,
    steps: VecDeque<Step>,
    in_flight: VecDeque<InFlight>,
    replans: u8,
    /// A foreign change (103 / 104 nobody asked for) was seen since the last plan.
    foreign: bool,
    /// Clicks were in flight when the executor began to drain.
    flight_at_drain: bool,
    resync_id: Option<i16>,
    items_seen: bool,
    cursor_seen: bool,
    items_tick: u64,
    /// The tick of the last answer (or state change): the give-up clock.
    last_progress: u64,
    /// The slot the current chain emptied (the cursor holds its stack): where the rescue puts it back.
    chain_origin: Option<usize>,
    sent: usize,
    last_send: u64,
    /// The Apply in flight: its transaction number and the tick it went out.
    apply: Option<(u16, u64)>,
}

/// The executor state of one player (`SandboxPlayer::sort`).
#[derive(Debug, Default)]
pub struct Sorter {
    state: State,
    run: Option<Run>,
    pending: Option<Request>,
    obs: Vec<Obs>,
    tick: u64,
    /// A refusal that no foreign change explains was seen on this connection: the clicks go out Slow from now on.
    slow: bool,
    /// The tick and window of the refusal that just switched `slow` on: a 103 of a slot of that window within [`SUSPECT_TICKS`] ticks takes it back
    /// (the original server runs the players' window listeners before the hoppers, so a click is refused against a hopper's change first and the
    /// change is announced by its 103 only in the next tick: the refusal was a foreign change after all).
    suspect: Option<(u64, i32)>,
    /// The server refused a double-click collect (mode 6): plans do without it.
    no_collect: bool,
    /// The lines the executor wrote (state changes), newest last; tests read them.
    pub log: Vec<String>,
    /// Sorts finished and clicks sent in all of them (statistics for the tests).
    pub done: u32,
    /// The player layout (the editor's, `store::active_layout`) the player part of a sort follows; `None` or one with no rule: the main inventory is
    /// laid out like a chest and the hotbar stays (`trigger::player_target`).
    pub layout: Option<mc_core::inv_sort::Layout>,
    /// The server said `Hello` on `MCRS|Sort`: a sort goes out as one Apply (EXT-SORT-8), the clicks only when it is refused.
    assist: bool,
    /// An Apply was refused as not allowed or not conserving: the server and this client disagree about the layout rules, so the clicks are used for
    /// the rest of the connection.
    assist_off: bool,
    /// The number of the last Apply.
    txn: u16,
}

/// The plan's target as the live checks (`tools/scripts/check_sorting.py`) read it: every slot of the section as `slot=id*count@damage` (`slot=-`: empty), the
/// way `remote_dump` writes the window (EXT-SORT-4).
fn target_text(window: i32, section: &[usize], target: &[Option<ItemStack>]) -> String {
    let stacks: Vec<String> =
        section.iter().zip(target).map(|(&s, t)| t.as_ref().filter(|t| t.size > 0).map_or(format!("{s}=-"), |t| format!("{s}={}*{}@{}", t.id, t.size, t.metadata))).collect();
    format!("target w{window}: {}", stacks.join(" "))
}

/// How long after an unexplained refusal a slot change of the same window still explains it (the 103 of a hopper's change follows the refusal by one
/// server tick; the transport delays both alike).
const SUSPECT_TICKS: u64 = 5;

impl Sorter {
    /// A sort is running or asked for: the screens hold the player's own clicks meanwhile.
    pub fn busy(&self) -> bool {
        self.state != State::Idle || self.pending.is_some()
    }

    /// Asks for a sort; it starts at the next tick. Ignored while one runs.
    pub fn request(&mut self, req: Request) {
        if !self.busy() {
            self.pending = Some(req);
        }
    }

    /// The part of the sort that is asked for and has not started (tests).
    #[cfg(test)]
    pub fn pending_part(&self) -> Option<Part> {
        self.pending.as_ref().map(|r| r.part)
    }

    /// A refusal without a foreign change made the clicks Slow on this connection.
    #[cfg(test)]
    pub fn is_slow(&self) -> bool {
        self.slow
    }

    /// The speed the clicks really go at: Slow after an unexplained refusal.
    pub fn effective_speed(&self, asked: Speed) -> Speed {
        if self.slow {
            Speed::Slow
        } else {
            asked
        }
    }

    /// The server's `Hello` on `MCRS|Sort`: bit 0 says the player's own section may be sorted by an Apply.
    pub fn set_assist(&mut self, flags: u8) {
        self.assist = flags & chan::FLAG_PLAYER != 0;
    }

    /// Whether sorts go out as an Apply (tests).
    #[cfg(test)]
    pub fn assist_on(&self) -> bool {
        self.assist && !self.assist_off
    }

    /// The connection starts over (a new login).
    pub fn reset_connection(&mut self) {
        *self = Sorter::default();
    }

    fn note(&mut self, msg: String) {
        eprintln!("[sort] {msg}");
        if self.log.len() >= 400 {
            self.log.remove(0);
        }
        self.log.push(msg);
    }

    // ---- what the connection reports ----

    pub fn observe(&mut self, o: Obs) {
        if self.state != State::Idle {
            self.obs.push(o);
        } else {
            self.explain_refusal(o);
        }
    }

    /// A slot change of the window soon after an unexplained refusal was a foreign change announced late: the connection is not Slow after all.
    /// (Called in the order the packets came: with the refusal's own observation applied first.)
    fn explain_refusal(&mut self, o: Obs) {
        let (Some((since, window)), Obs::Slot { window: w, slot }) = (self.suspect, o) else { return };
        if self.tick.saturating_sub(since) > SUSPECT_TICKS {
            self.suspect = None;
        } else if w == window && slot >= 0 {
            self.suspect = None;
            self.slow = false;
            self.note("the refusal was a foreign change after all (its 103 came after the 106): not Slow".into());
        }
    }

    // ---- the tick ----

    /// One client tick, before the clicks of the tick are sent to the server.
    pub fn tick(&mut self, p: &mut SandboxPlayer) {
        self.tick += 1;
        let obs = std::mem::take(&mut self.obs);
        for o in obs {
            self.apply(p, o);
        }
        if self.state == State::Idle {
            if let Some(req) = self.pending.take() {
                self.begin(p, req);
                // (the first clicks go out in the tick that planned them)
                if self.state == State::Running {
                    self.run_clicks(p);
                }
            }
            return;
        }
        if !self.window_ok(p) {
            self.note("the window changed: the sort ends".into());
            self.end();
            return;
        }
        let now = self.tick;
        match self.state {
            State::Running => self.run_clicks(p),
            State::Draining => {
                if self.run.as_ref().is_some_and(|r| r.in_flight.is_empty()) {
                    self.drained(p);
                }
            }
            State::Applying => {
                let late = self.run.as_ref().and_then(|r| r.apply).is_some_and(|(_, at)| now - at >= APPLY_TIMEOUT);
                if late {
                    self.note("no answer to the Apply: the clicks sort it".into());
                    self.fall_back(p);
                }
            }
            State::Resync => {
                let ready = self.run.as_ref().is_some_and(|r| r.items_seen && (r.cursor_seen || now - r.items_tick >= CURSOR_WAIT));
                if ready {
                    self.replan(p);
                }
            }
            State::Idle => {}
        }
        if let Some(r) = self.run.as_ref() {
            if self.state != State::Idle && now - r.last_progress > GIVE_UP_TICKS && (!r.in_flight.is_empty() || self.state != State::Running) {
                self.give_up(p, "no answer from the server");
            }
        }
    }

    /// The window the run began in is still the open one.
    fn window_ok(&self, p: &SandboxPlayer) -> bool {
        let Some(r) = self.run.as_ref() else { return false };
        if p.open.as_ref().is_some_and(|o| o.closing || o.invalid) {
            return false;
        }
        trigger::window_of(p) == r.window
    }

    fn end(&mut self) {
        self.state = State::Idle;
        self.run = None;
        self.obs.clear();
    }

    // ---- planning ----

    fn begin(&mut self, p: &mut SandboxPlayer, req: Request) {
        self.begin_with(p, req, true);
    }

    fn begin_with(&mut self, p: &mut SandboxPlayer, req: Request, allow_apply: bool) {
        if !p.net {
            return;
        }
        let goal = match trigger::goal_with(p, &req, self.layout.as_ref()) {
            Ok(g) => g,
            Err(e) => {
                self.note(format!("nothing to sort: {e}"));
                return;
            }
        };
        if p.creative && goal.window == 0 {
            self.note(target_text(goal.window, &goal.section, &goal.target));
            match trigger::creative_apply(p, &goal) {
                Some(n) => {
                    self.done += 1;
                    self.note(format!("creative sort: {n} slot packets"));
                }
                None => self.note("creative sort: the cursor holds a stack".into()),
            }
            return;
        }
        if allow_apply && self.assist && !self.assist_off && self.try_apply(p, &req, &goal) {
            return;
        }
        let steps = match self.make_plan(p, &goal) {
            Some(s) => s,
            None => return,
        };
        let now = self.tick;
        self.note(format!("window {} {:?}: {} clicks", goal.window, req.part, steps.len()));
        self.note(target_text(goal.window, &goal.section, &goal.target));
        if steps.is_empty() {
            return;
        }
        self.run = Some(Run {
            req,
            window: goal.window,
            section: goal.section,
            target: goal.target,
            steps,
            in_flight: VecDeque::new(),
            replans: 0,
            foreign: false,
            flight_at_drain: false,
            resync_id: None,
            items_seen: false,
            cursor_seen: false,
            items_tick: 0,
            last_progress: now,
            chain_origin: None,
            sent: 0,
            last_send: 0,
            apply: None,
        });
        self.state = State::Running;
    }

    /// The one-step path (EXT-SORT-8): the goal goes to the server as one Apply. `false`: not applicable (the cursor holds a stack, the stacks are
    /// not a conserving rearrangement, nothing to change), the clicks plan it.
    fn try_apply(&mut self, p: &mut SandboxPlayer, req: &Request, goal: &trigger::Goal) -> bool {
        let n = goal.section.len();
        if p.inv.cursor.as_ref().is_some_and(|c| c.size > 0) || n > assist::MAX_SLOTS || goal.section.iter().any(|&s| s > 254) {
            return false;
        }
        let Ok(window) = i8::try_from(goal.window) else { return false };
        let before: Vec<Option<ItemStack>> = goal.section.iter().map(|&s| live_slot(p, goal.window, s)).collect();
        if before.iter().zip(&goal.target).all(|(b, t)| same_option(b.as_ref(), t.as_ref())) {
            return false;
        }
        let Some(entries) = assist::entries_for(&before, &goal.target) else { return false };
        let slots: Vec<u8> = goal.section.iter().map(|&s| s as u8).collect();
        let txn = self.txn.wrapping_add(1);
        let msg = chan::Apply { txn, window, before: assist::section_hash(&slots, &before), slots, entries };
        let Some(data) = chan::encode_apply(&msg) else { return false };
        self.txn = txn;
        p.net_out.push(NetOut::Payload { channel: chan::CHANNEL, data });
        let now = self.tick;
        self.note(format!("window {} {:?}: Apply {txn} over {n} slots", goal.window, req.part));
        self.note(target_text(goal.window, &goal.section, &goal.target));
        self.run = Some(Run {
            req: req.clone(),
            window: goal.window,
            section: goal.section.clone(),
            target: goal.target.clone(),
            steps: VecDeque::new(),
            in_flight: VecDeque::new(),
            replans: 0,
            foreign: false,
            flight_at_drain: false,
            resync_id: None,
            items_seen: false,
            cursor_seen: false,
            items_tick: 0,
            last_progress: now,
            chain_origin: None,
            sent: 0,
            last_send: 0,
            apply: Some((txn, now)),
        });
        self.state = State::Applying;
        true
    }

    /// The Apply came to nothing (refused or unanswered): the same request goes out as clicks, planned from what the window holds now.
    fn fall_back(&mut self, p: &mut SandboxPlayer) {
        let Some(req) = self.run.as_ref().map(|r| r.req.clone()) else { return };
        self.end();
        self.begin_with(p, req, false);
    }

    fn make_plan(&mut self, p: &SandboxPlayer, goal: &trigger::Goal) -> Option<VecDeque<Step>> {
        let menu = trigger::menu_of(p);
        let opts = PlanOpts { use_collect: !self.no_collect, ..PlanOpts::default() };
        match plan(&p.inv, menu, &goal.section, &goal.target, &opts) {
            Ok(pl) => Some(pl.steps.into()),
            Err(e) => {
                self.note(format!("no plan: {e}"));
                None
            }
        }
    }

    /// Plans again from the state the server just told (after a refusal or a foreign change).
    fn replan(&mut self, p: &mut SandboxPlayer) {
        let Some(mut run) = self.run.take() else { return };
        if run.replans >= MAX_REPLANS {
            self.run = Some(run);
            self.give_up(p, "the plans are used up");
            return;
        }
        let req = run.req.clone();
        let goal = match trigger::goal_with(p, &req, self.layout.as_ref()) {
            Ok(g) => g,
            Err(e) => {
                self.run = Some(run);
                self.give_up(p, &format!("no goal: {e}"));
                return;
            }
        };
        let Some(steps) = self.make_plan(p, &goal) else {
            self.run = Some(run);
            self.give_up(p, "no plan");
            return;
        };
        run.replans += 1;
        self.note(format!("plan {}: {} clicks", run.replans + 1, steps.len()));
        self.note(target_text(goal.window, &goal.section, &goal.target));
        run.section = goal.section;
        run.target = goal.target;
        run.steps = steps;
        run.in_flight.clear();
        run.foreign = false;
        run.flight_at_drain = false;
        run.resync_id = None;
        run.items_seen = false;
        run.cursor_seen = false;
        run.last_progress = self.tick;
        run.chain_origin = None;
        let empty = run.steps.is_empty();
        self.run = Some(run);
        if empty {
            self.finish(p);
        } else {
            self.state = State::Running;
        }
    }

    // ---- sending ----

    fn run_clicks(&mut self, p: &mut SandboxPlayer) {
        let now = self.tick;
        let Some(mut run) = self.run.take() else { return };
        let (per_tick, max_flight, every) = self.effective_speed(run.req.speed).limits();
        if run.last_send != 0 && now - run.last_send < every {
            self.run = Some(run);
            return;
        }
        let (mut sent_now, mut failed, mut mismatch) = (0, false, false);
        while sent_now < per_tick && run.in_flight.len() < max_flight {
            let Some(step) = run.steps.front().cloned() else { break };
            if !live_matches(p, run.window, &step) {
                run.flight_at_drain = !run.in_flight.is_empty();
                mismatch = true;
                break;
            }
            match send_step(p, &mut run, &step) {
                Some(id) => {
                    run.steps.pop_front();
                    run.in_flight.push_back(InFlight { id, action: step.action });
                    run.sent += 1;
                    run.last_send = now;
                    sent_now += 1;
                }
                None => {
                    failed = true;
                    break;
                }
            }
        }
        let finished = run.steps.is_empty() && run.in_flight.is_empty();
        self.run = Some(run);
        if failed {
            self.give_up(p, "a click could not be made");
        } else if mismatch {
            self.note("the window is not what the plan expects: draining".into());
            self.state = State::Draining;
        } else if finished {
            self.finish(p);
        }
    }

    /// Nothing in flight any more after a foreign change: the client's state may be wrong without a refusal, so the server is made to send
    /// its own (or, when nothing was in flight at the change, the client already has it).
    fn drained(&mut self, p: &mut SandboxPlayer) {
        let Some(flight) = self.run.as_ref().map(|r| r.flight_at_drain) else { return };
        if !flight {
            self.replan(p);
            return;
        }
        let id = p.script_resync();
        let tick = self.tick;
        if let Some(run) = self.run.as_mut() {
            run.resync_id = Some(id);
            run.last_progress = tick;
            run.in_flight.push_back(InFlight { id, action: 0 });
        }
        self.note(format!("resync click {id}"));
        self.state = State::Resync;
    }

    /// The Apply was answered with Done: the layout is checked against the window (the slot packets came first).
    fn finish_applied(&mut self, p: &SandboxPlayer) {
        self.finish(p);
    }

    fn finish(&mut self, p: &SandboxPlayer) {
        let ok = self.run.as_ref().is_some_and(|r| r.section.iter().zip(&r.target).all(|(&s, t)| same_option(live_slot(p, r.window, s).as_ref(), t.as_ref())));
        let (sent, replans) = self.run.as_ref().map_or((0, 0), |r| (r.sent, r.replans));
        self.note(format!("done: {sent} clicks sent, {replans} re-plans, layout {}", if ok { "reached" } else { "NOT reached" }));
        self.done += 1;
        self.end();
    }

    // ---- what came back ----

    fn apply(&mut self, p: &mut SandboxPlayer, o: Obs) {
        let tick = self.tick;
        self.explain_refusal(o);
        let Some((window, part)) = self.run.as_ref().map(|r| (r.window, r.req.part)) else { return };
        let applying = self.state == State::Applying;
        let asked = self.run.as_ref().and_then(|r| r.apply).map(|(t, _)| t);
        match o {
            Obs::SortDone { txn } if applying && asked == Some(txn) => {
                self.note(format!("Apply {txn} done"));
                self.finish_applied(p);
            }
            Obs::SortRefused { txn, reason } if applying && asked == Some(txn) => {
                self.note(format!("Apply {txn} refused (reason {reason}): the clicks sort it"));
                if matches!(assist::Reason::from_byte(reason), Some(assist::Reason::NotAllowed | assist::Reason::NotConserved)) {
                    self.assist_off = true;
                }
                self.fall_back(p);
            }
            // (an answer to an Apply that is not the one in flight, or none is: stale, ignored)
            Obs::SortDone { .. } | Obs::SortRefused { .. } => {}
            // (the slot packets of the Apply's own result, and nobody else's change is told apart from it: the layout is checked at Done)
            Obs::Confirm { .. } | Obs::Slot { .. } | Obs::Items { .. } if applying => {}
            Obs::Closed | Obs::Opened => {
                self.note("the server closed or replaced the window: the sort ends".into());
                self.end();
            }
            Obs::Confirm { window: w, id, accepted } => {
                if w != window {
                    return;
                }
                let Some(run) = self.run.as_mut() else { return };
                if accepted {
                    if let Some(i) = run.in_flight.iter().position(|f| f.id == id) {
                        run.in_flight.drain(..=i);
                        run.last_progress = tick;
                    }
                    return;
                }
                // a refusal: every click sent after it was dropped by the server (it is unsynced until the client's answer, which the
                // connection sends at once); the 104 and the cursor 103 follow
                let own = run.resync_id == Some(id);
                let refused = run.in_flight.iter().find(|f| f.id == id).copied();
                let foreign = run.foreign;
                run.in_flight.clear();
                run.last_progress = tick;
                run.items_seen = false;
                run.cursor_seen = false;
                if !own {
                    if foreign {
                        self.note(format!("click {id} refused after a foreign change"));
                    } else {
                        if !self.slow {
                            self.suspect = Some((tick, window));
                        }
                        self.slow = true;
                        self.note(format!("click {id} refused with no foreign change: Slow from now on"));
                    }
                    if refused.is_some_and(|f| f.action == 6) {
                        self.no_collect = true;
                    }
                }
                self.state = State::Resync;
            }
            Obs::Slot { window: w, slot } => {
                let resync = self.state == State::Resync;
                if w == -1 {
                    if resync {
                        if let Some(run) = self.run.as_mut() {
                            run.cursor_seen = true;
                        }
                    } else {
                        self.foreign_change();
                    }
                } else if !resync && ((w == window && slot >= 0) || (w == 0 && matches!(part, Part::Player | Part::Deposit(_) | Part::QuickStack | Part::Restock) && window != 0 && (36..45).contains(&slot))) {
                    // (the second case: the server put something into a hotbar slot of the player's own menu, which is the inventory under
                    // the open window)
                    self.foreign_change();
                }
            }
            Obs::Items { window: w } => {
                if w != window {
                    return;
                }
                if self.state == State::Resync {
                    if let Some(run) = self.run.as_mut() {
                        run.items_seen = true;
                        run.items_tick = tick;
                    }
                } else {
                    self.foreign_change();
                }
            }
        }
    }

    /// A 103 / 104 nobody asked for: stop sending, let the clicks in flight be answered.
    fn foreign_change(&mut self) {
        let Some(run) = self.run.as_mut() else { return };
        run.foreign = true;
        if self.state == State::Running {
            run.flight_at_drain = !run.in_flight.is_empty();
            let flight = run.in_flight.len();
            self.note(format!("a foreign change ({flight} clicks in flight): draining"));
            self.state = State::Draining;
        }
    }

    // ---- ending early ----

    /// The screen is closing (Escape or the inventory key): finish the current chain so the cursor is empty before the close packet, then
    /// drop the rest of the plan (design 8.4). The close packet follows our clicks in the player's queue.
    pub fn close_requested(&mut self, p: &mut SandboxPlayer) {
        self.pending = None;
        if self.run.is_none() || self.state == State::Idle {
            self.end();
            return;
        }
        let cursor_full = |p: &SandboxPlayer| p.inv.cursor.as_ref().is_some_and(|c| c.size > 0);
        if self.state == State::Running {
            if let Some(run) = self.run.as_mut() {
                while cursor_full(p) {
                    let Some(step) = run.steps.front().cloned() else { break };
                    if !live_matches(p, run.window, &step) || send_step(p, run, &step).is_none() {
                        break;
                    }
                    run.steps.pop_front();
                }
            }
        }
        if cursor_full(p) {
            self.rescue(p);
        }
        self.note("closed during a sort".into());
        self.end();
    }

    fn give_up(&mut self, p: &mut SandboxPlayer, why: &str) {
        self.note(format!("giving up: {why}"));
        if self.window_ok(p) {
            self.rescue(p);
        }
        self.end();
    }

    /// Puts the cursor stack down with one click (design 8.5): the slot the current chain emptied if it is still empty, else the first empty
    /// slot of the section, else a stack of its kind with room; else it stays on the cursor.
    fn rescue(&mut self, p: &mut SandboxPlayer) {
        let Some(run) = self.run.as_ref() else { return };
        let Some(cur) = p.inv.cursor.clone().filter(|c| c.size > 0) else { return };
        let window = run.window;
        let empty = |s: usize| live_slot(p, window, s).is_none();
        let kind = mc_core::inv_sort::Kind::of(&cur);
        let room = |s: usize| live_slot(p, window, s).is_some_and(|x| mc_core::inv_sort::Kind::of(&x) == kind && x.size < mc_core::inv_sort::max_stack(x.id));
        let slot = run
            .chain_origin
            .filter(|&s| empty(s))
            .or_else(|| run.section.iter().copied().find(|&s| empty(s)))
            .or_else(|| run.section.iter().copied().find(|&s| room(s)));
        match slot {
            Some(s) => {
                self.note(format!("rescue: the cursor goes into slot {s}"));
                click(p, window, s, 0, 0);
            }
            None => self.note("rescue: no room, the stack stays on the cursor".into()),
        }
    }
}

/// The stack in window slot `slot` as the client has it.
fn live_slot(p: &SandboxPlayer, window: i32, slot: usize) -> Option<ItemStack> {
    if window == 0 {
        p.menu_slot(slot).cloned()
    } else {
        p.open_slot(slot)
    }
    .filter(|s| s.size > 0)
}

/// The clicked slot and the cursor are what the plan saw before the step.
fn live_matches(p: &SandboxPlayer, window: i32, step: &Step) -> bool {
    same_option(live_slot(p, window, step.slot).as_ref(), step.pre_slot.as_ref()) && same_option(p.inv.cursor.as_ref(), step.pre_cursor.as_ref())
}

/// One click through the player (the local prediction and the packet); the packet's id.
fn click(p: &mut SandboxPlayer, window: i32, slot: usize, click_data: i32, action: i32) -> Option<i16> {
    let before = p.net_out.len();
    if window == 0 {
        p.click_player_menu(slot as i32, click_data, action);
    } else {
        p.click_open_menu(slot as i32, click_data, action);
    }
    match p.net_out.get(before) {
        Some(NetOut::Click { id, window: w, .. }) if *w == window => Some(*id),
        _ => None,
    }
}

fn send_step(p: &mut SandboxPlayer, run: &mut Run, step: &Step) -> Option<i16> {
    // (a pick-up from a stack with an empty cursor starts a chain: the slot is where a rescue puts the stack back)
    if step.action == 0 && step.pre_cursor.is_none() && step.pre_slot.is_some() {
        run.chain_origin = Some(step.slot);
    }
    click(p, run.window, step.slot, step.click_data, step.action)
}
