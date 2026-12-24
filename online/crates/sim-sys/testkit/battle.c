#include "testkit.h"

#include "building/building.h"
#include "building/construction.h"
#include "building/construction_building.h"
#include "building/properties.h"
#include "city/data_private.h"
#include "city/map.h"
#include "core/calc.h"
#include "figure/figure.h"
#include "figure/formation.h"
#include "figure/formation_legion.h"
#include "figure/properties.h"
#include "figuretype/soldier.h"
#include "map/building.h"
#include "map/figure.h"
#include "map/grid.h"
#include "map/point.h"
#include "map/road_network.h"
#include "map/routing_terrain.h"
#include "map/terrain.h"
#include "map/tiles.h"
#include "online/sim.h"
#include "online/sim_hash.h"
#include "online/war.h"
#include "online/war_internal.h"

#include <stddef.h>
#include <string.h>

#define MAX_LEGIONS_IN_WAR 12

/* What the tests of the war need: garrisons and walls of any size */

static int is_city_legion(int formation_id)
{
    const formation *m = formation_get(formation_id);
    return m->in_use == 1 && formation_is_city_legion(m);
}

static int set_garrison(const int32_t *types, int legions, int soldiers, int training, int morale)
{
    int total = 0;
    formation_calculate_figures();
    for (unsigned int i = 1; i < figure_count(); i++) {
        figure *f = figure_get(i);
        if (f->state && figure_is_legion(f) && !formation_get(f->formation_id)->in_distant_battle) {
            figure_delete(f);
        }
    }
    for (int id = 1; id < formation_count(); id++) {
        formation *m = formation_get(id);
        if (!is_city_legion(id) || m->in_distant_battle) {
            continue;
        }
        m->months_low_morale = 0;
        m->months_very_low_morale = 0;
        m->cursed_by_mars = 0;
        m->standard_x = m->x_home = m->x;
        m->standard_y = m->y_home = m->y;
        m->layout = FORMATION_DOUBLE_LINE_1;
        if (total >= legions) {
            continue;
        }
        if (types) {
            m->figure_type = types[total];
        }
        total++;
        m->has_military_training = training;
        m->morale = morale;
        for (int i = 0; i < soldiers; i++) {
            figure *f = figure_create(m->figure_type, m->x, m->y, DIR_0_TOP);
            f->formation_id = id;
            f->formation_at_rest = 1;
            f->action_state = FIGURE_ACTION_80_SOLDIER_AT_REST;
        }
    }
    formation_calculate_figures();
    return total;
}

int testkit_set_garrison(int legions, int soldiers, int training, int morale)
{
    return set_garrison(0, legions, soldiers, training, morale);
}

int testkit_set_garrison_of(const int32_t *types, int legions, int soldiers, int training, int morale)
{
    return set_garrison(types, legions, soldiers, training, morale);
}

static int place_wall_at(int x, int y)
{
    int grid_offset = map_grid_offset(x, y);
    if (!map_grid_is_inside(x, y, 1) || map_building_at(grid_offset) ||
        map_terrain_is(grid_offset, TERRAIN_WATER | TERRAIN_ROCK | TERRAIN_ELEVATION | TERRAIN_ACCESS_RAMP)) {
        return 0;
    }
    while (map_figure_at(grid_offset)) {
        figure_delete(figure_get(map_figure_at(grid_offset)));
    }
    map_terrain_remove(grid_offset, TERRAIN_CLEARABLE | TERRAIN_ROAD);
    return building_construction_place_wall(grid_offset);
}

/** Of the eight sides of the two squares of the wall, `side` & 1 is the outer square */
static void get_place(int x_center, int y_center, int distance, int side, int i, int *x, int *y)
{
    int d = distance + (side & 1);
    int is_first = side & 2;
    if (side < 4) {
        *x = x_center + i;
        *y = is_first ? y_center - d : y_center + d;
    } else {
        *x = is_first ? x_center - d : x_center + d;
        *y = y_center + i;
    }
}

static void demolish(int x, int y)
{
    int building_id = map_grid_is_inside(x, y, 1) ? map_building_at(map_grid_offset(x, y)) : 0;
    building *b = building_main(building_get(building_id));
    if (!building_id || b->type == BUILDING_SENATE || b->type == BUILDING_FORT_GROUND || building_is_fort(b->type)) {
        return;
    }
    for (int part = 0; part < 20 && b->id; part++) {
        b->state = BUILDING_STATE_DELETED_BY_PLAYER;
        b = building_next(b);
    }
}

static void man_tower(building *b)
{
    b->state = BUILDING_STATE_IN_USE;
    b->num_workers = 6;
    figure *sentry = figure_create(FIGURE_TOWER_SENTRY, b->x, b->y, DIR_0_TOP);
    sentry->building_id = b->id;
    sentry->action_state = FIGURE_ACTION_170_TOWER_SENTRY_AT_REST;
    b->figure_id = sentry->id;
    figure *ballista = figure_create(FIGURE_BALLISTA, b->x, b->y, DIR_0_TOP);
    ballista->building_id = b->id;
    ballista->action_state = FIGURE_ACTION_180_BALLISTA_CREATED;
    b->figure_id4 = ballista->id;
}

/** A road that goes through the wall, along the second row or column of the gate */
static int has_road_through(int x, int y, int is_vertical)
{
    for (int i = -1; i <= 2; i++) {
        if (!map_terrain_is(is_vertical ? map_grid_offset(x + 1, y + i) : map_grid_offset(x + i, y + 1), TERRAIN_ROAD)) {
            return 0;
        }
    }
    return 1;
}

/** The upper left corner of what stands on the wall, that has two tiles on each side */
static int place_on_wall(building_type type, int x_center, int y_center, int distance, int side, int i)
{
    static const int UPPER_LEFT_SIDE[4] = { 3, 0, 7, 4 };
    int x, y;
    get_place(x_center, y_center, distance, UPPER_LEFT_SIDE[side], i, &x, &y);
    if (!map_grid_is_inside(x - 1, y - 1, 4) || (type == BUILDING_GATEHOUSE && !has_road_through(x, y, side < 2))) {
        return 0;
    }
    if (!building_construction_place_building(type, x, y, 1)) {
        return 0;
    }
    building *b = building_get(map_building_at(map_grid_offset(x, y)));
    return b->type == type ? (int) b->id : 0;
}

static int is_far_from_others(const int8_t *has_tower, int i, int space)
{
    for (int other = i - space + 1; other < i + space; other++) {
        if (other >= 0 && has_tower[other]) {
            return 0;
        }
    }
    return 1;
}

int testkit_build_walls(int distance, int towers, int has_gates)
{
    const building *center = building_first_of_type(BUILDING_SENATE);
    if (!center) {
        return 0;
    }
    int x_center = center->x + center->size / 2;
    int y_center = center->y + center->size / 2;
    int x, y;
    for (int side = 0; side < 8; side++) {
        for (int i = -distance - 1; i <= distance + 1; i++) {
            get_place(x_center, y_center, distance, side, i, &x, &y);
            demolish(x, y);
        }
    }
    building_update_state();
    int last_gate[4] = { -GRID_SIZE, -GRID_SIZE, -GRID_SIZE, -GRID_SIZE };
    for (int side = 0; side < 4 && has_gates; side++) {
        for (int i = 1 - distance; i < distance - 1; i++) {
            if (i - last_gate[side] > 1 && place_on_wall(BUILDING_GATEHOUSE, x_center, y_center, distance, side, i)) {
                last_gate[side] = i;
            }
        }
    }
    int placed = 0;
    for (int side = 0; side < 8; side++) {
        for (int i = -distance - 1; i <= distance + 1; i++) {
            get_place(x_center, y_center, distance, side, i, &x, &y);
            placed += place_wall_at(x, y);
        }
    }
    int manned = 0;
    int8_t has_tower[4][2 * GRID_SIZE] = { 0 };
    // closer to each other where a fort or a rock takes the place of some
    for (int space = 6; space >= 3; space--) {
        for (int i = -distance; i <= distance && manned < towers; i++) {
            for (int side = 0; side < 4 && manned < towers; side++) {
                if (!is_far_from_others(has_tower[side], i + distance, space)) {
                    continue;
                }
                int id = place_on_wall(BUILDING_TOWER, x_center, y_center, distance, side, i);
                if (id) {
                    man_tower(building_get(id));
                    manned++;
                    has_tower[side][i + distance] = 1;
                }
            }
        }
    }
    map_tiles_update_all_walls();
    map_tiles_update_all_roads();
    map_routing_update_all();
    map_road_network_update();
    return placed ? manned + 1 : 0;
}

void testkit_dig_moat(int x_center, int y_center, int distance)
{
    int x, y;
    for (int is_empty = 0; is_empty < 2; is_empty++) {
        for (int side = 0; side < 8; side++) {
            for (int i = -distance - 1; i <= distance + 1; i++) {
                get_place(x_center, y_center, distance, side, i, &x, &y);
                if (!is_empty) {
                    demolish(x, y);
                } else if (map_grid_is_inside(x, y, 1) && !map_building_at(map_grid_offset(x, y))) {
                    map_terrain_set(map_grid_offset(x, y), TERRAIN_WATER);
                }
            }
        }
        building_update_state();
    }
    map_tiles_update_all_roads();
    map_routing_update_all();
    map_road_network_update();
}

int testkit_delete_fort(int formation_id)
{
    if (formation_id <= 0 || formation_id >= formation_count() || !is_city_legion(formation_id)) {
        return 0;
    }
    building *fort = building_get(formation_get(formation_id)->building_id);
    fort->state = BUILDING_STATE_DELETED_BY_PLAYER;
    building_next(fort)->state = BUILDING_STATE_DELETED_BY_PLAYER;
    return 1;
}

int testkit_count_foreigners(void)
{
    int total = 0;
    for (int id = 1; id < formation_count(); id++) {
        const formation *m = formation_get(id);
        total += m->in_use && (formation_is_invader(m) || formation_is_ally(m));
    }
    for (unsigned int i = 1; i < figure_count(); i++) {
        const figure *f = figure_get(i);
        int is_military = figure_is_legion(f) || f->type == FIGURE_FORT_STANDARD;
        // also a soldier whose legion is gone
        total += f->state && (f->faction_id == FIGURE_FACTION_INVADER || (is_military && !is_city_legion(f->formation_id)));
    }
    return total;
}

int testkit_count_resting(int formation_id)
{
    int total = 0;
    for (unsigned int i = 1; i < figure_count(); i++) {
        const figure *f = figure_get(i);
        total += f->state == FIGURE_STATE_ALIVE && figure_is_legion(f) && f->formation_id == formation_id &&
            f->action_state == FIGURE_ACTION_80_SOLDIER_AT_REST;
    }
    return total;
}

int testkit_look_at_legion(int formation_id, int32_t *out)
{
    const formation *m = formation_get(formation_id);
    int total = 0;
    memset(out, 0, 5 * sizeof(int32_t));
    for (unsigned int i = 1; i < figure_count(); i++) {
        const figure *f = figure_get(i);
        if (m->in_use == 1 && war_is_soldier_of(f, formation_id)) {
            out[0] += f->x;
            out[1] += f->y;
            out[2] += f->action_state == FIGURE_ACTION_150_ATTACK;
            out[4] += f->action_state == FIGURE_ACTION_84_SOLDIER_AT_STANDARD;
            total++;
        }
    }
    if (total) {
        out[0] /= total;
        out[1] /= total;
    }
    out[3] = m->direction;
    return total;
}

int testkit_count_manned_towers(void)
{
    int total = 0;
    for (const building *b = building_first_of_type(BUILDING_TOWER); b; b = b->next_of_type) {
        total += b->state == BUILDING_STATE_IN_USE && figure_get(b->figure_id)->type == FIGURE_TOWER_SENTRY &&
            figure_get(b->figure_id4)->type == FIGURE_BALLISTA;
    }
    return total;
}

int testkit_kill_soldiers(int is_invader)
{
    int total = 0;
    for (unsigned int i = 1; i < figure_count(); i++) {
        figure *f = figure_get(i);
        if (f->state == FIGURE_STATE_ALIVE && f->action_state != FIGURE_ACTION_149_CORPSE &&
            (is_invader ? figure_is_invader(f) : figure_is_legion(f))) {
            f->damage = figure_properties_for_type(f->type)->max_damage;
            f->action_state = FIGURE_ACTION_149_CORPSE;
            f->wait_ticks = 0;
            total++;
        }
    }
    return total;
}

int testkit_block_exit(void)
{
    const map_tile *exit = city_map_exit_point();
    int placed = 0;
    for (int dy = -2; dy <= 2; dy++) {
        for (int dx = -2; dx <= 2; dx++) {
            placed += place_wall_at(exit->x + dx, exit->y + dy);
        }
    }
    map_tiles_update_all_walls();
    map_routing_update_all();
    return placed;
}

void testkit_get_map_points(int32_t *points)
{
    points[0] = city_map_entry_point()->x;
    points[1] = city_map_entry_point()->y;
    points[2] = city_map_exit_point()->x;
    points[3] = city_map_exit_point()->y;
}

int testkit_strike(int days, int striker_id)
{
    int total = 0;
    for (building_type type = BUILDING_MARBLE_QUARRY; type <= BUILDING_POTTERY_WORKSHOP; type++) {
        for (building *b = building_first_of_type(type); b; b = b->next_of_type) {
            if (b->state == BUILDING_STATE_IN_USE && !b->strike_duration_days) {
                b->strike_duration_days = days;
                b->figure_id4 = striker_id ? striker_id : b->figure_id4;
                city_data.building.num_striking_industries++;
                total++;
            }
        }
    }
    return total;
}

/** With those that are in the middle of a fight */
static int is_native_at_war(const figure *f)
{
    return f->type == FIGURE_INDIGENOUS_NATIVE && f->state == FIGURE_STATE_ALIVE &&
        (f->action_state == FIGURE_ACTION_159_NATIVE_ATTACKING || (f->action_state == FIGURE_ACTION_150_ATTACK &&
            f->action_state_before_attack == FIGURE_ACTION_159_NATIVE_ATTACKING));
}

int testkit_count_natives_at_war(void)
{
    int total = 0;
    for (unsigned int id = 1; id < figure_count(); id++) {
        total += is_native_at_war(figure_get(id));
    }
    return total;
}

void testkit_pacify_natives(void)
{
    static const building_type HOMES[] = {
        BUILDING_NATIVE_HUT, BUILDING_NATIVE_HUT_ALT, BUILDING_NATIVE_HUT_ALT_2, BUILDING_NATIVE_MEETING,
        BUILDING_NATIVE_LARGE_HUT_ALT, BUILDING_NATIVE_LARGE_HUT_ALT_2, BUILDING_NATIVE_WATCHTOWER
    };
    for (size_t i = 0; i < sizeof(HOMES) / sizeof(HOMES[0]); i++) {
        for (building *b = building_first_of_type(HOMES[i]); b; b = b->next_of_type) {
            // one more every day, and with 100 they are angry
            b->sentiment.native_anger = INT8_MIN;
        }
    }
    city_data.military.native_attack_duration = 0;
    for (unsigned int id = 1; id < figure_count(); id++) {
        if (is_native_at_war(figure_get(id))) {
            figure_get(id)->state = FIGURE_STATE_DEAD;
        }
    }
}

int testkit_count_strikes(void)
{
    int total = 0;
    for (int id = 1; id < building_count(); id++) {
        total += building_get(id)->state == BUILDING_STATE_IN_USE && building_get(id)->strike_duration_days > 0;
    }
    return total;
}

int testkit_flee_at_border(int formation_id, int32_t *num_outside)
{
    formation *m = formation_get(formation_id);
    int total = 0;
    *num_outside = 0;
    for (unsigned int id = 1; id < figure_count(); id++) {
        figure *f = figure_get(id);
        if (f->state == FIGURE_STATE_ALIVE && figure_is_legion(f) && (int) f->formation_id == formation_id) {
            m->x = 1; // where the first soldiers are, says the game in every tick
            m->y = 1;
            m->layout = FORMATION_DOUBLE_LINE_1; // it has soldiers on all sides of that place
            f->formation_at_rest = 0;
            f->action_state = FIGURE_ACTION_148_FLEEING;
            figure_soldier_action(f);
            total++;
            *num_outside += !map_grid_is_inside(f->destination_x, f->destination_y, 1);
        }
    }
    return total;
}

void testkit_set_sentiment(int value)
{
    city_data.sentiment.value = value;
}

int testkit_get_figures(int type, int32_t *ids, int max)
{
    int total = 0;
    for (unsigned int i = 1; i < figure_count() && total < max; i++) {
        if (figure_get(i)->state == FIGURE_STATE_ALIVE && figure_get(i)->type == type) {
            ids[total++] = i;
        }
    }
    return total;
}

static int apply(int faction, int type, int argc, const int32_t *args)
{
    sim_input input = { .type = (uint16_t) type, .faction = (uint8_t) faction, .argc = (uint8_t) argc };
    memcpy(input.args, args, argc * sizeof(int32_t));
    return sim_apply(&input);
}

static void add_ally(int number, int slot, int by_road)
{
    int32_t args[] = {
        number, 8, slot, slot & 1 ? FIGURE_FORT_JAVELIN : FIGURE_FORT_LEGIONARY, 15, 16, 80, 1, SIM_FACTION_ALLY, by_road
    };
    apply(0, SIM_SYS_BATTLE_ADD_LEGION, 10, args);
}

static void begin_war(int number)
{
    static const int TYPES[] = {
        FIGURE_FORT_LEGIONARY, FIGURE_FORT_JAVELIN, FIGURE_FORT_INFANTRY, FIGURE_FORT_MOUNTED, FIGURE_FORT_ARCHER
    };
    int is_attacker_ai = number % 3 != 2;
    apply(SIM_FACTION_CITY, SIM_CMD_DEFENSE_DOCTRINE, 1, (int32_t[]) { number % 3 });
    apply(0, SIM_SYS_BATTLE_BEGIN, 6, (int32_t[]) { number, 8, 6000, 5 + number % 4 * 10, SIM_CONTROL_AI, is_attacker_ai });
    for (int i = 0; i < 3 + number % 5; i++) {
        int32_t args[] = { number, 8, i, TYPES[(number + i) % 5], 16 - i, 16, 90 - 3 * i, i & 1 };
        apply(0, SIM_SYS_BATTLE_ADD_LEGION, 8, args);
    }
    for (int i = 0; i < number % 3; i++) {
        add_ally(number, i, 0);
    }
}

/** When the computer does not command the attackers: straight to the objective, and from time to time out of a fight */
static void order_attack(const war_battle_info *battle)
{
    war_legion_info legions[MAX_LEGIONS_IN_WAR];
    int count = war_get_legions(SIM_FACTION_ATTACKER, legions, MAX_LEGIONS_IN_WAR);
    for (int i = 0; i < count; i++) {
        const formation *m = formation_get(legions[i].formation_id);
        if ((battle->ticks_left / 100 + i) % 5 == 0 && apply(SIM_FACTION_ATTACKER, SIM_CMD_LEGION_WITHDRAW, 3,
            (int32_t[]) { m->id, m->x, m->y }) == SIM_OK) {
            continue;
        }
        for (int j = 0; j < 9; j++) {
            int32_t args[] = {
                legions[i].formation_id, battle->objective_x + 3 + (i + j) % 3, battle->objective_y + 3 + (i + j) / 3
            };
            if (apply(SIM_FACTION_ATTACKER, SIM_CMD_LEGION_MOVE, 3, args) == SIM_OK) {
                break;
            }
        }
    }
}

static uint32_t read_size(const uint8_t *bytes)
{
    return bytes[0] | bytes[1] << 8 | bytes[2] << 16 | (uint32_t) bytes[3] << 24;
}

static size_t find_war_in_snapshot(const uint8_t *snapshot)
{
    enum { RULES = 20, SECTIONS_BEFORE = 2 };
    size_t start = RULES + sizeof(uint32_t) + read_size(snapshot + RULES);
    start += sizeof(uint32_t) + read_size(snapshot + start); // the saved game
    for (int i = 0; i < SECTIONS_BEFORE; i++) {
        start += read_size(snapshot + start); // which includes itself
    }
    return start;
}

static size_t remove_end_of_war(uint8_t *snapshot, size_t size, size_t removed)
{
    size_t start = find_war_in_snapshot(snapshot);
    uint32_t old_size = read_size(snapshot + start);
    uint32_t new_size = old_size - (uint32_t) removed;
    memmove(snapshot + start + new_size, snapshot + start + old_size, size - start - old_size);
    for (int i = 0; i < 4; i++) {
        snapshot[start + i] = (uint8_t) (new_size >> (8 * i));
    }
    size -= removed;
    sim_snapshot_write_checksum(snapshot, size);
    return size;
}

size_t testkit_remove_siege_from_snapshot(uint8_t *snapshot, size_t size)
{
    return remove_end_of_war(snapshot, size, sizeof(war_state) - offsetof(war_state, siege));
}

size_t testkit_remove_tactics_from_snapshot(uint8_t *snapshot, size_t size)
{
    return remove_end_of_war(snapshot, size, sizeof(war_state) - offsetof(war_state, tactics));
}

size_t testkit_remove_war_from_snapshot(uint8_t *snapshot, size_t size)
{
    size_t start = find_war_in_snapshot(snapshot);
    // and nothing of what came after the wars
    static const uint8_t EMPTY_SECTION[] = { sizeof(uint32_t), 0, 0, 0 }; // only its own size
    memcpy(snapshot + start, EMPTY_SECTION, sizeof(EMPTY_SECTION));
    size = start + sizeof(EMPTY_SECTION);
    sim_snapshot_write_checksum(snapshot, size);
    return size;
}

void testkit_wars_before_tick(uint32_t tick)
{
    static const uint32_t PERIOD = 2500;
    int number = 1 + (int) (tick / PERIOD);
    uint32_t step = tick % PERIOD;
    war_battle_info battle;
    if (step == 700 || step == 1900) {
        apply(0, SIM_SYS_SET_ABSENCE, 1, (int32_t[]) { step == 700 });
    }
    if (war_get_battle(&battle)) {
        if (battle.has_ended && step % 100 == 0) {
            apply(0, SIM_SYS_BATTLE_FINISH, 4, (int32_t[]) { battle.battle_lo, battle.battle_hi, 20, 10 });
        } else if (battle.attacker_control == SIM_CONTROL_HUMAN && step % 100 == 0) {
            order_attack(&battle);
        }
        if (step == 1700) {
            add_ally(battle.battle_lo, 5, 1);
        }
        return;
    }
    if (step == 50) {
        testkit_set_garrison(4, 16, 1, 80);
    } else if (step == 100) {
        for (int id = 1; id < formation_count(); id++) {
            if (is_city_legion(id) && formation_get(id)->num_figures) {
                apply(0, SIM_SYS_LEGION_DISPATCH, 3, (int32_t[]) { number, 9, id });
                break;
            }
        }
    } else if (step >= 400 && step % 50 == 0) {
        for (int i = 0; i < WAR_MAX_MARCHES; i++) {
            const war_march *march = &war.marches[i];
            if (march->state == WAR_MARCH_AWAY) {
                int32_t args[] = { march->ref_lo, march->ref_hi, march->formation_id, march->alive * 3 / 4, 60 };
                apply(0, SIM_SYS_LEGION_RETURN, 5, args);
            }
        }
    }
    if (step == 500) {
        begin_war(number);
    }
}

const char *testkit_describe_war_number(int number, int32_t *values)
{
    const char *name = 0;
    int usual, min, max;
    if (war_describe_number(number, &name, &usual, &min, &max)) {
        values[0] = usual;
        values[1] = min;
        values[2] = max;
    }
    return name;
}
