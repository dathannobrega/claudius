#include "economy.h"

#include "building/granary.h"
#include "building/warehouse.h"
#include "city/finance.h"
#include "city/labor.h"
#include "city/population.h"
#include "city/ratings.h"
#include "city/resource.h"
#include "figure/formation.h"
#include "game/resource.h"
#include "game/time.h"
#include "online/sim.h"

#include <string.h>

#define MAX_AMOUNT 1000000
#define NUM_REMEMBERED_REFS 256

/* The server applies every reference once. This is the second lock on that door */
static struct {
    uint64_t refs[NUM_REMEMBERED_REFS];
    unsigned int next;
} data;

static int was_applied(uint64_t ref)
{
    for (int i = 0; i < NUM_REMEMBERED_REFS; i++) {
        if (data.refs[i] == ref) {
            return 1;
        }
    }
    return 0;
}

static void remember(uint64_t ref)
{
    data.refs[data.next] = ref;
    data.next = (data.next + 1) % NUM_REMEMBERED_REFS;
}

static int debit(int amount)
{
    if (city_finance_treasury() < amount) {
        return 0;
    }
    city_finance_process_import(amount);
    return amount;
}

static int export_goods(resource_type resource, int amount)
{
    int remaining = building_warehouses_remove_resource(resource, amount);
    if (remaining > 0 && resource_is_food(resource)) {
        remaining = building_granaries_remove_resource(resource, remaining);
    }
    return amount - remaining;
}

static int import_goods(resource_type resource, int amount)
{
    int remaining = building_warehouses_add_resource(resource, amount, 1);
    if (remaining > 0 && resource_is_food(resource)) {
        remaining = building_granaries_add_resource(resource, remaining, 1);
    }
    return amount - remaining;
}

int economy_apply(const sim_input *input)
{
    int has_goods = input->type == SIM_SYS_EXPORT || input->type == SIM_SYS_IMPORT;
    if (!has_goods && input->type != SIM_SYS_TREASURY_CREDIT && input->type != SIM_SYS_TREASURY_DEBIT) {
        return SIM_ERR_UNKNOWN_INPUT;
    }
    if (input->argc < (has_goods ? 4 : 3)) {
        return SIM_ERR_BAD_ARGS;
    }
    uint64_t ref = SIM_REF(input->args[0], input->args[1]);
    resource_type resource = has_goods ? input->args[2] : RESOURCE_NONE;
    int amount = input->args[has_goods ? 3 : 2];
    if (!ref || amount <= 0 || amount > MAX_AMOUNT) {
        return SIM_ERR_BAD_ARGS;
    }
    if (has_goods && (resource < RESOURCE_MIN || resource >= RESOURCE_MAX || !resource_is_storable(resource))) {
        return SIM_ERR_BAD_ARGS;
    }
    if (was_applied(ref)) {
        return SIM_ERR_DUPLICATE_REF;
    }
    remember(ref);

    switch (input->type) {
        case SIM_SYS_TREASURY_CREDIT:
            city_finance_process_market_income(amount);
            break;
        case SIM_SYS_TREASURY_DEBIT:
            sim_emit(SIM_EVT_TREASURY_DEBITED, 4,
                (int32_t[]) { input->args[0], input->args[1], amount, debit(amount) });
            break;
        case SIM_SYS_EXPORT:
            sim_emit(SIM_EVT_EXPORTED, 5,
                (int32_t[]) { input->args[0], input->args[1], resource, amount, export_goods(resource, amount) });
            break;
        default:
            sim_emit(SIM_EVT_IMPORTED, 5,
                (int32_t[]) { input->args[0], input->args[1], resource, amount, import_goods(resource, amount) });
            break;
    }
    return SIM_OK;
}

void economy_report_month(void)
{
    if (!sim_is_online()) {
        return;
    }
    sim_emit(SIM_EVT_CITY_REPORT, 12, (int32_t[]) {
        game_time_year(), game_time_month(), city_population(), city_finance_treasury(),
        city_rating_culture(), city_rating_prosperity(), city_rating_peace(), city_rating_favor(),
        city_labor_unemployment_percentage(), city_resource_food_supply_months(), city_labor_wages(),
        formation_get_num_legions()
    });
}

void economy_reset(void)
{
    memset(&data, 0, sizeof(data));
}

void economy_save_state(buffer *buf)
{
    buffer_init_dynamic(buf, sizeof(uint32_t) + NUM_REMEMBERED_REFS * sizeof(uint64_t));
    buffer_write_u32(buf, data.next);
    for (int i = 0; i < NUM_REMEMBERED_REFS; i++) {
        buffer_write_u32(buf, (uint32_t) data.refs[i]);
        buffer_write_u32(buf, (uint32_t) (data.refs[i] >> 32));
    }
}

int economy_load_state(buffer *buf)
{
    if (buffer_load_dynamic(buf) != sizeof(uint32_t) + NUM_REMEMBERED_REFS * sizeof(uint64_t)) {
        return 0;
    }
    data.next = buffer_read_u32(buf);
    for (int i = 0; i < NUM_REMEMBERED_REFS; i++) {
        uint64_t low = buffer_read_u32(buf);
        data.refs[i] = low | (uint64_t) buffer_read_u32(buf) << 32;
    }
    return data.next < NUM_REMEMBERED_REFS;
}
