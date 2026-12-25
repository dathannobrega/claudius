use crate::codec::{Limits, Validate};
use crate::sim::SimInput;
use crate::{
    GoalNotice, GoalRequest, GoalUpdate, PanelRequest, Resource, RuleRequest, RuleUpdate, SealedPanel, SocietyNotice,
    SocietyRequest, SocietyUpdate, WorkNotice, WorkRequest, WorkUpdate,
};
use serde::{Deserialize, Serialize};

pub type AccountId = i64;
pub type CityId = i64;
pub type SlotId = i32;
pub type OrderId = i64;
pub type ShipmentId = i64;
pub type MarchId = i64;
pub type BattleId = i64;
pub type TributeId = i64;
pub type BlockadeId = i64;
pub type NewsId = i64;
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
///
/// It never changes, and neither does [`ServerMessage::Goodbye`]: whoever is too old has to hear that, and not that it misbehaves.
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
    /// Turns the march around while it is still on the road. A fleet leaves the port where it is, and legions the camp in the
    /// city of an ally. The governor of that city can send them home in the same way.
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
    /// Legions on ships, to a port. The mission is not a siege. The answer is `MarchSent`: a fleet is a march by sea.
    SendFleet {
        request: u32,
        from: CityId,
        to: CityId,
        formations: Vec<i32>,
        mission: Mission,
    },
    Society {
        request: u32,
        what: SocietyRequest,
    },
    Goals {
        request: u32,
        what: GoalRequest,
    },
    /// Legions that camp in the city of an ally until somebody calls them back, and help to defend it. The answer is
    /// `MarchSent`.
    Reinforce {
        request: u32,
        from: CityId,
        to: CityId,
        formations: Vec<i32>,
    },
    Works {
        request: u32,
        what: WorkRequest,
    },
    /// Rules with which a city buys and sells by itself. The answer is `Done`.
    TradeRules {
        request: u32,
        what: RuleRequest,
    },
    Panel {
        request: u32,
        what: PanelRequest,
    },
}

/// What an army is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Mission {
    Siege,
    /// A fleet that closes the port of somebody else.
    Blockade,
    /// A fleet that keeps a port open, the own one or that of a friend.
    Escort,
    /// Legions that help to defend the city of an ally.
    Reinforce,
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
        /// Of the server. The game knows from it what it cannot ask for.
        protocol: u16,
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
    /// The player did nothing for so long that the city goes on as if nobody were there.
    Idle,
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
    #[error("only between cities with a coast")]
    NoCoast,
    #[error("the port was closed not long ago, nobody can close it again yet")]
    Truce,
    #[error("there is peace between both players")]
    AtPeace,
    #[error("not with a city that Rome governs")]
    Neighbour,
    #[error("only for the city of an ally")]
    NotAllied,
    #[error("no more legions of allies fit in the city")]
    CampFull,
    /// Of Rome, for the whole empire. `QuotaExceeded` is about the part of one city.
    #[error("the empire has used up what Rome trades")]
    EmpireQuotaExceeded,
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
    /// Everybody knows which ports are closed.
    Blockade(Blockade),
    BlockadeGone(BlockadeId),
    /// Denarii for each legion of a fleet, by its mission. They never change while the server runs.
    FleetCosts {
        blockade: i32,
        escort: i32,
    },
    Goals(GoalUpdate),
    Society(SocietyUpdate),
    /// What defends the cities of the server, by their strength from 1 on. They never change while the server runs.
    Garrisons(Vec<Garrison>),
    /// What a city of the player has taken from its part of a [`RomeQuota`], see there.
    RomeUsed(RomeUsed),
    Works(WorkUpdate),
    /// More points for the end of the graph of a good. When connecting it is the whole graph.
    Price(Price),
    LastTrade(LastTrade),
    News(News),
    NewsGone(NewsId),
    /// Goods that did not fit in a city, for its governor.
    Outside(Outside),
    /// All those goods together, for everybody: whoever wins a siege finds them outside of the walls.
    OutsideTotal {
        city: CityId,
        loads: i32,
    },
    TradeRules(RuleUpdate),
    /// A window that the server describes. When connecting come all that there are.
    Panel(SealedPanel),
    /// Only for whoever beat that city not long ago. Of the others every victory gives all the loot of its [`Garrison`].
    LootLeft(LootLeft),
}

/// What the cities that the server governs ask and pay for a good.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Price {
    pub resource: Resource,
    /// The oldest first. The last one is the present price.
    pub points: Vec<PricePoint>,
}

/// The best price of each kind in denarii: more loads at once cost more, or bring less. 0 if they do not trade it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PricePoint {
    pub at: Millis,
    pub sells_at: i32,
    pub buys_at: i32,
}

/// Between any two cities.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LastTrade {
    pub resource: Resource,
    pub unit_price: i32,
    pub at: Millis,
}

/// From `starts` to `ends` the cities that the server governs ask and pay this percentage of the usual price for a good. It is
/// always true, and everybody hears it before it begins.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct News {
    pub id: NewsId,
    pub resource: Resource,
    pub percent: i32,
    pub starts: Millis,
    pub ends: Millis,
}

/// Loads of one kind that wait outside of the walls because they did not fit. With 0 there are none any more. When something
/// else leaves the city these leave first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Outside {
    pub city: CityId,
    pub resource: Resource,
    pub loads: i32,
    /// How many of them are lost the next time, and when. `None` while the time does not count: without the governor in his city
    /// nothing is lost, but whoever wins a siege finds everything.
    pub loses: i32,
    pub loses_at: Option<Millis>,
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
    /// Nobody can close its port until then.
    pub truce_until: Option<Millis>,
    /// Soldiers that a fleet needs to close its port. More people, more ships to stop.
    pub blockade_soldiers: i32,
    /// 0 for the city of a player. The others are governed by the server, and this is how strong they are.
    pub neighbour: u8,
    /// Of its allies, in its camp: whoever attacks it fights against them too, unless he is at peace with their owner.
    pub allied_legions: i32,
    pub allied_soldiers: i32,
}

/// Of a city that the server governs, see [`City::neighbour`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Garrison {
    pub legions: i32,
    /// In all of them.
    pub soldiers: i32,
    /// Of its walls.
    pub towers: i32,
    pub has_walls: bool,
    /// What the first victory of a player gives, in denarii.
    pub loot: i32,
}

/// What the next victory of the player over a city that the server governs gives. It grows evenly until it is all of the loot
/// again.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LootLeft {
    pub city: CityId,
    /// In denarii, at the moment `at`.
    pub loot: i32,
    pub at: Millis,
    /// Then it is as if he had never been there.
    pub whole_at: Millis,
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
    /// A blockade holds it until then at the latest: in the port of `to` if it is also the moment in which it arrives, and
    /// otherwise in that of `from`, with the whole way still to go.
    pub held_until: Option<Millis>,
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
    pub mission: Mission,
}

/// A fleet in front of a port. Until it is gone the city trades with nobody by sea except Rome.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Blockade {
    pub id: BlockadeId,
    /// The city whose port is closed.
    pub port: CityId,
    /// Where the fleet comes from.
    pub from: CityId,
    pub soldiers: i32,
    pub started: Millis,
    /// At the latest.
    pub ends: Millis,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum BlockadeEnd {
    /// The fleet went home when its time was over.
    TimeOver,
    Recalled,
    /// By an escort.
    Broken,
    /// Whoever closed the port lost a siege against its owner.
    Defeated,
    /// The city got a shield.
    Shielded,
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
    /// A fleet in the port where it was sent to.
    Stationed {
        until: Millis,
    },
    /// In the city of an ally, until somebody calls them back. During a siege in which they help it is `Fighting`.
    Camped,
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
    /// Allies of the city who fight in it, in the order in which they came.
    pub helpers: Vec<Helper>,
}

/// An army that helps to defend the city of an ally.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Helper {
    pub account: AccountId,
    pub from: CityId,
    /// Its legions have the slots from this one on in the simulation, with [`FACTION_ALLY`](crate::kinds::FACTION_ALLY).
    pub first_slot: i32,
    pub legions: i32,
    /// When it came to the battle.
    pub soldiers: i32,
    /// Known at the end.
    pub losses: i32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BattleOutcome {
    pub attacker_won: bool,
    /// `SIM_BATTLE_END_*`
    pub reason: i32,
    pub attacker_losses: i32,
    /// Of the legions of the city itself.
    pub defender_losses: i32,
    /// Of its allies.
    pub ally_losses: i32,
    pub buildings_destroyed: i32,
    /// Resource 0 is denarii.
    pub loot: Vec<(Resource, i32)>,
}

/// What Rome still buys and sells until `renews`. There are two limits, one for the whole empire and one for each city,
/// and a trade must fit in both of them.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RomeQuota {
    pub resource: Resource,
    pub buys_at: i32,
    pub sells_at: i32,
    /// In the whole empire.
    pub buys_left: i32,
    pub sells_left: i32,
    pub renews: Millis,
    /// The part of each city, from one renewal to the next. What it has used of it, only its owner hears: [`RomeUsed`].
    pub city_buys: i32,
    pub city_sells: i32,
    /// What an order of a city may ask or offer for a load.
    pub lowest_price: i32,
    pub highest_price: i32,
    /// Nobody pays more than this, so whoever wins a siege takes everything that the city offers for more.
    pub hidden_above: i32,
}

/// Only for the period of the [`RomeQuota`] that `renews` at the same time. A city that has none has used nothing.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RomeUsed {
    pub city: CityId,
    pub resource: Resource,
    /// By Rome, from the city.
    pub bought: i32,
    /// By Rome, to the city.
    pub sold: i32,
    pub renews: Millis,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Notice {
    /// Scouts saw an army coming, or a fleet.
    ArmyApproaching {
        march: MarchId,
        city: CityId,
        arrives: Millis,
        soldiers: i32,
        mission: Mission,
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
    /// The goods arrived but the warehouses are full. They wait outside of the walls, see [`Outside`].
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
    /// Of the legions that were called fewer than `needed` left the city, or nobody. They go home at once, and the other
    /// city does not hear about it. `city` is the one that they were sent to. An army needs [`MIN_ARMY_SOLDIERS`], a
    /// blockade maybe more.
    ArmyTooSmall {
        march: MarchId,
        city: CityId,
        soldiers: i32,
        needed: i32,
    },
    /// The city did not have the denarii for the ships: the legions go home. `city` is the one that they were sent to.
    FleetUnpaid {
        march: MarchId,
        city: CityId,
        denarii: i32,
    },
    /// For the owner of the port and that of the fleet.
    BlockadeStarted {
        blockade: BlockadeId,
        port: CityId,
        ends: Millis,
        soldiers: i32,
    },
    /// For the same ones, and for whoever had goods that were held. `captured` is what the fleet took meanwhile.
    BlockadeOver {
        blockade: BlockadeId,
        port: CityId,
        reason: BlockadeEnd,
        captured: i32,
    },
    /// Goods of the player were stopped by a blockade. The fleet took `captured` loads, and the others wait until it is
    /// over, at the latest at `until`.
    CargoHeld {
        port: CityId,
        resource: Resource,
        held: i32,
        captured: i32,
        until: Millis,
    },
    /// An escort and a blockade met in a port. For the owners of the fleets and that of the port, which is on the side of
    /// the escort.
    SeaBattle {
        port: CityId,
        won: bool,
        losses: i32,
        enemy_losses: i32,
    },
    Goals(GoalNotice),
    Society(SocietyNotice),
    /// Legions of an ally are on their way to help. For the governor of `city`.
    HelpComing {
        march: MarchId,
        from: CityId,
        city: CityId,
        soldiers: i32,
        arrives: Millis,
    },
    /// They are there, for both governors. If the city is under siege they fight in this battle.
    HelpArrived {
        march: MarchId,
        from: CityId,
        city: CityId,
        soldiers: i32,
        battle: Option<BattleId>,
    },
    /// They go home, for both governors but whoever wanted it.
    HelpLeft {
        march: MarchId,
        from: CityId,
        city: CityId,
        soldiers: i32,
        reason: HelpEnd,
    },
    /// For whoever has an army on its way to `city`: from now on so many soldiers of its allies are in there.
    GarrisonChanged {
        march: MarchId,
        city: CityId,
        allied_soldiers: i32,
    },
    /// A battle in which legions of the player helped to defend `city` is over. Those who are left are in its camp again.
    HelpFought {
        battle: BattleId,
        city: CityId,
        won: bool,
        soldiers: i32,
        losses: i32,
    },
    Works(WorkNotice),
    /// Goods that waited outside for too long. `left` of them are still there.
    CargoLost {
        city: CityId,
        resource: Resource,
        lost: i32,
        left: i32,
    },
    /// What was outside of the walls of `city` when it lost a siege, for both sides. The winner carries `taken` of them home, and
    /// the others burn.
    CargoSacked {
        battle: BattleId,
        city: CityId,
        lost: i32,
        taken: i32,
    },
    /// `city` resisted the revenge of a city that the server governs, and gets what its soldiers left behind.
    Prize {
        battle: BattleId,
        city: CityId,
        denarii: i32,
    },
}

/// Why legions leave the city of an ally.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum HelpEnd {
    /// By their own governor.
    Recalled,
    /// By the governor of the city.
    SentHome,
    /// They are not in the same alliance any more.
    NoAlliance,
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
    /// The fleet turned back. Denarii that the city did not have.
    FleetUnpaid,
    /// A blockade of the own port is over. `city` is the own one. Loads that the fleet took.
    PortClosed,
    /// The own fleet closed the port of `city`, and that is over. Loads that it took.
    ClosedPort,
    /// Loads of his own that a blockade in the port of `city` took.
    CargoTaken,
    /// In the port of `city`. Soldiers that fell on his side.
    SeaBattleWon,
    SeaBattleLost,
    /// `city` is the own one. What Rome asked for was done: glory and denarii that it paid.
    RequestFulfilled,
    /// One of the first places in a season: `battle` is the number of the season, `resource` the [`Ranking`](crate::Ranking)
    /// and the quantity the place. No city.
    Title,
    /// Loads that somebody sent for nothing from `city`.
    GoodsReceived,
    /// The governor of `city` announced the end of a pact, or that time is already over.
    PeaceEnding,
    /// His legions helped to defend `city`. Soldiers that fell.
    HelpWon,
    HelpLost,
    /// Stages of the great work were built, `times` of them: `battle` is the season, `resource` the
    /// [`WorkKind`](crate::WorkKind) and the quantity how much faster his goods travel since then, in percent. No city.
    StageBuilt,
    /// Loads that were outside of the walls of `city`, his own one, when it lost the siege.
    CargoSacked,
    /// Loads that his soldiers found outside of the walls of `city` and carried home.
    SackedCargo,
}

impl MissedKind {
    pub const ALL: [MissedKind; 27] = [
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
        MissedKind::FleetUnpaid,
        MissedKind::PortClosed,
        MissedKind::ClosedPort,
        MissedKind::CargoTaken,
        MissedKind::SeaBattleWon,
        MissedKind::SeaBattleLost,
        MissedKind::RequestFulfilled,
        MissedKind::Title,
        MissedKind::GoodsReceived,
        MissedKind::PeaceEnding,
        MissedKind::HelpWon,
        MissedKind::HelpLost,
        MissedKind::StageBuilt,
        MissedKind::CargoSacked,
        MissedKind::SackedCargo,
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
            ClientMessage::SendMarch { formations, .. }
            | ClientMessage::SendFleet { formations, .. }
            | ClientMessage::Reinforce { formations, .. } => limits.at_most(formations.len(), 20),
            ClientMessage::Chat { text } => limits.at_most(text.len(), MAX_CHAT * 4),
            ClientMessage::Society { what, .. } => what.validate(limits),
            ClientMessage::Panel { what, .. } => what.validate(limits),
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
