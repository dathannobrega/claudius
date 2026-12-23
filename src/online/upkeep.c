#include "upkeep.h"

#include "building/barracks.h"
#include "building/building.h"
#include "building/monument.h"
#include "building/warehouse.h"
#include "city/message.h"
#include "city/resource.h"
#include "core/calc.h"
#include "figure/formation_legion.h"
#include "game/resource.h"
#include "game/time.h"
#include "online/absence.h"
#include "online/sim.h"
#include "online/sim_rules.h"
#include "online/war.h"

#include <string.h>

/*
 * Wear is counted in parts of a load: with a rule of 1, a hundredth of a load per year, each soldier of a legion uses
 * one part per month, and a monument as many as a complete legion.
 */
#define WEAR_PER_LOAD (100 * GAME_TIME_MONTHS_PER_YEAR * MAX_FORMATION_FIGURES)
#define TICKS_PER_YEAR (GAME_TIME_TICKS_PER_DAY * GAME_TIME_DAYS_PER_MONTH * GAME_TIME_MONTHS_PER_YEAR)

/** A complete legion without supplies is at its worst after so many months. With fewer soldiers it takes longer */
#define MONTHS_UNTIL_WORST 24
#define MONTHS_UNTIL_NEGLECTED 12

/**
 * Of the best morale of a legion, which is from 60 to 90. `examples/upkeep.rs` measures that with this a legion of 16
 * still fights better than one of 14 soldiers that lacks nothing.
 */
#define WORST_MORALE_PENALTY 20
/** The penalty never takes the best morale below this, whatever else is wrong. Legions run away at 20 */
#define LOWEST_BEST_MORALE 40

/** What the finished colosseum or hippodrome gives to every house */
#define EXTRA_ENTERTAINMENT 5

/** Of iron, for a load of weapons */
#define IRON_PER_EQUIPMENT 2

/* The governor hears once that supplies run out, and again only after he had enough and some time has passed */
#define MONTHS_LEFT_TO_WARN 6
#define MONTHS_LEFT_ENOUGH 12
#define MONTHS_BETWEEN_WARNINGS 24

#define MAX_UPKEEP_LEGIONS 32
#define MAX_WEAR (WEAR_PER_LOAD + MONTHS_UNTIL_WORST * MAX_FORMATION_FIGURES * SIM_RULES_MAX_UPKEEP)

/**
 * The monuments of marble that a city can have only once. Not the temple of Neptune: all that it gives is water, and
 * houses cannot do without.
 */
static const building_type MONUMENTS[] = {
    BUILDING_GRAND_TEMPLE_CERES, BUILDING_GRAND_TEMPLE_MERCURY, BUILDING_GRAND_TEMPLE_MARS, BUILDING_GRAND_TEMPLE_VENUS,
    BUILDING_PANTHEON, BUILDING_COLOSSEUM, BUILDING_HIPPODROME
};

#define NUM_MONUMENTS (sizeof(MONUMENTS) / sizeof(MONUMENTS[0]))

/* All of it is saved, hashed and validated as numbers of 32 bits, so there must be nothing else in here */

typedef struct {
    int32_t formation_id; /**< 0: free */
    int32_t soldiers;     /**< The last time that they were counted in the city */
    int32_t wear;         /**< From WEAR_PER_LOAD on it needs a load */
} legion_wear;

typedef struct {
    int32_t is_given;
    int32_t months_to_wait; /**< Until there may be another one */
} upkeep_warning;

typedef struct {
    legion_wear legions[MAX_UPKEEP_LEGIONS];
    int32_t monuments[NUM_MONUMENTS]; /**< Wear, as of the legions */
    upkeep_warning legion_warning;
    upkeep_warning monument_warning;
} upkeep_state;

static upkeep_state data;

typedef char assert_only_numbers_of_32_bits[sizeof(upkeep_state) % sizeof(int32_t) == 0 ? 1 : -1];

#define STATE_SIZE (sizeof(upkeep_state) / sizeof(int32_t))

/** Whoever needs loads of the same goods: their wear, and what they use in a month */
typedef struct {
    int count;
    int wear[MAX_UPKEEP_LEGIONS];
    int use[MAX_UPKEEP_LEGIONS];
} consumers;

static int get_grace_months(void)
{
    int ticks_left = sim_rules_upkeep_grace_years() * TICKS_PER_YEAR - (int) sim_tick();
    int ticks_per_month = TICKS_PER_YEAR / GAME_TIME_MONTHS_PER_YEAR;
    return ticks_left > 0 ? (ticks_left + ticks_per_month - 1) / ticks_per_month : 0;
}

/** Nothing gets worse in a new city, when nobody is there to do something about it, or while the calendar stops */
static int is_active(void)
{
    return sim_is_online() && !absence_protects_city() && !war_in_battle() && !get_grace_months();
}

/* Goods */

static int count_in_warehouses(resource_type resource)
{
    int amount = 0;
    for (building *b = building_first_of_type(BUILDING_WAREHOUSE); b; b = b->next_of_type) {
        amount += building_warehouse_get_available_amount(b, resource);
    }
    return amount;
}

static int count_in_barracks(void)
{
    int amount = 0;
    for (building *b = building_first_of_type(BUILDING_BARRACKS); b; b = b->next_of_type) {
        amount += b->state == BUILDING_STATE_IN_USE ? b->resources[RESOURCE_WEAPONS] : 0;
    }
    return amount;
}

static int count_equipment(int also_stockpiled)
{
    int amount = 0;
    if (also_stockpiled || !city_resource_is_stockpiled(RESOURCE_WEAPONS)) {
        amount += count_in_warehouses(RESOURCE_WEAPONS) + count_in_barracks();
    }
    if (also_stockpiled || !city_resource_is_stockpiled(RESOURCE_IRON)) {
        amount += count_in_warehouses(RESOURCE_IRON) / IRON_PER_EQUIPMENT;
    }
    return amount;
}

static int count_marble(int also_stockpiled)
{
    return also_stockpiled || !city_resource_is_stockpiled(RESOURCE_MARBLE) ? count_in_warehouses(RESOURCE_MARBLE) : 0;
}

/** Takes all or nothing. What a warehouse was told to keep stays there */
static int take_from_warehouses(resource_type resource, int amount)
{
    if (city_resource_is_stockpiled(resource) || count_in_warehouses(resource) < amount) {
        return 0;
    }
    for (building *b = building_first_of_type(BUILDING_WAREHOUSE); b && amount > 0; b = b->next_of_type) {
        if (building_warehouse_get_available_amount(b, resource) > 0) {
            amount -= building_warehouse_try_remove_resource(b, resource, amount);
        }
    }
    return 1;
}

static int take_from_barracks(void)
{
    if (city_resource_is_stockpiled(RESOURCE_WEAPONS)) {
        return 0;
    }
    for (building *b = building_first_of_type(BUILDING_BARRACKS); b; b = b->next_of_type) {
        if (b->state == BUILDING_STATE_IN_USE && b->resources[RESOURCE_WEAPONS] > 0) {
            b->resources[RESOURCE_WEAPONS]--;
            return 1;
        }
    }
    return 0;
}

static int take_equipment(void)
{
    return take_from_warehouses(RESOURCE_WEAPONS, 1) || take_from_barracks() ||
        take_from_warehouses(RESOURCE_IRON, IRON_PER_EQUIPMENT);
}

static int take_marble(void)
{
    return take_from_warehouses(RESOURCE_MARBLE, 1);
}

/** Pays what is due, as far as there are goods. @return The wear that is left */
static int pay(int wear, int (*take_load)(void))
{
    while (wear >= WEAR_PER_LOAD && take_load()) {
        wear -= WEAR_PER_LOAD;
    }
    return wear;
}

static int add_wear(int wear, int more, int most)
{
    return wear + more > most ? most : wear + more;
}

/* Legions */

static formation *get_city_legion(int formation_id)
{
    if (formation_id <= 0 || formation_id >= formation_count()) {
        return 0;
    }
    formation *m = formation_get(formation_id);
    return m->in_use == 1 && formation_is_city_legion(m) ? m : 0;
}

static legion_wear *find_legion(int formation_id)
{
    for (int i = 0; formation_id && i < MAX_UPKEEP_LEGIONS; i++) {
        if (data.legions[i].formation_id == formation_id) {
            return &data.legions[i];
        }
    }
    return 0;
}

static void add_new_legions(void)
{
    for (int id = 1; id < formation_count(); id++) {
        if (!get_city_legion(id) || find_legion(id)) {
            continue;
        }
        for (int i = 0; i < MAX_UPKEEP_LEGIONS; i++) {
            if (!data.legions[i].formation_id) {
                data.legions[i] = (legion_wear) { .formation_id = id };
                break;
            }
        }
    }
}

static int get_most_legion_wear(void)
{
    return WEAR_PER_LOAD + MONTHS_UNTIL_WORST * MAX_FORMATION_FIGURES * sim_rules_legion_upkeep();
}

static int count_soldiers_of(int formation_id)
{
    return calc_bound(formation_legion_count_alive_soldiers(formation_id), 0, MAX_FORMATION_FIGURES);
}

static int get_legion_use(int formation_id)
{
    const formation *m = get_city_legion(formation_id);
    return m && !m->in_distant_battle ? count_soldiers_of(formation_id) * sim_rules_legion_upkeep() : 0;
}

static void count_soldiers(void)
{
    add_new_legions();
    for (int i = 0; i < MAX_UPKEEP_LEGIONS; i++) {
        legion_wear *legion = &data.legions[i];
        const formation *m = get_city_legion(legion->formation_id);
        if (!m || m->in_distant_battle) {
            continue; // those who march are counted when they are back
        }
        int soldiers = count_soldiers_of(m->id);
        int fallen = legion->soldiers - soldiers;
        legion->soldiers = soldiers;
        if (fallen > 0 && legion->wear < WEAR_PER_LOAD && is_active()) {
            // at most the next load is due at once: a battle that was lost is bad enough
            legion->wear = add_wear(legion->wear, fallen * (WEAR_PER_LOAD / MAX_FORMATION_FIGURES), WEAR_PER_LOAD);
        }
    }
}

void upkeep_legion_deleted(int formation_id)
{
    legion_wear *legion = find_legion(formation_id);
    if (legion) {
        memset(legion, 0, sizeof(*legion));
    }
}

static int get_legion_debt_percentage(int formation_id)
{
    const legion_wear *legion = sim_is_online() && sim_rules_legion_upkeep() ? find_legion(formation_id) : 0;
    return legion && legion->wear > WEAR_PER_LOAD ?
        calc_percentage(legion->wear - WEAR_PER_LOAD, get_most_legion_wear() - WEAR_PER_LOAD) : 0;
}

int upkeep_best_morale(const formation *m, int best_morale)
{
    if (!sim_is_online() || !formation_is_city_legion(m) || best_morale <= LOWEST_BEST_MORALE) {
        return best_morale;
    }
    int penalty = WORST_MORALE_PENALTY * get_legion_debt_percentage(m->id) / 100;
    return calc_bound(best_morale - penalty, LOWEST_BEST_MORALE, best_morale);
}

/* Monuments */

static int get_monument_index(building_type type)
{
    for (unsigned int i = 0; i < NUM_MONUMENTS; i++) {
        if (MONUMENTS[i] == type) {
            return (int) i;
        }
    }
    return -1;
}

/** Until it has a module, the temple of Mercury only helps merchants of the empire, and none comes to an online city */
static int gives_something(const building *b)
{
    return b->type != BUILDING_GRAND_TEMPLE_MERCURY || b->monument.upgrades;
}

static int is_finished(building_type type)
{
    const building *b = building_first_of_type(type);
    return b && b->monument.phase == MONUMENT_FINISHED;
}

static int get_monument_use(int index)
{
    int id = building_monument_working(MONUMENTS[index]);
    return id && gives_something(building_get(id)) ? MAX_FORMATION_FIGURES * sim_rules_monument_upkeep() : 0;
}

static int get_most_monument_wear(void)
{
    return WEAR_PER_LOAD + MONTHS_UNTIL_NEGLECTED * MAX_FORMATION_FIGURES * sim_rules_monument_upkeep();
}

int upkeep_is_neglected(building_type type)
{
    if (!sim_is_online() || !sim_rules_monument_upkeep()) {
        return 0;
    }
    int index = get_monument_index(type);
    return index >= 0 && data.monuments[index] >= get_most_monument_wear();
}

int upkeep_saving(building_type type, int percentage)
{
    return upkeep_is_neglected(type) ? percentage / 2 : percentage;
}

int upkeep_extra_entertainment(const building *house)
{
    static const building_type VENUES[] = { BUILDING_COLOSSEUM, BUILDING_HIPPODROME };
    for (int i = 0; i < 2; i++) {
        if (upkeep_is_neglected(VENUES[i]) && building_monument_working(VENUES[i])) {
            return EXTRA_ENTERTAINMENT;
        }
    }
    return upkeep_is_neglected(BUILDING_GRAND_TEMPLE_VENUS) && house->data.house.temple_venus &&
        building_monument_gt_module_is_active(VENUS_MODULE_2_DESIRABILITY_ENTERTAINMENT) ? EXTRA_ENTERTAINMENT : 0;
}

/* Supplies */

static consumers get_legions(void)
{
    consumers all = { 0 };
    for (int id = 1; id < formation_count() && all.count < MAX_UPKEEP_LEGIONS; id++) {
        int use = get_legion_use(id);
        if (use > 0) {
            const legion_wear *legion = find_legion(id);
            all.wear[all.count] = legion ? legion->wear : 0;
            all.use[all.count++] = use;
        }
    }
    return all;
}

static consumers get_monuments(void)
{
    consumers all = { 0 };
    for (unsigned int i = 0; i < NUM_MONUMENTS; i++) {
        int use = get_monument_use(i);
        if (use > 0) {
            all.wear[all.count] = data.monuments[i];
            all.use[all.count++] = use;
        }
    }
    return all;
}

/** @return Months until somebody needs a load and does not get it */
static int count_months_left(consumers *all, int loads)
{
    for (int month = 0; month < UPKEEP_MAX_MONTHS; month++) {
        for (int i = 0; i < all->count; i++) {
            all->wear[i] += month ? all->use[i] : 0;
            while (all->wear[i] >= WEAR_PER_LOAD) {
                if (!loads) {
                    return month;
                }
                loads--;
                all->wear[i] -= WEAR_PER_LOAD;
            }
        }
    }
    return UPKEEP_MAX_MONTHS;
}

static int get_supplies(upkeep_supplies *supplies, consumers *all, int loads, int all_loads)
{
    memset(supplies, 0, sizeof(*supplies));
    if (!all->count) {
        return 0;
    }
    int use = 0;
    for (int i = 0; i < all->count; i++) {
        use += all->use[i];
    }
    supplies->grace_months = get_grace_months();
    supplies->months_per_load = calc_bound((WEAR_PER_LOAD + use / 2) / use, 1, WEAR_PER_LOAD);
    int months_left = count_months_left(all, loads);
    supplies->is_missing = !months_left;
    supplies->months_left = calc_bound(supplies->grace_months + months_left, 0, UPKEEP_MAX_MONTHS);
    supplies->is_stockpiled = loads < all_loads;
    return 1;
}

int upkeep_get_legion_supplies(upkeep_supplies *supplies)
{
    consumers all = { 0 };
    if (sim_is_online() && sim_rules_legion_upkeep()) {
        all = get_legions();
    }
    return get_supplies(supplies, &all, count_equipment(0), count_equipment(1));
}

int upkeep_get_monument_supplies(upkeep_supplies *supplies)
{
    consumers all = { 0 };
    if (sim_is_online() && sim_rules_monument_upkeep()) {
        all = get_monuments();
    }
    return get_supplies(supplies, &all, count_marble(0), count_marble(1));
}

upkeep_condition upkeep_get_legion_condition(int formation_id)
{
    int debt = get_legion_debt_percentage(formation_id);
    return debt >= 50 ? UPKEEP_BAD : debt > 0 ? UPKEEP_WORN : UPKEEP_GOOD;
}

int upkeep_needs_marble(building_type type)
{
    return sim_is_online() && sim_rules_monument_upkeep() && get_monument_index(type) >= 0;
}

int upkeep_months_until_neglected(building_type type)
{
    int index = upkeep_needs_marble(type) ? get_monument_index(type) : -1;
    if (index < 0 || data.monuments[index] < WEAR_PER_LOAD) {
        return 0;
    }
    int use = MAX_FORMATION_FIGURES * sim_rules_monument_upkeep();
    return (get_most_monument_wear() - data.monuments[index] + use - 1) / use;
}

/* Every day and every month */

void upkeep_advance_day(void)
{
    if (!sim_is_online() || war_in_battle() || get_grace_months()) {
        return; // a new city has nothing to remember, and its snapshots are as those of before
    }
    if (sim_rules_legion_upkeep()) {
        count_soldiers();
    }
    if (!is_active()) {
        return;
    }
    for (int i = 0; i < MAX_UPKEEP_LEGIONS && sim_rules_legion_upkeep(); i++) {
        data.legions[i].wear = pay(data.legions[i].wear, take_equipment);
    }
    for (unsigned int i = 0; i < NUM_MONUMENTS && sim_rules_monument_upkeep(); i++) {
        data.monuments[i] = pay(data.monuments[i], take_marble);
    }
}

static void warn(upkeep_warning *warning, int message_type, const upkeep_supplies *supplies)
{
    if (warning->months_to_wait > 0) {
        warning->months_to_wait--;
    }
    if (supplies->months_left >= MONTHS_LEFT_ENOUGH) {
        warning->is_given = 0;
    } else if (supplies->months_left <= MONTHS_LEFT_TO_WARN && !warning->is_given && !warning->months_to_wait) {
        warning->is_given = 1;
        warning->months_to_wait = MONTHS_BETWEEN_WARNINGS;
        city_message_post(1, message_type, 0, 0);
    }
}

void upkeep_advance_month(void)
{
    if (!is_active()) {
        return;
    }
    for (int i = 0; i < MAX_UPKEEP_LEGIONS && sim_rules_legion_upkeep(); i++) {
        legion_wear *legion = &data.legions[i];
        legion->wear = add_wear(legion->wear, get_legion_use(legion->formation_id), get_most_legion_wear());
    }
    for (unsigned int i = 0; i < NUM_MONUMENTS && sim_rules_monument_upkeep(); i++) {
        if (!is_finished(MONUMENTS[i])) {
            data.monuments[i] = 0; // the next one begins as new
        } else {
            data.monuments[i] = add_wear(data.monuments[i], get_monument_use(i), get_most_monument_wear());
        }
    }
    upkeep_supplies supplies;
    if (upkeep_get_legion_supplies(&supplies)) {
        warn(&data.legion_warning, MESSAGE_EQUIPMENT_RUNS_OUT, &supplies);
    }
    if (upkeep_get_monument_supplies(&supplies)) {
        warn(&data.monument_warning, MESSAGE_MARBLE_RUNS_OUT, &supplies);
    }
}

/* State */

void upkeep_reset(void)
{
    memset(&data, 0, sizeof(data));
}

void upkeep_save_state(buffer *buf)
{
    const int32_t *numbers = (const int32_t *) &data;
    buffer_init_dynamic(buf, sizeof(upkeep_state));
    for (unsigned int i = 0; i < STATE_SIZE; i++) {
        buffer_write_i32(buf, numbers[i]);
    }
}

static int is_between(int32_t value, int32_t min, int32_t max)
{
    return value >= min && value <= max;
}

static int is_valid_warning(const upkeep_warning *warning)
{
    return is_between(warning->is_given, 0, 1) && is_between(warning->months_to_wait, 0, MONTHS_BETWEEN_WARNINGS);
}

static int is_valid_state(void)
{
    for (int i = 0; i < MAX_UPKEEP_LEGIONS; i++) {
        const legion_wear *legion = &data.legions[i];
        if (!legion->formation_id) {
            if (legion->soldiers || legion->wear) {
                return 0;
            }
        } else if (!get_city_legion(legion->formation_id) || find_legion(legion->formation_id) != legion ||
            !is_between(legion->soldiers, 0, MAX_FORMATION_FIGURES) || !is_between(legion->wear, 0, MAX_WEAR)) {
            return 0;
        }
    }
    for (unsigned int i = 0; i < NUM_MONUMENTS; i++) {
        if (!is_between(data.monuments[i], 0, MAX_WEAR)) {
            return 0;
        }
    }
    return is_valid_warning(&data.legion_warning) && is_valid_warning(&data.monument_warning);
}

int upkeep_load_state(buffer *buf)
{
    if (buffer_load_dynamic(buf) != sizeof(upkeep_state)) {
        return 0;
    }
    int32_t *numbers = (int32_t *) &data;
    for (unsigned int i = 0; i < STATE_SIZE; i++) {
        numbers[i] = buffer_read_i32(buf);
    }
    if (!is_valid_state()) {
        upkeep_reset();
        return 0;
    }
    return 1;
}
