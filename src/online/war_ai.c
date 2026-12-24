#include "war.h"

#include "building/building.h"
#include "city/map.h"
#include "core/calc.h"
#include "figure/movement.h"
#include "map/grid.h"
#include "map/routing.h"
#include "map/routing_data.h"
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
#define TICKS_TO_WAIT_FOR_OTHERS 600
#define TICKS_TO_WAIT_IN_ASSAULT 200
#define TICKS_UNTIL_STUCK 2000

/** With an enemy in front of them they form up for so long, and then all of them go for him */
#define TICKS_TO_FORM 500

/** Tiles between the towers and those who prepare the assault, and between the wall and those who shoot meanwhile */
#define ASSAULT_DISTANCE 3
#define COVER_DISTANCE 7

/** For how long the others wait for the legions that ran away, and how many times */
#define MAX_TICKS_TO_REGROUP 1500
#define MAX_REGROUPS 2

/** They only wait for them if those who are left have less than this percentage of the strength of the enemies */
#define STRENGTH_TO_GO_ON 70

/** Tiles that a legion walks to help another one */
#define HELP_DISTANCE 30

/** Where the defenders expect the assault. They look at it again while the attackers are in front of the walls */
#define DISTANCE_BEHIND_WALL 8
#define TICKS_BETWEEN_DEFENSES 400

/** Distances in tiles at which a legion takes care of an enemy legion */
#define FOCUS_DISTANCE 22
#define GATE_ENGAGE_DISTANCE 13
#define CENTER_ENGAGE_DISTANCE 11
#define SELF_DEFENSE_DISTANCE 8
#define MARCH_DEFENSE_DISTANCE 2
#define OBJECTIVE_ALARM_DISTANCE 13

/** The defenders go out to drive away an army when they have this percentage of its strength */
#define STRENGTH_TO_SALLY 150

/** Soldiers that mop up look for enemies in 20 tiles */
#define MELEE_DISTANCE 18

#define MIN_MORALE_TO_FIGHT_AGAIN 35

/** Nobody goes further than this for a legion that broke */
#define DISTANCE_TO_BROKEN 5

/**
 * Whoever holds a place turns to the enemies when he is this close to it, goes for somebody who throws from this far and is
 * alone, and lets him go at this distance from him or from his place
 */
#define DISTANCE_TO_STAND_IN_LINE 3
#define THROWING_DISTANCE 13
#define DISTANCE_TO_LET_GO 14
#define DISTANCE_FROM_POST 25

/** After this time somebody who was sent to a place looks around, although he did not get there */
#define TICKS_TO_OBEY 1200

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
    int is_rallying; /**< It broke, but it will come back */
} ai_legion;

typedef struct {
    ai_legion legions[WAR_MAX_PARTICIPANTS];
    int num_legions;
    int strength; /**< Of those that can act */
    int rallying_strength;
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
        if (!m || war_side(participant->faction) != faction || !participant->alive || !m->num_figures) {
            continue;
        }
        ai_legion *legion = &side->legions[side->num_legions++];
        legion->m = m;
        legion->participant = participant;
        legion->x = m->x_home;
        legion->y = m->y_home;
        legion->strength = get_strength(m, participant->alive);
        legion->can_act = !m->in_distant_battle && !m->cursed_by_mars && !formation_has_low_morale(m);
        legion->is_rallying = !legion->can_act && !m->in_distant_battle && !m->cursed_by_mars &&
            war_battle_can_rally(participant);
        if (legion->can_act) {
            side->strength += legion->strength;
        } else if (legion->is_rallying) {
            side->rallying_strength += legion->strength;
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
        if (!legion->can_act && distance > DISTANCE_TO_BROKEN) {
            continue; // let them run
        }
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

/** Out of its fight. @return 0 if it does not fight, or cannot leave */
static int withdraw(const ai_legion *legion, int x, int y)
{
    war_withdrawal withdrawal;
    war_get_withdrawal(legion->m->id, &withdrawal);
    if (withdrawal.state == WAR_WITHDRAWAL_GOES_ON) {
        return 1;
    }
    if (withdrawal.state != WAR_WITHDRAWAL_READY || war_order_withdraw(legion->m, x, y) != SIM_OK) {
        return 0;
    }
    is_repeated(legion->participant, ORDER_MOVE, x, y);
    return 1;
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
    // nobody throws through a wall or a house
    int can_throw = is_ranged(legion->m) &&
        figure_movement_can_launch_cross_country_missile(legion->x, legion->y, enemy->x, enemy->y);
    if (can_throw && distance <= range) {
        if (legion->participant->ai_order != ORDER_ENGAGE) {
            legion->participant->ai_order = ORDER_ENGAGE;
            war_order_layout(legion->m, line);
            war_order_move(legion->m, legion->x, legion->y);
        }
        return;
    }
    int steps = is_ranged(legion->m) && (can_throw || distance > range) ? range - 1 : 2;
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

int war_find_place_at_objective(int is_invader, int index, map_point *place)
{
    int center = war.battle.objective_size / 2;
    if (!find_open_place(war.battle.objective_x + center, war.battle.objective_y + center, center + 4,
        is_invader, place)) {
        return 0;
    }
    if (index) {
        map_point other;
        int x = place->x;
        int y = place->y;
        get_place_in_group(index, &x, &y);
        if (find_open_place(x, y, 4, is_invader, &other)) {
            *place = other;
        }
    }
    return 1;
}

/* Attack */

static war_path siege_path;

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

static void set_advance(int x, int y)
{
    war.battle.ai_advance_x = x;
    war.battle.ai_advance_y = y;
    war.battle.ai_advance_ticks = 0;
    war.siege.ai_is_charging = 0;
}

static void start_advance(const ai_side *side)
{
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
    if (closest) {
        set_advance(closest->x, closest->y);
    }
}

/** They do not have to bring down anything to get there */
static int is_open_way(int x, int y)
{
    return map_routing_invader_has_open_way(war.battle.ai_advance_x, war.battle.ai_advance_y, x, y);
}

/** What they were bringing down is gone, or something else is */
static int has_breached(void)
{
    int grid_offset = map_grid_offset(war.siege.ai_breach_x, war.siege.ai_breach_y);
    return !war_path_is_obstacle(grid_offset) || !war_can_destroy(grid_offset) ||
        is_open_way(war.siege.ai_inside_x, war.siege.ai_inside_y);
}

/** On both sides of a wall it is dangerous to wait */
static int is_time_to_go_on(const ai_side *own)
{
    if (war_is_truce()) {
        return 0;
    }
    int patience = war.siege.ai_is_assault ? TICKS_TO_WAIT_IN_ASSAULT : TICKS_TO_WAIT_FOR_OTHERS;
    return war.battle.ai_advance_ticks >= patience || is_group_together(own);
}

static void choose_next_advance(const ai_side *own)
{
    war_battle *battle = &war.battle;
    battle->ai_advance_ticks += TICKS_BETWEEN_DECISIONS;
    if (war.siege.ai_breach_x) {
        if (!has_breached()) {
            return;
        }
        war.siege.ai_breach_x = 0;
        war.siege.ai_breach_y = 0;
    } else if (!is_time_to_go_on(own)) {
        return;
    }
    map_point goal;
    if (!war_find_place_at_objective(1, 0, &goal) ||
        !war_path_find(battle->ai_advance_x, battle->ai_advance_y, goal.x, goal.y, &siege_path)) {
        return;
    }
    int obstacle = 0;
    while (obstacle < siege_path.length && !siege_path.tiles[obstacle].is_obstacle) {
        obstacle++;
    }
    int has_wall = 0;
    int first_danger = siege_path.length;
    for (int i = siege_path.length - 1; i >= 0; i--) {
        has_wall |= siege_path.tiles[i].is_wall;
        first_danger = siege_path.tiles[i].danger ? i : first_danger;
    }
    if (!has_wall) {
        war.siege.ai_is_assault = 0;
    } else if (!war.siege.ai_is_assault) {
        // they gather where the towers do not reach them, and go for the wall all at the same time
        int stop = first_danger < obstacle ? first_danger : obstacle;
        if (stop > ASSAULT_DISTANCE) {
            stop = stop - ASSAULT_DISTANCE < ADVANCE_STEPS ? stop - ASSAULT_DISTANCE : ADVANCE_STEPS;
            set_advance(siege_path.tiles[stop - 1].x, siege_path.tiles[stop - 1].y);
            return;
        }
        war.siege.ai_is_assault = 1;
    }
    if (obstacle < siege_path.length && (war.siege.ai_is_assault || obstacle < ADVANCE_STEPS)) {
        int inside = obstacle;
        while (inside < siege_path.length - 1 && siege_path.tiles[inside].is_obstacle) {
            inside++;
        }
        const war_path_tile *behind = &siege_path.tiles[inside];
        if (is_open_way(behind->x, behind->y)) {
            set_advance(behind->x, behind->y);
            return;
        }
        // their standard goes to the other side, so that every soldier has to get through
        war.siege.ai_inside_x = behind->x;
        war.siege.ai_inside_y = behind->y;
        war.siege.ai_breach_x = siege_path.tiles[obstacle].x;
        war.siege.ai_breach_y = siege_path.tiles[obstacle].y;
        if (obstacle > COVER_DISTANCE) {
            const war_path_tile *cover = &siege_path.tiles[obstacle - COVER_DISTANCE];
            set_advance(cover->x, cover->y);
        }
        return;
    }
    int step = siege_path.length < ADVANCE_STEPS ? siege_path.length : ADVANCE_STEPS;
    set_advance(siege_path.tiles[step - 1].x, siege_path.tiles[step - 1].y);
}

/**
 * When too many ran away the others do not go on to die one by one: they wait for them where they gather
 * @return 1 while they wait
 */
static int is_regrouping(const ai_side *own, const ai_side *enemies)
{
    war_siege *siege = &war.siege;
    if (siege->ai_regroup_ticks) {
        siege->ai_regroup_ticks += TICKS_BETWEEN_DECISIONS;
        if (own->rallying_strength && siege->ai_regroup_ticks < MAX_TICKS_TO_REGROUP) {
            return 1;
        }
        siege->ai_regroup_ticks = 0;
        return 0;
    }
    if (!own->rallying_strength || siege->ai_num_regroups >= MAX_REGROUPS ||
        own->strength * 100 >= enemies->strength * STRENGTH_TO_GO_ON) {
        return 0;
    }
    for (int i = 0; i < own->num_legions; i++) {
        const ai_legion *legion = &own->legions[i];
        if (legion->is_rallying && war_has_refuge(legion->m->id)) {
            siege->ai_num_regroups++;
            siege->ai_regroup_ticks = TICKS_BETWEEN_DECISIONS;
            siege->ai_breach_x = 0;
            siege->ai_breach_y = 0;
            siege->ai_is_assault = 0;
            set_advance(legion->m->standard_x, legion->m->standard_y);
            return 1;
        }
    }
    return 0;
}

/** @return 1 if nobody has been fighting for so long that whoever they are looking at cannot be reached */
static int is_stuck(const ai_side *own)
{
    for (int i = 0; i < own->num_legions; i++) {
        if (own->legions[i].m->recent_fight || own->legions[i].m->missile_fired) {
            return 0;
        }
    }
    return war.battle.ai_advance_ticks > TICKS_UNTIL_STUCK;
}

static void attack(ai_side *own, const ai_side *enemies)
{
    int strength = own->strength + own->rallying_strength;
    if (strength > war.battle.ai_strength) {
        war.battle.ai_strength = strength;
    }
    if (strength * 4 < war.battle.ai_strength && strength * 3 < enemies->strength + enemies->rallying_strength) {
        war_battle_retreat_all();
        return;
    }
    if (!own->strength) {
        return; // nobody obeys now
    }
    if (!war.battle.ai_advance_x && !war.battle.ai_advance_y) {
        start_advance(own);
    }
    int is_waiting = is_regrouping(own, enemies);
    // all of them against the same one: that is how a battle is won
    const ai_legion *focus = is_waiting || war_is_truce() || is_stuck(own) ? 0 :
        find_closest(enemies, war.battle.ai_advance_x, war.battle.ai_advance_y, FOCUS_DISTANCE, 1);
    if (focus) {
        war.battle.ai_advance_ticks += TICKS_BETWEEN_DECISIONS;
        war.siege.ai_is_charging |= war.battle.ai_advance_ticks >= TICKS_TO_FORM || is_group_together(own);
    } else if (!is_waiting) {
        choose_next_advance(own);
    }

    int is_at_objective =
        war_battle_distance_to_objective(war.battle.ai_advance_x, war.battle.ai_advance_y) <= 5;
    int index = 0;
    for (int ranged = 0; ranged <= 1; ranged++) {
        for (int i = 0; i < own->num_legions; i++) {
            ai_legion *legion = &own->legions[i];
            if (!legion->can_act || is_ranged(legion->m) != ranged) {
                continue;
            }
            // too few to win: they do not stay in their fights until they are even fewer
            if (is_waiting && withdraw(legion, war.battle.ai_advance_x, war.battle.ai_advance_y)) {
                index++;
                continue;
            }
            const ai_legion *enemy = war_is_truce() ? 0 :
                find_closest(enemies, legion->x, legion->y, SELF_DEFENSE_DISTANCE, 1);
            if (!enemy && war.siege.ai_is_charging) {
                enemy = focus;
            }
            if (enemy) {
                engage(legion, enemy, 1);
                index++;
                continue;
            }
            if (war.siege.ai_breach_x && (!ranged || !index)) {
                order_move(legion, war.siege.ai_inside_x, war.siege.ai_inside_y,
                    get_line(legion->m, legion->x, legion->y, war.siege.ai_breach_x, war.siege.ai_breach_y));
                index++;
                continue;
            }
            int x = war.battle.ai_advance_x;
            int y = war.battle.ai_advance_y;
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

/** The enemies that are the closest to the city, or the road from Rome before they come */
static map_point get_origin_of_attack(const ai_side *enemies)
{
    const map_tile *entry = city_map_entry_point();
    map_point origin = { entry->x, entry->y };
    int min_distance = INT_MAX;
    for (int i = 0; i < enemies->num_legions; i++) {
        const ai_legion *enemy = &enemies->legions[i];
        int distance = war_battle_distance_to_objective(enemy->x, enemy->y);
        if (enemy->can_act && distance < min_distance) {
            min_distance = distance;
            origin = (map_point) { enemy->x, enemy->y };
        }
    }
    return origin;
}

/** Behind the walls that the attackers will find in their way, or halfway if there are none */
static void choose_defense(const ai_side *enemies)
{
    war.siege.ai_defense_ticks = war.battle.ticks;
    map_point goal;
    if (!war_find_place_at_objective(0, 0, &goal)) {
        goal = (map_point) { war.battle.objective_x, war.battle.objective_y };
    }
    map_point origin = get_origin_of_attack(enemies);
    int length = war_path_find(origin.x, origin.y, goal.x, goal.y, &siege_path);
    int position = length - 1 - (length / 2 < 25 ? length / 2 : 25);
    for (int i = length - 1; i >= 0; i--) {
        if (siege_path.tiles[i].is_wall) {
            position = i + DISTANCE_BEHIND_WALL < length ? i + DISTANCE_BEHIND_WALL : length - 1;
            break;
        }
    }
    map_point place = length ? (map_point) { siege_path.tiles[position].x, siege_path.tiles[position].y } : goal;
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
    if ((doctrine != SIM_DOCTRINE_DEFEND_GATES || index % 3 == 2) && !war_find_place_at_objective(0, 0, &place)) {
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

/**
 * Others of the own side may need help. Nobody leaves the walls for that
 * @param post Where the helper has to be
 * @return The enemy legion that they fight against, 0 if there is no fight close to the helper
 */
static const ai_legion *find_fight(const ai_side *own, const ai_side *enemies, const ai_legion *helper,
    const defense_post *post)
{
    const ai_legion *closest = 0;
    int min_distance = HELP_DISTANCE + 1;
    for (int i = 0; i < own->num_legions; i++) {
        const ai_legion *legion = &own->legions[i];
        int distance = calc_maximum_distance(helper->x, helper->y, legion->x, legion->y);
        if (legion == helper || !legion->m->recent_fight || distance >= min_distance) {
            continue;
        }
        const ai_legion *enemy = find_closest(enemies, legion->x, legion->y, SELF_DEFENSE_DISTANCE, 1);
        if (enemy && map_routing_invader_has_open_way(post->x, post->y, enemy->x, enemy->y)) {
            min_distance = distance;
            closest = enemy;
        }
    }
    return closest;
}

/* Legions that hold a place by themselves while their commander is somewhere else */

/** Nobody stands still under the missiles of somebody who is alone */
static const ai_legion *find_lonely_shooter(const ai_side *enemies, const ai_legion *legion)
{
    for (int i = 0; i < enemies->num_legions; i++) {
        const ai_legion *enemy = &enemies->legions[i];
        if (enemy->can_act && !is_ranged(enemy->m) &&
            calc_maximum_distance(enemy->x, enemy->y, legion->x, legion->y) <= DISTANCE_TO_LET_GO) {
            return 0;
        }
    }
    return is_ranged(legion->m) ? 0 : find_closest(enemies, legion->x, legion->y, THROWING_DISTANCE, 1);
}

static void start_action(int index, war_stance_action action)
{
    if (war.tactics.doing[index] != action) {
        war.tactics.doing[index] = action;
        war.tactics.doing_since[index] = war.battle.ticks;
    }
}

static void hold_place(const ai_side *enemies, ai_legion *legion, const defense_post *post, int is_invader)
{
    int index = (int) (legion->participant - war.battle.participants);
    int distance = calc_maximum_distance(legion->x, legion->y, post->x, post->y);
    int is_away = war.tactics.doing[index] == WAR_STANCE_ATTACKS;
    if (war.tactics.doing[index] == WAR_STANCE_OBEYS && distance > DISTANCE_TO_STAND_IN_LINE + 1 &&
        war.battle.ticks - war.tactics.doing_since[index] < TICKS_TO_OBEY) {
        return;
    }
    const ai_legion *enemy = 0;
    if (!war_is_truce() && (is_away ? distance <= DISTANCE_FROM_POST : legion->m->missile_attack_timeout)) {
        enemy = find_lonely_shooter(enemies, legion);
    }
    if (enemy) {
        start_action(index, WAR_STANCE_ATTACKS);
        engage(legion, enemy, is_invader);
        return;
    }
    start_action(index, WAR_STANCE_IN_PLACE);
    order_move(legion, post->x, post->y, post->layout);
    enemy = distance <= DISTANCE_TO_STAND_IN_LINE ? find_closest(enemies, legion->x, legion->y, GRID_SIZE, 0) : 0;
    if (enemy) {
        war_tactics_turn(legion->m, calc_missile_shooter_direction(legion->x, legion->y, enemy->x, enemy->y));
    }
}

static void defend(ai_side *own, const ai_side *enemies)
{
    if ((!war.battle.ai_defense_x && !war.battle.ai_defense_y) ||
        (war.siege.stage == WAR_STAGE_BREACH &&
        war.battle.ticks - war.siege.ai_defense_ticks >= TICKS_BETWEEN_DEFENSES)) {
        choose_defense(enemies);
    }
    int doctrine = war.doctrine;
    if (doctrine == SIM_DOCTRINE_AGGRESSIVE_SALLY && own->strength * 2 < enemies->strength) {
        doctrine = SIM_DOCTRINE_HOLD_CENTER; // outside they would only die
    }
    // a few who only annoy are driven away, also by those who have a place of their own
    int is_far_stronger = !war_is_truce() &&
        own->strength * 100 >= (enemies->strength + enemies->rallying_strength) * STRENGTH_TO_SALLY;
    if (is_far_stronger) {
        doctrine = SIM_DOCTRINE_AGGRESSIVE_SALLY;
    }
    map_point heart;
    const ai_legion *closest_to_center = war_find_place_at_objective(0, 0, &heart) ?
        find_closest(enemies, heart.x, heart.y, OBJECTIVE_ALARM_DISTANCE, 1) : 0;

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
        int slot = (int) (legion->participant - war.battle.participants);
        if (war.tactics.stance[slot] && !closest_to_center) {
            // so that it goes on from there if somebody takes the command
            war.tactics.post_x[slot] = post.x;
            war.tactics.post_y[slot] = post.y;
            war.tactics.post_layout[slot] = post.layout;
            hold_place(enemies, legion, &post, 0);
            continue;
        }
        // the walls and the towers do their work as long as nobody goes out to fight in front of them
        int stays_inside = doctrine != SIM_DOCTRINE_AGGRESSIVE_SALLY;
        // on the way to its place it only stops for whoever stops it: outside of the walls it would be alone
        int is_on_its_way = !legion->m->recent_fight &&
            calc_maximum_distance(legion->x, legion->y, post.x, post.y) > GATE_ENGAGE_DISTANCE;
        const ai_legion *enemy = war_is_truce() ? 0 : find_closest(enemies, legion->x, legion->y,
            is_on_its_way ? MARCH_DEFENSE_DISTANCE : SELF_DEFENSE_DISTANCE, stays_inside);
        // before anybody can fight only those who were told to go out leave their places
        if (!enemy && (!war_is_truce() || doctrine == SIM_DOCTRINE_AGGRESSIVE_SALLY)) {
            enemy = closest_to_center ? closest_to_center :
                find_closest(enemies, post.x, post.y, is_far_stronger ? GRID_SIZE : post.distance, stays_inside);
        }
        if (!enemy) {
            enemy = find_fight(own, enemies, legion, &post);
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

/** Of a side that somebody commands: only the legions that hold a place do anything by themselves */
static void hold_places(ai_side *own, const ai_side *enemies, int is_invader)
{
    for (int i = 0; i < own->num_legions; i++) {
        ai_legion *legion = &own->legions[i];
        int index = (int) (legion->participant - war.battle.participants);
        const war_tactics *tactics = &war.tactics;
        // after it broke it comes back to its place
        if (legion->can_act && tactics->stance[index] && tactics->post_x[index] &&
            tactics->post_layout[index] != FORMATION_MOP_UP) {
            defense_post post = { tactics->post_x[index], tactics->post_y[index], tactics->post_layout[index], 0 };
            hold_place(enemies, legion, &post, is_invader);
        }
    }
}

static int has_stances(int faction)
{
    for (int i = 0; i < war.battle.num_participants; i++) {
        if (war.tactics.stance[i] && war_side(war.battle.participants[i].faction) == faction) {
            return 1;
        }
    }
    return 0;
}

void war_ai_update(void)
{
    int step = war.battle.ticks % TICKS_BETWEEN_DECISIONS;
    int is_attacker = step == 10;
    if (!is_attacker && step != 35) {
        return;
    }
    int faction = is_attacker ? SIM_FACTION_ATTACKER : SIM_FACTION_CITY;
    int is_commanded = (is_attacker ? war.battle.attacker_control : war.battle.city_control) != SIM_CONTROL_AI;
    if (is_commanded && !has_stances(faction)) {
        return;
    }
    static ai_side own;
    static ai_side enemies;
    formation_calculate_figures();
    look_at_side(faction, &own);
    look_at_side(is_attacker ? SIM_FACTION_CITY : SIM_FACTION_ATTACKER, &enemies);
    if (is_commanded) {
        hold_places(&own, &enemies, is_attacker);
    } else if (is_attacker) {
        attack(&own, &enemies);
    } else {
        defend(&own, &enemies);
    }
}
