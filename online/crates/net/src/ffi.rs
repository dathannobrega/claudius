//! The functions of `net.h`.
//!
//! Nothing may unwind into C: a panic is caught and the function answers as if it had nothing to say.

use crate::abi::*;
use crate::client::{Client, Event, Settings, Timing};
use crate::text::to_c;
use claudius_protocol::{Dialect, PanelNumber, SimInput, SocietyRequest, StreamKey, MAX_ARGS, MAX_PANEL_PARTS};
use std::cell::UnsafeCell;
use std::ffi::{c_char, c_int, CStr as RustCStr};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::PathBuf;
use std::ptr;
use std::sync::{Mutex, MutexGuard, PoisonError};

struct Library {
    client: Client,
    /// `data` of the last event.
    data: Vec<u8>,
}

static LIBRARY: Mutex<Option<Library>> = Mutex::new(None);

fn library() -> MutexGuard<'static, Option<Library>> {
    LIBRARY.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Runs with the client, if there is one.
fn with<R>(otherwise: R, action: impl FnOnce(&mut Library) -> R) -> R {
    let result = catch_unwind(AssertUnwindSafe(|| library().as_mut().map(action)));
    result.ok().flatten().unwrap_or(otherwise)
}

/// Memory for a string that C reads. It is never freed, so an old pointer is never dangling.
struct StaticText<const N: usize>(UnsafeCell<[u8; N]>);

/// SAFETY: only used from the main thread, as the contract says.
unsafe impl<const N: usize> Sync for StaticText<N> {}

impl<const N: usize> StaticText<N> {
    const fn new() -> Self {
        StaticText(UnsafeCell::new([0; N]))
    }

    fn set(&self, text: &str) -> *const c_char {
        let new = to_c::<N>(text);
        // SAFETY: the contract has all calls in the main thread, and no reference to the array outlives this function
        unsafe { *self.0.get() = new };
        self.0.get().cast()
    }
}

/// Nothing may unwind into C.
pub(crate) fn catch<R>(otherwise: R, action: impl FnOnce() -> R) -> R {
    catch_unwind(AssertUnwindSafe(action)).unwrap_or(otherwise)
}

/// SAFETY: `text` is NULL or a NUL terminated string.
pub(crate) unsafe fn string(text: *const c_char) -> String {
    if text.is_null() {
        return String::new();
    }
    unsafe { RustCStr::from_ptr(text) }.to_string_lossy().into_owned()
}

/// SAFETY: `out` is NULL or can be written.
unsafe fn write<T>(out: *mut T, value: Option<T>) -> c_int {
    match value {
        Some(value) if !out.is_null() => {
            unsafe { out.write(value) };
            1
        }
        _ => 0,
    }
}

fn count<T>(items: &[T]) -> c_int {
    c_int::try_from(items.len()).unwrap_or(c_int::MAX)
}

fn item<T: Copy>(items: &[T], index: c_int) -> Option<T> {
    items.get(usize::try_from(index).ok()?).copied()
}

fn directory(path: *const c_char) -> Option<PathBuf> {
    if path.is_null() {
        return None;
    }
    // SAFETY: a NUL terminated string, see cn_init()
    let path = unsafe { RustCStr::from_ptr(path) };
    #[cfg(unix)]
    let path = PathBuf::from(<std::ffi::OsStr as std::os::unix::ffi::OsStrExt>::from_bytes(path.to_bytes()));
    #[cfg(not(unix))]
    let path = PathBuf::from(path.to_str().ok()?);
    Some(path)
}

/// # Safety
/// The arguments must be NULL or NUL terminated strings.
#[no_mangle]
pub unsafe extern "C" fn cn_init(data_dir: *const c_char, sim_build_id: *const c_char) -> c_int {
    let result = catch_unwind(AssertUnwindSafe(|| {
        let data_dir = directory(data_dir)?;
        let sim_build = unsafe { string(sim_build_id) };
        let mut library = library();
        // ends the old one first, they share the files
        *library = None;
        let (timing, dialect) = (Timing::default(), Dialect::default());
        let client = Client::new(Settings { data_dir, sim_build, timing, dialect }).ok()?;
        *library = Some(Library { client, data: Vec::new() });
        Some(())
    }));
    c_int::from(matches!(result, Ok(Some(()))))
}

#[no_mangle]
pub extern "C" fn cn_shutdown() {
    let _ = catch_unwind(|| drop(library().take()));
}

/// # Safety
/// The arguments must be NULL or NUL terminated strings.
#[no_mangle]
pub unsafe extern "C" fn cn_connect(address: *const c_char, name: *const c_char) {
    with((), |library| unsafe { library.client.connect(&string(address), &string(name)) });
}

#[no_mangle]
pub extern "C" fn cn_disconnect() {
    with((), |library| library.client.disconnect());
}

#[no_mangle]
pub extern "C" fn cn_confirm_server(accept: c_int) {
    with((), |library| library.client.confirm_server(accept != 0));
}

#[no_mangle]
pub extern "C" fn cn_server_fingerprint() -> CStr {
    static TEXT: StaticText<64> = StaticText::new();
    with(c"".as_ptr(), |library| TEXT.set(library.client.fingerprint()))
}

#[no_mangle]
pub extern "C" fn cn_server_name() -> CStr {
    static TEXT: StaticText<NAME_SIZE> = StaticText::new();
    with(c"".as_ptr(), |library| TEXT.set(library.client.server_name()))
}

#[no_mangle]
pub extern "C" fn cn_get_state() -> c_int {
    with(State::Offline as c_int, |library| library.client.state() as c_int)
}

#[no_mangle]
pub extern "C" fn cn_error() -> c_int {
    with(ErrorCode::None as c_int, |library| library.client.error() as c_int)
}

/// # Safety
/// `stats` must be NULL or valid for writing.
#[no_mangle]
pub unsafe extern "C" fn cn_get_stats(stats: *mut CnStats) {
    let value = with(CnStats::default(), |library| library.client.stats());
    unsafe { write(stats, Some(value)) };
}

#[no_mangle]
pub extern "C" fn cn_server_time() -> i64 {
    with(0, |library| library.client.server_time())
}

/// # Safety
/// `event` must be NULL or valid for writing.
#[no_mangle]
pub unsafe extern "C" fn cn_poll(event: *mut CnEvent) -> c_int {
    let next = with(None, |library| {
        library.data = Vec::new();
        let mut next = library.client.poll()?;
        library.data = std::mem::take(&mut next.data);
        Some(c_event(&next, &library.data))
    });
    unsafe { write(event, next) }
}

fn c_event(event: &Event, data: &[u8]) -> CnEvent {
    CnEvent {
        kind: event.kind as i32,
        request: event.request,
        value: event.value,
        resource: event.resource,
        side: event.side,
        extra: event.extra,
        id: event.id,
        city: event.city,
        time: event.time,
        data: if data.is_empty() { ptr::null() } else { data.as_ptr() },
        size: data.len() as u64,
        name: to_c(&event.name),
        text: to_c(&event.text),
    }
}

// ---------------------------------------------------------------- the city or battle being played

#[no_mangle]
pub extern "C" fn cn_enter_city(city: i64) -> c_int {
    with(0, |library| library.client.enter(StreamKey::City(city)))
}

#[no_mangle]
pub extern "C" fn cn_enter_battle(battle: i64) -> c_int {
    with(0, |library| library.client.enter(StreamKey::Battle(battle)))
}

#[no_mangle]
pub extern "C" fn cn_leave() {
    with((), |library| library.client.leave());
}

#[no_mangle]
pub extern "C" fn cn_snapshot_loaded(ok: c_int, tick: u32) {
    with((), |library| library.client.snapshot_loaded(ok != 0, tick));
}

/// # Safety
/// `input` must be NULL or point to a `sim_input`.
#[no_mangle]
pub unsafe extern "C" fn cn_send_input(input: *const RawInput) {
    let Some(raw) = (unsafe { input.as_ref() }) else { return };
    let args = &raw.args[..usize::from(raw.argc).min(MAX_ARGS)];
    with((), |library| library.client.send_input(SimInput::new(raw.kind, raw.faction, args)));
}

#[no_mangle]
pub extern "C" fn cn_can_step(next_tick: u32) -> c_int {
    with(0, |library| library.client.can_step(next_tick).into())
}

/// # Safety
/// `input` must be NULL or valid for writing.
#[no_mangle]
pub unsafe extern "C" fn cn_next_input(tick: u32, input: *mut RawInput) -> c_int {
    let next = with(None, |library| library.client.next_input(tick)).map(|input| {
        let mut raw = RawInput { kind: input.kind, faction: input.faction, ..Default::default() };
        for (to, from) in raw.args.iter_mut().zip(&input.args) {
            *to = *from;
            raw.argc += 1;
        }
        raw
    });
    unsafe { write(input, next) }
}

#[no_mangle]
pub extern "C" fn cn_tick_done(tick: u32) -> c_int {
    with(0, |library| library.client.tick_done(tick).into())
}

#[no_mangle]
pub extern "C" fn cn_report_hash(tick: u32, hash: u64) {
    with((), |library| library.client.report_hash(tick, hash));
}

// ---------------------------------------------------------------- the empire

macro_rules! list {
    ($count:ident, $get:ident, $type:ty, $items:ident) => {
        #[no_mangle]
        pub extern "C" fn $count() -> c_int {
            with(0, |library| count(library.client.$items()))
        }

        /// # Safety
        /// `out` must be NULL or valid for writing.
        #[no_mangle]
        pub unsafe extern "C" fn $get(index: c_int, out: *mut $type) -> c_int {
            let value = with(None, |library| item(library.client.$items(), index));
            unsafe { write(out, value) }
        }
    };
}

list!(cn_slot_count, cn_slot_get, CnSlot, slots);
list!(cn_city_count, cn_city_get, CnCity, cities);
list!(cn_order_count, cn_order_get, CnOrder, orders);
list!(cn_shipment_count, cn_shipment_get, CnShipment, shipments);
list!(cn_march_count, cn_march_get, CnMarch, marches);
list!(cn_battle_count, cn_battle_get, CnBattle, battles);
list!(cn_rome_count, cn_rome_get, CnRomeQuota, rome);
list!(cn_tribute_count, cn_tribute_get, CnTribute, tributes);
list!(cn_blockade_count, cn_blockade_get, CnBlockade, blockades);
list!(cn_missed_count, cn_missed_get, CnMissed, missed);
list!(cn_price_count, cn_price_get, CnPrice, prices);
list!(cn_news_count, cn_news_get, CnNews, news);
list!(cn_outside_count, cn_outside_get, CnOutside, outside);
list!(cn_trade_rule_count, cn_trade_rule_get, CnTradeRule, trade_rules);

/// # Safety
/// `out` must be NULL or valid for writing.
#[no_mangle]
pub unsafe extern "C" fn cn_rule_limits_get(city: i64, out: *mut CnRuleLimits) -> c_int {
    let limits = with(None, |library| library.client.rule_limits(city));
    unsafe { write(out, limits) }
}

#[no_mangle]
pub extern "C" fn cn_order_is_of_rule(order: i64) -> c_int {
    with(0, |library| library.client.is_of_rule(order).into())
}

/// # Safety
/// `out` must be NULL or valid for writing.
#[no_mangle]
pub unsafe extern "C" fn cn_price_point_get(resource: i32, index: c_int, out: *mut CnPricePoint) -> c_int {
    let index = usize::try_from(index).ok();
    let point = with(None, |library| index.and_then(|index| library.client.price_point(resource, index)));
    unsafe { write(out, point) }
}

#[no_mangle]
pub extern "C" fn cn_helper_count(battle: i64) -> c_int {
    with(0, |library| library.client.helper_count(battle) as c_int)
}

/// # Safety
/// `out` must be NULL or valid for writing.
#[no_mangle]
pub unsafe extern "C" fn cn_helper_get(battle: i64, index: c_int, out: *mut CnHelper) -> c_int {
    let index = usize::try_from(index).ok();
    let helper = with(None, |library| index.and_then(|index| library.client.helper(battle, index)));
    unsafe { write(out, helper) }
}

/// # Safety
/// `out` must be NULL or valid for writing.
#[no_mangle]
pub unsafe extern "C" fn cn_rome_part_get(city: i64, resource: i32, out: *mut CnRomePart) -> c_int {
    let part = with(None, |library| library.client.rome_part(city, resource));
    unsafe { write(out, part) }
}

/// # Safety
/// `out` must be NULL or valid for writing.
#[no_mangle]
pub unsafe extern "C" fn cn_away_get(out: *mut CnAway) -> c_int {
    let away = with(None, |library| library.client.away());
    unsafe { write(out, away) }
}

// ---------------------------------------------------------------- requests

/// # Safety
/// `name` must be NULL or a NUL terminated string.
#[no_mangle]
pub unsafe extern "C" fn cn_found_city(slot: i32, name: *const c_char) -> c_int {
    with(0, |library| library.client.found_city(slot, &unsafe { string(name) }))
}

#[no_mangle]
pub extern "C" fn cn_place_order(city: i64, side: i32, resource: i32, quantity: i32, unit_price: i32) -> c_int {
    with(0, |library| library.client.place_order(city, side, resource, quantity, unit_price))
}

#[no_mangle]
pub extern "C" fn cn_cancel_order(order: i64) -> c_int {
    with(0, |library| library.client.cancel_order(order))
}

#[no_mangle]
pub extern "C" fn cn_set_trade_rule(city: i64, side: i32, resource: i32, unit_price: i32, amount: i32) -> c_int {
    with(0, |library| library.client.set_trade_rule(city, side, resource, unit_price, amount))
}

#[no_mangle]
pub extern "C" fn cn_remove_trade_rule(city: i64, resource: i32) -> c_int {
    with(0, |library| library.client.remove_trade_rule(city, resource))
}

#[no_mangle]
pub extern "C" fn cn_limit_trade_rules(city: i64, budget: i32, is_paused: i32) -> c_int {
    with(0, |library| library.client.limit_trade_rules(city, budget, is_paused != 0))
}

#[no_mangle]
pub extern "C" fn cn_trade_with_rome(city: i64, side: i32, resource: i32, quantity: i32) -> c_int {
    with(0, |library| library.client.trade_with_rome(city, side, resource, quantity))
}

/// # Safety
/// `formations` must be NULL or point to `count` numbers, which nobody changes while the result is used.
unsafe fn numbers<'a>(formations: *const i32, count: i32) -> &'a [i32] {
    match usize::try_from(count) {
        Ok(count) if !formations.is_null() => unsafe { std::slice::from_raw_parts(formations, count) },
        _ => &[],
    }
}

/// # Safety
/// `formations` must be NULL or point to `count` numbers.
#[no_mangle]
pub unsafe extern "C" fn cn_send_march(from: i64, to: i64, formations: *const i32, count: i32, demand: i32) -> c_int {
    let formations = unsafe { numbers(formations, count) };
    with(0, |library| library.client.send_march(from, to, formations, demand))
}

/// # Safety
/// `formations` must be NULL or point to `count` numbers.
#[no_mangle]
pub unsafe extern "C" fn cn_send_fleet(from: i64, to: i64, formations: *const i32, count: i32, mission: i32) -> c_int {
    let formations = unsafe { numbers(formations, count) };
    with(0, |library| library.client.send_fleet(from, to, formations, mission))
}

#[no_mangle]
pub extern "C" fn cn_fleet_cost(mission: i32) -> i32 {
    with(0, |library| library.client.fleet_cost(mission))
}

/// # Safety
/// `out` must be NULL or valid for writing.
#[no_mangle]
pub unsafe extern "C" fn cn_garrison_get(strength: i32, out: *mut CnGarrison) -> c_int {
    let garrison = with(None, |library| library.client.garrison(strength));
    unsafe { write(out, garrison) }
}

/// # Safety
/// `out` must be NULL or valid for writing.
#[no_mangle]
pub unsafe extern "C" fn cn_loot_left_get(city: i64, out: *mut CnLootLeft) -> c_int {
    let left = with(None, |library| library.client.loot_left(city));
    unsafe { write(out, left) }
}

/// # Safety
/// `formations` must be NULL or point to `count` numbers.
#[no_mangle]
pub unsafe extern "C" fn cn_reinforce(from: i64, to: i64, formations: *const i32, count: i32) -> c_int {
    let formations = unsafe { numbers(formations, count) };
    with(0, |library| library.client.reinforce(from, to, formations))
}

#[no_mangle]
pub extern "C" fn cn_recall_march(march: i64) -> c_int {
    with(0, |library| library.client.recall_march(march))
}

#[no_mangle]
pub extern "C" fn cn_set_siege_window(city: i64, start_minute: i32) -> c_int {
    with(0, |library| library.client.set_siege_window(city, start_minute))
}

/// # Safety
/// `text` must be NULL or a NUL terminated string.
#[no_mangle]
pub unsafe extern "C" fn cn_send_chat(text: *const c_char) {
    with((), |library| library.client.send_chat(&unsafe { string(text) }));
}

// ---------------------------------------------------------------- seasons, rankings and what Rome asks for

list!(cn_roman_request_count, cn_roman_request_get, CnRomanRequest, roman_requests);
list!(cn_standing_count, cn_standing_get, CnStanding, standings);
list!(cn_title_count, cn_title_get, CnTitle, titles);
list!(cn_hall_count, cn_hall_get, CnTitle, hall);

/// # Safety
/// `out` must be NULL or valid for writing.
#[no_mangle]
pub unsafe extern "C" fn cn_goals_get(out: *mut CnGoals) -> c_int {
    let goals = with(None, |library| library.client.goals());
    unsafe { write(out, goals) }
}

/// # Safety
/// `out` must be NULL or valid for writing.
#[no_mangle]
pub unsafe extern "C" fn cn_requests_state_get(city: i64, out: *mut CnRequestsState) -> c_int {
    let state = with(None, |library| library.client.requests_state(city));
    unsafe { write(out, state) }
}

/// # Safety
/// `out` must be NULL or valid for writing.
#[no_mangle]
pub unsafe extern "C" fn cn_title_of_city(city: i64, out: *mut CnTitle) -> c_int {
    let title = with(None, |library| library.client.title_of(city));
    unsafe { write(out, title) }
}

#[no_mangle]
pub extern "C" fn cn_exchange_request(id: i64) -> c_int {
    with(0, |library| library.client.exchange_request(id))
}

#[no_mangle]
pub extern "C" fn cn_ask_rankings() -> c_int {
    with(0, |library| library.client.ask_rankings())
}

#[no_mangle]
pub extern "C" fn cn_ask_hall() -> c_int {
    with(0, |library| library.client.ask_hall())
}

// ---------------------------------------------------------------- the great work

list!(cn_work_need_count, cn_work_need_get, CnWorkNeed, work_needs);
list!(cn_work_builder_count, cn_work_builder_get, CnStanding, work_builders);
list!(cn_work_boon_count, cn_work_boon_get, CnWorkBoon, work_boons);
list!(cn_monument_count, cn_monument_get, CnMonument, monuments);

/// # Safety
/// `out` must be NULL or valid for writing.
#[no_mangle]
pub unsafe extern "C" fn cn_work_get(out: *mut CnWork) -> c_int {
    let work = with(None, |library| library.client.work());
    unsafe { write(out, work) }
}

#[no_mangle]
pub extern "C" fn cn_give_to_work(city: i64, resource: i32, quantity: i32) -> c_int {
    with(0, |library| library.client.give_to_work(city, resource, quantity))
}

// ---------------------------------------------------------------- the windows that the server describes

#[no_mangle]
pub extern "C" fn cn_panel_count() -> c_int {
    with(0, |library| library.client.panel_count() as c_int)
}

/// # Safety
/// `out` must be NULL or valid for writing.
#[no_mangle]
pub unsafe extern "C" fn cn_panel_get(index: c_int, language: c_int, out: *mut CnPanel) -> c_int {
    let index = usize::try_from(index).ok();
    let panel = with(None, |library| library.client.panel(index?, language.into()));
    unsafe { write(out, panel) }
}

/// # Safety
/// `out` must be NULL or valid for writing.
#[no_mangle]
pub unsafe extern "C" fn cn_panel_part_get(
    panel: c_int,
    index: c_int,
    language: c_int,
    out: *mut CnPanelPart,
) -> c_int {
    let (panel, index) = (usize::try_from(panel).ok(), usize::try_from(index).ok());
    let part = with(None, |library| library.client.panel_part(panel?, index?, language.into()));
    unsafe { write(out, part) }
}

/// # Safety
/// `out` must be NULL or valid for writing.
#[no_mangle]
pub unsafe extern "C" fn cn_panel_button_get(
    panel: c_int,
    index: c_int,
    language: c_int,
    out: *mut CnPanelButton,
) -> c_int {
    let (panel, index) = (usize::try_from(panel).ok(), usize::try_from(index).ok());
    let button = with(None, |library| library.client.panel_button(panel?, index?, language.into()));
    unsafe { write(out, button) }
}

/// # Safety
/// The names must be NULL or NUL terminated strings, and `numbers` must point to as many of them as `count` says.
#[no_mangle]
pub unsafe extern "C" fn cn_press_panel_button(
    panel: *const c_char,
    button: *const c_char,
    numbers: *const CnPanelNumber,
    count: c_int,
) -> c_int {
    let count = usize::try_from(count).unwrap_or(0).min(MAX_PANEL_PARTS);
    let numbers = if numbers.is_null() { &[][..] } else { unsafe { std::slice::from_raw_parts(numbers, count) } };
    let numbers = numbers.iter().map(|CnPanelNumber { value, name }| {
        let name = name.split(|byte| *byte == 0).next().unwrap_or_default();
        PanelNumber { name: String::from_utf8_lossy(name).into_owned(), value: *value }
    });
    let numbers = numbers.collect();
    let (panel, button) = unsafe { (string(panel), string(button)) };
    with(0, |library| library.client.press_panel_button(panel, button, numbers))
}

// ---------------------------------------------------------------- pacts, alliances and messages

/// # Safety
/// `out` must be NULL or valid for writing.
#[no_mangle]
pub unsafe extern "C" fn cn_society_get(out: *mut CnSociety) {
    let value = with(CnSociety::default(), |library| library.client.society());
    unsafe { write(out, Some(value)) };
}

list!(cn_governor_count, cn_governor_get, CnGovernor, governors);
list!(cn_alliance_count, cn_alliance_get, CnAlliance, alliances);

/// # Safety
/// `out` must be NULL or valid for writing.
#[no_mangle]
pub unsafe extern "C" fn cn_governor_find(account: i64, out: *mut CnGovernor) -> c_int {
    let governor = with(None, |library| library.client.governor(account));
    unsafe { write(out, governor) }
}

/// # Safety
/// `out` must be NULL or valid for writing.
#[no_mangle]
pub unsafe extern "C" fn cn_governor_of_city(city: i64, out: *mut CnGovernor) -> c_int {
    let governor = with(None, |library| library.client.governor_of(city));
    unsafe { write(out, governor) }
}

#[no_mangle]
pub extern "C" fn cn_member_count(alliance: i64) -> c_int {
    with(0, |library| library.client.member_count(alliance) as c_int)
}

/// # Safety
/// `out` must be NULL or valid for writing.
#[no_mangle]
pub unsafe extern "C" fn cn_member_get(alliance: i64, index: c_int, out: *mut CnGovernor) -> c_int {
    let member = with(None, |library| library.client.member(alliance, usize::try_from(index).ok()?));
    unsafe { write(out, member) }
}

#[no_mangle]
pub extern "C" fn cn_message_count(with_whom: i64) -> c_int {
    with(0, |library| library.client.message_count(with_whom) as c_int)
}

/// # Safety
/// `out` must be NULL or valid for writing.
#[no_mangle]
pub unsafe extern "C" fn cn_message_get(with_whom: i64, index: c_int, out: *mut CnMessage) -> c_int {
    let message = with(None, |library| library.client.message_get(with_whom, usize::try_from(index).ok()?));
    unsafe { write(out, message) }
}

#[no_mangle]
pub extern "C" fn cn_see_messages(with_whom: i64) {
    with((), |library| library.client.see_messages(with_whom));
}

fn ask(what: SocietyRequest) -> c_int {
    with(0, |library| library.client.ask_society(what))
}

#[no_mangle]
pub extern "C" fn cn_offer_pact(account: i64) -> c_int {
    ask(SocietyRequest::OfferPact { to: account })
}

#[no_mangle]
pub extern "C" fn cn_end_pact(account: i64) -> c_int {
    ask(SocietyRequest::EndPact { with: account })
}

#[no_mangle]
pub extern "C" fn cn_answer_proposal(proposal: i64, accept: c_int) -> c_int {
    ask(SocietyRequest::Answer { proposal, accept: accept != 0 })
}

#[no_mangle]
pub extern "C" fn cn_withdraw_proposal(proposal: i64) -> c_int {
    ask(SocietyRequest::Withdraw { proposal })
}

/// # Safety
/// `name` must be NULL or a NUL terminated string.
#[no_mangle]
pub unsafe extern "C" fn cn_found_alliance(name: *const c_char) -> c_int {
    with(0, |library| library.client.found_alliance(&unsafe { string(name) }))
}

#[no_mangle]
pub extern "C" fn cn_invite(account: i64) -> c_int {
    ask(SocietyRequest::Invite { to: account })
}

#[no_mangle]
pub extern "C" fn cn_leave_alliance() -> c_int {
    ask(SocietyRequest::LeaveAlliance)
}

#[no_mangle]
pub extern "C" fn cn_remove_member(account: i64) -> c_int {
    ask(SocietyRequest::RemoveMember { account })
}

/// # Safety
/// `text` must be NULL or a NUL terminated string.
#[no_mangle]
pub unsafe extern "C" fn cn_send_message(with_whom: i64, text: *const c_char) -> c_int {
    with(0, |library| library.client.send_message(with_whom, &unsafe { string(text) }))
}

#[no_mangle]
pub extern "C" fn cn_silence(account: i64, silent: c_int) -> c_int {
    ask(SocietyRequest::Silence { account, silent: silent != 0 })
}

#[no_mangle]
pub extern "C" fn cn_send_goods(from: i64, to: i64, resource: i32, quantity: i32) -> c_int {
    with(0, |library| library.client.send_goods(from, to, resource, quantity))
}
