#include "battle.h"

#include "city/view.h"
#include "core/hotkey_config.h"
#include "core/string.h"
#include "core/time.h"
#include "game/orientation.h"
#include "graphics/screen.h"
#include "graphics/window.h"
#include "input/keys.h"
#include "input/scroll.h"
#include "map/grid.h"
#include "online/city_command.h"
#include "online/client/battle_info.h"
#include "online/client/battle_orders.h"
#include "online/client/empire.h"
#include "online/client/notices.h"
#include "online/client/session.h"
#include "online/client/text.h"
#include "online/command.h"
#include "online/war.h"
#include "sound/effect.h"
#include "sound/speech.h"
#include "window/online/hud.h"
#include "window/online/menu.h"
#include "window/online/ui.h"
#include "window/online/war_view.h"
#include "window/popup_dialog.h"

#include <string.h>

#define STATUS_WIDTH 600
#define STATUS_LABEL_WIDTH 150
#define STATUS_VALUE_WIDTH 190
#define BUTTON_HEIGHT WAR_BUTTON_HEIGHT
#define MAX_PARAGRAPHS 2
/** For the answer of the soldiers: several legions that are sent together answer once */
#define MILLIS_BETWEEN_ANSWERS 600

/** Something that the chosen legions can be told, besides where to go and in which formation */
typedef struct {
    const char *name;
    const uint8_t *(*text)(void);
    /** @return 0 if this legion can do it. The button is on if one of them can */
    const uint8_t *(*why_not)(const online_battle_legion *legion);
    void (*give)(int formation_id, int is_on);
    /** Instead of `give`, for an order with a place: the button waits for a click on the map, as if they were sent there */
    void (*give_place)(const online_order_place *place);
    /** For an order that stays until it is taken back: it is, if all of them have it. Otherwise 0 */
    int (*is_on)(const online_battle_legion *legion);
    const uint8_t *(*tooltip)(void); /**< 0 if the text says it all */
} legion_order;

static struct {
    int chosen_ids[WAR_MAX_LEGIONS]; /**< Formations, the first one that was chosen in front */
    int num_chosen;
    const legion_order *waiting;    /**< For the place where the chosen legions should do it. 0: they are sent there */
    online_battle_legion chosen[WAR_MAX_LEGIONS]; /**< The same legions, as they are now */
    time_millis last_answer;
    ui_list list;
    online_battle_info info;
    online_battle_legion own[WAR_MAX_LEGIONS];
    int num_own;
    online_battle_legion enemies[WAR_MAX_LEGIONS];
    int num_enemies;
    int is_watching;                /**< The governor of the city commands the own legions */
} data;

static const online_battle_legion *find_legion(int formation_id)
{
    for (int i = 0; i < data.num_own; i++) {
        if (data.own[i].formation_id == formation_id && data.own[i].alive > 0) {
            return &data.own[i];
        }
    }
    return 0;
}

static int is_chosen(int formation_id)
{
    for (int i = 0; i < data.num_chosen; i++) {
        if (data.chosen_ids[i] == formation_id) {
            return 1;
        }
    }
    return 0;
}

/** Whoever has no soldiers any more is not chosen either */
static void refresh_chosen(void)
{
    int count = 0;
    for (int i = 0; i < data.num_chosen; i++) {
        const online_battle_legion *legion = find_legion(data.chosen_ids[i]);
        if (legion) {
            data.chosen_ids[count] = legion->formation_id;
            data.chosen[count++] = *legion;
        }
    }
    data.num_chosen = count;
    data.waiting = count ? data.waiting : 0;
}

static void refresh(void)
{
    if (!online_battle_info_get(&data.info)) {
        memset(&data.info, 0, sizeof(data.info));
        data.info.my_faction = online_battle_info_my_faction();
    }
    data.is_watching = online_battle_info_is_watching();
    int my_faction = data.info.my_faction;
    int enemy_faction = my_faction == SIM_FACTION_ATTACKER ? SIM_FACTION_CITY : SIM_FACTION_ATTACKER;
    data.num_own = online_battle_info_legions(my_faction, data.own, WAR_MAX_LEGIONS);
    data.num_enemies = online_battle_info_legions(enemy_faction, data.enemies, WAR_MAX_LEGIONS);
    refresh_chosen();
}

static int is_attacker(void)
{
    return data.info.my_faction == SIM_FACTION_ATTACKER;
}

/** @return 1 if there is somebody left who can still be told to leave */
static int has_legions_to_retreat(void)
{
    for (int i = 0; i < data.num_own; i++) {
        if (data.own[i].alive > 0 && !data.own[i].is_retreating) {
            return 1;
        }
    }
    return 0;
}

static int can_give_orders(void)
{
    return !data.info.has_ended && !data.is_watching && !online_session_is_reconnecting();
}

/** @return 0 if there is somebody left who can be told to leave */
static const uint8_t *why_no_retreat(void)
{
    if (!can_give_orders()) {
        return translation_for(data.info.has_ended ? TR_ONLINE_BATTLE_IS_OVER : TR_ONLINE_RECONNECTING);
    }
    if (has_legions_to_retreat()) {
        return 0;
    }
    int soldiers = 0;
    for (int i = 0; i < data.num_own; i++) {
        soldiers += data.own[i].alive;
    }
    return translation_for(soldiers ? TR_ONLINE_LEGIONS_ON_THEIR_WAY : TR_ONLINE_LEGION_EMPTY);
}

/* ---- Orders ---- */

static void go_to_legion(const online_battle_legion *legion)
{
    city_view_go_to_grid_offset(map_grid_offset(legion->x, legion->y));
}

static void add_legion(int formation_id)
{
    const online_battle_legion *legion = find_legion(formation_id);
    if (legion && !is_chosen(formation_id)) {
        data.chosen_ids[data.num_chosen] = formation_id;
        data.chosen[data.num_chosen++] = *legion;
        data.waiting = 0;
        war_view_place_cursor(legion->x, legion->y);
    }
}

static void add_or_take_out(int formation_id)
{
    if (is_chosen(formation_id)) {
        for (int i = 0; i < data.num_chosen; i++) {
            if (data.chosen_ids[i] == formation_id) {
                data.chosen_ids[i] = 0;
            }
        }
        refresh_chosen();
    } else {
        add_legion(formation_id);
    }
}

static void choose_only(int formation_id)
{
    data.num_chosen = 0;
    add_legion(formation_id);
}

static void choose_all(void)
{
    data.num_chosen = 0;
    for (int i = 0; i < data.num_own; i++) {
        add_legion(data.own[i].formation_id);
    }
}

static int is_adding(void)
{
    return (hotkey_get_modifiers() & KEY_MOD_SHIFT) != 0;
}

static void choose_in_box(const war_box *box)
{
    int is_first = !is_adding();
    for (int i = 0; i < data.num_own; i++) {
        if (data.own[i].alive > 0 && war_view_is_in_box(&data.own[i], box)) {
            if (is_first) {
                data.num_chosen = 0; // an empty box changes nothing
                is_first = 0;
            }
            add_legion(data.own[i].formation_id);
        }
    }
}

static const uint8_t *problem_text(online_order_problem problem)
{
    static const translation_key texts[ONLINE_ORDER_PROBLEM_MAX] = {
        [ONLINE_ORDER_NOBODY] = TR_ONLINE_LEGION_EMPTY,
        [ONLINE_ORDER_BROKEN] = TR_ONLINE_LEGION_WILL_RALLY,
        [ONLINE_ORDER_BROKEN_FOR_GOOD] = TR_ONLINE_LEGION_WILL_NOT_RALLY,
        [ONLINE_ORDER_LEAVING] = TR_ONLINE_LEGIONS_ON_THEIR_WAY,
        [ONLINE_ORDER_CURSED] = TR_ONLINE_LEGION_CURSED,
        [ONLINE_ORDER_NO_WAY] = TR_ONLINE_ORDER_NO_WAY,
        [ONLINE_ORDER_NOT_ITS_FORMATION] = TR_ONLINE_ORDER_NOT_ITS_FORMATION,
        [ONLINE_ORDER_OVER] = TR_ONLINE_BATTLE_IS_OVER,
        [ONLINE_ORDER_WATCHING] = TR_ONLINE_HELP_WATCHER,
        [ONLINE_ORDER_NOT_CONNECTED] = TR_ONLINE_RECONNECTING,
        [ONLINE_ORDER_LOST] = TR_ONLINE_ORDER_LOST,
        [ONLINE_ORDER_GIVEN_UP] = TR_ONLINE_ORDER_GIVEN_UP,
        [ONLINE_ORDER_TOO_SOON] = TR_ONLINE_ORDER_TOO_SOON
    };
    return translation_for(texts[problem]);
}

/** @return 0 if the legion obeys */
static const uint8_t *why_no_orders(const online_battle_legion *legion)
{
    online_order_problem problem = online_battle_orders_problem(legion->formation_id);
    return problem == ONLINE_ORDER_OK ? 0 : problem_text(problem);
}

/** @param count Of the legions that do not do it */
static void explain(int formation_id, online_order_problem problem, int count)
{
    const online_battle_legion *legion = find_legion(formation_id);
    const uint8_t *why = problem_text(problem);
    if (count > 1) {
        why = online_text(TR_ONLINE_ORDER_NOT_FOR_SOME, online_text_number(count), why, 0);
    } else if (legion && data.num_own > 1 && problem != ONLINE_ORDER_NOT_CONNECTED && problem != ONLINE_ORDER_OVER &&
        problem != ONLINE_ORDER_WATCHING) {
        why = online_text(TR_ONLINE_ORDER_NOT_FOR, online_text_legion(legion->name_group, legion->name_id), why, 0);
    }
    online_notices_add_refusal(why);
}

/**
 * What the game knows that will not be done is told now, and nothing is sent. The rest is only on its way: the soldiers
 * answer when the city has taken it, see handle_news()
 */
static void order_move(int x, int y)
{
    void (*give)(const online_order_place *place) = data.waiting ? data.waiting->give_place : online_battle_orders_move;
    online_order_place places[WAR_MAX_LEGIONS];
    int num_refused = 0;
    const online_order_place *refused = 0;
    if (!data.num_chosen) {
        return;
    }
    for (int i = 0; i < data.num_chosen; i++) {
        places[i].formation_id = data.chosen_ids[i];
    }
    online_battle_orders_find_places(x, y, places, data.num_chosen);
    for (int i = 0; i < data.num_chosen; i++) {
        if (places[i].problem != ONLINE_ORDER_OK) {
            num_refused++;
            refused = refused ? refused : &places[i];
        } else {
            give(&places[i]);
        }
    }
    if (num_refused == data.num_chosen) {
        // an order that waits for a place goes on waiting for another one
        war_view_mark_refusal(x, y);
        sound_effect_play(SOUND_EFFECT_SIDEBAR);
    } else {
        data.waiting = 0;
        sound_effect_play(SOUND_EFFECT_ICON);
    }
    if (refused) {
        explain(refused->formation_id, refused->problem, num_refused);
    } else {
        online_notices_forget_refusal();
    }
}

static void answer(void)
{
    time_millis now = time_get_millis();
    if (now - data.last_answer > MILLIS_BETWEEN_ANSWERS) {
        data.last_answer = now;
        sound_speech_play_file("wavs/cohort5.wav");
    }
}

/** What came of the orders since the last frame */
static void handle_news(void)
{
    online_order_news news;
    while (online_battle_orders_next_news(&news)) {
        if (news.state == ONLINE_ORDER_ACCEPTED) {
            answer();
        } else if (news.state == ONLINE_ORDER_NONE) {
            explain(news.formation_id, news.problem, 1);
            if (news.x || news.y) {
                war_view_mark_refusal(news.x, news.y);
            }
            sound_effect_play(SOUND_EFFECT_SIDEBAR);
        }
    }
}

static void on_retreat_all_confirmed(int is_accepted, int is_checked)
{
    if (!is_accepted || !can_give_orders()) {
        return;
    }
    if (is_attacker()) {
        command_send(SIM_CMD_BATTLE_RETREAT_ALL, 0, 0);
    } else {
        city_command_legion_return_home_all();
    }
}

/* ---- What is seen ---- */

/** The four of them, one after the other, with the one of now in front */
static void layout_stages(int x, int y, int width)
{
    static const translation_key names[] = {
        TR_ONLINE_STAGE_APPROACH, TR_ONLINE_STAGE_BREACH, TR_ONLINE_STAGE_STREETS, TR_ONLINE_STAGE_HEART
    };
    const int count = sizeof(names) / sizeof(names[0]);
    int stage_width = (width - (count - 1) * 4) / count;
    for (int i = 0; i < count; i++) {
        int left = x + i * (stage_width + 4);
        int is_now = data.info.is_fighting && i == data.info.stage;
        ui_fill(left, y, stage_width, 18, is_now ? 0xff7a3018 : 0xff2c2114);
        ui_frame(left, y, stage_width, 18, is_now ? COLOR_FONT_YELLOW : 0xff5a4a38);
        ui_text_centered(translation_for(names[i]), left + 4, y + 4, stage_width - 8,
            is_now ? FONT_NORMAL_WHITE : FONT_NORMAL_PLAIN, is_now ? 0 : 0xff9a8f80);
    }
}

/** What this player has to do now, in one line */
static void layout_advice(int x, int y, int width)
{
    static const translation_key advices[][2] = {
        { TR_ONLINE_DEFEND_APPROACH, TR_ONLINE_ATTACK_APPROACH },
        { TR_ONLINE_DEFEND_BREACH, TR_ONLINE_ATTACK_BREACH },
        { TR_ONLINE_DEFEND_STREETS, TR_ONLINE_ATTACK_STREETS },
        { TR_ONLINE_DEFEND_HEART, TR_ONLINE_ATTACK_HEART }
    };
    if (data.info.has_ended) {
        ui_text_fit(translation_for(TR_ONLINE_BATTLE_IS_OVER), x, y, width, FONT_NORMAL_PLAIN, UI_COLOR_DIM);
        return;
    }
    if (!data.info.is_fighting) {
        return;
    }
    int is_watching = online_battle_info_is_watching();
    if (data.info.is_garrison_broken) {
        ui_text_fit(online_text(is_watching ? TR_ONLINE_HELP_WATCH_BROKEN :
            is_attacker() ? TR_ONLINE_ATTACK_GARRISON_BROKEN : TR_ONLINE_DEFEND_GARRISON_BROKEN,
            online_text_duration(data.info.garrison_millis_left), 0, 0), x, y, width, FONT_NORMAL_PLAIN,
            is_attacker() ? UI_COLOR_DIM : UI_COLOR_ALERT);
        return;
    }
    if (data.info.truce_millis_left) {
        ui_text_fit(online_text(is_watching ? TR_ONLINE_HELP_WATCH_TRUCE :
            is_attacker() ? TR_ONLINE_ATTACK_TRUCE : TR_ONLINE_DEFEND_TRUCE,
            online_text_duration(data.info.truce_millis_left), 0, 0), x, y, width, FONT_NORMAL_PLAIN, UI_COLOR_DIM);
        return;
    }
    int is_urgent = !is_attacker() && data.info.stage == WAR_STAGE_HEART;
    ui_text_fit(translation_for(is_watching ? TR_ONLINE_HELP_WATCH_FIGHT :
        advices[data.info.stage][is_attacker()]), x, y, width, FONT_NORMAL_PLAIN,
        is_urgent ? UI_COLOR_ALERT : UI_COLOR_DIM);
}

static void layout_status(void)
{
    int view_x, view_y, view_width, view_height;
    city_view_get_viewport(&view_x, &view_y, &view_width, &view_height);
    int width = view_width - 16 < STATUS_WIDTH ? view_width - 16 : STATUS_WIDTH;
    int x = view_x + (view_width - width) / 2;
    int y = view_y + 8;
    ui_glass(x, y, width, WAR_STATUS_HEIGHT);
    ui_glass(x, y, width, WAR_STATUS_HEIGHT);
    const uint8_t *time;
    if (data.info.has_ended) {
        int has_won = is_attacker() == (data.info.attacker_won != 0);
        time = translation_for(has_won ? TR_ONLINE_VICTORY : TR_ONLINE_DEFEAT);
    } else if (!data.info.is_fighting) {
        time = translation_for(TR_ONLINE_BATTLE_NOT_STARTED);
    } else {
        time = online_text(TR_ONLINE_TIME_LEFT, online_text_duration(data.info.millis_left), 0, 0);
    }
    ui_text(time, x + 12, y + 8, FONT_NORMAL_WHITE, 0);
    int num_enemies = 0;
    for (int i = 0; i < data.num_enemies; i++) {
        num_enemies += data.enemies[i].alive;
    }
    ui_text_right(online_text(data.info.is_enemy_human ? TR_ONLINE_ENEMY_IS_PLAYER : TR_ONLINE_ENEMY_IS_COMPUTER,
        online_text_number(num_enemies), 0, 0), x + 160, y + 8, width - 172, FONT_NORMAL_PLAIN, UI_COLOR_DIM);

    layout_stages(x + 12, y + 28, width - 24);
    layout_advice(x + 12, y + 54, width - 24);

    int bar_x = x + 12 + STATUS_LABEL_WIDTH;
    int bar_width = width - 24 - STATUS_LABEL_WIDTH - STATUS_VALUE_WIDTH;
    int value_x = bar_x + bar_width;
    ui_text_fit(translation_for(TR_ONLINE_OBJECTIVE_HELD), x + 12, y + 78, STATUS_LABEL_WIDTH - 8, FONT_NORMAL_WHITE,
        0);
    ui_bar(bar_x, y + 78, bar_width, 12, data.info.capture_percent, 0xffc02a1a);
    ui_text_right(online_text(TR_ONLINE_TIME_OF_TIME, online_text_duration(data.info.capture_millis),
        online_text_duration(data.info.capture_millis_needed), 0), value_x, y + 78, STATUS_VALUE_WIDTH,
        FONT_NORMAL_WHITE, 0);

    ui_text_fit(translation_for(TR_ONLINE_DAMAGE), x + 12, y + 100, STATUS_LABEL_WIDTH - 8, FONT_NORMAL_WHITE, 0);
    int damage = data.info.damage_percent;
    int cap = data.info.damage_cap_percent;
    ui_bar(bar_x, y + 100, bar_width, 12, cap > 0 ? damage * 100 / cap : damage, 0xffd9a520);
    ui_text_right(online_text(TR_ONLINE_PERCENT, online_text_number(damage), 0, 0), value_x, y + 100,
        STATUS_VALUE_WIDTH, FONT_NORMAL_WHITE, 0);
    if (data.info.has_objective) {
        ui_tooltip(x, y + 72, width, 22, translation_for(TR_ONLINE_OBJECTIVE_TOOLTIP));
    }
    if (cap > 0) {
        ui_tooltip(x, y + 96, width, 20, online_text(TR_ONLINE_DAMAGE_CAP, online_text_number(cap),
            online_text_number(data.info.buildings_destroyed), 0));
    }
    int is_objective_clicked = ui_area("objective", x, y, width, WAR_STATUS_HEIGHT) & UI_CLICKED;
    if (is_objective_clicked && data.info.has_objective) {
        city_view_go_to_grid_offset(map_grid_offset(data.info.objective_x, data.info.objective_y));
    }
    ui_block_mouse(x, y, width, WAR_STATUS_HEIGHT);
}

static const uint8_t *retreat_text(void)
{
    if (is_attacker()) {
        return translation_for(TR_ONLINE_RETREAT_LEGION);
    }
    for (int i = 0; i < data.num_chosen; i++) {
        if (!data.chosen[i].ally_city) {
            return translation_for(data.num_chosen == 1 ? TR_ONLINE_RETURN_TO_FORT : TR_ONLINE_RETURN_TO_FORTS);
        }
    }
    return translation_for(TR_ONLINE_HELP_BACK_TO_CAMP);
}

static const uint8_t *leave_fight_text(void)
{
    return translation_for(data.waiting ? TR_ONLINE_LEAVE_FIGHT_WHERE : TR_ONLINE_LEAVE_FIGHT);
}

static const uint8_t *why_no_leaving(const online_battle_legion *legion)
{
    const uint8_t *why = why_no_orders(legion);
    if (why) {
        return why;
    }
    war_withdrawal withdrawal;
    war_get_withdrawal(legion->formation_id, &withdrawal);
    switch (withdrawal.state) {
        case WAR_WITHDRAWAL_READY:
            return 0;
        case WAR_WITHDRAWAL_TOO_SOON:
            return online_text(TR_ONLINE_LEAVE_FIGHT_AGAIN,
                online_text_duration((int64_t) withdrawal.ticks_left * MILLIS_PER_TICK), 0, 0);
        case WAR_WITHDRAWAL_GOES_ON:
            return translation_for(TR_ONLINE_LEAVING_FIGHT);
        default:
            return translation_for(TR_ONLINE_NOT_IN_FIGHT);
    }
}

static const uint8_t *leave_fight_tooltip(void)
{
    return translation_for(TR_ONLINE_LEAVE_FIGHT_TOOLTIP);
}

static const uint8_t *hold_place_text(void)
{
    return translation_for(TR_ONLINE_HOLD_PLACE);
}

static const uint8_t *why_no_place(const online_battle_legion *legion)
{
    const uint8_t *why = why_no_orders(legion);
    return why || legion->layout != FORMATION_MOP_UP ? why : translation_for(TR_ONLINE_HOLD_PLACE_NOT_MOP_UP);
}

static int does_hold_place(const online_battle_legion *legion)
{
    return legion->holds_place;
}

static const uint8_t *hold_place_tooltip(void)
{
    war_stance_info info;
    war_get_stance(data.chosen_ids[0], &info);
    return online_text(TR_ONLINE_HOLD_PLACE_TOOLTIP, online_text_number(100 - info.damage_in_line),
        online_text_number(info.damage_behind_line - 100), 0);
}

static void retreat(int formation_id, int is_on)
{
    online_battle_orders_return(formation_id);
}

/**
 * One button for each, from top to bottom: a new order is one more line here, with what it says, when it is off and what
 * it sends. The list of legions leaves the room
 */
static const legion_order ORDERS[] = {
    { .name = "hold place", .text = hold_place_text, .why_not = why_no_place, .give = online_battle_orders_hold_place,
        .is_on = does_hold_place, .tooltip = hold_place_tooltip },
    { .name = "leave fight", .text = leave_fight_text, .why_not = why_no_leaving,
        .give_place = online_battle_orders_leave_fight, .tooltip = leave_fight_tooltip },
    { .name = "retreat legion", .text = retreat_text, .why_not = why_no_orders, .give = retreat }
};
#define NUM_ORDERS ((int) (sizeof(ORDERS) / sizeof(ORDERS[0])))
#define ORDER_ROW_HEIGHT (BUTTON_HEIGHT + 4)
#define ORDERS_HEIGHT (WAR_FORMATIONS_HEIGHT + 4 + NUM_ORDERS * ORDER_ROW_HEIGHT + 9)

/** @return 0 if one of the chosen legions can do it, or why the first one can not */
static const uint8_t *why_nobody_can(const uint8_t *(*get_reason)(const online_battle_legion *legion))
{
    const uint8_t *why_not = 0;
    for (int i = 0; i < data.num_chosen; i++) {
        const uint8_t *why = get_reason(&data.chosen[i]);
        if (!why) {
            return 0;
        }
        why_not = why_not ? why_not : why;
    }
    return why_not;
}

static int have_all(int (*is_on)(const online_battle_legion *legion))
{
    for (int i = 0; i < data.num_chosen; i++) {
        if (!is_on(&data.chosen[i])) {
            return 0;
        }
    }
    return 1;
}

static void change_formation(int layout)
{
    for (int i = 0; i < data.num_chosen; i++) {
        int id = data.chosen_ids[i];
        if (online_battle_info_can_use_layout(id, layout) && online_battle_orders_problem(id) == ONLINE_ORDER_OK) {
            online_battle_orders_change_layout(id, layout);
        }
    }
}

/** What to do, before a legion is chosen. @return how many texts */
static int get_help(war_paragraph texts[MAX_PARAGRAPHS])
{
    texts[0] = (war_paragraph) { translation_for(TR_ONLINE_SELECT_LEGION), FONT_NORMAL_WHITE, 0 };
    if (data.num_own < 2) {
        return 1;
    }
    const hotkey_mapping *all = hotkey_for_action(HOTKEY_EDITOR_TOGGLE_BATTLE_INFO, 0);
    texts[1] = (war_paragraph) { online_text(TR_ONLINE_SELECT_SEVERAL,
        all ? key_combination_display_name(all->key, all->modifiers) : string_from_ascii("-"), 0, 0),
        FONT_NORMAL_PLAIN, UI_COLOR_DIM };
    return 2;
}

/** What is said instead of the orders. @return how many texts, 0 if there are orders to give */
static int get_texts(war_paragraph texts[MAX_PARAGRAPHS])
{
    if (data.is_watching) {
        texts[0] = (war_paragraph) { translation_for(TR_ONLINE_HELP_WATCHER), FONT_NORMAL_WHITE, 0 };
        return 1;
    }
    if (!data.num_chosen) {
        return get_help(texts);
    }
    // what can not be done is told only if nobody of them can
    for (int i = 0; i < data.num_chosen; i++) {
        if (!data.chosen[i].is_broken) {
            return 0;
        }
    }
    texts[0] = (war_paragraph) { why_nobody_can(why_no_orders), FONT_NORMAL_WHITE, 0 };
    return texts[0].text && can_give_orders();
}

/**
 * What is below the list: the orders, or a text that can need more room than they do, in some languages. The list gets the
 * rest. It keeps the room of the help while there are orders: if rows moved when a legion is chosen, a second click would go
 * to another one
 */
static int get_orders_height(int width)
{
    war_paragraph texts[MAX_PARAGRAPHS];
    int height = data.is_watching ? 0 : war_view_paragraphs_height(texts, get_help(texts), width);
    int height_now = war_view_paragraphs_height(texts, get_texts(texts), width);
    height = height_now > height ? height_now : height;
    return height > ORDERS_HEIGHT ? height : ORDERS_HEIGHT;
}

/** @param bottom The orders end there, and texts begin at `y` */
static void layout_orders(int x, int y, int bottom, int width)
{
    war_paragraph texts[MAX_PARAGRAPHS];
    int num_texts = get_texts(texts);
    if (num_texts) {
        war_view_layout_paragraphs(texts, num_texts, x, y, width);
        return;
    }
    y = bottom - ORDERS_HEIGHT;
    int layout = war_view_layout_formations(data.chosen, data.num_chosen, x, y, width, why_nobody_can(why_no_orders));
    if (layout >= 0) {
        change_formation(layout);
    }
    y += WAR_FORMATIONS_HEIGHT + 4;
    for (int i = 0; i < NUM_ORDERS; i++) {
        const legion_order *order = &ORDERS[i];
        // while it waits it can always be taken back, also if the fight ends in the meantime
        int is_waiting = data.waiting == order;
        int is_on = order->is_on && have_all(order->is_on);
        const uint8_t *why_not = is_waiting ? 0 : why_nobody_can(order->why_not);
        int is_pressed = ui_button_unless(order->name, x, y, width, BUTTON_HEIGHT, order->text(),
            UI_FILLED | (is_waiting || is_on ? UI_SELECTED : 0), why_not);
        if (order->tooltip && !why_not) {
            ui_tooltip(x, y, width, BUTTON_HEIGHT, order->tooltip());
        }
        if (is_pressed && order->give_place) {
            data.waiting = is_waiting ? 0 : order;
        } else if (is_pressed) {
            for (int n = 0; n < data.num_chosen; n++) {
                if (!order->why_not(&data.chosen[n])) {
                    order->give(data.chosen_ids[n], !is_on);
                }
            }
        }
        y += ORDER_ROW_HEIGHT;
    }
}

/**
 * With the mouse or with the keyboard: a legion that is there is chosen, and otherwise the chosen ones go there. Whoever is
 * asked for a place gives one, also behind another legion of his
 */
static void act_on_tile(const map_tile *tile)
{
    int clicked = data.waiting ? 0 : online_battle_info_own_legion_at(tile->grid_offset);
    if (clicked && is_adding()) {
        add_or_take_out(clicked);
    } else if (clicked) {
        choose_only(clicked);
    } else {
        order_move(tile->x, tile->y);
    }
}

static void layout_field(void)
{
    map_point home = { map_grid_width() / 2, map_grid_height() / 2 };
    const online_battle_legion *legion = data.num_chosen ? &data.chosen[0] : 0;
    for (int i = 0; i < data.num_own && !legion; i++) {
        legion = data.own[i].alive > 0 ? &data.own[i] : 0;
    }
    if (legion) {
        home.x = legion->x;
        home.y = legion->y;
    }
    map_point objective = { data.info.objective_x, data.info.objective_y };
    map_tile tile;
    if (war_view_layout_field(&home, data.info.has_objective ? &objective : &home,
        translation_for(TR_ONLINE_FIELD_KEYS), &tile)) {
        act_on_tile(&tile);
    }
}

static void layout_panel(void)
{
    int x = war_view_panel_x() + 8;
    int width = WAR_PANEL_WIDTH - 16;
    int bottom = war_view_panel_bottom();
    int list_y = WAR_PANEL_CONTENT_Y + 2;
    int orders_y = bottom - get_orders_height(width);
    int list_height = orders_y - 6 - list_y;
    int visible = ui_list_visible_rows(list_height, WAR_LEGION_ROW_HEIGHT);
    int first = ui_list_begin(&data.list, x, list_y, width + 4, visible * WAR_LEGION_ROW_HEIGHT, WAR_LEGION_ROW_HEIGHT,
        data.num_own);
    int row_width = data.num_own > visible ? width - 28 : width;
    for (int i = first; i < data.num_own && i < first + visible; i++) {
        const online_battle_legion *legion = &data.own[i];
        int was_chosen = is_chosen(legion->formation_id);
        int clicked = war_view_layout_legion_row(legion, x, list_y + (i - first) * WAR_LEGION_ROW_HEIGHT, row_width,
            (was_chosen ? WAR_ROW_SELECTED : 0) | (data.num_own > 1 && !data.is_watching ? WAR_ROW_HAS_BOX : 0));
        if (!clicked || legion->alive <= 0) {
            continue;
        }
        if (clicked == WAR_ROW_BOX_CLICKED || is_adding()) {
            add_or_take_out(legion->formation_id);
        } else {
            if (was_chosen && data.num_chosen == 1) {
                go_to_legion(legion);
            }
            choose_only(legion->formation_id);
        }
    }
    if (data.info.has_ended || data.is_watching) {
        if (!data.info.has_ended) {
            layout_orders(x, orders_y, bottom, width);
        }
        if (ui_button("leave battle", x, bottom, width, BUTTON_HEIGHT, translation_for(TR_ONLINE_LEAVE_BATTLE),
            UI_FILLED)) {
            online_session_leave();
        }
        ui_block_mouse(war_view_panel_x(), WAR_PANEL_CONTENT_Y - 4, WAR_PANEL_WIDTH, screen_height());
        return;
    }
    layout_field();
    layout_orders(x, orders_y, bottom, width);
    if (ui_button_unless("retreat all", x, bottom, width, BUTTON_HEIGHT,
        translation_for(is_attacker() ? TR_ONLINE_RETREAT_ALL : TR_ONLINE_ALL_TO_FORTS), UI_FILLED | UI_IMPORTANT,
        why_no_retreat())) {
        window_popup_dialog_show_confirmation(translation_for(is_attacker() ? TR_ONLINE_RETREAT_ALL_QUESTION :
            TR_ONLINE_ALL_TO_FORTS_QUESTION), translation_for(is_attacker() ? TR_ONLINE_RETREAT_ALL_TEXT :
            TR_ONLINE_ALL_TO_FORTS_TEXT), 0, on_retreat_all_confirmed);
        return;
    }
    ui_block_mouse(war_view_panel_x(), WAR_PANEL_CONTENT_Y - 4, WAR_PANEL_WIDTH, screen_height());
}

static void draw_over_map(void)
{
    if (data.info.has_objective) {
        war_view_draw_area(data.info.objective_x, data.info.objective_y, data.info.objective_radius, COLOR_FONT_YELLOW);
    }
    if (data.info.breach_x) {
        war_view_draw_label_below(data.info.breach_x, data.info.breach_y, translation_for(TR_ONLINE_BREACH), 0xffc02a1a);
    }
    if (!data.info.has_ended) {
        for (int i = 0; i < data.num_enemies; i++) {
            war_view_draw_facing(&data.enemies[i], 1, 0);
        }
        for (int i = 0; i < data.num_own; i++) {
            online_battle_order order;
            war_view_draw_facing(&data.own[i], 0, is_chosen(data.own[i].formation_id));
            if (online_battle_orders_get(data.own[i].formation_id, &order)) {
                war_view_draw_order(&data.own[i], &order);
            }
        }
    }
    war_view_draw_order_mark();
    for (int i = 0; i < data.num_enemies; i++) {
        war_view_draw_banner(&data.enemies[i], 1, 0);
    }
    for (int i = 0; i < data.num_own; i++) {
        war_view_draw_banner(&data.own[i], 0, is_chosen(data.own[i].formation_id));
    }
    war_view_draw_box();
}

static void layout(void)
{
    if (ui_is_drawing()) {
        draw_over_map();
    }
    layout_status();
    war_view_layout_chosen(data.chosen, data.num_chosen);
    const uint8_t *city = translation_for(TR_ONLINE_UNKNOWN_CITY);
    cn_battle battle;
    if (online_empire_find_battle(online_session_place_id(), &battle)) {
        city = online_empire_city_name(battle.city);
    }
    war_view_layout_frame(online_text(TR_ONLINE_SIEGE_OF, city, 0, 0),
        translation_for(data.is_watching ? TR_ONLINE_HELP_WATCHING :
            is_attacker() ? TR_ONLINE_INVADING_COMMANDER : TR_ONLINE_DEFENDING_COMMANDER));
    if (window_is(WINDOW_ONLINE_BATTLE) || ui_is_drawing()) {
        layout_panel();
    }
}

static void draw_background(void)
{
    refresh();
    war_view_draw_city();
    ui_draw(layout);
    window_online_hud_draw();
}

static void draw_foreground(void)
{
    window_request_refresh();
}

static void cycle_legion(void)
{
    int start = 0;
    for (int i = 0; i < data.num_own; i++) {
        if (data.num_chosen && data.own[i].formation_id == data.chosen_ids[0]) {
            start = i + 1;
        }
    }
    for (int i = 0; i < data.num_own; i++) {
        const online_battle_legion *legion = &data.own[(start + i) % data.num_own];
        if (legion->alive > 0) {
            choose_only(legion->formation_id);
            go_to_legion(legion);
            return;
        }
    }
}

static void handle_hotkeys(const hotkeys *h)
{
    if (h->cycle_legion) {
        cycle_legion();
    }
    if (h->toggle_editor_battle_info) {
        choose_all(); // Ctrl+A. The map editor uses it for something else, and is never open here
    }
    if (h->rotate_map_left) {
        game_orientation_rotate_left();
    }
    if (h->rotate_map_right) {
        game_orientation_rotate_right();
    }
    if (h->rotate_map_north) {
        game_orientation_rotate_north();
    }
}

static void handle_input(const mouse *m, const hotkeys *h)
{
    refresh();
    handle_news();
    if (window_online_hud_handle_input(m, h)) {
        return;
    }
    ui_handle_input(layout, m, h);
    if (!window_is(WINDOW_ONLINE_BATTLE)) {
        return;
    }
    handle_hotkeys(h);
    map_tile tile;
    int is_right_clicked;
    war_box box;
    if (war_view_handle_map_input(m, h, &tile, &is_right_clicked, &box)) {
        act_on_tile(&tile);
    }
    if (box.width) {
        choose_in_box(&box);
    }
    if (is_right_clicked && data.waiting) {
        data.waiting = 0;
    } else if (is_right_clicked) {
        data.num_chosen = 0;
    }
    if (h->close_pressed) {
        if (data.waiting) {
            data.waiting = 0;
        } else if (data.num_chosen) {
            data.num_chosen = 0;
        } else {
            window_online_menu_show();
        }
    }
}

void window_online_battle_show(void)
{
    scroll_stop();
    war_view_open();
    refresh();
    window_type window = {
        WINDOW_ONLINE_BATTLE,
        draw_background,
        draw_foreground,
        handle_input,
        ui_get_tooltip
    };
    window_show(&window);
}

#ifdef ONLINE_UI_SCRIPT
int window_online_battle_num_chosen(void)
{
    return data.num_chosen;
}

int window_online_battle_asks_for_place(void)
{
    return data.waiting != 0;
}
#endif
