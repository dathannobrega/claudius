#include "town.h"

#include "building/building.h"
#include "building/construction.h"
#include "building/construction_building.h"
#include "building/house.h"
#include "building/house_population.h"
#include "building/image.h"
#include "building/properties.h"
#include "building/rotation.h"
#include "city/data_private.h"
#include "city/labor.h"
#include "city/population.h"
#include "core/calc.h"
#include "core/random.h"
#include "empire/city.h"
#include "figure/figure.h"
#include "figure/formation.h"
#include "figure/formation_legion.h"
#include "game/undo.h"
#include "map/building.h"
#include "map/building_tiles.h"
#include "map/figure.h"
#include "map/grid.h"
#include "map/road_access.h"
#include "map/road_network.h"
#include "map/routing.h"
#include "map/routing_terrain.h"
#include "map/terrain.h"
#include "map/tiles.h"
#include "online/sim.h"
#include "scenario/map.h"

#include <limits.h>
#include <stdlib.h>
#include <string.h>

#define MIN_LEGION_SIZE 1
#define MAX_LEGION_SIZE 16
#define BLOCK_HEIGHT 7
#define SUBURBS 12
#define UNREACHABLE 10000
#define TOWER_WORKERS 6
#define LABOR_MILITARY 5 // as the advisor counts the categories
#define FAMILIAR_WITH_EVERYBODY 300 // as many houses as a building can cover, it lasts for longer than any siege

/** What nobody can build on, whatever is cleared */
#define OBSTACLE (TERRAIN_WATER | TERRAIN_ROCK | TERRAIN_ELEVATION | TERRAIN_ACCESS_RAMP | TERRAIN_BUILDING | \
    TERRAIN_MARSHLAND | TERRAIN_BEACH)

typedef struct {
    int population;
    int legions;
    int soldiers;
    int has_walls;
    int towers;
} town_plan;

static struct {
    int x;
    int y;
    int distance;       /**< From the centre to the wall, or to the last street if there is none */
    int block_width;
    int blocked[GRID_SIZE + 1][GRID_SIZE + 1]; /**< Obstacles in the rectangle from the corner of the map */
    int from_entry[GRID_SIZE * GRID_SIZE];
} town;

/** No barracks: the garrison is the one that the empire map shows */
static const struct {
    building_type type;
    int from;           /**< Population of the smallest town that has one */
    int every;          /**< And of how many people more there is another one */
} SERVICES[] = {
    { BUILDING_FORUM, 0, 800 }, { BUILDING_MARKET, 0, 600 }, { BUILDING_PREFECTURE, 0, 300 },
    { BUILDING_ENGINEERS_POST, 0, 400 }, { BUILDING_GRANARY, 0, 1000 }, { BUILDING_WAREHOUSE, 0, 700 },
    { BUILDING_SMALL_TEMPLE_CERES, 0, 900 }, { BUILDING_WELL, 0, 150 }, { BUILDING_DOCTOR, 400, 900 },
    { BUILDING_SMALL_TEMPLE_MARS, 500, 900 }, { BUILDING_THEATER, 500, 900 },
    { BUILDING_SCHOOL, 700, 900 }, { BUILDING_BARBER, 700, 900 }, { BUILDING_SMALL_TEMPLE_VENUS, 700, 900 }
};

static const struct {
    resource_type resource;
    building_type producer;
    building_type workshop;
} TRADES[] = {
    { RESOURCE_WHEAT, BUILDING_WHEAT_FARM, BUILDING_NONE },
    { RESOURCE_VEGETABLES, BUILDING_VEGETABLE_FARM, BUILDING_NONE },
    { RESOURCE_FRUIT, BUILDING_FRUIT_FARM, BUILDING_NONE },
    { RESOURCE_MEAT, BUILDING_PIG_FARM, BUILDING_NONE },
    { RESOURCE_OLIVES, BUILDING_OLIVE_FARM, BUILDING_OIL_WORKSHOP },
    { RESOURCE_VINES, BUILDING_VINES_FARM, BUILDING_WINE_WORKSHOP },
    { RESOURCE_CLAY, BUILDING_CLAY_PIT, BUILDING_POTTERY_WORKSHOP },
    { RESOURCE_TIMBER, BUILDING_TIMBER_YARD, BUILDING_FURNITURE_WORKSHOP },
    { RESOURCE_IRON, BUILDING_IRON_MINE, BUILDING_WEAPONS_WORKSHOP },
    { RESOURCE_MARBLE, BUILDING_MARBLE_QUARRY, BUILDING_NONE },
    { RESOURCE_STONE, BUILDING_STONE_QUARRY, BUILDING_NONE },
    { RESOURCE_SAND, BUILDING_SAND_PIT, BUILDING_NONE },
    { RESOURCE_GOLD, BUILDING_GOLD_MINE, BUILDING_NONE }
};

/* The place */

static void count_obstacles(void)
{
    memset(town.blocked, 0, sizeof(town.blocked));
    for (int y = 0; y < map_grid_height(); y++) {
        for (int x = 0; x < map_grid_width(); x++) {
            town.blocked[y + 1][x + 1] = town.blocked[y][x + 1] + town.blocked[y + 1][x] - town.blocked[y][x] +
                (map_terrain_is(map_grid_offset(x, y), OBSTACLE) != 0);
        }
    }
}

static int obstacles_around(int x, int y, int distance)
{
    int x_end = x + distance + 1;
    int y_end = y + distance + 1;
    return town.blocked[y_end][x_end] - town.blocked[y - distance][x_end] - town.blocked[y_end][x - distance] +
        town.blocked[y - distance][x - distance];
}

/** Far from every obstacle, by the road to Rome and in the middle of it: who comes from there has to march */
static int choose_place(void)
{
    int margin = town.distance + 4;
    map_point entry = scenario_map_entry();
    map_point exit = scenario_map_exit();
    count_obstacles();
    map_routing_update_all();
    map_routing_calculate_distances(entry.x, entry.y);
    for (int i = 0; i < GRID_SIZE * GRID_SIZE; i++) {
        town.from_entry[i] = map_routing_distance(i);
    }
    map_routing_calculate_distances(exit.x, exit.y);
    int best_score = INT_MAX;
    for (int y = margin; y < map_grid_height() - margin; y++) {
        for (int x = margin; x < map_grid_width() - margin; x++) {
            int grid_offset = map_grid_offset(x, y);
            int from_entry = town.from_entry[grid_offset];
            if (from_entry <= 0 || map_terrain_is(grid_offset, OBSTACLE)) {
                continue;
            }
            int from_exit = map_routing_distance(grid_offset);
            if (from_exit <= 0) {
                from_exit = from_entry;
            }
            int score = 10 * obstacles_around(x, y, town.distance + 3) + from_entry + from_exit +
                abs(from_entry - from_exit) / 2;
            if (score < best_score) {
                best_score = score;
                town.x = x;
                town.y = y;
            }
        }
    }
    return best_score != INT_MAX;
}

/** How far from the centre is the street that goes all around. A wall has it outside */
static int get_last_street(const town_plan *plan)
{
    return town.distance + (plan->has_walls ? 2 : 0);
}

static void clear_place(const town_plan *plan)
{
    int distance = town.distance + 3;
    int last_street = get_last_street(plan);
    for (int y = town.y - distance; y <= town.y + distance; y++) {
        for (int x = town.x - distance; x <= town.x + distance; x++) {
            int grid_offset = map_grid_offset(x, y);
            // no herd among the houses
            while (map_figure_at(grid_offset)) {
                figure_delete(figure_get(map_figure_at(grid_offset)));
            }
            if (!map_terrain_is(grid_offset, OBSTACLE)) {
                int is_inside = abs(x - town.x) < last_street && abs(y - town.y) < last_street;
                map_terrain_remove(grid_offset, TERRAIN_TREE | TERRAIN_SHRUB | (is_inside ? TERRAIN_ROAD : 0));
            }
        }
    }
}

/* Streets and walls */

static void set_road(int x, int y)
{
    if (!map_terrain_is(map_grid_offset(x, y), TERRAIN_NOT_CLEAR)) {
        map_tiles_set_road(x, y);
    }
}

/** All of them end in the last one, where the road to Rome arrives */
static void place_streets(const town_plan *plan)
{
    int outside = get_last_street(plan);
    for (int i = -outside; i <= outside; i++) {
        set_road(town.x + i, town.y - outside);
        set_road(town.x + i, town.y + outside);
        set_road(town.x - outside, town.y + i);
        set_road(town.x + outside, town.y + i);
        set_road(town.x + i, town.y);
        set_road(town.x, town.y + i);
    }
    int inside = town.distance - 1;
    for (int y = -inside; y <= inside; y++) {
        for (int x = -inside; x <= inside; x++) {
            if (x % town.block_width == 0 || y % BLOCK_HEIGHT == 0) {
                set_road(town.x + x, town.y + y);
            }
        }
    }
}

static void place_on_wall(building_type type, int x, int y)
{
    if (map_grid_is_inside(x, y, 2)) {
        building_construction_place_building(type, x, y, 1);
    }
}

static void place_wall_tile(int x, int y)
{
    int grid_offset = map_grid_offset(x, y);
    if (!map_terrain_is(grid_offset, OBSTACLE)) {
        map_terrain_remove(grid_offset, TERRAIN_ROAD);
        building_construction_place_wall(grid_offset);
    }
}

/** Sentries and a ballista, as if they had been there for years */
static void man_tower(building *b)
{
    b->num_workers = TOWER_WORKERS;
    figure *sentry = figure_create(FIGURE_TOWER_SENTRY, b->x, b->y, DIR_0_TOP);
    sentry->building_id = b->id;
    sentry->action_state = FIGURE_ACTION_170_TOWER_SENTRY_AT_REST;
    b->figure_id = sentry->id;
    figure *ballista = figure_create(FIGURE_BALLISTA, b->x, b->y, DIR_0_TOP);
    ballista->building_id = b->id;
    ballista->action_state = FIGURE_ACTION_180_BALLISTA_CREATED;
    b->figure_id4 = ballista->id;
}

/** Two squares of wall with a gate in the middle of each side. The towers are at the gates and then in the corners */
static void place_walls(int towers)
{
    static const int GATES[4][2] = { { 0, -1 }, { 0, 1 }, { -1, 0 }, { 1, 0 } };
    int low = -town.distance - 1; // the upper left corner of what stands on the wall, which is two tiles wide
    int high = town.distance;
    int order[4] = { 0, 1, 2, 3 };
    int far[4];
    for (int i = 0; i < 4; i++) {
        int x = town.x + GATES[i][0] * (town.distance + 2);
        int y = town.y + GATES[i][1] * (town.distance + 2);
        far[i] = town.from_entry[map_grid_offset(x, y)];
        far[i] = far[i] > 0 ? far[i] : UNREACHABLE;
    }
    for (int i = 1; i < 4; i++) {
        for (int j = i; j > 0 && far[order[j]] < far[order[j - 1]]; j--) {
            int other = order[j];
            order[j] = order[j - 1];
            order[j - 1] = other;
        }
    }

    place_on_wall(BUILDING_GATEHOUSE, town.x - 1, town.y + low);
    place_on_wall(BUILDING_GATEHOUSE, town.x - 1, town.y + high);
    place_on_wall(BUILDING_GATEHOUSE, town.x + low, town.y - 1);
    place_on_wall(BUILDING_GATEHOUSE, town.x + high, town.y - 1);
    for (int i = low; i <= high + 1; i++) {
        for (int thickness = 0; thickness < 2; thickness++) {
            place_wall_tile(town.x + i, town.y + low + thickness);
            place_wall_tile(town.x + i, town.y + high + thickness);
            place_wall_tile(town.x + low + thickness, town.y + i);
            place_wall_tile(town.x + high + thickness, town.y + i);
        }
    }
    for (int i = 0; i < towers && i < SIM_MAX_TOWN_TOWERS; i++) {
        int x, y;
        if (i < 8) {
            const int *gate = GATES[order[i / 2]];
            int beside = i % 2 ? 3 : -5;
            x = gate[0] ? (gate[0] < 0 ? low : high) : beside;
            y = gate[1] ? (gate[1] < 0 ? low : high) : beside;
        } else {
            x = i % 2 ? low : high;
            y = i % 4 < 2 ? low : high;
        }
        place_on_wall(BUILDING_TOWER, town.x + x, town.y + y);
    }
    for (building *b = building_first_of_type(BUILDING_TOWER); b; b = b->next_of_type) {
        man_tower(b);
    }
}

/* Buildings */

static int is_free(int x, int y, int size)
{
    if (!map_grid_is_inside(x - 1, y - 1, size + 2)) {
        return 0;
    }
    for (int dy = 0; dy < size; dy++) {
        for (int dx = 0; dx < size; dx++) {
            int grid_offset = map_grid_offset(x + dx, y + dy);
            if (map_terrain_is(grid_offset, TERRAIN_NOT_CLEAR) || map_figure_at(grid_offset)) {
                return 0;
            }
        }
    }
    return 1;
}

static int place_house(int x, int y)
{
    int x_road, y_road;
    if (!is_free(x, y, 1) || !map_closest_road_within_radius(x, y, 1, 2, &x_road, &y_road)) {
        return 0;
    }
    building *b = building_create(BUILDING_HOUSE_VACANT_LOT, x, y);
    if (!b->id) {
        return 0;
    }
    map_building_tiles_add(b->id, x, y, 1, building_image_get(b), TERRAIN_BUILDING);
    return b->id;
}

static int place_at(building_type type, int x, int y)
{
    map_point road;
    int size = type == BUILDING_WAREHOUSE ? 3 : building_properties_for_type(type)->size;
    if (type == BUILDING_HOUSE_VACANT_LOT) {
        return place_house(x, y);
    }
    // of a warehouse, only the office in its upper corner needs the road
    int office = type == BUILDING_WAREHOUSE ? 1 : size;
    if (!is_free(x, y, size) || !map_has_road_access(x, y, office, &road)) {
        return 0;
    }
    if (building_is_fort(type) && !is_free(x + size, y - 1, 4)) {
        return 0;
    }
    return building_construction_place_building(type, x, y, 1) ? map_building_at(map_grid_offset(x, y)) : 0;
}

/**
 * Next to a road and as close to the centre as possible, on any side
 * @return Id of the building, 0 if there was no place in the town nor right outside
 */
static int place_building(building_type type)
{
    int size = type == BUILDING_WAREHOUSE ? 3 : building_properties_for_type(type)->size;
    int x_center = town.x - size / 2;
    int y_center = town.y - size / 2;
    for (int distance = 0; distance <= town.distance + SUBURBS; distance++) {
        int length = 8 * distance;
        int first = length ? random_between_from_simulation(0, length - 1) : 0;
        for (int i = 0; i < (length ? length : 1); i++) {
            int step = length ? (first + i) % length : 0;
            int along = distance ? step % (2 * distance) - distance : 0;
            int side = distance ? step / (2 * distance) : 0;
            int x = side == 0 ? along : side == 1 ? distance : side == 2 ? -along : -distance;
            int y = side == 0 ? -distance : side == 1 ? along : side == 2 ? distance : -along;
            int id = place_at(type, x_center + x, y_center + y);
            if (id) {
                return id;
            }
        }
    }
    return 0;
}

static void place_trades(int population)
{
    for (unsigned int i = 0; i < sizeof(TRADES) / sizeof(TRADES[0]); i++) {
        if (!empire_can_produce_resource_locally(TRADES[i].resource)) {
            continue;
        }
        for (int people = 0; people < population; people += 500) {
            if (TRADES[i].workshop) {
                place_building(TRADES[i].workshop);
            }
            place_building(TRADES[i].producer);
        }
    }
}

static void place_buildings(const town_plan *plan)
{
    static const building_type FORTS[SIM_MAX_TOWN_LEGIONS] = {
        BUILDING_FORT_AUXILIA_INFANTRY, BUILDING_FORT_JAVELIN, BUILDING_FORT_LEGIONARIES, BUILDING_FORT_ARCHERS,
        BUILDING_FORT_MOUNTED, BUILDING_FORT_LEGIONARIES
    };
    building_rotation_remove_rotation();
    building_rotation_setup_rotation(0); // the parade ground is to the right of the fort
    if (plan->has_walls) {
        place_building(BUILDING_SENATE);
    }
    place_building(BUILDING_MESS_HALL); // no fort without it
    for (int i = 0; i < plan->legions; i++) {
        place_building(FORTS[i]);
    }
    for (unsigned int i = 0; i < sizeof(SERVICES) / sizeof(SERVICES[0]); i++) {
        for (int people = SERVICES[i].from; people <= plan->population; people += SERVICES[i].every) {
            place_building(SERVICES[i].type);
        }
    }
    place_trades(plan->population);
}

/* People */

static void settle(int population)
{
    while (population > 0) {
        int id = place_building(BUILDING_HOUSE_VACANT_LOT);
        if (!id) {
            return;
        }
        building *house = building_get(id);
        building_house_change_to(house, BUILDING_HOUSE_SMALL_TENT); // what never gets worse
        int people = calc_bound(house_population_get_capacity(house), 1, population);
        house->house_population = people;
        house->house_population_room = 0;
        house->house_highest_population = people;
        house->resources[RESOURCE_WHEAT] = 100;
        city_population_add(people);
        population -= people;
    }
}

static void begin_work(void)
{
    city_labor_set_priority(LABOR_MILITARY, 1); // the towers first
    for (int i = 1; i < building_count(); i++) {
        building *b = building_get(i);
        if (b->state == BUILDING_STATE_CREATED || b->state == BUILDING_STATE_IN_USE) {
            b->state = BUILDING_STATE_IN_USE;
            if (building_get_laborers(b->type)) {
                b->houses_covered = FAMILIAR_WITH_EVERYBODY;
            }
        }
    }
    for (building *b = building_first_of_type(BUILDING_GRANARY); b; b = b->next_of_type) {
        b->resources[RESOURCE_WHEAT] = 1200;
    }
    house_population_update_migration(); // counts who can work
    city_labor_update();
}

static void place_garrison(int soldiers)
{
    for (int id = 1; id < formation_count(); id++) {
        formation *m = formation_get(id);
        if (m->in_use != 1 || !formation_is_city_legion(m)) {
            continue;
        }
        m->standard_x = m->x_home = m->x;
        m->standard_y = m->y_home = m->y;
        m->layout = FORMATION_DOUBLE_LINE_1;
        for (int i = 0; i < soldiers; i++) {
            figure *f = figure_create(m->figure_type, m->x, m->y, DIR_0_TOP);
            f->formation_id = id;
            f->formation_at_rest = 1;
            f->action_state = FIGURE_ACTION_80_SOLDIER_AT_REST;
        }
    }
    formation_calculate_figures();
}

int town_raise(const sim_input *input)
{
    if (input->argc != 5) {
        return SIM_ERR_BAD_ARGS;
    }
    town_plan plan = { input->args[0], input->args[1], input->args[2], input->args[3], input->args[4] };
    if (plan.population < 0 || plan.population > SIM_MAX_TOWN_POPULATION ||
        plan.legions < 0 || plan.legions > SIM_MAX_TOWN_LEGIONS ||
        plan.soldiers < MIN_LEGION_SIZE || plan.soldiers > MAX_LEGION_SIZE || plan.has_walls < 0 || plan.has_walls > 1 ||
        plan.towers < 0 || plan.towers > SIM_MAX_TOWN_TOWERS || (plan.towers && !plan.has_walls)) {
        return SIM_ERR_BAD_ARGS;
    }
    if (!sim_is_online() || sim_tick() || city_population() || formation_get_num_legions()) {
        return SIM_ERR_NOT_ALLOWED;
    }
    town.distance = 9 + plan.legions + plan.population / 400;
    town.block_width = random_between_from_simulation(9, 11);
    if (!choose_place()) {
        return SIM_ERR_NOT_ALLOWED;
    }
    clear_place(&plan);
    place_streets(&plan);
    if (plan.has_walls) {
        place_walls(plan.towers);
    }
    place_buildings(&plan);
    settle(plan.population);
    begin_work();
    place_garrison(plan.soldiers);

    building_construction_clear_type();
    game_undo_disable();
    map_tiles_update_all_empty_land();
    map_tiles_update_all_walls();
    map_tiles_update_all_roads();
    map_tiles_update_all_aqueducts(0);
    map_routing_update_all();
    map_road_network_update();
    return SIM_OK;
}
