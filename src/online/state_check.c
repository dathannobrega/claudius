#include "state_check.h"

#include "building/building.h"
#include "building/monument.h"
#include "building/storage.h"
#include "building/type.h"
#include "city/data_private.h"
#include "core/direction.h"
#include "core/log.h"
#include "empire/city.h"
#include "empire/trade_route.h"
#include "figure/figure.h"
#include "figure/formation.h"
#include "figure/properties.h"
#include "figure/visited_buildings.h"
#include "game/resource.h"
#include "map/data.h"
#include "map/grid.h"
#include "map/point.h"
#include "scenario/data.h"

#include <stdlib.h>

#define NUM_DIRECTIONS (DIR_FIGURE_ATTACK + 1)
#define NUM_MISSILE_DIRECTIONS 16
#define MAX_BUILDING_TILES 7
#define MAX_SCENARIO_MAP_SIZE 160

/** @return Whether everybody reaches an end by following `next`, instead of going around forever */
static int chains_end(int count, int (*next)(int id))
{
    uint8_t *is_done = calloc(count, 1);
    int *path = malloc(count * sizeof(int));
    int ok = is_done && path;
    for (int i = 1; ok && i < count; i++) {
        int length = 0;
        for (int id = i; id > 0 && id < count && !is_done[id]; id = next(id)) {
            if (length == count) {
                ok = 0;
                break;
            }
            path[length++] = id;
        }
        while (length > 0) {
            is_done[path[--length]] = 1;
        }
    }
    free(path);
    free(is_done);
    return ok;
}

static int next_part(int id)
{
    return building_get(id)->next_part_building_id;
}

static int previous_part(int id)
{
    return building_get(id)->prev_part_building_id;
}

static int leader(int id)
{
    return figure_get(id)->leading_figure_id;
}

static int next_on_tile(int id)
{
    return figure_get(id)->next_figure_id_on_same_tile;
}

static int is_tile(int x, int y, int grid_offset)
{
    return x < GRID_SIZE && y < GRID_SIZE && map_grid_is_valid_offset(grid_offset);
}

static int check_points(const map_point *points, int count)
{
    for (int i = 0; i < count; i++) {
        // -1 when the map does not have it
        if (points[i].x < -1 || points[i].x >= GRID_SIZE || points[i].y < -1 || points[i].y >= GRID_SIZE) {
            return 0;
        }
    }
    return 1;
}

static int check_map(void)
{
    if (map_data.width <= 0 || map_data.width > MAX_SCENARIO_MAP_SIZE ||
        map_data.height <= 0 || map_data.height > MAX_SCENARIO_MAP_SIZE || map_data.start_offset < 0 ||
        map_data.border_size < 0) {
        return 0;
    }
    const map_tile *tiles[] = {
        &city_data.map.entry_point, &city_data.map.exit_point, &city_data.map.entry_flag, &city_data.map.exit_flag
    };
    for (int i = 0; i < 4; i++) {
        if (tiles[i]->x < 0 || tiles[i]->y < 0 || !is_tile(tiles[i]->x, tiles[i]->y, tiles[i]->grid_offset)) {
            return 0;
        }
    }
    if (!check_points(&scenario.entry_point, 1) || !check_points(&scenario.exit_point, 1) ||
        !check_points(&scenario.river_entry_point, 1) || !check_points(&scenario.river_exit_point, 1) ||
        !check_points(&scenario.earthquake_point, 1) || !check_points(scenario.herd_points, MAX_HERD_POINTS) ||
        !check_points(scenario.fishing_points, MAX_FISH_POINTS) ||
        !check_points(scenario.invasion_points, MAX_INVASION_POINTS)) {
        return 0;
    }
    int last_offset = map_data.start_offset + (map_data.height - 1) * GRID_SIZE + map_data.width - 1;
    return map_data.start_offset % GRID_SIZE + map_data.width <= GRID_SIZE && map_grid_is_valid_offset(last_offset);
}

static int check_building(const building *b)
{
    if (b->type < BUILDING_NONE || b->type >= BUILDING_TYPE_MAX || b->state > BUILDING_STATE_MOTHBALLED ||
        b->storage_id > building_storage_get_array_size()) {
        return 0;
    }
    if (b->state == BUILDING_STATE_UNUSED) {
        return 1;
    }
    if (building_is_house(b->type) && (b->subtype.house_level < 0 || b->subtype.house_level > HOUSE_MAX)) {
        return 0;
    }
    return is_tile(b->x, b->y, b->grid_offset) && b->road_access_x < GRID_SIZE && b->road_access_y < GRID_SIZE &&
        b->size <= MAX_BUILDING_TILES && b->house_size <= MAX_BUILDING_TILES && b->output_resource_id < RESOURCE_ALL;
}

static int check_figure(const figure *f)
{
    if (f->type >= FIGURE_TYPE_MAX || f->state > FIGURE_STATE_DEAD) {
        return 0;
    }
    if (!f->state) {
        return 1;
    }
    int is_missile = figure_properties_for_type(f->type)->category & FIGURE_CATEGORY_PROJECTILE;
    return is_tile(f->x, f->y, f->grid_offset) && f->direction >= 0 &&
        f->direction < (is_missile ? NUM_MISSILE_DIRECTIONS : NUM_DIRECTIONS) &&
        f->resource_id < RESOURCE_ALL && (!f->empire_city_id || f->empire_city_id < empire_city_get_array_size());
}

static int check_formation(const formation *m)
{
    if (!m->in_use) {
        return 1;
    }
    return m->layout >= 0 && m->layout < FORMATION_MAX && m->figure_type >= 0 && m->figure_type < FIGURE_TYPE_MAX &&
        m->num_figures >= 0 && m->x < GRID_SIZE && m->y < GRID_SIZE && m->x_home < GRID_SIZE &&
        m->y_home < GRID_SIZE;
}

static int fail(const char *what, int id)
{
    log_error("The state of the city is not valid:", what, id);
    return 0;
}

int state_check_city(void)
{
    if (!check_map()) {
        return fail("map", 0);
    }
    if (!building_monument_has_valid_stages()) {
        return fail("monuments", 0);
    }
    for (int i = 0; i < building_count(); i++) {
        if (!check_building(building_get(i))) {
            return fail("building", i);
        }
    }
    for (unsigned int i = 1; i < figure_count(); i++) {
        if (!check_figure(figure_get(i))) {
            return fail("figure", i);
        }
    }
    for (int i = 1; i < formation_count(); i++) {
        if (!check_formation(formation_get(i))) {
            return fail("formation", i);
        }
    }
    for (int i = 0; i < empire_city_get_array_size(); i++) {
        const empire_city *city = empire_city_get(i);
        if (city->in_use && !trade_route_is_valid(city->route_id)) {
            return fail("trade route of the city", i);
        }
    }
    if (!chains_end(building_count(), next_part) || !chains_end(building_count(), previous_part)) {
        return fail("parts of buildings", 0);
    }
    if (!chains_end((int) figure_count(), leader) || !chains_end((int) figure_count(), next_on_tile)) {
        return fail("figures that follow others", 0);
    }
    return chains_end(figure_visited_buildings_count(), figure_visited_buildings_previous) || fail("visited buildings", 0);
}
