//! The library as C sees it: the types of the headers, and a C program linked with the static library.

#![cfg(unix)]

mod script;

use claudius_net::abi::*;
use claudius_protocol::*;
use claudius_transport::{fingerprint, Limits};
use script::common::{soon, Server, TempDir};
use script::*;
use std::collections::BTreeSet;
use std::fmt::Write;
use std::mem::{offset_of, size_of};
use std::path::{Path, PathBuf};
use std::process::Command;

fn sources() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../src").canonicalize().unwrap()
}

fn compile(source: &Path, output: &Path, extra: &[String]) {
    let compiler = std::env::var("CC").unwrap_or_else(|_| "cc".into());
    let result = Command::new(compiler)
        .args(["-std=c99", "-D_POSIX_C_SOURCE=199309L", "-Wall", "-Wextra", "-Werror", "-I"])
        .arg(sources())
        .arg("-o")
        .args([output, source])
        .args(extra)
        .output()
        .expect("a C compiler");
    assert!(result.status.success(), "{}", String::from_utf8_lossy(&result.stderr));
}

/// Writes the same list twice: what Rust thinks, and a C program that prints what the compiler of the game thinks.
#[derive(Default)]
struct Comparison {
    rust: String,
    c: String,
}

impl Comparison {
    fn add(&mut self, expression: &str, value: usize) {
        writeln!(self.rust, "{expression} = {value}").unwrap();
        writeln!(self.c, "    printf(\"%s = %zu\\n\", \"{expression}\", (size_t) ({expression}));").unwrap();
    }
}

macro_rules! compare {
    ($to:expr, $rust:ident = $c:literal { $($field:ident $(as $c_field:ident)?),* $(,)? }) => {{
        $to.add(concat!("sizeof(", $c, ")"), size_of::<$rust>());
        // the compiler checks that no field is missing from the list
        #[allow(unused_variables)]
        let all = |value: $rust| { let $rust { $($field),* } = value; };
        $(
            #[allow(unused_mut, unused_assignments)]
            let mut name = stringify!($field);
            $(name = stringify!($c_field);)?
            $to.add(&format!("offsetof({}, {name})", $c), offset_of!($rust, $field));
            let size = |_: fn($rust)| size_of_field(|value: &$rust| &value.$field);
            $to.add(&format!("sizeof((({} *) 0)->{name})", $c), size(all));
        )*
    }};
}

fn size_of_field<T, F>(_: impl Fn(&T) -> &F) -> usize {
    size_of::<F>()
}

macro_rules! compare_values {
    ($to:expr, $($c:ident = $rust:expr),* $(,)?) => { $($to.add(stringify!($c), $rust as usize);)* };
}

#[test]
fn types_are_those_of_the_headers() {
    let mut all = Comparison::default();
    compare!(all, CnEvent = "cn_event" {
        kind as type, request, value, resource, side, extra, id, city, time, data, size, name, text
    });
    compare!(all, CnSlot = "cn_slot" { id, x, y, coastal, city, produces, name });
    compare!(all, CnCity = "cn_city" {
        id, slot, mine, online, population, shield_until, siege_window_start, siege_window_minutes, escrow, truce_until,
        blockade_soldiers, neighbour, allied_legions, allied_soldiers, outside, name, owner
    });
    compare!(all, CnOrder = "cn_order" { id, city, mine, side, resource, remaining, unit_price });
    compare!(all, CnShipment = "cn_shipment" { id, from, to, resource, quantity, by_sea, departed, arrives, held_until });
    compare!(all, CnMarch = "cn_march" {
        id, from, to, mine, state, soldiers, battle, departed, arrives, demand, mission, until
    });
    compare!(all, CnBlockade = "cn_blockade" { id, port, from, soldiers, started, ends });
    compare!(all, CnTribute = "cn_tribute" { id, from, to, resource, percent, months, until });
    compare!(all, CnMissed = "cn_missed" { kind, resource, city, battle, times, quantity, denarii });
    compare!(all, CnAway = "cn_away" { city, since, tick, population, treasury });
    compare!(all, CnBattle = "cn_battle" {
        id, city, march, my_faction, is_over, started, ends, attacker_won, reason, attacker_losses, defender_losses,
        ally_losses, buildings_destroyed, loot
    });
    compare!(all, CnHelper = "cn_helper" { city, mine, first_legion, legions, soldiers, losses });
    compare!(all, CnRomeQuota = "cn_rome_quota" {
        resource, buys_at, sells_at, buys_left, sells_left, lowest_price, highest_price, hidden_above, renews
    });
    compare!(all, CnRomePart = "cn_rome_part" { buys, sells, buys_left, sells_left });
    compare!(all, CnPrice = "cn_price" { resource, sells_at, buys_at, last_price, last_at, points });
    compare!(all, CnPricePoint = "cn_price_point" { at, sells_at, buys_at });
    compare!(all, CnNews = "cn_news" { id, resource, percent, starts, ends });
    compare!(all, CnOutside = "cn_outside" { city, resource, loads, loses, loses_at });
    compare!(all, CnTradeRule = "cn_trade_rule" {
        city, resource, side, unit_price, amount, state, loads, denarii
    });
    compare!(all, CnRuleLimits = "cn_rule_limits" { city, budget, is_paused, spent, treasury });
    compare!(all, CnGoals = "cn_goals" { season, ends, season_glory, total_glory });
    compare!(all, CnRomanRequest = "cn_roman_request" {
        id, city, kind, resource, target, progress, denarii, glory, step
    });
    compare!(all, CnRequestsState = "cn_requests_state" { city, next, exchange, paid, most });
    compare!(all, CnStanding = "cn_standing" { ranking, place, mine, value, name });
    compare!(all, CnTitle = "cn_title" { season, ranking, place, mine, value, name });
    compare!(all, CnWork = "cn_work" {
        season, kind, x, y, stage, stages, opens, limited_until, ends, my_value, builder_from, stage_percent, place
    });
    compare!(all, CnWorkNeed = "cn_work_need" { resource, asked, given, most, mine, on_way });
    compare!(all, CnWorkBoon = "cn_work_boon" { kind, percent, until });
    compare!(all, CnMonument = "cn_monument" { season, kind, x, y, stages_done, stages, place, builders });
    compare!(all, CnPanel = "cn_panel" { content, num_parts, num_buttons, name, title });
    compare!(all, CnPanelPart = "cn_panel_part" { kind, resource, value, min, max, step, name, text, right });
    compare!(all, CnPanelButton = "cn_panel_button" { act, screen, name, text, why_not });
    compare!(all, CnPanelNumber = "cn_panel_number" { value, name });
    compare!(all, CnGovernor = "cn_governor" {
        account, city, alliance, peace_ends, last_message, offer_to_me, offer_by_me, invitation_to_me, invitation_by_me,
        is_me, peace, online, population, silenced, unread, name, alliance_name
    });
    compare!(all, CnAlliance = "cn_alliance" { id, founder, mine, members, name, founder_name });
    compare!(all, CnMessage = "cn_message" { id, author, time, mine, author_name, text });
    compare!(all, CnSociety = "cn_society" {
        alliance, peace_notice, last_alliance_message, is_founder, waiting, unread, unread_alliance, max_members,
        goods_left, goods_left_to_allies, largest_shipment
    });
    compare!(all, CnGarrison = "cn_garrison" { legions, soldiers, towers, has_walls, loot });
    compare!(all, CnLootLeft = "cn_loot_left" { loot, whole, whole_at });
    compare!(all, CnStats = "cn_stats" { rtt_ms, is_quic, buffered_ticks, desyncs });
    compare!(all, RawInput = "sim_input" { kind as type, faction, argc, args });
    compare_values!(
        all,
        CN_NAME_SIZE = NAME_SIZE,
        CN_FIRST_STEPS = FIRST_STEPS,
        CN_TEXT_SIZE = TEXT_SIZE,
        CN_MIN_ARMY_SOLDIERS = MIN_ARMY_SOLDIERS,
        SIM_MAX_ARGS = claudius_net::abi::SIM_MAX_ARGS,
        SIM_FACTION_NONE = FACTION_NONE,
        SIM_FACTION_CITY = FACTION_CITY,
        SIM_FACTION_ATTACKER = FACTION_ATTACKER,
        SIM_FACTION_ALLY = FACTION_ALLY,
        CN_STATE_OFFLINE = State::Offline,
        CN_STATE_CONNECTING = State::Connecting,
        CN_STATE_CONFIRM_SERVER = State::ConfirmServer,
        CN_STATE_LOGGING_IN = State::LoggingIn,
        CN_STATE_ONLINE = State::Online,
        CN_STATE_FAILED = State::Failed,
        CN_ERROR_NONE = ErrorCode::None,
        CN_ERROR_BAD_ADDRESS = ErrorCode::BadAddress,
        CN_ERROR_UNREACHABLE = ErrorCode::Unreachable,
        CN_ERROR_SERVER_CHANGED = ErrorCode::ServerChanged,
        CN_ERROR_UPDATE_NEEDED = ErrorCode::UpdateNeeded,
        CN_ERROR_NAME_INVALID = ErrorCode::NameInvalid,
        CN_ERROR_NAME_TAKEN = ErrorCode::NameTaken,
        CN_ERROR_SERVER_FULL = ErrorCode::ServerFull,
        CN_ERROR_REPLACED = ErrorCode::Replaced,
        CN_ERROR_KICKED = ErrorCode::Kicked,
        CU_STATE_IDLE = UpdateState::Idle,
        CU_STATE_CHECKING = UpdateState::Checking,
        CU_STATE_LATEST = UpdateState::Latest,
        CU_STATE_AVAILABLE = UpdateState::Available,
        CU_STATE_DOWNLOADING = UpdateState::Downloading,
        CU_STATE_INSTALLING = UpdateState::Installing,
        CU_STATE_READY = UpdateState::Ready,
        CU_STATE_FAILED = UpdateState::Failed,
        CU_ERROR_NONE = UpdateError::None,
        CU_ERROR_NETWORK = UpdateError::Network,
        CU_ERROR_DAMAGED = UpdateError::Damaged,
        CU_ERROR_MOVE_THE_GAME = UpdateError::MoveTheGame,
        CU_ERROR_DISK_FULL = UpdateError::DiskFull,
        CU_ERROR_FILE = UpdateError::File,
        CU_ERROR_NOT_POSSIBLE = UpdateError::NotPossible,
        CN_ERROR_LOST = ErrorCode::Lost,
        CN_EVENT_NONE = EventType::None,
        CN_EVENT_STATE_CHANGED = EventType::StateChanged,
        CN_EVENT_WORLD_CHANGED = EventType::WorldChanged,
        CN_EVENT_REPLY = EventType::Reply,
        CN_EVENT_SNAPSHOT = EventType::Snapshot,
        CN_EVENT_COMMAND_REFUSED = EventType::CommandRefused,
        CN_EVENT_STREAM_CLOSED = EventType::StreamClosed,
        CN_EVENT_CHAT = EventType::Chat,
        CN_EVENT_ARMY_APPROACHING = EventType::ArmyApproaching,
        CN_EVENT_SIEGE_STARTED = EventType::SiegeStarted,
        CN_EVENT_BATTLE_OVER = EventType::BattleOver,
        CN_EVENT_TRADE_DONE = EventType::TradeDone,
        CN_EVENT_WAREHOUSES_FULL = EventType::WarehousesFull,
        CN_EVENT_SERVER_RESTART = EventType::ServerRestart,
        CN_EVENT_TRADE_FAILED = EventType::TradeFailed,
        CN_EVENT_ARMY_TOO_SMALL = EventType::ArmyTooSmall,
        CN_EVENT_FLEET_APPROACHING = EventType::FleetApproaching,
        CN_EVENT_FLEET_UNPAID = EventType::FleetUnpaid,
        CN_EVENT_BLOCKADE_STARTED = EventType::BlockadeStarted,
        CN_EVENT_BLOCKADE_OVER = EventType::BlockadeOver,
        CN_EVENT_CARGO_HELD = EventType::CargoHeld,
        CN_EVENT_SEA_BATTLE = EventType::SeaBattle,
        CN_EVENT_AWAY = EventType::Away,
        CN_EVENT_GOALS = EventType::Goals,
        CN_EVENT_SOCIETY = EventType::Society,
        CN_EVENT_HELP = EventType::Help,
        CN_EVENT_WORKS = EventType::Works,
        CN_EVENT_CARGO_LOST = EventType::CargoLost,
        CN_EVENT_CARGO_SACKED = EventType::CargoSacked,
        CN_EVENT_NEWS = EventType::News,
        CN_EVENT_PANEL_IGNORED = EventType::PanelIgnored,
        CN_EVENT_PRIZE = EventType::Prize,
        CN_MAX_PANELS = MAX_PANELS,
        CN_MAX_PANEL_PARTS = MAX_PANEL_PARTS,
        CN_MAX_PANEL_BUTTONS = MAX_PANEL_BUTTONS,
        CN_PANEL_NAME_SIZE = PANEL_NAME_SIZE,
        CN_PANEL_TEXT_SIZE = PANEL_TEXT_SIZE,
        CN_LANGUAGE_ENGLISH = Language::English,
        CN_LANGUAGE_SPANISH = Language::Spanish,
        CN_LANGUAGE_PORTUGUESE = Language::Portuguese,
        CN_PART_PARAGRAPH = PanelPartKind::Paragraph,
        CN_PART_PRODUCT = PanelPartKind::Product,
        CN_PART_BAR = PanelPartKind::Bar,
        CN_PART_ROW = PanelPartKind::Row,
        CN_PART_NUMBER = PanelPartKind::Number,
        CN_ACT_CLOSE = PanelActCode::Close,
        CN_ACT_OPEN = PanelActCode::Open,
        CN_ACT_ASK = PanelActCode::Ask,
        CN_SCREEN_MAP = PanelScreen::Map,
        CN_SCREEN_MARKET = PanelScreen::Market,
        CN_SCREEN_REQUESTS = PanelScreen::Requests,
        CN_SCREEN_GREAT_WORK = PanelScreen::GreatWork,
        CN_SCREEN_DIPLOMACY = PanelScreen::Diplomacy,
        CN_SCREEN_DEFENCE = PanelScreen::Defence,
        CN_HELP_COMING = HelpEvent::Coming,
        CN_HELP_ARRIVED = HelpEvent::Arrived,
        CN_HELP_LEFT = HelpEvent::Left,
        CN_HELP_CHANGED = HelpEvent::Changed,
        CN_HELP_WON = HelpEvent::Won,
        CN_HELP_LOST = HelpEvent::Lost,
        CN_HELP_END_RECALLED = HelpEndCode::Recalled,
        CN_HELP_END_SENT_HOME = HelpEndCode::SentHome,
        CN_HELP_END_NO_ALLIANCE = HelpEndCode::NoAlliance,
        CN_RULE_NEW = RuleState::New,
        CN_RULE_TRADING = RuleState::Trading,
        CN_RULE_WAITING = RuleState::Waiting,
        CN_RULE_SATISFIED = RuleState::Satisfied,
        CN_RULE_NO_MONEY = RuleState::NoMoney,
        CN_RULE_NO_BUDGET = RuleState::NoBudget,
        CN_RULE_NO_ROOM = RuleState::NoRoom,
        CN_MISSED_BOUGHT = MissedKind::Bought,
        CN_MISSED_SOLD = MissedKind::Sold,
        CN_MISSED_NO_MONEY = MissedKind::NoMoney,
        CN_MISSED_NO_GOODS = MissedKind::NoGoods,
        CN_MISSED_WAREHOUSES_FULL = MissedKind::WarehousesFull,
        CN_MISSED_TRIBUTE_PAID = MissedKind::TributePaid,
        CN_MISSED_TRIBUTE_RECEIVED = MissedKind::TributeReceived,
        CN_MISSED_ATTACK_WON = MissedKind::AttackWon,
        CN_MISSED_ATTACK_LOST = MissedKind::AttackLost,
        CN_MISSED_DEFENCE_WON = MissedKind::DefenceWon,
        CN_MISSED_DEFENCE_LOST = MissedKind::DefenceLost,
        CN_MISSED_ARMY_TOO_SMALL = MissedKind::ArmyTooSmall,
        CN_MISSED_FLEET_UNPAID = MissedKind::FleetUnpaid,
        CN_MISSED_PORT_CLOSED = MissedKind::PortClosed,
        CN_MISSED_CLOSED_PORT = MissedKind::ClosedPort,
        CN_MISSED_CARGO_TAKEN = MissedKind::CargoTaken,
        CN_MISSED_SEA_BATTLE_WON = MissedKind::SeaBattleWon,
        CN_MISSED_SEA_BATTLE_LOST = MissedKind::SeaBattleLost,
        CN_MISSED_REQUEST_FULFILLED = MissedKind::RequestFulfilled,
        CN_MISSED_TITLE = MissedKind::Title,
        CN_MISSED_GOODS_RECEIVED = MissedKind::GoodsReceived,
        CN_MISSED_PEACE_ENDING = MissedKind::PeaceEnding,
        CN_MISSED_HELP_WON = MissedKind::HelpWon,
        CN_MISSED_HELP_LOST = MissedKind::HelpLost,
        CN_MISSED_STAGE_BUILT = MissedKind::StageBuilt,
        CN_MISSED_CARGO_SACKED = MissedKind::CargoSacked,
        CN_MISSED_SACKED_CARGO = MissedKind::SackedCargo,
        CN_PEACE_NONE = PeaceCode::None,
        CN_PEACE_ENDING = PeaceCode::Ending,
        CN_PEACE_PACT = PeaceCode::Pact,
        CN_PEACE_ALLIED = PeaceCode::Allied,
        CN_SOCIETY_PACT_OFFERED = SocietyNoticeCode::PactOffered,
        CN_SOCIETY_PACT_MADE = SocietyNoticeCode::PactMade,
        CN_SOCIETY_PACT_ENDING = SocietyNoticeCode::PactEnding,
        CN_SOCIETY_PACT_OVER = SocietyNoticeCode::PactOver,
        CN_SOCIETY_INVITED = SocietyNoticeCode::Invited,
        CN_SOCIETY_DECLINED = SocietyNoticeCode::Declined,
        CN_SOCIETY_MEMBER_JOINED = SocietyNoticeCode::MemberJoined,
        CN_SOCIETY_MEMBER_LEFT = SocietyNoticeCode::MemberLeft,
        CN_SOCIETY_REMOVED = SocietyNoticeCode::Removed,
        CN_SOCIETY_FOUNDER = SocietyNoticeCode::Founder,
        CN_SOCIETY_MESSAGE = SocietyNoticeCode::Message,
        CN_SOCIETY_GOODS_LEFT = SocietyNoticeCode::GoodsLeft,
        CN_SOCIETY_GOODS_ARRIVED = SocietyNoticeCode::GoodsArrived,
        CN_SOCIETY_GOODS_MISSING = SocietyNoticeCode::GoodsMissing,
        CN_REPLY_OK = ReplyCode::Ok,
        CN_REPLY_NOT_FOUND = ReplyCode::NotFound,
        CN_REPLY_NOT_YOURS = ReplyCode::NotYours,
        CN_REPLY_TAKEN = ReplyCode::Taken,
        CN_REPLY_INVALID = ReplyCode::Invalid,
        CN_REPLY_NO_MONEY = ReplyCode::NoMoney,
        CN_REPLY_NO_GOODS = ReplyCode::NoGoods,
        CN_REPLY_QUOTA_EXCEEDED = ReplyCode::QuotaExceeded,
        CN_REPLY_LIMIT_REACHED = ReplyCode::LimitReached,
        CN_REPLY_RATE_LIMITED = ReplyCode::RateLimited,
        CN_REPLY_SHIELDED = ReplyCode::Shielded,
        CN_REPLY_BESIEGED = ReplyCode::Besieged,
        CN_REPLY_NO_LEGIONS = ReplyCode::NoLegions,
        CN_REPLY_COOLDOWN = ReplyCode::Cooldown,
        CN_REPLY_NOT_IN_CITY = ReplyCode::NotInCity,
        CN_REPLY_REFUSED = ReplyCode::Refused,
        CN_REPLY_INTERNAL = ReplyCode::Internal,
        CN_REPLY_NO_COAST = ReplyCode::NoCoast,
        CN_REPLY_TRUCE = ReplyCode::Truce,
        CN_REPLY_AT_PEACE = ReplyCode::AtPeace,
        CN_REPLY_NEIGHBOUR = ReplyCode::Neighbour,
        CN_REPLY_NOT_ALLIED = ReplyCode::NotAllied,
        CN_REPLY_CAMP_FULL = ReplyCode::CampFull,
        CN_REPLY_EMPIRE_QUOTA_EXCEEDED = ReplyCode::EmpireQuotaExceeded,
        CN_REPLY_REALM_TOO_OLD = ReplyCode::RealmTooOld,
        CN_CLOSE_LEFT = CloseCode::Left,
        CN_CLOSE_BESIEGED = CloseCode::Besieged,
        CN_CLOSE_BATTLE_OVER = CloseCode::BattleOver,
        CN_CLOSE_SERVER_ERROR = CloseCode::ServerError,
        CN_CLOSE_IDLE = CloseCode::Idle,
        CN_MARCH_MOBILIZING = MarchStateCode::Mobilizing,
        CN_MARCH_MARCHING = MarchStateCode::Marching,
        CN_MARCH_WAITING = MarchStateCode::Waiting,
        CN_MARCH_FIGHTING = MarchStateCode::Fighting,
        CN_MARCH_RETURNING = MarchStateCode::Returning,
        CN_MARCH_STATIONED = MarchStateCode::Stationed,
        CN_MARCH_CAMPED = MarchStateCode::Camped,
        CN_MISSION_SIEGE = MissionCode::Siege,
        CN_MISSION_BLOCKADE = MissionCode::Blockade,
        CN_MISSION_ESCORT = MissionCode::Escort,
        CN_MISSION_REINFORCE = MissionCode::Reinforce,
        CN_BLOCKADE_TIME_OVER = BlockadeEndCode::TimeOver,
        CN_BLOCKADE_RECALLED = BlockadeEndCode::Recalled,
        CN_BLOCKADE_BROKEN = BlockadeEndCode::Broken,
        CN_BLOCKADE_DEFEATED = BlockadeEndCode::Defeated,
        CN_BLOCKADE_SHIELDED = BlockadeEndCode::Shielded,
        CN_GOAL_SEASON_OVER = GoalEvent::SeasonOver,
        CN_GOAL_FULFILLED = GoalEvent::Fulfilled,
        CN_GOAL_TITLE = GoalEvent::Title,
        CN_REQUEST_PEOPLE = RequestKind::People,
        CN_REQUEST_FOOD = RequestKind::Food,
        CN_REQUEST_SELL = RequestKind::Sell,
        CN_REQUEST_BUY = RequestKind::Buy,
        CN_REQUEST_LEGIONS = RequestKind::Legions,
        CN_REQUEST_CULTURE = RequestKind::Culture,
        CN_REQUEST_PROSPERITY = RequestKind::Prosperity,
        CN_REQUEST_PARTNERS = RequestKind::Partners,
        CN_REQUEST_VICTORY = RequestKind::Victory,
        CN_REQUEST_TAXES = RequestKind::Taxes,
        CN_RANKING_PEOPLE = Ranking::People,
        CN_RANKING_TRADE = Ranking::Trade,
        CN_RANKING_CULTURE = Ranking::Culture,
        CN_RANKING_WAR = Ranking::War,
        CN_RANKING_GLORY = Ranking::Glory,
        CN_RANKING_BUILDERS = Ranking::Builders,
        CN_RANKING_MAX = Ranking::ALL.len(),
        CN_WORK_STAGE_BEGINS = WorkEvent::StageBegins,
        CN_WORK_STAGE_DONE = WorkEvent::StageDone,
        CN_WORK_GIVEN = WorkEvent::Given,
        CN_WORK_MISSING = WorkEvent::Missing,
        CN_WORK_LIGHTHOUSE = WorkKind::Lighthouse,
        CN_WORK_ROAD = WorkKind::Road,
        CN_WORK_KIND_MAX = WorkKind::ALL.len(),
        CN_WORK_BUILDERS = WORK_BUILDERS,
    );
    let dir = TempDir::new();
    let (source, program) = (dir.0.join("abi.c"), dir.0.join("abi"));
    let code = format!(
        "#include \"online/client/net.h\"\n#include \"online/client/update.h\"\n#include <stdio.h>\nint main(void)\n{{\n{}    return 0;\n}}\n",
        all.c
    );
    std::fs::write(&source, code).unwrap();
    compile(&source, &program, &[]);
    let output = Command::new(&program).output().unwrap();
    assert_eq!(String::from_utf8(output.stdout).unwrap(), all.rust);
}

/// Every function of the header, called with the types of the header, exists in the library.
#[test]
fn functions_are_those_of_the_headers() {
    functions_are_those_of("net.h", "cn_", include_str!("../src/ffi.rs"));
    functions_are_those_of("update.h", "cu_", include_str!("../src/update.rs"));
}

fn functions_are_those_of(header_name: &str, prefix: &str, source: &str) {
    let header = std::fs::read_to_string(sources().join("online/client").join(header_name)).unwrap();
    let without_comments: String =
        header.split("/*").map(|part| part.split_once("*/").map_or(part, |(_, code)| code)).collect();
    let names: Vec<&str> = without_comments
        .split(prefix)
        .skip(1)
        .filter_map(|part| part.split_once('('))
        .map(|(name, _)| name)
        .filter(|name| name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_'))
        .collect();
    assert_eq!(BTreeSet::from_iter(names.iter().copied()), exported(source, prefix));
    let list: String = names.iter().map(|name| format!("    (any_function) {prefix}{name},\n")).collect();
    let code = format!(
        "#include \"online/client/{header_name}\"\ntypedef void (*any_function)(void);\nany_function functions[] = {{\n{list}}};\n\
         int main(void)\n{{\n    return functions[0] == 0;\n}}\n"
    );
    let dir = TempDir::new();
    let source = dir.0.join("functions.c");
    std::fs::write(&source, code).unwrap();
    compile(&source, &dir.0.join("functions"), &library());
}

/// Names, without their prefix, of the functions that the library gives to C.
fn exported<'a>(source: &'a str, prefix: &str) -> BTreeSet<&'a str> {
    let functions = source.split("extern \"C\" fn ").skip(1).filter_map(|part| part.split_once('('));
    let lists = source.split("\nlist!(").skip(1).filter_map(|part| part.split_once(')'));
    let lists = lists.flat_map(|(names, _)| names.split(',').take(2)).map(|name| name.trim().trim_start_matches("cn_"));
    functions.filter_map(|(name, _)| name.strip_prefix(prefix)).chain(lists).collect()
}

/// The static library of this same build, and what the system must add.
fn library() -> Vec<String> {
    let deps = std::env::current_exe().unwrap().parent().unwrap().to_owned();
    let newest = std::fs::read_dir(deps)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| {
            let name = path.file_name().unwrap().to_string_lossy();
            name.starts_with("libclaudius_net") && name.ends_with(".a")
        })
        .max_by_key(|path| path.metadata().unwrap().modified().unwrap())
        .expect("cargo builds the static library together with the tests");
    let system: &[&str] = if cfg!(target_os = "macos") {
        &["-liconv", "-lm", "-framework", "Security", "-framework", "CoreFoundation"]
    } else {
        &["-lpthread", "-ldl", "-lm", "-lgcc_s"]
    };
    let mut arguments = vec![newest.to_string_lossy().into_owned()];
    arguments.extend(system.iter().map(|argument| argument.to_string()));
    arguments
}

#[tokio::test(flavor = "multi_thread")]
async fn a_c_program_plays() {
    let dir = TempDir::new();
    let program = dir.0.join("player");
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/c/player.c");
    compile(&source, &program, &library());

    let server = Server::start(Limits::default()).await;
    let address = format!("127.0.0.1:{}", server.addr().port());
    let data_dir = dir.0.join("data").join("ñ");
    let child = tokio::process::Command::new(&program).arg(&data_dir).args([&address, BUILD]).output();
    let child = tokio::spawn(child);

    assert_eq!(soon(server.accept().await.receiver.recv()).await, None);
    let mut guest = Guest::enter(&server).await;
    assert_eq!(guest.hello.sim_build, BUILD);
    guest.world(vec![slot(1, Some(9)), slot(2, None), WorldUpdate::SyncDone]);
    let ClientMessage::FoundCity { request, slot: 2, name } = guest.next().await else { panic!("expected a city") };
    assert_eq!(name, "Nova Roma");
    guest.world(vec![slot(2, Some(10)), city(10, 2, ACCOUNT)]);
    guest.reply(request as i32, Ok(ReplyValue::CityFounded(10)));

    let mut stage = guest.let_in(StreamKey::City(10)).await;
    stage.advance(&mut guest, 10, &[]);
    stage.send_snapshot(&mut guest);
    let ClientMessage::Command { seq: 1, input } = guest.next().await else { panic!("expected a command") };
    assert_eq!(input, SimInput::new(kinds::CMD_LEGION_MOVE, 1, vec![1, -2, i32::MAX]));
    stage.advance(&mut guest, 10, &[input, SimInput::new(3, 0, vec![i32::MIN; MAX_ARGS])]);
    stage.advance_with_hash(&mut guest, 10);
    let report = ClientMessage::HashReport { tick: stage.sim.tick, hash: stage.sim.hash() };
    assert_eq!(guest.next().await, report);
    // it damages its city at tick 1050
    stage.advance_with_hash(&mut guest, 40);
    assert!(matches!(guest.next().await, ClientMessage::HashReport { .. }));
    assert_eq!(guest.next().await, ClientMessage::Resync);
    stage.announce_snapshot(&mut guest);
    stage.send_snapshot(&mut guest);
    stage.advance_with_hash(&mut guest, 10);
    let report = ClientMessage::HashReport { tick: stage.sim.tick, hash: stage.sim.hash() };
    assert_eq!(guest.next().await, report);
    guest.send(ServerMessage::StreamClosed { stream: stage.key, reason: CloseReason::Besieged(5) });

    guest.vanish().await;
    let mut guest = Guest::login(&server).await;
    guest.send(ServerMessage::Goodbye { reason: GoodbyeReason::Replaced, detail: "from elsewhere".into() });
    drop(guest);

    let output = soon(child).await.unwrap().unwrap();
    let expected = format!(
        "fingerprint {}\nserver Test empire, quic 1\nslot 2 10 20 1 0 82 Land 2\ncity 10 City 10 of Player 1\n\
         besieged in 5 at tick {}, state {:016x}, 2 snapshots, 1 desyncs\nthe end: from elsewhere\n",
        fingerprint(&server.key),
        stage.sim.tick,
        stage.sim.state,
    );
    assert_eq!(String::from_utf8_lossy(&output.stdout), expected);
    assert!(output.status.success(), "{:?} {}", output.status, String::from_utf8_lossy(&output.stderr));
    assert!(data_dir.join("player.key").exists());
}
