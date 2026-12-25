//! The types of `net.h` and `sim_types.h`, field by field. `tests/abi.rs` compares them with the headers.

use claudius_protocol::{BlockadeEnd, CloseReason, GoodbyeReason, HelpEnd, Mission, RequestError};
use std::ffi::c_char;

pub const NAME_SIZE: usize = 132;
pub const TEXT_SIZE: usize = 1204;
pub const SIM_MAX_ARGS: usize = 16;

pub type Name = [u8; NAME_SIZE];

#[repr(i32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Offline = 0,
    Connecting,
    ConfirmServer,
    LoggingIn,
    Online,
    Failed,
}

#[repr(i32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ErrorCode {
    None = 0,
    BadAddress,
    Unreachable,
    ServerChanged,
    UpdateNeeded,
    NameInvalid,
    NameTaken,
    ServerFull,
    Replaced,
    Kicked,
    Lost,
}

impl From<GoodbyeReason> for ErrorCode {
    fn from(reason: GoodbyeReason) -> Self {
        match reason {
            GoodbyeReason::ProtocolMismatch | GoodbyeReason::SimulationMismatch => ErrorCode::UpdateNeeded,
            GoodbyeReason::NameInvalid => ErrorCode::NameInvalid,
            GoodbyeReason::NameTaken => ErrorCode::NameTaken,
            GoodbyeReason::ServerFull => ErrorCode::ServerFull,
            GoodbyeReason::Replaced => ErrorCode::Replaced,
            GoodbyeReason::BadSignature | GoodbyeReason::Misbehaving => ErrorCode::Kicked,
            GoodbyeReason::TooSlow | GoodbyeReason::ShuttingDown => ErrorCode::Lost,
        }
    }
}

#[repr(i32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EventType {
    None = 0,
    StateChanged,
    WorldChanged,
    Reply,
    Snapshot,
    CommandRefused,
    StreamClosed,
    Chat,
    ArmyApproaching,
    SiegeStarted,
    BattleOver,
    TradeDone,
    WarehousesFull,
    ServerRestart,
    TradeFailed,
    ArmyTooSmall,
    FleetApproaching,
    FleetUnpaid,
    BlockadeStarted,
    BlockadeOver,
    CargoHeld,
    SeaBattle,
    Away,
    Goals,
    Society,
    Help,
    Works,
    CargoLost,
    CargoSacked,
    News,
    PanelIgnored,
    Prize,
}

#[repr(i32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReplyCode {
    Ok = 0,
    NotFound,
    NotYours,
    Taken,
    Invalid,
    NoMoney,
    NoGoods,
    QuotaExceeded,
    LimitReached,
    RateLimited,
    Shielded,
    Besieged,
    NoLegions,
    Cooldown,
    NotInCity,
    Refused,
    Internal,
    NoCoast,
    Truce,
    AtPeace,
    Neighbour,
    NotAllied,
    CampFull,
    EmpireQuotaExceeded,
    /// Ours: the server would not understand the request.
    RealmTooOld,
}

impl From<RequestError> for ReplyCode {
    fn from(error: RequestError) -> Self {
        match error {
            RequestError::NotFound => ReplyCode::NotFound,
            RequestError::NotYours => ReplyCode::NotYours,
            RequestError::Taken => ReplyCode::Taken,
            RequestError::Invalid => ReplyCode::Invalid,
            RequestError::NoMoney => ReplyCode::NoMoney,
            RequestError::NoGoods => ReplyCode::NoGoods,
            RequestError::QuotaExceeded => ReplyCode::QuotaExceeded,
            RequestError::LimitReached => ReplyCode::LimitReached,
            RequestError::RateLimited => ReplyCode::RateLimited,
            RequestError::Shielded => ReplyCode::Shielded,
            RequestError::Besieged => ReplyCode::Besieged,
            RequestError::NoLegions => ReplyCode::NoLegions,
            RequestError::Cooldown => ReplyCode::Cooldown,
            RequestError::NotInCity => ReplyCode::NotInCity,
            RequestError::Refused => ReplyCode::Refused,
            RequestError::Internal => ReplyCode::Internal,
            RequestError::NoCoast => ReplyCode::NoCoast,
            RequestError::Truce => ReplyCode::Truce,
            RequestError::AtPeace => ReplyCode::AtPeace,
            RequestError::Neighbour => ReplyCode::Neighbour,
            RequestError::NotAllied => ReplyCode::NotAllied,
            RequestError::CampFull => ReplyCode::CampFull,
            RequestError::EmpireQuotaExceeded => ReplyCode::EmpireQuotaExceeded,
        }
    }
}

#[repr(i32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CloseCode {
    Left = 0,
    Besieged,
    BattleOver,
    ServerError,
    Idle,
}

impl From<CloseReason> for CloseCode {
    fn from(reason: CloseReason) -> Self {
        match reason {
            CloseReason::Left => CloseCode::Left,
            CloseReason::Besieged(_) => CloseCode::Besieged,
            CloseReason::BattleOver => CloseCode::BattleOver,
            CloseReason::ServerError => CloseCode::ServerError,
            CloseReason::Idle => CloseCode::Idle,
        }
    }
}

#[repr(i32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MarchStateCode {
    Mobilizing = 0,
    Marching,
    Waiting,
    Fighting,
    Returning,
    Stationed,
    Camped,
}

#[repr(i32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MissionCode {
    Siege = 0,
    Blockade,
    Escort,
    Reinforce,
}

impl From<Mission> for MissionCode {
    fn from(mission: Mission) -> Self {
        match mission {
            Mission::Siege => MissionCode::Siege,
            Mission::Blockade => MissionCode::Blockade,
            Mission::Escort => MissionCode::Escort,
            Mission::Reinforce => MissionCode::Reinforce,
        }
    }
}

#[repr(i32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlockadeEndCode {
    TimeOver = 0,
    Recalled,
    Broken,
    Defeated,
    Shielded,
}

impl From<BlockadeEnd> for BlockadeEndCode {
    fn from(reason: BlockadeEnd) -> Self {
        match reason {
            BlockadeEnd::TimeOver => BlockadeEndCode::TimeOver,
            BlockadeEnd::Recalled => BlockadeEndCode::Recalled,
            BlockadeEnd::Broken => BlockadeEndCode::Broken,
            BlockadeEnd::Defeated => BlockadeEndCode::Defeated,
            BlockadeEnd::Shielded => BlockadeEndCode::Shielded,
        }
    }
}

/// `cn_help_event`
#[repr(i32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HelpEvent {
    Coming = 0,
    Arrived,
    Left,
    Changed,
    Won,
    Lost,
}

/// `cn_help_end`
#[repr(i32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HelpEndCode {
    Recalled = 0,
    SentHome,
    NoAlliance,
}

impl From<HelpEnd> for HelpEndCode {
    fn from(reason: HelpEnd) -> Self {
        match reason {
            HelpEnd::Recalled => HelpEndCode::Recalled,
            HelpEnd::SentHome => HelpEndCode::SentHome,
            HelpEnd::NoAlliance => HelpEndCode::NoAlliance,
        }
    }
}

/// `cn_goal_event`
#[repr(i32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GoalEvent {
    SeasonOver = 0,
    Fulfilled,
    Title,
}

/// `cn_work_event`
#[repr(i32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WorkEvent {
    StageBegins = 0,
    StageDone,
    Given,
    Missing,
}

pub const SIDE_BUY: i32 = 0;
pub const SIDE_SELL: i32 = 1;

pub const FACTION_NONE: i32 = 0;
pub const FACTION_CITY: i32 = 1;
pub const FACTION_ATTACKER: i32 = 2;
pub const FACTION_ALLY: i32 = 3;

#[repr(C)]
#[derive(Clone, Copy)]
pub struct CnEvent {
    pub kind: i32,
    pub request: i32,
    pub value: i32,
    pub resource: i32,
    pub side: i32,
    pub extra: i32,
    pub id: i64,
    pub city: i64,
    pub time: i64,
    pub data: *const u8,
    pub size: u64,
    pub name: Name,
    pub text: [u8; TEXT_SIZE],
}

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CnSlot {
    pub id: i32,
    pub x: i32,
    pub y: i32,
    pub coastal: i32,
    pub city: i64,
    pub produces: i64,
    pub name: Name,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CnCity {
    pub id: i64,
    pub slot: i32,
    pub mine: i32,
    pub online: i32,
    pub population: i32,
    pub shield_until: i64,
    pub siege_window_start: i32,
    pub siege_window_minutes: i32,
    pub escrow: i64,
    pub truce_until: i64,
    pub blockade_soldiers: i32,
    pub neighbour: i32,
    pub allied_legions: i32,
    pub allied_soldiers: i32,
    pub outside: i32,
    pub name: Name,
    pub owner: Name,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CnOrder {
    pub id: i64,
    pub city: i64,
    pub mine: i32,
    pub side: i32,
    pub resource: i32,
    pub remaining: i32,
    pub unit_price: i32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CnShipment {
    pub id: i64,
    pub from: i64,
    pub to: i64,
    pub resource: i32,
    pub quantity: i32,
    pub by_sea: i32,
    pub departed: i64,
    pub arrives: i64,
    pub held_until: i64,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CnMarch {
    pub id: i64,
    pub from: i64,
    pub to: i64,
    pub mine: i32,
    pub state: i32,
    pub soldiers: i32,
    pub battle: i64,
    pub departed: i64,
    pub arrives: i64,
    pub demand: i32,
    pub mission: i32,
    pub until: i64,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CnBlockade {
    pub id: i64,
    pub port: i64,
    pub from: i64,
    pub soldiers: i32,
    pub started: i64,
    pub ends: i64,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CnTribute {
    pub id: i64,
    pub from: i64,
    pub to: i64,
    pub resource: i32,
    pub percent: i32,
    pub months: i32,
    pub until: i64,
}

#[repr(i32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PeaceCode {
    None = 0,
    Ending,
    Pact,
    Allied,
}

#[repr(i32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SocietyNoticeCode {
    PactOffered = 0,
    PactMade,
    PactEnding,
    PactOver,
    Invited,
    Declined,
    MemberJoined,
    MemberLeft,
    Removed,
    Founder,
    Message,
    GoodsLeft,
    GoodsArrived,
    GoodsMissing,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CnGovernor {
    pub account: i64,
    pub city: i64,
    pub alliance: i64,
    pub peace_ends: i64,
    pub last_message: i64,
    pub offer_to_me: i64,
    pub offer_by_me: i64,
    pub invitation_to_me: i64,
    pub invitation_by_me: i64,
    pub is_me: i32,
    pub peace: i32,
    pub online: i32,
    pub population: i32,
    pub silenced: i32,
    pub unread: i32,
    pub name: Name,
    pub alliance_name: Name,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CnAlliance {
    pub id: i64,
    pub founder: i64,
    pub mine: i32,
    pub members: i32,
    pub name: Name,
    pub founder_name: Name,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CnMessage {
    pub id: i64,
    pub author: i64,
    pub time: i64,
    pub mine: i32,
    pub author_name: Name,
    pub text: [u8; TEXT_SIZE],
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CnSociety {
    pub alliance: i64,
    pub peace_notice: i64,
    pub last_alliance_message: i64,
    pub is_founder: i32,
    pub waiting: i32,
    pub unread: i32,
    pub unread_alliance: i32,
    pub max_members: i32,
    pub goods_left: i32,
    pub goods_left_to_allies: i32,
    pub largest_shipment: i32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CnPrice {
    pub resource: i32,
    pub sells_at: i32,
    pub buys_at: i32,
    pub last_price: i32,
    pub last_at: i64,
    pub points: i32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CnPricePoint {
    pub at: i64,
    pub sells_at: i32,
    pub buys_at: i32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CnNews {
    pub id: i64,
    pub resource: i32,
    pub percent: i32,
    pub starts: i64,
    pub ends: i64,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CnOutside {
    pub city: i64,
    pub resource: i32,
    pub loads: i32,
    pub loses: i32,
    pub loses_at: i64,
}

/// `cn_rule_state` is `RuleState` of the protocol.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CnTradeRule {
    pub city: i64,
    pub resource: i32,
    pub side: i32,
    pub unit_price: i32,
    pub amount: i32,
    pub state: i32,
    pub loads: i32,
    pub denarii: i64,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CnRuleLimits {
    pub city: i64,
    pub budget: i32,
    pub is_paused: i32,
    pub spent: i64,
    pub treasury: i32,
}

/// `cn_missed_kind` is `MissedKind` of the protocol.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CnMissed {
    pub kind: i32,
    pub resource: i32,
    pub city: i64,
    pub battle: i64,
    pub times: i32,
    pub quantity: i64,
    pub denarii: i64,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CnAway {
    pub city: i64,
    pub since: i64,
    pub tick: u32,
    pub population: i32,
    pub treasury: i32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CnBattle {
    pub id: i64,
    pub city: i64,
    pub march: i64,
    pub my_faction: i32,
    pub is_over: i32,
    pub started: i64,
    pub ends: i64,
    pub attacker_won: i32,
    pub reason: i32,
    pub attacker_losses: i32,
    pub defender_losses: i32,
    pub ally_losses: i32,
    pub buildings_destroyed: i32,
    pub loot: [i32; claudius_protocol::MAX_RESOURCES],
}

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CnHelper {
    pub city: i64,
    pub mine: i32,
    pub first_legion: i32,
    pub legions: i32,
    pub soldiers: i32,
    pub losses: i32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CnRomeQuota {
    pub resource: i32,
    pub buys_at: i32,
    pub sells_at: i32,
    pub buys_left: i32,
    pub sells_left: i32,
    pub lowest_price: i32,
    pub highest_price: i32,
    pub hidden_above: i32,
    pub renews: i64,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CnRomePart {
    pub buys: i32,
    pub sells: i32,
    pub buys_left: i32,
    pub sells_left: i32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CnStats {
    pub rtt_ms: i32,
    pub is_quic: i32,
    pub buffered_ticks: i32,
    pub desyncs: i32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CnGoals {
    pub season: i32,
    pub ends: i64,
    pub season_glory: i64,
    pub total_glory: i64,
}

/// `cn_request_kind` is `RequestKind` of the protocol.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CnRomanRequest {
    pub id: i64,
    pub city: i64,
    pub kind: i32,
    pub resource: i32,
    pub target: i32,
    pub progress: i32,
    pub denarii: i32,
    pub glory: i32,
    pub step: i32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CnRequestsState {
    pub city: i64,
    pub next: i64,
    pub exchange: i64,
    pub paid: i32,
    pub most: i32,
}

/// `cn_ranking` is `Ranking` of the protocol.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CnStanding {
    pub ranking: i32,
    pub place: i32,
    pub mine: i32,
    pub value: i64,
    pub name: Name,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CnTitle {
    pub season: i32,
    pub ranking: i32,
    pub place: i32,
    pub mine: i32,
    pub value: i64,
    pub name: Name,
}

/// `cn_work_kind` is `WorkKind` of the protocol.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CnWork {
    pub season: i32,
    pub kind: i32,
    pub x: i32,
    pub y: i32,
    pub stage: i32,
    pub stages: i32,
    pub opens: i64,
    pub limited_until: i64,
    pub ends: i64,
    pub my_value: i64,
    pub builder_from: i64,
    pub stage_percent: i32,
    pub place: Name,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CnWorkNeed {
    pub resource: i32,
    pub asked: i32,
    pub given: i32,
    pub most: i32,
    pub mine: i32,
    pub on_way: i32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CnWorkBoon {
    pub kind: i32,
    pub percent: i32,
    pub until: i64,
}

/// `CN_WORK_BUILDERS`
pub const WORK_BUILDERS: usize = 3;

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CnMonument {
    pub season: i32,
    pub kind: i32,
    pub x: i32,
    pub y: i32,
    pub stages_done: i32,
    pub stages: i32,
    pub place: Name,
    pub builders: [Name; WORK_BUILDERS],
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CnGarrison {
    pub legions: i32,
    pub soldiers: i32,
    pub towers: i32,
    pub has_walls: i32,
    pub loot: i32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CnLootLeft {
    pub loot: i32,
    pub whole: i32,
    pub whole_at: i64,
}

/// `sim_input`
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RawInput {
    pub kind: u16,
    pub faction: u8,
    pub argc: u8,
    pub args: [i32; SIM_MAX_ARGS],
}

/// `const char *`
pub type CStr = *const c_char;

/// `cu_state`.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UpdateState {
    Idle,
    Checking,
    Latest,
    Available,
    Downloading,
    Installing,
    Ready,
    Failed,
}

/// `cu_error`.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UpdateError {
    None,
    Network,
    Damaged,
    MoveTheGame,
    DiskFull,
    File,
    NotPossible,
}

// ---------------------------------------------------------------- panels

pub const PANEL_NAME_SIZE: usize = claudius_protocol::MAX_PANEL_NAME + 1;
/// Of the letters that a panel can have none takes more than two bytes.
pub const PANEL_TEXT_SIZE: usize = 2 * claudius_protocol::MAX_PANEL_PARAGRAPH + 4;

#[repr(i32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Language {
    English = 0,
    Spanish,
    Portuguese,
}

impl From<i32> for Language {
    fn from(language: i32) -> Self {
        [Language::Spanish, Language::Portuguese]
            .into_iter()
            .find(|known| *known as i32 == language)
            .unwrap_or(Language::English)
    }
}

#[repr(i32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PanelPartKind {
    Paragraph = 0,
    Product,
    Bar,
    Row,
    Number,
}

#[repr(i32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PanelActCode {
    Close = 0,
    Open,
    Ask,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CnPanel {
    pub content: i64,
    pub num_parts: i32,
    pub num_buttons: i32,
    pub name: [u8; PANEL_NAME_SIZE],
    pub title: [u8; PANEL_TEXT_SIZE],
}

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CnPanelPart {
    pub kind: i32,
    pub resource: i32,
    pub value: i32,
    pub min: i32,
    pub max: i32,
    pub step: i32,
    pub name: [u8; PANEL_NAME_SIZE],
    pub text: [u8; PANEL_TEXT_SIZE],
    pub right: [u8; PANEL_TEXT_SIZE],
}

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CnPanelButton {
    pub act: i32,
    pub screen: i32,
    pub name: [u8; PANEL_NAME_SIZE],
    pub text: [u8; PANEL_TEXT_SIZE],
    pub why_not: [u8; PANEL_TEXT_SIZE],
}

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CnPanelNumber {
    pub value: i32,
    pub name: [u8; PANEL_NAME_SIZE],
}
