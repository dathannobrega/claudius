#include "testkit.h"

#include "building/barracks.h"
#include "building/building.h"
#include "building/construction.h"
#include "building/construction_building.h"
#include "building/destruction.h"
#include "building/house.h"
#include "building/house_population.h"
#include "building/image.h"
#include "building/monument.h"
#include "building/properties.h"
#include "building/rotation.h"
#include "building/storage.h"
#include "building/warehouse.h"
#include "city/constants.h"
#include "city/data_private.h"
#include "city/festival.h"
#include "city/finance.h"
#include "city/games.h"
#include "city/military.h"
#include "city/population.h"
#include "city/resource.h"
#include "core/calc.h"
#include "empire/city.h"
#include "figure/figure.h"
#include "figure/formation.h"
#include "figure/formation_legion.h"
#include "game/undo.h"
#include "map/aqueduct.h"
#include "map/bridge.h"
#include "map/building.h"
#include "map/building_tiles.h"
#include "map/grid.h"
#include "map/point.h"
#include "map/road_network.h"
#include "map/routing.h"
#include "map/routing_terrain.h"
#include "map/terrain.h"
#include "map/tiles.h"
#include "map/water_supply.h"
#include "scenario/invasion.h"
#include "scenario/map.h"

#include <stdio.h>
#include <string.h>

#define BLOCK_WIDTH 15
#define BLOCK_HEIGHT 7
#define BLOCKED (TERRAIN_WATER | TERRAIN_ROCK | TERRAIN_ACCESS_RAMP | TERRAIN_ELEVATION | TERRAIN_BUILDING)

static uint32_t random_state;
static uint8_t in_reach[GRID_SIZE * GRID_SIZE];

static int next_random(int max)
{
    random_state = random_state * 1103515245u + 12345u;
    return (int) ((random_state >> 16) & 0x7fff) % max;
}

static int width(void)
{
    return map_grid_width();
}

static int height(void)
{
    return map_grid_height();
}

// some bands have fewer vertical roads, so that the hippodrome and the forts fit in them
static int is_vertical_road(int x, int y)
{
    int distance = (y / BLOCK_HEIGHT) % 3 == 1 ? 3 * BLOCK_WIDTH : BLOCK_WIDTH;
    return x % distance == 0;
}

static int is_street(int x, int y)
{
    return y % BLOCK_HEIGHT == 0 || is_vertical_road(x, y);
}

static int size_of(building_type type)
{
    return type == BUILDING_WAREHOUSE ? 3 : building_properties_for_type(type)->size;
}

static int area_has_streets(int x, int y, int size)
{
    for (int dy = 0; dy < size; dy++) {
        for (int dx = 0; dx < size; dx++) {
            if (is_street(x + dx, y + dy)) {
                return 1;
            }
        }
    }
    return 0;
}

static int has_required_terrain(building_type type, int x, int y)
{
    switch (type) {
        case BUILDING_WHEAT_FARM:
        case BUILDING_VEGETABLE_FARM:
        case BUILDING_FRUIT_FARM:
        case BUILDING_OLIVE_FARM:
        case BUILDING_VINES_FARM:
        case BUILDING_PIG_FARM:
            return map_terrain_exists_tile_in_radius_with_type(x, y, 3, 1, TERRAIN_MEADOW);
        case BUILDING_MARBLE_QUARRY:
        case BUILDING_IRON_MINE:
        case BUILDING_GOLD_MINE:
        case BUILDING_STONE_QUARRY:
            return map_terrain_exists_rock_in_radius(x, y, 2, 1);
        case BUILDING_TIMBER_YARD:
            return map_terrain_exists_tile_in_radius_with_type(x, y, 2, 1, TERRAIN_SHRUB | TERRAIN_TREE);
        case BUILDING_CLAY_PIT:
        case BUILDING_SAND_PIT:
            return map_terrain_exists_tile_in_radius_with_type(x, y, 2, 3, TERRAIN_WATER | TERRAIN_BEACH);
        default:
            return 1;
    }
}

/** Rivers split most of the maps: only the side of the entry is of use, and whatever the bridges join */
static void find_land_in_reach(void)
{
    map_routing_update_land();
    map_routing_calculate_distances(scenario_map_entry().x, scenario_map_entry().y);
    memset(in_reach, 0, sizeof(in_reach));
    for (int y = 0; y < height(); y++) {
        for (int x = 0; x < width(); x++) {
            in_reach[map_grid_offset(x, y)] = map_routing_distance(map_grid_offset(x, y)) > 0;
        }
    }
}

static int has_street_in_reach(int x, int y, int size)
{
    for (int i = 0; i < size; i++) {
        int above = map_grid_offset(x + i, y - 1);
        int below = map_grid_offset(x + i, y + size);
        if ((in_reach[above] && map_terrain_is(above, TERRAIN_ROAD)) ||
            (in_reach[below] && map_terrain_is(below, TERRAIN_ROAD))) {
            return 1;
        }
    }
    return 0;
}

static int try_place(building_type type, int x, int y)
{
    int size = size_of(type);
    if (x < 1 || y < 1 || x + size >= width() || y + size >= height() || area_has_streets(x, y, size) ||
        !has_street_in_reach(x, y, size) || !has_required_terrain(type, x, y)) {
        return 0;
    }
    return building_construction_place_building(type, x, y, 1);
}

static void set_rotation(int rotation)
{
    building_rotation_remove_rotation();
    building_rotation_setup_rotation(rotation);
}

/** Tries every free place next to a street, starting anywhere. Every building lands in a different part of the map */
static int place_somewhere(building_type type, int rotation)
{
    int total_rows = (height() - 2) / BLOCK_HEIGHT;
    int first_row = next_random(total_rows);
    int first_x = next_random(width());
    int size = size_of(type);
    for (int i = 0; i < total_rows; i++) {
        int street_y = (first_row + i) % total_rows * BLOCK_HEIGHT;
        for (int j = 0; j < width(); j++) {
            int x = (first_x + j) % width();
            set_rotation(rotation);
            // right below the street, or right above the next one
            if (try_place(type, x, street_y + 1) || try_place(type, x, street_y + BLOCK_HEIGHT - size)) {
                return 1;
            }
        }
    }
    return 0;
}

static int place_many(building_type type, int count, int rotation)
{
    int placed = 0;
    for (int i = 0; i < count; i++) {
        if (!place_somewhere(type, rotation)) {
            break;
        }
        placed++;
    }
    return placed;
}

static int place_waterside(building_type type, int count)
{
    int placed = 0;
    int last_x = -100;
    int last_y = -100;
    for (int y = 1; y < height() - 4 && placed < count; y++) {
        for (int x = 1; x < width() - 4 && placed < count; x++) {
            if (x - last_x < 8 && x - last_x > -8 && y - last_y < 8) {
                continue;
            }
            if (building_construction_place_building(type, x, y, 1)) {
                last_x = x;
                last_y = y;
                placed++;
                // without a road next to it nobody works there
                int size = size_of(type);
                for (int dy = -1; dy <= size; dy++) {
                    for (int dx = -1; dx <= size; dx++) {
                        if (!map_terrain_is(map_grid_offset(x + dx, y + dy), TERRAIN_NOT_CLEAR)) {
                            map_tiles_set_road(x + dx, y + dy);
                        }
                    }
                }
            }
        }
    }
    return placed;
}

static void clear_vegetation(void)
{
    for (int y = 1; y < height() - 1; y++) {
        for (int x = 1; x < width() - 1; x++) {
            int grid_offset = map_grid_offset(x, y);
            // woods are left for the timber yards
            int is_wood = (x / BLOCK_WIDTH + y / BLOCK_HEIGHT) % 5 == 0 && x % BLOCK_WIDTH > 9 && !is_street(x, y);
            if (!is_wood && !map_terrain_is(grid_offset, BLOCKED)) {
                map_terrain_remove(grid_offset, TERRAIN_TREE | TERRAIN_SHRUB);
            }
        }
    }
    map_tiles_update_all_empty_land();
}

static void place_streets(void)
{
    for (int y = 1; y < height() - 1; y++) {
        for (int x = 1; x < width() - 1; x++) {
            int grid_offset = map_grid_offset(x, y);
            if (is_street(x, y) && !map_terrain_is(grid_offset, TERRAIN_NOT_CLEAR | TERRAIN_BUILDING)) {
                map_tiles_set_road(x, y);
            }
        }
    }
    // the way to Rome
    map_point entry = scenario_map_entry();
    for (int y = entry.y - 8; y <= entry.y + 8; y++) {
        for (int x = entry.x - 8; x <= entry.x + 8; x++) {
            if (x > 0 && y > 0 && x < width() - 1 && y < height() - 1 && (x == entry.x || y == entry.y) &&
                !map_terrain_is(map_grid_offset(x, y), TERRAIN_NOT_CLEAR)) {
                map_tiles_set_road(x, y);
            }
        }
    }
}

static int place_bridges(int count, int is_ship_bridge)
{
    static grid_slice blocking;
    int placed = 0;
    for (int y = 2; y < height() - 2 && placed < count; y++) {
        for (int x = 2 + placed * 7; x < width() - 2 && placed < count; x++) {
            int length, direction;
            blocking.size = 0;
            if (!map_bridge_calculate_length_direction(x, y, &length, &direction, &blocking) || length > 12) {
                continue;
            }
            if (map_bridge_add(x, y, is_ship_bridge) > 1) {
                placed++;
                y += 9;
                break;
            }
        }
    }
    map_bridge_reset_building_length();
    return placed;
}

/** A wall along a row, with a gatehouse where it meets a street and towers. It leaves a way around, not every street has a gate */
static int place_fortification(int row)
{
    int placed = 0;
    int y = row * BLOCK_HEIGHT + 3;
    for (int x = width() / 5; x < width() * 4 / 5; x++) {
        for (int dy = 0; dy < 2; dy++) {
            int grid_offset = map_grid_offset(x, y + dy);
            if (!is_vertical_road(x, y) && !is_vertical_road(x + 1, y) &&
                !map_terrain_is(grid_offset, TERRAIN_NOT_CLEAR)) {
                placed += building_construction_place_wall(grid_offset);
            }
        }
    }
    for (int x = width() / 5; x < width() * 4 / 5; x++) {
        if (is_vertical_road(x + 1, y)) {
            placed += building_construction_place_building(BUILDING_GATEHOUSE, x, y, 1);
        } else if (x % BLOCK_WIDTH == 7) {
            placed += building_construction_place_building(BUILDING_TOWER, x, y, 1);
        }
    }
    return placed;
}

static int place_water_supply(void)
{
    int placed = 0;
    int last_x = -100;
    int last_y = -100;
    for (int y = 2; y < height() - 4; y++) {
        for (int x = 2; x < width() - 4; x++) {
            if ((x - last_x < 9 && x - last_x > -9 && y - last_y < 9) || area_has_streets(x, y, 3) ||
                !map_terrain_exists_tile_in_radius_with_type(x, y, 3, 1, TERRAIN_WATER)) {
                continue;
            }
            if (building_construction_place_building(BUILDING_RESERVOIR, x, y, 1)) {
                last_x = x;
                last_y = y;
                placed++;
            }
        }
    }
    map_tiles_update_all_aqueducts(0);
    return placed;
}

static int place_vacant_lot(int x, int y)
{
    building *b = building_create(BUILDING_HOUSE_VACANT_LOT, x, y);
    if (!b->id) {
        return 0;
    }
    map_building_tiles_add(b->id, x, y, 1, building_image_get(b), TERRAIN_BUILDING);
    return 1;
}

static int place_houses(void)
{
    int placed = 0;
    for (int y = 1; y < height() - 1; y++) {
        for (int x = 1; x < width() - 1; x++) {
            int row = y % BLOCK_HEIGHT;
            // always a way through, also where there is no street
            if (map_terrain_is(map_grid_offset(x, y), TERRAIN_NOT_CLEAR) || x % BLOCK_WIDTH == 0) {
                continue;
            }
            if (row == 3 && x % 6 == 3) {
                building_construction_place_building(BUILDING_WELL, x, y, 1);
            } else if (row == 1 && x % 6 == 1) {
                building_construction_place_building(BUILDING_FOUNTAIN, x, y, 1);
            } else if (row == 1 || row == 2 || row == 5 || row == 6) {
                placed += place_vacant_lot(x, y);
            }
        }
    }
    return placed;
}

static void open_trade_routes(void)
{
    for (int i = 0; i < empire_city_get_array_size(); i++) {
        empire_city *city = empire_city_get(i);
        if (city && city->in_use && city->type == EMPIRE_CITY_TRADE && !city->is_open) {
            empire_city_open_trade(i, 0);
        }
    }
}

int testkit_build_city(uint32_t seed)
{
    static const struct {
        building_type type;
        int count;
    } MIX[] = {
        { BUILDING_SENATE, 1 }, { BUILDING_BARRACKS, 1 }, { BUILDING_MESS_HALL, 1 }, { BUILDING_MILITARY_ACADEMY, 1 },
        { BUILDING_WAREHOUSE, 8 }, { BUILDING_GRANARY, 6 }, { BUILDING_MARKET, 10 }, { BUILDING_FORUM, 5 },
        { BUILDING_PREFECTURE, 16 }, { BUILDING_ENGINEERS_POST, 14 }, { BUILDING_WHEAT_FARM, 8 },
        { BUILDING_VEGETABLE_FARM, 4 }, { BUILDING_FRUIT_FARM, 3 }, { BUILDING_PIG_FARM, 3 }, { BUILDING_OLIVE_FARM, 3 },
        { BUILDING_VINES_FARM, 3 }, { BUILDING_CLAY_PIT, 3 }, { BUILDING_TIMBER_YARD, 4 }, { BUILDING_IRON_MINE, 3 },
        { BUILDING_MARBLE_QUARRY, 2 }, { BUILDING_GOLD_MINE, 1 }, { BUILDING_SAND_PIT, 2 }, { BUILDING_STONE_QUARRY, 2 },
        { BUILDING_CONCRETE_MAKER, 1 }, { BUILDING_BRICKWORKS, 1 },
        { BUILDING_POTTERY_WORKSHOP, 3 }, { BUILDING_FURNITURE_WORKSHOP, 3 }, { BUILDING_OIL_WORKSHOP, 3 },
        { BUILDING_WINE_WORKSHOP, 3 }, { BUILDING_WEAPONS_WORKSHOP, 3 }, { BUILDING_ARMOURY, 1 },
        { BUILDING_THEATER, 4 }, { BUILDING_AMPHITHEATER, 2 }, { BUILDING_ARENA, 1 }, { BUILDING_COLOSSEUM, 1 },
        { BUILDING_ACTOR_COLONY, 2 }, { BUILDING_GLADIATOR_SCHOOL, 2 }, { BUILDING_LION_HOUSE, 1 },
        { BUILDING_CHARIOT_MAKER, 2 }, { BUILDING_TAVERN, 3 }, { BUILDING_SMALL_TEMPLE_CERES, 3 },
        { BUILDING_SMALL_TEMPLE_NEPTUNE, 2 }, { BUILDING_SMALL_TEMPLE_MERCURY, 2 }, { BUILDING_SMALL_TEMPLE_MARS, 2 },
        { BUILDING_SMALL_TEMPLE_VENUS, 2 }, { BUILDING_LARGE_TEMPLE_CERES, 1 }, { BUILDING_LARGE_TEMPLE_MARS, 1 },
        { BUILDING_ORACLE, 1 }, { BUILDING_LARARIUM, 3 }, { BUILDING_SHRINE_VENUS, 2 },
        { BUILDING_DOCTOR, 5 }, { BUILDING_HOSPITAL, 2 }, { BUILDING_BATHHOUSE, 5 }, { BUILDING_BARBER, 5 },
        { BUILDING_LATRINES, 4 }, { BUILDING_SCHOOL, 4 }, { BUILDING_ACADEMY, 1 }, { BUILDING_LIBRARY, 3 },
        { BUILDING_MISSION_POST, 1 }, { BUILDING_WORKCAMP, 2 }, { BUILDING_ARCHITECT_GUILD, 1 },
        { BUILDING_CARAVANSERAI, 1 }, { BUILDING_DEPOT, 2 }, { BUILDING_WATCHTOWER, 3 }, { BUILDING_GOVERNORS_HOUSE, 1 },
        { BUILDING_SMALL_STATUE, 5 }, { BUILDING_MEDIUM_STATUE, 2 }, { BUILDING_SMALL_POND, 1 }, { BUILDING_CITY_MINT, 1 },
        { BUILDING_HIGHWAY_STATION, 1 },
    };
    static const building_type FORTS[] = {
        BUILDING_FORT_LEGIONARIES, BUILDING_FORT_JAVELIN, BUILDING_FORT_MOUNTED,
        BUILDING_FORT_AUXILIA_INFANTRY, BUILDING_FORT_ARCHERS
    };
    int placed = 0;
    random_state = seed;
    city_finance_treasury_add(1000000);

    clear_vegetation();
    placed += place_waterside(BUILDING_DOCK, 2);
    placed += place_waterside(BUILDING_WHARF, 3);
    placed += place_waterside(BUILDING_SHIPYARD, 1);
    place_streets();
    placed += place_bridges(3, 0);
    placed += place_bridges(1, 1);
    find_land_in_reach();
    placed += place_water_supply();

    placed += place_somewhere(BUILDING_HIPPODROME, 0);
    placed += place_somewhere(BUILDING_SENATE, 0);
    placed += place_somewhere(BUILDING_MESS_HALL, 0);
    for (int i = 0; i < (int) (sizeof(FORTS) / sizeof(FORTS[0])); i++) {
        // the parade ground is beside the fort only with the first rotation
        placed += place_somewhere(FORTS[i], 0);
    }
    placed += place_fortification(2);
    placed += place_fortification(height() / BLOCK_HEIGHT - 3);
    for (unsigned int i = 0; i < sizeof(MIX) / sizeof(MIX[0]); i++) {
        placed += place_many(MIX[i].type, MIX[i].count, (int) i);
    }
    building_monument_finish_monuments();
    // this one has to be built by the city
    placed += place_somewhere(BUILDING_GRAND_TEMPLE_CERES, 0) || place_somewhere(BUILDING_NYMPHAEUM, 0);

    place_houses();
    set_rotation(0);
    building_construction_clear_type();
    game_undo_disable();
    open_trade_routes();
    map_tiles_update_all_aqueducts(0);
    map_routing_update_all();
    map_road_network_update();
    return placed;
}

/** Immigrants take their time, and on some maps the wolves eat most of them. These are the ones who come at night */
static void settle_newcomers(building *house)
{
    int room = house_population_get_capacity(house) - house->house_population;
    if (house->distance_from_entry <= 0 || house->has_plague || room <= 0) {
        return;
    }
    int num_people = 1 + room / 5;
    int was_empty = house->house_population == 0;
    house->house_population += num_people;
    house->house_population_room = room - num_people;
    city_population_add(num_people);
    if (was_empty) {
        building_house_change_to(house, BUILDING_HOUSE_SMALL_TENT);
    }
}

void testkit_sustain_city(void)
{
    city_data.sentiment.value = 90;
    city_data.health.value = 90;
    city_data.health.target_value = 90;
    if (city_finance_treasury() < 100000) {
        city_finance_treasury_add(500000);
    }
    for (int i = 1; i < building_count(); i++) {
        building *b = building_get(i);
        if (b->state != BUILDING_STATE_IN_USE) {
            continue;
        }
        b->fire_risk = 0;
        b->damage_risk = 0;
        if (b->type == BUILDING_GRANARY) {
            if (b->resources[RESOURCE_WHEAT] < 800) {
                b->resources[RESOURCE_WHEAT] = 800;
                b->resources[RESOURCE_VEGETABLES] = 800;
            }
        } else if (b->type == BUILDING_MARKET) {
            for (resource_type r = RESOURCE_MIN; r < RESOURCE_MAX; r++) {
                if (r == RESOURCE_WHEAT || r == RESOURCE_VEGETABLES || r == RESOURCE_POTTERY ||
                    r == RESOURCE_FURNITURE || r == RESOURCE_OIL) {
                    b->resources[r] = 600;
                }
            }
        } else if (b->type == BUILDING_BARRACKS) {
            b->resources[RESOURCE_WEAPONS] = 4;
        } else if (b->type == BUILDING_MESS_HALL) {
            b->resources[RESOURCE_WHEAT] = 600;
            b->resources[RESOURCE_VEGETABLES] = 600;
        } else if (b->house_size) {
            b->sentiment.house_happiness = 90;
            settle_newcomers(b);
            if (b->house_population) {
                b->resources[RESOURCE_WHEAT] = 200;
                b->resources[RESOURCE_POTTERY] = 20;
            }
        }
    }
}

static building *random_building(int (*accept)(const building *b))
{
    int first = next_random(0x7fff);
    for (int i = 0; i < building_count(); i++) {
        building *b = building_get((first + i) % building_count());
        if (b->id && b->state == BUILDING_STATE_IN_USE && accept(b)) {
            return b;
        }
    }
    return 0;
}

static int is_house(const building *b)
{
    return b->house_size && b->house_population;
}

static int is_workplace(const building *b)
{
    return building_get_laborers(b->type) > 0 && !b->prev_part_building_id && !b->next_part_building_id;
}

static void deploy_legions(void)
{
    map_point target = scenario_map_exit();
    for (int i = 1; i < formation_count(); i++) {
        formation *m = formation_get(i);
        if (!m->in_use || !m->is_legion || !m->num_figures) {
            continue;
        }
        map_tile tile;
        tile.x = calc_bound(target.x + 4 * (i % 3) - 4, 4, width() - 5);
        tile.y = calc_bound(target.y + 4 * (i / 3) - 4, 4, height() - 5);
        tile.grid_offset = map_grid_offset(tile.x, tile.y);
        formation_legion_move_to(m, &tile);
    }
}

void testkit_event(int event, uint32_t seed)
{
    int size, attack, enemy;
    random_state = seed;
    building *b;
    switch (event) {
        case TESTKIT_FIRE:
            for (int i = 0; i < 5; i++) {
                b = random_building(i & 1 ? is_house : is_workplace);
                if (b) {
                    building_destroy_by_fire(b);
                }
            }
            break;
        case TESTKIT_COLLAPSE:
            for (int i = 0; i < 3; i++) {
                b = random_building(is_workplace);
                if (b) {
                    building_destroy_by_collapse(b);
                }
            }
            break;
        case TESTKIT_INVASION:
            // one by one: the compiler chooses the order in which arguments are evaluated
            size = 60 + next_random(60);
            attack = next_random(FORMATION_ATTACK_RANDOM + 1);
            enemy = 1 + next_random(17);
            scenario_invasion_start_from_action(INVASION_TYPE_ENEMY_ARMY, size, 8, attack, enemy);
            break;
        case TESTKIT_UPRISING:
            scenario_invasion_start_from_action(INVASION_TYPE_LOCAL_UPRISING, 30, 8, FORMATION_ATTACK_BEST_BUILDINGS, 0);
            break;
        case TESTKIT_FESTIVAL:
            if (!city_festival_is_planned()) {
                city_festival_calculate_costs();
                city_festival_select_god(next_random(5));
                city_festival_select_size(1 + next_random(3));
                city_festival_schedule();
            }
            break;
        case TESTKIT_GAMES:
            if (!city_data.games.months_to_go) {
                city_games_schedule(1 + next_random(3));
            }
            break;
        case TESTKIT_PLAGUE:
            for (int i = 0; i < 3; i++) {
                b = random_building(is_house);
                if (b) {
                    building_destroy_by_plague(b);
                }
            }
            break;
        case TESTKIT_NATIVES:
            city_military_start_native_attack();
            break;
        case TESTKIT_LEGIONS_OUT:
            deploy_legions();
            break;
        case TESTKIT_LEGIONS_HOME:
            formation_legion_return_home_all();
            break;
        case TESTKIT_CAESAR:
            scenario_invasion_start_from_caesar(48);
            break;
        case TESTKIT_REPAIR:
            place_houses();
            game_undo_disable();
            break;
        case TESTKIT_UNREST:
            city_data.sentiment.value = 15;
            for (int i = 1; i < building_count(); i++) {
                b = building_get(i);
                if (b->state == BUILDING_STATE_IN_USE && b->house_size) {
                    b->sentiment.house_happiness = next_random(25);
                }
            }
            break;
        case TESTKIT_RICH:
            city_finance_treasury_add(50000);
            for (building *w = building_first_of_type(BUILDING_WAREHOUSE); w; w = w->next_of_type) {
                resource_type r = RESOURCE_MIN + next_random(RESOURCE_MAX - RESOURCE_MIN);
                for (int i = 0; i < 6; i++) {
                    building_warehouse_try_add_resource(w, r, 1, 0);
                }
            }
            break;
    }
}

void testkit_before_tick(uint32_t tick, int events)
{
    static const uint8_t SCRIPT[] = {
        TESTKIT_FESTIVAL, TESTKIT_FIRE, TESTKIT_RICH, TESTKIT_LEGIONS_OUT, TESTKIT_INVASION, TESTKIT_REPAIR,
        TESTKIT_LEGIONS_HOME, TESTKIT_GAMES, TESTKIT_NATIVES, TESTKIT_COLLAPSE, TESTKIT_RICH, TESTKIT_UPRISING,
        TESTKIT_LEGIONS_OUT, TESTKIT_UNREST, TESTKIT_PLAGUE, TESTKIT_REPAIR, TESTKIT_FESTIVAL, TESTKIT_LEGIONS_HOME,
        TESTKIT_CAESAR, TESTKIT_RICH
    };
    static const uint32_t EVERY = 1930; // not a multiple of the length of a day or a month
    if (tick % TESTKIT_TICKS_PER_DAY == 0) {
        testkit_sustain_city();
    }
    if (events && tick && tick % EVERY == 0) {
        testkit_event(SCRIPT[tick / EVERY % sizeof(SCRIPT)], tick);
    }
}

void testkit_get_stats(testkit_stats *stats)
{
    static uint8_t figure_types[FIGURE_TYPE_MAX];
    static uint8_t building_types[BUILDING_TYPE_MAX];
    memset(stats, 0, sizeof(testkit_stats));
    memset(figure_types, 0, sizeof(figure_types));
    memset(building_types, 0, sizeof(building_types));
    stats->population = city_population();
    for (int i = 1; i < building_count(); i++) {
        const building *b = building_get(i);
        if (b->state != BUILDING_STATE_IN_USE) {
            continue;
        }
        building_types[b->type] = 1;
        stats->buildings++;
        stats->houses += b->house_size > 0;
        stats->bridges += building_type_is_bridge(b->type);
        stats->docks += b->type == BUILDING_DOCK;
        stats->towers += b->type == BUILDING_TOWER;
        stats->gatehouses += b->type == BUILDING_GATEHOUSE;
        stats->ruins_on_fire += b->type == BUILDING_BURNING_RUIN;
        stats->monuments += building_monument_is_monument(b);
    }
    for (int i = 1; i < (int) figure_count(); i++) {
        const figure *f = figure_get(i);
        if (f->state != FIGURE_STATE_ALIVE) {
            continue;
        }
        figure_types[f->type] = 1;
        stats->figures++;
        stats->soldiers += figure_is_legion(f);
        stats->enemies += figure_is_enemy(f);
        stats->natives += f->type == FIGURE_INDIGENOUS_NATIVE;
        stats->animals += figure_is_herd(f);
        stats->ships += f->type == FIGURE_TRADE_SHIP || f->type == FIGURE_FISHING_BOAT;
        stats->traders += f->type == FIGURE_TRADE_CARAVAN;
    }
    stats->legions = formation_get_num_legions();
    for (int i = 0; i < FIGURE_TYPE_MAX; i++) {
        stats->figure_types += figure_types[i];
    }
    for (int i = 0; i < BUILDING_TYPE_MAX; i++) {
        stats->building_types += building_types[i];
    }
}

void testkit_print_stats(void)
{
    testkit_stats s;
    testkit_get_stats(&s);
    printf("population %d, buildings %d of %d types, houses %d, figures %d of %d types\n",
        s.population, s.buildings, s.building_types, s.houses, s.figures, s.figure_types);
    printf("legions %d, soldiers %d, enemies %d, natives %d, animals %d, towers %d, gatehouses %d\n",
        s.legions, s.soldiers, s.enemies, s.natives, s.animals, s.towers, s.gatehouses);
    printf("bridges %d, docks %d, ships %d, traders %d, monuments %d, burning %d\n",
        s.bridges, s.docks, s.ships, s.traders, s.monuments, s.ruins_on_fire);
}
