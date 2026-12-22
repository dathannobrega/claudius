#include "war.h"

#include "building/building.h"
#include "city/map.h"
#include "core/calc.h"
#include "map/grid.h"
#include "map/routing.h"
#include "map/routing_data.h"
#include "map/routing_path.h"
#include "map/routing_terrain.h"
#include "online/war_internal.h"

#include <limits.h>
#include <stdlib.h>
#include <string.h>

/**
 * @file
 * The computer as commander of the legions of one side, or of both. It gives the same orders that a player can give, with no
 * more knowledge than what is on the map, and always the same ones in the same situation.
 */

#define TICKS_BETWEEN_DECISIONS 50

/** An order is given again after this time, in case some soldiers got lost */
#define TICKS_TO_REPEAT_ORDER 600

/** Tiles that the attackers walk before they wait for each other, and how long they wait */
#define ADVANCE_STEPS 10
#define TICKS_TO_WAIT_FOR_OTHERS 500

/** Distances in tiles at which a legion takes care of an enemy legion */
#define ATTACK_ENGAGE_DISTANCE 14
#define GATE_ENGAGE_DISTANCE 13
#define CENTER_ENGAGE_DISTANCE 11
#define SELF_DEFENSE_DISTANCE 8
#define OBJECTIVE_ALARM_DISTANCE 13

/** Soldiers that mop up look for enemies in 20 tiles */
#define MELEE_DISTANCE 18

#define MIN_MORALE_TO_FIGHT_AGAIN 35

typedef enum {
    ORDER_NONE = 0,
    ORDER_MOVE = 1,
    ORDER_ENGAGE = 2,
    ORDER_REST = 3
} ai_order;

typedef struct {
    formation *m;
    war_participant *participant;
    int x;
    int y;
    int strength;
    int can_act; /**< It is there and obeys */
} ai_legion;

typedef struct {
    ai_legion legions[WAR_MAX_PARTICIPANTS];
    int num_legions;
    int strength; /**< Of those that can act */
} ai_side;

static int is_ranged(const formation *m)
{
    return m->figure_type == FIGURE_FORT_JAVELIN || m->figure_type == FIGURE_FORT_ARCHER;
}

static int get_strength(const formation *m, int soldiers)
{
    int weight;
    switch (m->figure_type) {
        case FIGURE_FORT_LEGIONARY: weight = 30; break;
        case FIGURE_FORT_MOUNTED: weight = 19; break;
        case FIGURE_FORT_INFANTRY: weight = 18; break;
        case FIGURE_FORT_ARCHER: weight = 15; break;
        default: weight = 14; break;
    }
    return soldiers * weight * (m->has_military_training ? 5 : 4) * (50 + m->morale) / 100;
}

static void look_at_side(int faction, ai_side *side)
{
    memset(side, 0, sizeof(ai_side));
    for (int i = 0; i < war.battle.num_participants; i++) {
        war_participant *participant = &war.battle.participants[i];
        formation *m = war_get_legion(participant->formation_id);
        if (!m || participant->faction != faction || !participant->alive || !m->num_figures) {
            continue;
        }
        ai_legion *legion = &side->legions[side->num_legions++];
        legion->m = m;
        legion->participant = participant;
        legion->x = m->x_home;
        legion->y = m->y_home;
        legion->strength = get_strength(m, participant->alive);
        legion->can_act = !m->in_distant_battle && !m->cursed_by_mars && !formation_has_low_morale(m);
        if (legion->can_act) {
            side->strength += legion->strength;
        }
    }
}

static int is_inside_fort(const ai_legion *legion)
{
    return map_routing_is_fort(map_grid_offset(legion->x, legion->y));
}

/**
 * @param only_inside Only those that have an open way to the place, not the ones that are still in front of the walls
 * @return Closest enemy legion that can be reached, 0 if none is that close
 */
static const ai_legion *find_closest(const ai_side *side, int x, int y, int max_distance, int only_inside)
{
    const ai_legion *closest = 0;
    int min_distance = max_distance + 1;
    for (int i = 0; i < side->num_legions; i++) {
        const ai_legion *legion = &side->legions[i];
        int distance = calc_maximum_distance(x, y, legion->x, legion->y);
        if (distance < min_distance && !is_inside_fort(legion) && legion->m->in_distant_battle != LEGION_ON_MARCH &&
            (!only_inside || map_routing_invader_has_open_way(legion->x, legion->y, x, y))) {
            min_distance = distance;
            closest = legion;
        }
    }
    return closest;
}

/**
 * Finds a place for a legion, with as much free space as possible
 * @return 0 if there is none in the radius
 */
static int find_open_place(int x, int y, int radius, int is_invader, map_point *place)
{
    int best_score = INT_MAX;
    for (int dy = -radius; dy <= radius; dy++) {
        for (int dx = -radius; dx <= radius; dx++) {
            if (!war_can_stand_at(x + dx, y + dy, is_invader)) {
                continue;
            }
            int score = 3 * (abs(dx) + abs(dy));
            for (int i = 0; i < 9; i++) {
                score += 2 * !war_can_stand_at(x + dx + i % 3 - 1, y + dy + i / 3 - 1, is_invader);
            }
            if (score < best_score) {
                best_score = score;
                place->x = x + dx;
                place->y = y + dy;
            }
        }
    }
    return best_score != INT_MAX;
}

/** In front of the enemy, in the line that lets the most soldiers fight */
static int get_line(const formation *m, int x, int y, int x_enemy, int y_enemy)
{
    int is_wide = abs(x_enemy - x) < abs(y_enemy - y);
    if (is_ranged(m)) {
        return is_wide ? FORMATION_SINGLE_LINE_1 : FORMATION_SINGLE_LINE_2;
    }
    return is_wide ? FORMATION_DOUBLE_LINE_1 : FORMATION_DOUBLE_LINE_2;
}

static int is_repeated(war_participant *participant, ai_order order, int x, int y)
{
    int is_same = participant->ai_order == (int32_t) order && participant->ai_x == x && participant->ai_y == y;
    if (is_same && participant->ai_ticks < TICKS_TO_REPEAT_ORDER) {
        participant->ai_ticks += TICKS_BETWEEN_DECISIONS;
        return 1;
    }
    participant->ai_order = order;
    participant->ai_x = x;
    participant->ai_y = y;
    participant->ai_ticks = 0;
    return 0;
}

static void order_move(ai_legion *legion, int x, int y, int layout)
{
    if (legion->m->layout != layout) {
        war_order_layout(legion->m, layout);
    }
    if (!is_repeated(legion->participant, ORDER_MOVE, x, y)) {
        war_order_move(legion->m, x, y);
    }
}

/** Those that throw stay at a distance, the others run to them */
static void engage(ai_legion *legion, const ai_legion *enemy, int is_invader)
{
    int distance = calc_maximum_distance(legion->x, legion->y, enemy->x, enemy->y);
    if (!is_ranged(legion->m) && distance <= MELEE_DISTANCE) {
        if (!is_repeated(legion->participant, ORDER_ENGAGE, legion->participant->ai_x, legion->participant->ai_y)) {
            war_order_layout(legion->m, FORMATION_MOP_UP);
        }
        if (legion->m->layout != FORMATION_MOP_UP) {
            war_order_layout(legion->m, FORMATION_MOP_UP);
        }
        return;
    }
    int range = legion->m->figure_type == FIGURE_FORT_ARCHER ? 10 : 8;
    int line = get_line(legion->m, legion->x, legion->y, enemy->x, enemy->y);
    if (is_ranged(legion->m) && distance <= range) {
        if (legion->participant->ai_order != ORDER_ENGAGE) {
            legion->participant->ai_order = ORDER_ENGAGE;
            war_order_layout(legion->m, line);
            war_order_move(legion->m, legion->x, legion->y);
        }
        return;
    }
    int steps = is_ranged(legion->m) ? range - 1 : 2;
    int x = enemy->x + (legion->x - enemy->x) * steps / distance;
    int y = enemy->y + (legion->y - enemy->y) * steps / distance;
    map_point place;
    if (find_open_place(x, y, 3, is_invader, &place)) {
        order_move(legion, place.x, place.y, line);
    }
}

/** Places around a tile, far enough from each other for one legion each */
static void get_place_in_group(int index, int *x, int *y)
{
    static const int8_t PLACES[12][2] = {
        {0, 0}, {4, 0}, {-4, 0}, {0, 4}, {0, -4}, {4, 4}, {-4, -4}, {4, -4}, {-4, 4}, {2, 2}, {-2, -2}, {2, -2}
    };
    *x += PLACES[index % 12][0];
    *y += PLACES[index % 12][1];
}

/** A tile next to the building to capture where a legion can stand */
static int find_place_at_objective(int is_invader, map_point *place)
{
    int center = war.battle.objective_size / 2;
    return find_open_place(war.battle.objective_x + center, war.battle.objective_y + center, center + 4,
        is_invader, place);
}

/** @return Tiles between the two, and in `path` each of them in order, without the first one. 0 if there is no way */
static int find_path(int x_from, int y_from, int x_to, int y_to, map_point *path, int max)
{
    int found = 0;
    for (invader_route_type type = INVADER_ROUTE_AROUND; type <= INVADER_ROUTE_THROUGH_COMBAT && !found; type++) {
        found = map_routing_invader_can_travel(x_from, y_from, x_to, y_to, 8, type);
    }
    figure_path_data data;
    memset(&data, 0, sizeof(data));
    if (!found || !map_routing_get_path(&data, x_to, y_to, 8)) {
        return 0;
    }
    static const int8_t DX[8] = { 0, 1, 1, 1, 0, -1, -1, -1 };
    static const int8_t DY[8] = { -1, -1, 0, 1, 1, 1, 0, -1 };
    int length = 0;
    for (unsigned int i = 0; i < data.total_directions; i++) {
        int direction = data.directions[i] >> ROUTING_PATH_DIRECTION_BIT_OFFSET;
        int count = (data.directions[i] & ROUTING_PATH_DIRECTION_COUNT_BIT_MASK) + 1;
        for (int step = 0; step < count && length < max; step++) {
            x_from += DX[direction];
            y_from += DY[direction];
            path[length++] = (map_point) { x_from, y_from };
        }
    }
    free(data.directions);
    return length;
}

/* Attack */

static int is_group_together(const ai_side *side)
{
    for (int i = 0; i < side->num_legions; i++) {
        const ai_legion *legion = &side->legions[i];
        if (legion->can_act && calc_maximum_distance(legion->x, legion->y,
            war.battle.ai_advance_x, war.battle.ai_advance_y) > 7) {
            return 0;
        }
    }
    return 1;
}

static void choose_next_advance(const ai_side *side)
{
    war_battle *battle = &war.battle;
    if (!battle->ai_advance_x && !battle->ai_advance_y) {
        const ai_legion *closest = 0;
        int min_distance = INT_MAX;
        for (int i = 0; i < side->num_legions; i++) {
            const ai_legion *legion = &side->legions[i];
            int distance = war_battle_distance_to_objective(legion->x, legion->y);
            if (legion->can_act && distance < min_distance) {
                min_distance = distance;
                closest = legion;
            }
        }
        if (!closest) {
            return;
        }
        battle->ai_advance_x = closest->x;
        battle->ai_advance_y = closest->y;
    }
    battle->ai_advance_ticks += TICKS_BETWEEN_DECISIONS;
    if (!is_group_together(side) && battle->ai_advance_ticks < TICKS_TO_WAIT_FOR_OTHERS) {
        return;
    }
    map_point goal;
    map_point path[ADVANCE_STEPS];
    if (!find_place_at_objective(1, &goal)) {
        return;
    }
    int length = find_path(battle->ai_advance_x, battle->ai_advance_y, goal.x, goal.y, path, ADVANCE_STEPS);
    // the last one may be a wall. Behind it there is a place
    for (int i = length - 1; i >= 0; i--) {
        if (war_can_stand_at(path[i].x, path[i].y, 1)) {
            battle->ai_advance_x = path[i].x;
            battle->ai_advance_y = path[i].y;
            battle->ai_advance_ticks = 0;
            return;
        }
    }
    if (length) {
        // thick walls: the place is what has to be broken
        battle->ai_advance_x = path[length - 1].x;
        battle->ai_advance_y = path[length - 1].y;
        battle->ai_advance_ticks = 0;
    }
}

static void attack(ai_side *own, const ai_side *enemies)
{
    if (own->strength > war.battle.ai_strength) {
        war.battle.ai_strength = own->strength;
    }
    if (own->strength * 4 < war.battle.ai_strength && own->strength * 3 < enemies->strength) {
        war_battle_retreat_all();
        return;
    }
    choose_next_advance(own);

    int is_at_objective =
        war_battle_distance_to_objective(war.battle.ai_advance_x, war.battle.ai_advance_y) <= 5;
    int index = 0;
    for (int ranged = 0; ranged <= 1; ranged++) {
        for (int i = 0; i < own->num_legions; i++) {
            ai_legion *legion = &own->legions[i];
            if (!legion->can_act || is_ranged(legion->m) != ranged) {
                continue;
            }
            int x = war.battle.ai_advance_x;
            int y = war.battle.ai_advance_y;
            const ai_legion *enemy = find_closest(enemies, legion->x, legion->y, ATTACK_ENGAGE_DISTANCE, 0);
            if (enemy) {
                engage(legion, enemy, 1);
                index++;
                continue;
            }
            get_place_in_group(index++, &x, &y);
            map_point place;
            if (!find_open_place(x, y, 3, 1, &place)) {
                place = (map_point) { war.battle.ai_advance_x, war.battle.ai_advance_y };
            }
            int line = get_line(legion->m, place.x, place.y, war.battle.objective_x, war.battle.objective_y);
            if (is_at_objective && war_can_use_layout(legion->m->id, FORMATION_COLUMN)) {
                line = FORMATION_COLUMN; // under the missiles of the towers while they wait
            }
            order_move(legion, place.x, place.y, line);
        }
    }
}

/* Defense */

/** Behind the walls that the attackers will find in their way, or halfway if there are none */
static void choose_defense(void)
{
    static map_point path[GRID_SIZE * 4];
    const map_tile *entry = city_map_entry_point();
    map_point goal;
    if (!find_place_at_objective(0, &goal)) {
        goal = (map_point) { war.battle.objective_x, war.battle.objective_y };
    }
    int length = find_path(goal.x, goal.y, entry->x, entry->y, path, GRID_SIZE * 4);
    int position = length / 2 < 25 ? length / 2 : 25;
    for (int i = 0; i < length; i++) {
        int terrain = terrain_land_noncitizen.items[map_grid_offset(path[i].x, path[i].y)];
        if (terrain == NONCITIZEN_3_WALL || terrain == NONCITIZEN_4_GATEHOUSE) {
            position = i > 5 ? i - 5 : 0;
            break;
        }
    }
    map_point place = length ? path[position] : goal;
    if (!find_open_place(place.x, place.y, 5, 0, &place)) {
        place = goal;
    }
    war.battle.ai_defense_x = place.x;
    war.battle.ai_defense_y = place.y;
}

typedef struct {
    int x;
    int y;
    int layout;
    int distance; /**< How far from there it goes for the enemies */
} defense_post;

/** The place that the governor chose, or the closest one if something was built there. @return 0 if it cannot be there */
static int get_rally_place(const ai_legion *legion, const war_rally_point *rally, map_point *place)
{
    *place = (map_point) { rally->x, rally->y };
    if (!war_can_stand_at(place->x, place->y, 0) && !find_open_place(rally->x, rally->y, 4, 0, place)) {
        return 0;
    }
    const war_participant *participant = legion->participant;
    if ((participant->ai_order == ORDER_MOVE && participant->ai_x == place->x && participant->ai_y == place->y) ||
        (legion->x == place->x && legion->y == place->y)) {
        return 1;
    }
    map_routing_calculate_distances(legion->x, legion->y);
    return map_routing_distance(map_grid_offset(place->x, place->y)) > 0;
}

static int get_post(const ai_legion *legion, int index, int doctrine, defense_post *post)
{
    const war_rally_point *rally = war_find_rally_point(legion->m->id);
    post->distance = doctrine == SIM_DOCTRINE_AGGRESSIVE_SALLY ? GRID_SIZE :
        doctrine == SIM_DOCTRINE_HOLD_CENTER ? CENTER_ENGAGE_DISTANCE : GATE_ENGAGE_DISTANCE;
    map_point place;
    if (rally && get_rally_place(legion, rally, &place)) {
        post->x = place.x;
        post->y = place.y;
        post->layout = rally->layout == FORMATION_MOP_UP ? FORMATION_DOUBLE_LINE_1 : rally->layout;
        return 1;
    }
    place = (map_point) { war.battle.ai_defense_x, war.battle.ai_defense_y };
    // with the gates to defend, one of every three stays in the center
    if ((doctrine != SIM_DOCTRINE_DEFEND_GATES || index % 3 == 2) && !find_place_at_objective(0, &place)) {
        return 0;
    }
    get_place_in_group(doctrine == SIM_DOCTRINE_DEFEND_GATES ? index / 3 * 2 + index % 3 % 2 : index,
        &place.x, &place.y);
    if (!find_open_place(place.x, place.y, 4, 0, &place)) {
        return 0;
    }
    post->x = place.x;
    post->y = place.y;
    const map_tile *entry = city_map_entry_point();
    post->layout = get_line(legion->m, place.x, place.y, entry->x, entry->y);
    return 1;
}

static void defend(ai_side *own, const ai_side *enemies)
{
    if (!war.battle.ai_defense_x && !war.battle.ai_defense_y) {
        choose_defense();
    }
    int doctrine = war.doctrine;
    if (doctrine == SIM_DOCTRINE_AGGRESSIVE_SALLY && own->strength * 2 < enemies->strength) {
        doctrine = SIM_DOCTRINE_HOLD_CENTER; // outside they would only die
    }
    int center = war.battle.objective_size / 2;
    int x_center = war.battle.objective_x + center;
    int y_center = war.battle.objective_y + center;
    const ai_legion *closest_to_center =
        find_closest(enemies, x_center, y_center, OBJECTIVE_ALARM_DISTANCE + center, 1);

    int index = 0;
    for (int i = 0; i < own->num_legions; i++) {
        ai_legion *legion = &own->legions[i];
        if (!legion->can_act) {
            legion->participant->ai_order = ORDER_REST;
            continue;
        }
        defense_post post;
        if (!get_post(legion, index++, doctrine, &post)) {
            continue;
        }
        if (legion->participant->ai_order == ORDER_REST && legion->m->morale < MIN_MORALE_TO_FIGHT_AGAIN &&
            !closest_to_center) {
            continue;
        }
        // the walls and the towers do their work as long as nobody goes out to fight in front of them
        int stays_inside = doctrine != SIM_DOCTRINE_AGGRESSIVE_SALLY;
        const ai_legion *enemy = find_closest(enemies, legion->x, legion->y, SELF_DEFENSE_DISTANCE, stays_inside);
        if (!enemy) {
            enemy = closest_to_center ? closest_to_center :
                find_closest(enemies, post.x, post.y, post.distance, stays_inside);
        }
        if (enemy) {
            engage(legion, enemy, 0);
            continue;
        }
        if (legion->m->missile_attack_timeout && war_can_use_layout(legion->m->id, FORMATION_COLUMN)) {
            post.layout = FORMATION_COLUMN;
        }
        order_move(legion, post.x, post.y, post.layout);
    }
}

void war_ai_update(void)
{
    int step = war.battle.ticks % TICKS_BETWEEN_DECISIONS;
    int is_attacker = step == 10;
    if (!is_attacker && step != 35) {
        return;
    }
    if ((is_attacker ? war.battle.attacker_control : war.battle.city_control) != SIM_CONTROL_AI) {
        return;
    }
    static ai_side own;
    static ai_side enemies;
    formation_calculate_figures();
    look_at_side(is_attacker ? SIM_FACTION_ATTACKER : SIM_FACTION_CITY, &own);
    look_at_side(is_attacker ? SIM_FACTION_CITY : SIM_FACTION_ATTACKER, &enemies);
    if (is_attacker) {
        attack(&own, &enemies);
    } else {
        defend(&own, &enemies);
    }
}
