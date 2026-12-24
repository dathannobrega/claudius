#include "battle_orders.h"

#include "core/calc.h"
#include "core/time.h"
#include "figure/formation.h"
#include "figure/formation_legion.h"
#include "map/grid.h"
#include "map/routing.h"
#include "map/routing_terrain.h"
#include "online/city_command.h"
#include "online/city_preview.h"
#include "online/client/battle_info.h"
#include "online/client/net.h"
#include "online/client/session.h"
#include "online/command.h"
#include "online/sim.h"
#include "online/war.h"

#include <stdlib.h>
#include <string.h>

#define MAX_LEGIONS_OF_SIDE 40
#define MAX_NEWS 32

/** The turn with an order comes back in a fraction of a second, or not at all */
#define MILLIS_UNTIL_LOST 6000
#define MILLIS_TO_SEE_IT_DONE 1500
/** Half a minute without fighting and without coming any closer */
#define TICKS_UNTIL_GIVEN_UP 600

/** Tiles around the middle of a group. Whoever comes from the other side of the city does not end at the other side of it */
#define MAX_DISTANCE_IN_GROUP 12
/** Tiles between the standards of two legions, so that they do not stand one over the other */
#define MIN_DISTANCE_IN_GROUP 3
#define MIN_DISTANCE_OF_MARCH 8
#define MAX_DISTANCE_TO_FREE_PLACE 8
/** To look for the way of an invader means to look at a good part of the map */
#define MAX_WAYS_OF_INVADER 12

typedef struct {
    online_battle_order seen;
    time_millis since;
    int least_distance;       /**< Tiles that were left, when they were closest */
    uint32_t last_progress;   /**< Tick of the city */
} tracked_order;

static struct {
    tracked_order orders[MAX_LEGIONS_OF_SIDE];
    online_order_news news[MAX_NEWS];
    int num_news;
} data;

/* ---- What is known of a legion ---- */

static int find_legion(int formation_id, online_battle_legion *found)
{
    static online_battle_legion legions[MAX_LEGIONS_OF_SIDE];
    int count = online_battle_info_legions(online_battle_info_my_faction(), legions, MAX_LEGIONS_OF_SIDE);
    for (int i = 0; i < count; i++) {
        if (legions[i].formation_id == formation_id && formation_id) {
            *found = legions[i];
            return 1;
        }
    }
    return 0;
}

online_order_problem online_battle_orders_problem(int formation_id)
{
    online_battle_info battle;
    online_battle_legion legion;
    if (online_battle_info_get(&battle) && battle.has_ended) {
        return ONLINE_ORDER_OVER;
    }
    if (online_battle_info_is_watching()) {
        return ONLINE_ORDER_WATCHING;
    }
    if (online_session_is_reconnecting()) {
        return ONLINE_ORDER_NOT_CONNECTED;
    }
    if (!find_legion(formation_id, &legion) || legion.alive <= 0) {
        return ONLINE_ORDER_NOBODY;
    }
    return legion.is_retreating ? ONLINE_ORDER_LEAVING :
        legion.is_broken ? (legion.can_rally ? ONLINE_ORDER_BROKEN : ONLINE_ORDER_BROKEN_FOR_GOOD) :
        legion.is_cursed ? ONLINE_ORDER_CURSED : ONLINE_ORDER_OK;
}

/* ---- The way there ---- */

/**
 * As war_order_move() does it. It writes in the memory of the simulation, which has to be protected.
 * For a legion of the city map_routing_calculate_distances() was called from where it is
 */
static int has_way(const formation *m, int x, int y)
{
    int grid_offset = map_grid_offset(x, y);
    if (formation_is_invader(m)) {
        return map_routing_noncitizen_is_passable(grid_offset) &&
            map_routing_invader_can_travel(m->x_home, m->y_home, x, y, 8, INVADER_ROUTE_THROUGH_COMBAT);
    }
    // the game takes an order to the tile where its first soldier stands, and does nothing
    return map_routing_distance(grid_offset) > 0 && (x != m->x_home || y != m->y_home || formation_is_ally(m));
}

/** Nobody has clicked on this tile, so nothing must happen there but that they stand */
static int is_good_to_stand(const formation *m, int x, int y)
{
    int grid_offset = map_grid_offset(x, y);
    return war_can_stand_at(x, y, formation_is_invader(m)) && !formation_legion_at_building(grid_offset) &&
        !(formation_is_invader(m) && map_routing_is_destroyable(grid_offset));
}

static int is_far_from_others(const online_order_place *places, int count, int x, int y)
{
    for (int i = 0; i < count; i++) {
        if (places[i].problem == ONLINE_ORDER_OK && !places[i].is_return &&
            calc_maximum_distance(places[i].x, places[i].y, x, y) < MIN_DISTANCE_IN_GROUP) {
            return 0;
        }
    }
    return 1;
}

/** The closest tile to the one of the place that is free and can be reached. @param places Those that were given before */
static int find_place_near(const formation *m, online_order_place *place, const online_order_place *places, int count)
{
    int center_x = place->x;
    int center_y = place->y;
    int ways_left = MAX_WAYS_OF_INVADER;
    for (int radius = 0; radius <= MAX_DISTANCE_TO_FREE_PLACE; radius++) {
        for (int dy = -radius; dy <= radius; dy++) {
            for (int dx = -radius; dx <= radius; dx += abs(dy) == radius || !radius ? 1 : 2 * radius) {
                int x = center_x + dx;
                int y = center_y + dy;
                if (!map_grid_is_inside(x, y, 1) || !is_good_to_stand(m, x, y) ||
                    !is_far_from_others(places, count, x, y)) {
                    continue;
                }
                if (formation_is_invader(m) && !ways_left--) {
                    return 0;
                }
                if (has_way(m, x, y)) {
                    place->x = x;
                    place->y = y;
                    return 1;
                }
            }
        }
    }
    return 0;
}

static int compare_numbers(const void *a, const void *b)
{
    return *(const int *) a - *(const int *) b;
}

/** The one in the middle, which does not follow a single legion that is far away */
static int middle_of(int *numbers, int count)
{
    qsort(numbers, count, sizeof(int), compare_numbers);
    return count ? (numbers[(count - 1) / 2] + numbers[count / 2]) / 2 : 0;
}

/** Where the legion is, or will be when it has done what it was told */
static void get_position(int formation_id, int *x, int *y)
{
    online_battle_order order;
    online_battle_legion legion;
    *x = *y = 0;
    if (online_battle_orders_get(formation_id, &order)) {
        *x = order.x;
        *y = order.y;
    } else if (find_legion(formation_id, &legion)) {
        *x = legion.x;
        *y = legion.y;
    }
}

void online_battle_orders_find_places(int x, int y, online_order_place *places, int count)
{
    int all_x[MAX_LEGIONS_OF_SIDE];
    int all_y[MAX_LEGIONS_OF_SIDE];
    int num_ready = 0;
    int num_known = 0;
    count = count > MAX_LEGIONS_OF_SIDE ? MAX_LEGIONS_OF_SIDE : count;
    for (int i = 0; i < count; i++) {
        places[i].is_return = 0;
        places[i].problem = online_battle_orders_problem(places[i].formation_id);
        if (places[i].problem == ONLINE_ORDER_OK && !map_grid_is_inside(x, y, 1)) {
            places[i].problem = ONLINE_ORDER_NO_WAY;
        }
        if (places[i].problem == ONLINE_ORDER_OK) {
            get_position(places[i].formation_id, &places[i].x, &places[i].y);
            all_x[num_ready] = places[i].x;
            all_y[num_ready++] = places[i].y;
        }
    }
    int middle_x = middle_of(all_x, num_ready);
    int middle_y = middle_of(all_y, num_ready);
    int fort_owner = formation_legion_at_building(map_grid_offset(x, y));

    city_preview_protect();
    for (int i = 0; i < count; i++) {
        online_order_place *place = &places[i];
        const formation *m = formation_get(place->formation_id);
        if (place->problem != ONLINE_ORDER_OK) {
            continue;
        }
        if (!formation_is_invader(m)) {
            map_routing_calculate_distances(m->x_home, m->y_home);
        }
        if (fort_owner == place->formation_id && !formation_is_invader(m)) {
            place->is_return = 1;
            place->x = m->x;
            place->y = m->y;
            place->problem = map_routing_distance(map_grid_offset(m->x, m->y)) > 0 ? ONLINE_ORDER_OK : ONLINE_ORDER_NO_WAY;
        } else if (num_ready == 1) {
            place->x = x;
            place->y = y;
            int is_here = x == m->x_home && y == m->y_home && !formation_is_ally(m);
            place->problem = has_way(m, x, y) || (is_here && find_place_near(m, place, places, 0)) ?
                ONLINE_ORDER_OK : ONLINE_ORDER_NO_WAY;
        } else {
            place->x = x + calc_bound(place->x - middle_x, -MAX_DISTANCE_IN_GROUP, MAX_DISTANCE_IN_GROUP);
            place->y = y + calc_bound(place->y - middle_y, -MAX_DISTANCE_IN_GROUP, MAX_DISTANCE_IN_GROUP);
            // so that those which are still to be placed do not look as if they stood there
            place->problem = find_place_near(m, place, places, num_known) ? ONLINE_ORDER_OK : ONLINE_ORDER_NO_WAY;
        }
        num_known = i + 1;
    }
    city_preview_discard();
}

/* ---- What happens to an order ---- */

static void add_news(const online_battle_order *order, online_order_state state, online_order_problem problem)
{
    if (data.num_news >= MAX_NEWS) {
        memmove(&data.news[0], &data.news[1], (MAX_NEWS - 1) * sizeof(data.news[0]));
        data.num_news--;
    }
    online_order_news news = { order->formation_id, state, problem, order->x, order->y };
    data.news[data.num_news++] = news;
}

int online_battle_orders_next_news(online_order_news *news)
{
    if (!data.num_news) {
        return 0;
    }
    *news = data.news[0];
    memmove(&data.news[0], &data.news[1], --data.num_news * sizeof(data.news[0]));
    return 1;
}

static tracked_order *find_order(int formation_id)
{
    for (int i = 0; i < MAX_LEGIONS_OF_SIDE; i++) {
        if (data.orders[i].seen.state != ONLINE_ORDER_NONE && data.orders[i].seen.formation_id == formation_id) {
            return &data.orders[i];
        }
    }
    return 0;
}

int online_battle_orders_get(int formation_id, online_battle_order *order)
{
    const tracked_order *tracked = find_order(formation_id);
    if (tracked) {
        *order = tracked->seen;
    }
    return tracked != 0;
}

static void set_state(tracked_order *tracked, online_order_state state)
{
    tracked->seen.state = state;
    tracked->since = time_get_millis();
    tracked->least_distance = 0;
    tracked->last_progress = sim_tick();
}

static tracked_order *track(int formation_id, int x, int y, int is_return, online_order_state state)
{
    tracked_order *tracked = find_order(formation_id);
    for (int i = 0; i < MAX_LEGIONS_OF_SIDE && !tracked; i++) {
        tracked = data.orders[i].seen.state == ONLINE_ORDER_NONE ? &data.orders[i] : 0;
    }
    if (!tracked) {
        return 0;
    }
    online_battle_order order = { formation_id, state, x, y, is_return };
    tracked->seen = order;
    set_state(tracked, state);
    return tracked;
}

/** The simulation says that all is well also when it does nothing, because there is no way home for example */
static int did_happen(const online_battle_order *order)
{
    const formation *m = formation_get(order->formation_id);
    if (formation_is_invader(m) && order->is_return) {
        return 1;
    }
    if (order->is_return && !formation_is_ally(m)) {
        return m->is_at_fort;
    }
    return !m->is_at_fort && m->standard_x == order->x && m->standard_y == order->y;
}

/** The legions go on with what they do, whoever told them. Those that only take their places have no order */
static void find_orders_of_the_city(void)
{
    online_battle_legion legions[MAX_LEGIONS_OF_SIDE];
    int count = online_battle_info_legions(online_battle_info_my_faction(), legions, MAX_LEGIONS_OF_SIDE);
    for (int i = 0; i < count; i++) {
        if (!find_order(legions[i].formation_id) && legions[i].num_marching * 2 > legions[i].alive &&
            !legions[i].is_retreating && calc_maximum_distance(legions[i].x, legions[i].y, legions[i].going_x,
                legions[i].going_y) > MIN_DISTANCE_OF_MARCH) {
            track(legions[i].formation_id, legions[i].going_x, legions[i].going_y, legions[i].is_at_fort,
                ONLINE_ORDER_ACCEPTED);
        }
    }
}

void online_battle_orders_start(int is_same_battle)
{
    if (!is_same_battle) {
        memset(&data, 0, sizeof(data));
    }
    for (int i = 0; i < MAX_LEGIONS_OF_SIDE; i++) {
        // what was sent may still come, because the city that was loaded can be some moments old
        tracked_order *tracked = &data.orders[i];
        set_state(tracked, tracked->seen.state != ONLINE_ORDER_SENT ? ONLINE_ORDER_NONE :
            did_happen(&tracked->seen) ? ONLINE_ORDER_ACCEPTED : ONLINE_ORDER_SENT);
    }
    if (war_in_battle()) {
        find_orders_of_the_city();
    }
}

void online_battle_orders_move(const online_order_place *place)
{
    const formation *m = formation_get(place->formation_id);
    if (place->problem != ONLINE_ORDER_OK) {
        return;
    }
    if (place->is_return) {
        online_battle_orders_return(place->formation_id);
        return;
    }
    if (m->layout == FORMATION_MOP_UP) {
        // whoever looks for enemies by himself goes nowhere else: as when it is sent to its fort, that ends with the order
        city_command_legion_layout(m, online_battle_info_can_use_layout(place->formation_id, m->prev.layout) &&
            m->prev.layout != FORMATION_MOP_UP ? m->prev.layout : FORMATION_DOUBLE_LINE_1);
    }
    track(place->formation_id, place->x, place->y, 0, ONLINE_ORDER_SENT);
    city_command_legion_move(m, place->x, place->y);
}

void online_battle_orders_leave_fight(const online_order_place *place)
{
    if (place->problem != ONLINE_ORDER_OK) {
        return;
    }
    // to its fort as well: the place is a tile of it then. If they mop up, that ends by itself
    track(place->formation_id, place->x, place->y, place->is_return, ONLINE_ORDER_SENT);
    int32_t args[] = { place->formation_id, place->x, place->y };
    command_send(SIM_CMD_LEGION_WITHDRAW, 3, args);
}

void online_battle_orders_return(int formation_id)
{
    const formation *m = formation_get(formation_id);
    track(formation_id, m->x, m->y, 1, ONLINE_ORDER_SENT);
    city_command_legion_return_home(m);
}

void online_battle_orders_change_layout(int formation_id, int layout)
{
    city_command_legion_layout(formation_get(formation_id), layout);
}

void online_battle_orders_hold_place(int formation_id, int is_on)
{
    int32_t args[] = { formation_id, is_on ? SIM_STANCE_HOLD : SIM_STANCE_NONE };
    command_send(SIM_CMD_LEGION_STANCE, 2, args);
}

static int is_to_return(const sim_input *input)
{
    return input->type == SIM_CMD_LEGION_RETURN || (input->type == SIM_CMD_LEGION_WITHDRAW && input->argc == 3 &&
        map_grid_is_inside(input->args[1], input->args[2], 1) &&
        formation_legion_at_building(map_grid_offset(input->args[1], input->args[2])) == input->args[0]);
}

/** Only for an order that the simulation did not take, although the legion listens */
static online_order_problem problem_of(const sim_input *input)
{
    war_withdrawal withdrawal;
    war_get_withdrawal(input->args[0], &withdrawal);
    return input->type == SIM_CMD_LEGION_WITHDRAW && withdrawal.state == WAR_WITHDRAWAL_TOO_SOON ?
        ONLINE_ORDER_TOO_SOON : ONLINE_ORDER_NO_WAY;
}

static void refuse(tracked_order *tracked, online_order_problem problem)
{
    add_news(&tracked->seen, ONLINE_ORDER_NONE, problem);
    tracked->seen.state = ONLINE_ORDER_NONE;
}

void online_battle_orders_handle_result(const sim_input *input, int result)
{
    int is_layout = input->type == SIM_CMD_LEGION_LAYOUT;
    if ((is_layout || input->type == SIM_CMD_LEGION_STANCE) && input->argc && result != SIM_OK &&
        input->faction == online_battle_info_my_faction()) {
        online_battle_order order = { input->args[0], ONLINE_ORDER_NONE, 0, 0, 0 };
        online_order_problem problem = online_battle_orders_problem(input->args[0]);
        add_news(&order, ONLINE_ORDER_NONE, problem != ONLINE_ORDER_OK ? problem :
            is_layout ? ONLINE_ORDER_NOT_ITS_FORMATION : ONLINE_ORDER_NOBODY);
        return;
    }
    if ((input->type != SIM_CMD_LEGION_MOVE && input->type != SIM_CMD_LEGION_RETURN &&
        input->type != SIM_CMD_LEGION_WITHDRAW) || input->argc < 1 ||
        input->faction != online_battle_info_my_faction() || online_battle_info_is_watching()) {
        return;
    }
    int is_return = is_to_return(input);
    tracked_order *tracked = find_order(input->args[0]);
    if (!tracked) {
        const formation *m = formation_get(input->args[0]);
        tracked = track(input->args[0], is_return ? m->x : input->args[1], is_return ? m->y : input->args[2], is_return,
            ONLINE_ORDER_SENT);
    }
    if (!tracked || tracked->seen.state != ONLINE_ORDER_SENT ||
        tracked->seen.is_return != is_return ||
        (!tracked->seen.is_return && (input->args[1] != tracked->seen.x || input->args[2] != tracked->seen.y))) {
        return; // another one was given since, and that is the one that counts
    }
    if (result != SIM_OK || !did_happen(&tracked->seen)) {
        online_order_problem problem = online_battle_orders_problem(input->args[0]);
        refuse(tracked, problem == ONLINE_ORDER_OK ? problem_of(input) : problem);
        return;
    }
    set_state(tracked, ONLINE_ORDER_ACCEPTED);
    add_news(&tracked->seen, ONLINE_ORDER_ACCEPTED, ONLINE_ORDER_OK);
    if (tracked->seen.is_return && input->faction == SIM_FACTION_ATTACKER) {
        tracked->seen.state = ONLINE_ORDER_NONE; // it leaves the city, and everything else says so
    }
}

static void follow(tracked_order *tracked)
{
    online_battle_legion legion;
    if (!find_legion(tracked->seen.formation_id, &legion) || legion.alive <= 0 || legion.is_broken ||
        legion.is_retreating || legion.layout == FORMATION_MOP_UP) {
        tracked->seen.state = ONLINE_ORDER_NONE; // how it is now is seen everywhere, and matters more
        return;
    }
    if (legion.num_in_place >= legion.alive) {
        set_state(tracked, ONLINE_ORDER_DONE);
        add_news(&tracked->seen, ONLINE_ORDER_DONE, ONLINE_ORDER_OK);
        return;
    }
    if (legion.num_fighting || !tracked->least_distance || legion.distance_left < tracked->least_distance) {
        tracked->least_distance = legion.distance_left;
        tracked->last_progress = sim_tick();
    } else if (sim_tick() - tracked->last_progress > TICKS_UNTIL_GIVEN_UP) {
        if (legion.num_in_place * 2 > legion.alive) {
            set_state(tracked, ONLINE_ORDER_DONE); // some did not find a place there
            add_news(&tracked->seen, ONLINE_ORDER_DONE, ONLINE_ORDER_OK);
        } else {
            refuse(tracked, ONLINE_ORDER_GIVEN_UP);
        }
    }
}

void online_battle_orders_drop_sent(void)
{
    for (int i = 0; i < MAX_LEGIONS_OF_SIDE; i++) {
        if (data.orders[i].seen.state == ONLINE_ORDER_SENT) {
            data.orders[i].seen.state = ONLINE_ORDER_NONE;
        }
    }
}

void online_battle_orders_update(void)
{
    time_millis now = time_get_millis();
    for (int i = 0; i < MAX_LEGIONS_OF_SIDE; i++) {
        tracked_order *tracked = &data.orders[i];
        switch (tracked->seen.state) {
            case ONLINE_ORDER_SENT:
                if (now - tracked->since > MILLIS_UNTIL_LOST) {
                    refuse(tracked, online_session_is_reconnecting() ? ONLINE_ORDER_NOT_CONNECTED : ONLINE_ORDER_LOST);
                }
                break;
            case ONLINE_ORDER_ACCEPTED:
                follow(tracked);
                break;
            case ONLINE_ORDER_DONE:
                if (now - tracked->since > MILLIS_TO_SEE_IT_DONE) {
                    tracked->seen.state = ONLINE_ORDER_NONE;
                }
                break;
            default:
                break;
        }
    }
}
