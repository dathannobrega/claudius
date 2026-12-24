# Playing with the interface of the online game by script

Two options of CMake, for tests only:

- `ONLINE_UI_SCRIPT`: the game follows the script of the variable `CLAUDIUS_UI_SCRIPT`: it moves the mouse, clicks and types
  through SDL, as a person does, and takes screenshots. It ends with the script, with code 1 if something failed.
- `ONLINE_FAKE_NET`: `fake_net.c` takes the place of the network library. It is an empire invented in the same process, with
  cities, orders, marches and battles, to see every screen without a server. Without this option the script plays in a real one.

```sh
cmake -B build-fake -DONLINE_FAKE_NET=ON -DONLINE_UI_SCRIPT=ON && cmake --build build-fake
python3 test/online/play.py build-fake <directory with the original game> test/online/scripts/city.txt --screens shots \
    CLAUDIUS_FAKE_OWN_CITY=1
```

`play.py` opens no window, and works on a copy of the original game with a home of its own.

## Scripts

A command per line, `#` starts a comment. A command that waits for something fails after 8 seconds, or the time given.

| Command | |
|---|---|
| `wait 500` | milliseconds |
| `wait_window city [ms]`, `expect_window city` | the names are in `ui_script.c` |
| `press enter [@ms]` | clicks a button of the online windows by its name, when it appears. `press recall *`: the first one that begins like this |
| `hover NAME`, `wait_name NAME [@ms]`, `expect_no_name NAME`, `names` | `names` lists what is on the screen |
| `click X Y`, `rclick X Y`, `move X Y`, `drag X Y X Y`, `wheel 1` | negative: from the right or the bottom |
| `dialog_click X Y` | in the classic windows of 640x480 |
| `key_until menu Escape` | presses the key again and again until this window appears |
| `key Escape`, `key Shift+Tab`, `key Ctrl+A`, `text Nova Roma`, `erase 10` | |
| `hold Shift+Left Shift`, `let_go Left Shift` | a key that stays down while the mouse clicks |
| `tab_to NAME [@ms]`, `expect_focus NAME` | the Tab key until this has the focus. The arrows go to what is beside it |
| `hint NOTE` | prints the tooltip, or what is written beside the focus: pictures do not have the first one |
| `expect_on NAME`, `expect_off NAME`, `expect_explained` | whether a button can be pressed. The last one: whatever is off says why |
| `size 1920 1080`, `shot NAME`, `hide 3000` | `hide`: as if the window was minimized for this time |
| `go_to_area 6 6` | looks for free land of this size beside the road. The next tiles are relative to it |
| `go_to_rocks 3 3` | the same with rocks that can be cleared |
| `go_to_entry` | where the road enters the city |
| `go_to_tile X Y`, `tile_click X Y`, `tile_rclick X Y`, `tile_drag X Y X Y` | |
| `tool barracks` | takes a building in the hand, by its name in `src/building/properties.c` |
| `tile_hold X Y X Y`, `release` | the same as `tile_drag`, to see what is shown before the button is released |
| `remember_tick`, `expect_stat ticks_passed > 90` | also `=`, `!` and `<` |
| `wait_stat population > 0 60000`, `stats NOTE` | the names are in `ui_script.c` |
| `expect_stat accepted_order_1 == 1` | in a battle, for the first legion of the list. Also `no_order_1`, `sent_order_1`, `done_order_1`, `layout_1`, `soldiers_marching_1`, `apart_1_2` (tiles between the places of two legions), `broken_1`, `rally_1`, `withdrawal_1` (a `war_withdrawal_state`), `holds_place_1`, `asks_for_place`, `chosen_legions` and `refusals` (told since the last click) |
| `measure 100 NOTE` | how long the game takes for each of the next frames, without the wait for the screen |
| `signal FILE`, `wait_file FILE [ms]` | to take turns with another program, such as one that kills the server |
| `fake COMMAND` | something happens in the invented empire, see `fake_net.h` |

With `CLAUDIUS_UI_FOLLOW=1` the game does not end with the script, but waits for more lines at the end of the file: to play by
hand, looking at each picture before the next step. The last one is `quit`.

## Variables of the invented empire

- `CLAUDIUS_FAKE_CITY`: snapshot of the city to play, made by `citygen` or `simtool` (`online/crates/sim-sys/examples`). Without it,
  a new city on the map `CLAUDIUS_FAKE_MAP`
- `CLAUDIUS_FAKE_OWN_CITY`: the player already has a city
- `CLAUDIUS_FAKE_KNOWN`: the server was visited before
- The addresses `nobody`, `changed`, `old`, `full` and `taken` fail in different ways

## Seeing every screen

`screens.txt`, `screens-attack.txt`, `screens-sea.txt` (closed ports and escorts), `screens-battle.txt` (the stages of a siege, from
both sides), `screens-help.txt` (legions in the city of an ally, in the camp and in a siege, watched and commanded),
`screens-panel.txt` (windows that the server describes, also at 800x600 and with the keyboard only), `screens-goals.txt` (requests of Rome, rankings and titles, also at other sizes), `screens-work.txt` (the great work of the season, its
place on the map and what is told of it), `screens-society.txt` (other governors) and
`screens-update.txt` (a new version of the game, without a city) and
`screens-neighbours.txt` (cities that the server governs) go through all of them at 1024x768, and
`screens-society-city.txt` through the last ones from inside of the city, at 1920x1080. They need a city with soldiers:

```sh
(cd online && cargo build --release -p claudius-sim-sys --examples)
online/target/release/examples/citygen res/maps/Tripontium.map town.clsn --seed 7 --months 14
python3 test/online/play.py build-fake <directory with the original game> test/online/scripts/screens.txt --screens shots \
    CLAUDIUS_FAKE_OWN_CITY=1 CLAUDIUS_FAKE_CITY=$PWD/town.clsn
```

The language is that of `c3.eng` in the copy of the game (`play/game` in the build directory, or `--work`): Portuguese if its text
for "New Game" is "Novo jogo". `languages.txt` chooses others, in the window that connects and in the options. The choice stays in
`augustus.ini`, which is in the copy of the game: to see all the screens in Spanish give them a `--work` of their own, and first a
script that chooses it (`press language 2` in the window `connect`; 1 is English and 3 is Portuguese).

`play.py` prints every text of the online windows that is drawn cut, once, with the pixels that it lacks. Names of cities and governors may
be cut. In the side panel of a battle and of the orders for the defence, a text that ends below its room, under a button, is a
failure of the script. Look at the pictures too: in the other windows, lines that end below them are not found. Tooltips are drawn
after the picture is taken, so they are never in it.

`first-steps.txt` checks what a new player does in the market and in the city, and what goes wrong. It needs a new city: only
`CLAUDIUS_FAKE_OWN_CITY=1`.

`idle.txt` is what a player finds who left the game open without giving orders. It needs `CLAUDIUS_FAKE_KNOWN=1` too.

`land.txt` takes a picture of a whole land, and `rocks.txt` clears some rocks. They need `CLAUDIUS_FAKE_MAP=land:hills` or another
land of `src/online/land.h`.

`rome-advisor.txt` shows that a city has a single purse: the advisor about Rome, the finances, the games, the hippodrome and the
mint. Its cities are made by `online/target/release/examples/economy savings <directory>`: `savings-rich` and `savings-poor`. It needs
`CLAUDIUS_FAKE_KNOWN=1` too.

`debt.txt` is the agreement of a city in debt with Rome, in the advisors and in the window of the requests. Its city is `savings-debt` of
the same example, and it needs `CLAUDIUS_FAKE_KNOWN=1` too.

`upkeep.txt` shows what legions and monuments need, and `upkeep-temples.txt` the windows of two temples. Their cities are made by
`online/target/release/examples/upkeep snapshots <directory>`: `new`, `supplied`, `lacking` and `neglected` for the first one and
`temples` for the other. Both need `CLAUDIUS_FAKE_KNOWN=1` too.

`market.txt` buys from Rome until nothing is left, and then uses the market with the keyboard only. It needs the city with soldiers.

`trade-rules.txt` makes a rule that sells, looks at everything that rules can be doing, pauses them, changes how much they spend, and goes
from the market to a rule and back, the last part with the keyboard only. It needs the same city.

`stock.txt` orders more than fits in that city, looks at what waits outside of its walls and at what a sack leaves of it, in the
market, on the map and in the city, and at the prices and the news. It needs `CLAUDIUS_FAKE_KNOWN=1` too.

`battle-orders.txt` gives orders in a battle: refused, sent, accepted and done, for one legion and for several, with the mouse and
with the keyboard. `battle-tactics.txt` tells a legion to hold its place and to leave its fight. `battle-many.txt` is a siege with nine legions in the
smallest window, where the list is longer than its room. `keyboard-rally.txt` chooses with the keyboard where a legion waits for a
siege. All of them need the city with soldiers, and their texts change with the language: play them in the three. There `fake lose
legion 1` loses the next order of the first legion of the list on its way, `fake refuse legion 1` is the server that does not take
it, and `fake break 1` and `fake curse 1` are for the same legion.

`keyboard.txt` goes through the map, the windows of diplomacy and goals, a city and its menu with the keyboard only, with the same
city, `keyboard-founding.txt` founds one, without `CLAUDIUS_FAKE_OWN_CITY`, and `keyboard-war.txt` changes the hours of siege, sends
legions to an ally, calls them back and commands a siege. In each window they check that every button that is off says why
(`expect_explained`). Pictures at other sizes: change the line `size`. Only `screens.txt`, `screens-neighbours.txt` and
`screens-sea.txt` click on cities of the map by their position at 1024x768: change those clicks too.

## What all windows are made of

`ui_test.c` tests `src/window/online/ui.c` alone: the keyboard, buttons that are off and say why, clicks in lists that change, and
orders that travel. It needs neither the original game nor SDL:

```sh
cc -std=c11 -DONLINE_UI_SCRIPT -Isrc test/online/ui_test.c src/window/online/ui.c src/core/string.c src/core/calc.c -lm -o ui_test
./ui_test
```

`formations_test.c` lets soldiers strike and shoot at each other with the code of the game, for each troop and formation, and compares
it with what the hints of the battle say. Whoever changes a number of a fight finds here what to change in
`src/online/client/formation_effects.c`:

```sh
cc -std=c11 -Isrc test/online/formations_test.c src/online/client/formation_effects.c src/figure/combat.c \
    src/figuretype/missile.c src/figure/properties.c src/core/calc.c -lm -o formations_test
./formations_test
```

## A siege between two games

`server-siege.sh <build> <directory with the original game> <server> <work directory>` plays both sides at the same time, each
in a game of its own, and fails if one of them loses the synchrony. It needs the real network library, and an empire where

- Lucius governs Panormus and Livia governs Caralis, each founded in a visit with the homes `<work directory>/attacker` and
  `<work directory>/defender`: they hold the keys of the accounts;
- both cities have soldiers: `online/scripts/populate.py --garrison 5` with the server stopped, right before;
- wars are fast: `[war]` with `siege_window_minutes = 1440`, `shortest_march = 12`, `warning = 8`, `battle_duration = 600`, and in
  `[war.shield]` everything 0 but `defeat`.

## Two governors and a real server

`server-society.sh <build> <directory with the original game> <server> <work directory>` plays four visits, one after the other:
Livia founds a city, Lucius founds another one and offers peace, writes and invites while Livia is away, Livia answers, and Lucius
reads it. It needs the real network library and an empire without cities.
