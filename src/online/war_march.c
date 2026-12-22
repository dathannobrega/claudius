#include "war.h"

#include "city/map.h"
#include "core/calc.h"
#include "figure/formation_legion.h"
#include "figure/route.h"
#include "map/grid.h"
#include "map/routing.h"
#include "online/sim.h"
#include "online/war_internal.h"

#include <string.h>

/** Whoever is still walking then is stuck, and leaves or arrives anyway: the server waits for an answer */
#define MAX_WALKING_TICKS 4800

/** Soldiers are not looked at in every tick */
#define TICKS_BETWEEN_CHECKS 5

static void emit_departed(const war_march *march)
{
    sim_emit(SIM_EVT_LEGION_DEPARTED, 8, (int32_t[]) {
        march->ref_lo, march->ref_hi, march->formation_id, march->figure_type,
        march->alive, march->max, march->morale, march->training
    });
}

static void emit_home(const war_march *march, int alive)
{
    sim_emit(SIM_EVT_LEGION_HOME, 4, (int32_t[]) { march->ref_lo, march->ref_hi, march->formation_id, alive });
}

static void forget(war_march *march)
{
    memset(march, 0, sizeof(war_march));
}

static war_march *find_march(int32_t ref_lo, int32_t ref_hi)
{
    for (int i = 0; i < WAR_MAX_MARCHES; i++) {
        war_march *march = &war.marches[i];
        if (march->state && march->ref_lo == ref_lo && march->ref_hi == ref_hi) {
            return march;
        }
    }
    return 0;
}

static war_march *find_free_march(void)
{
    for (int i = 0; i < WAR_MAX_MARCHES; i++) {
        if (!war.marches[i].state) {
            return &war.marches[i];
        }
    }
    return 0;
}

static int has_route(int x_from, int y_from, int x_to, int y_to)
{
    map_routing_calculate_distances(x_from, y_from);
    return map_routing_distance(map_grid_offset(x_to, y_to)) > 0;
}

static int can_leave(const formation *m)
{
    const map_tile *exit = city_map_exit_point();
    return !m->in_distant_battle && !m->cursed_by_mars && !war_in_battle() &&
        formation_legion_count_alive_soldiers(m->id) > 0 && has_route(m->x_home, m->y_home, exit->x, exit->y);
}

static void leave(formation *m)
{
    m->in_distant_battle = LEGION_ON_MARCH;
    m->is_at_fort = 0;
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

int war_march_dispatch(const sim_input *input)
{
    const int32_t *args = input->args;
    if (input->argc < 3 || !SIM_REF(args[0], args[1])) {
        return SIM_ERR_BAD_ARGS;
    }
    if (war_was_ref_used(args[0], args[1], WAR_REF_DISPATCH)) {
        return SIM_ERR_DUPLICATE_REF;
    }
    war_remember_ref(args[0], args[1], WAR_REF_DISPATCH);

    formation_calculate_figures();
    war_march *march = find_free_march();
    formation *m = war_get_legion(args[2]);
    if (!march || !m || !formation_is_city_legion(m) || !can_leave(m)) {
        // the server is told that nobody left
        war_march refused = { .ref_lo = args[0], .ref_hi = args[1], .formation_id = args[2] };
        if (m && formation_is_city_legion(m)) {
            refused.figure_type = m->figure_type;
            refused.max = m->max_figures;
            refused.morale = m->morale;
            refused.training = m->has_military_training;
        }
        emit_departed(&refused);
        return SIM_OK;
    }
    *march = (war_march) {
        .ref_lo = args[0], .ref_hi = args[1], .state = WAR_MARCH_LEAVING, .formation_id = m->id, .has_fort = 1
    };
    leave(m);
    return SIM_OK;
}

/** @return Alive soldiers. The ones that are not in the state, or fighting to go back to it, are not counted in `walking` */
static int count_soldiers(int formation_id, int walking_state, int *walking)
{
    int alive = 0;
    *walking = 0;
    for (unsigned int i = 1; i < figure_count(); i++) {
        const figure *f = figure_get(i);
        if (!war_is_soldier_of(f, formation_id)) {
            continue;
        }
        alive++;
        if (f->action_state == walking_state ||
            (f->action_state == FIGURE_ACTION_150_ATTACK && f->action_state_before_attack == walking_state)) {
            (*walking)++;
        }
    }
    return alive;
}

static void remove_soldiers(int formation_id)
{
    for (unsigned int i = 1; i < figure_count(); i++) {
        figure *f = figure_get(i);
        if (war_is_soldier_of(f, formation_id)) {
            figure_delete(f);
        }
    }
    formation_calculate_figures();
}

static void update_leaving(war_march *march)
{
    int walking;
    int alive = count_soldiers(march->formation_id, FIGURE_ACTION_87_SOLDIER_GOING_TO_DISTANT_BATTLE, &walking);
    if (alive && walking && march->ticks < MAX_WALKING_TICKS) {
        return;
    }
    formation *m = formation_get(march->formation_id);
    remove_soldiers(m->id);
    march->state = WAR_MARCH_AWAY;
    march->ticks = 0;
    march->figure_type = m->figure_type;
    march->alive = calc_bound(alive, 0, MAX_FORMATION_FIGURES);
    march->max = calc_bound(m->max_figures, 0, MAX_FORMATION_FIGURES);
    march->morale = calc_bound(m->morale, 0, 100);
    march->training = m->has_military_training != 0;
    emit_departed(march);
    if (!alive) {
        m->in_distant_battle = 0;
        forget(march);
    }
}

static void place_at_fort(figure *f)
{
    const formation *m = formation_get(f->formation_id);
    f->action_state = FIGURE_ACTION_80_SOLDIER_AT_REST;
    war_place_soldier(f, m->x, m->y);
}

int war_place_returning_soldier(figure *f)
{
    if (formation_get(f->formation_id)->in_distant_battle != LEGION_ON_MARCH) {
        return 0;
    }
    place_at_fort(f);
    return 1;
}

static void enter_city(war_march *march)
{
    formation *m = formation_get(march->formation_id);
    const map_tile *entry = city_map_entry_point();
    int can_walk = has_route(entry->x, entry->y, m->x, m->y);
    for (int i = 0; i < march->alive; i++) {
        figure *f = figure_create(m->figure_type, can_walk ? entry->x : m->x, can_walk ? entry->y : m->y, DIR_0_TOP);
        if (!f->id) {
            break; // no memory
        }
        f->formation_id = m->id;
        f->formation_at_rest = 1;
        f->action_state = can_walk ? FIGURE_ACTION_88_SOLDIER_RETURNING_FROM_DISTANT_BATTLE :
            FIGURE_ACTION_80_SOLDIER_AT_REST;
    }
    m->morale = march->morale;
    m->months_low_morale = 0;
    m->months_very_low_morale = 0;
    m->months_from_home = 0;
    formation_change_morale(m, 0); // not more than its maximum
    formation_calculate_figures();
    march->state = WAR_MARCH_RETURNING;
    march->ticks = 0;
}

static void arrive(war_march *march, int alive)
{
    if (march->has_fort) {
        formation_get(march->formation_id)->in_distant_battle = 0;
    }
    emit_home(march, alive);
    forget(march);
}

static void update_returning(war_march *march)
{
    int walking;
    int alive = count_soldiers(march->formation_id, FIGURE_ACTION_88_SOLDIER_RETURNING_FROM_DISTANT_BATTLE, &walking);
    if (alive && walking && march->ticks < MAX_WALKING_TICKS) {
        return;
    }
    for (unsigned int i = 1; walking && i < figure_count(); i++) {
        figure *f = figure_get(i);
        if (war_is_soldier_of(f, march->formation_id) &&
            f->action_state == FIGURE_ACTION_88_SOLDIER_RETURNING_FROM_DISTANT_BATTLE) {
            place_at_fort(f);
        } else if (war_is_soldier_of(f, march->formation_id) && f->action_state == FIGURE_ACTION_150_ATTACK) {
            f->action_state_before_attack = FIGURE_ACTION_81_SOLDIER_GOING_TO_FORT;
        }
    }
    arrive(march, alive);
}

int war_march_return(const sim_input *input)
{
    const int32_t *args = input->args;
    if (input->argc < 5 || !SIM_REF(args[0], args[1]) || args[3] < 0 || args[4] < 0) {
        return SIM_ERR_BAD_ARGS;
    }
    if (war_was_ref_used(args[0], args[1], WAR_REF_RETURN)) {
        return SIM_ERR_DUPLICATE_REF;
    }
    war_march *march = find_march(args[0], args[1]);
    if (march && march->state == WAR_MARCH_LEAVING) {
        return SIM_ERR_NOT_ALLOWED;
    }
    if (march && march->formation_id != args[2]) {
        return SIM_ERR_BAD_ARGS;
    }
    war_remember_ref(args[0], args[1], WAR_REF_RETURN);
    if (!march) {
        // nobody from this city is on that march
        war_march unknown = { .ref_lo = args[0], .ref_hi = args[1], .formation_id = args[2] };
        emit_home(&unknown, 0);
        return SIM_OK;
    }
    march->alive = calc_bound(args[3], 0, march->alive);
    march->morale = calc_bound(args[4], 0, 100);
    if (!march->has_fort || !march->alive) {
        arrive(march, 0);
        return SIM_OK;
    }
    march->state = WAR_MARCH_WAITING;
    march->ticks = 0;
    return SIM_OK;
}

void war_march_update(void)
{
    for (int i = 0; i < WAR_MAX_MARCHES; i++) {
        war_march *march = &war.marches[i];
        if (march->state == WAR_MARCH_NONE || march->state == WAR_MARCH_AWAY) {
            continue;
        }
        if (march->state == WAR_MARCH_WAITING) {
            if (!war_in_battle()) {
                enter_city(march);
            }
            continue;
        }
        march->ticks++;
        if (march->ticks % TICKS_BETWEEN_CHECKS) {
            continue;
        }
        if (march->state == WAR_MARCH_LEAVING) {
            update_leaving(march);
        } else {
            update_returning(march);
        }
    }
}

void war_march_legion_deleted(int formation_id)
{
    for (int i = 0; i < WAR_MAX_MARCHES; i++) {
        war_march *march = &war.marches[i];
        if (!march->state || !march->has_fort || march->formation_id != formation_id) {
            continue;
        }
        march->has_fort = 0;
        if (march->state == WAR_MARCH_LEAVING) {
            const formation *m = formation_get(formation_id);
            march->figure_type = m->figure_type;
            march->max = m->max_figures;
            march->morale = m->morale;
            march->training = m->has_military_training;
            march->alive = 0;
            emit_departed(march);
            forget(march);
        } else if (march->state != WAR_MARCH_AWAY) {
            arrive(march, 0);
        }
    }
}

int war_march_is_leaving(int formation_id)
{
    for (int i = 0; i < WAR_MAX_MARCHES; i++) {
        const war_march *march = &war.marches[i];
        if (march->state == WAR_MARCH_LEAVING && march->formation_id == formation_id) {
            return 1;
        }
    }
    return 0;
}
