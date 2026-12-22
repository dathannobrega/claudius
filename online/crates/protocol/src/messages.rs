use crate::codec::{Limits, Validate};
use crate::sim::SimInput;
use crate::Resource;
use serde::{Deserialize, Serialize};

pub type AccountId = i64;
pub type CityId = i64;
pub type SlotId = i32;
pub type OrderId = i64;
pub type ShipmentId = i64;
pub type MarchId = i64;
pub type BattleId = i64;
pub type TributeId = i64;
/// Milliseconds since the Unix epoch, on the server's clock.
pub type Millis = i64;

pub const MAX_NAME: usize = 32;
pub const MAX_CHAT: usize = 300;
/// An army that leaves with fewer turns back at once: a siege stops the life of a city, nobody gets that for a handful of men.
pub const MIN_ARMY_SOLDIERS: i32 = 10;

/// Text that the player types: visible characters only.
pub fn is_valid_name(name: &str) -> bool {
    let length = name.chars().count();
    (3..=MAX_NAME).contains(&length) && name.trim() == name && !name.chars().any(char::is_control)
}

// ---------------------------------------------------------------- client -> server

/// First message of a connection. The account is the public key; there is no password.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Hello {
    pub protocol: u16,
    /// Identity of the client's simulation, see `sim_build_id()`.
    pub sim_build: String,
    pub public_key: [u8; 32],
    /// Name for a new account, ignored for an existing one.
    pub name: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ClientMessage {
    Hello(Hello),
    /// Ed25519 signature over [`auth_transcript`], in two halves because serde stops at arrays of 32.
    Auth {
        signature: ([u8; 32], [u8; 32]),
    },
    /// Every request that expects an answer carries a `request` number echoed in [`ServerMessage::Reply`].
    FoundCity {
        request: u32,
        slot: SlotId,
        name: String,
    },
    /// Starts receiving the city: a snapshot on a bulk stream and then turns.
    EnterCity {
        request: u32,
        city: CityId,
    },
    LeaveCity,
    /// Input for the city or battle the client is in. `seq` grows by one per command and is echoed in the turn.
    Command {
        seq: u32,
        input: SimInput,
    },
    /// The client's copy diverged, or its hash did not match.
    Resync,
    /// Answer to a turn that carried a hash.
    HashReport {
        tick: u32,
        hash: u64,
    },

    PlaceOrder {
        request: u32,
        city: CityId,
        side: Side,
        resource: Resource,
        quantity: i32,
        unit_price: i32,
    },
    CancelOrder {
        request: u32,
        order: OrderId,
    },
    /// Trades with Rome at its fixed price, within the monthly quota.
    TradeWithRome {
        request: u32,
        city: CityId,
        side: Side,
        resource: Resource,
        quantity: i32,
    },

    SendMarch {
        request: u32,
        from: CityId,
        to: CityId,
        formations: Vec<i32>,
        /// What the war is for: if the attacker wins, a part of what the city produces of this resource is his for some
        /// time. It must be something that the land gives. `None` to be content with the loot.
        demand: Option<Resource>,
    },
    /// Turns the march around while it is still on the road.
    RecallMarch {
        request: u32,
        march: MarchId,
    },
    /// Joins a battle as the side that the account belongs to. Same flow as `EnterCity`.
    EnterBattle {
        request: u32,
        battle: BattleId,
    },
    /// Daily hours, in UTC, in which the city may be besieged.
    SetSiegeWindow {
        request: u32,
        city: CityId,
        start_minute: u16,
    },

    Chat {
        text: String,
    },
    Ping {
        nonce: u32,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Side {
    Buy,
    Sell,
}

// ---------------------------------------------------------------- server -> client

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ServerMessage {
    Challenge {
        nonce: [u8; 32],
    },
    Welcome(Welcome),
    /// The connection ends after this message.
    Goodbye {
        reason: GoodbyeReason,
        detail: String,
    },
    Reply {
        request: u32,
        result: Result<ReplyValue, RequestError>,
    },

    /// A snapshot is on its way on a bulk stream. Turns that arrive meanwhile must be kept, they start at `tick`.
    SnapshotComing {
        stream: StreamKey,
        tick: u32,
        bulk: u32,
    },
    Turn(Turn),
    /// Why a command of this client did nothing. Accepted commands are only seen in the turns.
    CommandRefused {
        seq: u32,
        reason: RequestError,
    },
    /// The city or battle stopped: no more turns will come.
    StreamClosed {
        stream: StreamKey,
        reason: CloseReason,
    },

    World(Vec<WorldUpdate>),
    Notice(Notice),
    /// Comes before the city that the player enters, if he was away.
    Away(Away),
    Chat {
        from: String,
        text: String,
        at: Millis,
    },
    Pong {
        nonce: u32,
        server_time: Millis,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Welcome {
    pub account: AccountId,
    pub name: String,
    pub server_name: String,
    pub server_time: Millis,
    pub cities: Vec<CityId>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum GoodbyeReason {
    ProtocolMismatch,
    /// The simulations differ: the client must be updated.
    SimulationMismatch,
    BadSignature,
    NameInvalid,
    NameTaken,
    ServerFull,
    /// The account connected from somewhere else.
    Replaced,
    TooSlow,
    Misbehaving,
    ShuttingDown,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum StreamKey {
    City(CityId),
    Battle(BattleId),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum CloseReason {
    Left,
    /// The city is under siege: enter the battle instead.
    Besieged(BattleId),
    BattleOver,
    ServerError,
}

/// Permission to simulate up to and including `until`. Inputs of tick T are applied, in order, right before simulating T.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Turn {
    /// First tick covered. Always the previous `until` + 1, so a gap is detectable.
    pub from: u32,
    pub until: u32,
    pub inputs: Vec<TurnInput>,
    /// State hash of the server right after simulating the given tick.
    pub hash: Option<(u32, u64)>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TurnInput {
    pub tick: u32,
    pub input: SimInput,
    /// `seq` of the command, if it came from the receiver of this message.
    pub own_seq: Option<u32>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ReplyValue {
    Done,
    CityFounded(CityId),
    OrderPlaced(OrderId),
    MarchSent(MarchId),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, thiserror::Error)]
pub enum RequestError {
    #[error("not found")]
    NotFound,
    #[error("not yours")]
    NotYours,
    #[error("already taken")]
    Taken,
    #[error("invalid request")]
    Invalid,
    #[error("not enough denarii")]
    NoMoney,
    #[error("not enough goods in the warehouses")]
    NoGoods,
    #[error("monthly quota of Rome is used up")]
    QuotaExceeded,
    #[error("too many")]
    LimitReached,
    #[error("too fast, slow down")]
    RateLimited,
    #[error("the city is protected")]
    Shielded,
    #[error("the city is under siege")]
    Besieged,
    #[error("the legions are not available")]
    NoLegions,
    #[error("can be changed only once a week")]
    Cooldown,
    #[error("enter the city first")]
    NotInCity,
    #[error("refused by the rules of the game")]
    Refused,
    #[error("server error, try again")]
    Internal,
}

// ---------------------------------------------------------------- shared state of the empire

/// Upserts and removals. After `Welcome` the server sends the whole world this way, ending with `SyncDone`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum WorldUpdate {
    Slot(Slot),
    City(City),
    Order(Order),
    OrderGone(OrderId),
    Shipment(Shipment),
    ShipmentGone(ShipmentId),
    March(March),
    MarchGone(MarchId),
    Battle(Battle),
    BattleGone(BattleId),
    Rome(RomeQuota),
    /// Denarii of the city held in escrow by its open buy orders.
    Escrow {
        city: CityId,
        denarii: i64,
    },
    SyncDone,
    /// Everybody knows who pays whom.
    Tribute(Tribute),
    TributeGone(TributeId),
}

/// A place in the empire where a city can be founded.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Slot {
    pub id: SlotId,
    pub name: String,
    /// Position on the empire map, in thousandths of its width and height.
    pub x: u16,
    pub y: u16,
    /// Raw materials of the land.
    pub produces: Vec<Resource>,
    pub coastal: bool,
    pub city: Option<CityId>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct City {
    pub id: CityId,
    pub slot: SlotId,
    pub name: String,
    pub owner: AccountId,
    pub owner_name: String,
    pub population: i32,
    pub online: bool,
    pub shield_until: Option<Millis>,
    /// Start of the daily siege window, in minutes after midnight UTC.
    pub siege_window_start: u16,
    pub siege_window_minutes: u16,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Order {
    pub id: OrderId,
    pub city: CityId,
    pub side: Side,
    pub resource: Resource,
    pub remaining: i32,
    pub unit_price: i32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Shipment {
    pub id: ShipmentId,
    /// `None` when it comes from or goes to Rome.
    pub from: Option<CityId>,
    pub to: Option<CityId>,
    pub resource: Resource,
    pub quantity: i32,
    pub by_sea: bool,
    pub departed: Millis,
    pub arrives: Millis,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct March {
    pub id: MarchId,
    pub owner: AccountId,
    pub from: CityId,
    pub to: CityId,
    pub state: MarchState,
    pub soldiers: i32,
    pub departed: Millis,
    pub arrives: Millis,
    /// See [`ClientMessage::SendMarch`].
    pub demand: Option<Resource>,
}

/// A part of what the land of a city that lost a war produces goes to the winner, for some time.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tribute {
    pub id: TributeId,
    pub from: CityId,
    pub to: CityId,
    pub resource: Resource,
    pub percent: i32,
    /// What is left, in months of the city that pays. It has none while it sleeps.
    pub months: i32,
    /// It ends then in any case.
    pub until: Millis,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum MarchState {
    /// The legions are still leaving the city.
    Mobilizing,
    Marching,
    /// Camped outside, waiting for the siege window to open.
    Waiting,
    Fighting(BattleId),
    Returning,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Battle {
    pub id: BattleId,
    pub march: MarchId,
    pub attacker: AccountId,
    pub defender: AccountId,
    pub city: CityId,
    pub started: Millis,
    pub ends: Millis,
    pub outcome: Option<BattleOutcome>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BattleOutcome {
    pub attacker_won: bool,
    /// `SIM_BATTLE_END_*`
    pub reason: i32,
    pub attacker_losses: i32,
    pub defender_losses: i32,
    pub buildings_destroyed: i32,
    /// Resource 0 is denarii.
    pub loot: Vec<(Resource, i32)>,
}

/// What Rome still buys and sells this month.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RomeQuota {
    pub resource: Resource,
    pub buys_at: i32,
    pub sells_at: i32,
    pub buys_left: i32,
    pub sells_left: i32,
    pub renews: Millis,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Notice {
    /// Scouts saw an army coming.
    ArmyApproaching {
        march: MarchId,
        city: CityId,
        arrives: Millis,
        soldiers: i32,
    },
    SiegeStarted {
        battle: BattleId,
        city: CityId,
    },
    BattleOver {
        battle: BattleId,
        city: CityId,
        outcome: BattleOutcome,
    },
    TradeDone {
        city: CityId,
        side: Side,
        resource: Resource,
        quantity: i32,
        unit_price: i32,
    },
    /// The goods arrived but the warehouses are full. They wait at the gates.
    WarehousesFull {
        city: CityId,
        resource: Resource,
        waiting: i32,
    },
    ServerRestart {
        at: Millis,
    },
    /// An order or a trade with Rome came to nothing: the city did not have the denarii (`NoMoney`) or the goods
    /// (`NoGoods`). The request itself was already answered.
    TradeFailed {
        city: CityId,
        side: Side,
        resource: Resource,
        quantity: i32,
        reason: RequestError,
    },
    /// Of the legions that were called fewer than [`MIN_ARMY_SOLDIERS`] left the city, or nobody. They go home at once, and
    /// the other city does not hear about it. `city` is the one that they were sent to.
    ArmyTooSmall {
        march: MarchId,
        city: CityId,
        soldiers: i32,
    },
}

/// What a player finds when he comes back to a city.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Away {
    pub city: CityId,
    /// When the city noticed that he had left. `None` if it did not, and then the rest says nothing about that moment.
    pub since: Option<Millis>,
    pub tick: u32,
    pub population: i32,
    pub treasury: i32,
    /// Notices that he would have got if he had been connected, added up.
    pub missed: Vec<Missed>,
}

/// Everything of one kind that happened with a resource, or one battle. What is not said below is 0.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Missed {
    pub kind: MissedKind,
    pub city: CityId,
    pub resource: Resource,
    pub battle: BattleId,
    pub times: i32,
    pub quantity: i64,
    pub denarii: i64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum MissedKind {
    /// Loads and denarii.
    Bought,
    Sold,
    /// Loads that were not bought because there were no denarii, or not sold because they were not there.
    NoMoney,
    NoGoods,
    /// Loads that waited at the gates the last time.
    WarehousesFull,
    /// Loads that left for the city that collects it, or that are coming.
    TributePaid,
    TributeReceived,
    /// Of his own legions. `city` is the other side, as in the next ones. Soldiers that fell, and denarii of the loot.
    AttackWon,
    AttackLost,
    DefenceWon,
    DefenceLost,
    /// The army turned back. Soldiers.
    ArmyTooSmall,
}

impl MissedKind {
    pub const ALL: [MissedKind; 12] = [
        MissedKind::Bought,
        MissedKind::Sold,
        MissedKind::NoMoney,
        MissedKind::NoGoods,
        MissedKind::WarehousesFull,
        MissedKind::TributePaid,
        MissedKind::TributeReceived,
        MissedKind::AttackWon,
        MissedKind::AttackLost,
        MissedKind::DefenceWon,
        MissedKind::DefenceLost,
        MissedKind::ArmyTooSmall,
    ];
}

/// Bytes signed by the client: bound to this server and to this connection's challenge.
pub fn auth_transcript(nonce: &[u8; 32], server_spki_sha256: &[u8; 32], public_key: &[u8; 32]) -> Vec<u8> {
    let mut bytes = b"claudius auth v1\0".to_vec();
    bytes.extend_from_slice(nonce);
    bytes.extend_from_slice(server_spki_sha256);
    bytes.extend_from_slice(public_key);
    bytes
}

impl Validate for ClientMessage {
    fn validate(&self, limits: &mut Limits) {
        match self {
            ClientMessage::Hello(hello) => {
                limits.at_most(hello.name.len(), MAX_NAME * 4);
                limits.at_most(hello.sim_build.len(), 64);
            }
            ClientMessage::FoundCity { name, .. } => limits.at_most(name.len(), MAX_NAME * 4),
            ClientMessage::Command { input, .. } => limits.at_most(input.args.len(), crate::MAX_ARGS),
            ClientMessage::SendMarch { formations, .. } => limits.at_most(formations.len(), 20),
            ClientMessage::Chat { text } => limits.at_most(text.len(), MAX_CHAT * 4),
            _ => {}
        }
    }
}

impl Validate for ServerMessage {
    fn validate(&self, limits: &mut Limits) {
        if let ServerMessage::Turn(turn) = self {
            for entry in &turn.inputs {
                limits.at_most(entry.input.args.len(), crate::MAX_ARGS);
            }
        }
    }
}
