#include "battle_info.h"

#include "city/view.h"
#include "core/calc.h"
#include "figure/figure.h"
#include "figure/formation.h"
#include "figure/formation_legion.h"
#include "map/grid.h"
#include "online/client/empire.h"
#include "online/client/net.h"
#include "online/war.h"

#include <string.h>


/** In tiles, between a legion that fights and the soldiers that it fights against */
#define DISTANCE_OF_FIGHT 8

/** In tiles, from the standard: whoever finds his place taken stands beside the others */
#define DISTANCE_IN_PLACE 8

static struct {
    int64_t battle;
    int buildings_destroyed;
    int buildings_before;
    int has_ended;
    int attacker_won;
} data;

void online_battle_info_start(int64_t battle)
{
    memset(&data, 0, sizeof(data));
    data.battle = battle;
    war_set_player_faction(online_battle_info_my_faction());
}

void online_battle_info_handle_event(const sim_event *event)
{
    if (event->type == SIM_EVT_BATTLE_ENDED) {
        data.has_ended = 1;
        data.attacker_won = event->args[2] == SIM_FACTION_ATTACKER;
        data.buildings_destroyed = event->args[4];
        data.buildings_before = event->args[5];
    }
}

int online_battle_info_my_faction(void)
{
    cn_battle battle;
    int is_attacker = data.battle && online_empire_find_battle(data.battle, &battle) &&
        battle.my_faction == SIM_FACTION_ATTACKER;
    return is_attacker ? SIM_FACTION_ATTACKER : SIM_FACTION_CITY;
}

int online_battle_info_is_watching(void)
{
    cn_battle battle;
    return data.battle && online_empire_find_battle(data.battle, &battle) && battle.my_faction == SIM_FACTION_ALLY;
}

int online_battle_info_obeys(int formation_id)
{
    online_battle_legion legions[2 * ONLINE_MAX_LEGIONS];
    int count = online_battle_info_legions(online_battle_info_my_faction(), legions, 2 * ONLINE_MAX_LEGIONS);
    for (int i = 0; i < count; i++) {
        if (legions[i].formation_id == formation_id) {
            return legions[i].alive > 0 && !legions[i].is_broken && !legions[i].is_retreating;
        }
    }
    return 0;
}

int online_battle_info_get(online_battle_info *info)
{
    memset(info, 0, sizeof(online_battle_info));
    if (!data.battle) {
        return 0;
    }
    info->my_faction = online_battle_info_my_faction();
    info->has_ended = data.has_ended;
    info->attacker_won = data.attacker_won;
    info->buildings_destroyed = data.buildings_destroyed;
    int buildings_before = data.buildings_before;

    cn_battle battle;
    if (online_empire_find_battle(data.battle, &battle)) {
        info->millis_left = battle.ends - cn_server_time();
        info->is_fighting = !battle.is_over;
        if (battle.is_over) {
            info->has_ended = 1;
            info->attacker_won = battle.attacker_won;
            info->buildings_destroyed = battle.buildings_destroyed;
        }
    }
    war_battle_info war;
    if (war_get_battle(&war)) {
        info->is_fighting = war.is_fighting;
        info->has_ended = war.has_ended;
        info->attacker_won = war.winner == SIM_FACTION_ATTACKER;
        info->is_enemy_human = SIM_CONTROL_HUMAN ==
            (info->my_faction == SIM_FACTION_CITY ? war.attacker_control : war.city_control);
        info->millis_left = (int64_t) war.ticks_left * MILLIS_PER_TICK;
        info->has_objective = 1;
        info->objective_x = war.objective_x;
        info->objective_y = war.objective_y;
        info->objective_radius = war.objective_radius;
        info->capture_percent = war.capture_ticks_needed > 0 ? war.capture_ticks * 100 / war.capture_ticks_needed : 0;
        info->capture_millis = (int64_t) war.capture_ticks * MILLIS_PER_TICK;
        info->truce_millis_left = (int64_t) war.truce_ticks_left * MILLIS_PER_TICK;
        info->capture_millis_needed = (int64_t) war.capture_ticks_needed * MILLIS_PER_TICK;
        info->stage = war.stage;
        info->is_garrison_broken = war.rout_ticks > 0;
        info->garrison_millis_left = (int64_t) (war.rout_ticks_needed - war.rout_ticks) * MILLIS_PER_TICK;
        info->breach_x = war.wall_x;
        info->breach_y = war.wall_y;
        info->buildings_destroyed = war.buildings_destroyed;
        info->damage_cap_percent = war.damage_cap_percent;
        buildings_before = war.buildings_before;
    }
    if (info->millis_left < 0) {
        info->millis_left = 0;
    }
    info->damage_percent = buildings_before > 0 ? info->buildings_destroyed * 100 / buildings_before : 0;
    return 1;
}

/** Soldiers also fight against prefects and others who pass by: that is not a battle */
static int has_enemy_soldiers_near(const online_battle_legion *legion, int is_invader)
{
    for (int i = 1; i < formation_count(); i++) {
        const formation *m = formation_get(i);
        if (m->in_use != 1 || !m->is_legion || formation_is_invader(m) == is_invader || m->in_distant_battle) {
            continue;
        }
        for (int n = 0; n < MAX_FORMATION_FIGURES; n++) {
            const figure *f = figure_get(m->figures[n]);
            if (m->figures[n] && f->state == FIGURE_STATE_ALIVE &&
                calc_maximum_distance(legion->x, legion->y, f->x, f->y) <= DISTANCE_OF_FIGHT) {
                return 1;
            }
        }
    }
    return 0;
}

static int is_alive(const figure *f)
{
    return f->state == FIGURE_STATE_ALIVE && f->action_state != FIGURE_ACTION_149_CORPSE;
}

/** A soldier in a fight keeps the order that he had before, and most of what a player takes for disobedience is this */
static void count_soldiers(online_battle_legion *legion, const formation *m)
{
    legion->is_at_fort = m->is_at_fort && !formation_is_invader(m);
    legion->going_x = legion->is_at_fort ? m->x : m->standard_x;
    legion->going_y = legion->is_at_fort ? m->y : m->standard_y;
    legion->num_fighting = legion->num_marching = legion->num_in_place = legion->distance_left = 0;
    for (int i = 0; i < MAX_FORMATION_FIGURES; i++) {
        const figure *f = figure_get(m->figures[i]);
        if (!m->figures[i] || !is_alive(f)) {
            continue;
        }
        int distance = calc_maximum_distance(f->x, f->y, legion->going_x, legion->going_y);
        if (f->action_state == FIGURE_ACTION_150_ATTACK) {
            legion->num_fighting++;
        } else if (f->action_state == FIGURE_ACTION_80_SOLDIER_AT_REST ||
            (f->action_state == FIGURE_ACTION_84_SOLDIER_AT_STANDARD && distance <= DISTANCE_IN_PLACE)) {
            legion->num_in_place++;
            continue;
        } else if (f->action_state == FIGURE_ACTION_81_SOLDIER_GOING_TO_FORT ||
            f->action_state == FIGURE_ACTION_83_SOLDIER_GOING_TO_STANDARD) {
            legion->num_marching++;
        }
        legion->distance_left += distance;
    }
}

static void fill_legion(online_battle_legion *legion, const formation *m)
{
    legion->formation_id = (int) m->id;
    legion->figure_type = m->figure_type;
    legion->initial = m->max_figures;
    legion->alive = m->num_figures;
    legion->morale = m->morale;
    legion->is_broken = 0;
    legion->can_rally = 0;
    legion->is_under_fire = m->missile_attack_timeout > 0;
    legion->is_retreating = 0;
    legion->is_cursed = m->cursed_by_mars > 0;
    legion->layout = m->layout;
    legion->direction = m->layout == FORMATION_MOP_UP || m->direction < DIR_0_TOP || m->direction > DIR_7_TOP_LEFT ?
        -1 : m->direction;
    war_stance_info stance;
    war_get_stance(m->id, &stance);
    legion->holds_place = stance.stance == SIM_STANCE_HOLD;
    // where it is, not where it goes
    legion->x = m->x_home;
    legion->y = m->y_home;
    for (int i = 0; i < MAX_FORMATION_FIGURES; i++) {
        const figure *f = figure_get(m->figures[i]);
        if (m->figures[i] && f->state == FIGURE_STATE_ALIVE) {
            legion->x = f->x;
            legion->y = f->y;
            break;
        }
    }
    count_soldiers(legion, m);
    legion->is_fighting = m->recent_fight > 0 && !war_is_truce() &&
        has_enemy_soldiers_near(legion, formation_is_invader(m));
    legion->ally_city = 0;
    legion->image_id = m->legion_flag_id;
    legion->name_group = m->legion_name_group;
    legion->name_id = m->legion_name_id;
}

static int64_t city_of_ally(int slot)
{
    for (int i = 0; i < cn_helper_count(data.battle); i++) {
        cn_helper helper;
        if (cn_helper_get(data.battle, i, &helper) && slot >= helper.first_legion &&
            slot < helper.first_legion + helper.legions) {
            return helper.city;
        }
    }
    return -1; // nobody that is known, but not the city
}

int online_battle_info_legions(int faction, online_battle_legion *legions, int max)
{
    war_legion_info list[2 * ONLINE_MAX_LEGIONS];
    int count = 0;
    if (war_in_battle()) {
        count = war_get_legions(faction, list, max < 2 * ONLINE_MAX_LEGIONS ? max : 2 * ONLINE_MAX_LEGIONS);
        for (int i = 0; i < count; i++) {
            fill_legion(&legions[i], formation_get(list[i].formation_id));
            legions[i].number = i + 1;
            legions[i].initial = list[i].initial;
            legions[i].alive = list[i].alive;
            legions[i].morale = list[i].morale;
            legions[i].is_broken = list[i].is_broken;
            legions[i].can_rally = list[i].is_broken && list[i].can_rally;
            legions[i].is_retreating = list[i].is_retreating;
            legions[i].ally_city = list[i].faction == SIM_FACTION_ALLY ? city_of_ally(list[i].slot) : 0;
        }
        return count;
    }
    if (faction != SIM_FACTION_CITY) {
        return 0;
    }
    for (int i = 1; i < formation_count() && count < max; i++) {
        const formation *m = formation_get(i);
        if (m->in_use == 1 && formation_is_city_legion(m)) {
            fill_legion(&legions[count], m);
            legions[count].number = count + 1;
            count++;
        }
    }
    return count;
}

int online_battle_info_own_legion_at(int grid_offset)
{
    // online/war.c makes it answer only with the legions of this player
    int formation_id = formation_legion_at_grid_offset(grid_offset);
    if (formation_id <= 0) {
        return 0;
    }
    const formation *m = formation_get(formation_id);
    int is_mine = formation_is_invader(m) == (online_battle_info_my_faction() == SIM_FACTION_ATTACKER);
    return is_mine && !m->in_distant_battle ? formation_id : 0;
}

int online_battle_info_soldiers(int formation_id, map_point *tiles, int max)
{
    const formation *m = formation_get(formation_id);
    int count = 0;
    for (int i = 0; i < MAX_FORMATION_FIGURES && count < max; i++) {
        const figure *f = figure_get(m->figures[i]);
        if (m->figures[i] && is_alive(f)) {
            tiles[count].x = f->x;
            tiles[count++].y = f->y;
        }
    }
    return count;
}

int online_battle_info_can_use_layout(int formation_id, int layout)
{
    return war_can_use_layout(formation_id, layout);
}

void online_battle_info_go_to_own_legions(void)
{
    online_battle_legion legions[2 * ONLINE_MAX_LEGIONS];
    int count = online_battle_info_legions(online_battle_info_my_faction(), legions, 2 * ONLINE_MAX_LEGIONS);
    for (int i = 0; i < count; i++) {
        if (legions[i].alive > 0) {
            city_view_go_to_grid_offset(map_grid_offset(legions[i].x, legions[i].y));
            return;
        }
    }
}

int online_battle_info_rally_point(int formation_id, int *x, int *y, int *layout)
{
    return war_get_rally_point(formation_id, x, y, layout);
}

int online_battle_info_doctrine(void)
{
    return war_get_defense_doctrine();
}
