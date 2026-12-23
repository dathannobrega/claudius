#include "emperor.h"

#include "city/data_private.h"
#include "city/finance.h"
#include "city/message.h"
#include "city/race_bet.h"
#include "city/ratings.h"
#include "core/calc.h"
#include "figure/formation.h"
#include "game/campaign.h"
#include "game/difficulty.h"
#include "game/time.h"
#include "online/absence.h"
#include "online/sim.h"
#include "online/sim_rules.h"
#include "scenario/property.h"
#include "scenario/invasion.h"

/** Online the choices in the windows belong to this player only, they reach the city with the commands */
static struct {
    int gift_size;
    int donation;
} online_selection = { GIFT_MODEST, 0 };

#define RANKS 11

static const int SALARY_PERCENTAGE_FOR_RANK[11] = { 0, 2, 5, 8, 12, 20, 30, 40, 60, 80, 100 };

static const struct {
    int base;
    int savings_divisor;
} GIFT_DATA[GIFT_MAX] = {
    {20, 8},
    {50, 4},
    {100, 2}
};

static int cheated_invasion = 0;

void city_emperor_init_scenario(int rank)
{
    city_data.ratings.favor = scenario_starting_favor();
    city_data.emperor.personal_savings = scenario_starting_personal_savings();
    city_data.emperor.player_rank = rank;
    city_data.emperor.caesar_salary = scenario_property_caesar_salary();
    if (city_data.emperor.caesar_salary == 0) {
        city_data.emperor.caesar_salary = 100;
    }
    int salary_rank = rank;
    if (!game_campaign_is_active()) {
        city_data.emperor.personal_savings = 0;
        city_data.emperor.player_rank = scenario_property_player_rank();
        salary_rank = scenario_property_player_rank();
    }
    if (salary_rank > 10) {
        salary_rank = 10;
    }
    city_emperor_set_salary_rank(salary_rank);
}

static void update_debt_state(void)
{
    if (city_data.finance.treasury >= 0) {
        city_data.emperor.months_in_debt = -1;
        return;
    }
    if (city_data.emperor.debt_state == 0) {
        // provide bailout
        int rescue_loan = difficulty_adjust_money(scenario_rescue_loan());
        city_finance_process_donation(rescue_loan);
        city_finance_calculate_totals();

        city_data.emperor.debt_state = 1;
        city_data.emperor.months_in_debt = 0;
        city_message_post(1, MESSAGE_CITY_IN_DEBT, 0, 0);
        city_ratings_reduce_prosperity_after_bailout();
    } else if (city_data.emperor.debt_state == 1) {
        city_data.emperor.debt_state = 2;
        city_data.emperor.months_in_debt = 0;
        city_message_post(1, MESSAGE_CITY_IN_DEBT_AGAIN, 0, 0);
        city_ratings_change_favor(-5);
    } else if (city_data.emperor.debt_state == 2) {
        if (city_data.emperor.months_in_debt == -1) {
            city_message_post(1, MESSAGE_CITY_IN_DEBT_AGAIN, 0, 0);
            city_data.emperor.months_in_debt = 0;
        }
        if (game_time_day() == 0) {
            city_data.emperor.months_in_debt++;
        }
        if (city_data.emperor.months_in_debt >= 12) {
            city_data.emperor.debt_state = 3;
            city_data.emperor.months_in_debt = 0;
            if (!city_data.figure.imperial_soldiers) {
                city_message_post(1, MESSAGE_CITY_STILL_IN_DEBT, 0, 0);
                city_ratings_change_favor(-10);
            }
        }
    } else if (city_data.emperor.debt_state == 3) {
        if (city_data.emperor.months_in_debt == -1) {
            city_message_post(1, MESSAGE_CITY_STILL_IN_DEBT, 0, 0);
            city_data.emperor.months_in_debt = 0;
        }
        if (game_time_day() == 0) {
            city_data.emperor.months_in_debt++;
        }
        if (city_data.emperor.months_in_debt >= 12) {
            city_data.emperor.debt_state = 4;
            city_data.emperor.months_in_debt = 0;
            if (!city_data.figure.imperial_soldiers) {
                city_ratings_limit_favor(10);
            }
        }
    }
}

static void process_caesar_invasion(void)
{
    if (city_data.figure.imperial_soldiers && !cheated_invasion) {
        // caesar invasion in progress
        city_data.emperor.invasion.duration_day_countdown--;
        if (city_data.ratings.favor >= difficulty_favor_to_stop_emperor_attack() && city_data.emperor.invasion.duration_day_countdown < 176) {
            formation_caesar_retreat();
            if (!city_data.emperor.invasion.retreat_message_shown) {
                city_data.emperor.invasion.retreat_message_shown = 1;
                city_message_post(1, MESSAGE_CAESAR_ARMY_RETREAT, 0, 0);
            }
        } else if (city_data.ratings.favor >= difficulty_favor_to_pause_emperor_attack()) {
            if (city_data.emperor.invasion.duration_day_countdown > 0) {
                formation_caesar_pause();
            } else if (city_data.emperor.invasion.duration_day_countdown == 0) {
                // a year has passed (11 months), siege goes on
                city_message_post(1, MESSAGE_CAESAR_ARMY_CONTINUE, 0, 0);
            }
        }
    } else if (city_data.emperor.invasion.soldiers_killed
        && city_data.emperor.invasion.soldiers_killed >= city_data.emperor.invasion.size) {
        // player defeated caesar army
        city_data.emperor.invasion.size = 0;
        city_data.emperor.invasion.soldiers_killed = 0;
        if (city_data.ratings.favor < difficulty_favor_to_stop_emperor_attack()) {
            city_ratings_change_favor(10);
            if (city_data.emperor.invasion.count < 2) {
                city_message_post(1, MESSAGE_CAESAR_RESPECT_1, 0, 0);
            } else if (city_data.emperor.invasion.count < 3) {
                city_message_post(1, MESSAGE_CAESAR_RESPECT_2, 0, 0);
            } else {
                city_message_post(1, MESSAGE_CAESAR_RESPECT_3, 0, 0);
            }
        }
    } else if (city_data.emperor.invasion.days_until_invasion <= 0) {
        if (city_data.ratings.favor <= 10) {
            // warn player that caesar is angry and will invade in a year
            city_data.emperor.invasion.warnings_given++;
            city_data.emperor.invasion.days_until_invasion = 192;
            if (city_data.emperor.invasion.warnings_given <= 1) {
                city_message_post(1, MESSAGE_CAESAR_ANGER, 0, 0);
            }
        }
    } else {
        city_data.emperor.invasion.days_until_invasion--;
        if (city_data.emperor.invasion.days_until_invasion == 0) {
            // invade!
            int size;
            if (city_data.emperor.invasion.count == 0) {
                size = 32;
            } else if (city_data.emperor.invasion.count == 1) {
                size = 64;
            } else if (city_data.emperor.invasion.count == 2) {
                size = 96;
            } else {
                size = 144;
            }
            if (scenario_invasion_start_from_caesar(size)) {
                cheated_invasion = 0;
                city_data.emperor.invasion.count++;
                city_data.emperor.invasion.duration_day_countdown = 192;
                city_data.emperor.invasion.retreat_message_shown = 0;
                city_data.emperor.invasion.size = size;
                city_data.emperor.invasion.soldiers_killed = 0;
            }
        }
    }
}

void city_emperor_update(void)
{
    if (!absence_protects_city()) {
        update_debt_state();
    }
    if (!sim_is_online() || sim_rules_scenario_invasions()) {
        process_caesar_invasion();
    }
}

static int *selected_gift_size(void)
{
    return sim_is_online() ? &online_selection.gift_size : &city_data.emperor.selected_gift_size;
}

static int *donation_amount(void)
{
    return sim_is_online() ? &online_selection.donation : &city_data.emperor.donate_amount;
}

void city_emperor_init_selected_gift(void)
{
    int *selected_size = selected_gift_size();
    if (*selected_size == GIFT_LAVISH && !city_emperor_can_send_gift(GIFT_LAVISH)) {
        *selected_size = GIFT_GENEROUS;
    }
    if (*selected_size == GIFT_GENEROUS && !city_emperor_can_send_gift(GIFT_GENEROUS)) {
        *selected_size = GIFT_MODEST;
    }
}

int city_emperor_set_gift_size(int size)
{
    if (city_data.emperor.gifts[size].cost <= city_data.emperor.personal_savings) {
        *selected_gift_size() = size;
        return 1;
    } else {
        return 0;
    }
}

int city_emperor_selected_gift_size(void)
{
    return *selected_gift_size();
}

const emperor_gift *city_emperor_get_gift(int size)
{
    return &city_data.emperor.gifts[size];
}

int city_emperor_can_send_gift(int size)
{
    return city_data.emperor.gifts[size].cost <= city_data.emperor.personal_savings - city_data.games.bet_amount;
}

void city_emperor_calculate_gift_costs(void)
{
    int savings = city_data.emperor.personal_savings;
    city_data.emperor.gifts[GIFT_MODEST].cost = savings / GIFT_DATA[GIFT_MODEST].savings_divisor + calc_adjust_with_percentage(GIFT_DATA[GIFT_MODEST].base, city_data.emperor.caesar_salary);
    city_data.emperor.gifts[GIFT_GENEROUS].cost = savings / GIFT_DATA[GIFT_GENEROUS].savings_divisor + calc_adjust_with_percentage(GIFT_DATA[GIFT_GENEROUS].base, city_data.emperor.caesar_salary);
    city_data.emperor.gifts[GIFT_LAVISH].cost = savings / GIFT_DATA[GIFT_LAVISH].savings_divisor + calc_adjust_with_percentage(GIFT_DATA[GIFT_LAVISH].base, city_data.emperor.caesar_salary);
}

void city_emperor_send_gift(int size)
{
    if (size < GIFT_MODEST || size > GIFT_LAVISH) {
        return;
    }
    int cost = city_data.emperor.gifts[size].cost;

    if (cost > city_data.emperor.personal_savings) {
        return;
    }

    if (city_data.emperor.gift_overdose_penalty <= 0) {
        city_data.emperor.gift_overdose_penalty = 1;
        if (size == GIFT_MODEST) {
            city_ratings_change_favor(3);
        } else if (size == GIFT_GENEROUS) {
            city_ratings_change_favor(5);
        } else if (size == GIFT_LAVISH) {
            city_ratings_change_favor(10);
        }
    } else if (city_data.emperor.gift_overdose_penalty == 1) {
        city_data.emperor.gift_overdose_penalty = 2;
        if (size == GIFT_MODEST) {
            city_ratings_change_favor(1);
        } else if (size == GIFT_GENEROUS) {
            city_ratings_change_favor(3);
        } else if (size == GIFT_LAVISH) {
            city_ratings_change_favor(5);
        }
    } else if (city_data.emperor.gift_overdose_penalty == 2) {
        city_data.emperor.gift_overdose_penalty = 3;
        if (size == GIFT_MODEST) {
            city_ratings_change_favor(0);
        } else if (size == GIFT_GENEROUS) {
            city_ratings_change_favor(1);
        } else if (size == GIFT_LAVISH) {
            city_ratings_change_favor(3);
        }
    } else if (city_data.emperor.gift_overdose_penalty == 3) {
        city_data.emperor.gift_overdose_penalty = 4;
        if (size == GIFT_MODEST) {
            city_ratings_change_favor(0);
        } else if (size == GIFT_GENEROUS) {
            city_ratings_change_favor(0);
        } else if (size == GIFT_LAVISH) {
            city_ratings_change_favor(1);
        }
    }

    city_data.emperor.months_since_gift = 0;
    // rotate gift type
    city_data.emperor.gifts[size].id++;
    if (city_data.emperor.gifts[size].id >= 4) {
        city_data.emperor.gifts[size].id = 0;
    }

    city_data.emperor.personal_savings -= cost;
}

int city_emperor_months_since_gift(void)
{
    return city_data.emperor.months_since_gift;
}

int city_emperor_salary_for_rank(int rank)
{
    return calc_adjust_with_percentage(city_data.emperor.caesar_salary, SALARY_PERCENTAGE_FOR_RANK[rank]);
}

void city_emperor_change_rank(int change)
{
    int old_rank = city_data.emperor.player_rank;
    int new_rank = 0;
    if (change == 11) { // +1 promotion
        new_rank = old_rank + 1;
    } else if (change == 12) { // -1 demotion
        new_rank = old_rank - 1;
    } else {
        new_rank = change;
    }
    new_rank = calc_bound(new_rank, 0, RANKS - 1);
    city_emperor_set_rank(new_rank);
}

void city_emperor_set_rank(int new_rank)
{
    if (new_rank < 0 || new_rank >= RANKS) {
        return;
    }
    int old_rank = city_data.emperor.player_rank;
    if (new_rank == old_rank) {
        return;
    }
    city_data.emperor.player_rank = new_rank;
    city_emperor_set_salary_rank(new_rank);
    city_message_post(1, MESSAGE_GOVERNOR_RANK_CHANGE, old_rank, new_rank);
}

void city_emperor_set_salary_rank(int rank)
{
    city_data.emperor.salary_rank = rank;
    city_data.emperor.salary_amount = city_emperor_salary_for_rank(rank);
}

int city_emperor_promote_rank(void)
{
    int old_rank = city_data.emperor.player_rank;
    int new_rank = old_rank + 1;
    new_rank = calc_bound(new_rank, 0, RANKS - 1);
    city_emperor_set_rank(new_rank);
    return (new_rank > old_rank) ? 1 : 0;
}

int city_emperor_demote_rank(void)
{
    int old_rank = city_data.emperor.player_rank;
    int new_rank = old_rank - 1;
    new_rank = calc_bound(new_rank, 0, RANKS - 1);
    city_emperor_set_rank(new_rank);
    return (new_rank < old_rank) ? 1 : 0;
}

int city_emperor_salary_rank(void)
{
    return city_data.emperor.salary_rank;
}

int city_emperor_salary_amount(void)
{
    return city_data.emperor.salary_amount;
}

int city_emperor_rank_for_salary_paid(int salary)
{
    for (int i = 0; i < RANKS; i++) {
        if (salary <= calc_adjust_with_percentage(city_data.emperor.caesar_salary, SALARY_PERCENTAGE_FOR_RANK[i]) * 12) {
            return i;
        }
    }
    // Return highest rank if others don't match, shouldn't happen
    return 10;
}

void city_emperor_give_up_savings(void)
{
    // not an income: Rome would want its part of it
    city_finance_treasury_add(city_data.emperor.personal_savings);
    city_data.emperor.personal_savings = 0;
    city_emperor_set_salary_rank(0);
    race_bet_cancel();
}

int city_emperor_personal_savings(void)
{
    return city_data.emperor.personal_savings;
}

void city_emperor_add_personal_savings(int amount)
{
    city_data.emperor.personal_savings += amount;
    if (city_data.emperor.personal_savings < 0) {
        city_data.emperor.personal_savings = 0;
    }
}

int city_emperor_rank(void)
{
    return city_data.emperor.player_rank;
}

void city_emperor_init_donation_amount(void)
{
    int *amount = donation_amount();
    if (*amount > city_data.emperor.personal_savings - city_data.games.bet_amount) {
        *amount = city_data.emperor.personal_savings - city_data.games.bet_amount;
    }
}

void city_emperor_set_donation_amount(int amount)
{
    *donation_amount() = calc_bound(amount, 0, city_data.emperor.personal_savings - city_data.games.bet_amount);
}

void city_emperor_change_donation_amount(int change)
{
    city_emperor_set_donation_amount(*donation_amount() + change);
}

void city_emperor_donate_savings_to_city(int amount)
{
    city_finance_process_donation(amount);
    city_data.emperor.personal_savings -= amount;
    city_finance_calculate_totals();
}

int city_emperor_donate_amount(void)
{
    return *donation_amount();
}

void city_emperor_mark_soldier_killed(void)
{
    city_data.emperor.invasion.soldiers_killed++;
}

void city_emperor_force_attack(int size)
{
    if (scenario_invasion_start_from_caesar(size)) {
        cheated_invasion = 1;
        city_data.emperor.invasion.count++;
        city_data.emperor.invasion.days_until_invasion = 0;
        city_data.emperor.invasion.duration_day_countdown = 192;
        city_data.emperor.invasion.retreat_message_shown = 0;
        city_data.emperor.invasion.size = size;
        city_data.emperor.invasion.soldiers_killed = 0;
    }
}

void city_emperor_decrement_personal_savings(int amount)
{
    city_data.emperor.personal_savings -= calc_bound(amount, 0, city_data.emperor.personal_savings - city_data.games.bet_amount);
}

void city_emperor_save_extra_state(buffer *buf)
{
    buffer_write_i32(buf, cheated_invasion);
}

void city_emperor_load_extra_state(buffer *buf)
{
    cheated_invasion = buffer_read_i32(buf) != 0;
}
