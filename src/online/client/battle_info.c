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

#define MILLIS_PER_TICK 50

/** In tiles, between a legion that fights and the soldiers that it fights against */
#define DISTANCE_OF_FIGHT 8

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
    if (data.battle && online_empire_find_battle(data.battle, &battle) && battle.my_faction != SIM_FACTION_NONE) {
        return battle.my_faction;
    }
    return SIM_FACTION_CITY;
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
static int has_enemy_soldiers_near(const online_battle_legion *legion, int faction)
{
    for (int i = 1; i < formation_count(); i++) {
        const formation *m = formation_get(i);
        if (m->in_use != 1 || !m->is_legion || m->faction_id == faction || m->in_distant_battle) {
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
    legion->layout = m->layout;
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
    legion->is_fighting = m->recent_fight > 0 && has_enemy_soldiers_near(legion, m->faction_id);
    legion->image_id = m->legion_flag_id;
    legion->name_group = m->legion_name_group;
    legion->name_id = m->legion_name_id;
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
    return m->faction_id == online_battle_info_my_faction() && !m->in_distant_battle ? formation_id : 0;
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
