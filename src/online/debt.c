#include "debt.h"

#include "building/count.h"
#include "city/data_private.h"
#include "city/finance.h"
#include "city/message.h"
#include "core/calc.h"
#include "online/absence.h"
#include "online/sim.h"
#include "online/sim_types.h"
#include "online/war.h"

#include <string.h>

/** As much as a city may owe for what it builds, see city_finance_can_afford() */
#define MOST_WITH_INTEREST 5000
#define AGREED_PERCENT_OF_PROFIT 25

#define PEOPLE_TO_WARN 300
/** With fewer of them than this nobody collects taxes, or only a senate far away */
#define PERCENT_TAXED_TO_WARN 10
#define MONTHS_BETWEEN_WARNINGS 24

typedef struct {
    int32_t is_given; /**< Until what it was about is over */
    int32_t months_to_wait;
} debt_warning;

typedef struct {
    int32_t owed;
    debt_warning tax_warning;
    debt_warning agreement_warning;
} debt_state;

#define STATE_SIZE (sizeof(debt_state) / sizeof(int32_t))

static debt_state data;

int debt_with_interest(int debt)
{
    return sim_is_online() && debt > MOST_WITH_INTEREST ? MOST_WITH_INTEREST : debt;
}

int debt_allows_building(building_type type)
{
    return sim_is_online() && type == BUILDING_FORUM && !building_count_total(BUILDING_FORUM);
}

int debt_agreement_offer(void)
{
    return sim_is_online() && !data.owed && city_finance_out_of_money() ? -city_finance_treasury() : 0;
}

int debt_agreement_accept(void)
{
    int debt = debt_agreement_offer();
    if (!debt) {
        return SIM_ERR_REJECTED;
    }
    data.owed = debt;
    city_finance_treasury_add(debt);
    // the city has not earned this: neither its prosperity nor its tribute may take it for a profit
    city_data.ratings.prosperity_treasury_last_year += debt;
    city_finance_calculate_totals();
    return SIM_OK;
}

int debt_agreement_owed(void)
{
    return data.owed;
}

int debt_agreement_pay(int profit, int treasury)
{
    if (!data.owed || profit <= 0 || treasury <= 0) {
        return 0;
    }
    int payment = calc_adjust_with_percentage(profit, AGREED_PERCENT_OF_PROFIT);
    payment = calc_bound(payment, 0, treasury);
    payment = calc_bound(payment, 0, data.owed);
    data.owed -= payment;
    return payment;
}

static void warn(debt_warning *warning, int message_type, int is_needed, int is_repeated)
{
    if (warning->months_to_wait > 0) {
        warning->months_to_wait--;
    }
    if (!is_needed) {
        warning->is_given = 0;
    } else if ((!warning->is_given || is_repeated) && !warning->months_to_wait) {
        warning->is_given = 1;
        warning->months_to_wait = MONTHS_BETWEEN_WARNINGS;
        city_message_post(1, message_type, 0, 0);
    }
}

void debt_advance_month(void)
{
    if (!sim_is_online() || war_in_battle() || absence_protects_city()) {
        return;
    }
    // a governor who asks for no taxes knows that nobody collects them
    int is_untaxed = city_data.finance.tax_percentage > 0 && city_data.population.population >= PEOPLE_TO_WARN &&
        city_data.taxes.percentage_taxed_people < PERCENT_TAXED_TO_WARN;
    warn(&data.tax_warning, MESSAGE_NOBODY_COLLECTS_TAXES, is_untaxed, city_finance_treasury() < 0);
    warn(&data.agreement_warning, MESSAGE_ROME_OFFERS_AGREEMENT, debt_agreement_offer() > 0, 1);
}

void debt_reset(void)
{
    memset(&data, 0, sizeof(data));
}

void debt_save_state(buffer *buf)
{
    const int32_t *numbers = (const int32_t *) &data;
    buffer_init_dynamic(buf, sizeof(debt_state));
    for (unsigned int i = 0; i < STATE_SIZE; i++) {
        buffer_write_i32(buf, numbers[i]);
    }
}

static int is_valid_warning(const debt_warning *warning)
{
    return (warning->is_given == 0 || warning->is_given == 1) && warning->months_to_wait >= 0 &&
        warning->months_to_wait <= MONTHS_BETWEEN_WARNINGS;
}

int debt_load_state(buffer *buf)
{
    if (buffer_load_dynamic(buf) != sizeof(debt_state)) {
        return 0;
    }
    int32_t *numbers = (int32_t *) &data;
    for (unsigned int i = 0; i < STATE_SIZE; i++) {
        numbers[i] = buffer_read_i32(buf);
    }
    if (data.owed < 0 || !is_valid_warning(&data.tax_warning) || !is_valid_warning(&data.agreement_warning)) {
        debt_reset();
        return 0;
    }
    return 1;
}
