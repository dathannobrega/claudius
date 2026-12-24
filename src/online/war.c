#include "war.h"

#include "figure/formation_legion.h"
#include "figure/route.h"
#include "map/figure.h"
#include "map/grid.h"
#include "map/routing.h"
#include "map/routing_terrain.h"
#include "online/sim.h"
#include "online/war_internal.h"

#include <stddef.h>
#include <string.h>

war_state war;

typedef char assert_only_numbers_of_32_bits[sizeof(war_state) % sizeof(int32_t) == 0 ? 1 : -1];

#define STATE_SIZE (sizeof(war_state) / sizeof(int32_t))

/**
 * Of the cities saved before the sieges became longer, and before there was more to do in them than to move. A battle that was
 * going on then ends with the rules of now
 */
#define SIZE_WITHOUT_SIEGE offsetof(war_state, siege)
#define SIZE_WITHOUT_TACTICS offsetof(war_state, tactics)

// of the interface: not saved, and the simulation never looks at it
static int player_faction = SIM_FACTION_CITY;

int war_side(int faction)
{
    return faction == SIM_FACTION_ALLY ? SIM_FACTION_CITY : faction;
}

formation *war_get_legion(int formation_id)
{
    if (formation_id <= 0 || formation_id >= formation_count()) {
        return 0;
    }
    formation *m = formation_get(formation_id);
    return m->in_use == 1 && m->is_legion ? m : 0;
}

int war_was_ref_used(int32_t ref_lo, int32_t ref_hi, war_ref_kind kind)
{
    for (int i = 0; i < WAR_NUM_REMEMBERED_REFS; i++) {
        const war_ref *ref = &war.refs[i];
        if (ref->kind == (int32_t) kind && ref->ref_lo == ref_lo && ref->ref_hi == ref_hi) {
            return 1;
        }
    }
    return 0;
}

void war_remember_ref(int32_t ref_lo, int32_t ref_hi, war_ref_kind kind)
{
    war.refs[war.next_ref] = (war_ref) { ref_lo, ref_hi, kind };
    war.next_ref = (war.next_ref + 1) % WAR_NUM_REMEMBERED_REFS;
}

int war_is_soldier_of(const figure *f, int formation_id)
{
    return f->state == FIGURE_STATE_ALIVE && f->action_state != FIGURE_ACTION_149_CORPSE &&
        f->formation_id == formation_id && (figure_is_legion(f) || figure_is_invader(f));
}

void war_place_soldier(figure *f, int x, int y)
{
    figure_route_remove(f);
    map_figure_delete(f);
    f->x = f->previous_tile_x = x;
    f->y = f->previous_tile_y = y;
    f->grid_offset = map_grid_offset(x, y);
    f->cross_country_x = 15 * x + 7;
    f->cross_country_y = 15 * y + 7;
    f->progress_on_tile = 15;
    f->is_ghost = 0;
    map_figure_add(f);
}

static int can_use_layout(const formation *m, int layout)
{
    int is_infantry = m->figure_type == FIGURE_FORT_LEGIONARY || m->figure_type == FIGURE_FORT_INFANTRY;
    switch (layout) {
        case FORMATION_DOUBLE_LINE_1:
        case FORMATION_DOUBLE_LINE_2:
        case FORMATION_MOP_UP:
            return 1;
        case FORMATION_COLUMN:
            return is_infantry && m->has_military_training;
        case FORMATION_SINGLE_LINE_1:
        case FORMATION_SINGLE_LINE_2:
            return !is_infantry;
        default:
            return 0;
    }
}

int war_can_use_layout(int formation_id, int layout)
{
    const formation *m = war_get_legion(formation_id);
    return m && can_use_layout(m, layout);
}

static int obeys(const formation *m)
{
    return !m->in_distant_battle && !m->cursed_by_mars &&
        !(formation_is_invader(m) && war.battle.phase == WAR_PHASE_ENDED);
}

/** It obeys again once it has rallied. Until then the only order for an invader is to leave the city */
static int is_broken_in_battle(const formation *m)
{
    return war_is_fighting() && formation_has_low_morale(m) && war_battle_get_participant(m->id);
}

int war_check_move(const formation *m, int x, int y)
{
    if (!map_grid_is_inside(x, y, 1)) {
        return SIM_ERR_BAD_ARGS;
    }
    if (!obeys(m) || is_broken_in_battle(m)) {
        return SIM_ERR_REJECTED;
    }
    int grid_offset = map_grid_offset(x, y);
    if (formation_is_invader(m)) {
        return map_routing_noncitizen_is_passable(grid_offset) &&
            map_routing_invader_can_travel(m->x_home, m->y_home, x, y, 8, INVADER_ROUTE_THROUGH_COMBAT) ?
            SIM_OK : SIM_ERR_REJECTED;
    }
    if (formation_legion_at_building(grid_offset) == (int) m->id || (x == m->x_home && y == m->y_home)) {
        return SIM_OK;
    }
    map_routing_calculate_distances(m->x_home, m->y_home);
    return map_routing_distance(grid_offset) > 0 ? SIM_OK : SIM_ERR_REJECTED;
}

static int is_own_fort(const formation *m, int x, int y)
{
    return !formation_is_invader(m) && formation_legion_at_building(map_grid_offset(x, y)) == (int) m->id;
}

int war_order_move(formation *m, int x, int y)
{
    int result = war_check_move(m, x, y);
    if (result != SIM_OK) {
        return result;
    }
    if (x != m->standard_x || y != m->standard_y) {
        war_tactics_leave_line(m);
    }
    if (is_own_fort(m, x, y)) {
        formation_legion_return_home(m);
    } else {
        map_tile tile = { .x = x, .y = y, .grid_offset = map_grid_offset(x, y) };
        formation_legion_move_to(m, &tile);
    }
    return SIM_OK;
}

int war_order_layout(formation *m, int layout)
{
    if (!can_use_layout(m, layout)) {
        return SIM_ERR_BAD_ARGS;
    }
    if (m->in_distant_battle || (formation_is_invader(m) && !obeys(m)) || is_broken_in_battle(m)) {
        return SIM_ERR_REJECTED;
    }
    formation_legion_change_layout(m, layout);
    return SIM_OK;
}

int war_order_return(formation *m)
{
    if (!obeys(m)) {
        return SIM_ERR_REJECTED;
    }
    if (formation_is_invader(m)) {
        war_battle_retreat(m);
        return SIM_OK;
    }
    if (is_broken_in_battle(m)) {
        return SIM_ERR_REJECTED;
    }
    if (formation_is_ally(m)) {
        // no walls around its camp: there it stands ready to fight
        formation_legion_restore_layout(m);
        return war_order_move(m, m->x, m->y);
    }
    war_tactics_leave_line(m);
    formation_legion_return_home(m);
    return SIM_OK;
}

const war_rally_point *war_find_rally_point(int formation_id)
{
    for (int i = 0; i < WAR_MAX_RALLY_POINTS; i++) {
        if (formation_id && war.rally_points[i].formation_id == formation_id) {
            return &war.rally_points[i];
        }
    }
    return 0;
}

static void remove_rally_point(int formation_id)
{
    war_rally_point *point = (war_rally_point *) war_find_rally_point(formation_id);
    if (point) {
        memset(point, 0, sizeof(war_rally_point));
    }
}

static int set_rally_point(const formation *m, int x, int y, int layout)
{
    if (x == -1 && y == -1) {
        remove_rally_point(m->id);
        return SIM_OK;
    }
    if (!map_grid_is_inside(x, y, 1) || !can_use_layout(m, layout)) {
        return SIM_ERR_BAD_ARGS;
    }
    remove_rally_point(m->id);
    for (int i = 0; i < WAR_MAX_RALLY_POINTS; i++) {
        if (!war.rally_points[i].formation_id) {
            war.rally_points[i] = (war_rally_point) { m->id, x, y, layout };
            return SIM_OK;
        }
    }
    return SIM_ERR_REJECTED;
}

/** What the legion is already doing: to hear it again must not cost anything nor change what happens */
static int is_known_order(const formation *m, const sim_input *input)
{
    const int32_t *args = input->args;
    int is_move = input->type == SIM_CMD_LEGION_MOVE ||
        (input->type == SIM_CMD_LEGION_WITHDRAW && war_is_withdrawing(m->id));
    if (!is_move || war_check_move(m, args[1], args[2]) != SIM_OK) {
        return 0;
    }
    if (is_own_fort(m, args[1], args[2])) {
        return formation_legion_is_going_home(m);
    }
    if (formation_is_city_legion(m) && args[1] == m->x_home && args[2] == m->y_home) {
        return 1; // the middle of the legion is there: nobody moves for that
    }
    return formation_legion_is_going_to(m, args[1], args[2]);
}

static int get_num_args(int order)
{
    switch (order) {
        case SIM_CMD_LEGION_RETURN:
            return 1;
        case SIM_CMD_LEGION_LAYOUT:
        case SIM_CMD_LEGION_STANCE:
            return 2;
        case SIM_CMD_LEGION_RALLY:
            return 4;
        default:
            return 3;
    }
}

static int obey(formation *m, const sim_input *input)
{
    const int32_t *args = input->args;
    switch (input->type) {
        case SIM_CMD_LEGION_MOVE:
            return war_order_move(m, args[1], args[2]);
        case SIM_CMD_LEGION_WITHDRAW:
            return war_order_withdraw(m, args[1], args[2]);
        case SIM_CMD_LEGION_LAYOUT:
            return war_order_layout(m, args[1]);
        case SIM_CMD_LEGION_RETURN:
            return war_order_return(m);
        case SIM_CMD_LEGION_STANCE:
            return war_order_stance(m, args[1]);
        default:
            return formation_is_city_legion(m) ? set_rally_point(m, args[1], args[2], args[3]) : SIM_ERR_NOT_ALLOWED;
    }
}

static int apply_order(const sim_input *input)
{
    const int32_t *args = input->args;
    formation *m = input->argc == get_num_args(input->type) ? war_get_legion(args[0]) : 0;
    if (!m) {
        return SIM_ERR_BAD_ARGS;
    }
    if (war_side(m->faction_id) != input->faction) {
        return SIM_ERR_NOT_ALLOWED;
    }
    if (is_known_order(m, input)) {
        return SIM_OK;
    }
    if (sim_is_online()) {
        formation_calculate_figures(); // the last count may have soldiers that no longer exist
    }
    int result = obey(m, input);
    if (result == SIM_OK) {
        war_tactics_order_given(m, input);
    }
    return result;
}

static int set_doctrine(const sim_input *input)
{
    if (input->faction != SIM_FACTION_CITY) {
        return SIM_ERR_NOT_ALLOWED;
    }
    if (input->argc != 1 || input->args[0] < SIM_DOCTRINE_DEFEND_GATES ||
        input->args[0] > SIM_DOCTRINE_AGGRESSIVE_SALLY) {
        return SIM_ERR_BAD_ARGS;
    }
    war.doctrine = input->args[0];
    return SIM_OK;
}

static int set_shield(const sim_input *input)
{
    if (input->argc < 1 || input->args[0] < 0 || input->args[0] > 1) {
        return SIM_ERR_BAD_ARGS;
    }
    war.shield = input->args[0];
    return SIM_OK;
}

int war_apply(const sim_input *input)
{
    switch (input->type) {
        case SIM_CMD_LEGION_MOVE:
        case SIM_CMD_LEGION_LAYOUT:
        case SIM_CMD_LEGION_RETURN:
        case SIM_CMD_LEGION_RALLY:
        case SIM_CMD_LEGION_WITHDRAW:
        case SIM_CMD_LEGION_STANCE:
            return apply_order(input);
        case SIM_CMD_BATTLE_RETREAT_ALL:
            return input->faction == SIM_FACTION_ATTACKER ? war_battle_retreat_all() : SIM_ERR_NOT_ALLOWED;
        case SIM_CMD_DEFENSE_DOCTRINE:
            return set_doctrine(input);
        case SIM_SYS_LEGION_DISPATCH:
            return war_march_dispatch(input);
        case SIM_SYS_LEGION_RETURN:
            return war_march_return(input);
        case SIM_SYS_BATTLE_BEGIN:
            return war_battle_begin(input);
        case SIM_SYS_BATTLE_ADD_LEGION:
            return war_battle_add_legion(input);
        case SIM_SYS_BATTLE_CONTROL:
            return war_battle_control(input);
        case SIM_SYS_BATTLE_FINISH:
            return war_battle_finish(input);
        case SIM_SYS_SET_SHIELD:
            return set_shield(input);
        case SIM_SYS_BATTLE_NUMBERS:
            return war_set_numbers(input);
        default:
            return SIM_ERR_UNKNOWN_INPUT;
    }
}

void war_update(void)
{
    war_march_update();
    war_battle_update();
    war_rules_end_tick();
}

void war_legion_deleted(int formation_id)
{
    war_march_legion_deleted(formation_id);
    war_battle_legion_deleted(formation_id);
    remove_rally_point(formation_id);
    war_tactics_legion_deleted(formation_id);
}

int war_get_rally_point(int formation_id, int *x, int *y, int *layout)
{
    const war_rally_point *point = war_find_rally_point(formation_id);
    if (!point) {
        return 0;
    }
    *x = point->x;
    *y = point->y;
    *layout = point->layout;
    return 1;
}

int war_get_defense_doctrine(void)
{
    return war.doctrine;
}

int war_has_shield(void)
{
    return war.shield;
}

int war_is_legion_on_march(int formation_id)
{
    const formation *m = war_get_legion(formation_id);
    return m && formation_is_city_legion(m) && m->in_distant_battle == LEGION_ON_MARCH;
}

void war_set_player_faction(int faction)
{
    player_faction = faction;
}

int war_get_player_faction(void)
{
    return player_faction;
}

int war_is_legion_of_player(int formation_id)
{
    const formation *m = formation_get(formation_id);
    return formation_is_invader(m) == (player_faction == SIM_FACTION_ATTACKER);
}

void war_reset(void)
{
    memset(&war, 0, sizeof(war));
}

void war_save_state(buffer *buf)
{
    const int32_t *numbers = (const int32_t *) &war;
    buffer_init_dynamic(buf, sizeof(war_state));
    for (unsigned int i = 0; i < STATE_SIZE; i++) {
        buffer_write_i32(buf, numbers[i]);
    }
}

static int is_between(int32_t value, int32_t min, int32_t max)
{
    return value >= min && value <= max;
}

/** Of the city, or none if the fort was destroyed: the id may already be of someone else */
static int is_city_legion(int formation_id)
{
    const formation *m = war_get_legion(formation_id);
    return m && formation_is_city_legion(m);
}

static int is_valid_march(const war_march *march)
{
    if (!is_between(march->state, WAR_MARCH_NONE, WAR_MARCH_STATE_MAX - 1)) {
        return 0;
    }
    if (march->state == WAR_MARCH_NONE) {
        return 1;
    }
    return is_between(march->has_fort, 0, 1) && (!march->has_fort || is_city_legion(march->formation_id)) &&
        (march->has_fort || march->state == WAR_MARCH_AWAY) && march->ticks >= 0 &&
        is_between(march->alive, 0, MAX_FORMATION_FIGURES) && is_between(march->max, 0, MAX_FORMATION_FIGURES) &&
        is_between(march->morale, 0, 100) && is_between(march->training, 0, 1);
}

static int is_valid_participant(const war_participant *participant)
{
    if (!is_between(participant->faction, SIM_FACTION_CITY, SIM_FACTION_ALLY)) {
        return 0;
    }
    if (participant->formation_id) {
        const formation *m = war_get_legion(participant->formation_id);
        if (!m || m->faction_id != participant->faction) {
            return 0;
        }
    }
    return is_between(participant->initial, 0, MAX_FORMATION_FIGURES) &&
        is_between(participant->alive, 0, MAX_FORMATION_FIGURES) &&
        is_between(participant->escaped, 0, MAX_FORMATION_FIGURES) && participant->ai_ticks >= 0 &&
        is_between(participant->ai_x, 0, GRID_SIZE - 1) && is_between(participant->ai_y, 0, GRID_SIZE - 1);
}

static int is_valid_battle(const war_battle *battle)
{
    if (!is_between(battle->phase, WAR_PHASE_NONE, WAR_PHASE_MAX - 1) ||
        !is_between(battle->num_participants, 0, WAR_MAX_PARTICIPANTS)) {
        return 0;
    }
    for (int i = 0; i < battle->num_participants; i++) {
        if (!is_valid_participant(&battle->participants[i])) {
            return 0;
        }
    }
    return battle->phase == WAR_PHASE_NONE || (battle->ticks >= 0 && battle->duration > 0 &&
        is_between(battle->damage_cap, 0, 100) && is_between(battle->city_control, 0, 1) &&
        is_between(battle->attacker_control, 0, 1) && battle->buildings_before >= 0 &&
        battle->buildings_destroyed >= 0 && is_between(battle->objective_size, 1, 10) &&
        map_grid_is_inside(battle->objective_x, battle->objective_y, battle->objective_size) &&
        is_between(battle->ai_advance_x, 0, GRID_SIZE - 1) && is_between(battle->ai_advance_y, 0, GRID_SIZE - 1) &&
        is_between(battle->ai_defense_x, 0, GRID_SIZE - 1) && is_between(battle->ai_defense_y, 0, GRID_SIZE - 1));
}

static int is_valid_siege(const war_siege *siege)
{
    for (int i = 0; i < WAR_MAX_PARTICIPANTS; i++) {
        if (!is_between(siege->refuge_x[i], 0, GRID_SIZE - 1) || !is_between(siege->refuge_y[i], 0, GRID_SIZE - 1)) {
            return 0;
        }
    }
    return is_between(siege->stage, WAR_STAGE_APPROACH, WAR_STAGE_MAX - 1) &&
        is_between(siege->wall_x, 0, GRID_SIZE - 1) && is_between(siege->wall_y, 0, GRID_SIZE - 1) &&
        is_between(siege->ai_breach_x, 0, GRID_SIZE - 1) && is_between(siege->ai_breach_y, 0, GRID_SIZE - 1) &&
        is_between(siege->ai_inside_x, 0, GRID_SIZE - 1) && is_between(siege->ai_inside_y, 0, GRID_SIZE - 1) &&
        is_between(siege->ai_is_assault, 0, 1) && is_between(siege->ai_is_charging, 0, 1) &&
        siege->wall_ticks >= 0 && siege->ai_regroup_ticks >= 0 &&
        siege->ai_num_regroups >= 0 && siege->ai_defense_ticks >= 0;
}

static int is_valid_tactics(const war_tactics *tactics)
{
    for (int i = 0; i < WAR_MAX_PARTICIPANTS; i++) {
        if (tactics->withdraws_until[i] < 0 || tactics->withdraws_again[i] < 0 || tactics->doing_since[i] < 0 ||
            !is_between(tactics->stance[i], SIM_STANCE_NONE, SIM_STANCE_MAX - 1) ||
            !is_between(tactics->doing[i], WAR_STANCE_IN_PLACE, WAR_STANCE_ACTION_MAX - 1) ||
            !is_between(tactics->post_x[i], 0, GRID_SIZE - 1) || !is_between(tactics->post_y[i], 0, GRID_SIZE - 1) ||
            !is_between(tactics->post_layout[i], 0, FORMATION_MOP_UP) ||
            !is_between(tactics->front[i], 0, 8)) {
            return 0;
        }
    }
    return tactics->last_withdrawal_ends >= 0;
}

static int is_valid_state(void)
{
    if (!is_between(war.shield, 0, 1) ||
        !is_between(war.doctrine, SIM_DOCTRINE_DEFEND_GATES, SIM_DOCTRINE_AGGRESSIVE_SALLY) ||
        !is_between(war.next_ref, 0, WAR_NUM_REMEMBERED_REFS - 1)) {
        return 0;
    }
    for (int i = 0; i < WAR_MAX_MARCHES; i++) {
        if (!is_valid_march(&war.marches[i])) {
            return 0;
        }
    }
    for (int i = 0; i < WAR_MAX_RALLY_POINTS; i++) {
        const war_rally_point *point = &war.rally_points[i];
        if (point->formation_id && (!is_city_legion(point->formation_id) ||
            !map_grid_is_inside(point->x, point->y, 1) || !is_between(point->layout, 0, FORMATION_MOP_UP))) {
            return 0;
        }
    }
    return is_valid_battle(&war.battle) && is_valid_siege(&war.siege) && is_valid_tactics(&war.tactics) &&
        war_are_valid_numbers(&war.numbers) && war_are_valid_plans(war.plans);
}

int war_load_state(buffer *buf)
{
    size_t size = buffer_load_dynamic(buf);
    if (!size) {
        war_reset(); // saved before there were wars
        return 1;
    }
    if (size != sizeof(war_state) && size != SIZE_WITHOUT_SIEGE && size != SIZE_WITHOUT_TACTICS) {
        return 0;
    }
    war_reset();
    int32_t *numbers = (int32_t *) &war;
    for (unsigned int i = 0; i < size / sizeof(int32_t); i++) {
        numbers[i] = buffer_read_i32(buf);
    }
    if (!is_valid_state()) {
        war_reset();
        return 0;
    }
    return 1;
}
