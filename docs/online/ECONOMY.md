# The economy in numbers

What the cities earn, pay, make and need, measured with the real engine and the real server, and the rules that follow from it.
[ARCHITECTURE.md](ARCHITECTURE.md#money-and-goods) says how it works. Everything is per **real hour at normal speed**: 7.5 years of
the game, 90 months. Difficulty 2, wages of 30 and taxes of 8 % unless it says something else.

## Where denarii come from and go to

| Created | How much | Limit |
| --- | --- | --- |
| Taxes | 1,300 per hour in a city of 400 people, 24,000 with 2,000, 112,000 with 6,000 | the mood of the people |
| Neighbours buy | up to 118,000 per hour, all 20 together, at [80 to 106 % of the price](#prices), and up to 15 less for a large order | their quota of each hour |
| Rome buys | at 50 % (80 % with a single city of players) | 2 to 60 loads per good and hour, twice as much for a single city |
| The mint | 500 for a load of gold, that costs 350 | the gold: 33 loads per hour of two mines, 16,500 Dn |
| [Loot of the neighbours](#loot-of-the-neighbours) | 4,000 to 24,000 for a victory, half of it goods | half is left after each one, and it is whole again after 14 days |
| Whoever resists their revenge | up to a quarter of that loot, for the soldiers that fell | one every 48 hours |
| Requests of Rome | 1,000 to 2,000 per day | 12,000 in 7 days |
| A new city, and its rescue | 7,500 at the start, 4,500 the first time it is in debt | once |
| Agreement with Rome | the whole debt leaves the treasury | only beyond 5,000 of debt, and it is paid back: a quarter of the profit of each year |
| What a city loses in a month without its governor is given back | its wages less its taxes | a tenth of the speed, 24 hours |

| Destroyed | How much |
| --- | --- |
| Wages | 22.5 for each worker: 4,200, 20,600 and 58,300 in the three cities above |
| Levies of buildings | 180, 1,440 and 8,600 |
| Neighbours sell | at [112 to 160 %](#prices), and up to 30 more for a large order, raw materials and food only |
| Goods [outside of the walls](#what-does-not-fit) | 5 % of them every half an hour, 10 % of food, and what burns in a sack. Goods, not denarii |
| Rome sells | at 200 % (150 % with a single city) |
| Tribute to Rome | a quarter of the profit of each year, at least 50 to 500. Another quarter while there is an agreement to pay |
| Interest | 10 % a year of the first 5,000 of a debt: 3,750 per hour at most |
| Buildings, festivals, games, clearing rocks, thefts | what the governor decides |
| The [great work](#the-great-work) | what the governors decide: 24,000 and goods for 18,000 in a season for every 2,000 people, if everybody helps |

Between players denarii only change hands: the ledger of the server says so for each deal, and `claudius-world audit` checks it.

**Closed.** The online game had two leaks, both of the original game. The *salary* of the governor moved denarii from the treasury to the
savings, and back with a gift. That created nothing while he was there (10 years with the highest rank: 25,480 instead of 24,230,
only because the tribute was smaller), but a city whose governor is away gets back what it lost in the month, wages of the governor
included: 1,200 per year out of nothing, some 21,600 per day. A *bet* gave back 1.28 for each denarius during games (4,000 races),
and 0.73 without them. Now the city has a single purse, the treasury, and there is neither salary, nor savings, nor gifts to Caesar, nor
bets.

## Cities

| | Young | Growing | Grown |
| --- | --- | --- | --- |
| People, and houses | 400, shacks | 2,056, up to insulae | 6,128, insulae and 400 people in villas |
| Taxes / wages / levies | 1,275 / 4,238 / 180 | 23,940 / 20,610 / 1,440 | 112,320 / 58,320 / 8,640 |
| Left without any trade | **-3,142** | **+1,890** | **+45,360** |
| Workers in services, and left for the market | 42 and 122 | 286 and 537 | 1,317 and 778 |
| Food, loads | 158 | 925 | 2,749, 34 farms |
| Pottery, furniture, oil, wine | 0 | 34, 0, 0, 0 | 146, 88, 88, 18 |

- **Shacks do not pay their wages.** 1,000 people in tents and shacks pay 3,100 and cost 10,500; in hovels and casas 9,400; in insulae
  12,500 to 18,800; in villas and palaces 44,000 to 54,000, and those do not work. So a city lives on its own from some 2,000 people
  in insulae on. Until then it lives from what it sells: the first 7,500 Dn last 2.4 hours without trade.
- One product is enough for a young city: two workshops of pottery sell for 5,800 per hour to the neighbours.
- These are towns on paper with perfect streets, where every house sees the tax collector. In a real one of 1,100 to 1,800 people 61 %
  paid. With 60 % a grown city breaks even at 8 % and earns 33,000 at 12 %.
- Nobody dies of not trading. The houses stop at the level that the land allows, and the treasury goes down little by
  little: only the first 5,000 Dn of a debt cost interest, and Rome takes the debt over if the governor wants it.

### Taxes

| Taxes | Growing city | Grown city |
| --- | --- | --- |
| 8 % | 27,360, mood 90 | 128,070, mood 92 |
| 12 % | 41,040, mood 74 | 192,150, mood 76 |
| 16 % | 54,720, mood 58: fewer come | 256,230, mood 60 |
| 20 % | 68,490, mood 45: nobody comes | 315,975, mood 43: some leave |
| 25 % | 21,420: of 2,056 people 476 stay | 291,960: of 6,106 people 3,696 stay |

After 8 years. The best rate is the highest that keeps the mood above 50: 13 % in a plain city, 16 to 20 % with games, temples and good
wages. Above it the people leave and the thieves come (a real town with 16 %: 4,065 of taxes and 10,612 stolen). It is a choice with a
price, and it takes nothing from any other city.

## Empires

`an_empire`: cities of the three sizes, played three hours per day each and left alone the rest, with the lands of the atlas, the 20
neighbours and Rome. Their players make what sells best, bargain and pay the tribute. 60 % of the houses pay taxes. The first
city is a grown one, the second young, the third growing, and so on. One day, per city:

| Cities of players | More denarii per day | From its people | Neighbours | Rome | Tribute | Sold to other players |
| --- | --- | --- | --- | --- | --- | --- |
| 1 | 42,400 | 58,100 | -19,400 | 24,900 | -21,200 | 0 % |
| 2 | 23,600 | 25,000 | -7,400 | 19,100 | -13,100 | 0 % |
| 5 | 4,400 | 17,600 | -9,400 | 5,500 | -9,300 | 0 % |
| 10 | 10,700 | 17,100 | 4,700 | -1,800 | -9,400 | 2 % |
| 30 | 10,800 | 12,600 | 5,400 | 100 | -7,300 | 24 % |
| 100 | 11,800 | 13,000 | 2,600 | 2,800 | -6,600 | 59 % |

- **It works with one player and with a hundred.** Few players live from the neighbours and many from each other.
- **There is always more money.** 4,000 to 42,000 per city and day at 8 %, and 62,000 to 157,000 at 12 % (measured before the prices
  moved): nearly all of it are taxes of grown cities. Prices do not follow, because neighbours never ask for more than 160 %, or 250 %
  with news and a large order, and Rome sells everything at 200 %. So nobody is harmed, but denarii are worth less and less to who
  has them, and what is missing is something to spend them on.
- **Prices tell what is missing.** With 100 cities clay, timber and olives are sold at 153 to 171 % of their price, iron at 88 %, vines
  and stone at 73 to 82 %, marble and gold at 60 %, and what workshops make at 60 to 76 %.
- With taxes of 8 % one day leaves the grown cities between -27,700 and +73,900, half of them above 16,500, and the young ones between
  -10,700 and +8,500, half of them above 4,200. The size of a city decides, not its land.
- It is a model: the engine is not there, nobody attacks, and nobody changes what the city makes during the day.

### Prices

[How they move](ARCHITECTURE.md#neighbours). Before that the neighbours sold at 125 % and bought at 90 %, always. What it changes, in
the same model:

- **One or two cities have twice as much left** as with the fixed prices (18,600 and 10,800 then): what they buy and sell is little
  for 20 neighbours, so they buy near 112 % and sell near 106 %. From five cities on it is the same as before, within a fifth.
- **The young cities hardly lose by it.** Half of them have more than 6,800 left with 5 cities, 2,600 with 10 and 4,200 with 100,
  against 7,100, 1,200 and 4,100. The worst day is worse, -37,800 instead of -24,500 with 10 cities: a grown city that buys
  everything at any price.
- **Nobody earns by moving goods in a circle**, not even who makes a price go up and down: at the best moment it costs a seventh of what was
  spent. The server checks its numbers for that when it starts.
- To give single players less, raise `sells_at_least` and lower `buys_at_most` in `[neighbours.prices]`.

### Loot of the neighbours

What a neighbour gives to the same player is halved by each victory, and grows back in 14 days (`loot_recovery`). Before that it was
halved for good, so a city that was beaten a few times was worth nothing for ever. [How it works](ARCHITECTURE.md#neighbours).

- Denarii and goods per player and week, with one or three sieges a day, computed with the 20 neighbours and their shields:

| Players | Before | Now |
| --- | --- | --- |
| 3 | 103,000 / 129,000 | 101,000 / 143,000 |
| 10 | 94,000 / 140,000 | 101,000 / 156,000 |
| 100 | 33,000 / 34,000 | 34,000 / 35,000 |

- **So it is not a new source of denarii**, only one that does not dry up. The shields of the neighbours are what limits it when there
  are many players.
- Going to the same one every day does not pay: 4,000, 2,286, 1,429, 1,000, 786 and 679, against 4,000, 2,000, 1,000, 500 and 250.
- **Revenge is no danger for a city with soldiers.** Out of all the sieges that were simulated, the ten men of the smallest ones win 62 % against
  a city without legions and none against one legion. The 64 of the strongest win 75, 44, 25 and 12 % against none, one, two
  and three. A lost one destroys less than 1 % of the city, 2.9 % at the worst.

### What does not fit

136 loads of timber outside of the walls: 129 after an hour with the governor in his city, 105 after three and 77 after six. Of wheat
122, 80 and 42. The first half an hour is there to sell them or to build a warehouse, and nothing is lost while he is away. A sack
takes all of them: each soldier that is alive carries 4 loads home, so a full legion of 16 carries 64, and the rest burns.

### Rules of trade

A city can buy and sell by itself, as its governor told it in the trade advisor: one rule for each good, that either sells what there
is above an amount or buys until there is that much, never past a price. [How it works](ARCHITECTURE.md#money-and-goods).
The numbers are in `[economy.rules]`:

- **10 loads** are what a rule leaves in the market at the most (`lot`), filled up again every month of the city. Whoever already
  pays the price, or asks for less, gets or sells more at once: up to 200 loads a month, like any other order.
- **6,000 Dn an hour** are what all the rules of a city may spend, until its governor chooses something else (`budget`). They share it in the
  order of the goods.
- **500 Dn** are always left in the treasury (`treasury`), so a rule never makes a debt nor leaves the wages unpaid.
- They work once for each month of the city, 40 seconds with the governor in it and 400 in the slow time after he left. A city that sleeps,
  or that is under siege, trades nothing. A rule is not attention: a game that was left open goes back to the map as before.
- Nothing is dearer or cheaper for a rule, and Rome is not one of those it trades with, because its quotas are for who comes for them.
- **Neighbours deal at their own price**, also when the order of the player was there before theirs. An order that waits for them at 60
  used to pay 60 to a neighbour who came asking for 45, while who had looked a minute later paid 45. The prices of the neighbours are the same
  as before, so still nobody earns by moving goods in a circle. Between two players it is the price of who was waiting.

## The great work

[What it is](ARCHITECTURE.md#the-great-work). For each 2,000 people, with the goods at the price of the original game:

| Stage | Lighthouse | Road | Worth |
| --- | --- | --- | --- |
| 1 | 6,000 Dn, 60 stone, 40 timber | 6,000 Dn, 70 sand, 50 stone | 10,400 and 10,100 |
| 2 | 8,000 Dn, 30 bricks, 50 sand | 8,000 Dn, 60 stone, 25 bricks | 15,500 and 15,400 |
| 3 | 10,000 Dn, 15 marble, 20 oil | 10,000 Dn, 12 marble, 60 iron | 16,600 and 16,000 |

A grown city that gives its part spends some 127,000 in a season of 28 days, a third of the 15,000 per day that it has left at 8 %, and the
goods are what one workplace makes in two hours. So it is worth having and nobody goes broke for it. Stone and sand, which nobody needs
between monuments, and iron and marble get a buyer who comes back every season.

`works::tests::months`: cities of 700 to 6,000 people whose governors, if they help, give each day a third of the 800 to 25,000 that they
have left. Days until each stage was ready, and how large it was in percent of the table above:

| Governors, and who helps | First season | Second season |
| --- | --- | --- |
| 1 | 13, 7, not ready (100, 40, 40 %) | 2, 2, 4 (21, 32, 48 %) |
| 2, both | 10, 7, 7 (100, 50, 50 %) | 3, 8, 11 (50, 75, 75 %) |
| 5, three of them | 6, 7, 8 (100 %) | 2, 7, 12 (100, 150, 150 %) |
| 10, two of them | 9, 8, 8 (100, 56, 56 %) | 7, 7, 7 (56 %) |
| 10, six of them | 6, 7, 8 (100 %) | 2, 7, 12 (100, 150, 150 %) |
| 30, half of them | 9, 8, 8 (100, 56, 56 %) | 7, 7, 7 (56 %) |
| 100, 30 of them | 11, 8, not ready (100, 45, 45 %) | 7, 7, 7 (20 %) |

- **It is ready with one governor and with a hundred**, from the second season on at the latest. In the first one the last stage may stay
  open if those who help are poor or few: what was built until then stays, and so do the thanks for it.
- Where few help, the limit of three equal parts is what they wait for, and the week ends it. That is why a stage that took its
  week does not make the next one smaller.

## Goods

One workplace with all its workers. *Value*: what it makes less its raw materials, at the price of the original game. *Per worker*: with those
who make the raw materials too.

| | Loads per hour | Per worker | Per tile | Who needs it |
| --- | --- | --- | --- | --- |
| Marble | 35 | 694 | 1,734 | large temples, and 1.9 per hour each for ever |
| Bricks | 52 | 651 | 1,626 | monuments, neighbours |
| Fish | 88 | 646 | 969 | everybody eats |
| Weapons | 36 | 594 | 1,484 | legions: 1.9 per hour each |
| Furniture | 36 | 475 | 1,188 | from medium insulae on: 21 to 23 per 1,000 people |
| Iron | 71 | 428 | 1,069 | weapons, or legions: 3.75 per hour each |
| Pottery | 36 | 428 | 1,069 | from large casas on: 21 to 24 |
| Wine | 36 | 383 | 589 | villas: 20 to 52 |
| Timber | 71 | 356 | 891 | furniture |
| Sand | 107 | 321 | 802 | bricks, concrete |
| Oil | 36 | 312 | 475 | from large insulae on: 21 |
| Clay | 71 | 285 | 712 | pottery, bricks |
| Stone | 69 | 278 | 694 | concrete, monuments |
| Wheat | 81 | 226 | 251 | everybody eats: 450 of any food |
| Gold | 18 | 208 | 1,559 | the mint: 43 % more than its price |
| Meat, vines | 36 | 157 | 174 | wine; everybody eats |
| Olives, vegetables, fruit | 34 to 36 | 128 to 142 | 142 to 158 | oil; everybody eats |

- **Iron is sixth, and lands with iron do not win.** All the neighbours together buy 40 loads per hour, half of what a mine gives, and
  Rome 4. With 100 cities and three legions in each grown one, 77 % of the iron goes to other players at 85 % of its price, and the
  four grown cities with iron had 4,500 *less* after a day and the thirty without it 21,900 more. With 10 and 30 cities it was the
  same, one against three and nine; only with 5 cities, one against one, the city with iron lost less.
- **Marble is the best mine** and pays off for growing cities (21,600 against 3,900, two cities), but the neighbours buy 12 per hour and
  Rome 4. It does not decide the game.
- **A city can live without any one of them.** The houses need food, pottery, furniture, oil and wine, in this order, and each can be
  bought or made from what is bought. Iron and marble are for who has legions and great temples. Sand and stone are only for
  monuments, so between monuments they go to the neighbours.
- A grown city needs 500 workers to supply itself, 18,400 Dn of raw materials, or 175,700 to buy everything made.

| Land | Places | Raw materials | Worked up | Iron | Marble | Gold |
| --- | --- | --- | --- | --- | --- | --- |
| Valley | 30 | 38,200 | 28,900 | 13 % | 3 % | 10 % |
| Coast | 62 | 38,000 | 27,600 | 6 % | 9 % | 3 % |
| Forest | 8 | 35,400 | 17,600 | 12 % | 37 % | 37 % |
| Desert | 4 | 31,200 | 24,000 | - | - | - |
| Plain | 22 | 30,300 | 22,900 | - | 13 % | - |
| Hills | 24 | 29,600 | 26,900 | 16 % | 12 % | 8 % |

Denarii per hour that the neighbours pay for what the land gives and for what can be made of it. The best kind is a third better than the
worst, and has fish: a city by the sea eats with 6 workers what a farm does with 10.

**Nothing of this asked for other prices, quotas or upkeep**, so they are as they were.

## Rules

- **A single purse.** What a city has is in its treasury. The salary, savings, gifts and bets of the original game are refused by the
  engine, and the savings of older cities go to the treasury in their first month.
- **Nobody earns with a game that was left open.** After an hour without orders, messages or requests (`simulation.attention_time`)
  the player goes back to the map, and the city goes on as without its governor. What its rules of trade do is not attention. A grown city earned 1,090,000 in a day of 24 hours at
  full speed; now it is 154,000: the hour, and 2.4 hours of the slow time.
- Accepted as they are: taxes, which only cost who raises them; what sieges and tributes take; orders at up to 1,000 % of the price between
  friends, which are gifts and count for the rankings only at the normal price.

## How to measure again

```sh
cd online
cargo build --release -p claudius-sim-sys --features testkit --example economy
target/release/examples/economy goods                  # also houses, stages, taxes: seconds to a minute each
target/release/examples/economy real CITY.clsn         # a real city, 4 years. real-taxes CITY.clsn: every rate
target/release/examples/economy old CITY.clsn...       # whether cities of another version open, and their savings
cargo test --release -p claudius-world --lib neighbours::tests::day::an_empire -- --ignored --nocapture
cargo test --release -p claudius-world --lib neighbours::tests::day::lands -- --ignored --nocapture
```

`an_empire` takes 5 minutes; `CITIES=1,10` chooses how many cities, `TAXES=12` the taxes. Run `goods` and `an_empire` after changing the
numbers of Rome, of the neighbours or of the upkeep.
