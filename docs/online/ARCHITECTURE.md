# Claudius Online — architecture

A persistent empire where every city is a real city of the game. The engine comes from
[Augustus](https://github.com/Keriew/augustus), and the online layer is ours. Nothing of the previous `src/network` and
`src/multiplayer` code is reused.

```
 desktop client                               server (Linux)
 ┌───────────────────────────┐               ┌──────────────────────────────────────────────┐
 │ Game (C, SDL)             │               │ claudius-world (Rust, tokio)                 │
 │   │ command_send()        │               │  sessions · market · marches · supervisor    │
 │ src/online/sim.c  ◄─ same C code ─►       │   │ stdin/stdout, postcard     │ SQL         │
 │   │                       │               │ claudius-sim-worker × N        Postgres      │
 │ src/online/client (C)     │   QUIC or     │   (Rust main + the C engine)   ledger,       │
 │ libclaudius_net (Rust) ◄──┼── TLS/TCP ───►│   one city or battle each      journal, …    │
 └───────────────────────────┘               └──────────────────────────────────────────────┘
```

## Rules that keep it correct

1. **The server decides.** The worker's copy of a city is the truth. The client simulates a mirror to draw it. Cheating on the
   client only breaks the cheater's mirror.
2. **Lockstep.** A city advances only by `sim_step()`. Everything that changes it from outside is a `sim_input` applied right
   before a given tick, in the same order everywhere. The client may only simulate ticks the server has already allowed.
3. **Determinism.** Same snapshot + same inputs at the same ticks = same `sim_hash()` on Linux, macOS and Windows, x86-64 and ARM.
   The simulation must not read: the wall clock, `rand()`, the camera or its orientation, open windows, the player's own config,
   image ids, uninitialized memory, or addresses.
4. **Save/load is exact.** `sim_load(sim_save())` followed by N ticks gives the same hash as not reloading. Recovery, resync,
   hibernation and battles all depend on it. Also in a process that never had the city: what founding it or a window leaves in
   static variables is not in the copy, so a command must not read it.
5. **Durable before visible.** An input is written to the journal before the worker applies it and before any client sees it.
   A city is recovered by loading its last snapshot and running the journal again.
6. **Exactly once.** Whatever crosses between a city and the empire carries a unique `ref`. A city ignores a ref it has already
   applied. Events are identified by `(city, tick, seq)`, so a replay that produces them again changes nothing.
7. **Single player is untouched.** Without an online city the game behaves as upstream does.

## Where things live

| Path | Contents |
| :--- | :--- |
| `src/online/sim_types.h`, `sim.h` | Contract of the simulation. Plain data only |
| `src/online/sim*.c` | Snapshot envelope, hash, rules, events |
| `src/online/command.{c,h}` | Everything a player can do to a city, as data |
| `src/online/city_command.{c,h}` | Commands of the governor |
| `src/online/economy.{c,h}` | Denarii and goods that enter and leave the city |
| `src/online/debt.{c,h}` | What a city in debt can still do, its agreement with Rome, and the warnings about taxes and debt |
| `src/online/land.{c,h}` | Makes lands from a kind and a seed |
| `src/online/land_survey.{c,h}` | Measures how much room a land leaves for a city |
| `src/online/founding.{c,h}` | Turns a scenario map or a land into an online city: no goals nor events, raw materials given by the land and the seed |
| `src/online/rock_clearing.{c,h}` | Rocks that the governor ordered to be cleared, and the work of every day |
| `src/online/upkeep.{c,h}` | What legions and great monuments use for as long as they stand, and what they lose without it |
| `src/online/war*.{c,h}` | Legions on the march and sieges: factions, control, objectives, outcome, computer commander |
| `src/online/town.{c,h}` | Fills a land with the town of a [neighbour](#neighbours), for a siege |
| `src/online/extra_state.{c,h}` | What the save format does not keep and the future depends on |
| `src/online/sim_fields.h` | The fields of buildings, figures and formations that the simulation reads. A new one goes here too |
| `src/online/state_check.{c,h}` | Refuses a snapshot whose ids or positions are out of range |
| `src/online/portable_math.{c,h}` | `log10` and `pow` with the same result everywhere, those of each system differ |
| `src/online/presentation.{c,h}` | Calculating the images of the map again, because the camera turned or a city was loaded, does not change the city |
| `src/online/headless_platform.c`, `sim_headless.c` | Only in the worker: replaces SDL |
| `src/online/image_groups.c` | Only in the worker: ids of the original images, made by `online/scripts/image-groups.py` |
| `src/online/query/` | What the game asks its copy of the city, and changes nothing in it. [Not in the identity](#what-has-to-be-the-same) |
| `src/online/client/` | Only in the desktop client: talks to `libclaudius_net` |
| `src/window/online/` | Screens of the online game. All are made with `ui.c`, which also gives them the keyboard: a layout only names its parts, and `ui_button_unless()` says why a button is off |
| `src/translation/language_choice.{c,h}` | [Which language](#languages) our texts are in |
| `online/crates/sim-id` | [Identity of the simulation](#what-has-to-be-the-same), a hash of its sources |
| `online/crates/sim-sys` | Compiles the engine for the worker, safe wrapper. `examples/simtool` runs a city from the shell |
| `online/crates/protocol` | Messages between client and world, limits, framing. `messages.txt`: [since which version](#what-has-to-be-the-same) each one exists |
| `online/crates/ipc` | Messages between world and worker |
| `online/crates/worker` | `claudius-sim-worker` |
| `online/crates/transport` | QUIC, TLS over TCP, server identity |
| `online/crates/world` | `claudius-world`, the server. `src/goals.rs`: seasons, rankings and what Rome asks for. `src/works.rs`: the [great work](#the-great-work) |
| `online/crates/net` | `libclaudius_net`, implements `src/online/client/net.h` |
| `online/crates/loadtest` | Simulated players, fault injection |

## Time

- A city runs at 20 ticks per second. A day has 50 ticks, a month 800, a year 9600 (8 real minutes).
- A player who gives no order, writes nothing and asks for nothing during `simulation.attention_time` leaves his city
  (`CloseReason::Idle`, `Session::active_at`) and is told why on the map, or a game that was left open would earn all day. What the
  program sends by itself, such as the rankings while their window is open, does not count (`is_automatic`). Battles have no such limit.
- A city whose governor left goes on (`simulation.idle_grace`, `absence_speed` and `absence_time`):
  1. For a minute nothing changes: he may only have lost the connection.
  2. Then the server tells the simulation with `SIM_SYS_SET_ABSENCE`, and nobody can be blamed for what he does not see:
     nothing gets worse in the city. No fires, collapses, crimes, diseases, strikes, emigration, curses or debts, see
     `src/online/absence.h`. Production, trade and growth go on. Time goes at a tenth of the speed for 24 hours. Legions
     that leave or arrive have the normal speed. A siege is as always: absence does not protect from other players.
  3. Then it is hibernated: a snapshot is stored and the worker ends. Its clock stops. Shipments wait at its gates and are
     delivered when it wakes up.
- Cities that were going on do so again after the server starts, and after a siege. If `max_active_cities` are running, those
  without governor make room for a player or an errand, and go on when there is a free place.
- `cities.governor_left` and the columns beside it are how the city was when he left, and the table `missed` adds up the notices
  that he would have got. He gets both, once, in `ServerMessage::Away` before the city that he enters.
- The empire (market, shipments, marches, sieges) runs on real time, always.

## Lands

- A place of the atlas has a map, which is a file of `res/maps` or a land such as `land:valley`, and a seed. The kinds are valley,
  coast, plain, hills, forest and desert, and an ending chooses another climate: `land:coast-northern`, `land:coast-desert`.
- A land is a pure function of its name and its seed, with integers and random numbers of its own, so it is the same on every
  system. `land.c` places water, rock and slopes in clusters by the edges, looks at the result with `land_survey.c`, opens
  the way where something was cut off, and begins again when that is not enough, at most three times.
- What every land has: at least half of it is a single piece where one can build, reached from the road without a bridge; the
  road goes from one edge to another, for traders and for armies; meadow, trees, and rock beside usable land for mines; water
  with room for wharves where there are fishing points; a sea or a river open to ships on coasts and in valleys. In a valley the smaller bank
  has at least a tenth of the land, and there is a place for a bridge.
- The maps of the scenarios were not made for this: from the road of Trajans Bridge one reaches 5% of the map without a bridge,
  and only one of the ten maps reaches 45%. They stay for the cities that were founded on them. A place with a city keeps its
  map and its seed for ever, whatever the atlas says, and its land is in its snapshots. A free place gets those of the atlas
  whenever the server starts, so changing `land.c` or the atlas only changes the places that nobody took.
- In an online city the tool that clears land also takes rocks. It is paid at once, and the workers need days: `rock_clearing_cost`,
  `rock_clearing_days` and `rock_clearing_tiles` in `[rules]` of `online/config/world.toml`, which explains the numbers. Slopes
  stay. The last rock beside a mine or a quarry is only taken when the governor says so. The work stops during a siege, like the
  calendar.

## Money and goods

Denarii and goods live inside the cities. The empire only holds them while in transit, in a double-entry ledger in Postgres.
[ECONOMY.md](ECONOMY.md) has the numbers: where denarii come from and go to, what a city needs, and what each good is worth.

- A city has a single purse, its treasury. The salary and the savings of the governor, gifts to Caesar and bets of the original game
  are refused online (`SIM_ERR_NOT_ALLOWED`) and have no screen; the city pays its games, and the mint gives everything to it.
  `city_emperor_give_up_savings()` brings the savings of older cities to the treasury in their first month. In the place of the imperial
  advisor there is `src/window/online/rome_advisor.c`: what Rome asks for, what it pays, and the tribute. In the place of the one of
  trade, whose limits are for caravans that never come, there is `trade_advisor.c`: the [rules](#rules-of-trade) of the city.

- A city in debt has a way out: `src/online/debt.c`. The original game lets a city owe 5,000 Dn for what it builds, and with more
  than that it builds nothing but wells. A city that never had a collector could not build the forum that would save it, and paid 10 %
  of an ever larger debt. Online:
  - only the first 5,000 Dn of a debt cost interest;
  - the first forum of a city can always be built, as the first wells can;
  - with so much debt that nothing can be built, Rome offers an **agreement**: `CITY_CMD_DEBT_AGREEMENT` takes the debt out of the
    treasury, and from then on a quarter of the profit of each year pays it, besides the tribute and without interest. A year with
    a loss pays nothing. There is one at a time, and another one only when it is paid: a city that owes more than 5,000 Dn again
    before that builds nothing until its taxes and its sales bring it back. The debt that goes away is no profit: neither the
    tribute nor the prosperity take it for one. The governor decides, in the window of the requests;
  - he is told when nobody collects his taxes (300 people or more, less than 10 % of them reached), and when Rome has an offer. Each one
    comes again every 24 months at most, and that of the taxes only to a city in debt.

  It has no rules in `[rules]`, because a city keeps those that it was founded with, and the cities in debt are the old ones.

- What a land can produce comes from its terrain and its seed: two foods, fish if there is any, and up to three raw materials.
  Everything else has to be bought, so cities need each other. Whatever can be stored can be traded, so workshops can be built
  without having the raw material.
- Sell order: `SIM_SYS_EXPORT` takes the goods out of the warehouses when the order is placed; they are held by the market. If
  the city has fewer, the order is of what there was.
- Buy order: `SIM_SYS_TREASURY_DEBIT` takes the denarii out when the order is placed; they are held in escrow.
- An order enters the market when its city has answered. If the city has nothing to give, the governor gets
  `Notice::TradeFailed`, because the request itself was answered long before.
- Match: best price first, then the oldest order, at the price of the order that was waiting. The ledger moves the denarii to the
  seller (`SIM_SYS_TREASURY_CREDIT`) and creates a shipment. A buyer who offered more gets the difference back at once. A city
  never trades with itself: its own orders are skipped. Between a player and a [neighbour](#neighbours) it is always the price of the
  neighbour, whoever was there first.
- Shipments take real time: a straight line between the cities, by sea if both have a coast, which takes half as long. By sea
  they can be stopped, see [At sea](#at-sea).
- Arrival: `SIM_SYS_IMPORT`. What does not fit in the warehouses stays at the gates and is tried again, less and less often, or at
  once when more goods arrive. There is one question at a time for each city and resource.
- **Outside of the walls** (`economy/outside.rs`, `migrations/0014_stock.sql`): the loads that the city refused the last time it was
  asked, `gates.told`. What it was not asked about yet, because it sleeps, does not count: nobody knows whether it fits. Everybody
  sees how many there are in all (`WorldUpdate::OutsideTotal`), and the owner of which goods, and when the next ones are lost
  (`Outside`).
  - Time passes for them only with the governor in his city and without a siege. After the first half an hour 5 % of them are lost,
    10 % of food, and the same again every half an hour: `[economy.outside]`. Nobody comes back to find less than he left.
  - What he sells, gives away or builds the great work with leaves from there first, without asking the simulation.
  - Whoever wins a siege of the city takes all of them, `loads_per_soldier` for each soldier that is alive, the dearest first, and
    the rest burns. The warehouses only lose their part, as before. An offer in the market at a higher price than Rome asks is a
    hiding place and not an offer, `RomeQuota::hidden_above`: the winner takes it whole too.
  - Before he orders, the game tells the governor how many loads fit: `sim_get_room()` runs the rules of the warehouses and changes
    nothing, and what is outside, on its way or ordered already is taken from it. No order is refused for that: it is his risk.
- Cancel or expiry returns what is held. An order can also be cancelled before the city has answered,
  but not during a siege: the winner also takes his share of what the loser has in the market (`economy::plunder`).
- Tribute: `SIM_SYS_TRIBUTE` makes a part of what the land produces of one resource leave at its source, the farm or the mine, so it
  cannot be hidden nor used up before. `SIM_EVT_TRIBUTE` tells how many loads were taken and for which tribute, and the empire
  sends them to the winner of the war as a shipment, once per hour or when there are enough. Loads always belong to whoever
  collected that tribute, however late the city tells about them. Its term is counted in months of the city that pays: a
  sleeping city gives nothing and its term does not pass, so nobody gets rid of a tribute by staying away. `expires` is the
  limit in real time.
- What stands needs goods for ever, a little of each: `src/online/upkeep.c`. A complete legion uses a load of weapons, or two of
  iron, every 4 years (32 minutes), and a grand temple, the pantheon, the colosseum or the hippodrome one of marble, but not the
  temple of Neptune, which gives water. The goods leave the warehouses by themselves; what the governor ordered to keep is not
  taken. Without them a legion loses up to 20 of its best morale in two years, which is how `war_battle.c` hears of it, and a
  monument gives less after a year: a list of effects that ask `upkeep_is_neglected()`. None of them touches the mood of a
  house, which brings thieves, nor its level. Both end when the goods arrive. Nothing is used in the first 3 years of a city,
  while its governor is away, nor during a siege. `legion_upkeep`, `monument_upkeep` and `upkeep_grace_years` in `[rules]`; a
  city of before these rules has their defaults. `examples/upkeep` measures all this: `costs`, `battles`, `neglect` and `seeds`,
  and `snapshots` makes cities for the scripts of the screens.
- Rome trades at bad prices with a quota per resource, renewed every hour, one for each city and one for the empire. Nobody gets
  stuck, but nobody can live from Rome: least of all from its iron, marble, gold and weapons. While there are few cities of
  players it helps more: the `small_...` numbers of `[economy.rome]` are for a single city, and go evenly to the normal ones at
  `grown_at_cities`. Besides the cities' own economy, only Rome and the [neighbours](#neighbours) are a source and a sink of denarii.
  Players must never be offered what will be refused: `RomeQuota` has both limits and the prices that an order may have, and
  `RomeUsed` tells only the owner what a city has used of its part. It counts only with the quota that `renews` at the same time,
  so a new hour needs no message. A refusal says whose limit it was: `QuotaExceeded` of the city, `EmpireQuotaExceeded` of all.

Everything is in `online/crates/world/src/economy/`, its tables in `migrations/0002_economy.sql` and its numbers in `[economy]` of
`online/config/world.toml`. Three rules keep it right:

- The ledger is a journal of movements, never changed, each one from an account to another. A trigger keeps the balances, and the
  database refuses a negative one. The accounts of a city are its *gates*: what entered minus what left. So the sum of all the
  accounts of a commodity is always 0. Each operation has a name, and repeating a name is an error.
- `crossings` has what each city was asked and has not answered. The answer removes the row, so it has its effects once.
- `economy::audit` compares the ledger with the orders, the shipments, the gates, the tributes and Rome. The property test
  (`src/economy/tests/everything.rs`) does thousands of random things to some cities, with crashes in the middle, and at the
  end nothing may be missing.

### Rules of trade

`economy/rules.rs`, `migrations/0015_trade_rules.sql`: "sell what there is above 10 loads for 170 or more", "buy for 62 or less until there
are 40". One for each good of a city at the most, and `[economy.rules]` has the [numbers](ECONOMY.md#rules-of-trade).

- **When.** After the report of each month the simulation is asked what the city has (`Request::Summary`), if its governor is there or it goes
  on slowly without him (`Stage::is_watched`, `is_resting`). It answers after everything that it was asked before, so what is in its
  warehouses and what is still in `crossings` are never counted twice. No rule wakes up a city, and none works during a siege.
- **Out of the way of others.** One question to the database, outside of any unit, tells whether the rules have something to do
  (`economy::rules::is_idle`). A city without rules, or whose rules wait or have enough, does not take the turn of anybody in the empire.
- **How much.** To sell: what is stored and outside of the walls, less what was asked for and has no answer yet, less what is kept.
  To buy: the amount, less what is stored, outside, on its way, asked for and in the market. An order that the governor placed by hand counts only if
  it pays as much as the rule or more: a cheaper one could wait for days and stop the rule. If both are met there is more than the amount.
  It ends at what is left in the
  hour, and of the treasury. If loads of that good are outside of the walls the rule waits: the city has just said that they do not fit.
- **An order as any other**, through `orders`, `crossings` and the ledger. The rule asks for as much as others want now at its price or a better one,
  plus what is missing in its lot, and when the city has answered the order meets those of the others, the best price first. What is left
  joins the lot, which is a new order with a new place in the row, and what is more than a lot goes home. The market never shows how
  much a city has.
- **Its lot is not one of the orders that a governor may have** (`max_orders`), and he is told which orders are of his rules
  (`RuleUpdate::Order`). To the others they look like any order.
- **It follows the rule.** With another side or price, a pause or without the rule the lot goes home at once, and what was asked for is given back
  when the city answers. With another amount it stays, and the next month corrects it. If the city has less than what it keeps, the
  lot gives back what is missing. During a siege no rule changes, as no order is cancelled.
- **Little noise.** A trade by a rule is no notice. `trade_rule_deals` keeps the sums of the last hour in steps of five minutes for the
  advisor, and the summary of what happened while he was away counts them as the others. Who traded with it by hand is told.
  A rule that does not work says why (`RuleState`), and is never `TradeFailed`.
- What the others offer changes sooner than a month passes, so the client compares it with the rule by itself
  (`src/online/client/trade_rules.c`).
- `economy::audit` also checks that a rule has one lot at the most and asks for one thing at a time.

## War

1. The governor sends legions. `SIM_SYS_LEGION_DISPATCH` marches them out of the city; `SIM_EVT_LEGION_DEPARTED` tells who left.
2. The march takes real time. The defender is warned. It waits outside if the siege window is closed.
3. The siege freezes the defender's city: its worker saves and stops. A battle worker loads that snapshot, then
   `SIM_SYS_BATTLE_BEGIN` and one `SIM_SYS_BATTLE_ADD_LEGION` per legion. Ticks go on from those of the snapshot.
4. Both players mirror the battle, each one with its faction. Whoever is offline is played by the AI, and may join at any time.
   Civil construction is refused during a siege.
5. `SIM_EVT_BATTLE_ENDED`, then `SIM_SYS_BATTLE_FINISH` takes the loot and removes the invaders, and the battle says goodbye with
   `SIM_EVT_BATTLE_FINISHED`. **The city as it is after that
   becomes the defender's city.** Since it was frozen there is nothing to merge.
6. If the attacker wins and had demanded a resource (`SendMarch.demand`), a part of what the city produces of it is his for some
   years of that city. There is one tribute for each city and resource, the last winner takes it over, and a city that defeats its collector
   is free, whether it won at the walls of the collector or at its own. This is what a war is for: to break a monopoly, not to
   take a city.
7. Survivors and loot march home. The city gets a shield. A city is never deleted and the damage has a limit.

### In the engine

`src/online/war.c` has the commands and the state, `war_march.c` the legions that leave and come back, `war_battle.c` the siege and
`war_ai.c` the computer as commander. `war_rules.c` has what a fight of a siege has that others do not, `war_tactics.c` what a
commander can do in it besides sending his legions somewhere, and `war_path.c` the way in through the walls. Everything they
keep is `war_state`, only numbers of 32 bits: saved, hashed and validated as a whole. New state goes at its end, because an
older snapshot is read as its beginning.

- **Marches.** A dispatch always has one answer, at most 4,800 ticks later: whoever cannot get to the exit by then has left.
  The fort keeps the place of those who are away: the barracks do not fill it. If the fort is destroyed, nobody comes home.
  Those who come back while their city is under siege wait outside until it finishes.
- **Ids of figures are given again**, and a legion that comes home takes up to 16 of them at once. Whoever keeps the id of a
  figure must look who that is before touching it. Upstream does not when a strike ends, and that took soldiers out of their
  forts: see `remove_striker()` in `building/industry.c`.
- **Invaders** are formations of legions with `FORMATION_FACTION_INVADER` and no fort. Their soldiers have the same types as
  those of the city and `FIGURE_FACTION_INVADER`, so what they are is asked with `figure_is_enemy()`, `figure_is_legion()`
  and `figure_get_category()`, never with the type. They are not in the totals of the city: wages, food, advisors, barracks,
  distant battles, rating of peace.
- **Allies** (`SIM_FACTION_ALLY`) are formations like those of the invaders, on the side of the city: whoever commands the city
  commands them, a player or the computer, and `formation_is_invader()` says who is an enemy. Those who were in
  the city begin near its heart. Those who come while the siege goes on use the road that the invaders do not. Each faction has
  slots and reports of its own. An order to a place that a legion cannot reach is refused with `SIM_ERR_REJECTED`, and the client says so.
- **The city during a siege.** From `BEGIN` to `FINISH` the calendar stops: no months, taxes, food, production, houses,
  risks, gods nor scenario events. Figures go on walking, fires burn, prefects put them out, and towers shoot. See
  `advance_tick_of_siege()`. The siege costs the city what is destroyed and taken, not the months that it lasts.
- **The rules of the fights** (`war_rules.c`) are for sieges only: single player, scenario invasions and the wolves of an
  online city in peace have those of upstream. Soldiers march at half of their speed and a blow takes about a fifth, a
  little more from those of the city, who have all the advantages of the place. Nobody but the cavalry stops a legion that
  runs. Walls, gates and towers fall in minutes under heavy infantry, and in twice that under the others. A bolt of a tower
  hurts but does not kill at once, so towers without soldiers only win time.
- **The numbers of the fights** are data. The usual ones are the table of `war_rules.c`, and `[war.fights]` in `world.toml` has
  those that a realm wants different: they go into the simulation with `SIM_SYS_BATTLE_NUMBERS`, between `BEGIN` and the first
  legion, so everybody who sees that battle has the same ones and no player needs a new version. They stay until the battle
  is over, whatever happens to the file. A battle that began before a number existed has the usual one. A new number goes at
  the end of `sim_war_number`, with its range in the table and in `WAR_NUMBERS` of `claudius-protocol`. Measure before touching
  one: `battles --numbers march_speed=70`.
- **The truce.** In the first minute no soldier nor tower fights (`war_is_truce()`): a camp may be beside a fort, and
  whoever has just been told of the siege needs time to look and to give orders. Everybody can march, and the attackers can
  dig.
- **Broken legions.** A legion breaks when about half of it is dead. It runs behind its own line, obeys nobody, and comes
  back to the fight after half a minute or so without enemies near, if four soldiers are left. So a lost clash is not a lost
  battle.
- **Orders in a fight.** An order to move does not take a soldier out of his duel, as in the original game, but he remembers it and
  goes there as soon as the duel is over. To give the same order again to a legion that is obeying it changes nothing at all, so
  no screen has to repeat one. `SIM_CMD_LEGION_WITHDRAW` takes them out: for five seconds its soldiers run, at the speed of
  the other battles and without hitting anybody, and only horses catch them. It costs 5 points of courage, never the last ones,
  and a legion can do it again after 15 seconds. It is another order and not what every move does, because somebody who
  corrects the place of a legion while it wins must not lose for that. Without a fight it is a move like any other and free, so
  a late order does no harm. `war_get_withdrawal()` tells the screens whether it can be given. The computer uses it when it waits
  for its broken legions.
- **Holding a place.** `SIM_CMD_LEGION_STANCE` with `SIM_STANCE_HOLD` tells a legion to stand where it was sent and to do the
  rest by itself. It turns to the closest enemy until it fights, comes back to its place after it broke, and only leaves it
  for somebody who throws at it and is alone. While it stands in line there a blow takes less from it
  (`damage_in_line_of_...`), but on its back a quarter more. So a few in a good place can stop many. Without that order
  nothing changes, the computer that attacks does not use it and neither do the neighbours, so whoever does not know it finds
  the battles that he knows. In a siege it is for that siege. In peace it is a plan, like the rally points: the legion does it
  when the computer defends the city of an absent governor, unless the enemies are already near the heart of the city.
  `war_get_stance()` tells the screens what a legion was told, what it does, and where it looks.
- **The stage** (`war_stage`: approach, walls, streets, heart) is what the screens explain, together with the wall that the
  attackers dig. The officers of the city also use it, to look again at where the attack comes from.
- **How it ends.** The invaders win when nobody has been defending the city for one minute (10 seconds when no legion can
  come back), or by holding the senate for two minutes with four soldiers and no defender in 6 tiles. Without a senate it is
  the forum, the house of the governor, or the building in the middle of the city. Only places that the invaders can reach
  count, so destroying the bridge to the senate saves nobody; a city that cuts itself off completely falls to whoever holds
  its road. The city wins when no invader is left, dead or gone, when the time is over, and also when everybody dies at
  once.
- **Damage.** Only buildings that cost something count: not walls, towers, gates, forts, roads, nor empty lots. At the limit
  the others cannot be broken nor burn any more, and the battle goes on around them.
- **Loot** is a percentage of what the warehouses and granaries store and of the treasury, only if the invaders won. What
  the event tells is exactly what was taken.
- **The computer** decides every 50 ticks for each side with the same orders that a player has, and `BATTLE_CONTROL` can
  give or take it the command at any tick. To attack, it stays in its camp for the first minute, advances together, looks
  for the way in that costs least counting walls, towers and defenders, gathers in front of it, and goes for one enemy
  legion at a time and then for the senate. It waits for its broken legions twice, and retreats when a quarter of its army
  is left against a stronger one. To defend, it goes to the rally points, or where the doctrine says, and waits behind the
  wall that is being dug. The legions help each other, and do not go out through their own walls unless told to, or unless
  they are half as many again as those outside.
- **Cost.** What cannot be reached is known without looking for a way (`may_be_connected()` in `map/routing.c`), and whoever
  found no way waits before trying again.

### In the world server

Everything is in `online/crates/world/src/war/`, its tables in `migrations/0003_war.sql`, its numbers in `[war]` of
`world.toml`. The state is only in the tables: a server that starts again goes on where the last commit was.

- **Marches.** Each legion has a reference of its own, because the engine does the same thing only once for each one. An army
  is mobilizing until all its legions have answered, then marching, waiting outside, fighting and returning. It can be called
  back until it fights, and needs as long as it has travelled. It leaves without those who did not come, but with fewer than
  `MIN_ARMY_SOLDIERS` it turns back at once: only its owner hears about that (`Notice::ArmyTooSmall`), and it was no attack, so
  the city keeps its shield. Those who fall later do not matter. A legion that left when nobody expected it any more is sent
  home at once.
- **Who knows.** Marches are secret: only their owner sees them, and the governor of the target from the moment in which the
  scouts see the army (`warning` before it arrives, but never before half of the way). Battles and how they end are public,
  for one day.
- **When.** A siege begins only within the daily hours of the city, without a shield and with no other siege. Otherwise the army
  waits, at most `longest_wait`, and the first to arrive is the first to fight. New hours always take effect after
  `window_change_delay`, whether an army is coming or not: the answer tells nothing about armies. Only a city whose shield
  lasts longer than that gets them at once.
- **Shields.** New cities have one, and so has whoever lost a siege. Whoever repels one gets a short shield, longer the more
  attackers fell: a sham attack by a friend protects nobody. A city loses its shield when it attacks. Those with few people
  cannot be attacked either, unless they ever attacked. A shield stops the armies that are already on their way, and does
  not stop the tribute.
- **Loot** is a small part of what is stored and of what is for sale, less if the winner is larger, if it beat the same city
  in the last days, or if it demanded a tribute, which is the prize then. The loser always keeps most of what it had.
- **Freedom.** Whoever wins a siege does not pay the other one any more, as attacker or as defender. That needs a winner: a battle
  that ends without one, or is given up, changes no tribute.
- **Reinforcements** (`war/reinforcements.rs`, `migrations/0010_reinforcements.sql`) are a march with `Mission::Reinforce` to the
  city of an ally (`society::are_allied`), also while it is under siege. It costs nothing and does not touch the shield. The army
  camps (state 7) until its owner calls it back, the host sends it home or they are allies no more. A city takes at most
  `reinforcements.max_legions`, and one more than it had forts in its last monthly report, counting those on the way: checked when
  they are sent, and refused with `CampFull`, which does not say how many legions the city has. Everybody sees in `City` how
  many are there, and whoever marches against it is told when that changes.
- **In a siege** those in the camp are in the battle from its beginning (`battle_allies`), and whoever comes later enters it with
  one more input of its journal, so a replay has it too. If it is already decided, or there is no slot, he only camps. Allies of
  the attacker, by a pact or an alliance, stay out of it. Nobody leaves before the end, even if the alliance ends. Then the
  fallen are lost for their owner, the others camp again, and who won a defence has `goals.rankings.help_percent` of its points.
  Their owners may watch: they enter the battle with the faction of the allies, whose commands are always refused.
- **When something breaks.** A legion that does not answer is asked again three times, `answer_timeout` apart, but not while its
  city is besieged, stopped by a failure, or has not read its inbox. After that its soldiers count as lost, and if it answers
  later the record is corrected. A battle that does not advance is told once more to finish, and is given up after five looks,
  `battle_patience` apart: the city goes on as it was before the siege, the army goes home as it came, and nobody gets a shield
  nor loot. The patience begins again when the battle advances and when it has a winner. The time that the server was stopped
  is given back to battles, to armies that wait and to cities that have to answer.
- **The timer** takes the things that are due in the order in which they were, at most 10 in a unit, each in a savepoint
  (`Unit::mark`): one that fails is tried again a minute later, and does not stop the others.
- `claudius-world audit` also checks that every army and every siege has a way to its end.

### At sea

A fleet is an army on ships, with a mission: to close the port of somebody, or to escort a port. It is a march like any other,
with one more state, in a port (6 in the table). The simulation knows nothing about this: there the legions leave and come back
as always, and the server decides the rest with numbers. The rules are in `war/sea.rs`, what they do to the goods in
`economy/blockades.rs`, the tables in `migrations/0005_sea.sql` and the numbers in `[war.sea]`.

- **A closed port** is out of the market by sea: the orders of its city do not meet those of other cities with a coast
  (`orders::open_route`), and stay where they are. Trade by land and with Rome goes on. When the port is open again, its orders
  look for whatever they could not meet. A blockade is of a port and never of a ship: ships are too many and too fast to
  hunt them.
- **Who.** From a city with a coast to the port of another player, up to 6 legions. It counts as one of the armies that a
  city may have out. It costs denarii for each legion, which Rome gets and never returns: a city that cannot pay them has its
  legions back at once (`Notice::FleetUnpaid`). It needs a soldier for so many people of the target, so a large city is not
  closed by a handful of men. The city of the fleet loses its shield when it leaves, as with a siege, and once more when it arrives.
- **When.** What protects a city from a siege protects its port. A blockade only *begins* within the daily hours of the
  target, and then goes on for up to `blockade_duration`. Until then the fleet waits outside, as an army does, also behind
  another blockade: ports are closed by one fleet at a time.
- **Goods that arrive** in a closed port are searched once. A part is for the fleet, less if its city has more people than the
  target, and becomes a shipment to its city; the rest waits for the end. The part is of all that this blockade has searched, so
  many small shipments save nothing. What comes from Rome passes.
- **Goods that leave** a closed port, tributes and loot, only wait: they already belong to somebody else. So nobody but the
  governor of the port loses goods.
- What waits has a time of arrival all the same, the end of the blockade and the way that is left. If nobody told that the
  blockade is over, the goods would arrive nevertheless.
- **Escorts** go to any port, also to that of their own city, and need no hours. They stay for `escort_duration`.
- **When fleets meet**, whoever comes needs more soldiers than there are: with as many, those who were there keep the port. All
  the escorts of a port count together. The loser loses half of its soldiers and goes home, the winner fewer, the more so the
  larger it is. So there is never an escort and a blockade in the same port. The own escorts do not fight the own blockade: they
  go home.
- **How it ends.** Its time is over, it is called back, an escort breaks it, the port gets a shield, or the city of the
  fleet loses a siege against the governor of the port. Then nobody can close that port for three times as long as it was
  closed: a port is open at least three quarters of the time. Time goes on while the server is stopped, but what it needs to
  notice the end does not count for this.
- **Who knows.** The fleet that comes is as secret as an army. A closed port is seen by everybody on the map. Its governor, that
  of the fleet and whoever waits for goods hear how it begins and ends.
- `claudius-world audit` checks that each closed port has its fleet, that it holds only what it may and not for ever, and that what
  it took is what the ledger says.

## Neighbours

Some cities are governed by the server, so that whoever plays alone finds somebody to trade with and somebody to beat. For
the players they are cities as any other, with a sign on the map. Everything is in `src/neighbours.rs`, the tables in
`migrations/0007_neighbours.sql` and the numbers in `[neighbours]` of `world.toml`.

- **Only rows.** `cities.neighbour` is the strength, 0 for a city of a player. All belong to one account that has no key, so
  nobody can log in as it, and whose name no player may have. They have no stage, no snapshot and no worker. Nobody asks their
  simulation for goods nor denarii: the account of the city in the ledger gives them in the same unit, however far below 0 it
  goes, and what arrives at its gates is always taken in.
- **Where.** They settle one per second until there are `count`, but never when only `min_free_places` are left for players. First
  those that sell what fewer than two others sell, then those near the cities of players. Until one has settled
  (`settling`) its place counts as free: if a player founds a city there, the neighbour goes to another place in the same unit.
  They are never taken away.
- **Trade.** Their orders are in the market like those of others. Every `period` they are filled up again
  (`economy/offers.rs`), all at the same time: each one sells what its land gives, and `buyers` of those that lack a good buy it.
  The amounts are of all of them together, so more neighbours do not mean more goods. They sell dearer and buy cheaper than two
  players would agree on, and pay more than Rome.
- **Prices** (`neighbours/prices.rs`, `[neighbours.prices]`). When a period begins, both prices of each good go a quarter of the way
  to those that its trade in the last one deserves: from 112 % if nobody bought to 160 % if everything was sold, and from 106 % if
  nobody sold to them to 80 % if they bought all that they wanted. The first third of the loads has that price, and the other two
  worse ones, so a large order costs more for each load than several small ones. `price_history` keeps a week for the graph, and
  `last_trades` the last deal between any two cities.
  - Some news change one price for six periods. They are always true, there is one at a time, and everybody hears them two
    periods before (`WorldUpdate::News`).
  - The server refuses to start with numbers that would let somebody earn by carrying goods in a circle: from them to them, or
    between them and Rome, also with news.
- **War.** They can be besieged at any hour, and nobody needs permission: it is no act of war, so the attacker keeps his
  shield, and there is no tribute (`RequestError::Neighbour`), blockade nor escort. When a battle opens, `raise_town` founds the
  land with its own seed, and `SIM_SYS_RAISE_TOWN` fills it with streets, houses, a garrison and walls, always the same ones.
  From there on it is a siege as any other, with replay and recovery, but the town is thrown away afterwards.
- **Loot** (`neighbours/loot.rs`): denarii, and goods of its land, both from the account of the city. Whoever loses has a
  shield, and is whole again after it, but not for the player who won: `war.loot.repeated_percent` of what the loot was worth is
  left for him, and it grows back evenly, from nothing to all of it in `loot_recovery`. It is computed from the battles that he
  won, so nothing else is stored. `WorldUpdate::LootLeft` tells only him, when he comes and after each victory.
- **Revenge** (`war/revenge.rs`, `[neighbours.revenge]`). After a victory over a neighbour its garrison may march to the city
  of the winner. Whoever never attacked one never sees such an army.
  - It is decided in the unit that ends the battle. None comes if the city has a shield at that moment or few people, if another came in
    the last `rest`, or if the neighbour already has one on the road. It arrives `delay` later at the earliest, within the hours of
    siege, and turns back if the city has a shield by then.
  - It is a march as any other (`marches.is_revenge`), secret until `warning` before it arrives, so allies can help and the governor can
    command or leave it to the computer.
  - The siege is shorter and its damage limited to a few percent. The army takes nothing, asks for no tribute, and there is no shield
    afterwards: neither as a reward for losing nor as a price for having won.
  - If the city resists it gets a prize in denarii, for those that fell, from the account of the neighbour (`Notice::Prize`).
    It is not in the loot of the battle, because older games would say that it was lost.
  - Survivors do not walk home, since nobody waits for them: the march is over.
  - `claudius-world audit` checks that only neighbours take revenge and that they took nothing. `chance = 0` turns it off.
- Everybody knows the garrisons (`WorldUpdate::Garrisons`), one for each strength. The numbers of the towns were measured with the
  computer on both sides: run `tests/towns.rs` again after changing the war or `town.c`.
- They do not count as players: not for the quotas of Rome, nor for `populate.py`.

## Goals

Why to go on after the first hour: what Rome asks for, rankings, and seasons with winners. Nothing here punishes anybody, and glory
buys nothing. It is all in `online/crates/world/src/goals/`, its tables in `migrations/0008_goals.sql`, its numbers in `[goals]` of
`online/config/world.toml`, and the screen in `src/window/online/goals.c`.

- It only counts what the rest of the server tells: `goals::on_deed` gets a `Deed` (a founding, a month of a city, the trades of
  an order, a siege with a winner) in the unit where it happened, so it counts once like the event itself. No city is asked for
  anything. If the counting fails, its part of the unit is undone and logged, and the trade or the siege goes on.
- **Requests.** Every city has three open ones. A new city begins with seven first steps, in order: people, food, a sale, a
  purchase, more people, taxes and a fort. One that existed before skips those it has already done, which its next monthly report and
  the ledger tell. The others are chosen in `choice.rs`, a pure
  function of what the city is: goods that its land gives or lacks, a bit more people, culture or prosperity than ever, some
  trading partners. Winning a siege is only for cities of 1500 people, and never chosen as the only thing to do. Nothing expires.
- A fulfilled request pays by itself: glory, and denarii from Rome in the ledger with the name `request <id>`. After five in
  24 hours the next ones wait, and a city gets at most 12,000 Dn in 7 days, then only glory. One request can be exchanged
  every 12 hours. A city of 1000 people that does what it always does gets some 1000 to 2000 Dn a day, and pays 8000 Dn of
  wages in one hour.
- **Rankings** are of governors: people, trade, culture with prosperity, war, glory, and what they gave to the great work. Trade counts what the goods are worth and not
  what was paid, 5000 Dn a day for each pair of cities at most, and nothing between own cities. A siege counts by its merit
  (`war::merit`), half as much each time that the same city loses again. What is done with a neighbour counts half, and neighbours
  are never in a ranking. The first ten and the own place are sent to who asks, never to everybody.
- **Seasons** last 28 days. When one ends (or when the server starts, if it was stopped) the first three of each ranking get a title
  that everybody sees on the map during the next one, and that `titles` keeps for ever. Of two with the same points the first is
  who had them before. Only the points of trade, war, glory and building begin again: cities go on.
- `claudius-world audit` checks that Rome paid what each request says and nothing else.

## The great work

One thing in each season that is too large for one city, and that everybody uses: a lighthouse or a road, in turns. It gives denarii
and goods somewhere to go when a city is ready, and governors a reason to need each other without a war. It is all in
`online/crates/world/src/works/`, its tables in `migrations/0011_works.sql`, its numbers and places in `[works]` of
`online/config/world.toml`, and the screen in `src/window/online/great_work.c`. The simulation knows nothing about it.

- **Stages.** There are three, and each one asks for denarii and two goods (`WorkNeed`). A stage takes a week at least: when it is
  ready before, the next one is announced with what it will need, but not how much. It begins only with half a week left. When the
  season ends the work is closed as it is, and what was built stays on the map (`Monuments`). A season with less than a week left
  gets none, so a server that is updated in the middle of a season begins at once or waits for the next one.
- **Size** (`stages.rs`). It is decided when a stage begins, and does not change: a recipe for every 2000 people in the cities of those
  who were there in the last week, with a least and a most for each city. Nobody knows how rich they are, so it learns from the
  stage before, also from one of another season: larger if that was ready early in its week, the same if it was ready in the week, and
  smaller if it took longer. Of one that was never ready it counts how far it got.
- **Nobody builds it alone.** For a week a governor may give three equal parts of each good at most, counted with one part for each one who
  plays. Then anybody may give what is missing, but it is worth no more glory than those three parts. With three governors or fewer
  there is no limit.
- **A gift** (`gifts.rs`, `Purpose::Work`) leaves the city like the goods of an order, and is in the ledger from the city to Rome with the
  name `work <gift>`. It has no way to go, and nothing can stop it. What was asked for and did not arrive yet is not missing for the
  others. If the city has fewer, the gift is what there was, and the governor is told when there was nothing. An answer that
  comes after the season ended counts for whoever gave it, and builds nothing.
- **Thanks.** An equal part of a stage is worth 40 of glory, and who gives half of one is a builder of that stage. The goods of a
  builder, sold or bought, need 10 % less time on the road (by sea with a lighthouse, by land with a road) for each stage, until the
  end of the next season: `works::faster` in `economy/shipments.rs`. It is the better one of the two ends, never both, and **armies and fleets
  never travel faster**: who builds more is not stronger in a war. The first ones have a title, and their names are on the map.
- `claudius-world audit` checks that each gift is in the ledger once, that a stage has what its gifts say, and that it is ready when
  nothing is missing and not before.

## Governors with each other

Pacts, alliances, messages and gifts are in `online/crates/world/src/society/`, their tables in `migrations/0009_society.sql` and
their numbers in `[society]`. The simulation knows nothing about them. Only who has a city takes part, and Rome's cities never do.

- **Peace** (`society::are_at_peace`) is a pact between two players, or being in the same alliance. The war asks for it when an
  army or a fleet leaves and when it arrives. When peace is made, what is on its way turns back and a closed port is opened;
  a siege that has begun goes on, and so do tributes and escorts.
- **Nobody is stabbed in the back.** Ending a pact, leaving an alliance or being removed from it leaves a row in `pacts` with an
  end, `notice` later. Until then it is peace like any other, and an offer that is accepted makes it last again.
- **Proposals** are offers of peace and invitations. Two that cross are an agreement. They can be withdrawn, they get old, and
  there is a limit for each day and for the same person.
- **Alliances** have a founder, who can remove members; the oldest member takes the place of a founder that leaves, and the last
  one closes it. Any member invites. Everybody sees who is in which. Members can send legions to each
  other's cities ([reinforcements](#in-the-world-server)): when the alliance between two ends, in any of the three ways, those
  legions go home in the same unit.
- **Messages** are kept, some of the last ones of each conversation, for a time. Whoever is in a conversation reads it by asking
  for it (`ReadMessages`), and until then only knows how many are new. Who joins an alliance does not see what was said
  before. The chat of the empire is written down too, and comes before `SyncDone` to whoever connects.
- **Silence** between two players works in both directions, and is told as it is: no messages, no proposals, no gifts.
- **Gifts** (`economy/gifts.rs`) leave a city like the goods of an order (`Purpose::Gift`) and then are a shipment like any
  other, blockades included. They are not trade: they do not count for the deeds of a player. The limits for each day of UTC
  are for who sends and for who receives, from everybody together, so many accounts can not feed one city. Those between
  allies are counted apart. What the city did not have does not count.
- **Private is private**: what concerns somebody goes out with `Unit::publish_to`, and every request is checked against the
  account of the connection. Whatever is asked with the number of something that belongs to others is `NotFound`.
- `src/society/tests/everything.rs` does thousands of random things with the clock in the hand, and compares what each player was
  told with what a new connection would tell. `tests/world/society.rs` does it through the protocol, with a spy, floods and huge
  texts. `src/society/tests/old.rs` starts with a database of before.

## Languages

`TR_ONLINE_*` are complete in English, Spanish and Portuguese. Words and rules for whoever writes them: `GLOSSARY.md`. For players:
`LANGUAGES.md`.

- The texts of the original game have the language of its files, and `locale_last_determined_language()` tells it: what corrects those
  files goes on asking that. The setting `ui_text_language` (empty, `en`, `es` or `pt`) only decides which table `translation_load()`
  takes, and `translation_language()` tells it. Without a choice the texts follow the Caesar III of the player. The choice is only offered when
  the original texts have the western encoding, because the fonts have the letters of one encoding.
- `game_choose_text_language()` changes it at once, also in a city that is being played: it loads the texts and what points to them,
  and never what the simulation reads.
- Goods and legions have names in `c3.eng`. The online windows ask `online_text_resource()` and `online_text_legion()`, which use our
  own names (`TR_ONLINE_RESOURCE_*`, `TR_ONLINE_LEGION_NAME_*`) when the chosen language is not that of the original game.
- `online_text()` puts the arguments in a text and chooses between one and many, `online_text_number()` writes a number as the language
  does. The server sends numbers, ids and what players wrote: the sentences are in the tables. [Panels](#panels) are the only
  exception.
- `test/translation/check.sh` compiles the tables and names every text that is missing, that lacks or adds an argument, or that has a
  letter outside the fonts, and fails if a language is near the end of the memory for texts (`TRANSLATION_BUFFER_SIZE`).
  `cargo test -p claudius-sim-id` runs it, and so does the CI. `--report` lists the translations that are much longer than the English.

## Panels

Windows that the server describes and the game only draws, so that a new one needs neither a new game nor a new simulation: a notice,
or something to choose. The player reads "notices of the empire". They are in `online/config/panels.toml`, which says all that can be
in one, and are read when the server starts; `check-config` says what is wrong in them. A mistake in a panel keeps the server from
starting, also in one that is not enabled, so look before you stop it. Settings of before the panels are fine: then there are those of
the file that comes with the server, all of them off. Whoever is playing comes back by himself and has the new ones.

```
 panels.toml ─► world/src/panels.rs ─► WorldUpdate::Panel ─► net/src/panels.rs ─► net.h ─► client/panels.c ─► window/online/panel.c
                        ▲                                                                                          │
   the same rules ◄─────┴──────────── ClientMessage::Panel (names of the panel and the button, numbers chosen) ◄───┘
```

- **The server says what, the game says where.** A panel is a title, some parts one below the other (paragraph, product, bar, row of a
  list, number to choose) and three buttons at most. There are no coordinates, colours, fonts, pictures of its own, addresses, files or
  programs. `panel.c` is made with `ui.c`, so keyboard, focus and the reason of a button that is off are as in every other window,
  and what does not fit goes to another page.
- **The texts are the only sentences that the server sends**, in English, Spanish and Portuguese at once, all of them required. It is an
  exception for what is not known when a game is made. Everything else goes on sending codes: a text in a panel cannot be corrected by
  `test/translation/check.sh`, and does not exist in the other languages that the game may have. Do not use panels for what a
  notice or a window of the game says already.
- **A button can do nothing that its player could not do.** Either the game does it (close, open one of six windows), or the server is told
  which button it was. What it does then is only written in the server, and ends in a `ClientMessage` that goes through the same
  rules, limits and books as if the game had sent it. `on_press` does not trust the numbers, the names nor that the button could be
  pressed. `tests/world/panels.rs` compares the journal of a city whose governor pressed a button with that of one who did it by hand.
- **Both sides look at everything**: `Panel::check` in `protocol/src/panels.rs` has the limits of size, number and letters. The game does
  not open a panel that breaks one or has a part of a kind that it does not know: it writes the reason in its log and goes on
  without it. This is why a panel travels sealed, as bytes with a length: a bad one cannot spoil the message around it. `Dialect`
  looks inside, so that a new kind of part does not go to a game that came before it.
- **Nothing jumps in front of anybody.** A sign over the city has the title until the player opened it. Then it is in the menu and on the
  map. The game remembers what was read by the content (`read_panels` in `online.ini`), so a panel that changes is new again.

To add a kind of part, a window that can be opened or something that a button does:

1. Something that a button does: `Button` and `Deed` in `world/src/panels.rs`, and a line in `panels.toml`. Nothing changes in the game.
2. A part or a window: a variant at the end of `PanelPart` or `PanelScreen`, [as in any message](#what-has-to-be-the-same), and then
   `abi.rs`, `net.h` and `panel.c`. Games of before do not get the panels that use it.
3. A panel that is not the same for everybody: a rule can send `WorldUpdate::Panel` to one account with `Unit::publish_to`, and a new one
   with the same name takes its place. Its buttons need a name that `on_press` knows. Nobody does it yet.

Pictures and animations that the server sends are not there: they need a limit for what is downloaded, a place to keep it, and
somebody who looks at them.

## New versions

The game replaces itself with the last release: `RELEASES.md`. Nothing of it is part of the simulation.

### What has to be the same

A game enters a server when two things are right. The less that they ask for, the fewer the days on which everybody is updated together.

- **The simulation is the same.** `online/crates/sim-id` makes its identity from the C sources that can change a city. Two directories of
  `src/online` do not count: `client`, and `query`, which has what the game asks its copy of the city, such as how many loads would
  still fit. A new question goes to `query` if only the game asks it and if it leaves the city as it was; what the city itself needs
  to go on is simulation. Two tests guard the border: nothing of the simulation includes something from there (`sim-id`), and
  `sim-sys/tests/queries.rs` asks every question that is declared in those headers in each of 1700 ticks and compares the city with
  one that nobody asked. A question that is not in the test makes it fail.
- **Each side understands the protocol of the other.** `PROTOCOL_VERSION` is what a program speaks, and `OLDEST_PROTOCOL` the oldest version
  of the other side that it still talks to. The game says its version in `Hello` and the server in `Challenge`, and both keep to the
  lower one. Whoever knows more leaves out what the other does not know: the server in `Peer`, through which everything passes that
  a player gets, and the game in `Client::send`, where the player reads that the server is of an older version.

How to add something to the messages:

1. A new variant at the end of an enum (postcard writes its place, not its name). What already exists never changes, not even with one
   more field: a new variant is the way to say it in another manner.
2. If the players already have the current version, `PROTOCOL_VERSION` grows by one.
3. `UPDATE_MESSAGES=1 cargo test -p claudius-protocol --test messages` writes in `messages.txt` since which version it exists. From
   there `Dialect` knows what an older game cannot read. Nobody has to remember it: without this the test fails.
4. An older game does not hear of it, so the rules cannot count on that it did. If somebody waits for an answer, the older game gets
   the nearest one that it knows (`Dialect::translate`).

`.ci_scripts/messages_check.sh` compares the list with that of the last release. If something has to change that the players already have,
`OLDEST_PROTOCOL` grows too, and that is an update day. `Hello` and `Goodbye` never change, so that also then each side can say what is
wrong. `tests/world/versions.rs` plays with a game of the last version on a server of the next one, and
`Dialect::of_the_future` makes such a server from what exists today.

## The world server

- A **stage** is one worker process and what surrounds it: a city, or a battle on a copy of a city. It owns the clock, gives
  every input a tick, writes the journal and sends the turns to whoever is watching.
- The **empire** is the shared state: market, ledger, marches. It changes only through `empire::Unit`, one at a time.
- They talk through the database, so a crash at any point loses nothing:

```
  rules ── Unit::push_input() ──► inbox ── stage gives it a tick (same transaction) ──► journal ──► worker
  rules ◄── on_event(), in one Unit together with seen_events and confirmed_tick ◄────── events ◄──┘
```

- Recovery of a stage: load its last snapshot, run the journal, and go on at least until `confirmed_tick`, dropping the events
  that are already in `seen_events`. A snapshot at tick T is only stored after the effects of all events up to T were
  committed; then the journal and the events up to T can be deleted.
- A stage has one owner: whoever opens it raises `stages.epoch`, and every later write checks it. A server that was left
  behind, or a second one, cannot change anything.
- A worker that dies is replaced and simulates the journal again. If it dies again, the inputs are applied one by one to
  find the one that kills it, which goes into quarantine (`journal.quarantined`): it never happened, and whoever sent it is
  told. The row stays in the journal to find out why. A stage that cannot go on anyway is given up (`stages.failure`) and tried again later. An event whose rules fail five
  times is put aside in `failed_events` and the city goes on. All of this needs somebody to look: see the metrics
  `stages_failed_total`, `inputs_quarantined_total` and `events_failed_total`.
- A city without its governor sleeps after a time, see Time: snapshot, no worker. An input pushed with `Delivery::WakeUp` wakes
  it up for a moment, any other waits.
- **Updates**: stop the server with SIGTERM and wait for it. It saves every city, so the new version starts from snapshots
  only. Shortly after a crash some cities may still wait for a place (`stages_waiting`), and those stay with their journal: let
  them have their turn before an update. After a crash the journal would be simulated by another version of the engine and
  could end differently: the server does it, with a warning. The engine has to load the snapshots of older versions: a new `SNAPSHOT_VERSION` or
  `EXTRA_STATE_VERSION` needs code that reads the previous ones. A new section at the end of `SECTIONS` in `sim.c` does not:
  where it is missing, the city begins without that state. A city that cannot be loaded is given up without touching
  its snapshots, so going back to the previous version brings it back.
- `claudius-world replay <battle>` simulates a finished battle again from `battle_replays` and compares the end.
- **Sensors** (`src/sensors.rs`, tables in `migrations/0012_sensors.sql`): how the game goes, for whoever decides what to change
  in it. `claudius-world sensors [DAYS]` answers who comes back, how the cities go, who gets into debt and out of it, who collects
  taxes, what governors decide, who trades with whom, which goods some sold to Rome while others bought them there, which requests
  are of use, and who builds the great work. It names cities by their number and players not at all, and it only reads.
  - `city_days`: what each city of a player said in its monthly reports, added up for each day in UTC. Months with and without the
    governor are apart, because without him nothing gets worse. It is written in the same unit as the effects of the report, so
    a crash neither loses a month nor counts it twice.
  - `visits`: when a governor came and left, and how the city was. How long he stayed is in ticks, that do not pass while the server
    is stopped. `city_commands`: how often he gave each command in a day, without what it said. Both are written with the journal.
  - Everything else was already remembered by the ledger, `goal_requests` and the tables of the great work.
  - No rule reads them. What only the engine knows comes with the monthly report (`SIM_EVT_CITY_REPORT`): the tax rate, how many people
    the collectors reach, the mood, and what is left to pay of the agreement with Rome.
  - They stay for as long as the city does, and go with it.
- **Packaging**: `online/deploy` has the Docker image of the server and a `compose.yaml` with its database. `online/deploy/debian`
  is the other way, without Docker: `package.sh` builds and packs the server for Debian 13 on Intel/AMD, and `install.sh` in the
  package installs or updates it with a systemd service, a firewall to begin from, and a copy of the empire every night. It keeps
  the settings of the server and shows where they differ from those of the new version.
- **Atlas**: `online/scripts/atlas-deposits.py` chooses the seeds of the places so that iron, marble and gold are only in the
  regions where Rome had them. A city keeps its land for ever, so run it before the empire has players, or it only counts for
  the free places. Run it again after changing `land.c` or `founding.c`: other seeds may have the deposits then.
- The configuration is `online/config/world.toml`, the places of the empire are in `online/config/atlas.toml` and the
  [panels](#panels) in `online/config/panels.toml`.
- A unit costs a few milliseconds and there is one at a time, so the ceiling is some hundreds of requests per second for the
  whole empire. Playing a city does not use units.

## Testing

- `online/target/release/examples/simtool <map or .clsn> <ticks> [--reload-at N] [--out FILE] [--report]` runs a city.
- `online/scripts/determinism.sh [quick|full]` checks rules 3 and 4 with whole cities: several processes, saving and loading,
  garbage in the memory, other compilers, Linux in a container, the engine of the client with the original graphics, sieges, and
  damaged snapshots. `cargo test --release -p claudius-sim-sys` is the short version. Run it after any change of the simulation.
  To find what differs, `simrun` (made by `online/scripts/build-simrun.sh`) has `--report`, `--describe` and `--explain`.
- `online/target/release/examples/landsurvey <map or land>... [--first SEED] [--seeds N] [--uses] [--pictures DIR]` measures
  and draws lands.
  `cargo test --release -p claudius-sim-sys --test lands` checks what every land must have, and `every_kind_of_land_can_be_besieged` in
  `tests/war.rs` that armies come in, take the center, and get out. `CLAUDIUS_TEST_LANDS=1000` tries that many seeds of each kind.
- State that the simulation keeps between ticks in a static variable must be in the saved game or in `extra_state.c`. The run of
  the script that visits another city before each load finds what was forgotten.
- `online/target/release/examples/battles --leave` says what happens to a legion that is told to leave its fight, with each order.
- `online/target/release/examples/battles [-j PROCESSES]` prints who wins between armies of several sizes on sixteen lands,
  without walls and with 0 to 16 towers, how long it takes, and the time of each tick. The same numbers every time. `--save`
  and `--against` compare two engines, `--trace` tells one battle, and with `--allies N` that many legions of the defence are
  those of allies, who come `--late MINUTES`. Four attackers against four win 26% of 120 battles, against 2+2 31%, against 2+2
  that come after three minutes 28%, and after six minutes 47%. What to expect of equal armies: eight minutes, the attacker
  wins half of the times without walls and one of five against four towers.
  With `--types all` each army has only one kind of soldiers. With `--plans formation,flank` one side is not the computer but
  a plan of `tests/common/plans.rs`, which gives two orders every two seconds as somebody with a mouse does: `3v4` are three
  legions with the plan against four without it, and in half of the battles they attack. That says whether the better
  commander can win with fewer soldiers. Each percentage has its interval, because 48 battles say it with an error of 14
  points: compare two versions with the same samples, and with `--samples 48` or more, since on some lands one side nearly
  always wins. A battle is over in other places after a change of the rules, so `claudius-world replay` only repeats those of
  the same version. `cargo test --release -p
  claudius-sim-sys --test war` has the rules of the war.
- Every setting of the game (`CONFIG_GP_*`) must be imposed by the server, see `is_gameplay_key()` in `core/config.c`, or players who
  changed it leave the city of the server. The settings are part of the hash: compare hashes only between builds of the same code.
- `src/war/tests/everything.rs` makes eight cities with a model of the engine fight for some weeks, with crashes in the middle
  of the units, events that come twice, lost inputs, broken battles and hours without a server. At the end every soldier is at
  home or in the list of the fallen, no load is missing, and only the tributes of those who won have ended. `CLAUDIUS_FUZZ_SEED`
  repeats one run and `CLAUDIUS_FUZZ_STEPS` makes it longer. Fleets close ports and escort them there too, while goods travel,
  and the governors make peace and end it whatever their armies are doing.
  What a blockade does to a full market is in `src/economy/tests/everything.rs`. `tests/world/war.rs` does the same with the whole
  server and fake cities, and `tests/world/real_war.rs` has two wars between cities of the real engine, one with a server that
  dies three times. `real_allies.rs` is the same with the legions of an ally. They need the programs of `economy.rs`. If a
  soldier is missing, `tests/world/war.rs` tells the history of his city: its legions, and how it was when each siege began.
- `cargo test --release -p claudius-world --lib war::tests::speed -- --ignored --nocapture` measures 500 cities after 100,000 wars.
  With 0.5 ms for each trip to the database: 3 ms for the timer with nothing to do, 17 ms to send three legions, 111 ms for ten
  sieges to begin, 22 ms for one to end. 500 armies that wait for the same minute need 5.6 s, in units of ten sieges.
- `cargo test -p claudius-world` runs the server with fake cities (`claudius_world::testing`), killing workers, servers and
  connections. The tests in `tests/world/real.rs` use the real worker, `cargo build --release -p claudius-sim-worker` first.
  `tests/world/economy.rs` makes two of those cities trade, by hand and by their rules, and needs `citygen` too:
  `cargo build --release -p claudius-sim-sys --features testkit --example citygen`. Build both again after changing the engine.
  With `--garrison` it makes peace with the natives for 228 days: they may kill a soldier on his way to or from his fort, which is
  a rule of the game, and the tests of wars count every soldier.
- `cargo test -p claudius-world --lib goals` is about requests, rankings and seasons with a clock that is set. With `--nocapture`,
  `what_a_normal_city_gets` prints the denarii of each day: look at it after changing the numbers. `speed_with_a_thousand_cities`
  is a measurement: 15 to 25 ms for a month of a city, 6 to 13 ms for all the rankings, in a debug build.
- What takes long in one unit makes everybody wait, and nearly all of it are trips to the database. So whatever happens to many
  cities at once asks for all of them together: the deals of one order (`Deed::Trades`), the glory of everybody when a season
  ends. `Empire::questions` counts what a unit asks in the tests, which is the same on every computer.
- `src/rules/tests.rs` takes a database of version 6 with two cities, orders, goods on the road and a tribute through its first
  ten minutes with all the timers of the server, which crash now and then, and then through a week and two months without a
  server. `cargo test --release -p claudius-world --lib rules -- --ignored --nocapture` measures a realm with 1000 cities, 9000
  orders and a year behind it: 50 ms for somebody who connects, 1 to 3 ms for each timer, 3 ms for all the rankings and half a
  second for the end of a season. It also says which tables were read without an index.
  `stage::effects -- --ignored` does it with the month of a city: 4.5 ms, nearly all of it trips of 0.34 ms. With a rule for
  every good in each of the 1000 cities a month with nothing to do takes 3 ms and nobody else waits for it. The worst one, when all 19 place
  an order, takes 25 ms and 26 questions.
- `cargo test --release -p claudius-sim-sys --test towns` besieges neighbours of every strength with armies of several sizes, and
  `--test livelihood` lets a city of 800 people live from what the neighbours buy. `cargo test -p claudius-world --lib
  neighbours::tests::day -- --ignored --nocapture` prints a day of empires with 2, 10 and 60 players: what they earn and pay, and
  which goods are sold out. With `an_empire` or `lands` instead of `day`: the money of empires of 1 to 100 cities of every size, and what
  each land is worth. Run them after changing the numbers of `[neighbours.goods]`, of `[neighbours.prices]` or of Rome. `examples/economy` of `claudius-sim-sys`
  measures goods, houses, stages and taxes with the engine, and `economy old` opens the cities of another version.
- `cargo test -p claudius-world --lib works` is about the great work, with a clock that is set and cities that answer what the test says.
  `everything` does random things, with crashes and answers that come twice, and compares what each player was told with what a new
  connection would tell; `CLAUDIUS_FUZZ_SEED` and `CLAUDIUS_FUZZ_STEPS` work there too. `works::tests::months -- --ignored --nocapture`
  prints how long the stages take with 1 to 100 governors: look at it after changing the numbers. `tests/world/works.rs` builds
  with a city of the real engine and a server that dies in the middle. `claudius-bots --gifts N` lets simulated players give: a
  hundred of them gave 2,250 times in two minutes to a server that was killed twice, and nothing was missing. A hundred gifts
  in the same moment take a second, in which the market waits too.
- `cargo test -p claudius-world --lib economy` is about money and goods. `CLAUDIUS_FUZZ_SEED` and `CLAUDIUS_FUZZ_STEPS` choose
  what the property test does. It must fail when a rule is broken on purpose: try it after changing the rules.
- `cargo test --release -p claudius-world --test world measure -- --ignored --nocapture` measures a hundred cities.
- `cargo test --release -p claudius-world --lib economy::tests::speed -- --ignored --nocapture` measures a market of 9000 orders. On
  2026-12-22, with the database in Docker on a busy Mac (0.4 ms for each trip to it), placing an order took 3.4 ms, a trade 5 ms,
  and the timer with nothing to do 1.7 ms (medians). A trade with 100 orders at once takes 51 ms.
- `claudius-bots` (`online/crates/loadtest`) are players without a screen: the network library of the game against a real
  server. The mirrors among them also run the simulation and compare hashes, so a server on Linux and the bots on another
  system are the test of determinism that matters. `online/scripts/populate.py` turns the cities of a test server into grown
  ones first.
- Measured on 2026-12-22, server in Docker on Linux arm64, bots on macOS: 100 cities of 7,800 people on average (the largest
  26,000) with 100 players use 0.95 cores and 1.4 GB, no tick later than 150 ms, all the hashes the same. With each player giving an
  order per second (`--commands 1`), 1.2 cores, 1.5 GB, the longest wait 365 ms, no ticks dropped, all the hashes the same. After `kill -9` of
  the server, 40 players were back in their cities 2 seconds later, the start of the new server included.
- The same 100 players also trading (`--orders 0.5`, 50 requests per second in the empire): the market answers in 23 ms (median),
  242 ms (95%), 470 ms (worst), and `claudius-world audit` finds the books right. That needs the database next to the server:
  through the port forwarding of Docker Desktop each unit took 17 ms instead of 5, and 20 requests per second waited 0.7 s.
- War on 2026-12-22 (`populate.py --garrison 5`, `claudius-bots --commands 0.5 --orders 0.2 --marches 2`, a `[war]` with marches of one
  minute and sieges of three): 100 players building, trading and fighting 64 sieges in four minutes, up to a core and 1.6 GB, 20
  ticks per second, no wait for a turn over 174 ms, the market in 20 ms (median), 24 ms (95%) and 191 ms (worst). `kill -9` of the
  server in the middle: the 100 players came back by themselves, the 26 sieges that were being fought went on, all 285 hashes were
  the same, and `claudius-world audit` found the books and the armies right.
- 30 minutes of 12 grown cities on Linux followed by the simulation on macOS, one order per second each: 4296 hashes, all the same.
- Change of version on 2026-12-22: `kill -9` of a server with 100 grown cities and 100 players building and trading, and then the
  next version on the same database: every city came back with its journal simulated again, the players went on without a
  difference in the hashes, and the books were right.
- Database tests use the server in `CLAUDIUS_TEST_DATABASE_URL` (default `postgres://postgres:claudius@127.0.0.1:29432/postgres`)
  and create a database of their own. Start one with
  `docker run -d --name claudius-online-pg -e POSTGRES_PASSWORD=claudius -p 127.0.0.1:29432:5432 postgres:17-alpine`.
- The client runs without a screen with `SDL_VIDEODRIVER=dummy SDL_AUDIODRIVER=dummy SDL_RENDER_DRIVER=software`.
