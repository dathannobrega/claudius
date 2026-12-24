#include "war.h"

#include "building/granary.h"
#include "building/properties.h"
#include "building/warehouse.h"
#include "city/finance.h"
#include "city/map.h"
#include "city/resource.h"
#include "core/calc.h"
#include "figure/combat.h"
#include "figure/formation_layout.h"
#include "figure/formation_legion.h"
#include "figure/route.h"
#include "game/resource.h"
#include "game/undo.h"
#include "map/building.h"
#include "map/grid.h"
#include "map/routing.h"
#include "map/routing_data.h"
#include "map/terrain.h"
#include "online/sim.h"
#include "online/war_internal.h"
#include "widget/sidebar/military.h"

#include <limits.h>
#include <stdlib.h>
#include <string.h>

#define TICKS_BETWEEN_CHECKS 10

/** The march was announced, but no legion was added */
#define MAX_PREPARING_TICKS 100

/** For how long nobody has to defend the city, when all the defenders ran away and when all of them died */
#define TICKS_UNTIL_BROKEN_GARRISON_LOSES 1200
#define TICKS_UNTIL_DEAD_GARRISON_LOSES 200

#define OBJECTIVE_RADIUS 6
/** Two minutes: whoever defends has time to see it and to come back */
#define CAPTURE_TICKS 2400
#define SOLDIERS_TO_CAPTURE 4

/** Courage comes back with these ticks between one time and the next. The months do not pass during a siege */
#define TICKS_BETWEEN_MORALE_RECOVERY 400

/*
 * A legion breaks with WAR_BREAKING_MORALE, when about half of it is dead, and runs behind its own lines. There it recovers
 * as long as nobody follows it, and with this courage it comes back, if enough are left
 */
#define TICKS_BETWEEN_RALLYING 100
#define RALLYING_MORALE 8
#define RALLIED_MORALE 55
#define MORALE_AFTER_RALLYING 65
#define MIN_SOLDIERS_TO_RALLY 4

/** What the others of its side lose and those of the other side win when a legion breaks */
#define MORALE_SHARED 3

/** Soldiers of both sides and whoever else fights in a city */
#define MAX_FIGURES_IN_FIGHT 2000

/** Distances in tiles. To the enemies, for a place to run to, and at which one has to leave it again */
#define SAFE_DISTANCE 20
#define UNSAFE_DISTANCE 10

/** Distances in tiles of the attackers to a wall and to the defenders or the objective, for the stage of the battle */
#define DISTANCE_TO_BREACH 12
#define DISTANCE_TO_FIGHT 16
#define DISTANCE_IN_STREETS 25

#define MORALE_AFTER_BATTLE 50

/** Nobody works on the wall any more */
#define TICKS_TO_FORGET_WALL 200

#define MAX_DURATION 1000000

/* What the last check found. Not saved: it is always calculated before it is used */
typedef struct {
    int invaders; /**< In the city */
    int fighting_invaders; /**< Not running away */
    int escaped_invaders;
    int defenders;
    int fighting_defenders;
    int invaders_at_objective;
    int defenders_at_objective;
    int can_defenders_rally;
} battle_count;

int war_in_battle(void)
{
    return war.battle.phase != WAR_PHASE_NONE;
}

int war_is_fighting(void)
{
    return war.battle.phase == WAR_PHASE_FIGHTING;
}

war_participant *war_battle_get_participant(int formation_id)
{
    for (int i = 0; formation_id && i < war.battle.num_participants; i++) {
        if (war.battle.participants[i].formation_id == formation_id) {
            return &war.battle.participants[i];
        }
    }
    return 0;
}

static int distance_to_range(int value, int min, int size)
{
    if (value < min) {
        return min - value;
    }
    return value >= min + size ? value - (min + size - 1) : 0;
}

int war_battle_distance_to_objective(int x, int y)
{
    int dx = distance_to_range(x, war.battle.objective_x, war.battle.objective_size);
    int dy = distance_to_range(y, war.battle.objective_y, war.battle.objective_size);
    return dx > dy ? dx : dy;
}

int war_can_stand_at(int x, int y, int is_invader)
{
    if (!map_grid_is_inside(x, y, 1)) {
        return 0;
    }
    int grid_offset = map_grid_offset(x, y);
    return is_invader ? terrain_land_noncitizen.items[grid_offset] == NONCITIZEN_0_PASSABLE :
        terrain_land_citizen.items[grid_offset] >= CITIZEN_0_ROAD;
}

/* Damage */

static int is_fortification(building_type type)
{
    switch (type) {
        case BUILDING_WALL:
        case BUILDING_GATEHOUSE:
        case BUILDING_TOWER:
        case BUILDING_PALISADE:
        case BUILDING_PALISADE_GATE:
        case BUILDING_WATCHTOWER:
            return 1;
        default:
            return 0;
    }
}

static int is_native(building_type type)
{
    return type == BUILDING_NATIVE_HUT || type == BUILDING_NATIVE_MEETING || type == BUILDING_NATIVE_CROPS ||
        (type >= BUILDING_NATIVE_HUT_ALT && type <= BUILDING_NATIVE_PALISADE);
}

/** Buildings of the damage report: neither what is there to be attacked nor what cannot be destroyed */
static int is_counted(const building *b)
{
    return (b->state == BUILDING_STATE_IN_USE || b->state == BUILDING_STATE_MOTHBALLED) &&
        !b->prev_part_building_id && !building_properties_for_type(b->type)->shared &&
        !is_fortification(b->type) && !building_is_fort(b->type) && b->type != BUILDING_FORT_GROUND &&
        b->type != BUILDING_BURNING_RUIN && b->type != BUILDING_HOUSE_VACANT_LOT && !is_native(b->type);
}

static int can_lose_another_building(void)
{
    return (int64_t) (war.battle.buildings_destroyed + 1) * 100 <=
        (int64_t) war.battle.damage_cap * war.battle.buildings_before;
}

int war_can_destroy(int grid_offset)
{
    if (!war_in_battle()) {
        return 1;
    }
    if (!war_is_fighting()) {
        return 0;
    }
    int building_id = map_building_at(grid_offset);
    return !building_id || !is_counted(building_main(building_get(building_id))) || can_lose_another_building();
}

int war_can_burn(building *b)
{
    return !war_is_fighting() || !is_counted(building_main(b)) || can_lose_another_building();
}

void war_building_destroyed(building *b)
{
    if (war_is_fighting() && is_counted(building_main(b))) {
        war.battle.buildings_destroyed++;
    }
}

/* Objective */

static void get_center_of_population(int *x_center, int *y_center)
{
    int64_t x = 0;
    int64_t y = 0;
    int64_t people = 0;
    for (int id = 1; id < building_count(); id++) {
        const building *b = building_get(id);
        if (b->state == BUILDING_STATE_IN_USE && b->house_size && b->house_population > 0) {
            x += (int64_t) b->x * b->house_population;
            y += (int64_t) b->y * b->house_population;
            people += b->house_population;
        }
    }
    *x_center = people ? (int) (x / people) : map_grid_width() / 2;
    *y_center = people ? (int) (y / people) : map_grid_height() / 2;
}

/** Only of those that the attackers can reach: a city without its bridge would be safe for ever */
static const building *get_central_building(building_type type)
{
    const map_tile *entry = city_map_entry_point();
    int x, y;
    get_center_of_population(&x, &y);
    const building *best = 0;
    int best_distance = INT_MAX;
    for (int id = 1; id < building_count(); id++) {
        const building *b = building_get(id);
        if (!is_counted(b) || (type != BUILDING_ANY && b->type != type)) {
            continue;
        }
        int distance = calc_maximum_distance(x, y, b->x, b->y);
        if (distance < best_distance && map_routing_invader_may_reach(entry->x, entry->y, b->x, b->y)) {
            best_distance = distance;
            best = b;
        }
    }
    return best;
}

static void choose_objective(void)
{
    static const building_type CENTERS[] = {
        BUILDING_SENATE, BUILDING_FORUM, BUILDING_GOVERNORS_PALACE, BUILDING_GOVERNORS_VILLA, BUILDING_GOVERNORS_HOUSE,
        BUILDING_ANY
    };
    const building *b = 0;
    for (unsigned int i = 0; i < sizeof(CENTERS) / sizeof(CENTERS[0]) && !b; i++) {
        b = get_central_building(CENTERS[i]);
    }
    if (b) {
        war.battle.objective_x = b->x;
        war.battle.objective_y = b->y;
        war.battle.objective_size = calc_bound(b->size, 1, 10);
    } else {
        // nothing was built yet, or the city cut itself off. Then whoever holds its road wins
        const map_tile *entry = city_map_entry_point();
        war.battle.objective_x = entry->x;
        war.battle.objective_y = entry->y;
        war.battle.objective_size = 1;
    }
}

/* Beginning */

static war_participant *add_participant(formation *m, int id, int soldiers)
{
    if (war.battle.num_participants >= WAR_MAX_PARTICIPANTS) {
        return 0;
    }
    war_participant *participant = &war.battle.participants[war.battle.num_participants++];
    *participant = (war_participant) {
        .faction = m->faction_id, .id = id, .formation_id = m->id, .figure_type = m->figure_type,
        .initial = soldiers, .alive = soldiers, .morale = m->morale, .ai_x = m->x, .ai_y = m->y
    };
    war_tactics_legion_added(participant);
    return participant;
}

int war_battle_begin(const sim_input *input)
{
    const int32_t *args = input->args;
    if (input->argc < 6 || !SIM_REF(args[0], args[1]) || args[2] <= 0 || args[2] > MAX_DURATION ||
        args[3] < 0 || args[3] > 100 || args[4] < 0 || args[4] > 1 || args[5] < 0 || args[5] > 1) {
        return SIM_ERR_BAD_ARGS;
    }
    if (war_was_ref_used(args[0], args[1], WAR_REF_BATTLE_BEGIN)) {
        return SIM_ERR_DUPLICATE_REF;
    }
    if (war_in_battle()) {
        return SIM_ERR_NOT_ALLOWED;
    }
    war_remember_ref(args[0], args[1], WAR_REF_BATTLE_BEGIN);
    game_undo_disable();

    memset(&war.battle, 0, sizeof(war.battle));
    memset(&war.siege, 0, sizeof(war.siege));
    memset(&war.tactics, 0, sizeof(war.tactics));
    war_reset_numbers();
    war.battle.ref_lo = args[0];
    war.battle.ref_hi = args[1];
    war.battle.duration = args[2];
    war.battle.damage_cap = args[3];
    war.battle.city_control = args[4];
    war.battle.attacker_control = args[5];
    war.battle.phase = WAR_PHASE_PREPARING;
    for (int id = 1; id < building_count(); id++) {
        war.battle.buildings_before += is_counted(building_get(id));
    }
    choose_objective();

    formation_calculate_figures();
    for (int id = 1; id < formation_count(); id++) {
        formation *m = war_get_legion(id);
        if (!m || !formation_is_city_legion(m)) {
            continue;
        }
        m->legion_recruit_type = LEGION_RECRUIT_NONE; // from now on nobody replaces the fallen
        int soldiers = formation_legion_count_alive_soldiers(id);
        if (soldiers > 0 && !war_march_is_leaving(id) && m->in_distant_battle != LEGION_IN_DISTANT_BATTLE) {
            add_participant(m, id, soldiers);
            war.battle.had_garrison = 1;
        }
    }
    return SIM_OK;
}

static int is_free_for_camp(int x, int y)
{
    for (int i = 0; i < war.battle.num_participants; i++) {
        const war_participant *participant = &war.battle.participants[i];
        if (participant->faction != SIM_FACTION_CITY) {
            const formation *m = formation_get(participant->formation_id);
            if (abs(m->x - x) < 9 && abs(m->y - y) < 5) {
                return 0;
            }
        }
    }
    return 1;
}

/** As close as possible to the tile, with space for the legion */
static int find_camp(int is_invader, int x_center, int y_center, int *x_camp, int *y_camp)
{
    int best_score = INT_MAX;
    map_routing_calculate_distances(x_center, y_center);
    for (int y = 0; y < map_grid_height(); y++) {
        for (int x = 0; x < map_grid_width(); x++) {
            int score = map_routing_distance(map_grid_offset(x, y));
            if (score <= 0 || score >= best_score || !war_can_stand_at(x, y, is_invader) || !is_free_for_camp(x, y)) {
                continue;
            }
            for (int dy = -1; dy <= 3; dy++) {
                for (int dx = -4; dx <= 3; dx++) {
                    score += !war_can_stand_at(x + dx, y + dy, is_invader);
                }
            }
            if (score < best_score) {
                best_score = score;
                *x_camp = x;
                *y_camp = y;
            }
        }
    }
    return best_score != INT_MAX;
}

/** Those of an ally are soldiers of the city as any other: only their legion tells where they come from */
static void give_to_legion(figure *f, const formation *m)
{
    if (formation_is_invader(m)) {
        f->faction_id = FIGURE_FACTION_INVADER;
        f->is_friendly = 0;
    }
    f->formation_id = m->id;
}

static void create_soldier(const formation *m, int index)
{
    int x = m->x + formation_layout_position_x(m->layout, index);
    int y = m->y + formation_layout_position_y(m->layout, index);
    if (!war_can_stand_at(x, y, formation_is_invader(m))) {
        x = m->x;
        y = m->y;
    }
    figure *f = figure_create(m->figure_type, x, y, DIR_0_TOP);
    if (f->id) {
        give_to_legion(f, m);
        f->action_state = FIGURE_ACTION_83_SOLDIER_GOING_TO_STANDARD;
    }
}

static int is_soldier_type(int type)
{
    return type == FIGURE_FORT_LEGIONARY || type == FIGURE_FORT_JAVELIN || type == FIGURE_FORT_MOUNTED ||
        type == FIGURE_FORT_INFANTRY || type == FIGURE_FORT_ARCHER;
}

static int is_battle(const int32_t *ref)
{
    return war_in_battle() && war.battle.ref_lo == ref[0] && war.battle.ref_hi == ref[1];
}

static int can_add_legion(int faction, int slot)
{
    int total = 0;
    for (int i = 0; i < war.battle.num_participants; i++) {
        const war_participant *participant = &war.battle.participants[i];
        if (participant->faction == faction) {
            if (participant->id == slot) {
                return SIM_ERR_DUPLICATE_REF;
            }
            total++;
        }
    }
    return total < (faction == SIM_FACTION_ALLY ? WAR_MAX_ALLIES : WAR_MAX_ATTACKERS) &&
        war.battle.num_participants < WAR_MAX_PARTICIPANTS ? SIM_OK : SIM_ERR_REJECTED;
}

static int is_enemy_near(int side, int x, int y, int distance);

/**
 * Those who were in the city when the siege began are near its heart. The others come by the road that does not lead to Rome,
 * where the invaders are, unless these are there as well
 */
static int find_place_for_ally(int by_road, int *x, int *y)
{
    const map_tile *exit = city_map_exit_point();
    map_point heart;
    if (!war_find_place_at_objective(0, 0, &heart)) {
        return find_camp(0, exit->x, exit->y, x, y);
    }
    if (by_road) {
        map_routing_calculate_distances(heart.x, heart.y);
        if (map_routing_distance(map_grid_offset(exit->x, exit->y)) > 0 &&
            !is_enemy_near(SIM_FACTION_CITY, exit->x, exit->y, SAFE_DISTANCE) && find_camp(0, exit->x, exit->y, x, y)) {
            return 1;
        }
    }
    return find_camp(0, heart.x, heart.y, x, y);
}

static int find_place_for_legion(int faction, int by_road, int *x, int *y)
{
    if (faction == SIM_FACTION_ALLY) {
        return find_place_for_ally(by_road, x, y);
    }
    const map_tile *entry = city_map_entry_point();
    return find_camp(1, entry->x, entry->y, x, y);
}

int war_battle_add_legion(const sim_input *input)
{
    const int32_t *args = input->args;
    if (input->argc < 8 || !is_battle(args)) {
        return SIM_ERR_BAD_ARGS;
    }
    int slot = args[2];
    int type = args[3];
    int alive = args[4];
    int max = args[5];
    int morale = args[6];
    int training = args[7];
    int faction = input->argc > 8 ? args[8] : SIM_FACTION_ATTACKER;
    int by_road = input->argc > 9 ? args[9] : 0;
    if (slot < 0 || !is_soldier_type(type) || max > MAX_FORMATION_FIGURES || alive <= 0 || alive > max ||
        morale < 0 || morale > 100 || training < 0 || training > 1 ||
        (faction != SIM_FACTION_ATTACKER && faction != SIM_FACTION_ALLY) || by_road < 0 || by_road > 1) {
        return SIM_ERR_BAD_ARGS;
    }
    if (war.battle.phase == WAR_PHASE_ENDED) {
        return SIM_ERR_REJECTED;
    }
    int result = can_add_legion(faction, slot);
    if (result != SIM_OK) {
        return result;
    }
    int x, y;
    formation *m = find_place_for_legion(faction, by_road, &x, &y) ?
        formation_create_foreign_legion(faction, type, x, y) : 0;
    if (!m) {
        return SIM_ERR_REJECTED;
    }
    m->max_figures = max;
    m->has_military_training = training;
    m->morale = morale;
    if (faction == SIM_FACTION_ALLY) {
        formation_join_mess_hall(m);
    }
    formation_change_morale(m, 0); // not more than its maximum
    m->legion_id = 1 + slot % MAX_LEGIONS;
    m->legion_flag_id = widget_sidebar_military_get_standard_image(m->legion_id);
    m->legion_name_id = widget_sidebar_military_get_legion_name_id(m->legion_id);
    m->legion_name_group = widget_sidebar_military_get_legion_name_group(m->legion_id);

    if (faction == SIM_FACTION_ATTACKER) {
        war.battle.phase = WAR_PHASE_FIGHTING;
    }
    for (int i = 0; i < alive; i++) {
        create_soldier(m, i);
    }
    figure *standard = figure_create(FIGURE_FORT_STANDARD, 0, 0, DIR_0_TOP);
    if (standard->id) {
        give_to_legion(standard, m);
        m->standard_figure_id = standard->id;
    }
    formation_calculate_figures();
    add_participant(m, slot, m->num_figures);
    return SIM_OK;
}

int war_battle_control(const sim_input *input)
{
    const int32_t *args = input->args;
    if (input->argc < 2 || args[1] < SIM_CONTROL_HUMAN || args[1] > SIM_CONTROL_AI ||
        (args[0] != SIM_FACTION_CITY && args[0] != SIM_FACTION_ATTACKER)) {
        return SIM_ERR_BAD_ARGS;
    }
    if (!war_in_battle()) {
        return SIM_ERR_NOT_ALLOWED;
    }
    if (args[0] == SIM_FACTION_CITY) {
        war.battle.city_control = args[1];
    } else {
        war.battle.attacker_control = args[1];
    }
    return SIM_OK;
}

/* Retreat */

void war_battle_retreat(formation *m)
{
    m->in_distant_battle = LEGION_ON_MARCH;
    m->is_at_fort = 0;
    m->months_low_morale = 0;
    m->months_very_low_morale = 0;
    formation_legion_restore_layout(m);
    for (unsigned int i = 1; i < figure_count(); i++) {
        figure *f = figure_get(i);
        if (!war_is_soldier_of(f, m->id)) {
            continue;
        }
        if (f->action_state == FIGURE_ACTION_150_ATTACK) {
            f->action_state_before_attack = FIGURE_ACTION_87_SOLDIER_GOING_TO_DISTANT_BATTLE;
        } else {
            f->action_state = FIGURE_ACTION_87_SOLDIER_GOING_TO_DISTANT_BATTLE;
            figure_route_remove(f);
        }
    }
}

int war_battle_retreat_all(void)
{
    if (!war_is_fighting()) {
        return SIM_ERR_NOT_ALLOWED;
    }
    for (int i = 0; i < war.battle.num_participants; i++) {
        formation *m = war_get_legion(war.battle.participants[i].formation_id);
        if (m && formation_is_invader(m) && !m->in_distant_battle) {
            war_battle_retreat(m);
        }
    }
    return SIM_OK;
}

void war_battle_legion_deleted(int formation_id)
{
    war_participant *participant = war_battle_get_participant(formation_id);
    if (participant) {
        participant->formation_id = 0;
        participant->alive = 0;
    }
}

/* During the battle */

static void remove_standard(formation *m)
{
    if (m->standard_figure_id) {
        figure_delete(figure_get(m->standard_figure_id));
        m->standard_figure_id = 0;
    }
}

static int can_garrison_rally(void)
{
    for (int i = 0; i < war.battle.num_participants; i++) {
        if (war_side(war.battle.participants[i].faction) == SIM_FACTION_CITY &&
            war_battle_can_rally(&war.battle.participants[i])) {
            return 1;
        }
    }
    return 0;
}

static battle_count count_soldiers(void)
{
    battle_count count;
    memset(&count, 0, sizeof(count));
    for (int i = 0; i < war.battle.num_participants; i++) {
        war.battle.participants[i].alive = 0;
    }
    for (unsigned int i = 1; i < figure_count(); i++) {
        figure *f = figure_get(i);
        war_participant *participant = war_is_soldier_of(f, f->formation_id) ?
            war_battle_get_participant(f->formation_id) : 0;
        if (!participant) {
            continue;
        }
        const formation *m = formation_get(f->formation_id);
        int is_invader = participant->faction == SIM_FACTION_ATTACKER;
        if (is_invader && f->action_state == FIGURE_ACTION_89_SOLDIER_AT_DISTANT_BATTLE) {
            participant->escaped++;
            figure_delete(f);
            continue;
        }
        participant->alive++;
        int is_fighting = !formation_has_low_morale(m) && !m->in_distant_battle;
        int is_at_objective = is_fighting && !f->formation_at_rest &&
            war_battle_distance_to_objective(f->x, f->y) <= OBJECTIVE_RADIUS;
        if (is_invader) {
            count.invaders++;
            count.fighting_invaders += is_fighting;
            count.invaders_at_objective += is_at_objective;
        } else {
            count.defenders++;
            count.fighting_defenders += is_fighting;
            count.defenders_at_objective += is_at_objective;
        }
    }
    count.can_defenders_rally = can_garrison_rally();
    for (int i = 0; i < war.battle.num_participants; i++) {
        war_participant *participant = &war.battle.participants[i];
        formation *m = war_get_legion(participant->formation_id);
        if (m) {
            participant->morale = m->morale;
        }
        count.escaped_invaders += participant->escaped;
        if (m && !participant->alive && participant->faction != SIM_FACTION_CITY) {
            remove_standard(m);
        }
    }
    return count;
}

static void update_objective(const battle_count *count)
{
    int needed = count->fighting_invaders < SOLDIERS_TO_CAPTURE ? count->fighting_invaders : SOLDIERS_TO_CAPTURE;
    if (needed && count->invaders_at_objective >= needed && !count->defenders_at_objective) {
        war.battle.capture_ticks += TICKS_BETWEEN_CHECKS;
    } else if (war.battle.capture_ticks && !(count->invaders_at_objective && count->defenders_at_objective)) {
        // while they fight for it, it stays as it is
        war.battle.capture_ticks -= TICKS_BETWEEN_CHECKS;
    }
}

/* Broken legions */

int war_battle_can_rally(const war_participant *participant)
{
    return participant->alive >= MIN_SOLDIERS_TO_RALLY;
}

/** @return 1 if a legion of the other side that is ready to fight is that close, and nothing is in its way */
static int is_enemy_near(int side, int x, int y, int distance)
{
    for (int i = 0; i < war.battle.num_participants; i++) {
        const war_participant *participant = &war.battle.participants[i];
        const formation *m = war_side(participant->faction) != side && participant->alive ?
            war_get_legion(participant->formation_id) : 0;
        if (m && !m->in_distant_battle && !formation_has_low_morale(m) &&
            calc_maximum_distance(x, y, m->x_home, m->y_home) <= distance &&
            map_routing_invader_has_open_way(m->x_home, m->y_home, x, y)) {
            return 1;
        }
    }
    return 0;
}

int war_has_refuge(int formation_id)
{
    if (!war_is_fighting()) {
        return 0;
    }
    const war_participant *participant = war_battle_get_participant(formation_id);
    if (!participant) {
        return 0;
    }
    int index = (int) (participant - war.battle.participants);
    return war.siege.refuge_x[index] || war.siege.refuge_y[index];
}

static int is_fighting_against(const figure *f, const figure *other)
{
    return f->opponent_id == other->id || f->attacker_id1 == other->id || f->attacker_id2 == other->id;
}

/**
 * The soldiers of a broken legion do not stay to be killed. Who fought against them is free as well, and so is everybody who
 * was in the same fight: nobody may be left giving blows to somebody who does not see him
 */
void war_battle_leave_fight(const formation *m)
{
    static uint8_t is_leaving[MAX_FIGURES_IN_FIGHT];
    static int fighters[MAX_FIGURES_IN_FIGHT];
    int num_fighters = 0;
    int num_leaving = 0;
    for (unsigned int i = 1; i < figure_count() && num_fighters < MAX_FIGURES_IN_FIGHT; i++) {
        const figure *f = figure_get(i);
        if (f->state == FIGURE_STATE_ALIVE && f->action_state == FIGURE_ACTION_150_ATTACK) {
            is_leaving[num_fighters] = figure_is_legion(f) || figure_is_invader(f) ? f->formation_id == (int) m->id : 0;
            num_leaving += is_leaving[num_fighters];
            fighters[num_fighters++] = i;
        }
    }
    for (int found = num_leaving; found; ) {
        found = 0;
        for (int i = 0; i < num_fighters; i++) {
            for (int j = 0; j < num_fighters && !is_leaving[i]; j++) {
                if (is_leaving[j] && (is_fighting_against(figure_get(fighters[i]), figure_get(fighters[j])) ||
                    is_fighting_against(figure_get(fighters[j]), figure_get(fighters[i])))) {
                    is_leaving[i] = 1;
                    found = 1;
                }
            }
        }
    }
    for (int i = 0; i < num_fighters; i++) {
        if (is_leaving[i]) {
            figure_combat_stop(figure_get(fighters[i]));
        }
    }
}

/** Long before everybody is dead. The others of its side see it, and those of the other side as well */
static void break_legion(formation *m)
{
    m->months_low_morale = 1;
    for (int i = 0; i < war.battle.num_participants; i++) {
        formation *other = war_get_legion(war.battle.participants[i].formation_id);
        if (other && other != m && !other->in_distant_battle && !formation_has_low_morale(other)) {
            formation_change_morale(other,
                war_side(other->faction_id) == war_side(m->faction_id) ? -MORALE_SHARED : MORALE_SHARED);
        }
    }
    war_battle_leave_fight(m);
    for (int i = 0; i < formation_num_listed_figures(m); i++) {
        figure *f = figure_get(m->figures[i]);
        if (war_is_soldier_of(f, m->id)) {
            f->action_state = FIGURE_ACTION_148_FLEEING;
            f->destination_x = m->x;
            f->destination_y = m->y;
            figure_route_remove(f);
        }
    }
}

/**
 * The attackers run back to where nobody was close to them, or to their camp. The defenders run to the heart of the city, or
 * to their fort when the enemies are there
 */
static void update_refuge(int index)
{
    const war_participant *participant = &war.battle.participants[index];
    formation *m = war_get_legion(participant->formation_id);
    if (!m || !participant->alive || m->in_distant_battle) {
        return;
    }
    if (!formation_has_low_morale(m) && m->morale <= WAR_BREAKING_MORALE && m->recent_fight) {
        break_legion(m);
    }
    int is_invader = participant->faction == SIM_FACTION_ATTACKER;
    int32_t *x = &war.siege.refuge_x[index];
    int32_t *y = &war.siege.refuge_y[index];
    if (!formation_has_low_morale(m)) {
        map_point place = { m->x_home, m->y_home };
        if (is_invader) {
            if (m->missile_attack_timeout || is_enemy_near(SIM_FACTION_ATTACKER, place.x, place.y, SAFE_DISTANCE) ||
                !war_can_stand_at(place.x, place.y, 1)) {
                return;
            }
        } else if (!war_find_place_at_objective(0, index, &place)) {
            place = (map_point) { 0, 0 };
        }
        *x = place.x;
        *y = place.y;
        return;
    }
    // it does not become more broken by waiting
    m->months_low_morale = calc_bound(m->months_low_morale, 0, 2);
    m->months_very_low_morale = calc_bound(m->months_very_low_morale, 0, 2);
    if (is_invader && !war_battle_can_rally(participant)) {
        war_battle_retreat(m);
        return;
    }
    if ((*x || *y) && (!war_battle_can_rally(participant) || m->missile_attack_timeout ||
        is_enemy_near(war_side(participant->faction), *x, *y, UNSAFE_DISTANCE))) {
        *x = 0;
        *y = 0;
        for (int i = 0; i < formation_num_listed_figures(m); i++) {
            figure *f = figure_get(m->figures[i]);
            if (f->action_state == FIGURE_ACTION_148_FLEEING) {
                figure_route_remove(f);
            }
        }
    }
    if (*x || *y) {
        formation_legion_restore_layout(m);
        m->standard_x = *x;
        m->standard_y = *y;
    }
}

static void rally(formation *m)
{
    m->months_low_morale = 0;
    m->months_very_low_morale = 0;
    if (m->morale < MORALE_AFTER_RALLYING) {
        formation_change_morale(m, MORALE_AFTER_RALLYING - m->morale);
    }
    if (!war_has_refuge(m->id)) {
        return;
    }
    for (int i = 0; i < formation_num_listed_figures(m); i++) {
        figure *f = figure_get(m->figures[i]);
        if (f->action_state == FIGURE_ACTION_148_FLEEING) {
            f->action_state = FIGURE_ACTION_83_SOLDIER_GOING_TO_STANDARD;
            f->alternative_location_index = 0;
            figure_route_remove(f);
        }
    }
}

static void recover_morale(void)
{
    for (int i = 0; i < war.battle.num_participants; i++) {
        const war_participant *participant = &war.battle.participants[i];
        formation *m = war_get_legion(participant->formation_id);
        if (!m || m->in_distant_battle || m->recent_fight || m->missile_attack_timeout) {
            continue;
        }
        if (!formation_has_low_morale(m)) {
            if (war.battle.ticks % TICKS_BETWEEN_MORALE_RECOVERY == 0) {
                formation_change_morale(m, m->is_at_fort ? 5 : 3);
            }
        } else if (war_battle_can_rally(participant)) {
            formation_change_morale(m, RALLYING_MORALE);
            if (m->morale >= RALLIED_MORALE) {
                rally(m);
            }
        }
    }
}

int war_shared_morale(int amount)
{
    return war_is_fighting() ? amount / 2 : amount;
}

/* Stages */

static int is_near_wall(int x, int y)
{
    for (int dy = -DISTANCE_TO_BREACH; dy <= DISTANCE_TO_BREACH; dy++) {
        for (int dx = -DISTANCE_TO_BREACH; dx <= DISTANCE_TO_BREACH; dx++) {
            if (map_grid_is_inside(x + dx, y + dy, 1) &&
                map_terrain_is(map_grid_offset(x + dx, y + dy), TERRAIN_WALL_OR_GATEHOUSE)) {
                return 1;
            }
        }
    }
    return 0;
}

static war_stage get_stage(const battle_count *count)
{
    if (war_is_truce()) {
        return WAR_STAGE_APPROACH;
    }
    if (count->invaders_at_objective || war.battle.capture_ticks) {
        return WAR_STAGE_HEART;
    }
    map_point heart;
    int has_heart = war_find_place_at_objective(1, 0, &heart);
    war_stage stage = WAR_STAGE_APPROACH;
    for (int i = 0; i < war.battle.num_participants; i++) {
        const war_participant *participant = &war.battle.participants[i];
        const formation *m = participant->faction == SIM_FACTION_ATTACKER && participant->alive ?
            war_get_legion(participant->formation_id) : 0;
        if (!m || m->in_distant_battle || formation_has_low_morale(m)) {
            continue;
        }
        if (has_heart && map_routing_invader_has_open_way(m->x_home, m->y_home, heart.x, heart.y)) {
            if (war_battle_distance_to_objective(m->x_home, m->y_home) <= DISTANCE_IN_STREETS ||
                is_enemy_near(SIM_FACTION_ATTACKER, m->x_home, m->y_home, DISTANCE_TO_FIGHT)) {
                return WAR_STAGE_STREETS;
            }
        } else if (is_near_wall(m->x_home, m->y_home)) {
            stage = WAR_STAGE_BREACH;
        }
    }
    if (stage == WAR_STAGE_APPROACH) {
        // whoever is thrown back does not arrive again
        return war.siege.stage == WAR_STAGE_HEART ? WAR_STAGE_STREETS : war.siege.stage;
    }
    return stage;
}

static int is_missile(int type)
{
    return type == FIGURE_ARROW || type == FIGURE_JAVELIN || type == FIGURE_BOLT || type == FIGURE_FRIENDLY_ARROW ||
        type == FIGURE_SPEAR || type == FIGURE_CATAPULT_MISSILE;
}

static void stop_fighting(void)
{
    for (unsigned int i = 1; i < figure_count(); i++) {
        figure *f = figure_get(i);
        if (f->state != FIGURE_STATE_ALIVE) {
            continue;
        }
        if (is_missile(f->type)) {
            figure_delete(f);
        } else if (f->action_state == FIGURE_ACTION_150_ATTACK) {
            figure_combat_stop(f);
        }
    }
}

static void end_battle(int winner, int reason)
{
    war.battle.phase = WAR_PHASE_ENDED;
    war.battle.winner = winner;
    war.battle.end_reason = reason;
    stop_fighting();
    for (int i = 0; i < war.battle.num_participants; i++) {
        const war_participant *participant = &war.battle.participants[i];
        formation *m = war_get_legion(participant->formation_id);
        if (m && !formation_is_invader(m) && !m->in_distant_battle) {
            formation_legion_return_home(m);
        }
        sim_emit(SIM_EVT_BATTLE_LEGION, 8, (int32_t[]) {
            war.battle.ref_lo, war.battle.ref_hi, participant->faction, participant->id, participant->figure_type,
            participant->initial, participant->alive + participant->escaped, participant->morale
        });
    }
    sim_emit(SIM_EVT_BATTLE_ENDED, 6, (int32_t[]) {
        war.battle.ref_lo, war.battle.ref_hi, winner, reason,
        war.battle.buildings_destroyed, war.battle.buildings_before
    });
    formation_calculate_figures();
}

static void check_end(const battle_count *count)
{
    if (!count->fighting_defenders && count->fighting_invaders && war.battle.had_garrison) {
        war.battle.defeated_ticks += TICKS_BETWEEN_CHECKS;
    } else {
        war.battle.defeated_ticks = 0;
    }
    // when nobody is left on any side the city stands, so it wins
    if (!count->invaders) {
        end_battle(SIM_FACTION_CITY, count->escaped_invaders ?
            SIM_BATTLE_END_ATTACKER_RETREATED : SIM_BATTLE_END_ATTACKER_DEFEATED);
    } else if (war.battle.defeated_ticks >=
        (count->can_defenders_rally ? TICKS_UNTIL_BROKEN_GARRISON_LOSES : TICKS_UNTIL_DEAD_GARRISON_LOSES)) {
        end_battle(SIM_FACTION_ATTACKER, SIM_BATTLE_END_GARRISON_DEFEATED);
    } else if (war.battle.capture_ticks >= CAPTURE_TICKS) {
        end_battle(SIM_FACTION_ATTACKER, SIM_BATTLE_END_OBJECTIVE_CAPTURED);
    } else if (war.battle.ticks >= war.battle.duration) {
        end_battle(SIM_FACTION_CITY, SIM_BATTLE_END_TIMEOUT);
    }
}

void war_battle_update(void)
{
    if (war.battle.phase != WAR_PHASE_PREPARING && war.battle.phase != WAR_PHASE_FIGHTING) {
        return;
    }
    war.battle.ticks++;
    if (war.battle.phase == WAR_PHASE_PREPARING) {
        if (war.battle.ticks >= MAX_PREPARING_TICKS) {
            end_battle(SIM_FACTION_CITY, SIM_BATTLE_END_ATTACKER_DEFEATED);
        }
        return;
    }
    if (war.battle.ticks % TICKS_BETWEEN_RALLYING == 0) {
        recover_morale();
    }
    if (war.battle.ticks % TICKS_BETWEEN_CHECKS == 0) {
        battle_count count = count_soldiers();
        update_objective(&count);
        war.siege.stage = get_stage(&count);
        for (int i = 0; i < war.battle.num_participants; i++) {
            update_refuge(i);
        }
        check_end(&count);
    }
    if (war_is_fighting()) {
        war_ai_update();
    }
}

/* End */

static int take_from_storages(resource_type resource, int percentage)
{
    int stored = 0;
    for (building *b = building_first_of_type(BUILDING_WAREHOUSE); b; b = b->next_of_type) {
        stored += b->state == BUILDING_STATE_IN_USE ? building_warehouse_get_amount(b, resource) : 0;
    }
    for (building *b = building_first_of_type(BUILDING_GRANARY); b && resource_is_food(resource); b = b->next_of_type) {
        stored += b->state == BUILDING_STATE_IN_USE ? b->resources[resource] : 0;
    }
    int wanted = (int) ((int64_t) stored * percentage / 100);
    int taken = 0;
    for (building *b = building_first_of_type(BUILDING_WAREHOUSE); b && taken < wanted; b = b->next_of_type) {
        if (b->state == BUILDING_STATE_IN_USE) {
            taken += building_warehouse_try_remove_resource(b, resource, wanted - taken);
        }
    }
    for (building *b = building_first_of_type(BUILDING_GRANARY); b && resource_is_food(resource) && taken < wanted;
        b = b->next_of_type) {
        if (b->state == BUILDING_STATE_IN_USE) {
            taken += building_granary_try_remove_resource(b, resource, wanted - taken);
        }
    }
    return taken;
}

static void emit_loot(int resource, int amount)
{
    if (amount > 0) {
        sim_emit(SIM_EVT_BATTLE_LOOT, 4, (int32_t[]) { war.battle.ref_lo, war.battle.ref_hi, resource, amount });
    }
}

static void loot(int resources_percentage, int treasury_percentage)
{
    int treasury = city_finance_treasury();
    int denarii = treasury > 0 ? (int) ((int64_t) treasury * treasury_percentage / 100) : 0;
    if (denarii > 0) {
        city_finance_process_stolen(denarii);
    }
    emit_loot(RESOURCE_NONE, denarii);
    for (resource_type resource = RESOURCE_MIN; resource < RESOURCE_MAX; resource++) {
        if (resource_is_storable(resource)) {
            emit_loot(resource, take_from_storages(resource, resources_percentage));
        }
    }
    building_granaries_calculate_stocks();
    city_resource_calculate_warehouse_stocks();
}

static int is_foreign_legion(const formation *m)
{
    return m->in_use && (formation_is_invader(m) || formation_is_ally(m));
}

static int is_of_foreign_legion(const figure *f)
{
    return f->faction_id == FIGURE_FACTION_INVADER ||
        ((figure_is_legion(f) || f->type == FIGURE_FORT_STANDARD) && is_foreign_legion(formation_get(f->formation_id)));
}

static void remove_foreign_legions(void)
{
    stop_fighting();
    for (unsigned int i = 1; i < figure_count(); i++) {
        figure *f = figure_get(i);
        if (f->state && is_of_foreign_legion(f)) {
            figure_delete(f);
        } else if (f->state && figure_is_legion(f)) {
            f->target_figure_id = 0;
        }
    }
    for (int id = 1; id < formation_count(); id++) {
        if (is_foreign_legion(formation_get(id))) {
            formation_clear(id);
        }
    }
}

static void calm_down_defenders(void)
{
    formation_calculate_figures();
    for (int id = 1; id < formation_count(); id++) {
        formation *m = war_get_legion(id);
        if (!m) {
            continue;
        }
        m->months_low_morale = 0;
        m->months_very_low_morale = 0;
        m->target_formation_id = 0;
        m->missile_attack_formation_id = 0;
        formation_clear_monthly_counters(m);
        if (m->in_distant_battle) {
            continue;
        }
        if (m->morale < MORALE_AFTER_BATTLE) {
            formation_change_morale(m, MORALE_AFTER_BATTLE - m->morale);
        }
        if (m->num_figures) {
            formation_legion_return_home(m);
        }
        formation_legion_restore_layout(m);
    }
}

int war_battle_finish(const sim_input *input)
{
    const int32_t *args = input->args;
    if (input->argc < 4 || !SIM_REF(args[0], args[1]) || args[2] < 0 || args[2] > 100 || args[3] < 0 || args[3] > 100) {
        return SIM_ERR_BAD_ARGS;
    }
    if (war_was_ref_used(args[0], args[1], WAR_REF_BATTLE_FINISH)) {
        return SIM_ERR_DUPLICATE_REF;
    }
    if (war_in_battle() && (!is_battle(args) || war_is_fighting())) {
        return SIM_ERR_NOT_ALLOWED;
    }
    war_remember_ref(args[0], args[1], WAR_REF_BATTLE_FINISH);
    if (war_in_battle()) {
        if (war.battle.phase == WAR_PHASE_ENDED && war.battle.winner == SIM_FACTION_ATTACKER) {
            loot(args[2], args[3]);
        }
        remove_foreign_legions();
        calm_down_defenders();
        memset(&war.battle, 0, sizeof(war.battle));
        memset(&war.siege, 0, sizeof(war.siege));
        memset(&war.tactics, 0, sizeof(war.tactics));
        memset(&war.numbers, 0, sizeof(war.numbers));
        formation_calculate_figures();
    }
    sim_emit(SIM_EVT_BATTLE_FINISHED, 2, args);
    return SIM_OK;
}

/* For the interface */

int war_get_battle(war_battle_info *info)
{
    memset(info, 0, sizeof(war_battle_info));
    if (!war_in_battle()) {
        return 0;
    }
    const war_battle *battle = &war.battle;
    *info = (war_battle_info) {
        .battle_lo = battle->ref_lo,
        .battle_hi = battle->ref_hi,
        .is_fighting = war_is_fighting(),
        .has_ended = battle->phase == WAR_PHASE_ENDED,
        .winner = battle->winner,
        .end_reason = battle->end_reason,
        .ticks_left = battle->duration > battle->ticks ? battle->duration - battle->ticks : 0,
        .objective_x = battle->objective_x + battle->objective_size / 2,
        .objective_y = battle->objective_y + battle->objective_size / 2,
        .objective_radius = OBJECTIVE_RADIUS + battle->objective_size / 2,
        .capture_ticks = battle->capture_ticks,
        .capture_ticks_needed = CAPTURE_TICKS,
        .buildings_before = battle->buildings_before,
        .buildings_destroyed = battle->buildings_destroyed,
        .damage_cap_percent = battle->damage_cap,
        .city_control = battle->city_control,
        .attacker_control = battle->attacker_control,
        .stage = war.siege.stage,
        .rout_ticks = battle->defeated_ticks,
        .rout_ticks_needed = can_garrison_rally() ?
            TICKS_UNTIL_BROKEN_GARRISON_LOSES : TICKS_UNTIL_DEAD_GARRISON_LOSES,
        .truce_ticks_left = war_get_truce_ticks_left()
    };
    if (war.siege.wall_x && battle->ticks - war.siege.wall_ticks <= TICKS_TO_FORGET_WALL) {
        info->wall_x = war.siege.wall_x;
        info->wall_y = war.siege.wall_y;
    }
    return 1;
}

int war_get_legions(int faction, war_legion_info *legions, int max)
{
    int total = 0;
    for (int i = 0; i < war.battle.num_participants && total < max; i++) {
        const war_participant *participant = &war.battle.participants[i];
        if (war_side(participant->faction) != faction) {
            continue;
        }
        const formation *m = war_get_legion(participant->formation_id);
        legions[total++] = (war_legion_info) {
            .formation_id = participant->formation_id,
            .faction = participant->faction,
            .slot = participant->faction == SIM_FACTION_CITY ? 0 : participant->id,
            .figure_type = participant->figure_type,
            .initial = participant->initial,
            .alive = participant->alive + participant->escaped,
            .morale = m ? m->morale : participant->morale,
            .is_broken = m && formation_has_low_morale(m),
            .can_rally = m && war_battle_can_rally(participant),
            .is_retreating = faction == SIM_FACTION_ATTACKER && (!m || m->in_distant_battle)
        };
    }
    return total;
}
