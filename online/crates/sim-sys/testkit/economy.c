#include "building/building.h"
#include "building/image.h"
#include "building/industry.h"
#include "building/monument.h"
#include "building/properties.h"
#include "city/data_private.h"
#include "city/emperor.h"
#include "city/population.h"
#include "city/warning.h"
#include "core/calc.h"
#include "figure/figure.h"
#include "game/resource.h"
#include "game/time.h"
#include "map/building_tiles.h"
#include "map/grid.h"
#include "map/terrain.h"
#include "scenario/map.h"

#include <string.h>

#define HOUSE_STOCK 2000
#define MAX_RESOURCES 32

/**
 * A town on paper that the real engine runs: its houses keep the level they are given, with all that they ask for, and its
 * workplaces have everything they work with. What the houses use and the workplaces make is counted instead of carried, so
 * it shows the best that a perfect plan of streets could give. People, workers, wages, taxes and moods are those of the game.
 */
static struct {
    int is_open;
    int has_no_collectors;
    int64_t made[RESOURCE_MAX];     /**< Units, as the next ones */
    int64_t used[RESOURCE_MAX];     /**< By the houses */
    int64_t worked[RESOURCE_MAX];   /**< By the workshops */
    int64_t left;                   /**< People that went away */
    int64_t came;
} model;

/** Mirror of `EconomyLook` in `src/economy.rs`: only numbers of 32 bits */
typedef struct {
    int32_t population;
    int32_t workforce;
    int32_t employed;
    int32_t needed;
    int32_t treasury;
    int32_t savings;
    int32_t happiness;
    int32_t migration;
    int32_t left;
    int32_t came;
    int32_t taxes;
    int32_t exports;
    int32_t donated;
    int32_t others;
    int32_t wages;
    int32_t imports;
    int32_t levies;
    int32_t salary;
    int32_t interest;
    int32_t sundries;
    int32_t tribute;
    int32_t construction;
    int32_t stolen;
    int32_t made[MAX_RESOURCES];
    int32_t used[MAX_RESOURCES];
    int32_t worked[MAX_RESOURCES];
} testkit_economy_look;

static int find_room(int size, int *x_room, int *y_room)
{
    for (int y = 1; y < map_grid_height() - size; y++) {
        for (int x = 1; x < map_grid_width() - size; x++) {
            int is_free = 1;
            for (int i = 0; i < size * size && is_free; i++) {
                is_free = !map_terrain_is(map_grid_offset(x + i % size, y + i / size), TERRAIN_NOT_CLEAR);
            }
            if (is_free) {
                *x_room = x;
                *y_room = y;
                return 1;
            }
        }
    }
    return 0;
}

/** A block of 2x2 tiles or what the larger houses need, full of people. @return Id of the building, 0 without room */
int testkit_model_house(int level)
{
    building_type type = BUILDING_HOUSE_SMALL_TENT + level;
    int is_block = type <= BUILDING_HOUSE_MEDIUM_INSULA;
    int size = is_block ? 2 : building_properties_for_type(type)->size;
    int x, y;
    if (!find_room(size + 1, &x, &y)) { // with a lane, for those who come to live there
        return 0;
    }
    building *b = building_create(type, x, y);
    if (!b->id) {
        return 0;
    }
    if (is_block) {
        b->size = b->house_size = 2;
        b->house_is_merged = 1;
    }
    b->state = BUILDING_STATE_IN_USE;
    b->cooldown_advanced_sentiment = 0;
    b->sentiment.house_happiness = city_data.sentiment.value;
    map_building_tiles_add(b->id, x, y, size, building_image_get(b), TERRAIN_BUILDING);
    int people = model_get_house(level)->max_people * (is_block ? 4 : 1);
    b->house_population = b->house_highest_population = people;
    city_population_add(people);
    model.is_open = 1;
    return b->id;
}

/** Any building that needs workers, wherever there is room. @return Id of the building, 0 without room */
int testkit_model_workplace(int type)
{
    int size = type == BUILDING_WAREHOUSE ? 1 : building_properties_for_type(type)->size;
    int x, y;
    if (!find_room(size, &x, &y)) {
        return 0;
    }
    building *b = building_create(type, x, y);
    if (!b->id) {
        return 0;
    }
    b->state = BUILDING_STATE_IN_USE;
    if (building_monument_is_monument(b)) {
        b->monument.phase = MONUMENT_FINISHED;
    }
    map_building_tiles_add(b->id, x, y, size, building_image_get(b), TERRAIN_BUILDING);
    model.is_open = 1;
    return b->id;
}

/** Only so many workplaces of a type are open */
void testkit_model_open(int type, int count)
{
    for (building *b = building_first_of_type(type); b; b = b->next_of_type) {
        if (b->state == BUILDING_STATE_IN_USE || b->state == BUILDING_STATE_MOTHBALLED) {
            b->state = count-- > 0 ? BUILDING_STATE_IN_USE : BUILDING_STATE_MOTHBALLED;
        }
    }
}

static void supply_house(building *b)
{
    int level = b->subtype.house_level;
    const model_house *needs = model_get_house(level);
    b->house_unreachable_ticks = 0;
    b->has_water_access = 1;
    b->has_well_access = 1;
    b->house_tax_coverage = model.has_no_collectors ? 0 : 50;
    b->desirability = calc_bound((needs->devolve_desirability + needs->evolve_desirability) / 2, -99, 100);
    b->fire_risk = 0;
    b->damage_risk = 0;
    b->data.house.theater = b->data.house.amphitheater_actor = 50;
    b->data.house.amphitheater_gladiator = b->data.house.colosseum_gladiator = 50;
    b->data.house.colosseum_lion = b->data.house.hippodrome = 50;
    b->data.house.school = b->data.house.library = b->data.house.academy = 50;
    b->data.house.barber = b->data.house.clinic = b->data.house.bathhouse = b->data.house.hospital = 50;
    b->data.house.temple_ceres = b->data.house.temple_neptune = b->data.house.temple_mercury = 50;
    b->data.house.temple_mars = b->data.house.temple_venus = 50;
    int foods = needs->food_types;
    for (resource_type r = RESOURCE_MIN; r < RESOURCE_MAX; r++) {
        int is_needed = resource_is_food(r) ? foods-- > 0 : model_house_uses_inventory(level, r) != 0;
        if (is_needed) {
            if (b->resources[r]) {
                model.used[r] += HOUSE_STOCK - b->resources[r];
            }
            b->resources[r] = HOUSE_STOCK;
        } else if (b->resources[r]) {
            b->resources[r] = 0;
        }
    }
}

static void supply_workplace(building *b)
{
    b->houses_covered = 300;
    b->fire_risk = 0;
    b->damage_risk = 0;
    if (b->type == BUILDING_CITY_MINT) {
        if (b->output_resource_id == RESOURCE_DENARII) {
            if (b->resources[RESOURCE_GOLD]) {
                model.worked[RESOURCE_GOLD] += HOUSE_STOCK - b->resources[RESOURCE_GOLD];
            }
            b->resources[RESOURCE_GOLD] = HOUSE_STOCK;
        }
        return;
    }
    if (!b->output_resource_id) {
        return;
    }
    resource_supply_chain chain[RESOURCE_SUPPLY_CHAIN_MAX_SIZE];
    int num_raw = building_get_raw_materials_for_workshop(chain, b->type);
    for (int i = 0; i < num_raw; i++) {
        if (b->resources[chain[i].raw_material]) {
            model.worked[chain[i].raw_material] += HOUSE_STOCK - b->resources[chain[i].raw_material];
        }
        b->resources[chain[i].raw_material] = HOUSE_STOCK;
    }
    if (building_industry_has_produced_resource(b)) {
        model.made[b->output_resource_id] += RESOURCE_ONE_LOAD;
        building_industry_start_new_production(b);
    }
}

/** What the caller does before each tick, instead of the walkers of the town */
void testkit_model_before_tick(void)
{
    if (!model.is_open) {
        return;
    }
    int tick = game_time_tick();
    // production goes on at 20 and 46, the way to the houses is measured at 21 and desirability at 38
    if (tick != 22 && tick != 39 && tick != 47) {
        return;
    }
    for (int id = 1; id < building_count(); id++) {
        building *b = building_get(id);
        if (b->state != BUILDING_STATE_IN_USE) {
            continue;
        }
        if (b->house_size) {
            if (tick == 39) {
                supply_house(b);
            }
            b->distance_from_entry = 10;
        } else if (building_get_laborers(b->type)) {
            supply_workplace(b);
        }
    }
    if (tick == 39) {
        model.left += city_data.migration.emigrated_today;
        model.came += city_data.migration.immigrated_today;
    }
}

/** Nobody walks past the houses to collect their taxes, until there is a new town */
void testkit_model_without_collectors(void)
{
    model.has_no_collectors = 1;
}

/** Forgets what was counted, and everything about the town when there is a new one */
void testkit_model_reset(int also_town)
{
    int is_open = model.is_open && !also_town;
    int has_no_collectors = model.has_no_collectors && !also_town;
    memset(&model, 0, sizeof(model));
    model.is_open = is_open;
    model.has_no_collectors = has_no_collectors;
}

void testkit_set_finances(int tax_rate, int treasury)
{
    city_data.finance.tax_percentage = tax_rate;
    city_data.finance.treasury = treasury;
}

/** What a city of before could have: the savings of its governor, a salary and a bet on the first horse */
void testkit_set_savings(int savings, int salary_rank, int bet)
{
    city_data.emperor.personal_savings = savings;
    city_emperor_set_salary_rank(salary_rank);
    city_data.games.chosen_horse = bet ? 1 : 0;
    city_data.games.bet_amount = bet;
}

/** Costs, workers and tiles of a building as the engine has them */
void testkit_building_facts(int type, int32_t *cost, int32_t *workers, int32_t *size)
{
    *cost = model_get_building(type)->cost;
    *workers = building_get_laborers(type);
    *size = type == BUILDING_WAREHOUSE ? 3 : building_properties_for_type(type)->size;
}

/** Of last year, but the first ones, what was counted, and what was stolen */
void testkit_look_at_economy(testkit_economy_look *look)
{
    const finance_overview *year = &city_data.finance.last_year;
    memset(look, 0, sizeof(*look));
    look->population = city_population();
    look->workforce = city_data.labor.workers_available;
    look->employed = city_data.labor.workers_employed;
    look->needed = city_data.labor.workers_needed;
    look->treasury = city_data.finance.treasury;
    look->savings = city_data.emperor.personal_savings;
    look->happiness = city_data.sentiment.value;
    look->migration = city_data.migration.percentage;
    look->left = (int32_t) model.left;
    look->came = (int32_t) model.came;
    look->taxes = year->income.taxes;
    look->exports = year->income.exports;
    look->donated = year->income.donated;
    look->others = year->income.total - look->taxes - look->exports - look->donated;
    look->wages = year->expenses.wages;
    look->imports = year->expenses.imports;
    look->levies = year->expenses.levies;
    look->salary = year->expenses.salary;
    look->interest = year->expenses.interest;
    look->sundries = year->expenses.sundries;
    look->tribute = year->expenses.tribute;
    look->construction = year->expenses.construction;
    look->stolen = city_data.finance.stolen_last_year;
    for (int r = 0; r < RESOURCE_MAX; r++) {
        look->made[r] = (int32_t) model.made[r];
        look->used[r] = (int32_t) model.used[r];
        look->worked[r] = (int32_t) model.worked[r];
    }
}
