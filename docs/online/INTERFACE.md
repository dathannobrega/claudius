# The windows of the online game against ten criteria

Every window in `src/window/online/`, and what the online game adds to the city and to the map, was compared with ten criteria
of use, one by one. This is an inspection of the code and of pictures made by scripts, not a test with people.

**Results**: *Meets* (atende), *Fails* (falha), *Not verified* (não verificado: what still needs eyes, or a machine that was not
at hand) and *Does not apply* (não se aplica, with the reason). **Severity**, only for what failed: *Blocker* (bloqueante),
*High* (alta), *Medium* (média), *Low* (baixa). A row that says *Meets* and has a severity failed when it was first looked at,
and the last column says what changed and how it was tried again.

**References**: the numbers are those of WCAG 2.2, used as a measure and not as a claim of conformity: 1.4.1 not by colour
alone, 1.4.3 contrast of text 4.5:1, 1.4.11 of other things 3:1, 2.1.1 keyboard, 2.4.3 and 2.4.7 focus, 2.5.7 dragging, 2.5.8
targets of 24x24, 3.3.1 errors, 4.1.3 messages of state.

**How to try it again**: `test/online/README.md`. `ui_test` tries the toolkit without the game; the scripts `keyboard.txt`,
`keyboard-founding.txt`, `keyboard-war.txt`, `market.txt` and `screens*.txt` go through the windows. "P:" is a picture that was
looked at, "C:" is what was only read in the code.

## What no window has

- **A screen reader finds nothing.** The game draws pixels, and neither SDL nor the original game tells the system what is on the
  screen. Everything that can be pressed has a name inside the toolkit, so that a bridge could be built on `ui.c` alone.
- **Scripts do not photograph tooltips of the mouse**, that are drawn after the picture is taken: they print them (`hint`). The hint
  beside the focus of the keyboard is in the pictures.
- **The windows of the original game** (advisors, buildings, menu above, questions with ✓ and ✗) are as they were: they have their
  own keys, and stay out of this list. The advisor about Rome (`rome_advisor.c`) takes the place of the imperial one and works like
  the others: its only button needs the mouse, but it opens the requests of `goals.c`, that the keyboard reaches from the map. The one of
  trade is new, and has [a table of its own](#trade-advisor-trade_advisorc). `resource_settings.c` has no limits to import and to
  export online, because nothing follows them: a line says where that is now.
- The letters of the game have no Cyrillic, Greek or Asian glyphs in the western versions: names and messages in them are shown as
  `?`.

## What all of them share: `ui.c`

| Criterion | Where and when | Result | Evidence and effect | Severity | Correction and how it was tried |
|---|---|---|---|---|---|
| Task and hierarchy | Buttons | Meets | One look for the usual, one for attack and retreat | | |
| Identity | Texts on inner panels (1.4.3) | Meets | Measured on a picture: white 2.7 to 3.5:1, sand 1.6 to 2.1:1, grey 1.3 to 1.7:1. Lists were hard to read | High | The panels are darker. Measured again on the middle tone of the stone: white 9.4, sand 7.2, gold 5.4, alert 4.8 |
| Identity | Red on parchment (1.4.3) | Meets | `COLOR_FONT_RED` has 3:1 on parchment: the wear of legions, a closed port | Medium | `UI_COLOR_BAD`, 5.4:1 |
| Identity | Meaning of red | Meets | "Diplomacy (4)" and unread messages were red, as attacks are | Medium | `UI_NEWS`, gold, for what waits for the player. Red is loss or danger. P: map and governors |
| Navigation | Dialog over a dialog (2.4.3) | Meets | The focus was lost | High | Comes back to the button that opened it. `ui_test`, `keyboard.txt` |
| Navigation | Escape and right click | Meets | One step back in all of them; over the city and a battle the first Escape gives the keys back to the map | | `ui_test` |
| Text | Names that do not fit | Meets | Cut with "...", and the whole was nowhere to be read | High | The whole text is in the tooltip by itself. `ui_test` |
| Interaction | A button that is off | Meets | Grey without a reason in most windows | High | `ui_button_unless()` asks for the reason, seen with the mouse and with the keyboard. Scripts fail if one is missing (`expect_explained`) |
| Interaction | An order that travels (4.1.3) | Meets | Nothing changed until the server answered, and a second click sent it twice | High | `ui_button_waits()`: "Wait...", off until the answer. Also ends if the connection is lost |
| Interaction | A button that is pressed | Meets | Looked like one under the mouse | Low | Darker while it is held |
| Integrity | Values of `-` and `+` | Meets | The ends were not explained | Medium | "At least 1", "At most 8 now" |
| Accessibility | Keyboard (2.1.1) | Meets | Nothing online could be done without a mouse | Blocker | Tab, arrows, Enter, Space, Page Up/Down, Home, End in all windows, without one line in most of them. `ui_test`, `keyboard.txt` |
| Accessibility | Focus that is seen (2.4.7) | Meets | There was none | Blocker | A yellow line between two black ones, over any background, with the tooltip beside it. Hidden when the mouse is used |
| Accessibility | Targets (2.5.8) | Meets | Checkboxes had 20 | Low | 24, as the buttons `-` and `+` |
| Performance | Lists that change under the mouse | Meets | A row that came to where the mouse was got the click that was for another | High | `ui_row()`: pressed and released on the same row, and nothing for 0.4 s after a change. `ui_test` |
| Performance | Lists that change under the keyboard | Meets | The focus stayed at the place on the screen: Enter on "Accept" answered whoever had come to that row | High | The focus follows its row, and nothing is pressed for 0.4 s if another one took its place. `ui_test`: 7 failures with the toolkit as it was |
| Performance | Number of parts of a window | Meets | 500 stops of the keyboard and 16 groups at most; what is not on the screen is not laid out | | C |

## How long a frame takes

Drawing and input, without the wait for the screen, with the processor alone (no graphics card), on a computer with an M series
processor. A real server with 1050 places, 1001 cities, 9000 orders, 90 alliances of ten, 15 titles, 200 messages in one
conversation and 298 conversations more. In milliseconds: the median, and 95% of 200 frames are faster than the second number. 16.7
is a screen of 60 frames each second.

| Window | 1024x768 | 3840x2160 |
|---|---|---|
| The city itself, to compare | 3.7, 3.9 | 39.4, 50.0 |
| A battle | 6.4, 7.0 | 44.1, 47.1 |
| Map | 3.7, 3.8 | 22.4, 23.4 |
| Map that looks for a product | 5.7, 6.0 | |
| Governors | 5.5, 5.8 | 24.1, 24.6 |
| Alliances | 5.6, 5.9 | |
| Messages of all | 6.0, 6.3 | |
| A conversation of 200 messages | 5.8, 6.2 | |
| Rankings | 5.0, 5.3 | |
| Market, before | 32.4, 33.1 | 50.9, 51.8 |
| Market, now | 5.3, 5.7 | 23.9, 24.3 |

If something in the empire changes in every single frame, that costs 0.6 to 0.9 more.

## Menu (Escape in a city or battle): `menu.c`

| Criterion | Where and when | Result | Evidence and effect | Severity | Correction and how it was tried |
|---|---|---|---|---|---|
| Task and hierarchy | | Meets | The way back is the first entry | | P: `city-menu` |
| Identity | | Meets | One panel, no colours of its own | | P |
| Navigation | | Meets | From the market and the notices of the empire back to the city, from the others back to the menu | | `keyboard.txt` |
| Text | "Defence orders" | Meets | Each entry has the title of what it opens | | P |
| Interaction | In a battle | Meets | Map, market, goals, diplomacy and defence orders were off without a word | Medium | "Leave the battle first." C, and `expect_explained` in the city |
| Actions with impact | Leave city, battle, game | Meets | Asks, and says what goes on without the player | | P: `battle-question` |
| Integrity | "Diplomacy (3)" | Meets | Counts what waits: proposals and unread messages | | C |
| Accessibility | | Meets | | | `keyboard.txt`, P: `keyboard-menu` |
| Adaptation | 640x480 to 1920x1080 | Meets | Fits at 480 of height, also with the notices of the empire: then the entries are nearer to each other | | P at 800x600 and 1024x768, C for the others |
| Performance | | Meets | Twelve parts | | |

## Connection: `connect.c`

| Criterion | Where and when | Result | Evidence and effect | Severity | Correction and how it was tried |
|---|---|---|---|---|---|
| Task and hierarchy | | Meets | Address, name, connect. The address is there already | | P: `connect` |
| Identity | Title of an error | Meets | Red letters on a dark panel, 2:1 | Medium | The colour for alerts, 4.5:1. P: `founding-name-missing` |
| Navigation | While it connects | Meets | Cancel and Escape go back to the form | | C |
| Text | Fingerprint of the server | Meets | Says what it is, what to compare and what happens if one can not | | P: `keyboard-fingerprint` |
| Interaction | Connecting | Meets | Says to whom, and can be cancelled | | C |
| Forms | Name too short (3.3.1) | Meets | The error stayed when the name was right | Low | Goes away as soon as the name is right. `keyboard-founding.txt` |
| Forms | Another server at the same address | Meets | Says the danger, and does not connect by accident | | P: `connect-server-changed` |
| Integrity | Lost, removed, replaced | Meets | One text for each | | C |
| Accessibility | | Meets | Enter in a field connects | | `keyboard.txt` |
| Adaptation | 800x600 | Meets | | | P in two languages |
| Performance | | Does not apply | No lists, nothing that changes | | |

## New version of the game: `update.c`, and its sign in the main menu

| Criterion | Where and when | Result | Evidence and effect | Severity | Correction and how it was tried |
|---|---|---|---|---|---|
| Task and hierarchy | | Meets | What is new, how large it is, what stays as it is, and two answers | | P: `update-offer` |
| Identity | Buttons over dark panels (1.4.3) | Meets | "Update" was black on black in the menu and in the connection | High | `UI_FILLED`. P: `update-menu`, `update-server-newer` |
| Navigation | "Later", Escape | Meets | Asks once each time that the game opens, and leaves a sign in the menu | | `screens-update.txt` |
| Text | | Meets | Three languages, no cut texts. A version is a name: "2012", not "2,012" | Low | P in the three |
| Interaction | Download | Meets | Bar and megabytes, and it can be cancelled. While the files are replaced there is nothing to press | | P: `update-download`, `update-installing` |
| Forms | Checkbox | Meets | Who does not want it to look turns it off there | | C |
| States | Network, damaged, no permission, no room, a file in use, not possible | Meets | Each says what happened, that nothing was changed, and what to do. All of them have "Try again" and the page | | P: `update-error-*` |
| Integrity | Server with another version | Meets | Says whether the game or the server is the old one | | P: `update-server-older`, `update-server-newer` |
| Accessibility | Keyboard | Meets | As all the windows of the toolkit | | C |
| Performance | | Meets | Downloads and replaces in another thread: the window goes on | | `update_test.py` |

## Notices of the empire: `panel.c`, and its sign over the city

The only window whose texts come from the server, see "Panels" in `ARCHITECTURE.md`. What is in it is the matter of who writes it: these
are the criteria for what the game does with it.

| Criterion | Where and when | Result | Evidence and effect | Severity | Correction and how it was tried |
|---|---|---|---|---|---|
| Task and hierarchy | | Meets | Title, parts in the order of the server, answer, pages, buttons. Without a button that closes it the game adds one | | P: `panel-all` |
| Identity | The sign | Meets | Glass with a stripe, as the notices. In the menu and on the map the colour of what is new, and the number of them | | P: `panel-sign`, `panel-map` |
| Navigation | Where it is | Meets | It never opens by itself. A sign until it was opened, then in the menu and on the map. From it and from what it opens Escape goes back to the city or the map | | `screens-panel.txt` |
| Text | Sentences of the server | Meets | In the three languages, or the server does not start. Another language of the game reads them in English, as the online texts that it lacks | | `panels/tests.rs`. P in the three |
| Text | The longest that there can be | Meets | Lines are as many as needed, and a title of 40 wide letters takes the smaller font. Nothing is cut | | P: `panel-long` |
| Interaction | A button that asks the server | Meets | "Wait...", and then what came of it, above the buttons. While reconnecting, in a battle and without a city it is off and says why | | `expect_explained`. P: `panel-done`, `panel-refused` |
| Interaction | A panel changes or goes away while it is read | Meets | A click meant for the one before does nothing: `ui_row()` with its content. Without any left the window closes | | `screens-panel.txt` |
| Actions with impact | | Meets | A button does no more than other windows do in one click, and its text says it | | C |
| Integrity | A panel that is wrong | Meets | It is as if it was not there. The reason goes to the log, not to the player, who can do nothing about it | | `session.rs`, and with a real server |
| Accessibility | | Meets | Every number and button is a stop of the keyboard, also those that are off | | The script opens, chooses, presses and turns pages with the keyboard only |
| Adaptation | 800x600 to 1024x768 | Meets | What does not fit is on another page. The window has the size of the largest page, so the buttons stay where they are | | P at both sizes |
| Performance | Eight panels with all that there can be | Meets | Their size is found in every frame: 7.7 ms at 1024x768 with the processor alone, and 8.4 for 95% of 100 frames. Less than half of a frame | | `measure` in the script |

## Map of the empire: `empire.c`

| Criterion | Where and when | Result | Evidence and effect | Severity | Correction and how it was tried |
|---|---|---|---|---|---|
| Task and hierarchy | Panel of a place | Meets | Who, what is produced, what can be done, in this order | | P |
| Identity | Titles under names | Meets | Gold for titles, yellow for the own, green for cities that Rome governs, red for attackers | | P |
| Navigation | What is chosen | Meets | White frame on the map, name in the panel. The map is as it was left | | P |
| Navigation | Escape | Meets | Out of a city it asks before it disconnects | | C |
| Text | A city with the name of its place | Meets | The same name twice, one below the other | Low | Once. P |
| Text | Loads on their way | Meets | "33 Vegetables, in 18 mi..." | Medium | Minutes without seconds. P at 800x600 |
| Interaction | Found, attack, close or escort a port | Meets | Off, with a reason below that was not always the right one: none for a port at truce, for the own blockade nor for an escort without a coast | High | Each button has its own. `expect_explained` |
| Actions with impact | Call an army back, send that of an ally home | Meets | "Call the army back?" without saying which; the button did not wait for the answer | Medium | Says whose soldiers and from where. P: `help-send-home`, `help-recall`, `keyboard-recall` |
| Text | Soldiers of allies in the own city | Meets | "Naissus 24, in 2 min": 24 of what? And each one more pushed the buttons down, out of a small screen | Medium | "24 soldiers, in 2 min". As many rows as the screen has room for. P: `help-own-city` at 800x600. "More in Marches: 3" for the others. C |
| Integrity | Population, soldiers, times | Meets | With units. What an army carries is not known until it leaves, and it is not shown | | C |
| Accessibility | Choosing a place (2.1.1, 2.5.7) | Meets | Only with the mouse, and moving the map only by dragging or at its borders | Blocker | The map is one stop: arrows go to the next place, Page Up/Down closer and farther, Home to the own city. P: `keyboard-map*` |
| Accessibility | Free places | Meets | Small squares, 24 across for the mouse | | C |
| Adaptation | 640x480 to 3840x2160 | Meets | At 640x480 the name of the realm and "Who has" were three letters and dots | Low | A smaller letter, and nothing where that does not fit either: the goods have their names in the tooltips. P at 640x480, 800x600, 1024x768, 1920x1080, 3840x2160 |
| Performance | Movements that arrive | Meets | The order changes, and the click on "Call" was for whoever came to that row | Medium | Names of rows are those of the armies, and the toolkit does not take a click that began on another |
| Performance | 1000 cities | Meets | Measured, see "How long a frame takes" | | |

## Founding a city: `found_city.c`

| Criterion | Where and when | Result | Evidence and effect | Severity | Correction and how it was tried |
|---|---|---|---|---|---|
| Task and hierarchy | | Meets | Name, land, coast, protection | | P: `founding-window` |
| Identity | | Meets | | | P |
| Navigation | | Meets | Back to the same place of the map | | `keyboard-founding.txt` |
| Text | | Meets | "Found a city", "A new city in Capua" | | P |
| Interaction | While the server answers | Meets | "Cancel" could be pressed, and the city was founded anyway | Medium | The button says "Close" then |
| Actions with impact | It is for good | Meets | Nothing said that there is one city for each governor, and that it stays there | High | First sentence of the window. P in two languages |
| Forms | Name too short | Meets | Beside the field, the text stays, the focus goes there. It stayed when the name was right | Low | Goes away. `keyboard-founding.txt` |
| Integrity | | Meets | If another was faster, the server says that the place is taken | | C |
| Accessibility | | Meets | | | `keyboard-founding.txt` |
| Adaptation | 800x600 | Meets | | | P in two languages |
| Performance | | Does not apply | Nothing in it changes | | |

## Market: `market.c`

| Criterion | Where and when | Result | Evidence and effect | Severity | Correction and how it was tried |
|---|---|---|---|---|---|
| Task and hierarchy | | Meets | Goods with prices at the left, what others offer, the order, Rome | | P |
| Identity | Name of cities that Rome governs | Meets | Green, and the tooltip says it | | C |
| Navigation | | Meets | The good stays chosen when the window opens again | | C |
| Text | Limit of Rome | Meets | "Rome does not trade that much", with 8 on the screen | High | Says whose limit it is, the city's or that of all, and when it begins again. P |
| Interaction | Orders | Meets | Off without a reason, sent twice by a double click | High | Reason in the button and under the prices. `market.txt` |
| Actions with impact | An order holds money or goods | Meets | Said before, with the amount | | P |
| Integrity | Offers what the server refuses | Meets | Eight weapons for a city that could buy two; prices from 1 to 10000 | High | The server sends both limits and the lowest and highest price. Tests in `online/crates/world/src/economy/tests/rome.rs` |
| Actions with impact | An order for more than fits | Meets | Goods that do not fit are lost little by little, and to whoever wins a siege | High | Says before how many do not fit, and a button orders only the others. `stock.txt`, P: `stock-too-much` |
| Actions with impact | An offer that nobody can want | Meets | Somebody could hide his goods in the market from a siege. Now the winner takes them whole | Medium | Says so, with the price from which on it happens. `stock.txt`, P: `stock-hidden` |
| Text | Prices | Meets | The week of a price, what others ask and pay now, the last deal and the news. Two colors that differ in brightness too, with their names, and the mark of the news is a triangle that points up or down | | `stock.txt`, P: `stock-prices-iron` |
| Task and hierarchy | Goods outside of the walls | Meets | First in the list of shipments, with the time until some are lost. Also in the title of the good, on the map of the empire, and as piles beside the road that enters the city | | `stock.txt`, P: `stock-shipments`, `stock-empire`, `stock-city-piles` |
| Integrity | Unknown stock out of the city | Meets | Says that it is not known | | C |
| Accessibility | | Meets | | | `market.txt` has a half with the keyboard only |
| Integrity | "Buy at" and "Sell at" | Meets | The own order counted as the best price, but a city never trades with itself: the price that was proposed bought nothing | Medium | Only the orders of others. `market.txt`, P: `market-own-order` |
| Accessibility | Rows of goods and offers (2.5.8) | Meets | 21 and 20 of height, one next to the other | Low | 24 from 656 of height on. Below that all 21 goods have to fit, and the keyboard is the other way. P |
| Task and hierarchy | Orders of a rule | Meets | Cancelled by hand, they would be back the next month | Medium | They say that a rule placed them, and in the place of "Cancel" there is the rule. P: `rules-market` |
| Adaptation | 800x600, 1024x768 | Meets | | | P in two languages |
| Performance | Offers that change | Meets | See `ui_row()` | | `ui_test` |
| Performance | 9000 orders | Meets | 32 ms for each frame: every price of the list looked at all orders | High | All prices at once, and only after a change: 5 ms |

## Trade advisor: `trade_advisor.c`

It takes the place of the original one, and shows what the [rules](ARCHITECTURE.md#rules-of-trade) of a city do.

| Criterion | Where and when | Result | Evidence and effect | Severity | Correction and how it was tried |
|---|---|---|---|---|---|
| Task and hierarchy | | Meets | A row for each good: what there is, its rule, what others pay and ask, how it goes. Seven rows at a time, those with a rule first | | P: `rules-all` |
| Identity | Situation (1.4.1) | Meets | Green, sand or red, and always a word: "Selling", "Has enough", "Port closed" | | P |
| Navigation | Shortcuts | Meets | The good opens its rule, and its prices open the market at that good. Escape comes back | | `trade-rules.txt` |
| Text | Three languages in 554 pixels | Meets | "they pay 126" and "14 Dn below your limit" were cut | Medium | Shorter words, and the whole sentence in the tooltip. No text is cut in the three languages |
| Interaction | "Accept 152" | Meets | One click puts the price of now in the rule, and only appears if the price is what is in the way | | `trade-rules.txt`, P: `rules-accepted` |
| Actions with impact | "Pause all" | Meets | Takes every lot out of the market. The tooltip says it before, and the same button goes back: no question | | P: `rules-paused` |
| Integrity | Why a rule stands still | Meets | Price, nobody there, denarii, limit of the hour, room, port, or nothing to do: each has its words and what to do about it in the tooltip | | P: `rules-all`, `rules-all-small-end` |
| Integrity | "Has enough" with nothing in the warehouses | Meets | A rule that buys said so while an order by hand was buying the same, or until the month ended | High | Says "Order by hand" with its loads, or compares the price with the market as for a rule that waits. P: `rules-by-hand` |
| Integrity | The market changes before the month ends | Meets | What the others offer is compared here all the time: a rule that will find somebody says "Trades soon" | | C |
| Accessibility | Keyboard (2.1.1), rows (2.5.8) | Meets | 39 of height, the button of a row 24 | | `trade-rules.txt` has a part with the keyboard only |
| Accessibility | The help and the row of advisors below | Fails | They are of the original game, and have their own keys: 1 to 9, 0, `-` | Low | As in all the advisors |
| Adaptation | 800x600 | Meets | It is a window of 640x480 | | P: `rules-all-small` |
| Performance | A good that gets a rule while it is seen | Meets | The rows would change places under the mouse | High | They are sorted when the advisor opens. `ui_row()` too |

## A rule of trade: `trade_rule.c`

Also the limit of what all of them spend in an hour.

| Criterion | Where and when | Result | Evidence and effect | Severity | Correction and how it was tried |
|---|---|---|---|---|---|
| Task and hierarchy | | Meets | No rule, sell or buy; price and amount; what it will do, in a sentence with those numbers | | P: `rule-sell`, `rule-buy` |
| Identity | | Meets | The same buttons and numbers as an order of the market | | P |
| Navigation | | Meets | Opens from the advisor, from the market and from an own order, and goes back there | | `trade-rules.txt` |
| Text | | Meets | | | P in three languages |
| Interaction | "Save" | Meets | Off until something changes, and while it travels. Says why | | `expect_explained` |
| Interaction | Price of now | Meets | Beside the price, and one click takes it | | P: `rule-sell` |
| Actions with impact | Sell food | Meets | The city would sell what it eats | High | A new rule proposes to keep half of what there is. P: `rule-sell` |
| Actions with impact | More than fits, or dearer than Rome | Meets | Said below, and not refused | | C |
| Integrity | A good that nobody can trade | Meets | "Sell" and "Buy" are off, with the reason | | C |
| Accessibility | | Meets | | | `trade-rules.txt` |
| Adaptation | 800x600 | Meets | 544x384 | | C |
| Performance | | Does not apply | A few buttons | | |

## Goals and glory: `goals.c`

| Criterion | Where and when | Result | Evidence and effect | Severity | Correction and how it was tried |
|---|---|---|---|---|---|
| Task and hierarchy | | Meets | Request, progress, reward, how to do it | | P |
| Identity | | Meets | Gold only for glory and the own row | | P |
| Navigation | Opened again | Meets | Always at the first tab | Low | As it was left; the sign over the city opens what it is about |
| Text | Rankings and hall | Meets | Numbers without a header | Medium | Place, governor and what is counted. P |
| Text | Titles in the hall | Meets | "First in Pop..." | Medium | Wider. P in two languages |
| Interaction | "Exchange" | Meets | Sent twice by a double click | Medium | Waits. The reason when it is off was there |
| Actions with impact | "Exchange" | Meets | Costs nothing but a wait, that the tooltip tells: no question | | C |
| Actions with impact | "Accept agreement" | Meets | What it costs, a quarter of the profit of each year, is beside the button: no question | | P: `debt.txt` |
| Integrity | Loading, nobody, not yet | Meets | Three texts, and none is a zero | | P |
| Accessibility | | Meets | | | `keyboard.txt` |
| Adaptation | 800x600, 1920x1080 | Meets | | | P |
| Performance | Hall of many seasons | Meets | Only the rows that are seen | | C |

## The great work: `great_work.c`, a tab of `goals.c`, and its signs in the map

What all the cities build together in a season. The tab answers, from the top to the bottom: what is it, what does it need, what
can I give, what for, and who else gives.

| Criterion | Where and when | Result | Evidence and effect | Severity | Correction and how it was tried |
|---|---|---|---|---|---|
| Task and hierarchy | Seen for the first time | Meets | Three lines say what it is and what is won, then one row for each good, and one button in each | | P: `work-building`, `work-new` |
| Task and hierarchy | No work, or it is ready | Meets | Says when the next one can begin, and shows those of before instead of empty rows | | P: `work-none`, `work-ready` |
| Identity | | Meets | Gold for what was given, as in the requests. The mosaics are those that the game has for a lighthouse and for caravans | | P |
| Navigation | From the map, the sign over the city and the notice of a new stage | Meets | All of them open this tab | | P: `work-map`, `work-sign`, `work-notices` |
| Text | "Travels 10 % faster" | Meets | Would be read as another speed, but it is the time that is less | Medium | "10% less time by sea" everywhere, and until when |
| Text | Names of places and stages | Meets | "Road to Brundisium" and "Stage 1 of 3: the bed of the road" did not fit in one line | Medium | Two lines. P in three languages |
| Interaction | "Give" | Meets | Off with the reason beside it: no city, not begun, enough, the most for now, none stored | | `expect_explained`, and `hint` in `screens-work.txt` |
| Interaction | Quantity | Meets | Never more than there is, than is missing or than one governor may give now, nor less than the server takes (100 denarii, or all that is left). `+` and `-` say it at their ends | | P: `work-given`, `work-small-stage` |
| Actions with impact | "Give" | Meets | It does not come back. No question, because the quantity is beside the button and the usual one is small | | The text over the builders says it always, and the tooltip again |
| Integrity | Out of the city | Meets | What is stored is not known there: nothing instead of a zero, and how to see it | | P: `work-outside` |
| Integrity | Gifts on their way | Meets | "You gave: 40 (+1)": the city has still to hand it over, and the answer is told in the same window | | P: `work-given`, `work-handed-over` |
| Integrity | Before a stage begins | Meets | Only the goods are known: neither a zero nor a bar | | P: `work-opens` |
| Accessibility | The numbers of the quantity (1.4.3) | Meets | Black over the dark panel, almost not seen | High | Over a light plate. P |
| Accessibility | Signs in the map (2.1.1, 1.4.1) | Meets | Only for the mouse, but the button "Goals and glory" beside them opens the same. The part that is built is the picture, its bar and the tooltip | | `keyboard.txt` |
| Adaptation | 800x600, 1920x1080 | Meets | What is won went over the last notice | Medium | Lower rows, and the bar beside its title. P: `work-small`, `work-large` |
| Adaptation | A stage of one load, and one of a million denarii | Meets | "1,005,000 / 1,250,000" was cut beside its bar | Medium | The bar goes under it, across the row. P in three languages: `work-small-stage`, `work-large-stage` |
| Adaptation | Signs in the map | Meets | Under the cities, never over them. The name goes over the sign when that of a city is in the way | | P: `work-map`, `work-map-road` |
| Performance | Works of 200 seasons, 16 goods | Meets | Only the rows that are seen | | C |

## Other governors: `governor.c`, in the map and in `diplomacy.c`

| Criterion | Where and when | Result | Evidence and effect | Severity | Correction and how it was tried |
|---|---|---|---|---|---|
| Task and hierarchy | | Meets | Four buttons, always at the same place | | P |
| Identity | "Accept" | Meets | Looked like a chosen tab | Low | Gold: it waits for an answer. P |
| Navigation | | Meets | | | |
| Text | | Meets | Each says what it does now: offer, accept, withdraw, end | | P |
| Interaction | "Peace" and "Ally" of an ally | Meets | Off without a reason | Medium | "You are in the same alliance: there is peace between you." |
| Interaction | Offers and invitations | Meets | No sign that they were sent | Medium | Wait for the answer |
| Actions with impact | Ending peace | Meets | Asks, names the other, says when it ends | | P: `society-end-peace` |
| Integrity | Without a city, silenced | Meets | The reason is that of each button | | C |
| Accessibility | | Meets | | | `keyboard.txt` |
| Adaptation | | Meets | | | P at 800x600 |
| Performance | | Does not apply | Four buttons | | |

## Gifts: `send_goods.c`

| Criterion | Where and when | Result | Evidence and effect | Severity | Correction and how it was tried |
|---|---|---|---|---|---|
| Task and hierarchy | | Meets | To whom, what, how much | | P |
| Identity | | Meets | | | P |
| Navigation | Begins with what the city has most of | Meets | | | C |
| Text | | Meets | Says that it is a gift, and what is left for today | | P |
| Interaction | "Send" | Meets | Off without a reason: none in the warehouses, or no more today | Medium | Each has its text |
| Actions with impact | | Meets | Receiver in the title, "it is a gift" beside the button | | P |
| Integrity | Stock out of the city | Meets | Says how to see it, and does not show a zero | | P |
| Accessibility | Rows (2.5.8) | Meets | 21 of height | Low | 24. P |
| Adaptation | 800x600 | Meets | 592 of height | | P |
| Performance | | Does not apply | A fixed list | | |

## Messages: `talk.c`

| Criterion | Where and when | Result | Evidence and effect | Severity | Correction and how it was tried |
|---|---|---|---|---|---|
| Task and hierarchy | | Meets | Three rooms, the newest at the end | | P |
| Identity | Unread | Meets | A number, and yellow | | P |
| Navigation | Another room | Meets | What was typed for one is not sent to another | | C |
| Text | | Meets | Hour or age, name, text. An empty room says so | | P |
| Interaction | A message that is refused or not sent | Meets | The text was lost | Medium | Comes back to the field; without a connection it is not taken out |
| Interaction | Room of all, too many in a few seconds | Fails | The server drops it without a word. Five at once, and one more every two seconds: hardly anybody meets it | Low | Left: needs an answer in the protocol for each message |
| Actions with impact | | Meets | To whom is written above the field | | P |
| Integrity | | Meets | | | |
| Accessibility | "All", "Hear again" (2.5.8) | Meets | 22 of height | Low | 24 |
| Adaptation | | Meets | | | P at 800x600 |
| Performance | Conversations in the order of the last message | Meets | A new one moved the rows under the mouse | Medium | `ui_row()` with the account |
| Performance | 200 messages, the most that the server keeps of a conversation | Meets | Heights are measured once for each change, and only the lines that are seen are drawn. Measured | | |

## Notices: `notices.c`

| Criterion | Where and when | Result | Evidence and effect | Severity | Correction and how it was tried |
|---|---|---|---|---|---|
| Task and hierarchy | | Meets | The newest, with one button to where it can be solved | | P |
| Identity | Good, bad, neutral (1.4.1) | Meets | The colour of the stripe repeats what the text says | | P |
| Navigation | Behind a dialog | Meets | Were seen twice, whole in front and cut behind | Low | Only in front |
| Text | | Meets | Says what to do. Two at most when several windows were opened meanwhile | | P |
| Interaction | A click takes it away | Meets | Nothing told it | Low | "Dismiss this notice" |
| Actions with impact | | Does not apply | They ask for nothing | | |
| Integrity | Old notices | Meets | Appeared a year late | High | Fixed before this inspection |
| Accessibility | | Meets | Each is a stop of the keyboard | | C |
| Adaptation | | Meets | As many lines as needed | | P |
| Adaptation | In a battle | Meets | Four of them, 44 of height each, hid a third of the field, and a refusal was there long after it mattered | High | The two newest, for 5 s. The others end when they always did, and what they told is in the map, in diplomacy and in the report. One refusal at most, gone with the next order that is accepted. Help on its way takes one line. P: `help-battle-coming`, `help-battle-entered` |
| Performance | | Meets | A fixed number of them | | C |

## Signs over the city: `hud.c`

| Criterion | Where and when | Result | Evidence and effect | Severity | Correction and how it was tried |
|---|---|---|---|---|---|
| Task and hierarchy | | Meets | Armies above, the next request and the connection below | | P |
| Identity | | Meets | Glass, as other signs over the map | | P |
| Navigation | The sign of the request opens the requests | Meets | And tells how to hide it. When Rome asks for nothing it is that of the great work: never both | | P: `keyboard-city`, `work-sign` |
| Text | What a sign is for | Meets | Its help was written and never shown: the window of the city did not ask for it | Low | `window_online_hud_get_tooltip()`. `hint` in `screens-panel.txt` |
| Text | State of the connection | Meets | "38 ms, 5 ticks ahead" | Low | "Connection: answers in 38 ms, 250 ms in reserve" |
| Interaction | Reconnecting, catching up | Meets | A sign in the middle, below | | P |
| Actions with impact | | Does not apply | | | |
| Integrity | An army | Meets | Soldiers and time; at the gates no time | | P |
| Integrity | Sidebar of the original game | Meets | "Invasions: no invasions" beside "64 soldiers, arrive in 1 min 35 s", and "no requests" beside the request of Rome. Online it could say nothing else | Medium | Not shown online. P: `city-army-coming` |
| Accessibility | Over the map | Meets | Tab goes to the signs, and Escape gives the keys back to the map | | `ui_test` |
| Adaptation | 640x480 to 1920x1080 | Meets | A narrow view leaves out the button, that is in the menu too | | P |
| Performance | | Meets | Drawn again twice a second behind windows of the game | High | It stood still. Fixed before this inspection |

## While you were away: `away.c`

| Criterion | Where and when | Result | Evidence and effect | Severity | Correction and how it was tried |
|---|---|---|---|---|---|
| Task and hierarchy | | Meets | How long, people, money, and then what happened | | P |
| Identity | Bad news (1.4.1) | Meets | Coloured, and the words say it: "Not bought", "Defeat" | | P |
| Navigation | | Meets | | | P |
| Text | | Meets | Two lines for each: what, and how much or why | | P |
| Interaction | | Meets | One button | | |
| Actions with impact | | Does not apply | It only tells | | |
| Integrity | Years of the city and hours of the player | Meets | Both, named | | P |
| Accessibility | Moving the list | Meets | With the keys too | | `ui_test` |
| Adaptation | | Meets | | | P |
| Performance | | Meets | | | C |

## Report of a battle: `report.c`

| Criterion | Where and when | Result | Evidence and effect | Severity | Correction and how it was tried |
|---|---|---|---|---|---|
| Task and hierarchy | | Meets | Who won, losses, loot, tribute | | P: `report-defeat`, `report-victory` |
| Identity | | Meets | | | P |
| Navigation | | Meets | To the city, or back | | P |
| Text | | Meets | | | P |
| Interaction | | Meets | | | |
| Actions with impact | | Does not apply | It only tells | | |
| Integrity | Tribute | Meets | How long and how much, in years of the city | | P |
| Accessibility | Loot | Meets | Icons and numbers, the name in a tooltip of the mouse and nowhere else | Low | Left: the names of the goods do not fit beside eight icons |
| Adaptation | | Meets | | | P |
| Performance | | Does not apply | Nothing changes | | |

## Wear and supplies in the windows of the game: `upkeep.c`

| Criterion | Where and when | Result | Evidence and effect | Severity | Correction and how it was tried |
|---|---|---|---|---|---|
| Task and hierarchy | | Meets | One word, and below it what is missing | | P: `upkeep*.txt` |
| Identity | | Meets | Letters of the window it is in | | P |
| Navigation | | Does not apply | Has no controls | | |
| Text | | Meets | How long the stock lasts, in months or years | | P |
| Interaction | | Does not apply | Has no controls | | |
| Actions with impact | | Does not apply | Has no controls | | |
| Integrity | New city | Meets | Says when legions begin to need weapons | | P |
| Accessibility | "Bad" (1.4.1, 1.4.3) | Meets | In words and in red; the red had 3:1 | Medium | 5.4:1 |
| Adaptation | | Meets | | | P |
| Performance | | Meets | | | C |

## Sending an army or a fleet: `army.c`

| Criterion | Where and when | Result | Evidence and effect | Severity | Correction and how it was tried |
|---|---|---|---|---|---|
| Task and hierarchy | | Meets | Legions, what is wanted, what follows, the total | | P: `army` |
| Identity | | Meets | | | P |
| Navigation | The answer comes after another such window was opened | Meets | It closed that one | Low | Only the window that sent it. C |
| Text | | Meets | "War against Lambaesis" | | P |
| Task and hierarchy | Order of the legions | Meets | The only one that is ready was between those without soldiers, below what is seen | Medium | Ready ones first. P: `help-send` |
| Interaction | An army that the server does not let go | Meets | The window stayed as it was: the reason was a notice behind it | High | The reason is above the button, in red, until something else is chosen. `screens-neighbours.txt`, P: `army-refused` |
| Interaction | "Send an army" with no legion chosen | Meets | Off without a reason | Medium | Says to choose legions first, or that they are too few. `keyboard-war.txt` |
| Interaction | A seventh legion | Meets | The click did nothing | Low | Its tooltip says why. C |
| Actions with impact | | Meets | Target in the title, what is won and that the own protection ends | | P |
| Integrity | Soldiers | Meets | Of each legion and in all | | P |
| Accessibility | | Meets | Through the toolkit | | `keyboard-war.txt`: chosen, sent and called back with the keyboard |
| Adaptation | | Meets | | | P at 800x600 and 1024x768 |
| Performance | | Meets | Legions of one city | | C |

## A siege begins, and its hours: `siege.c`, `siege_window.c`

| Criterion | Where and when | Result | Evidence and effect | Severity | Correction and how it was tried |
|---|---|---|---|---|---|
| Task and hierarchy | | Meets | Which city, how it is won, how long it lasts | | P |
| Identity | Hours | Meets | Red for the hours of siege, that are the dangerous ones | | P |
| Navigation | | Meets | "Not now" leaves it to the officers, and the text says so | | P |
| Text | | Meets | Hours of the own clock, and it says so | | P |
| Interaction | "Command" when the siege is over | Meets | Off without a reason | Low | "This siege is over." C |
| Actions with impact | Hours | Meets | Says before that a change takes days, and can not be repeated soon | | P |
| Integrity | | Meets | The chosen hours are written in large letters below | | P |
| Accessibility | Half hours (2.5.8) | Meets | 48 targets of 10x28: too narrow, and 48 stops of the Tab key | Medium | Buttons `-` and `+` beside the hours, and the day is one stop. `keyboard-war.txt`, P: `keyboard-siege-hours` |
| Adaptation | | Meets | | | P |
| Performance | | Does not apply | Nothing changes | | |

## Orders for the defence: `defence.c`

| Criterion | Where and when | Result | Evidence and effect | Severity | Correction and how it was tried |
|---|---|---|---|---|---|
| Task and hierarchy | | Meets | What the officers do, and where each legion stands | | P |
| Identity | | Meets | | | P |
| Navigation | | Meets | Escape lets the legion go, and then leaves | | C |
| Text | "Defend gates" | Meets | | | P |
| Interaction | | Meets | | | P |
| Actions with impact | | Meets | Can be changed again at any time: no question | | C |
| Integrity | | Meets | | | |
| Interaction | What a legion does without its governor | Meets | Only where it waits: the officers ran to the enemies with it | High | "Hold the place", also for a legion that has no place yet. The end of `keyboard-rally.txt`, P: `battle-rally-holds` |
| Accessibility | The place of a legion (2.1.1) | Meets | Only with the mouse on the map | Medium | The map is a stop of the Tab key with a mark that the arrows move: Home is the legion, End where it waits, Enter says yes. `keyboard-rally.txt`, P: `battle-rally-*` |
| Adaptation | | Meets | | | P |
| Performance | | Meets | | | C |

## Battle: `battle.c`, `war_view.c`

| Criterion | Where and when | Result | Evidence and effect | Severity | Correction and how it was tried |
|---|---|---|---|---|---|
| Task and hierarchy | | Meets | Time, stage and what to do now, above; legions at the side | | P |
| Identity | | Meets | | | P |
| Navigation | | Meets | | | P |
| Text | | Meets | One sentence for each stage and side | | P: `battle-*` |
| Text | Formations | Meets | Only the name. Nobody could know what they are for | High | Attack and defence of this troop in this formation: standing, from another side, on the move and in a charge, and what an arrow takes. `formations_test.c` compares them with the blows of `combat.c` |
| Interaction | "To the fort", "All to the forts", formations | Meets | Off without a reason when the battle is over, while reconnecting, or when they are already on their way. Formations were not even off: the click did nothing | Medium | Each says which. `expect_explained` in `keyboard-war.txt` |
| Interaction | Sending a legion somewhere (4.1.3) | Meets | The sound and the mark said yes to any click, also to those for a legion that ran, that was cursed, or to a wharf | High | "Orders of a battle", below. `battle-orders.txt`, P: `battle-orders-*` |
| Interaction | Leaving a fight | Meets | An order to move did nothing for whoever was in a duel, and nothing said so | High | A button that asks for the place, says why it is off, and can be taken back. `battle-tactics.txt`, P: `battle-tactics-*` |
| Interaction | Holding a place | Meets | Whoever stood in a good line had to send each legion back to it again and again | High | A button that stays pressed, with what it gives and what it costs in numbers. For several legions it is on if all of them do it. Off, with the reason, while they mop up. `battle-tactics.txt`, P: `battle-tactics-holds` |
| Interaction | Several legions | Meets | One by one | High | A box with the mouse, Shift and click, a square in each row, Ctrl+A for all. They keep their places to each other, formations and the way back are for all of them. The square is there for who cannot drag (2.5.7) nor hold a key. The same script |
| Actions with impact | All back | Meets | Asks and says what follows | | P: `battle-question` |
| Integrity | | Meets | Both ways to lose have a bar with a number and its limit | | P |
| Integrity | What a legion does | Meets | "Fighting" was all of it. Nobody saw that nine of sixteen could not hear the order | High | How many fight, march, are there and wait; the morale with a notch where it breaks; and where it looks, as an arrow on the ground and as words. P: `battle-orders-*` |
| Accessibility | State of a legion (1.4.1) | Meets | A word in the tooltip, a bar and a number. The point where it breaks is a notch and a number, a refusal is a cross and a sentence | | C |
| Accessibility | Sending a legion somewhere (2.1.1) | Meets | Only with the mouse on the map, as in the original game | Medium | A mark on the map that the arrows move, as in the orders for the defence. End of `battle-orders.txt`, P: `battle-orders-keyboard-*` |
| Adaptation | What covers the field | Meets | Notices, see above | | P at 800x600, 1024x768 and 1920x1080 |
| Adaptation | Texts below the list, more legions than fit | Meets | The help ended under the last button in Portuguese and Spanish, and with it the key for all legions. Beside a scrollbar what a legion does was cut | Medium | The list leaves the room that the text needs, in any language, and `ui_script.c` fails if one ends below it. In a narrow row what it does takes the place of the number. `battle-many.txt`, P: `battle-many-*` |
| Performance | | Meets | Measured, see "How long a frame takes" | | |

### Orders of a battle

An order goes to the server and comes back in a turn: only then the city obeys, or not. `src/online/client/battle_orders.c` follows
each one, and the window says only what it knows:

| State | What is seen | What is heard |
|---|---|---|
| Refused before it is sent: the legion runs, is cursed or leaves, there is no way, the formation is not for it, there is no connection | A cross on the place, and why, with the name of the legion | The low sound of a button that does nothing |
| Sent | A grey mark with "..." | A click |
| Accepted by the city | A mark with the emblem of the legion and how many are there, "9/16", and a line from the legion to it | The soldiers answer |
| Refused by the city or by the server, or no answer in six seconds | The mark goes away, and why | As above |
| Done, or given up after half a minute without a step | The mark goes away. If they gave up, a sentence says so | |

What it can not know before: whether the server takes one more order now, and whether the way is still free when it arrives.

An order is for all the soldiers of the legion: whoever is in a duel follows it when that is over. To leave the fight at once is an
order of its own, "Leave the fight", because it costs morale: nobody should pay that for a click that only corrects a place. It is
off, and says why, while nobody fights or when the legion has just done it. Then it asks "Where to?", and the next click on the map,
or Enter with the mark of the keyboard, is the place. Escape, the right button or the same button take it back, and the legions
stay chosen.

A new order for legions is a line of `ORDERS` in `battle.c`: its name, its text, why a legion can not follow it, and what is sent, at
once or with a place that the player clicks.

## Diplomacy: `diplomacy.c`

| Criterion | Where and when | Result | Evidence and effect | Severity | Correction and how it was tried |
|---|---|---|---|---|---|
| Task and hierarchy | | Meets | Proposals above all, then the governors | | P |
| Identity | | Meets | | | P |
| Navigation | | Meets | Opens where something waits | | C |
| Text | | Meets | | | P |
| Interaction | Accept, decline, silence, remove, leave, found | Meets | No sign that the answer was sent | Medium | "Wait...", in that row only. `ui_test` |
| Interaction | "Reinforce" without a city | Meets | Opened nothing | Low | Off, and says why. C |
| Forms | Name of a new alliance | Meets | The error stayed when the name was right | Low | Goes away |
| Actions with impact | Leaving an alliance | Meets | Asked without the name of the alliance | Low | Names it. P: `society-leave-alliance` |
| Integrity | | Meets | | | |
| Accessibility | Members who are here now (1.4.1) | Meets | Only their green told it | Medium | A square, full or empty, with its words in the tooltip. P: `help-members` |
| Adaptation | | Meets | | | P at 800x600 |
| Performance | Proposals and governors that come and go | Meets | "Accept" could be for whoever came to that row, with the mouse and with the keyboard | High | `ui_row()` with the number of the proposal or of the governor. `ui_test` |
| Performance | 1000 governors | Meets | Measured, see "How long a frame takes" | | |

## What is left, and how to verify it

| What | Why | How to go on |
|---|---|---|
| A message to all that the server drops, because there were too many in a few seconds | The protocol has no answer for a message | An answer to each message in the next version of the protocol |
| Names of the goods in a report | Eight names do not fit beside eight icons | They are in the tooltips |
| A screen reader | The game draws pixels | A bridge from the names of `ui.c` to that of the system. Verify with VoiceOver, NVDA and Orca |
| People | All of this was seen by who inspects and by scripts | Five people who never played it: found a city, sell something, offer peace, defend a siege. Where do they stop? |
| Colour blindness, large letters, a real touch screen | Only the numbers of contrast and size were looked at | A filter of the system over the pictures; the scale of the options from 100 to 200; a tablet |
| Computers without an M series processor | Frames were measured on one computer only | `measure` in a script, see `test/online/README.md` |
