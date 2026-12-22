#include "battle_info.h"

#include "city/view.h"
#include "figure/figure.h"
#include "figure/formation.h"
#include "figure/formation_legion.h"
#include "map/grid.h"
#include "online/client/empire.h"
#include "online/client/net.h"
#include "online/war.h"

#include <string.h>

/*
 * 1 when online/war.h has war_get_battle(), war_get_legions(), war_get_rally_point()... (branch online-war).
 * Until then what can be known comes from the formations and from the world server, and nobody can invade.
 */
#ifndef ONLINE_WAR_HAS_GETTERS
#define ONLINE_WAR_HAS_GETTERS 0
#endif

#define MILLIS_PER_TICK 50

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
#if ONLINE_WAR_HAS_GETTERS
    war_set_player_faction(online_battle_info_my_faction());
#endif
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
#if ONLINE_WAR_HAS_GETTERS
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
        info->buildings_destroyed = war.buildings_destroyed;
        info->damage_cap_percent = war.damage_cap_percent;
        buildings_before = war.buildings_before;
    }
#endif
    if (info->millis_left < 0) {
        info->millis_left = 0;
    }
    info->damage_percent = buildings_before > 0 ? info->buildings_destroyed * 100 / buildings_before : 0;
    return 1;
}

static void fill_legion(online_battle_legion *legion, const formation *m)
{
    legion->formation_id = (int) m->id;
    legion->figure_type = m->figure_type;
    legion->initial = m->max_figures;
    legion->alive = m->num_figures;
    legion->morale = m->morale;
    legion->is_broken = 0;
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
    legion->image_id = m->legion_flag_id;
    legion->name_group = m->legion_name_group;
    legion->name_id = m->legion_name_id;
}

#if ONLINE_WAR_HAS_GETTERS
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
#else
int online_battle_info_legions(int faction, online_battle_legion *legions, int max)
{
    int count = 0;
    for (int i = 1; i < formation_count() && count < max; i++) {
        const formation *m = formation_get(i);
        if (m->in_use == 1 && m->is_legion && m->faction_id == faction) {
            fill_legion(&legions[count], m);
            legions[count].number = count + 1;
            count++;
        }
    }
    return count;
}
#endif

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
#if ONLINE_WAR_HAS_GETTERS
    return war_can_use_layout(formation_id, layout);
#else
    const formation *m = formation_get(formation_id);
    int is_infantry = m->figure_type == FIGURE_FORT_LEGIONARY || m->figure_type == FIGURE_FORT_INFANTRY;
    switch (layout) {
        case FORMATION_COLUMN:
            return is_infantry && m->has_military_training;
        case FORMATION_SINGLE_LINE_1:
        case FORMATION_SINGLE_LINE_2:
            return !is_infantry;
        case FORMATION_DOUBLE_LINE_1:
        case FORMATION_DOUBLE_LINE_2:
        case FORMATION_MOP_UP:
            return 1;
        default:
            return 0;
    }
#endif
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
#if ONLINE_WAR_HAS_GETTERS
    return war_get_rally_point(formation_id, x, y, layout);
#else
    return 0;
#endif
}

int online_battle_info_doctrine(void)
{
#if ONLINE_WAR_HAS_GETTERS
    return war_get_defense_doctrine();
#else
    return SIM_DOCTRINE_DEFEND_GATES;
#endif
}
