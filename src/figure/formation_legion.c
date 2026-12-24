#include "formation_legion.h"

#include "city/figures.h"
#include "city/games.h"
#include "city/military.h"
#include "city/warning.h"
#include "core/calc.h"
#include "figure/enemy_army.h"
#include "figure/figure.h"
#include "figure/route.h"
#include "map/building.h"
#include "map/figure.h"
#include "map/grid.h"
#include "map/routing.h"
#include "map/routing_terrain.h"
#include "online/upkeep.h"
#include "online/war.h"
#include "scenario/distant_battle.h"

#define WIDTH_OF_LEGION 8

int formation_legion_create_for_fort(building *fort)
{
    formation_calculate_legion_totals();

    formation *m = formation_create_legion(fort->id, fort->subtype.fort_figure_type);
    if (!m->id) {
        return 0;
    }
    figure *standard = figure_create(FIGURE_FORT_STANDARD, 0, 0, DIR_0_TOP);
    standard->building_id = fort->id;
    standard->formation_id = m->id;
    m->standard_figure_id = standard->id;

    return m->id;
}

void formation_legion_delete_for_fort(building *fort)
{
    if (fort->formation_id > 0) {
        formation *m = formation_get(fort->formation_id);
        if (m->in_use) {
            war_legion_deleted(m->id);
            upkeep_legion_deleted(m->id);
            if (m->standard_figure_id) {
                figure_delete(figure_get(m->standard_figure_id));
            }
            for (int i = 0; i < formation_num_listed_figures(m); ++i) {
                figure_get(m->figures[i])->state = FIGURE_STATE_DEAD;
            }
            formation_clear(fort->formation_id);
            formation_calculate_legion_totals();
        }
    }
}

int formation_legion_recruits_needed(void)
{
    for (int i = 1; i < formation_count(); i++) {
        formation *m = formation_get(i);
        if (m->in_use && m->is_legion && m->legion_recruit_type != LEGION_RECRUIT_NONE) {
            return 1;
        }
    }
    return 0;
}

void formation_legion_update_recruit_status(building *fort)
{
    formation *m = formation_get(fort->formation_id);
    m->legion_recruit_type = LEGION_RECRUIT_NONE;
    if (!m->is_at_fort || m->cursed_by_mars || m->num_figures == m->max_figures) {
        return;
    }
    if (m->in_distant_battle == LEGION_ON_MARCH || war_in_battle()) {
        return;
    }
    if (m->num_figures < m->max_figures) {
        int type = fort->subtype.fort_figure_type;
        if (type == FIGURE_FORT_LEGIONARY) {
            m->legion_recruit_type = LEGION_RECRUIT_LEGIONARY;
        } else if (type == FIGURE_FORT_JAVELIN) {
            m->legion_recruit_type = LEGION_RECRUIT_JAVELIN;
        } else if (type == FIGURE_FORT_MOUNTED) {
            m->legion_recruit_type = LEGION_RECRUIT_MOUNTED;
        } else if (type == FIGURE_FORT_INFANTRY) {
            m->legion_recruit_type = LEGION_RECRUIT_INFANTRY;
        } else if (type == FIGURE_FORT_ARCHER) {
            m->legion_recruit_type = LEGION_RECRUIT_ARCHER;
        }
    } else { // too many figures
        int too_many = m->num_figures - m->max_figures;
        for (int i = MAX_FORMATION_FIGURES - 1; i >= 0 && too_many > 0; i--) {
            if (m->figures[i]) {
                figure_get(m->figures[i])->action_state = FIGURE_ACTION_82_SOLDIER_RETURNING_TO_BARRACKS;
                too_many--;
            }
        }
        formation_calculate_figures();
    }
}

void formation_legion_change_layout(formation *m, int new_layout)
{
    if (new_layout == FORMATION_MOP_UP && m->layout != FORMATION_MOP_UP) {
        m->prev.layout = m->layout;
    }
    m->layout = new_layout;
}

void formation_legion_restore_layout(formation *m)
{
    if (m->layout == FORMATION_MOP_UP) {
        m->layout = m->prev.layout;
    }
}

static int prepare_to_move(formation *m)
{
    if (m->months_very_low_morale || m->months_low_morale > 1) {
        return 0;
    }
    if (m->months_low_morale == 1) {
        formation_change_morale(m, 10); // yay, we can move!
    }
    return 1;
}

static int can_move_to(const formation *m, const map_tile *tile)
{
    if (formation_is_invader(m)) {
        return map_routing_noncitizen_is_passable(tile->grid_offset); // or what they can break
    }
    map_routing_calculate_distances(m->x_home, m->y_home);
    if (map_routing_distance(tile->grid_offset) <= 0) {
        return 0; // unable to route there
    }
    if (tile->x == m->x_home && tile->y == m->y_home && !formation_is_ally(m)) {
        return 0; // use formation_legion_return_home
    }
    return 1;
}

/**
 * In a siege a soldier in a duel does what he was told as soon as it is over. In the other battles he goes on with what he did
 * before, and an order is only for those who do not fight.
 */
static void remember_order(const formation *m, figure *f, int action_state)
{
    if (war_in_battle() && f->action_state == FIGURE_ACTION_150_ATTACK && !m->months_very_low_morale &&
        m->months_low_morale <= 1) {
        f->alternative_location_index = 0;
        f->wait_ticks = 0;
        f->action_state_before_attack = action_state;
    }
}

static int get_action_after_duel(const figure *f)
{
    return f->action_state == FIGURE_ACTION_150_ATTACK ? f->action_state_before_attack : f->action_state;
}

static int is_going_home(const figure *f)
{
    int action_state = get_action_after_duel(f);
    return action_state == FIGURE_ACTION_80_SOLDIER_AT_REST || action_state == FIGURE_ACTION_81_SOLDIER_GOING_TO_FORT;
}

/** He may also stand there already, although his place in the line is another one now */
static int is_going_to_standard(const figure *f)
{
    int action_state = get_action_after_duel(f);
    return action_state == FIGURE_ACTION_83_SOLDIER_GOING_TO_STANDARD ||
        (action_state == FIGURE_ACTION_84_SOLDIER_AT_STANDARD &&
            calc_maximum_distance(f->x, f->y, f->destination_x, f->destination_y) <= WIDTH_OF_LEGION);
}

static int do_all(const formation *m, int (*is_doing)(const figure *f))
{
    for (int i = 0; i < formation_num_listed_figures(m); i++) {
        const figure *f = figure_get(m->figures[i]);
        if (f->state == FIGURE_STATE_ALIVE && f->action_state != FIGURE_ACTION_149_CORPSE &&
            f->formation_id == m->id && !is_doing(f)) {
            return 0;
        }
    }
    return 1;
}

static int is_repeated_order(const formation *m, int x, int y)
{
    return war_in_battle() && m->standard_x == x && m->standard_y == y;
}

int formation_legion_is_going_to(const formation *m, int x, int y)
{
    return is_repeated_order(m, x, y) && do_all(m, is_going_to_standard);
}

int formation_legion_is_going_home(const formation *m)
{
    return war_in_battle() && do_all(m, is_going_home);
}

void formation_legion_move_to(formation *m, const map_tile *tile)
{
    if (!can_move_to(m, tile)) {
        return;
    }
    if (m->cursed_by_mars) {
        return;
    }
    // in a siege the same order again is only for those who did not obey the first one
    int is_repeated = is_repeated_order(m, tile->x, tile->y);
    m->standard_x = tile->x;
    m->standard_y = tile->y;
    m->is_at_fort = 0;
    int figure_id = 0;
    if (!is_repeated) {
        m->target_formation_id = 0;
        figure_id = map_figure_at(tile->grid_offset);
    }
    while (figure_id) {
        figure *f = figure_get(figure_id);
        if (f->formation_id) {
            formation *l = formation_get(f->formation_id);
            if (!l->is_legion) {
                m->target_formation_id = l->id;
                break;
            }
        }

        figure_id = f->next_figure_id_on_same_tile;
    }

    if (m->morale <= 20) {
        city_warning_show(WARNING_LEGION_MORALE_TOO_LOW, NEW_WARNING_SLOT);
    }
    for (int i = 0; i < MAX_FORMATION_FIGURES && m->figures[i]; i++) {
        figure *f = figure_get(m->figures[i]);
        if (is_repeated && is_going_to_standard(f)) {
            continue;
        }
        if (f->action_state == FIGURE_ACTION_149_CORPSE ||
            f->action_state == FIGURE_ACTION_150_ATTACK) {
            remember_order(m, f, FIGURE_ACTION_83_SOLDIER_GOING_TO_STANDARD);
            continue;
        }
        if (prepare_to_move(m)) {
            f->alternative_location_index = 0;
            f->wait_ticks = 0;
            f->action_state = FIGURE_ACTION_83_SOLDIER_GOING_TO_STANDARD;
            figure_route_remove(f);
        }
    }
}

int formation_legion_can_return_to_position(const formation *m)
{
    return m->in_use && formation_is_city_legion(m) && !m->in_distant_battle && !m->cursed_by_mars &&
        m->is_at_fort && m->num_figures > 0 &&
        (m->standard_x != m->x || m->standard_y != m->y) &&
        map_grid_is_valid_offset(map_grid_offset(m->standard_x, m->standard_y));
}

void formation_legion_return_to_position(formation *m)
{
    if (!formation_legion_can_return_to_position(m)) {
        return;
    }
    map_tile tile = {
        .x = m->standard_x,
        .y = m->standard_y,
        .grid_offset = map_grid_offset(m->standard_x, m->standard_y)
    };
    formation_legion_move_to(m, &tile);
}

void formation_legion_return_to_position_all(void)
{
    for (int i = 1; i < formation_count(); i++) {
        formation_legion_return_to_position(formation_get(i));
    }
}

void formation_legion_return_home(formation *m)
{
    if (!formation_is_invader(m)) {
        map_routing_calculate_distances(m->x_home, m->y_home);
        if (map_routing_distance(map_grid_offset(m->x, m->y)) <= 0) {
            return; // unable to route home
        }
    }
    if (m->cursed_by_mars) {
        return;
    }
    m->is_at_fort = 1;
    formation_legion_restore_layout(m);
    for (int i = 0; i < MAX_FORMATION_FIGURES && m->figures[i]; i++) {
        figure *f = figure_get(m->figures[i]);
        if (f->action_state == FIGURE_ACTION_149_CORPSE ||
            f->action_state == FIGURE_ACTION_150_ATTACK) {
            remember_order(m, f, FIGURE_ACTION_81_SOLDIER_GOING_TO_FORT);
            continue;
        }
        if (prepare_to_move(m)) {
            f->action_state = FIGURE_ACTION_81_SOLDIER_GOING_TO_FORT;
            f->wait_ticks = 0;
            figure_route_remove(f);
            f->formation_at_rest = 1;
        }
    }
}

void formation_legion_return_home_all(void)
{
    for (int i = 1; i < formation_count(); i++) {
        formation *m = formation_get(i);
        if (m->in_use && formation_is_city_legion(m) && !m->is_at_fort && !m->in_distant_battle) {
            formation_legion_return_home(m);
        }
    }
}

static int dispatch_soldiers(formation *m)
{
    m->in_distant_battle = 1;
    m->is_at_fort = 0;
    for (int fig = 0; fig < formation_num_listed_figures(m); fig++) {
        if (m->figures[fig] > 0) {
            figure *f = figure_get(m->figures[fig]);
            if (!figure_is_dead(f)) {
                f->action_state = FIGURE_ACTION_87_SOLDIER_GOING_TO_DISTANT_BATTLE;
            }
        }
    }
    int strength_factor;
    if (m->has_military_training) {
        strength_factor = m->figure_type == FIGURE_FORT_LEGIONARY ? 3 : 2;
    } else {
        strength_factor = m->figure_type == FIGURE_FORT_LEGIONARY ? 2 : 1;
    }
    if (city_games_naval_battle_distant_battle_bonus_active()) {
        strength_factor += 1;
    }
    return strength_factor * m->num_figures;
}

void formation_legions_dispatch_to_distant_battle(void)
{
    int num_legions = 0;
    int roman_strength = 0;
    for (int i = 1; i < formation_count(); i++) {
        formation *m = formation_get(i);
        if (m->in_use && formation_is_city_legion(m) && m->empire_service && m->num_figures > 0 &&
            m->in_distant_battle != LEGION_ON_MARCH) {
            roman_strength += dispatch_soldiers(m);
            num_legions++;
        }
    }
    // Protect from overflow -> only stores 1 unsigned byte
    if (roman_strength > 255) {
        roman_strength = 255;
    }
    if (num_legions > 0) {
        city_games_remove_naval_battle_distant_battle_bonus();
        city_military_dispatch_to_distant_battle(roman_strength);
    }
}

static void kill_soldiers(formation *m, int kill_percentage)
{
    formation_change_morale(m, -75);
    int soldiers_total = formation_legion_count_alive_soldiers(m->id);
    int soldiers_to_kill = calc_adjust_with_percentage(soldiers_total, kill_percentage);
    if (soldiers_to_kill >= soldiers_total) {
        m->is_at_fort = 1;
        m->in_distant_battle = 0;
    }
    for (int fig = 0; fig < formation_num_listed_figures(m); fig++) {
        if (m->figures[fig] > 0) {
            figure *f = figure_get(m->figures[fig]);
            if (!figure_is_dead(f)) {
                if (soldiers_to_kill) {
                    soldiers_to_kill--;
                    f->state = FIGURE_STATE_DEAD;
                }
            }
        }
    }
}

void formation_legions_kill_in_distant_battle(int kill_percentage)
{
    for (int i = 1; i < formation_count(); i++) {
        formation *m = formation_get(i);
        if (m->in_use && m->is_legion && m->in_distant_battle == LEGION_IN_DISTANT_BATTLE) {
            kill_soldiers(m, kill_percentage);
        }
    }
}

static void return_soldiers(formation *m)
{
    m->in_distant_battle = 0;
    for (int fig = 0; fig < formation_num_listed_figures(m); fig++) {
        if (m->figures[fig] > 0) {
            figure *f = figure_get(m->figures[fig]);
            if (!figure_is_dead(f)) {
                f->action_state = FIGURE_ACTION_88_SOLDIER_RETURNING_FROM_DISTANT_BATTLE;
                f->formation_at_rest = 1;
            }
        }
    }
}

void formation_legions_return_from_distant_battle(void)
{
    for (int i = 1; i < formation_count(); i++) {
        formation *m = formation_get(i);
        if (m->in_use && m->is_legion && m->in_distant_battle == LEGION_IN_DISTANT_BATTLE) {
            return_soldiers(m);
        }
    }
}

int formation_legion_curse(void)
{
    formation *best_legion = 0;
    int best_legion_weight = 0;
    for (int i = 1; i < formation_count(); i++) {
        formation *m = formation_get(i);
        if (m->in_use == 1 && formation_is_city_legion(m)) {
            int weight = m->num_figures;
            if (m->figure_type == FIGURE_FORT_LEGIONARY) {
                weight *= 2;
            }
            if (weight > best_legion_weight) {
                best_legion_weight = weight;
                best_legion = m;
            }
        }
    }
    if (!best_legion) {
        return 0;
    }
    for (int i = 0; i < MAX_FORMATION_FIGURES; i++) {
        if (best_legion->figures[i] > 0) {
            figure_get(best_legion->figures[i])->action_state = FIGURE_ACTION_82_SOLDIER_RETURNING_TO_BARRACKS;
        }
    }
    best_legion->cursed_by_mars = 96;
    formation_calculate_figures();
    return 1;
}

static int is_legion(figure *f)
{
    if (figure_is_legion(f) || figure_is_invader(f) || f->type == FIGURE_FORT_STANDARD) {
        return war_is_legion_of_player(f->formation_id) ? f->formation_id : 0;
    }
    return 0;
}

static int is_herd(figure *f)
{
    if (figure_is_herd(f)) {
        return f->formation_id;
    }
    return 0;
}

int formation_legion_at_grid_offset(int grid_offset)
{
    return map_figure_foreach_until(grid_offset, is_legion);
}

int formation_legion_or_herd_at_grid_offset(int grid_offset)
{
    int formation_id = map_figure_foreach_until(grid_offset, is_legion);
    if (formation_id) {
        return formation_id;
    }
    return map_figure_foreach_until(grid_offset, is_herd);
}

int formation_legion_at_building(int grid_offset)
{
    int building_id = map_building_at(grid_offset);
    if (building_id > 0) {
        building *b = building_get(building_id);
        if (b->state == BUILDING_STATE_IN_USE && (building_is_fort(b->type) || b->type == BUILDING_FORT_GROUND)) {
            return b->formation_id;
        }
    }
    return 0;
}

void formation_legion_update(void)
{
    for (int i = 1; i < formation_count(); i++) {
        formation *m = formation_get(i);
        if (m->in_use != 1 || !m->is_legion) {
            continue;
        }
        formation_decrease_monthly_counters(m);
        if (city_figures_enemies() <= 0 && !formation_is_invader(m)) {
            formation_clear_monthly_counters(m);
        }
        for (int n = 0; n < MAX_FORMATION_FIGURES; n++) {
            if (figure_get(m->figures[n])->action_state == FIGURE_ACTION_150_ATTACK) {
                formation_record_fight(m);
            }
        }
        if (m->in_distant_battle == LEGION_ON_MARCH) {
            continue;
        }
        if (formation_has_low_morale(m)) {
            // flee back to fort
            for (int n = 0; n < MAX_FORMATION_FIGURES; n++) {
                figure *f = figure_get(m->figures[n]);
                if (f->action_state != FIGURE_ACTION_150_ATTACK &&
                    f->action_state != FIGURE_ACTION_149_CORPSE &&
                    f->action_state != FIGURE_ACTION_148_FLEEING) {
                    f->action_state = FIGURE_ACTION_148_FLEEING;
                    figure_route_remove(f);
                }
            }
        } else if (m->layout == FORMATION_MOP_UP) {
            if (formation_is_invader(m) || enemy_army_total_enemy_formations() +
                city_figures_rioters() +
                city_figures_attacking_natives() > 0) {
                for (int n = 0; n < MAX_FORMATION_FIGURES; n++) {
                    if (m->figures[n] != 0) {
                        figure *f = figure_get(m->figures[n]);
                        if (f->action_state != FIGURE_ACTION_150_ATTACK &&
                            f->action_state != FIGURE_ACTION_149_CORPSE) {
                            f->action_state = FIGURE_ACTION_86_SOLDIER_MOPPING_UP;
                        }
                    }
                }
            } else {
                formation_legion_restore_layout(m);
            }
        }
    }
}

void formation_legion_decrease_damage(void)
{
    for (unsigned int i = 1; i < figure_count(); i++) {
        figure *f = figure_get(i);
        if (f->state == FIGURE_STATE_ALIVE && figure_is_legion(f)) {
            if (f->action_state == FIGURE_ACTION_80_SOLDIER_AT_REST) {
                if (f->damage) {
                    f->damage--;
                }
            }
        }
    }
}
