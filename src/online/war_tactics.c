#include "war.h"

#include "core/calc.h"
#include "figure/formation_legion.h"
#include "online/war_internal.h"

/**
 * @file
 * What a commander can do in a siege besides sending his legions somewhere. Nobody has to use any of it.
 */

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
