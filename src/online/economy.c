#include "economy.h"

#include "building/granary.h"
#include "building/warehouse.h"
#include "city/finance.h"
#include "city/labor.h"
#include "city/population.h"
#include "city/ratings.h"
#include "city/resource.h"
#include "city/sentiment.h"
#include "figure/formation.h"
#include "game/resource.h"
#include "game/time.h"
#include "online/debt.h"
#include "online/sim.h"
#include "online/war.h"

#include <string.h>

#define MAX_AMOUNT 1000000
#define NUM_REMEMBERED_REFS 256

/* The server applies every reference once. This is the second lock on that door */
static struct {
    uint64_t refs[NUM_REMEMBERED_REFS];
    unsigned int next;
    struct {
        uint64_t id;
        int percent;
        int due;    /**< hundredths of a load, always less than one */
        int taken;  /**< loads that the empire does not know about yet */
    } tributes[RESOURCE_MAX];
} data;

#define STATE_SIZE (2 * sizeof(uint32_t) + NUM_REMEMBERED_REFS * sizeof(uint64_t) + \
    RESOURCE_MAX * (sizeof(uint64_t) + 3 * sizeof(int32_t)))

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

int economy_room_for(int resource)
{
    int room = 0;
    for (building *b = building_first_of_type(BUILDING_WAREHOUSE); b; b = b->next_of_type) {
        // to know it, the warehouse counts what it has
        short counted[RESOURCE_MAX];
        memcpy(counted, b->resources, sizeof(counted));
        room += building_warehouse_maximum_receptible_amount(b, resource);
        memcpy(b->resources, counted, sizeof(counted));
    }
    if (resource_is_food(resource)) {
        for (building *b = building_first_of_type(BUILDING_GRANARY); b; b = b->next_of_type) {
            room += building_granary_maximum_receptible_amount(b, resource);
        }
    }
    return room;
}

static void report_tribute(resource_type resource)
{
    if (data.tributes[resource].taken) {
        uint64_t id = data.tributes[resource].id;
        sim_emit(SIM_EVT_TRIBUTE, 4,
            (int32_t[]) { SIM_REF_LO(id), SIM_REF_HI(id), resource, data.tributes[resource].taken });
        data.tributes[resource].taken = 0;
    }
}

static int set_tribute(const sim_input *input)
{
    if (input->argc < 4) {
        return SIM_ERR_BAD_ARGS;
    }
    uint64_t id = SIM_REF(input->args[0], input->args[1]);
    resource_type resource = input->args[2];
    int percent = input->args[3];
    if (!id || input->args[2] < RESOURCE_MIN || input->args[2] >= RESOURCE_MAX || !resource_is_storable(resource) ||
        (!resource_is_food(resource) && !resource_is_raw_material(resource)) ||
        percent < 0 || percent > SIM_MAX_TRIBUTE_PERCENT) {
        return SIM_ERR_BAD_ARGS;
    }
    if (war_in_battle()) {
        return SIM_ERR_NOT_ALLOWED;
    }
    if (id != data.tributes[resource].id) {
        if (!percent) {
            return SIM_OK; // another one has already replaced it
        }
        report_tribute(resource);
        data.tributes[resource].id = id;
        data.tributes[resource].due = 0;
    }
    data.tributes[resource].percent = percent;
    if (!percent) {
        report_tribute(resource);
        data.tributes[resource].id = 0;
        data.tributes[resource].due = 0;
    }
    return SIM_OK;
}

int economy_take_tribute(int resource)
{
    if (!sim_is_online() || !data.tributes[resource].percent) {
        return 0;
    }
    data.tributes[resource].due += data.tributes[resource].percent;
    if (data.tributes[resource].due < 100) {
        return 0;
    }
    data.tributes[resource].due -= 100;
    data.tributes[resource].taken++;
    return 1;
}

int economy_apply(const sim_input *input)
{
    if (input->type == SIM_SYS_TRIBUTE) {
        return set_tribute(input);
    }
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
    if (!war_in_battle()) {
        for (resource_type r = RESOURCE_MIN; r < RESOURCE_MAX; r++) {
            report_tribute(r);
        }
    }
    sim_emit(SIM_EVT_CITY_REPORT, 16, (int32_t[]) {
        game_time_year(), game_time_month(), city_population(), city_finance_treasury(),
        city_rating_culture(), city_rating_prosperity(), city_rating_peace(), city_rating_favor(),
        city_labor_unemployment_percentage(), city_resource_food_supply_months(), city_labor_wages(),
        formation_get_num_legions(), city_finance_tax_percentage(), city_finance_percentage_taxed_people(),
        city_sentiment(), debt_agreement_owed()
    });
}

void economy_reset(void)
{
    memset(&data, 0, sizeof(data));
}

void economy_save_state(buffer *buf)
{
    buffer_init_dynamic(buf, STATE_SIZE);
    buffer_write_u32(buf, data.next);
    for (int i = 0; i < NUM_REMEMBERED_REFS; i++) {
        buffer_write_u32(buf, (uint32_t) data.refs[i]);
        buffer_write_u32(buf, (uint32_t) (data.refs[i] >> 32));
    }
    buffer_write_u32(buf, RESOURCE_MAX);
    for (int i = 0; i < RESOURCE_MAX; i++) {
        buffer_write_u32(buf, (uint32_t) data.tributes[i].id);
        buffer_write_u32(buf, (uint32_t) (data.tributes[i].id >> 32));
        buffer_write_i32(buf, data.tributes[i].percent);
        buffer_write_i32(buf, data.tributes[i].due);
        buffer_write_i32(buf, data.tributes[i].taken);
    }
}

int economy_load_state(buffer *buf)
{
    if (buffer_load_dynamic(buf) != STATE_SIZE) {
        return 0;
    }
    data.next = buffer_read_u32(buf);
    for (int i = 0; i < NUM_REMEMBERED_REFS; i++) {
        uint64_t low = buffer_read_u32(buf);
        data.refs[i] = low | (uint64_t) buffer_read_u32(buf) << 32;
    }
    if (data.next >= NUM_REMEMBERED_REFS || buffer_read_u32(buf) != RESOURCE_MAX) {
        return 0;
    }
    for (int i = 0; i < RESOURCE_MAX; i++) {
        uint64_t id = buffer_read_u32(buf);
        id |= (uint64_t) buffer_read_u32(buf) << 32;
        int percent = buffer_read_i32(buf);
        int due = buffer_read_i32(buf);
        int taken = buffer_read_i32(buf);
        if (percent < 0 || percent > SIM_MAX_TRIBUTE_PERCENT || due < 0 || due >= 100 || taken < 0 ||
            !id != !percent || (!id && (due || taken))) {
            return 0;
        }
        data.tributes[i].id = id;
        data.tributes[i].percent = percent;
        data.tributes[i].due = due;
        data.tributes[i].taken = taken;
    }
    return 1;
}
