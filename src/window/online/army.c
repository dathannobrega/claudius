#include "army.h"

#include "game/resource.h"
#include "graphics/window.h"
#include "input/input.h"
#include "online/client/empire.h"
#include "online/client/net.h"
#include "online/client/notices.h"
#include "online/client/session.h"
#include "online/client/text.h"
#include "window/online/ui.h"

#include <string.h>

#define WIDTH_BLOCKS 38
#define HEIGHT_BLOCKS 30
#define MARGIN 24
#define TEXT_WIDTH (WIDTH_BLOCKS * 16 - 2 * MARGIN)
#define LIST_BLOCKS 11
#define ROW_HEIGHT 40
/* The server takes no more in one march */
#define MAX_MARCHING 6

static struct {
    int64_t from;
    int64_t to;
    int mission;                             /**< cn_mission */
    int demand;                              /**< Resource, 0 = only the loot */
    int formations[MAX_MARCHING];            /**< The chosen ones */
    int num_formations;
    ui_list list;
    int is_sent;                       /**< From this window, and not from one that was closed since */
    int refusal;                       /**< cn_reply_code: why the army did not leave, until something else is chosen */
} data;

static int find_chosen(int formation_id)
{
    for (int i = 0; i < data.num_formations; i++) {
        if (data.formations[i] == formation_id) {
            return i;
        }
    }
    return -1;
}

static void toggle_legion(int formation_id)
{
    data.refusal = CN_REPLY_OK;
    int index = find_chosen(formation_id);
    if (index >= 0) {
        data.num_formations--;
        memmove(&data.formations[index], &data.formations[index + 1],
            (data.num_formations - index) * sizeof(data.formations[0]));
    } else if (data.num_formations < MAX_MARCHING) {
        data.formations[data.num_formations++] = formation_id;
    }
}

static int can_march(const online_legion *legion)
{
    return legion->sim.in_city && legion->sim.alive > 0;
}

/** Those that left or died since they were chosen can not march */
static void drop_missing_legions(const online_legion *legions, int count)
{
    for (int i = data.num_formations - 1; i >= 0; i--) {
        int is_present = 0;
        for (int j = 0; j < count; j++) {
            is_present |= legions[j].sim.formation_id == data.formations[i] && can_march(&legions[j]);
        }
        if (!is_present) {
            toggle_legion(data.formations[i]);
        }
    }
}

static void on_sent(int reply_code, int64_t id)
{
    if (reply_code == CN_REPLY_OK) {
        translation_key key = data.mission == CN_MISSION_SIEGE ? TR_ONLINE_ARMY_SENT :
            data.mission == CN_MISSION_REINFORCE ? TR_ONLINE_HELP_SENT : TR_ONLINE_FLEET_SENT;
        online_notices_add(ONLINE_NOTICE_GOOD, online_text(key, online_empire_city_name(data.to), 0, 0));
        if (window_is(WINDOW_ONLINE_ARMY) && data.is_sent) {
            window_go_back();
        }
    } else if (data.is_sent) {
        data.refusal = reply_code; // the notice is behind this window
    }
}

static void send_army(void)
{
    data.refusal = CN_REPLY_OK;
    int32_t formations[MAX_MARCHING];
    for (int i = 0; i < data.num_formations; i++) {
        formations[i] = data.formations[i];
    }
    int request = data.mission == CN_MISSION_SIEGE ?
        cn_send_march(data.from, data.to, formations, data.num_formations, data.demand) :
        data.mission == CN_MISSION_REINFORCE ? cn_reinforce(data.from, data.to, formations, data.num_formations) :
        cn_send_fleet(data.from, data.to, formations, data.num_formations, data.mission);
    data.is_sent = 1;
    online_session_await(request, on_sent);
    ui_button_waits("send it", request);
}

static void layout_legion(const online_legion *legion, int x, int y, int width)
{
    int is_chosen = find_chosen(legion->sim.formation_id) >= 0;
    int is_available = can_march(legion);
    if (is_available && !is_chosen && data.num_formations == MAX_MARCHING) {
        ui_tooltip(x, y, width, ROW_HEIGHT - 2, online_text(TR_ONLINE_MOST_LEGIONS, online_text_number(MAX_MARCHING),
            0, 0));
    }
    int state = ui_area(ui_name("legion", legion->sim.formation_id), x, y, width, ROW_HEIGHT - 2);
    if (is_chosen) {
        ui_fill(x, y, width, ROW_HEIGHT - 2, 0xff5a2a18);
    }
    if (ui_is_drawing() && is_available && (is_chosen || (state & UI_HOVERED))) {
        ui_frame(x, y, width, ROW_HEIGHT - 2, is_chosen ? COLOR_FONT_YELLOW : COLOR_WHITE);
    }
    if ((state & UI_CLICKED) && is_available) {
        toggle_legion(legion->sim.formation_id);
    }
    ui_image_in(legion->image_id, x + 4, y + 3, 32, 32);
    font_t font = is_available ? FONT_NORMAL_WHITE : FONT_NORMAL_PLAIN;
    color_t color = is_available ? 0 : UI_COLOR_DIM;
    ui_text_fit(online_text_legion(legion->name_group, legion->name_id), x + 44, y + 5, width - 200, font, color);
    const uint8_t *place = translation_for(!legion->sim.in_city ? TR_ONLINE_LEGION_AWAY :
        legion->sim.alive > 0 ? TR_ONLINE_LEGION_IN_CITY : TR_ONLINE_LEGION_EMPTY);
    ui_text_fit(place, x + 44, y + 21, width - 200, FONT_NORMAL_PLAIN, UI_COLOR_DIM);
    ui_text_right(online_text(TR_ONLINE_SOLDIERS_OF, online_text_number(legion->sim.alive),
        online_text_number(legion->sim.max), 0), x + width - 150, y + 5, 142, font, color);
    ui_text_right(online_text(TR_ONLINE_MORALE, online_text_number(legion->sim.morale), 0, 0), x + width - 150, y + 21,
        142, FONT_NORMAL_PLAIN, UI_COLOR_DIM);
}

static void layout_legions(const online_legion *legions, int count, int x, int y)
{
    int height = LIST_BLOCKS * 16;
    ui_inner_panel(x, y, TEXT_WIDTH / 16, LIST_BLOCKS);
    if (count <= 0) {
        ui_text_lines(translation_for(count < 0 ? TR_ONLINE_LEGIONS_UNKNOWN : TR_ONLINE_NO_LEGIONS), x + 14, y + 16,
            TEXT_WIDTH - 28, FONT_NORMAL_WHITE, 0);
        return;
    }
    int list_height = height - 12;
    int first = ui_list_begin(&data.list, x + 6, y + 6, TEXT_WIDTH - 12, list_height, ROW_HEIGHT, count);
    int visible = ui_list_visible_rows(list_height, ROW_HEIGHT);
    int width = TEXT_WIDTH - 12 - (count > visible ? 40 : 0);
    // first those that can march
    int index = 0;
    for (int is_ready = 1; is_ready >= 0; is_ready--) {
        for (int i = 0; i < count; i++) {
            if (can_march(&legions[i]) != is_ready) {
                continue;
            }
            if (index >= first && index < first + visible) {
                ui_row(legions[i].sim.formation_id);
                layout_legion(&legions[i], x + 6, y + 7 + (index - first) * ROW_HEIGHT, width);
            }
            index++;
        }
    }
    ui_row(0);
}

/** Legions of allies in the city that will be attacked */
static int layout_allies(const online_city *city, int x, int y)
{
    if (!city || !city->net.allied_legions) {
        return y;
    }
    return y + 4 + ui_text_lines(online_text(TR_ONLINE_HELP_AGAINST, online_text_number(city->net.allied_legions),
        online_text_number(city->net.allied_soldiers), 0), x, y, TEXT_WIDTH, FONT_NORMAL_RED, 0);
}

static int is_own_city_threatened(void)
{
    for (int i = 0; i < cn_march_count(); i++) {
        cn_march march;
        if (cn_march_get(i, &march) && march.to == data.from && !march.mine && march.mission == CN_MISSION_SIEGE &&
            (march.state == CN_MARCH_MARCHING || march.state == CN_MARCH_WAITING)) {
            return 1;
        }
    }
    return 0;
}

static void layout_help(const online_city *city, int x, int y)
{
    y += ui_text_lines(online_text(TR_ONLINE_HELP_EXPLANATION, online_empire_city_name(data.to), 0, 0), x, y,
        TEXT_WIDTH, FONT_NORMAL_BLACK, 0) + 8;
    y += ui_text_lines(translation_for(TR_ONLINE_HELP_ROOM), x, y, TEXT_WIDTH, FONT_NORMAL_BLACK, 0);
    if (city && city->net.allied_legions) {
        y += ui_text_lines(online_text(TR_ONLINE_HELP_ALREADY, online_text_number(city->net.allied_legions), 0, 0), x,
            y, TEXT_WIDTH, FONT_NORMAL_BLACK, 0);
    }
    y += 8;
    if (city && city->battle) {
        y += ui_text_lines(translation_for(TR_ONLINE_HELP_IN_TIME), x, y, TEXT_WIDTH, FONT_NORMAL_BROWN, 0) + 8;
    }
    if (is_own_city_threatened()) {
        ui_text_lines(translation_for(TR_ONLINE_HELP_OWN_DANGER), x, y, TEXT_WIDTH, FONT_NORMAL_RED, 0);
    }
}

static int layout_demand(const online_slot *slot, int x, int y)
{
    ui_text(translation_for(TR_ONLINE_WAR_FOR), x, y, FONT_NORMAL_BLACK, 0);
    y += 18;
    const int width = (TEXT_WIDTH - 8) / 3;
    int column = 0;
    // 0 is the loot alone, the rest is what the land of the other city gives
    for (int resource = RESOURCE_NONE; resource < RESOURCE_MAX; resource++) {
        if (resource != RESOURCE_NONE && (!slot || !online_empire_slot_produces(slot, resource))) {
            continue;
        }
        if (column == 3) {
            column = 0;
            y += 32;
        }
        int left = x + column * (width + 4);
        if (ui_button(ui_name("demand", resource), left, y, width, 29,
            resource ? 0 : translation_for(TR_ONLINE_ONLY_LOOT), data.demand == resource ? UI_SELECTED : 0)) {
            data.demand = resource;
            data.refusal = CN_REPLY_OK;
        }
        if (resource) {
            ui_resource_icon(resource, left + 6, y + 1);
            ui_text_fit(online_text_resource(resource), left + 38, y + 9, width - 44, FONT_NORMAL_BLACK, 0);
        }
        column++;
    }
    y += 36;
    const uint8_t *explanation = data.demand ? online_text(TR_ONLINE_DEMAND_EXPLANATION,
        online_text_resource(data.demand), online_empire_city_name(data.to), 0) :
        online_text(TR_ONLINE_LOOT_EXPLANATION, online_empire_city_name(data.to), 0, 0);
    return y + ui_text_lines(explanation, x, y, TEXT_WIDTH, FONT_NORMAL_BROWN, 0);
}

/** Against a city that the server governs there is nothing to choose */
static void layout_neighbour(const online_city *city, int x, int y)
{
    cn_garrison garrison;
    if (cn_garrison_get(city->net.neighbour, &garrison)) {
        y += ui_text_lines(online_text(garrison.has_walls ? TR_ONLINE_NEIGHBOUR_DEFENDED : TR_ONLINE_NEIGHBOUR_OPEN,
            online_text_number(garrison.soldiers), online_text_number(garrison.towers), 0), x, y, TEXT_WIDTH,
            FONT_NORMAL_BLACK, 0) + 10;
        cn_loot_left left;
        const uint8_t *reward = cn_loot_left_get(city->net.id, &left) ?
            online_text(TR_ONLINE_NEIGHBOUR_REWARD_LEFT, online_text_number(left.loot), online_text_number(left.whole),
                online_text_until(left.whole_at)) :
            online_text(TR_ONLINE_NEIGHBOUR_REWARD, online_text_number(garrison.loot), 0, 0);
        y += ui_text_lines(reward, x, y, TEXT_WIDTH, FONT_NORMAL_BLACK, 0) + 10;
    }
    ui_text_lines(translation_for(TR_ONLINE_NEIGHBOUR_NO_WAR), x, y, TEXT_WIDTH, FONT_NORMAL_BROWN, 0);
}

static void layout_fleet(int x, int y)
{
    translation_key key = data.mission == CN_MISSION_BLOCKADE ? TR_ONLINE_CLOSE_PORT_EXPLANATION :
        TR_ONLINE_ESCORT_EXPLANATION;
    y += ui_text_lines(translation_for(key), x, y, TEXT_WIDTH, FONT_NORMAL_BROWN, 0) + 12;
    // for one legion before any is chosen
    int legions = data.num_formations ? data.num_formations : 1;
    ui_text(online_text(TR_ONLINE_FLEET_COST, online_text_number(legions * cn_fleet_cost(data.mission)), 0, 0), x, y,
        FONT_NORMAL_BLACK, 0);
}

/** Of the player, and with ships if they are needed */
static int can_send(const online_city *city)
{
    int is_by_land = data.mission == CN_MISSION_SIEGE || data.mission == CN_MISSION_REINFORCE;
    return city->net.mine && (is_by_land || online_empire_is_coastal(city));
}

static int num_own_cities(void)
{
    int count = 0;
    for (int i = 0; i < online_empire_city_count(); i++) {
        count += can_send(online_empire_city(i));
    }
    return count;
}

static int fewest_soldiers(void)
{
    const online_city *target = online_empire_find_city(data.to);
    return target && data.mission == CN_MISSION_BLOCKADE ? target->net.blockade_soldiers : CN_MIN_ARMY_SOLDIERS;
}

static void choose_next_city(void)
{
    int count = online_empire_city_count();
    int current = 0;
    for (int i = 0; i < count; i++) {
        if (online_empire_city(i)->net.id == data.from) {
            current = i;
        }
    }
    for (int i = 1; i <= count; i++) {
        const online_city *city = online_empire_city((current + i) % count);
        if (can_send(city)) {
            data.from = city->net.id;
            data.num_formations = 0;
            data.refusal = CN_REPLY_OK;
            return;
        }
    }
}

static void layout(void)
{
    int x, y;
    static const translation_key titles[] = {
        TR_ONLINE_ARMY_AGAINST, TR_ONLINE_CLOSE_PORT_OF, TR_ONLINE_ESCORT_PORT_OF, TR_ONLINE_HELP_FOR
    };
    ui_dialog(WIDTH_BLOCKS, HEIGHT_BLOCKS, online_text(titles[data.mission], online_empire_city_name(data.to), 0, 0),
        &x, &y);
    int bottom = y + HEIGHT_BLOCKS * 16 - 44;
    x += MARGIN;
    y += 52;
    ui_text_fit(online_text(TR_ONLINE_LEGIONS_OF, online_empire_city_name(data.from), 0, 0), x, y + 4, TEXT_WIDTH - 170,
        FONT_NORMAL_BLACK, 0);
    if (num_own_cities() > 1 && ui_button("other city", x + TEXT_WIDTH - 160, y - 4, 160, 24,
        translation_for(TR_ONLINE_OTHER_CITY), 0)) {
        choose_next_city();
    }
    y += 22;
    int count;
    const online_legion *legions = online_empire_legions(data.from, &count);
    drop_missing_legions(legions, count);
    layout_legions(legions, count, x, y);
    y += LIST_BLOCKS * 16 + 10;
    const online_city *target = online_empire_find_city(data.to);
    if (target && target->net.neighbour) {
        layout_neighbour(target, x, y);
    } else if (data.mission == CN_MISSION_SIEGE) {
        y = layout_allies(target, x, y);
        layout_demand(online_empire_slot_of_city(data.to), x, y);
    } else if (data.mission == CN_MISSION_REINFORCE) {
        layout_help(target, x, y);
    } else {
        layout_fleet(x, y);
    }

    int soldiers = 0;
    for (int i = 0; i < count; i++) {
        if (find_chosen(legions[i].sim.formation_id) >= 0) {
            soldiers += legions[i].sim.alive;
        }
    }
    // the server counts them again when they leave, and too few turn back
    int is_too_small = data.num_formations && soldiers < fewest_soldiers();
    const uint8_t *summary = is_too_small ?
        online_text(data.mission == CN_MISSION_BLOCKADE ? TR_ONLINE_FEW_SOLDIERS_PORT : TR_ONLINE_FEW_SOLDIERS,
            online_text_number(soldiers), online_text_number(fewest_soldiers()), 0) :
        data.refusal != CN_REPLY_OK ? online_text_reply(data.refusal) :
        data.mission == CN_MISSION_REINFORCE ? online_text(TR_ONLINE_HELP_CHOSEN,
            online_text_number(data.num_formations), online_text_number(soldiers), 0) :
        online_text(TR_ONLINE_CHOSEN_LEGIONS, online_text_number(data.num_formations),
            online_text_number(MAX_MARCHING), online_text_number(soldiers));
    ui_text_fit(summary, x, bottom - 22, TEXT_WIDTH,
        is_too_small || data.refusal != CN_REPLY_OK ? FONT_NORMAL_RED : FONT_NORMAL_BLACK, 0);

    int width = (TEXT_WIDTH - 16) / 2;
    const uint8_t *why_not = is_too_small ? summary : data.num_formations ? 0 :
        translation_for(count > 0 ? TR_ONLINE_CHOOSE_LEGIONS : count < 0 ? TR_ONLINE_LEGIONS_UNKNOWN :
            TR_ONLINE_NO_LEGIONS);
    if (ui_button_unless("send it", x, bottom, width, 27, translation_for(data.mission == CN_MISSION_SIEGE ?
        TR_ONLINE_SEND_ARMY : data.mission == CN_MISSION_REINFORCE ? TR_ONLINE_HELP_SEND : TR_ONLINE_SEND_FLEET),
        UI_IMPORTANT, why_not)) {
        send_army();
    }
    if (ui_button("cancel", x + width + 16, bottom, width, 27, translation_for(TR_ONLINE_CANCEL), 0)) {
        window_go_back();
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
    if (window_is(WINDOW_ONLINE_ARMY) &&
        (input_go_back_requested(m, h) || !online_empire_find_city(data.to) || !online_empire_find_city(data.from))) {
        window_go_back();
    }
}

static void show(int64_t target_city, int mission)
{
    const online_city *from = 0;
    memset(&data, 0, sizeof(data));
    data.mission = mission;
    if (online_session_is_open() && online_session_place() == ONLINE_PLACE_CITY) {
        from = online_empire_find_city(online_session_place_id());
    }
    if (!from || !can_send(from)) {
        from = mission == CN_MISSION_SIEGE || mission == CN_MISSION_REINFORCE ? online_empire_first_own_city() :
            online_empire_first_own_port();
    }
    if (!from || !online_empire_find_city(target_city)) {
        return;
    }
    data.from = from->net.id;
    data.to = target_city;
    window_type window = {
        WINDOW_ONLINE_ARMY,
        draw_background,
        draw_foreground,
        handle_input,
        ui_get_tooltip
    };
    window_show(&window);
}

void window_online_army_show(int64_t target_city)
{
    show(target_city, CN_MISSION_SIEGE);
}

void window_online_army_show_help(int64_t city)
{
    show(city, CN_MISSION_REINFORCE);
}

void window_online_army_show_fleet(int64_t port, int mission)
{
    if (mission == CN_MISSION_BLOCKADE || mission == CN_MISSION_ESCORT) {
        show(port, mission);
    }
}
