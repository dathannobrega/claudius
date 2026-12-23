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
`keyboard-founding.txt`, `market.txt` and `screens*.txt` go through the windows. "P:" is a picture that was looked at, "C:" is what
was only read in the code.

## What no window has

- **A screen reader finds nothing.** The game draws pixels, and neither SDL nor the original game tells the system what is on the
  screen. Everything that can be pressed has a name inside the toolkit, so that a bridge could be built on `ui.c` alone.
- **Scripts do not photograph tooltips of the mouse**, that are drawn after the picture is taken: they print them (`hint`). The hint
  beside the focus of the keyboard is in the pictures.
- **The windows of the original game** (advisors, buildings, menu above, questions with ✓ and ✗) are as they were: they have their
  own keys, and stay out of this list.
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
| Performance | Number of parts of a window | Meets | 500 stops of the keyboard and 16 groups at most; what is not on the screen is not laid out | | C |

## How long a frame takes

Drawing and input, without the wait for the screen, with the processor alone (no graphics card), on a computer with an M series
processor. A real server with 1050 places, 1001 cities, 9000 orders, 90 alliances of ten, 15 titles, 200 messages in one
conversation and 298 conversations more. In milliseconds: the median, and 95% of 200 frames are faster than the second number. 16.7
is a screen of 60 frames each second.

| Window | 1024x768 | 3840x2160 |
|---|---|---|
| The city itself, to compare | 3.7, 3.9 | 39.4, 50.0 |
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
| Navigation | | Meets | From the market back to the city, from the others back to the menu | | `keyboard.txt` |
| Text | "Defence orders" | Meets | Each entry has the title of what it opens | | P |
| Interaction | In a battle | Meets | Map, market, goals, diplomacy and defence orders were off without a word | Medium | "Leave the battle first." C, and `expect_explained` in the city |
| Actions with impact | Leave city, battle, game | Meets | Asks, and says what goes on without the player | | P: `battle-question` |
| Integrity | "Diplomacy (3)" | Meets | Counts what waits: proposals and unread messages | | C |
| Accessibility | | Meets | | | `keyboard.txt`, P: `keyboard-menu` |
| Adaptation | 640x480 to 1920x1080 | Meets | Fits at 480 of height | | P at 800x600 and 1024x768, C for the others |
| Performance | | Meets | Eleven parts | | |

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
| Actions with impact | Call an army back | Fails | "Call the army back?" without saying which; the button does not wait for the answer | Medium | After the reinforcements of allies are merged, which change the same rows |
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
| Integrity | Unknown stock out of the city | Meets | Says that it is not known | | C |
| Accessibility | | Meets | | | `market.txt` has a half with the keyboard only |
| Integrity | "Buy at" and "Sell at" | Meets | The own order counted as the best price, but a city never trades with itself: the price that was proposed bought nothing | Medium | Only the orders of others. `market.txt`, P: `market-own-order` |
| Accessibility | Rows of goods and offers (2.5.8) | Meets | 21 and 20 of height, one next to the other | Low | 24 from 656 of height on. Below that all 21 goods have to fit, and the keyboard is the other way. P |
| Adaptation | 800x600, 1024x768 | Meets | | | P in two languages |
| Performance | Offers that change | Meets | See `ui_row()` | | `ui_test` |
| Performance | 9000 orders | Meets | 32 ms for each frame: every price of the list looked at all orders | High | All prices at once, and only after a change: 5 ms |

## Goals and glory: `goals.c`

| Criterion | Where and when | Result | Evidence and effect | Severity | Correction and how it was tried |
|---|---|---|---|---|---|
| Task and hierarchy | | Meets | Request, progress, reward, how to do it | | P |
| Identity | | Meets | Gold only for glory and the own row | | P |
| Navigation | Opened again | Meets | Always at the first tab | Low | As it was left; the sign over the city opens the requests |
| Text | Rankings and hall | Meets | Numbers without a header | Medium | Place, governor and what is counted. P |
| Text | Titles in the hall | Meets | "First in Pop..." | Medium | Wider. P in two languages |
| Interaction | "Exchange" | Meets | Sent twice by a double click | Medium | Waits. The reason when it is off was there |
| Actions with impact | "Exchange" | Meets | Costs nothing but a wait, that the tooltip tells: no question | | C |
| Integrity | Loading, nobody, not yet | Meets | Three texts, and none is a zero | | P |
| Accessibility | | Meets | | | `keyboard.txt` |
| Adaptation | 800x600, 1920x1080 | Meets | | | P |
| Performance | Hall of many seasons | Meets | Only the rows that are seen | | C |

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
| Performance | | Meets | A fixed number of them | | C |

## Signs over the city: `hud.c`

| Criterion | Where and when | Result | Evidence and effect | Severity | Correction and how it was tried |
|---|---|---|---|---|---|
| Task and hierarchy | | Meets | Armies above, the next request and the connection below | | P |
| Identity | | Meets | Glass, as other signs over the map | | P |
| Navigation | The sign of the request opens the requests | Meets | And tells how to hide it | | P: `keyboard-city` |
| Text | State of the connection | Meets | "38 ms, 5 ticks ahead" | Low | "Connection: answers in 38 ms, 250 ms in reserve" |
| Interaction | Reconnecting, catching up | Meets | A sign in the middle, below | | P |
| Actions with impact | | Does not apply | | | |
| Integrity | An army | Meets | Soldiers and time; at the gates no time | | P |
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

## Windows that another change was rewriting at the time

The reinforcements of allies change `army.c`, `siege.c`, `battle.c`, `war_view.c` and `diplomacy.c`. They were read, photographed and
judged, and are corrected after that change.

### Sending an army or a fleet: `army.c`

| Criterion | Where and when | Result | Evidence and effect | Severity | Correction and how it was tried |
|---|---|---|---|---|---|
| Task and hierarchy | | Meets | Legions, what is wanted, what follows, the total | | P: `army` |
| Identity | | Meets | | | P |
| Navigation | | Meets | | | C |
| Text | | Meets | "War against Lambaesis" | | P |
| Interaction | "Send an army" with no legion chosen | Fails | Off without a reason | Medium | |
| Interaction | A seventh legion | Fails | The click does nothing. The most is written below | Low | |
| Actions with impact | | Meets | Target in the title, what is won and that the own protection ends | | P |
| Integrity | Soldiers | Meets | Of each legion and in all | | P |
| Accessibility | | Meets | Through the toolkit | | C |
| Adaptation | | Meets | | | P at 1024x768 |
| Performance | | Meets | Legions of one city | | C |

### A siege begins, and its hours: `siege.c`, `siege_window.c`

| Criterion | Where and when | Result | Evidence and effect | Severity | Correction and how it was tried |
|---|---|---|---|---|---|
| Task and hierarchy | | Meets | Which city, how it is won, how long it lasts | | P |
| Identity | Hours | Meets | Red for the hours of siege, that are the dangerous ones | | P |
| Navigation | | Meets | "Not now" leaves it to the officers, and the text says so | | P |
| Text | | Meets | Hours of the own clock, and it says so | | P |
| Interaction | "Command" when the siege is over | Fails | Off without a reason | Low | |
| Actions with impact | Hours | Meets | Says before that a change takes days, and can not be repeated soon | | P |
| Integrity | | Meets | The chosen hours are written in large letters below | | P |
| Accessibility | Half hours (2.5.8) | Meets | 48 targets of 10x28: too narrow, and 48 stops of the Tab key | Medium | Buttons `-` and `+` beside the hours, and the day is one stop. `keyboard-war.txt`, P: `keyboard-siege-hours` |
| Adaptation | | Meets | | | P |
| Performance | | Does not apply | Nothing changes | | |

### Orders for the defence: `defence.c`

| Criterion | Where and when | Result | Evidence and effect | Severity | Correction and how it was tried |
|---|---|---|---|---|---|
| Task and hierarchy | | Meets | What the officers do, and where each legion stands | | P |
| Identity | | Meets | | | P |
| Navigation | | Meets | Escape lets the legion go, and then leaves | | C |
| Text | "Defend gates" | Meets | | | P |
| Interaction | | Meets | | | P |
| Actions with impact | | Meets | Can be changed again at any time: no question | | C |
| Integrity | | Meets | | | |
| Accessibility | The place of a legion (2.1.1) | Fails | Only with the mouse on the map. Without it the legions stay at their forts, and the officers lead them | Medium | |
| Adaptation | | Meets | | | P |
| Performance | | Meets | | | C |

### Battle: `battle.c`, `war_view.c`

| Criterion | Where and when | Result | Evidence and effect | Severity | Correction and how it was tried |
|---|---|---|---|---|---|
| Task and hierarchy | | Meets | Time, stage and what to do now, above; legions at the side | | P |
| Identity | | Meets | | | P |
| Navigation | | Meets | | | P |
| Text | | Meets | One sentence for each stage and side | | P: `battle-*` |
| Interaction | "To the fort", "All to the forts" | Fails | Off without a reason when the battle is over, while reconnecting, or when they are already on their way | Medium | |
| Actions with impact | All back | Meets | Asks and says what follows | | P: `battle-question` |
| Integrity | | Meets | Both ways to lose have a bar with a number and its limit | | P |
| Accessibility | State of a legion (1.4.1) | Meets | A word in the tooltip, a bar and a number | | C |
| Accessibility | Sending a legion somewhere (2.1.1) | Fails | Only with the mouse on the map, as in the original game. Who does not use one leaves the officers to lead: a siege can be won without a click | Medium | |
| Adaptation | | Meets | | | P |
| Performance | | Not verified | | | |

### Diplomacy: `diplomacy.c`

| Criterion | Where and when | Result | Evidence and effect | Severity | Correction and how it was tried |
|---|---|---|---|---|---|
| Task and hierarchy | | Meets | Proposals above all, then the governors | | P |
| Identity | | Meets | | | P |
| Navigation | | Meets | Opens where something waits | | C |
| Text | | Meets | | | P |
| Interaction | Accept, decline, silence, remove | Fails | No sign that the answer was sent | Medium | |
| Actions with impact | Leaving an alliance | Fails | Asks and says what follows, without the name of the alliance | Low | |
| Integrity | | Meets | | | |
| Accessibility | Members who are here now (1.4.1) | Fails | Only their green tells it | Medium | |
| Adaptation | | Meets | | | P at 800x600 |
| Performance | Proposals and governors that come and go | Fails | The rows have the number of their position: "Accept" may be for whoever came to that row | High | |
| Performance | 1000 governors | Not verified | | | |
