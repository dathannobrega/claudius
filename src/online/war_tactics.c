#include "war.h"

#include "core/calc.h"
#include "figure/formation_legion.h"
#include "online/war_internal.h"

/**
 * @file
 * What a commander can do in a siege besides sending his legions somewhere. Nobody has to use any of it.
 */

/* From the standard to the last soldier of the line, and a step or two more */
#define WIDTH_OF_LINE 8

static int get_index(int formation_id)
{
    const war_participant *participant = war_is_fighting() ? war_battle_get_participant(formation_id) : 0;
    return participant ? (int) (participant - war.battle.participants) : -1;
}

int war_is_withdrawing(int formation_id)
{
    if (!war_is_fighting() || war.tactics.last_withdrawal_ends <= war.battle.ticks) {
        return 0; // the usual case
    }
    int index = get_index(formation_id);
    return index >= 0 && war.tactics.withdraws_until[index] > war.battle.ticks;
}

static int is_in_fight(const formation *m)
{
    for (int i = 0; i < formation_num_listed_figures(m); i++) {
        const figure *f = figure_get(m->figures[i]);
        if (war_is_soldier_of(f, m->id) && f->action_state == FIGURE_ACTION_150_ATTACK) {
            return 1;
        }
    }
    return 0;
}

static war_plan *find_plan(int formation_id)
{
    for (int i = 0; i < WAR_MAX_RALLY_POINTS; i++) {
        if (war.plans[i].formation_id == formation_id) {
            return &war.plans[i];
        }
    }
    return 0;
}

void war_tactics_legion_added(const war_participant *participant)
{
    const war_plan *plan = participant->faction == SIM_FACTION_CITY ? find_plan(participant->formation_id) : 0;
    war.tactics.stance[participant - war.battle.participants] = plan ? plan->stance : SIM_STANCE_NONE;
}

void war_tactics_legion_deleted(int formation_id)
{
    war_plan *plan = formation_id ? find_plan(formation_id) : 0;
    if (plan) {
        *plan = (war_plan) { 0 };
    }
}

static int set_plan(int formation_id, int stance)
{
    war_tactics_legion_deleted(formation_id);
    if (stance == SIM_STANCE_NONE) {
        return SIM_OK;
    }
    war_plan *plan = find_plan(0);
    if (!plan) {
        return SIM_ERR_REJECTED;
    }
    *plan = (war_plan) { formation_id, stance };
    return SIM_OK;
}

static void set_post(int index, int x, int y, int layout)
{
    war.tactics.post_x[index] = x;
    war.tactics.post_y[index] = y;
    war.tactics.post_layout[index] = layout;
}

int war_order_stance(formation *m, int stance)
{
    if (stance < SIM_STANCE_NONE || stance >= SIM_STANCE_MAX) {
        return SIM_ERR_BAD_ARGS;
    }
    if (!war_in_battle()) {
        return formation_is_city_legion(m) ? set_plan(m->id, stance) : SIM_ERR_NOT_ALLOWED;
    }
    const war_participant *participant = war_battle_get_participant(m->id);
    if (!participant) {
        return SIM_ERR_REJECTED;
    }
    int index = (int) (participant - war.battle.participants);
    war.tactics.stance[index] = stance;
    war.tactics.front[index] = 0;
    if (!war.tactics.post_x[index] && !m->is_at_fort) {
        set_post(index, m->standard_x, m->standard_y, m->layout);
    }
    return SIM_OK;
}

void war_tactics_order_given(const formation *m, const sim_input *input)
{
    int index = get_index(m->id);
    if (index < 0) {
        return;
    }
    switch (input->type) {
        case SIM_CMD_LEGION_MOVE:
        case SIM_CMD_LEGION_WITHDRAW:
            if (m->standard_x == input->args[1] && m->standard_y == input->args[2]) {
                set_post(index, m->standard_x, m->standard_y, m->layout);
            } else {
                set_post(index, 0, 0, 0); // it was its fort
            }
            war.tactics.doing[index] = WAR_STANCE_OBEYS;
            break;
        case SIM_CMD_LEGION_LAYOUT:
            war.tactics.post_layout[index] = m->layout;
            war.tactics.doing[index] = WAR_STANCE_IN_PLACE;
            break;
        case SIM_CMD_LEGION_RETURN:
            set_post(index, 0, 0, 0);
            war.tactics.doing[index] = WAR_STANCE_IN_PLACE;
            break;
        default:
            return;
    }
    war.tactics.doing_since[index] = war.battle.ticks;
}

int war_front(int formation_id)
{
    int index = get_index(formation_id);
    return index >= 0 ? war.tactics.front[index] - 1 : -1;
}

void war_tactics_leave_line(const formation *m)
{
    int index = get_index(m->id);
    if (index >= 0) {
        war.tactics.front[index] = 0;
    }
}

void war_tactics_turn(formation *m, int direction)
{
    int index = get_index(m->id);
    if (index >= 0 && direction >= DIR_0_TOP && direction < DIR_8_NONE && !is_in_fight(m)) {
        war.tactics.front[index] = direction + 1;
        m->direction = direction;
    }
}

/** @return 1 if it is where its line is, and still a line */
static int is_in_line(const formation *m, int x, int y)
{
    return m->layout != FORMATION_MOP_UP && !formation_has_low_morale(m) &&
        calc_maximum_distance(x, y, m->standard_x, m->standard_y) <= WIDTH_OF_LINE;
}

static int get_damage_in_line(const formation *m)
{
    return war_number(formation_is_invader(m) ? SIM_WAR_DAMAGE_IN_LINE_OF_ATTACKERS : SIM_WAR_DAMAGE_IN_LINE_OF_CITY);
}

int war_blow_percentage(const figure *f, const figure *target)
{
    int front = war_front(target->formation_id);
    const formation *m = formation_get(target->formation_id);
    if (front < 0 || f->attack_direction >= DIR_8_NONE || !is_in_line(m, target->x, target->y)) {
        return 100;
    }
    // from where the blow comes, compared with where the legion looks
    int difference = (f->attack_direction + 4 - front + 8) % 8;
    return difference >= 3 && difference <= 5 ? war_number(SIM_WAR_DAMAGE_BEHIND_LINE) : get_damage_in_line(m);
}

int war_are_valid_plans(const war_plan *plans)
{
    for (int i = 0; i < WAR_MAX_RALLY_POINTS; i++) {
        if (!plans[i].formation_id) {
            if (plans[i].stance) {
                return 0;
            }
            continue;
        }
        const formation *m = war_get_legion(plans[i].formation_id);
        if (!m || !formation_is_city_legion(m) || plans[i].stance <= SIM_STANCE_NONE || plans[i].stance >= SIM_STANCE_MAX) {
            return 0;
        }
    }
    return 1;
}

void war_get_stance(int formation_id, war_stance_info *info)
{
    *info = (war_stance_info) { .front = -1 };
    const formation *m = war_get_legion(formation_id);
    if (!m) {
        return;
    }
    info->damage_in_line = get_damage_in_line(m);
    info->damage_behind_line = war_number(SIM_WAR_DAMAGE_BEHIND_LINE);
    const war_participant *participant = war_in_battle() ? war_battle_get_participant(formation_id) : 0;
    if (participant) {
        int index = (int) (participant - war.battle.participants);
        info->can_choose = 1;
        info->stance = war.tactics.stance[index];
        info->action = war.tactics.doing[index];
        info->front = is_in_line(m, m->x_home, m->y_home) ? war.tactics.front[index] - 1 : -1;
    } else if (!war_in_battle() && formation_is_city_legion(m)) {
        const war_plan *plan = find_plan(formation_id);
        info->can_choose = 1;
        info->stance = plan ? plan->stance : SIM_STANCE_NONE;
    }
}

void war_get_withdrawal(int formation_id, war_withdrawal *withdrawal)
{
    *withdrawal = (war_withdrawal) { .state = WAR_WITHDRAWAL_IMPOSSIBLE, .morale_cost = war_number(SIM_WAR_WITHDRAWAL_MORALE) };
    const formation *m = war_get_legion(formation_id);
    int index = m && !m->in_distant_battle && !m->cursed_by_mars ? get_index(formation_id) : -1;
    if (index < 0) {
        return;
    }
    int ticks = war.battle.ticks;
    int next = war.tactics.withdraws_again[index];
    withdrawal->ticks_left = next > ticks ? next - ticks : 0;
    withdrawal->state = formation_has_low_morale(m) ? WAR_WITHDRAWAL_BROKEN :
        war_is_withdrawing(formation_id) ? WAR_WITHDRAWAL_GOES_ON :
        !is_in_fight(m) ? WAR_WITHDRAWAL_NO_FIGHT :
        withdrawal->ticks_left ? WAR_WITHDRAWAL_TOO_SOON : WAR_WITHDRAWAL_READY;
}

int war_order_withdraw(formation *m, int x, int y)
{
    int result = war_check_move(m, x, y);
    if (result != SIM_OK) {
        return result;
    }
    war_withdrawal withdrawal;
    war_get_withdrawal(m->id, &withdrawal);
    if (withdrawal.state == WAR_WITHDRAWAL_TOO_SOON) {
        return SIM_ERR_REJECTED;
    }
    if (withdrawal.state == WAR_WITHDRAWAL_READY) {
        int index = get_index(m->id);
        war.tactics.withdraws_until[index] = war.battle.ticks + war_number(SIM_WAR_WITHDRAWAL_TICKS);
        war.tactics.withdraws_again[index] = war.battle.ticks + war_number(SIM_WAR_WITHDRAWAL_WAIT_TICKS);
        war.tactics.last_withdrawal_ends = war.tactics.withdraws_until[index];
        war_battle_leave_fight(m);
        m->recent_fight = 0;
        // it never breaks a legion by itself
        int cost = calc_bound(m->morale - WAR_BREAKING_MORALE - 1, 0, war_number(SIM_WAR_WITHDRAWAL_MORALE));
        formation_change_morale(m, -cost);
    }
    // or they would turn back to whoever they see
    formation_legion_restore_layout(m);
    return war_order_move(m, x, y);
}
