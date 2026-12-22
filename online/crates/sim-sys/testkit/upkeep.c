#include "online/upkeep.h"

#include "building/building.h"
#include "building/construction_building.h"
#include "building/house_service.h"
#include "building/monument.h"
#include "building/properties.h"
#include "building/rotation.h"
#include "building/warehouse.h"
#include "city/data_private.h"
#include "city/message.h"
#include "city/population.h"
#include "city/resource.h"
#include "figure/formation.h"
#include "game/resource.h"
#include "map/grid.h"
#include "scenario/map.h"

#include <string.h>

/** Mirror of `UpkeepLook` in `src/upkeep.rs`: only numbers of 32 bits */
typedef struct {
    int32_t has_legions;
    upkeep_supplies legions;
    int32_t has_monuments;
    upkeep_supplies monuments;
    int32_t worn_legions;
    int32_t bad_legions;
    int32_t lowest_morale;
    int32_t highest_morale;
    int32_t neglected_monuments;
    int32_t messages;
    int32_t population;
    int32_t treasury;
    int32_t taxes;
    int32_t exports;
    int32_t wages;
    int32_t other_expenses;
} testkit_upkeep_look;

/** All that there is of a resource in the warehouses and in the barracks. Nothing else in the city changes */
void testkit_set_stock(int resource, int loads)
{
    for (building *b = building_first_of_type(BUILDING_WAREHOUSE); b; b = b->next_of_type) {
        building_warehouse_try_remove_resource(b, resource, 1000);
    }
    for (building *b = building_first_of_type(BUILDING_BARRACKS); b; b = b->next_of_type) {
        b->resources[resource] = 0;
    }
    for (building *b = building_first_of_type(BUILDING_WAREHOUSE); b && loads > 0; b = b->next_of_type) {
        loads -= building_warehouse_try_add_resource(b, resource, loads, 0);
    }
}

int testkit_get_stock(int resource)
{
    int loads = 0;
    for (building *b = building_first_of_type(BUILDING_WAREHOUSE); b; b = b->next_of_type) {
        loads += building_warehouse_get_amount(b, resource);
    }
    return loads;
}

void testkit_set_stockpiled(int resource, int is_stockpiled)
{
    if (city_resource_is_stockpiled(resource) != is_stockpiled) {
        city_resource_toggle_stockpiled(resource);
    }
}

/** Builds something wherever there is room, without roads and without workers. @return The id of the building, or 0 */
int testkit_build_anywhere(int type)
{
    building_rotation_remove_rotation();
    for (int y = 1; y < map_grid_height() - 1; y++) {
        for (int x = 1; x < map_grid_width() - 1; x++) {
            if (building_construction_place_building(type, x, y, 1)) {
                building *b = building_first_of_type(type);
                while (b->next_of_type) {
                    b = b->next_of_type;
                }
                return b->id;
            }
        }
    }
    return 0;
}

/** Only so many houses stay, and those who lived in the others leave the province */
void testkit_keep_houses(int count)
{
    for (int id = 1; id < building_count(); id++) {
        building *b = building_get(id);
        if (b->state != BUILDING_STATE_IN_USE || !b->house_size || count-- > 0) {
            continue;
        }
        city_population_remove_home_removed(b->house_population);
        b->house_population = 0;
        b->state = BUILDING_STATE_DELETED_BY_GAME;
    }
}

/** All the workers of the city go to its great monuments and warehouses */
void testkit_close_workplaces(void)
{
    for (int id = 1; id < building_count(); id++) {
        building *b = building_get(id);
        if (b->state == BUILDING_STATE_IN_USE && building_get_laborers(b->type) && !upkeep_needs_marble(b->type) &&
            b->type != BUILDING_WAREHOUSE) {
            b->state = BUILDING_STATE_MOTHBALLED;
        }
    }
}

/** @return The entertainment of a house of some level that has a theater, and an amphitheater if it is so said */
int testkit_measure_entertainment(int level, int has_amphitheater)
{
    building *b = building_create(BUILDING_HOUSE_SMALL_TENT + level, scenario_map_entry().x, scenario_map_entry().y);
    b->state = BUILDING_STATE_IN_USE;
    b->house_size = 1;
    b->data.house.theater = 1;
    b->data.house.amphitheater_actor = has_amphitheater;
    b->data.house.temple_venus = 1;
    house_service_calculate_culture_aggregates();
    int entertainment = b->data.house.entertainment;
    b->state = BUILDING_STATE_DELETED_BY_GAME;
    return entertainment;
}

/** What a house of some level needs of entertainment */
int testkit_needed_entertainment(int level)
{
    return model_get_house(level)->entertainment;
}

/** A monument that is finished, with a module if it has them. It stands nowhere: only its effects are there */
int testkit_give_monument(int type, int module)
{
    building *b = building_first_of_type(type);
    if (!b) {
        b = building_create(type, scenario_map_entry().x, scenario_map_entry().y);
    }
    b->state = BUILDING_STATE_IN_USE;
    b->monument.phase = MONUMENT_FINISHED;
    b->monument.upgrades = module;
    b->num_workers = building_get_laborers(type);
    return b->id;
}

void testkit_look_at_upkeep(testkit_upkeep_look *look)
{
    static const building_type MONUMENTS[] = {
        BUILDING_GRAND_TEMPLE_CERES, BUILDING_GRAND_TEMPLE_NEPTUNE, BUILDING_GRAND_TEMPLE_MERCURY,
        BUILDING_GRAND_TEMPLE_MARS, BUILDING_GRAND_TEMPLE_VENUS, BUILDING_PANTHEON, BUILDING_COLOSSEUM,
        BUILDING_HIPPODROME
    };
    memset(look, 0, sizeof(*look));
    look->has_legions = upkeep_get_legion_supplies(&look->legions);
    look->has_monuments = upkeep_get_monument_supplies(&look->monuments);
    look->lowest_morale = 100;
    for (int id = 1; id < formation_count(); id++) {
        const formation *m = formation_get(id);
        if (m->in_use != 1 || !formation_is_city_legion(m) || !m->num_figures) {
            continue;
        }
        look->worn_legions += upkeep_get_legion_condition(id) == UPKEEP_WORN;
        look->bad_legions += upkeep_get_legion_condition(id) == UPKEEP_BAD;
        look->lowest_morale = m->morale < look->lowest_morale ? m->morale : look->lowest_morale;
        look->highest_morale = m->morale > look->highest_morale ? m->morale : look->highest_morale;
    }
    for (int i = 0; i < 8; i++) {
        look->neglected_monuments += upkeep_is_neglected(MONUMENTS[i]);
    }
    for (int i = 0; i < city_message_count(); i++) {
        int type = city_message_get(i)->message_type;
        look->messages += type == MESSAGE_EQUIPMENT_RUNS_OUT || type == MESSAGE_MARBLE_RUNS_OUT;
    }
    const finance_overview *year = &city_data.finance.last_year;
    look->population = city_population();
    look->treasury = city_data.finance.treasury;
    look->taxes = year->income.taxes;
    look->exports = year->income.exports;
    look->wages = year->expenses.wages;
    look->other_expenses = year->expenses.total - year->expenses.wages - year->expenses.construction;
}
