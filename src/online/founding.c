#include "founding.h"

#include "building/menu.h"
#include "city/military.h"
#include "city/resource.h"
#include "empire/city.h"
#include "empire/empire.h"
#include "empire/object.h"
#include "game/resource.h"
#include "map/grid.h"
#include "map/terrain.h"
#include "online/sim_rules.h"
#include "scenario/allowed_building.h"
#include "scenario/criteria.h"
#include "scenario/data.h"
#include "scenario/demand_change.h"
#include "scenario/earthquake.h"
#include "scenario/emperor_change.h"
#include "scenario/empire.h"
#include "scenario/event/controller.h"
#include "scenario/gladiator_revolt.h"
#include "scenario/invasion.h"
#include "scenario/map.h"
#include "scenario/price_change.h"
#include "scenario/request.h"

#include <string.h>

#define RESCUE_LOAN 3000
#define NUM_FOODS 2
#define NUM_RAW_MATERIALS 3
#define MAX_FROM_ROCK 2

/* Enough land for a few farms, mines or lumber yards */
#define MIN_MEADOW_TILES 60
#define MIN_ROCK_TILES 40
#define MIN_TREE_TILES 60
#define MIN_WATER_TILES 30

typedef struct {
    int meadow;
    int rock;
    int trees;
    int water;
} land;

static uint64_t random_state;

/* Not the random numbers of the game: the land of a seed must not change when the engine does */
static unsigned int next_random(unsigned int limit)
{
    uint64_t z = (random_state += 0x9e3779b97f4a7c15ull);
    z = (z ^ (z >> 30)) * 0xbf58476d1ce4e5b9ull;
    z = (z ^ (z >> 27)) * 0x94d049bb133111ebull;
    return (unsigned int) ((z ^ (z >> 31)) >> 33) % limit;
}

static void survey_land(land *l)
{
    memset(l, 0, sizeof(land));
    for (int y = 0; y < map_grid_height(); y++) {
        for (int x = 0; x < map_grid_width(); x++) {
            int terrain = map_terrain_get(map_grid_offset(x, y));
            l->meadow += (terrain & TERRAIN_MEADOW) != 0;
            l->rock += (terrain & TERRAIN_ROCK) != 0;
            l->trees += (terrain & (TERRAIN_TREE | TERRAIN_SHRUB)) != 0;
            l->water += (terrain & TERRAIN_WATER) != 0;
        }
    }
}

static int num_fishing_points;

static void count_fishing_point(int x, int y)
{
    num_fishing_points++;
}

static int has_fishing_points(void)
{
    num_fishing_points = 0;
    scenario_map_foreach_fishing_point(count_fishing_point);
    return num_fishing_points > 0;
}

static void shuffle(resource_type *items, int count)
{
    for (int i = count - 1; i > 0; i--) {
        int j = next_random(i + 1);
        resource_type other = items[i];
        items[i] = items[j];
        items[j] = other;
    }
}

static void choose_resources(int *produces, uint32_t seed)
{
    land l;
    survey_land(&l);
    random_state = seed + ((uint64_t) l.meadow << 48) + ((uint64_t) l.rock << 32) + ((uint64_t) l.trees << 16) + l.water;

    if (l.meadow >= MIN_MEADOW_TILES) {
        resource_type foods[] = { RESOURCE_WHEAT, RESOURCE_VEGETABLES, RESOURCE_FRUIT, RESOURCE_MEAT };
        shuffle(foods, 4);
        for (int i = 0; i < NUM_FOODS; i++) {
            produces[foods[i]] = 1;
        }
    }
    if (has_fishing_points()) {
        produces[RESOURCE_FISH] = 1;
    }

    resource_type materials[RESOURCE_MAX];
    int count = 0;
    if (l.water >= MIN_WATER_TILES) {
        materials[count++] = RESOURCE_CLAY;
        materials[count++] = RESOURCE_SAND;
    }
    if (l.trees >= MIN_TREE_TILES) {
        materials[count++] = RESOURCE_TIMBER;
    }
    if (l.meadow >= MIN_MEADOW_TILES) {
        materials[count++] = RESOURCE_OLIVES;
        materials[count++] = RESOURCE_VINES;
    }
    if (l.rock >= MIN_ROCK_TILES) {
        materials[count++] = RESOURCE_IRON;
        materials[count++] = RESOURCE_MARBLE;
        materials[count++] = RESOURCE_STONE;
        materials[count++] = RESOURCE_GOLD;
    }
    shuffle(materials, count);
    int chosen = 0;
    int from_rock = 0;
    for (int i = 0; i < count && chosen < NUM_RAW_MATERIALS; i++) {
        resource_type r = materials[i];
        if (r == RESOURCE_IRON || r == RESOURCE_MARBLE || r == RESOURCE_STONE || r == RESOURCE_GOLD) {
            if (from_rock >= MAX_FROM_ROCK) {
                continue;
            }
            from_rock++;
        }
        produces[r] = 1;
        chosen++;
    }
}

/* The other cities of the empire are players, the map of the scenario knows nothing about them */
static void leave_only_our_city(void)
{
    empire_object_clear();
    empire_reset_map();
    full_empire_object *city = empire_object_get_new();
    if (!city) {
        return;
    }
    city->in_use = 1;
    city->city_type = EMPIRE_CITY_OURS;
    city->obj.type = EMPIRE_OBJECT_CITY;
    empire_object_init_cities(SCENARIO_CUSTOM_EMPIRE);
}

static void remove_own_events(void)
{
    scenario_request_clear_all();
    scenario_demand_change_clear_all();
    scenario_price_change_clear_all();
    scenario_events_clear();
    scenario.earthquake.severity = 0;
    scenario.gladiator_revolt.enabled = 0;
    scenario.emperor_change.enabled = 0;
    int max_wages = scenario.random_events.max_wages;
    int min_wages = scenario.random_events.min_wages;
    memset(&scenario.random_events, 0, sizeof(scenario.random_events));
    // these are limits, and loading a city does not accept a 0
    scenario.random_events.max_wages = max_wages;
    scenario.random_events.min_wages = min_wages;
    if (!sim_rules_scenario_invasions()) {
        scenario_invasion_clear();
    }
    scenario_earthquake_init();
    scenario_gladiator_revolt_init();
    scenario_emperor_change_init();
}

static void remove_goals(void)
{
    scenario.is_open_play = 1;
    scenario.reset_favour_monthly = 1;
    memset(&scenario.win_criteria, 0, sizeof(scenario.win_criteria));
    scenario_criteria_init_max_year();
}

void founding_prepare_city(uint32_t seed)
{
    remove_goals();
    remove_own_events();
    scenario.rome_supplies_wheat = 0;
    scenario.rescue_loan = RESCUE_LOAN;
    scenario_allowed_building_enable_all();

    // the client must not look for the empire in its own files
    scenario.empire.id = SCENARIO_CUSTOM_EMPIRE;
    if (!sim_rules_npc_trade() || !empire_object_get_our_city()) { // a land that was made for us has no empire
        leave_only_our_city();
    }
    city_military_determine_distant_battle_city();

    int produces[RESOURCE_MAX] = { 0 };
    choose_resources(produces, seed);
    for (resource_type r = RESOURCE_MIN; r < RESOURCE_MAX; r++) {
        empire_city_change_own_resource_availability(r, produces[r]);
    }
    city_resource_determine_available(1);
    building_menu_update();
}

int founding_is_coastal(void)
{
    return scenario_map_has_river_entry();
}
