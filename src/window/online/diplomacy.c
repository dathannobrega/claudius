#include "diplomacy.h"

#include "core/string.h"
#include "graphics/window.h"
#include "input/input.h"
#include "online/client/empire.h"
#include "online/client/net.h"
#include "online/client/society.h"
#include "online/client/text.h"
#include "window/online/army.h"
#include "window/online/empire.h"
#include "window/online/governor.h"
#include "window/online/notices.h"
#include "window/online/talk.h"
#include "window/online/ui.h"
#include "window/popup_dialog.h"

#define WIDTH_BLOCKS 49
#define HEIGHT_BLOCKS 37
#define MARGIN 16
#define INNER_BLOCKS (WIDTH_BLOCKS - 2)
#define LIST_BLOCKS 25
#define LIST_WIDTH (LIST_BLOCKS * 16)
#define LIST_ROW_WIDTH (LIST_WIDTH - 36)
#define RIGHT_X (MARGIN + LIST_WIDTH + 14)
#define RIGHT_WIDTH (WIDTH_BLOCKS * 16 - RIGHT_X - MARGIN)
#define ROW_HEIGHT 38
#define MEMBER_ROW_HEIGHT 38
#define TEXT_ROW_HEIGHT 18
#define PROPOSAL_ROW_HEIGHT 28
#define MAX_SHOWN_PROPOSALS 3
#define MAX_PROPOSALS 60
#define FOUND_HEIGHT 158

typedef enum {
    TAB_GOVERNORS,
    TAB_ALLIANCES,
    TAB_TALK
} diplomacy_tab;

typedef struct {
    int64_t id;
    int64_t account;
    int is_invitation;
} proposal;

static struct {
    diplomacy_tab tab;
    int64_t account;           /**< The chosen governor and the chosen alliance */
    int64_t alliance;
    int64_t member_to_remove;
    int row_to_remove;
    int is_founding;
    int is_name_missing;
    ui_list governors;
    ui_list alliances;
    ui_list members;
    ui_list proposals;
} data;

static uint8_t alliance_name[CN_NAME_SIZE];
static input_box name_box = {
    .font = FONT_NORMAL_WHITE, .allow_punctuation = 1, .text = alliance_name, .text_length = 33
};

static void go_to(diplomacy_tab tab)
{
    if (data.tab != tab) {
        ui_release_keyboard();
        data.tab = tab;
    }
}

static void close_window(void)
{
    ui_release_keyboard();
    online_society_forget_notices();
    window_go_back();
}

/** A row of a list. @return the state of ui_area() */
static int list_row(const char *name, int x, int y, int width, int height, int is_selected)
{
    int state = ui_area(name, x, y, width, height);
    if (is_selected) {
        ui_fill(x, y, width, height - 2, 0xff7a3018);
    }
    if (is_selected || (ui_is_drawing() && (state & UI_HOVERED))) {
        ui_frame(x, y, width, height - 2, is_selected ? COLOR_FONT_YELLOW : COLOR_WHITE);
    }
    return state;
}

static int text_row(translation_key label, const uint8_t *value, int x, int y)
{
    int width = ui_text_width(translation_for(label), FONT_NORMAL_BLACK) + 8;
    ui_text(translation_for(label), x, y, FONT_NORMAL_BLACK, 0);
    ui_text_right(value, x + width, y, RIGHT_WIDTH - width, FONT_NORMAL_BROWN, 0);
    return y + TEXT_ROW_HEIGHT;
}

/* ---- What waits for an answer ---- */

static int find_proposals(proposal *found)
{
    int count = 0;
    for (int i = 0; i < cn_governor_count(); i++) {
        cn_governor governor;
        if (!cn_governor_get(i, &governor)) {
            continue;
        }
        if (governor.offer_to_me && count < MAX_PROPOSALS) {
            proposal offer = { governor.offer_to_me, governor.account, 0 };
            found[count++] = offer;
        }
        if (governor.invitation_to_me && count < MAX_PROPOSALS) {
            proposal invitation = { governor.invitation_to_me, governor.account, 1 };
            found[count++] = invitation;
        }
    }
    return count;
}

/** @return the height that they take */
static int layout_proposals(int x, int y)
{
    proposal found[MAX_PROPOSALS];
    int count = find_proposals(found);
    if (!count) {
        return 0;
    }
    int shown = count < MAX_SHOWN_PROPOSALS ? count : MAX_SHOWN_PROPOSALS;
    int blocks = (shown * PROPOSAL_ROW_HEIGHT + 10 + 15) / 16;
    ui_inner_panel(x, y, INNER_BLOCKS, blocks);
    int top = y + (blocks * 16 - shown * PROPOSAL_ROW_HEIGHT) / 2;
    int first = ui_list_begin(&data.proposals, x, top, INNER_BLOCKS * 16 - 4, shown * PROPOSAL_ROW_HEIGHT,
        PROPOSAL_ROW_HEIGHT, count);
    int right = x + INNER_BLOCKS * 16 - 40;
    for (int i = first; i < count && i < first + shown; i++) {
        cn_governor governor;
        if (!cn_governor_find(found[i].account, &governor)) {
            continue;
        }
        int row_y = top + (i - first) * PROPOSAL_ROW_HEIGHT;
        const uint8_t *name = online_text_from_utf8(governor.name);
        const uint8_t *text = found[i].is_invitation ?
            online_text(TR_ONLINE_INVITED, name, online_text_from_utf8(governor.alliance_name), 0) :
            online_text(TR_ONLINE_PEACE_OFFERED, name, 0, 0);
        ui_text_fit(text, x + 10, row_y + 8, right - x - 210, FONT_NORMAL_PLAIN, COLOR_FONT_YELLOW);
        ui_row(found[i].id);
        const char *accept = ui_name("accept", i - first);
        if (ui_button(accept, right - 192, row_y + 2, 94, 24, translation_for(TR_ONLINE_ACCEPT), UI_FILLED)) {
            ui_button_waits(accept, online_society_answer(found[i].id, 1));
        }
        const char *decline = ui_name("decline", i - first);
        if (ui_button(decline, right - 94, row_y + 2, 94, 24, translation_for(TR_ONLINE_DECLINE), UI_FILLED)) {
            ui_button_waits(decline, online_society_answer(found[i].id, 0));
        }
    }
    ui_row(0);
    return blocks * 16 + 8;
}

/* ---- Governors ---- */

static void layout_governor_row(const cn_governor *governor, int index, int x, int y)
{
    int is_selected = governor->account == data.account;
    ui_row(governor->account);
    if (list_row(ui_name("governor", index), x, y, LIST_ROW_WIDTH, ROW_HEIGHT, is_selected) & UI_CLICKED) {
        ui_use_input();
        data.account = governor->account;
    }
    const uint8_t *name = online_text_from_utf8(governor->name);
    if (governor->unread) {
        name = online_text(TR_ONLINE_COUNTED, name, online_text_number(governor->unread), 0);
    }
    ui_text_fit(name, x + 8, y + 5, LIST_ROW_WIDTH - 126, FONT_NORMAL_PLAIN, COLOR_WHITE);
    ui_text_right(translation_for(governor->online ? TR_ONLINE_PRESENT : TR_ONLINE_ABSENT), x + LIST_ROW_WIDTH - 118,
        y + 5, 110, FONT_NORMAL_PLAIN, governor->online ? UI_COLOR_NEIGHBOUR : COLOR_FONT_LIGHT_GRAY);
    if (governor->alliance) {
        ui_text_fit(online_text_from_utf8(governor->alliance_name), x + 8, y + 20, LIST_ROW_WIDTH - 156,
            FONT_NORMAL_PLAIN, UI_COLOR_DIM);
    }
    if (governor->silenced) {
        ui_text_right(translation_for(TR_ONLINE_SILENCED), x + LIST_ROW_WIDTH - 148, y + 20, 140,
            FONT_NORMAL_PLAIN, COLOR_FONT_LIGHT_GRAY);
    } else if (governor->peace != CN_PEACE_NONE) {
        ui_text_right(window_online_governor_peace(governor), x + LIST_ROW_WIDTH - 148, y + 20, 140, FONT_NORMAL_PLAIN,
            governor->peace == CN_PEACE_ENDING ? UI_COLOR_ALERT : COLOR_FONT_YELLOW);
    }
}

/** What there is to know about the chosen one, and what the player can do */
static void layout_governor(const cn_governor *governor, int x, int y, int bottom)
{
    ui_text_fit(online_text_from_utf8(governor->name), x, y, RIGHT_WIDTH, FONT_LARGE_BLACK, 0);
    y += 28;
    ui_text_fit(online_empire_city_name(governor->city), x, y, RIGHT_WIDTH, FONT_NORMAL_BROWN, 0);
    y += TEXT_ROW_HEIGHT + 4;
    y = text_row(TR_ONLINE_GOVERNOR_IS, translation_for(governor->online ? TR_ONLINE_PRESENT : TR_ONLINE_ABSENT), x, y);
    y = text_row(TR_ONLINE_POPULATION, online_text_number(governor->population), x, y);
    y = text_row(TR_ONLINE_ALLIANCE, governor->alliance ? online_text_from_utf8(governor->alliance_name) :
        translation_for(TR_ONLINE_NO_ALLIANCE), x, y);
    y = text_row(TR_ONLINE_BETWEEN_YOU, window_online_governor_peace(governor), x, y);
    int is_ally = governor->peace == CN_PEACE_ALLIED;
    if (is_ally) {
        online_help help = online_empire_help_between(governor->city);
        y = text_row(TR_ONLINE_HELP_MINE_THERE, online_text_number(help.mine), x, y);
        y = text_row(TR_ONLINE_HELP_THEIRS_HERE, online_text_number(help.theirs), x, y);
    }
    y += 8;
    switch (window_online_governor_buttons(governor, governor->city, x, y, RIGHT_WIDTH)) {
        case ONLINE_GOVERNOR_WRITE:
            window_online_talk_choose(governor->account);
            go_to(TAB_TALK);
            return;
        case ONLINE_GOVERNOR_ELSEWHERE:
            return;
        default:
            break;
    }
    y += WINDOW_ONLINE_GOVERNOR_HEIGHT;
    int half = (RIGHT_WIDTH - 4) / 2;
    if (ui_button("see on map", x, y, half, 25, translation_for(TR_ONLINE_SEE_ON_MAP), 0)) {
        ui_release_keyboard();
        window_online_empire_show_city(governor->city);
        return;
    }
    ui_tooltip(x + RIGHT_WIDTH - half, y, half, 25, translation_for(TR_ONLINE_SILENCE_EXPLANATION));
    if (ui_button("silence", x + RIGHT_WIDTH - half, y, half, 25,
        translation_for(governor->silenced ? TR_ONLINE_HEAR_AGAIN : TR_ONLINE_SILENCE), 0)) {
        ui_button_waits("silence", online_society_silence(governor->account, !governor->silenced));
    }
    y += 29;
    if (is_ally) {
        ui_tooltip(x, y, RIGHT_WIDTH, 25, translation_for(TR_ONLINE_HELP_HINT));
        if (ui_button_unless("reinforce", x, y, RIGHT_WIDTH, 25, translation_for(TR_ONLINE_HELP_REINFORCE), 0,
            online_empire_first_own_city() ? 0 : translation_for(TR_ONLINE_DIPLOMACY_NEEDS_CITY))) {
            ui_release_keyboard();
            window_online_army_show_help(governor->city);
            return;
        }
        y += 29;
    }
    y += 11;
    if (y + 80 <= bottom) {
        const uint8_t *text = online_text(TR_ONLINE_PEACE_EXPLANATION, online_society_notice_time(), 0, 0);
        if (!online_empire_first_own_city()) {
            text = translation_for(TR_ONLINE_DIPLOMACY_NEEDS_CITY);
        } else if (governor->silenced) {
            text = translation_for(TR_ONLINE_SILENCE_EXPLANATION);
        }
        ui_text_lines(text, x, y, RIGHT_WIDTH, FONT_NORMAL_BLACK, 0);
    }
}

static void layout_governors(int x, int y, int bottom)
{
    cn_governor governor;
    // the player is the first one
    int skipped = cn_governor_get(0, &governor) && governor.is_me;
    int count = cn_governor_count() - skipped;
    int blocks = (bottom - y) / 16;
    ui_inner_panel(x, y, LIST_BLOCKS, blocks);
    if (!count) {
        ui_text_lines(translation_for(TR_ONLINE_NO_GOVERNORS), x + 12, y + 14, LIST_WIDTH - 24, FONT_NORMAL_WHITE, 0);
        return;
    }
    int height = blocks * 16 - 12;
    int first = ui_list_begin(&data.governors, x, y + 6, LIST_WIDTH - 4, height, ROW_HEIGHT, count);
    int visible = ui_list_visible_rows(height, ROW_HEIGHT);
    for (int i = first; i < count && i < first + visible; i++) {
        if (cn_governor_get(skipped + i, &governor)) {
            layout_governor_row(&governor, i - first, x + 6, y + 8 + (i - first) * ROW_HEIGHT);
        }
    }
    ui_row(0);
    if (cn_governor_find(data.account, &governor) && !governor.is_me) {
        ui_row(governor.account);
        layout_governor(&governor, x + LIST_WIDTH + 14, y, bottom);
        ui_row(0);
    } else if (cn_governor_get(skipped, &governor)) {
        data.account = governor.account;
    }
}

/* ---- Alliances ---- */

static void on_leave_confirmed(int is_accepted, int is_checked)
{
    if (is_accepted) {
        ui_button_waits("leave alliance", online_society_leave_alliance());
    }
}

static void on_remove_confirmed(int is_accepted, int is_checked)
{
    if (is_accepted) {
        ui_row(data.member_to_remove);
        ui_button_waits(ui_name("remove", data.row_to_remove), online_society_remove_member(data.member_to_remove));
        ui_row(0);
    }
}

/** The dialog keeps the text while it is open */
static void confirm(translation_key question, const uint8_t *text, void (*on_answer)(int is_accepted, int is_checked))
{
    static uint8_t kept[ONLINE_TEXT_SIZE];
    string_copy(text, kept, ONLINE_TEXT_SIZE);
    window_popup_dialog_show_confirmation(translation_for(question), kept, 0, on_answer);
}

static void on_founded(int reply_code, int64_t id)
{
    data.is_founding = 0;
    if (reply_code == CN_REPLY_OK) {
        alliance_name[0] = 0;
        ui_release_keyboard();
        data.alliance = 0; // the own one
    }
}

static void found_alliance(void)
{
    char name[CN_NAME_SIZE];
    data.is_name_missing = !online_text_name_to_utf8(alliance_name, name);
    ui_release_keyboard();
    if (data.is_name_missing) {
        ui_focus_text_field(&name_box);
        return;
    }
    int request = online_society_found_alliance(name, on_founded);
    data.is_founding = request > 0;
    ui_button_waits("found alliance", request);
}

static void layout_foundation(int x, int y)
{
    int has_city = online_empire_first_own_city() != 0;
    y += ui_text_lines(translation_for(has_city ? TR_ONLINE_ALLIANCE_EXPLANATION : TR_ONLINE_DIPLOMACY_NEEDS_CITY), x, y,
        LIST_WIDTH, FONT_NORMAL_BLACK, 0) + 4;
    if (!has_city) {
        return;
    }
    char name[CN_NAME_SIZE];
    data.is_name_missing = data.is_name_missing && !online_text_name_to_utf8(alliance_name, name);
    if (data.is_name_missing) {
        ui_text_fit(translation_for(TR_ONLINE_ALLIANCE_NAME_MISSING), x, y, LIST_WIDTH, FONT_NORMAL_RED, 0);
    } else {
        ui_text_fit(translation_for(TR_ONLINE_ALLIANCE_NAME), x, y, LIST_WIDTH, FONT_NORMAL_BLACK, 0);
    }
    y += 18;
    int is_accepted = ui_text_field("alliance name", &name_box, x, y, LIST_BLOCKS);
    int is_clicked = ui_button("found alliance", x, y + 38, LIST_WIDTH, 26, translation_for(TR_ONLINE_FOUND_ALLIANCE),
        0);
    if (!data.is_founding && (is_accepted || is_clicked)) {
        found_alliance();
    }
}

static void layout_alliance_list(int x, int y, int bottom, int max_members)
{
    int count = cn_alliance_count();
    int blocks = (bottom - y) / 16;
    ui_inner_panel(x, y, LIST_BLOCKS, blocks);
    if (!count) {
        ui_text_lines(translation_for(TR_ONLINE_NO_ALLIANCES), x + 12, y + 14, LIST_WIDTH - 24, FONT_NORMAL_WHITE, 0);
        return;
    }
    int height = blocks * 16 - 12;
    int first = ui_list_begin(&data.alliances, x, y + 6, LIST_WIDTH - 4, height, ROW_HEIGHT, count);
    int visible = ui_list_visible_rows(height, ROW_HEIGHT);
    for (int i = first; i < count && i < first + visible; i++) {
        cn_alliance alliance;
        if (!cn_alliance_get(i, &alliance)) {
            continue;
        }
        int left = x + 6;
        int top = y + 8 + (i - first) * ROW_HEIGHT;
        ui_row(alliance.id);
        int state = list_row(ui_name("alliance", i - first), left, top, LIST_ROW_WIDTH, ROW_HEIGHT,
            alliance.id == data.alliance);
        if (state & UI_CLICKED) {
            ui_use_input();
            data.alliance = alliance.id;
        }
        ui_text_fit(online_text_from_utf8(alliance.name), left + 8, top + 5, LIST_ROW_WIDTH - 170, FONT_NORMAL_PLAIN,
            alliance.mine ? COLOR_FONT_YELLOW : COLOR_WHITE);
        ui_text_right(online_text(TR_ONLINE_MEMBERS, online_text_number(alliance.members),
            online_text_number(max_members), 0), left + LIST_ROW_WIDTH - 162, top + 5, 154, FONT_NORMAL_PLAIN,
            COLOR_WHITE);
        ui_text_fit(online_text(TR_ONLINE_FOUNDED_BY, online_text_from_utf8(alliance.founder_name), 0, 0), left + 8,
            top + 20, LIST_ROW_WIDTH - 16, FONT_NORMAL_PLAIN, UI_COLOR_DIM);
    }
    ui_row(0);
}

/** Who has legions where: those of the player and of the member with each other, or else how many others are with him.
 *  @return 0 if there are none */
static const uint8_t *legions_of_member(const cn_governor *member)
{
    online_help help = online_empire_help_between(member->city);
    if (help.mine && help.theirs) {
        return online_text(TR_ONLINE_HELP_BOTH, online_text_number(help.mine), online_text_number(help.theirs), 0);
    }
    if (help.mine || help.theirs) {
        return online_text(help.mine ? TR_ONLINE_HELP_MINE : TR_ONLINE_HELP_THEIRS,
            online_text_number(help.mine ? help.mine : help.theirs), 0, 0);
    }
    const online_city *city = online_empire_find_city(member->city);
    return city && city->net.allied_soldiers ?
        online_text(TR_ONLINE_HELP_OTHERS, online_text_number(city->net.allied_soldiers), 0, 0) : 0;
}

/** @return 1 if a member was chosen, and something else is shown now */
static int layout_member(const cn_governor *member, const cn_alliance *alliance, const cn_society *society, int index,
    int x, int y, int width)
{
    int can_remove = alliance->mine && society->is_founder && !member->is_me;
    if (can_remove && ui_button(ui_name("remove", index), x + width - 84, y + 6, 82, 23,
        translation_for(TR_ONLINE_REMOVE_MEMBER), UI_FILLED)) {
        data.member_to_remove = member->account;
        data.row_to_remove = index;
        confirm(TR_ONLINE_REMOVE_MEMBER_QUESTION, online_text(TR_ONLINE_REMOVE_MEMBER_TEXT,
            online_text_from_utf8(member->name), online_society_notice_time(), 0), on_remove_confirmed);
        return 1;
    }
    int state = list_row(ui_name("member", index), x, y, width, MEMBER_ROW_HEIGHT, 0);
    const uint8_t *name = member->is_me ? translation_for(TR_ONLINE_YOU) : online_text_from_utf8(member->name);
    // full or empty, and not only the colour
    if (member->online) {
        ui_fill(x + 6, y + 7, 9, 9, UI_COLOR_NEIGHBOUR);
    } else {
        ui_frame(x + 6, y + 7, 9, 9, COLOR_FONT_LIGHT_GRAY);
    }
    ui_tooltip(x, y, width, MEMBER_ROW_HEIGHT, translation_for(member->online ? TR_ONLINE_PRESENT : TR_ONLINE_ABSENT));
    ui_text_fit(name, x + 22, y + 5, width - 116, FONT_NORMAL_PLAIN, member->is_me ? COLOR_FONT_YELLOW : COLOR_WHITE);
    if (member->account == alliance->founder) {
        ui_text_right(translation_for(TR_ONLINE_FOUNDER), x + width - 94, y + 5, 88, FONT_NORMAL_PLAIN, UI_COLOR_DIM);
    }
    const uint8_t *help = legions_of_member(member);
    if (help) {
        ui_text_fit(help, x + 22, y + 20, width - (can_remove ? 112 : 28), FONT_NORMAL_PLAIN, UI_COLOR_NEIGHBOUR);
    }
    if ((state & UI_CLICKED) && !member->is_me) {
        ui_use_input();
        data.account = member->account;
        go_to(TAB_GOVERNORS);
        return 1;
    }
    return 0;
}

static void layout_alliance(const cn_alliance *alliance, const cn_society *society, int x, int y, int bottom)
{
    ui_text_fit(online_text_from_utf8(alliance->name), x, y, RIGHT_WIDTH, FONT_LARGE_BLACK, 0);
    y += 28;
    ui_text_fit(online_text(TR_ONLINE_MEMBERS, online_text_number(alliance->members),
        online_text_number(society->max_members), 0), x, y, RIGHT_WIDTH, FONT_NORMAL_BROWN, 0);
    y += TEXT_ROW_HEIGHT;
    int list_bottom = alliance->mine ? bottom - 74 : bottom;
    int width = RIGHT_WIDTH / 16 * 16;
    int blocks = (list_bottom - y) / 16;
    int height = blocks * 16 - 12;
    ui_inner_panel(x, y, width / 16, blocks);
    int count = cn_member_count(alliance->id);
    int first = ui_list_begin(&data.members, x, y + 6, width - 4, height, MEMBER_ROW_HEIGHT, count);
    int visible = ui_list_visible_rows(height, MEMBER_ROW_HEIGHT);
    int row_width = width - 12 - (count > visible ? 24 : 0);
    for (int i = first; i < count && i < first + visible; i++) {
        cn_governor member;
        if (!cn_member_get(alliance->id, i, &member)) {
            continue;
        }
        ui_row(member.account);
        int is_elsewhere = layout_member(&member, alliance, society, i - first, x + 6,
            y + 8 + (i - first) * MEMBER_ROW_HEIGHT, row_width);
        ui_row(0);
        if (is_elsewhere) {
            return;
        }
    }
    if (!alliance->mine) {
        return;
    }
    ui_text_lines(translation_for(TR_ONLINE_INVITE_HINT), x, bottom - 68, RIGHT_WIDTH, FONT_NORMAL_BLACK, 0);
    if (ui_button("leave alliance", x, bottom - 28, RIGHT_WIDTH, 26, translation_for(TR_ONLINE_LEAVE_ALLIANCE), 0)) {
        confirm(TR_ONLINE_LEAVE_ALLIANCE_QUESTION, online_text(TR_ONLINE_LEAVE_ALLIANCE_TEXT,
            online_society_notice_time(), online_text_from_utf8(alliance->name), 0), on_leave_confirmed);
    }
}

static int find_alliance(int64_t id, cn_alliance *alliance)
{
    for (int i = 0; i < cn_alliance_count(); i++) {
        if (cn_alliance_get(i, alliance) && alliance->id == id) {
            return 1;
        }
    }
    return 0;
}

static void layout_alliances(int x, int y, int bottom)
{
    cn_society society;
    cn_society_get(&society);
    if (society.alliance) {
        layout_alliance_list(x, y, bottom, society.max_members);
    } else {
        layout_alliance_list(x, y, bottom - FOUND_HEIGHT, society.max_members);
        layout_foundation(x, bottom - FOUND_HEIGHT + 8);
    }
    cn_alliance alliance;
    // the first one is the own one
    if (find_alliance(data.alliance, &alliance) || cn_alliance_get(0, &alliance)) {
        data.alliance = alliance.id;
        layout_alliance(&alliance, &society, x + LIST_WIDTH + 14, y, bottom);
    }
}

/* ---- The window ---- */

static const uint8_t *tab_title(diplomacy_tab tab)
{
    cn_society society;
    cn_society_get(&society);
    static const translation_key names[] = { TR_ONLINE_TAB_GOVERNORS, TR_ONLINE_TAB_ALLIANCES, TR_ONLINE_CHAT };
    const int numbers[] = { society.waiting, 0, window_online_talk_unread() };
    const uint8_t *name = translation_for(names[tab]);
    return numbers[tab] ? online_text(TR_ONLINE_COUNTED, name, online_text_number(numbers[tab]), 0) : name;
}

static void layout(void)
{
    int x, y;
    ui_dialog(WIDTH_BLOCKS, HEIGHT_BLOCKS, (const uint8_t *) "", &x, &y);
    int close_x = x + WIDTH_BLOCKS * 16 - MARGIN - 100;
    int close_y = y + 12;
    ui_text_fit(translation_for(TR_ONLINE_DIPLOMACY), x + MARGIN + 2, y + 16, 400, FONT_LARGE_BLACK, 0);
    static const char *tabs[] = { "tab governors", "tab alliances", "tab messages" };
    int tab_width = (INNER_BLOCKS * 16 - 12) / 3;
    x += MARGIN;
    for (int i = 0; i < 3; i++) {
        if (ui_button(tabs[i], x + i * (tab_width + 6), y + 48, tab_width, 26, tab_title((diplomacy_tab) i),
            data.tab == (diplomacy_tab) i ? UI_SELECTED : 0)) {
            go_to((diplomacy_tab) i);
        }
    }
    int top = y + 84;
    int bottom = y + HEIGHT_BLOCKS * 16 - 48;
    window_online_notices_layout_last(x + 4, bottom + 7, INNER_BLOCKS * 16 - 8);
    if (data.tab == TAB_TALK) {
        int blocks = (bottom - top) / 16;
        ui_inner_panel(x, top, INNER_BLOCKS, blocks);
        window_online_talk_layout(x + 8, top + 8, INNER_BLOCKS * 16 - 16, blocks * 16 - 16, 0);
    } else {
        top += layout_proposals(x, top);
        if (data.tab == TAB_GOVERNORS) {
            layout_governors(x, top, bottom);
        } else {
            layout_alliances(x, top, bottom);
        }
    }
    // the last one for the Tab key
    if (ui_button("close", close_x, close_y, 100, 26, translation_for(TR_ONLINE_CLOSE), 0)) {
        close_window();
    }
}

static void draw_background(void)
{
    ui_draw_over(layout);
}

static void draw_foreground(void)
{
    window_request_refresh();
}

static void handle_input(const mouse *m, const hotkeys *h)
{
    ui_handle_input(layout, m, h);
    if (!window_is(WINDOW_ONLINE_DIPLOMACY) || !input_go_back_requested(m, h)) {
        return;
    }
    if (ui_has_keyboard()) {
        ui_release_keyboard();
    } else {
        close_window();
    }
}

static void show(diplomacy_tab tab)
{
    go_to(tab);
    data.is_founding = 0;
    data.is_name_missing = 0;
    online_society_forget_notices();
    if (window_is(WINDOW_ONLINE_DIPLOMACY)) {
        window_invalidate();
        return;
    }
    ui_release_keyboard();
    window_type window = {
        WINDOW_ONLINE_DIPLOMACY,
        draw_background,
        draw_foreground,
        handle_input,
        ui_get_tooltip
    };
    window_show(&window);
}

void window_online_diplomacy_show(void)
{
    cn_society society;
    cn_society_get(&society);
    // where something waits, or else the governors
    show(!society.waiting && society.unread ? TAB_TALK : TAB_GOVERNORS);
    if (data.tab == TAB_TALK && society.unread_alliance) {
        window_online_talk_choose(0);
    }
}

void window_online_diplomacy_show_governor(int64_t account)
{
    if (account) {
        data.account = account;
    }
    show(TAB_GOVERNORS);
}

void window_online_diplomacy_show_alliances(void)
{
    show(TAB_ALLIANCES);
}

void window_online_diplomacy_show_talk(int64_t with)
{
    window_online_talk_choose(with);
    show(TAB_TALK);
}
