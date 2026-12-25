#include "session.h"

#include "building/building.h"
#include "building/construction.h"
#include "city/view.h"
#include "city/warning.h"
#include "core/log.h"
#include "core/time.h"
#include "game/state.h"
#include "game/undo.h"
#include "graphics/weather.h"
#include "graphics/window.h"
#include "map/grid.h"
#include "map/orientation.h"
#include "map/terrain.h"
#include "online/client/battle_info.h"
#include "online/client/battle_orders.h"
#include "online/client/driver.h"
#include "online/client/empire.h"
#include "online/client/goals.h"
#include "online/client/goods.h"
#include "online/client/net.h"
#include "online/client/notices.h"
#include "online/client/preferences.h"
#include "online/client/society.h"
#include "online/client/text.h"
#include "online/client/works.h"
#include "online/command.h"
#include "online/sim.h"
#include "sound/effect.h"
#include "sound/music.h"
#include "widget/minimap.h"
#include "window/city.h"
#include "window/online/away.h"
#include "window/online/battle.h"
#include "window/online/connect.h"
#include "window/online/empire.h"
#include "window/online/report.h"
#include "window/online/siege.h"
#include "window/online/war_view.h"
#include "window/plain_message_dialog.h"

#include <stdlib.h>
#include <string.h>

#define MAX_AWAITED 32
#define MAX_CAMERAS 8
#define TICKS_PER_LEGION_UPDATE 20
#define TICKS_PER_REDRAW_BEHIND 10
#define MILLIS_TO_EXPLAIN_REFUSAL 1500

typedef struct {
    int request;
    void (*on_reply)(int reply_code, int64_t id);
    const uint8_t *(*explain)(int reply_code);
} awaited_reply;

typedef struct {
    int64_t id;
    online_place place;
    int x;
    int y;
    int scale;
    int orientation;
} saved_camera;

static struct {
    int is_initialized;
    int is_active;
    int was_online;               /**< Since the last online_session_connect() */
    online_place place;
    int64_t place_id;
    int is_open;
    int enter_request;
    uint32_t next_legion_update;
    uint32_t next_redraw_behind;
    awaited_reply awaited[MAX_AWAITED];
    int next_awaited;
    saved_camera cameras[MAX_CAMERAS];
    int next_camera;
    int64_t siege_to_announce;
    int64_t report_to_show;
    int was_idle;                 /**< To be told to a player who comes back */
    int64_t away_from;            /**< City that waits to tell how it was without him */
    time_millis refused_at;       /**< An order that this game has still to refuse, at the same tick as the server */
    uint8_t governor_name[CN_NAME_SIZE];
} data;

static void on_enter_reply(int reply_code, int64_t id);

/* ---- The city that is open ---- */

static saved_camera *find_camera(online_place place, int64_t id)
{
    for (int i = 0; i < MAX_CAMERAS; i++) {
        if (data.cameras[i].id == id && data.cameras[i].place == place) {
            return &data.cameras[i];
        }
    }
    return 0;
}

static void remember_camera(void)
{
    saved_camera *camera = find_camera(data.place, data.place_id);
    if (!camera) {
        camera = &data.cameras[data.next_camera];
        data.next_camera = (data.next_camera + 1) % MAX_CAMERAS;
    }
    camera->id = data.place_id;
    camera->place = data.place;
    city_view_get_camera_in_pixels(&camera->x, &camera->y);
    camera->scale = city_view_get_scale();
    camera->orientation = city_view_orientation();
}

/** @return 1 if this city or battle was already seen from somewhere */
/** The server has no camera: the senate, or else the part of the road to Rome that is closest to the middle of the
 *  map */
static void go_to_first_view(void)
{
    for (building *b = building_first_of_type(BUILDING_SENATE); b; b = b->next_of_type) {
        if (b->state == BUILDING_STATE_IN_USE) {
            city_view_go_to_grid_offset(b->grid_offset);
            return;
        }
    }
    int middle_x = map_grid_width() / 2;
    int middle_y = map_grid_height() / 2;
    int best_offset = map_grid_offset(middle_x, middle_y);
    int best_distance = map_grid_width() + map_grid_height();
    for (int y = 0; y < map_grid_height(); y++) {
        for (int x = 0; x < map_grid_width(); x++) {
            int distance = abs(x - middle_x) + abs(y - middle_y);
            if (distance < best_distance && map_terrain_is(map_grid_offset(x, y), TERRAIN_ROAD)) {
                best_distance = distance;
                best_offset = map_grid_offset(x, y);
            }
        }
    }
    city_view_go_to_grid_offset(best_offset);
}

static int restore_camera(void)
{
    const saved_camera *camera = find_camera(data.place, data.place_id);
    if (!camera) {
        return 0;
    }
    for (int i = 0; i < 4 && city_view_orientation() != camera->orientation; i++) {
        city_view_rotate_right();
        map_orientation_change(1);
    }
    city_view_set_scale(camera->scale);
    city_view_set_camera_from_pixel_position(camera->x, camera->y);
    widget_minimap_invalidate();
    return 1;
}

static void send_command(const sim_input *input)
{
    if (!data.is_open || cn_get_state() != CN_STATE_ONLINE) {
        online_notices_add(ONLINE_NOTICE_BAD, translation_for(TR_ONLINE_NOT_CONNECTED));
        return;
    }
    cn_send_input(input);
}

/** The game is again as it was before entering an online city */
static void close_place(void)
{
    if (data.is_open) {
        remember_camera();
    }
    int had_place = data.place != ONLINE_PLACE_NONE;
    data.place = ONLINE_PLACE_NONE;
    data.place_id = 0;
    data.is_open = 0;
    data.enter_request = 0;
    online_driver_stop();
    if (!had_place && !sim_is_online()) {
        return;
    }
    command_set_online_sender(0);
    war_view_close();
    building_construction_cancel();
    building_construction_clear_type();
    sim_set_online(0);
    game_undo_disable();
    game_state_reset_overlay();
    game_state_unpause();
    city_warning_clear_all();
    weather_reset();
}

static void show_empire(void)
{
    sound_music_play_intro();
    window_online_empire_show();
}

static int is_online_window_over_city(void)
{
    switch (window_get_id()) {
        case WINDOW_ONLINE_EMPIRE:
        case WINDOW_ONLINE_FOUND_CITY:
        case WINDOW_ONLINE_ARMY:
        case WINDOW_ONLINE_SIEGE_WINDOW:
        case WINDOW_ONLINE_MARKET:
        case WINDOW_ONLINE_SIEGE:
        case WINDOW_ONLINE_REPORT:
        case WINDOW_ONLINE_AWAY:
        case WINDOW_ONLINE_GOALS:
        case WINDOW_ONLINE_DIPLOMACY:
        case WINDOW_ONLINE_SEND_GOODS:
        case WINDOW_ONLINE_TRADE_RULE:
            return 1;
        default:
            return 0;
    }
}

static void tell_refusal(int reply_code)
{
    online_notices_add_refusal(online_text(TR_ONLINE_COMMAND_REFUSED, online_text_reply(reply_code), 0, 0));
}

/** The soldiers would only stand there, and the player would not know why */
static void explain_refused_order(const sim_input *input, int result)
{
    if (data.place == ONLINE_PLACE_BATTLE) {
        online_battle_orders_handle_result(input, result); // the screen of the battle tells the player
        if (input->type == SIM_CMD_BATTLE_RETREAT_ALL && input->faction == online_battle_info_my_faction() &&
            result == SIM_ERR_REJECTED) {
            tell_refusal(CN_REPLY_REFUSED);
        }
    } else if (input->type == SIM_CMD_LEGION_MOVE && result == SIM_ERR_REJECTED && !online_driver_is_catching_up() &&
        online_battle_info_obeys(input->args[0])) {
        online_notices_add(ONLINE_NOTICE_BAD, translation_for(TR_ONLINE_ORDER_NO_WAY));
    }
}

static void open_snapshot(const cn_event *event)
{
    online_place place = event->value ? ONLINE_PLACE_BATTLE : ONLINE_PLACE_CITY;
    int is_same = data.is_open && data.place == place && data.place_id == event->id;
    if (data.is_open) {
        remember_camera();
    }
    int was_entering = data.enter_request != 0;
    data.place = place;
    data.place_id = event->id;
    data.enter_request = 0;
    online_driver_stop();

    int result = sim_load(event->data, (size_t) event->size);
    cn_snapshot_loaded(result == SIM_OK, sim_tick());
    if (result != SIM_OK) {
        // the network library asks for another one, and closes the city if that does not help
        log_error("Unable to load the city of the server, error", 0, result);
        data.is_open = 0;
        data.enter_request = -1;
        show_empire();
        return;
    }
    data.is_open = 1;
    data.next_legion_update = 0;
    data.next_redraw_behind = 0;
    command_set_online_sender(send_command);
    online_battle_info_start(place == ONLINE_PLACE_BATTLE ? event->id : 0);
    online_battle_orders_start(is_same);
    int has_camera = restore_camera();
    if (!has_camera) {
        go_to_first_view();
    }
    online_driver_start(explain_refused_order);

    if (is_same && !was_entering && is_online_window_over_city()) {
        // the same city again: what is over it shows nothing of the city and can stay
        window_invalidate();
        return;
    }
    if (!is_same) {
        sound_music_stop();
        sound_music_update(1);
    }
    if (place == ONLINE_PLACE_BATTLE) {
        if (!has_camera) {
            online_battle_info_go_to_own_legions();
        }
        window_online_battle_show();
    } else {
        window_city_show();
    }
}

/* ---- What arrives ---- */

void online_session_await(int request, void (*on_reply)(int reply_code, int64_t id))
{
    online_session_await_explained(request, on_reply, 0);
}

void online_session_await_explained(int request, void (*on_reply)(int reply_code, int64_t id),
    const uint8_t *(*explain)(int reply_code))
{
    if (request <= 0) {
        return;
    }
    awaited_reply *awaited = &data.awaited[data.next_awaited];
    awaited->request = request;
    awaited->on_reply = on_reply;
    awaited->explain = explain;
    data.next_awaited = (data.next_awaited + 1) % MAX_AWAITED;
}

int online_session_is_awaited(int request)
{
    for (int i = 0; request > 0 && i < MAX_AWAITED; i++) {
        if (data.awaited[i].request == request) {
            return 1;
        }
    }
    return 0;
}

static void handle_reply(const cn_event *event)
{
    for (int i = 0; i < MAX_AWAITED; i++) {
        if (data.awaited[i].request != event->request) {
            continue;
        }
        awaited_reply awaited = data.awaited[i];
        data.awaited[i].request = 0;
        if (event->value != CN_REPLY_OK) {
            const uint8_t *text = awaited.explain ? awaited.explain(event->value) : 0;
            online_notices_add_refusal(text ? text : online_text_reply(event->value));
        } else {
            online_notices_forget_refusal();
        }
        if (awaited.on_reply) {
            awaited.on_reply(event->value, event->id);
        }
        return;
    }
}

static void handle_state(const cn_event *event)
{
    switch (event->value) {
        case CN_STATE_LOGGING_IN:
            online_chat_clear();
            break;
        case CN_STATE_ONLINE:
            online_empire_invalidate();
            if (!data.was_online) {
                data.was_online = 1;
                window_online_empire_show();
                online_society_greet();
            } else {
                online_notices_add(ONLINE_NOTICE_GOOD, translation_for(TR_ONLINE_CONNECTED_AGAIN));
            }
            break;
        case CN_STATE_FAILED:
            log_error("Online:", event->text, cn_error());
            close_place();
            data.is_active = 0;
            window_online_connect_show();
            break;
        default:
            break;
    }
}

static void handle_closed_stream(const cn_event *event)
{
    if (data.place == ONLINE_PLACE_NONE) {
        return;
    }
    int64_t closed_id = data.place_id;
    int was_battle = data.place == ONLINE_PLACE_BATTLE;
    close_place();
    show_empire();
    switch (event->value) {
        case CN_CLOSE_BESIEGED:
            data.siege_to_announce = event->id;
            break;
        case CN_CLOSE_BATTLE_OVER:
            data.report_to_show = was_battle ? closed_id : event->id;
            break;
        case CN_CLOSE_SERVER_ERROR:
            online_notices_add(ONLINE_NOTICE_BAD, translation_for(TR_ONLINE_CLOSED_BY_ERROR));
            break;
        case CN_CLOSE_IDLE:
            data.was_idle = 1;
            break;
        default:
            break;
    }
}

static void announce_open_port(const cn_event *event, const uint8_t *port)
{
    static const translation_key reasons[] = {
        TR_ONLINE_BLOCKADE_TIME_OVER, TR_ONLINE_BLOCKADE_RECALLED, TR_ONLINE_BLOCKADE_BROKEN,
        TR_ONLINE_BLOCKADE_DEFEATED, TR_ONLINE_BLOCKADE_SHIELDED
    };
    int reason = event->value >= 0 && event->value <= CN_BLOCKADE_SHIELDED ? event->value : CN_BLOCKADE_TIME_OVER;
    online_notices_add(ONLINE_NOTICE_INFO, online_text(reasons[reason], port, 0, 0));
    if (event->extra) {
        online_notices_add(ONLINE_NOTICE_INFO, online_text(TR_ONLINE_BLOCKADE_CAPTURED, port,
            online_text_number(event->extra), 0));
    }
}

/** Fleets, closed ports and the goods that wait for them */
static void handle_sea_event(const cn_event *event, const uint8_t *port)
{
    const online_city *city = online_empire_find_city(event->city);
    switch (event->type) {
        case CN_EVENT_FLEET_APPROACHING:
            sound_effect_play(SOUND_EFFECT_FANFARE_URGENT);
            // inside the city there is a countdown
            if (data.place != ONLINE_PLACE_CITY || data.place_id != event->city) {
                online_notices_add(ONLINE_NOTICE_BAD, online_text(TR_ONLINE_FLEET_APPROACHES, port,
                    online_text_until(event->time), 0));
            }
            break;
        case CN_EVENT_FLEET_UNPAID:
            online_notices_add(ONLINE_NOTICE_BAD, online_text(TR_ONLINE_FLEET_UNPAID, port,
                online_text_number(event->value), 0));
            break;
        case CN_EVENT_BLOCKADE_STARTED:
            online_notices_add(city && city->net.mine ? ONLINE_NOTICE_BAD : ONLINE_NOTICE_GOOD,
                online_text(TR_ONLINE_BLOCKADE_STARTED, port, online_text_until(event->time), 0));
            break;
        case CN_EVENT_BLOCKADE_OVER:
            announce_open_port(event, port);
            break;
        case CN_EVENT_CARGO_HELD:
            if (event->extra) {
                online_notices_add(ONLINE_NOTICE_BAD, online_text(TR_ONLINE_CARGO_CAPTURED, port,
                    online_text_number(event->extra), online_text_resource(event->resource)));
            }
            if (event->value) {
                online_notices_add(ONLINE_NOTICE_BAD, online_text(TR_ONLINE_CARGO_HELD, port,
                    online_text_number(event->value), online_text_resource(event->resource)));
            }
            break;
        case CN_EVENT_SEA_BATTLE:
            online_notices_add(event->value ? ONLINE_NOTICE_GOOD : ONLINE_NOTICE_BAD,
                online_text(event->value ? TR_ONLINE_SEA_BATTLE_WON : TR_ONLINE_SEA_BATTLE_LOST, port,
                    online_text_number(event->extra), online_text_number(event->id)));
            break;
        default:
            break;
    }
}

/** The rules of the game refuse the order here too, some ticks later, and mostly say why: blocked terrain, no money...
 *  Only without this the player needs to be told that nothing happened */
static void explain_refusal(void)
{
    if (!data.refused_at || time_get_millis() - data.refused_at < MILLIS_TO_EXPLAIN_REFUSAL) {
        return;
    }
    if (!city_warning_was_shown_since(data.refused_at)) {
        tell_refusal(CN_REPLY_REFUSED);
    }
    data.refused_at = 0;
}

/** Legions that somebody sent to defend the city of an ally */
static void handle_help(const cn_event *event, const uint8_t *city)
{
    const online_city *helped = online_empire_find_city(event->city);
    int is_mine = helped && helped->net.mine;
    const uint8_t *from = online_empire_city_name(event->id);
    const uint8_t *soldiers = online_text_number(event->value);
    const uint8_t *fallen = online_text_number(event->extra);
    switch (event->side) {
        case CN_HELP_COMING:
            sound_effect_play(SOUND_EFFECT_FANFARE);
            // inside the city, and in a battle in it, there is a countdown
            if (data.place == ONLINE_PLACE_NONE) {
                online_notices_add(ONLINE_NOTICE_GOOD, online_text(TR_ONLINE_HELP_COMING, from, soldiers,
                    online_text_until(event->time)));
            }
            break;
        case CN_HELP_ARRIVED:
            if (event->extra) {
                sound_effect_play(SOUND_EFFECT_FANFARE);
            }
            online_notices_add(ONLINE_NOTICE_GOOD, is_mine ?
                online_text(event->extra ? TR_ONLINE_HELP_ENTERED_HERE : TR_ONLINE_HELP_ARRIVED_HERE, from, soldiers, 0) :
                online_text(event->extra ? TR_ONLINE_HELP_ENTERED : TR_ONLINE_HELP_ARRIVED, city, 0, 0));
            break;
        case CN_HELP_LEFT:
            if (event->extra == CN_HELP_END_NO_ALLIANCE) {
                online_notices_add(ONLINE_NOTICE_BAD, is_mine ? online_text(TR_ONLINE_HELP_FORSAKEN_HERE, from, 0, 0) :
                    online_text(TR_ONLINE_HELP_FORSAKEN, city, 0, 0));
            } else {
                online_notices_add(ONLINE_NOTICE_INFO, is_mine ? online_text(TR_ONLINE_HELP_LEFT, from, 0, 0) :
                    online_text(TR_ONLINE_HELP_SENT_HOME, city, 0, 0));
            }
            break;
        case CN_HELP_CHANGED:
            online_notices_add(ONLINE_NOTICE_INFO, event->value ?
                online_text(TR_ONLINE_HELP_CHANGED, city, soldiers, 0) : online_text(TR_ONLINE_HELP_GONE, city, 0, 0));
            break;
        case CN_HELP_WON:
            online_notices_add(ONLINE_NOTICE_GOOD, online_text(TR_ONLINE_HELP_WON, city, soldiers, fallen));
            break;
        case CN_HELP_LOST:
            online_notices_add(ONLINE_NOTICE_BAD, online_text(TR_ONLINE_HELP_LOST, city, soldiers, fallen));
            break;
        default:
            break;
    }
}

static void handle_event(const cn_event *event)
{
    const uint8_t *city = online_empire_city_name(event->city);
    cn_battle battle;
    switch (event->type) {
        case CN_EVENT_STATE_CHANGED:
            handle_state(event);
            break;
        case CN_EVENT_WORLD_CHANGED:
            online_empire_invalidate();
            break;
        case CN_EVENT_REPLY:
            handle_reply(event);
            break;
        case CN_EVENT_SNAPSHOT:
            open_snapshot(event);
            break;
        case CN_EVENT_COMMAND_REFUSED:
            if (event->value == CN_REPLY_REFUSED && data.place == ONLINE_PLACE_CITY) {
                data.refused_at = data.refused_at ? data.refused_at : time_get_millis();
            } else if (event->value != CN_REPLY_REFUSED || online_battle_info_is_watching()) {
                // what the rules refuse comes in a turn as well, and is explained when it is tried here
                tell_refusal(event->value);
                online_battle_orders_drop_sent();
            }
            break;
        case CN_EVENT_STREAM_CLOSED:
            handle_closed_stream(event);
            break;
        case CN_EVENT_CHAT:
            online_chat_add(event->name, event->text, event->time, event->value);
            break;
        case CN_EVENT_ARMY_APPROACHING:
            sound_effect_play(SOUND_EFFECT_FANFARE_URGENT);
            // inside the city there is a countdown
            if (data.place != ONLINE_PLACE_CITY || data.place_id != event->city) {
                online_notices_add(ONLINE_NOTICE_BAD, online_text(TR_ONLINE_ARMY_APPROACHES, city,
                    online_text_until(event->time), 0));
            }
            break;
        case CN_EVENT_SIEGE_STARTED:
            online_empire_invalidate();
            if (online_empire_find_battle(event->id, &battle) && battle.my_faction != SIM_FACTION_NONE) {
                data.siege_to_announce = event->id;
                sound_effect_play(SOUND_EFFECT_FANFARE_URGENT);
            }
            break;
        case CN_EVENT_BATTLE_OVER:
            online_empire_invalidate();
            if (online_empire_find_battle(event->id, &battle) && battle.my_faction != SIM_FACTION_NONE &&
                !(data.place == ONLINE_PLACE_BATTLE && data.place_id == event->id)) {
                data.report_to_show = event->id;
            }
            break;
        case CN_EVENT_PRIZE:
            online_notices_add(ONLINE_NOTICE_GOOD, online_text(TR_ONLINE_NEIGHBOUR_PRIZE, city,
                online_text_number(event->value), 0));
            break;
        case CN_EVENT_TRADE_DONE:
        {
            translation_key key = event->side ? TR_ONLINE_TRADE_SOLD : TR_ONLINE_TRADE_BOUGHT;
            online_notices_add(ONLINE_NOTICE_GOOD, online_text(key, online_text_number(event->value),
                online_text_resource(event->resource), online_text_number(event->id)));
            break;
        }
        case CN_EVENT_TRADE_FAILED:
        {
            translation_key key = event->side ? TR_ONLINE_SELL_FAILED : TR_ONLINE_BUY_FAILED;
            online_notices_add(ONLINE_NOTICE_BAD, online_text(key, city, online_text_number(event->id),
                online_text_resource(event->resource)));
            online_notices_add(ONLINE_NOTICE_BAD, online_text_reply((int) event->value));
            break;
        }
        case CN_EVENT_WAREHOUSES_FULL:
            online_notices_add(ONLINE_NOTICE_BAD, online_text(TR_ONLINE_WAREHOUSES_FULL, city,
                online_text_number(event->value), online_text_resource(event->resource)));
            break;
        case CN_EVENT_FLEET_APPROACHING:
        case CN_EVENT_FLEET_UNPAID:
        case CN_EVENT_BLOCKADE_STARTED:
        case CN_EVENT_BLOCKADE_OVER:
        case CN_EVENT_CARGO_HELD:
        case CN_EVENT_SEA_BATTLE:
            handle_sea_event(event, city);
            break;
        case CN_EVENT_CARGO_LOST:
        case CN_EVENT_CARGO_SACKED:
        case CN_EVENT_NEWS:
            online_goods_handle_event(event);
            break;
        case CN_EVENT_PANEL_IGNORED:
            // the player can do nothing about it, and misses nothing that the game needs
            log_error("The server sent a panel that this game does not understand. It is left out:", event->text, 0);
            break;
        case CN_EVENT_ARMY_TOO_SMALL:
            online_notices_add(ONLINE_NOTICE_BAD, event->value ? online_text(TR_ONLINE_ARMY_TOO_SMALL, city,
                online_text_number(event->value), online_text_number(event->extra)) :
                online_text(TR_ONLINE_ARMY_COULD_NOT_LEAVE, city, 0, 0));
            break;
        case CN_EVENT_AWAY:
            data.away_from = event->city;
            break;
        case CN_EVENT_GOALS:
            online_goals_handle_event(event);
            break;
        case CN_EVENT_SOCIETY:
            online_society_handle_event(event);
            break;
        case CN_EVENT_WORKS:
            online_works_handle_event(event);
            break;
        case CN_EVENT_HELP:
            handle_help(event, city);
            break;
        case CN_EVENT_SERVER_RESTART:
            online_notices_add(ONLINE_NOTICE_BAD, online_text(TR_ONLINE_SERVER_RESTART, online_text_until(event->time),
                0, 0));
            break;
        default:
            break;
    }
}

/** After all the events, so that no other screen hides them */
static void show_dialogs(void)
{
    if (data.siege_to_announce) {
        int64_t battle = data.siege_to_announce;
        data.siege_to_announce = 0;
        window_online_siege_show(battle);
    }
    if (data.report_to_show) {
        int64_t battle = data.report_to_show;
        data.report_to_show = 0;
        window_online_report_show(battle);
    }
    if (data.was_idle) {
        data.was_idle = 0;
        window_plain_message_dialog_show(TR_ONLINE_CLOSED_IDLE_TITLE, TR_ONLINE_CLOSED_IDLE, 1);
    }
    if (data.away_from && data.is_open && data.place == ONLINE_PLACE_CITY && data.place_id == data.away_from) {
        data.away_from = 0;
        window_online_away_show();
    }
}

void online_session_run(void)
{
    if (!data.is_initialized) {
        return;
    }
    cn_event event;
    while (cn_poll(&event)) {
        handle_event(&event);
    }
    show_dialogs();
    explain_refusal();
    if (!data.is_open) {
        return;
    }
    online_driver_run();
    sim_event city_event;
    while (sim_poll_event(&city_event)) {
        online_battle_info_handle_event(&city_event);
    }
    if (data.place == ONLINE_PLACE_BATTLE) {
        online_battle_orders_update();
    }
    if (sim_tick() >= data.next_redraw_behind && !window_is(WINDOW_CITY) && !window_is(WINDOW_CITY_MILITARY)) {
        // the windows of the game draw what is behind them once, because there it stops until they are closed
        data.next_redraw_behind = sim_tick() + TICKS_PER_REDRAW_BEHIND;
        window_request_refresh();
    }
    if (data.place == ONLINE_PLACE_CITY && sim_tick() >= data.next_legion_update) {
        data.next_legion_update = sim_tick() + TICKS_PER_LEGION_UPDATE;
        online_empire_remember_legions(data.place_id);
    }
}

/* ---- What the player asks for ---- */

int online_session_is_active(void)
{
    return data.is_active;
}

void online_session_connect(const char *address, const char *name)
{
    if (!data.is_initialized) {
        data.is_initialized = cn_init(online_preferences_directory(), sim_build_id());
        if (!data.is_initialized) {
            log_error("Unable to start the network library with", online_preferences_directory(), 0);
            online_notices_add(ONLINE_NOTICE_BAD, translation_for(TR_ONLINE_REPLY_INTERNAL));
            return;
        }
    }
    close_place();
    online_empire_clear();
    online_notices_clear();
    window_online_empire_forget();
    data.siege_to_announce = 0;
    data.report_to_show = 0;
    data.was_idle = 0;
    data.away_from = 0;
    data.was_online = 0;
    data.is_active = 1;
    memset(data.awaited, 0, sizeof(data.awaited));
    memset(data.cameras, 0, sizeof(data.cameras));
    online_text_copy_from_utf8(name, data.governor_name, sizeof(data.governor_name));
    cn_connect(address, name);
}

void online_session_disconnect(void)
{
    close_place();
    data.is_active = 0;
    if (data.is_initialized) {
        cn_disconnect();
    }
}

void online_session_shutdown(void)
{
    close_place();
    data.is_active = 0;
    if (data.is_initialized) {
        data.is_initialized = 0;
        cn_shutdown();
    }
}

online_place online_session_place(void)
{
    return data.place;
}

int64_t online_session_place_id(void)
{
    return data.place_id;
}

const uint8_t *online_session_governor_name(void)
{
    return data.governor_name;
}

int online_session_is_open(void)
{
    return data.is_open;
}

int online_session_is_entering(void)
{
    return data.enter_request != 0;
}

int online_session_is_reconnecting(void)
{
    return data.was_online && data.is_active && cn_get_state() != CN_STATE_ONLINE;
}

static void on_enter_reply(int reply_code, int64_t id)
{
    if (reply_code != CN_REPLY_OK && !data.is_open) {
        close_place();
    }
}

static void enter(online_place place, int64_t id)
{
    close_place();
    data.place = place;
    data.place_id = id;
    data.enter_request = place == ONLINE_PLACE_BATTLE ? cn_enter_battle(id) : cn_enter_city(id);
    online_session_await(data.enter_request, on_enter_reply);
    if (!window_is(WINDOW_ONLINE_EMPIRE)) {
        window_online_empire_show();
    }
}

void online_session_enter_city(int64_t city)
{
    enter(ONLINE_PLACE_CITY, city);
}

void online_session_enter_battle(int64_t battle)
{
    enter(ONLINE_PLACE_BATTLE, battle);
}

void online_session_leave(void)
{
    cn_battle battle;
    if (data.place == ONLINE_PLACE_BATTLE && online_empire_find_battle(data.place_id, &battle) && battle.is_over) {
        data.report_to_show = data.place_id;
    }
    if (data.place != ONLINE_PLACE_NONE) {
        cn_leave();
    }
    close_place();
    show_empire();
}
