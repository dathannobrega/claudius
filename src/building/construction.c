#include "construction.h"

#include "assets/assets.h"
#include "building/building.h"
#include "building/connectable.h"
#include "building/construction_building.h"
#include "building/construction_clear.h"
#include "building/construction_routed.h"
#include "building/construction_warning.h"
#include "building/count.h"
#include "building/image.h"
#include "building/monument.h"
#include "building/properties.h"
#include "building/rotation.h"
#include "building/variant.h"
#include "building/warehouse.h"
#include "city/buildings.h"
#include "city/finance.h"
#include "city/resource.h"
#include "city/view.h"
#include "city/warning.h"
#include "core/calc.h"
#include "core/config.h"
#include "core/image.h"
#include "figure/formation.h"
#include "game/undo.h"
#include "graphics/window.h"
#include "map/aqueduct.h"
#include "map/bridge.h"
#include "map/building.h"
#include "map/building_tiles.h"
#include "map/figure.h"
#include "map/grid.h"
#include "map/image.h"
#include "map/point.h"
#include "map/property.h"
#include "map/routing.h"
#include "map/routing_terrain.h"
#include "map/terrain.h"
#include "map/tiles.h"
#include "map/water.h"
#include "map/water_supply.h"
#include "online/city_command.h"
#include "online/city_preview.h"
#include "online/debt.h"
#include "online/rock_clearing.h"
#include "online/sim.h"
#include "online/sim_rules.h"
#include "scenario/allowed_building.h"
#include "scenario/map.h"

#include <string.h>

#define MAX_CYCLE_SIZE 10

struct reservoir_info {
    int cost;
    int place_reservoir_at_start;
    int place_reservoir_at_end;
};

struct cycle {
    unsigned int size;
    unsigned int rotations_to_next;
    building_type array[MAX_CYCLE_SIZE];
    auto_cycle_group group;
};

enum {
    PLACE_RESERVOIR_BLOCKED = -1,
    PLACE_RESERVOIR_NO = 0,
    PLACE_RESERVOIR_YES = 1,
    PLACE_RESERVOIR_EXISTS = 2
};

static struct {
    building_type type;
    int in_progress;
    map_tile start;
    map_tile end;
    int cost_preview;
    struct {
        int meadow;
        int rock;
        int tree;
        int water;
        int distant_water;
        int open_water;
    } required_terrain;
    int draw_as_constructing;
    int start_offset_x_view;
    int start_offset_y_view;
    int cycle_step;
} data;

/** What the player was about to build, kept apart while an online city is being simulated */
static struct {
    int in_simulation;
    char construction[sizeof(data)];
    int rotation;
    int variant;
    int road_orientation;
} suspended;

static const int FORT_X_OFFSET[4][4] = { {3,4,4,3},{-1,0,0,-1},{-4,-3,-3,4},{0,1,1,0} };
static const int FORT_Y_OFFSET[4][4] = { {-1,-1,0,0},{-4,-4,-3,-3},{0,0,1,1},{3,3,4,4} };

static const struct cycle building_cycles[] = {
    { 5, 1, { BUILDING_SMALL_TEMPLE_CERES, BUILDING_SMALL_TEMPLE_NEPTUNE, BUILDING_SMALL_TEMPLE_MERCURY,
      BUILDING_SMALL_TEMPLE_MARS,  BUILDING_SMALL_TEMPLE_VENUS }, AUTO_CYCLE_GROUP_TEMPLES },
    { 5, 1, {BUILDING_LARGE_TEMPLE_CERES, BUILDING_LARGE_TEMPLE_NEPTUNE, BUILDING_LARGE_TEMPLE_MERCURY,
      BUILDING_LARGE_TEMPLE_MARS,  BUILDING_LARGE_TEMPLE_VENUS}, AUTO_CYCLE_GROUP_TEMPLES },
    { 5, 2, { BUILDING_SHRINE_CERES, BUILDING_SHRINE_NEPTUNE, BUILDING_SHRINE_MERCURY,
      BUILDING_SHRINE_MARS,  BUILDING_SHRINE_VENUS }, AUTO_CYCLE_GROUP_TEMPLES },
    { 9, 2, {BUILDING_GARDEN_PATH, BUILDING_DATE_PATH, BUILDING_ELM_PATH,  BUILDING_FIG_PATH,  BUILDING_FIR_PATH,
      BUILDING_OAK_PATH,  BUILDING_PALM_PATH, BUILDING_PINE_PATH, BUILDING_PLUM_PATH}, AUTO_CYCLE_GROUP_GARDENS },
    { 9, 1, {BUILDING_DATE_TREE, BUILDING_ELM_TREE,  BUILDING_FIG_TREE,  BUILDING_FIR_TREE,
      BUILDING_OAK_TREE,  BUILDING_PALM_TREE, BUILDING_PINE_TREE, BUILDING_PLUM_TREE, BUILDING_WILLOW_TREE }, AUTO_CYCLE_GROUP_GARDENS },
    { 2, 1, {BUILDING_GARDENS, BUILDING_OVERGROWN_GARDENS }, AUTO_CYCLE_GROUP_GARDENS },
};

#define BUILDING_CYCLES (sizeof(building_cycles) / sizeof(struct cycle))

void building_construction_reset_cycle_steps(void)
{
    data.cycle_step = 0;
}

static unsigned int count_enabled_buildings_for_cycling(unsigned int cycle_index)
{
    unsigned int count = 0;
    for (int i = 0; i < (int) building_cycles[cycle_index].size; i++) {
        if (scenario_allowed_building(building_cycles[cycle_index].array[i])) {
            count++;
        }
    }
    return count;
}

int building_construction_type_can_cycle(building_type type)
{
    for (unsigned int i = 0; i < BUILDING_CYCLES; i++) {
        unsigned int size = building_cycles[i].size;
        for (unsigned int j = 0; j < size; j++) {
            if (building_cycles[i].array[j] == type && count_enabled_buildings_for_cycling(i) > 1) {
                return 1;
            }
        }
    }
    return 0;
}

int building_construction_type_num_cycles(building_type type)
{
    for (int i = 0; i < BUILDING_CYCLES; i++) {
        int size = building_cycles[i].size;
        for (int j = 0; j < size; j++) {
            if (building_cycles[i].array[j] == type) {
                return count_enabled_buildings_for_cycling(i) * building_cycles[i].rotations_to_next;
            }
        }
    }
    return 1;
}

int building_construction_type_cycle_steps(building_type type)
{
    for (int i = 0; i < BUILDING_CYCLES; i++) {
        int size = building_cycles[i].size;
        for (int j = 0; j < size; j++) {
            if (building_cycles[i].array[j] == type) {
                return building_cycles[i].rotations_to_next;
            }
        }
    }
    return 1;
}

int building_construction_type_cycled_steps(building_type type)
{
    for (int i = 0; i < BUILDING_CYCLES; i++) {
        int size = building_cycles[i].size;
        for (int j = 0; j < size; j++) {
            if (building_cycles[i].array[j] == type) {
                return building_cycles[i].rotations_to_next * j;
            }
        }
    }
    return 0;
}

int building_construction_cycle_forward(void)
{
    if (data.type == BUILDING_NONE) {
        return 0;
    }

    for (int i = 0; i < BUILDING_CYCLES; i++) {
        int size = building_cycles[i].size;
        for (int j = 0; j < size; j++) {
            if (building_cycles[i].array[j] == building_construction_type()) {
                data.cycle_step += 1;
                if (data.cycle_step < (int) building_cycles[i].rotations_to_next) {
                    return 0;
                }
                data.cycle_step = 0;
                int new_type;
                do {
                    if (j + 1 >= size) { // If last element of the list, the next one is the first one
                        j = 0;
                    } else { // Otherwise pick the first one
                        j++;
                    }
                    new_type = building_cycles[i].array[j];
                    if (scenario_allowed_building(new_type)) {
                        break;
                    }
                } while (data.type != new_type);
                data.type = new_type;

                return 1;
            }
        }
    }
    return 0;
}

int building_construction_cycle_back(void)
{
    if (data.type == BUILDING_NONE) {
        return 0;
    }

    for (int i = 0; i < BUILDING_CYCLES; i++) {
        int size = building_cycles[i].size;
        for (int j = 0; j < size; j++) {
            if (building_cycles[i].array[j] == building_construction_type()) {
                data.cycle_step -= 1;
                if (data.cycle_step >= 0) {
                    return 0;
                }
                data.cycle_step = building_cycles[i].rotations_to_next - 1;
                int new_type;
                do {
                    if (j - 1 < 0) { // If first element of the list, pick the last element
                        j = size - 1;
                    } else { // Otherwise pick the previous element
                        j--;
                    }
                    new_type = building_cycles[i].array[j];
                    if (scenario_allowed_building(new_type)) {
                        break;
                    }
                } while (data.type != new_type);
                data.type = new_type;

                return 1;
            }
        }
    }
    return 0;
}

int building_construction_cycles_with(building_type type, building_type other_type)
{
    for (unsigned int i = 0; i < BUILDING_CYCLES; i++) {
        int has_type = 0;
        int has_other_type = 0;
        for (unsigned int j = 0; j < building_cycles[i].size; j++) {
            has_type |= building_cycles[i].array[j] == type;
            has_other_type |= building_cycles[i].array[j] == other_type;
        }
        if (has_type && has_other_type) {
            return 1;
        }
    }
    return 0;
}

static config_key auto_cycle_config_key(auto_cycle_group group)
{
    return group == AUTO_CYCLE_GROUP_TEMPLES ? CONFIG_UI_AUTO_CYCLE_TEMPLES : CONFIG_UI_AUTO_CYCLE_GARDENS;
}

static auto_cycle_group auto_cycle_group_for_type(building_type type)
{
    for (unsigned int i = 0; i < BUILDING_CYCLES; i++) {
        for (unsigned int j = 0; j < building_cycles[i].size; j++) {
            if (building_cycles[i].array[j] == type) {
                return building_cycles[i].group;
            }
        }
    }
    return AUTO_CYCLE_GROUP_TEMPLES;
}

int building_construction_is_auto_cycling(auto_cycle_group group)
{
    return config_get(auto_cycle_config_key(group)) != 0;
}

void building_construction_toggle_auto_cycle(auto_cycle_group group)
{
    config_set(auto_cycle_config_key(group), !building_construction_is_auto_cycling(group));
}

static void mark_construction(int x, int y, int size, int terrain, int absolute_xy)
{
    int is_military = building_is_military(data.type);
    if (map_building_tiles_mark_construction(x, y, size, terrain, absolute_xy, is_military)) {
        data.draw_as_constructing = 1;
    }
}

static int place_houses(int measure_only, int x_start, int y_start, int x_end, int y_end)
{
    int x_min, x_max, y_min, y_max;
    map_grid_start_end_to_area(x_start, y_start, x_end, y_end, &x_min, &y_min, &x_max, &y_max);

    int needs_road_warning = 0;
    int items_placed = 0;
    int blocking_mask = TERRAIN_NOT_CLEAR;
    if (config_get(CONFIG_GP_CH_AUTO_CLEAR_TREES)) {
        blocking_mask &= ~(TERRAIN_TREE | TERRAIN_SHRUB);
    }
    game_undo_restore_building_state();
    for (int y = y_min; y <= y_max; y++) {
        for (int x = x_min; x <= x_max; x++) {
            int grid_offset = map_grid_offset(x, y);
            if (map_terrain_is(grid_offset, blocking_mask)) {
                continue;
            }
            building_construction_auto_clear_vegetation_at(grid_offset, measure_only);
            if (measure_only) {
                map_property_mark_constructing(grid_offset);
                items_placed++;
            } else {
                building *b = building_create(BUILDING_HOUSE_VACANT_LOT, x, y);
                game_undo_add_building(b);
                if (b->id > 0) {
                    items_placed++;
                    map_building_tiles_add(b->id, x, y, 1,
                        image_group(GROUP_BUILDING_HOUSE_VACANT_LOT), TERRAIN_BUILDING);
                    if (!map_terrain_exists_tile_in_radius_with_type(x, y, 1, 2, TERRAIN_ROAD)) {
                        needs_road_warning = 1;
                    }
                }
            }
        }
    }
    if (!measure_only) {
        building_construction_warning_check_food_stocks(BUILDING_HOUSE_VACANT_LOT);
        if (needs_road_warning) {
            city_warning_show(WARNING_HOUSE_TOO_FAR_FROM_ROAD, NEW_WARNING_SLOT);
        }
        map_routing_update_land();
        window_invalidate();
    }
    return items_placed;
}

static int place_plaza(int x_start, int y_start, int x_end, int y_end)
{
    int x_min, y_min, x_max, y_max;
    map_grid_start_end_to_area(x_start, y_start, x_end, y_end, &x_min, &y_min, &x_max, &y_max);
    game_undo_restore_map(1);

    int items_placed = 0;
    for (int y = y_min; y <= y_max; y++) {
        for (int x = x_min; x <= x_max; x++) {
            int grid_offset = map_grid_offset(x, y);
            if (map_terrain_is(grid_offset, TERRAIN_ROAD) &&
                !map_terrain_is(grid_offset, TERRAIN_WATER | TERRAIN_BUILDING | TERRAIN_AQUEDUCT)) {
                if (!map_property_is_plaza_earthquake_or_overgrown_garden(grid_offset)) {
                    items_placed++;
                }
                map_image_set(grid_offset, 0);
                map_property_mark_plaza_earthquake_or_overgrown_garden(grid_offset);
                map_property_set_multi_tile_size(grid_offset, 1);
                map_property_mark_draw_tile(grid_offset);
            }
        }
    }
    map_tiles_update_all_plazas();
    return items_placed;
}

static int place_garden(int x_start, int y_start, int x_end, int y_end, int is_overgrown_garden, int measure_only)
{
    game_undo_restore_map(1);

    int x_min, y_min, x_max, y_max;
    map_grid_start_end_to_area(x_start, y_start, x_end, y_end, &x_min, &y_min, &x_max, &y_max);

    int blocking_mask = TERRAIN_NOT_CLEAR;
    if (config_get(CONFIG_GP_CH_AUTO_CLEAR_TREES)) {
        blocking_mask &= ~(TERRAIN_TREE | TERRAIN_SHRUB);
    }

    int items_placed = 0;
    for (int y = y_min; y <= y_max; y++) {
        for (int x = x_min; x <= x_max; x++) {
            int grid_offset = map_grid_offset(x, y);
            if (!map_terrain_is(grid_offset, blocking_mask)) {
                building_construction_auto_clear_vegetation_at(grid_offset, measure_only);
                items_placed++;
                map_terrain_add(grid_offset, TERRAIN_GARDEN);
                if (is_overgrown_garden) {
                    map_property_mark_plaza_earthquake_or_overgrown_garden(grid_offset);
                }
            }
        }
    }
    map_tiles_update_all_gardens();
    return items_placed;
}

static int place_wall(int x_start, int y_start, int x_end, int y_end, int measure_only, int construction_mode)
{
    if (construction_mode) {
        game_undo_restore_map(0); // map_tiles_set_wall places wall terrain, even during preview.
        //the restoration is done to go back to the terrain state before measuring.
        //It's not needed if not using regular construction mode, e.g. repairs
    }
    int x_min, y_min, x_max, y_max;
    map_grid_start_end_to_area(x_start, y_start, x_end, y_end, &x_min, &y_min, &x_max, &y_max);

    int blocking_mask = TERRAIN_NOT_CLEAR;
    if (config_get(CONFIG_GP_CH_AUTO_CLEAR_TREES)) {
        blocking_mask &= ~(TERRAIN_TREE | TERRAIN_SHRUB);
    }

    int items_placed = 0;
    for (int y = y_min; y <= y_max; y++) {
        for (int x = x_min; x <= x_max; x++) {
            int grid_offset = map_grid_offset(x, y);
            if (!map_terrain_is(grid_offset, blocking_mask) && !map_property_is_outskirts(grid_offset)) {
                items_placed++;
                building_construction_auto_clear_vegetation_at(grid_offset, measure_only);
                map_tiles_set_wall(x, y);
                if (!measure_only) {
                    building *wall = building_create(BUILDING_WALL, x, y);
                    map_building_set(grid_offset, wall->id);
                    map_terrain_add(grid_offset, TERRAIN_BUILDING);
                    map_terrain_add(grid_offset, TERRAIN_WALL);
                    map_property_clear_multi_tile_xy(grid_offset);
                    game_undo_add_building(wall);
                    wall->subtype.instances++;
                }
            }
        }
    }
    map_routing_update_land();
    map_routing_update_walls();
    map_tiles_update_all_walls();
    return items_placed;
}

int building_construction_place_wall(int grid_offset)
{
    int x = map_grid_offset_to_x(grid_offset);
    int y = map_grid_offset_to_y(grid_offset);
    if (map_has_figure_at(grid_offset)) {
        return 0;
    }
    return place_wall(x, y, x, y, 0, 0);
}

static int plot_draggable_building(int x_start, int y_start, int x_end, int y_end, int allow_roads)
{
    int x_min, y_min, x_max, y_max;
    map_grid_start_end_to_area(x_start, y_start, x_end, y_end, &x_min, &y_min, &x_max, &y_max);
    map_image_restore();
    map_image_backup();

    int terrain = TERRAIN_NOT_CLEAR;
    if (allow_roads) {
        terrain = TERRAIN_NOT_CLEAR_EXCEPT_ROAD;
    }
    if (config_get(CONFIG_GP_CH_AUTO_CLEAR_TREES)) {
        terrain &= ~(TERRAIN_TREE | TERRAIN_SHRUB);
    }

    int items_placed = 0;
    for (int y = y_min; y <= y_max; y++) {
        for (int x = x_min; x <= x_max; x++) {
            int grid_offset = map_grid_offset(x, y);
            if (!map_terrain_is(grid_offset, terrain) && !(map_property_is_outskirts(grid_offset) && building_is_military(data.type))) {
                building_construction_auto_clear_vegetation_at(grid_offset, 1);
                map_property_mark_constructing(grid_offset);
                items_placed++;
                continue;
            }
        }
    }
    return items_placed;
}

static int place_draggable_building(int x_start, int y_start, int x_end, int y_end, building_type type, int rotation)
{
    int x_min, y_min, x_max, y_max;
    map_grid_start_end_to_area(x_start, y_start, x_end, y_end, &x_min, &y_min, &x_max, &y_max);
    map_image_restore();

    int auto_clear = config_get(CONFIG_GP_CH_AUTO_CLEAR_TREES);
    int blocking_mask = auto_clear
        ? (TERRAIN_NOT_CLEAR & ~(TERRAIN_TREE | TERRAIN_SHRUB))
        : TERRAIN_NOT_CLEAR;
    int blocking_mask_except_road = auto_clear
        ? (TERRAIN_NOT_CLEAR_EXCEPT_ROAD & ~(TERRAIN_TREE | TERRAIN_SHRUB))
        : TERRAIN_NOT_CLEAR_EXCEPT_ROAD;

    int items_placed = 0;
    int gates_placed = 0;
    int gate_type = building_connectable_gate_type(type);

    for (int y = y_min; y <= y_max; y++) {
        for (int x = x_min; x <= x_max; x++) {
            int grid_offset = map_grid_offset(x, y);
            if (!map_terrain_is(grid_offset, blocking_mask) &&
                !(map_property_is_outskirts(grid_offset) && building_is_military(data.type))) {
                building_construction_auto_clear_vegetation_at(grid_offset, 0);
                items_placed++;
                building *b = building_create(type, x, y);
                if (building_variant_has_variants(type)) {
                    b->variant = building_rotation_get_rotation_with_limit(building_variant_get_number_of_variants(b->type));
                } else {
                    b->subtype.orientation = rotation;
                }
                game_undo_add_building(b);
                map_building_tiles_add(b->id, b->x, b->y, b->size, building_image_get(b), TERRAIN_BUILDING);
            } else if (!map_terrain_is(grid_offset, blocking_mask_except_road) &&
                !(map_property_is_outskirts(grid_offset) && building_is_military(data.type))) {
                if (gate_type) {
                    building_construction_auto_clear_vegetation_at(grid_offset, 0);
                    items_placed++;
                    gates_placed++;
                    building *b = building_create(gate_type, x, y);
                    if (building_variant_has_variants(gate_type)) {
                        b->variant = building_rotation_get_rotation_with_limit(building_variant_get_number_of_variants(b->type));
                    } else {
                        b->subtype.orientation = rotation;
                    }
                    game_undo_add_building(b);
                    map_building_tiles_add(b->id, b->x, b->y, b->size, building_image_get(b), TERRAIN_BUILDING);
                    map_terrain_add(grid_offset, TERRAIN_ROAD);
                }
            }
        }
    }

    if (building_is_connectable(type)) {
        map_property_clear_constructing_and_deleted();
        building_connectable_update_connections();
        if (gates_placed) {
            map_tiles_update_all_roads();
            map_tiles_update_all_plazas();
        }
    }

    map_routing_update_land();
    return items_placed;
}

static int place_reservoir_and_aqueducts(int measure_only, int x_start, int y_start,
    int x_end, int y_end, struct reservoir_info *info)
{
    info->cost = 0;
    info->place_reservoir_at_start = PLACE_RESERVOIR_NO;
    info->place_reservoir_at_end = PLACE_RESERVOIR_NO;

    game_undo_restore_map(0);

    // For the placement check below, allow vegetation in the 3x3 reservoir
    // footprints — we'll auto-clear them only after the whole reservoir+aqueduct
    // operation succeeds, so a failed attempt doesn't burn the trees.
    int reservoir_check_mask = TERRAIN_NOT_CLEAR;
    if (config_get(CONFIG_GP_CH_AUTO_CLEAR_TREES)) {
        reservoir_check_mask &= ~TERRAIN_TREE & ~TERRAIN_SHRUB;
    }

    int distance = calc_maximum_distance(x_start, y_start, x_end, y_end);
    if (measure_only && !data.in_progress) {
        distance = 0;
    }
    if (distance > 0) {
        if (map_building_is_reservoir(x_start - 1, y_start - 1)) {
            info->place_reservoir_at_start = PLACE_RESERVOIR_EXISTS;
        } else if (map_tiles_are_clear_with_terrain_exception(x_start - 1, y_start - 1, 3,
            reservoir_check_mask, TERRAIN_AQUEDUCT, 1)) {
            info->place_reservoir_at_start = PLACE_RESERVOIR_YES;
        } else {
            info->place_reservoir_at_start = PLACE_RESERVOIR_BLOCKED;
        }
    }
    if (map_building_is_reservoir(x_end - 1, y_end - 1)) {
        info->place_reservoir_at_end = PLACE_RESERVOIR_EXISTS;
    } else if (map_tiles_are_clear_with_terrain_exception(x_end - 1, y_end - 1, 3,
        reservoir_check_mask, TERRAIN_AQUEDUCT, 1)) {
        info->place_reservoir_at_end = PLACE_RESERVOIR_YES;
    } else {
        info->place_reservoir_at_end = PLACE_RESERVOIR_BLOCKED;
    }
    if (info->place_reservoir_at_start == PLACE_RESERVOIR_BLOCKED
        || info->place_reservoir_at_end == PLACE_RESERVOIR_BLOCKED) {
        return 0;
    }
    if (info->place_reservoir_at_start == PLACE_RESERVOIR_YES
        && info->place_reservoir_at_end == PLACE_RESERVOIR_YES && distance < 3) {
        return 0;
    }
    if (!distance) {
        if (info->place_reservoir_at_end == PLACE_RESERVOIR_YES) {
            info->cost = model_get_building(BUILDING_RESERVOIR)->cost;
        }
        return 1;
    }
    if (!map_routing_calculate_distances_for_building(ROUTED_BUILDING_AQUEDUCT, x_start, y_start)) {
        return 0;
    }
    int terrain_mask = TERRAIN_NOT_CLEAR & ~TERRAIN_AQUEDUCT & ~TERRAIN_BUILDING;
    if (info->place_reservoir_at_start != PLACE_RESERVOIR_NO) {
        map_routing_block(x_start - 1, y_start - 1, 3);
        mark_construction(x_start - 1, y_start - 1, 3, terrain_mask, 1);
    }
    if (info->place_reservoir_at_end != PLACE_RESERVOIR_NO) {
        map_routing_block(x_end - 1, y_end - 1, 3);
        mark_construction(x_end - 1, y_end - 1, 3, terrain_mask, 1);
    }
    const int aqueduct_offsets_x[] = { 0, 2, 0, -2 };
    const int aqueduct_offsets_y[] = { -2, 0, 2, 0 };
    int min_dist = 10000;
    int min_dir_start = 0, min_dir_end = 0;
    for (int dir_start = 0; dir_start < 4; dir_start++) {
        int dx_start = aqueduct_offsets_x[dir_start];
        int dy_start = aqueduct_offsets_y[dir_start];
        for (int dir_end = 0; dir_end < 4; dir_end++) {
            int dx_end = aqueduct_offsets_x[dir_end];
            int dy_end = aqueduct_offsets_y[dir_end];
            int dist;
            if (building_construction_place_aqueduct_for_reservoir(1, 0,
                x_start + dx_start, y_start + dy_start, x_end + dx_end, y_end + dy_end, &dist)) {
                if (dist && dist < min_dist) {
                    min_dist = dist;
                    min_dir_start = dir_start;
                    min_dir_end = dir_end;
                }
            }
        }
    }
    if (min_dist == 10000) {
        return 0;
    }
    int x_aq_start = aqueduct_offsets_x[min_dir_start];
    int y_aq_start = aqueduct_offsets_y[min_dir_start];
    int x_aq_end = aqueduct_offsets_x[min_dir_end];
    int y_aq_end = aqueduct_offsets_y[min_dir_end];
    int aq_items;
    building_construction_place_aqueduct_for_reservoir(measure_only, 1, x_start + x_aq_start, y_start + y_aq_start,
        x_end + x_aq_end, y_end + y_aq_end, &aq_items);
    if (info->place_reservoir_at_start == PLACE_RESERVOIR_YES) {
        info->cost += model_get_building(BUILDING_RESERVOIR)->cost;
    }
    if (info->place_reservoir_at_end == PLACE_RESERVOIR_YES) {
        info->cost += model_get_building(BUILDING_RESERVOIR)->cost;
    }
    if (aq_items) {
        info->cost += aq_items * model_get_building(BUILDING_AQUEDUCT)->cost;
    }
    return 1;
}

void building_construction_set_cost(int cost)
{
    data.cost_preview = cost;
}

int building_construction_can_rotate(void)
{
    return building_rotation_type_has_rotations(data.type);
}

static void set_type(building_type type)
{
    data.type = type;
    data.in_progress = 0;
    data.start.x = 0;
    data.start.y = 0;
    data.end.x = 0;
    data.end.y = 0;
    data.cost_preview = 0;

    if (type != BUILDING_NONE) {
        data.required_terrain.water = 0;
        data.required_terrain.tree = 0;
        data.required_terrain.rock = 0;
        data.required_terrain.meadow = 0;
        data.required_terrain.distant_water = 0;
        data.start.grid_offset = 0;
        data.required_terrain.open_water = 0;

        switch (type) {
            case BUILDING_WHEAT_FARM:
            case BUILDING_VEGETABLE_FARM:
            case BUILDING_FRUIT_FARM:
            case BUILDING_OLIVE_FARM:
            case BUILDING_VINES_FARM:
            case BUILDING_PIG_FARM:
                data.required_terrain.meadow = 1;
                break;
            case BUILDING_MARBLE_QUARRY:
            case BUILDING_IRON_MINE:
            case BUILDING_GOLD_MINE:
            case BUILDING_STONE_QUARRY:
                data.required_terrain.rock = 1;
                break;
            case BUILDING_TIMBER_YARD:
                data.required_terrain.tree = 1;
                break;
            case BUILDING_CLAY_PIT:
                data.required_terrain.water = 1;
                break;
            case BUILDING_LIGHTHOUSE:
                data.required_terrain.open_water = 1;
                break;
            case BUILDING_SAND_PIT:
                data.required_terrain.distant_water = 1;
                break;
            default:
                break;
        }
    }
}

void building_construction_set_type(building_type type, int setup_rotation)
{
    if (type != data.type) {
        building_rotation_remove_rotation();
    }
    set_type(type);
    if (building_construction_can_rotate()) {
        building_rotation_setup_rotation(setup_rotation);
    }
}

void building_construction_enter_simulation(void)
{
    if (suspended.in_simulation) {
        return;
    }
    memcpy(suspended.construction, &data, sizeof(data));
    building_rotation_get_state(&suspended.rotation, &suspended.variant, &suspended.road_orientation);
    suspended.in_simulation = 1;
    memset(&data, 0, sizeof(data));
    building_rotation_set_state(0, 0, 1);
}

void building_construction_leave_simulation(void)
{
    if (!suspended.in_simulation) {
        return;
    }
    suspended.in_simulation = 0;
    memcpy(&data, suspended.construction, sizeof(data));
    building_rotation_set_state(suspended.rotation, suspended.variant, suspended.road_orientation);
}

void building_construction_prepare(building_type type, int rotation, int variant, int road_orientation)
{
    set_type(type);
    building_rotation_set_state(rotation, variant, road_orientation);
    if (type == BUILDING_HIPPODROME) {
        building_rotation_force_two_orientations();
    }
}

int building_construction_measure(int x_start, int y_start, int x_end, int y_end)
{
    data.start.x = x_start;
    data.start.y = y_start;
    data.start.grid_offset = map_grid_offset(x_start, y_start);
    data.in_progress = 1;
    if (building_type_is_bridge(data.type)) {
        map_bridge_find(x_end, y_end);
    }
    building_construction_update(x_end, y_end, map_grid_offset(x_end, y_end));
    data.in_progress = 0;
    int cost = data.cost_preview;
    data.cost_preview = 0;
    return cost;
}

void building_construction_clear_type(void)
{
    data.cost_preview = 0;
    data.type = BUILDING_NONE;
    data.in_progress = 0;
    building_rotation_remove_rotation();
}

building_type building_construction_type(void)
{
    return data.type;
}

int building_construction_cost(void)
{
    return data.cost_preview;
}

int building_construction_size(int *x, int *y)
{
    if (!config_get(CONFIG_UI_SHOW_CONSTRUCTION_SIZE) ||
        !building_construction_is_updatable() || !data.in_progress ||
        ((data.type != BUILDING_CLEAR_LAND && data.type != BUILDING_REPAIR_LAND) && !data.cost_preview)) {
        return 0;
    }
    int size_x = data.end.x - data.start.x;
    int size_y = data.end.y - data.start.y;
    if (size_x < 0) {
        size_x = -size_x;
    }
    if (size_y < 0) {
        size_y = -size_y;
    }
    size_x++;
    size_y++;
    *x = size_x;
    *y = size_y;
    return 1;
}

int building_construction_in_progress(void)
{
    return data.in_progress;
}

void building_construction_start(int x, int y, int grid_offset)
{
    if (data.type == BUILDING_HIGHWAY) {
        building_construction_offset_start_from_orientation(&x, &y, 2);
        grid_offset = map_grid_offset(x, y);
    }
    data.start.grid_offset = grid_offset;
    data.start.x = data.end.x = x;
    data.start.y = data.end.y = y;

    if (sim_is_online()) {
        // nothing to undo, and the map is copied again for every preview: it changes while the player drags the mouse
        city_preview_restart();
        game_undo_backup_map();
    }
    if (sim_is_online() || game_undo_start_build(data.type)) {
        data.in_progress = 1;
        int can_start = 1;
        switch (data.type) {
            case BUILDING_ROAD:
                can_start = map_routing_calculate_distances_for_building(
                    ROUTED_BUILDING_ROAD, data.start.x, data.start.y);
                break;
            case BUILDING_AQUEDUCT:
                can_start = map_routing_calculate_distances_for_building(
                    ROUTED_BUILDING_AQUEDUCT, data.start.x, data.start.y);
                break;
            case BUILDING_DRAGGABLE_RESERVOIR:
                can_start = map_routing_calculate_distances_for_building(
                    ROUTED_BUILDING_DRAGGABLE_RESERVOIR, data.start.x, data.start.y);
                break;
            case BUILDING_WALL:
                can_start = map_routing_calculate_distances_for_building(
                    ROUTED_BUILDING_WALL, data.start.x, data.start.y);
                break;
            case BUILDING_HIGHWAY:
                can_start = map_routing_calculate_distances_for_building(
                    ROUTED_BUILDING_HIGHWAY, data.start.x, data.start.y);
            default:
                break;
        }
        if (!can_start) {
            building_construction_cancel();
        }
    }
}

int building_construction_is_updatable(void)
{
    switch (data.type) {
        case BUILDING_CLEAR_LAND:
        case BUILDING_REPAIR_LAND:
        case BUILDING_ROAD:
        case BUILDING_AQUEDUCT:
        case BUILDING_DRAGGABLE_RESERVOIR:
        case BUILDING_PINE_TREE:
        case BUILDING_FIR_TREE:
        case BUILDING_OAK_TREE:
        case BUILDING_ELM_TREE:
        case BUILDING_FIG_TREE:
        case BUILDING_PLUM_TREE:
        case BUILDING_PALM_TREE:
        case BUILDING_DATE_TREE:
        case BUILDING_WILLOW_TREE:
        case BUILDING_PINE_PATH:
        case BUILDING_FIR_PATH:
        case BUILDING_OAK_PATH:
        case BUILDING_ELM_PATH:
        case BUILDING_FIG_PATH:
        case BUILDING_PLUM_PATH:
        case BUILDING_PALM_PATH:
        case BUILDING_DATE_PATH:
        case BUILDING_HEDGE_DARK:
        case BUILDING_HEDGE_LIGHT:
        case BUILDING_COLONNADE:
        case BUILDING_GARDEN_PATH:
        case BUILDING_LOOPED_GARDEN_WALL:
        case BUILDING_ROOFED_GARDEN_WALL:
        case BUILDING_PANELLED_GARDEN_WALL:
        case BUILDING_DECORATIVE_COLUMN:
        case BUILDING_WALL:
        case BUILDING_PLAZA:
        case BUILDING_GARDENS:
        case BUILDING_OVERGROWN_GARDENS:
        case BUILDING_HOUSE_VACANT_LOT:
        case BUILDING_PALISADE:
        case BUILDING_HIGHWAY:
            return 1;
        default:
            return 0;
    }
}

void building_construction_cancel(void)
{
    if (sim_is_online()) {
        city_preview_discard();
    } else {
        map_property_clear_constructing_and_deleted();
    }
    if (data.in_progress && building_construction_is_updatable()) {
        if (!sim_is_online()) {
            game_undo_restore_building_state();
            game_undo_restore_map(1);
        }
        data.in_progress = 0;
        data.cost_preview = 0;
    } else {
        building_construction_clear_type();
    }
    building_rotation_reset_rotation();
}

static int should_mark_for_construction(building_type type)
{
    if (type == BUILDING_SENATE && city_buildings_has_senate()) {
        return 0;
    } else if (type == BUILDING_CITY_MINT && (city_buildings_has_city_mint() || !city_buildings_has_senate())) {
        return 0;
    } else if (type == BUILDING_HIGHWAY_STATION && (city_buildings_has_highway_station() || !city_buildings_has_workcamp())) {
        return 0;
    } else if (type == BUILDING_BARRACKS && city_buildings_has_barracks() &&
        !config_get(CONFIG_GP_CH_MULTIPLE_BARRACKS)) {
        return 0;
    } else if (type == BUILDING_MESS_HALL && city_buildings_has_mess_hall()) {
        return 0;
    } else if (building_monument_get_id(type)) {
        return 0;
    } else if (building_monument_is_grand_temple(type) &&
        building_monument_count_grand_temples() >= config_get(CONFIG_GP_CH_MAX_GRAND_TEMPLES)) {
        return 0;
    } else if (type == BUILDING_AQUEDUCT) {
        return 0;
    }
    return 1;
}

// Most cases overlap with building_construction_is_updatable(), so delegate to
// it and only list the extras that have an explicit branch but aren't
// "updatable": bridges and statues.
static int auto_clear_handled_by_explicit_branch(building_type type)
{
    if (building_construction_is_updatable()) {
        return 1;
    }
    if (type == BUILDING_LOW_BRIDGE || type == BUILDING_SHIP_BRIDGE) {
        return 1;
    }
    if (type >= BUILDING_GODDESS_STATUE && type <= BUILDING_SENATOR_STATUE) {
        return 1;
    }
    return 0;
}

void building_construction_update(int x, int y, int grid_offset)
{
    building_type type = building_construction_type();
    if (grid_offset) {
        if (type == BUILDING_HIGHWAY) {
            building_construction_offset_start_from_orientation(&x, &y, 2);
            grid_offset = map_grid_offset(x, y);
        }
        data.end.x = x;
        data.end.y = y;
        data.end.grid_offset = grid_offset;
    } else {
        x = data.end.x;
        y = data.end.y;
        grid_offset = data.end.grid_offset;
    }
    if (sim_is_online()) {
        city_preview_restart();
        game_undo_backup_map();
    }
    if (!type || (city_finance_out_of_money() && !debt_allows_building(type))) {
        data.cost_preview = 0;
        return;
    }

    map_property_clear_constructing_and_deleted();
    building_construction_dry_run_vegetation_reset();
    int current_cost = model_get_building(type)->cost;

    if (type == BUILDING_TOWER) {
        for (int xx = x; xx <= x + 1; xx++) {
            for (int yy = y; yy <= y + 1; yy++) {
                if (!map_terrain_is(map_grid_offset(xx, yy), TERRAIN_WALL)) {
                    current_cost += model_get_building(BUILDING_WALL)->cost;
                }
            }
        }
    }

    int repaired_buildings = 0;
    if (type == BUILDING_CLEAR_LAND) {
        int items_placed = building_construction_clear_select(data.start.x, data.start.y, x, y);
        if (items_placed >= 0) {
            current_cost *= items_placed;
        }
        current_cost += rock_clearing_count(data.start.x, data.start.y, x, y) * sim_rules_rock_clearing_cost();
    } else if (type == BUILDING_REPAIR_LAND) {
        int cost = building_construction_repair_land(1, data.start.x, data.start.y, x, y, &repaired_buildings);
        if (cost >= 0) {
            current_cost = cost;  // Use total cost directly, don't multiply
        }
    } else if (type == BUILDING_WALL) {
        int items_placed = place_wall(data.start.x, data.start.y, x, y, 1, 1);
        if (items_placed >= 0) {
            current_cost *= items_placed;
        }
    } else if (type == BUILDING_ROAD) {
        int items_placed = building_construction_place_road(1, data.start.x, data.start.y, x, y);
        if (items_placed >= 0) {
            current_cost *= items_placed;
        }
    } else if (type == BUILDING_HIGHWAY) {
        int items_placed = building_construction_place_highway(1, data.start.x, data.start.y, x, y);
        if (items_placed >= 0) {
            current_cost *= items_placed;
            current_cost /= 4; // Highway special case: cost is 100dn per 2x2 tiles, so it's 1/4 the price per tile
        }
    } else if (type == BUILDING_PLAZA) {
        int items_placed = place_plaza(data.start.x, data.start.y, x, y);
        if (items_placed >= 0) {
            current_cost *= items_placed;
        }
    } else if (type == BUILDING_GARDENS) {
        int items_placed = place_garden(data.start.x, data.start.y, x, y, 0, 1);
        if (items_placed >= 0) {
            current_cost *= items_placed;
        }
    } else if (type == BUILDING_OVERGROWN_GARDENS) {
        int items_placed = place_garden(data.start.x, data.start.y, x, y, 1, 1);
        if (items_placed >= 0) {
            current_cost *= items_placed;
        }
    } else if ((type >= BUILDING_PINE_TREE && type <= BUILDING_DATE_TREE) || type == BUILDING_WILLOW_TREE) {
        int items_placed = plot_draggable_building(data.start.x, data.start.y, x, y, 0);
        if (items_placed >= 0) {
            current_cost *= items_placed;
        }
    } else if (type >= BUILDING_PINE_PATH && type <= BUILDING_DATE_PATH) {
        int items_placed = plot_draggable_building(data.start.x, data.start.y, x, y, 0);
        if (items_placed >= 0) {
            current_cost *= items_placed;
        }
    } else if (type >= BUILDING_GODDESS_STATUE && type <= BUILDING_SENATOR_STATUE) {
        int items_placed = plot_draggable_building(data.start.x, data.start.y, x, y, 0);
        if (items_placed >= 0) {
            current_cost *= items_placed;
        }
    } else if (type == BUILDING_HEDGE_DARK || type == BUILDING_HEDGE_LIGHT) {
        int items_placed = plot_draggable_building(data.start.x, data.start.y, x, y, 1);
        if (items_placed >= 0) {
            current_cost *= items_placed;
        }
    } else if (type == BUILDING_COLONNADE) {
        int items_placed = plot_draggable_building(data.start.x, data.start.y, x, y, 0);
        if (items_placed >= 0) {
            current_cost *= items_placed;
        }
    } else if (type == BUILDING_GARDEN_PATH) {
        int items_placed = plot_draggable_building(data.start.x, data.start.y, x, y, 0);
        if (items_placed >= 0) {
            current_cost *= items_placed;
        }
    } else if (type == BUILDING_LOOPED_GARDEN_WALL) {
        int items_placed = plot_draggable_building(data.start.x, data.start.y, x, y, 1);
        if (items_placed >= 0) {
            current_cost *= items_placed;
        }
    } else if (type == BUILDING_ROOFED_GARDEN_WALL) {
        int items_placed = plot_draggable_building(data.start.x, data.start.y, x, y, 1);
        if (items_placed >= 0) {
            current_cost *= items_placed;
        }
    } else if (type == BUILDING_PANELLED_GARDEN_WALL) {
        int items_placed = plot_draggable_building(data.start.x, data.start.y, x, y, 1);
        if (items_placed >= 0) {
            current_cost *= items_placed;
        }
    } else if (type == BUILDING_DECORATIVE_COLUMN) {
        int items_placed = plot_draggable_building(data.start.x, data.start.y, x, y, 0);
        if (items_placed >= 0) {
            current_cost *= items_placed;
        }
    } else if (type == BUILDING_PALISADE) {
        int items_placed = plot_draggable_building(data.start.x, data.start.y, x, y, 1);
        if (items_placed >= 0) {
            current_cost *= items_placed;
        }
    } else if (type == BUILDING_LOW_BRIDGE || type == BUILDING_SHIP_BRIDGE) {
        int length = map_bridge_building_length();
        if (length > 1) {
            current_cost *= length;
        }
    } else if (type == BUILDING_AQUEDUCT) {
        building_construction_place_aqueduct(1, data.start.x, data.start.y, x, y, &current_cost);
        map_tiles_update_all_aqueducts(0);
    } else if (type == BUILDING_DRAGGABLE_RESERVOIR) {
        struct reservoir_info info;
        place_reservoir_and_aqueducts(1, data.start.x, data.start.y, x, y, &info);
        current_cost = info.cost;
        // The aqueduct path's vegetation is captured by the dry-run counter via
        // per-tile auto_clear in place_routed_building. Mirror the placement-side
        // endpoint clears here so the preview matches what placement will charge.
        if (info.place_reservoir_at_start == PLACE_RESERVOIR_YES) {
            building_construction_auto_clear_for_building(BUILDING_RESERVOIR,
                data.start.x - 1, data.start.y - 1, 1);
        }
        if (info.place_reservoir_at_end == PLACE_RESERVOIR_YES) {
            building_construction_auto_clear_for_building(BUILDING_RESERVOIR,
                x - 1, y - 1, 1);
        }
        map_tiles_update_all_aqueducts(1);
        data.draw_as_constructing = 0;
    } else if (type == BUILDING_HOUSE_VACANT_LOT) {
        int items_placed = place_houses(1, data.start.x, data.start.y, x, y);
        if (items_placed >= 0) {
            current_cost *= items_placed;
        }
    } else if (type == BUILDING_GATEHOUSE) {
        mark_construction(x, y, 2, ~TERRAIN_ROAD, 0);
    } else if (type == BUILDING_ROADBLOCK) {
        // Don't show the footprint for roadblocks
    } else if (type == BUILDING_TRIUMPHAL_ARCH) {
        mark_construction(x, y, 3, ~TERRAIN_ROAD, 0);
    } else if (type == BUILDING_WAREHOUSE) {
        mark_construction(x, y, 3, TERRAIN_ALL, 0);
    } else if (building_is_fort(type)) {
        if (formation_get_num_legions_cached() < formation_get_max_legions()) {
            int rotation = building_rotation_get_rotation();
            int orientation = city_view_construction_orientation() / 2;
            int x_offset = FORT_X_OFFSET[rotation][orientation];
            int y_offset = FORT_Y_OFFSET[rotation][orientation];
            if (map_building_tiles_are_clear(x, y, 3, TERRAIN_ALL) &&
                map_building_tiles_are_clear(x + x_offset, y + y_offset, 4, TERRAIN_ALL) &&
                city_buildings_has_mess_hall()) {
                mark_construction(x, y, 3, TERRAIN_ALL, 0);
            }
        }
        // Vegetation auto-clear cost (body 3x3 + parade ground 4x4) is handled by the
        // trailing else branch, which calls auto_clear_for_building(FORT, ...).
    } else if (type == BUILDING_HIPPODROME) {
        int x_offset_1, y_offset_1;
        building_rotation_get_offset_with_rotation(5, building_rotation_get_rotation(), &x_offset_1, &y_offset_1);
        int x_offset_2, y_offset_2;
        building_rotation_get_offset_with_rotation(10, building_rotation_get_rotation(), &x_offset_2, &y_offset_2);
        if (map_building_tiles_are_clear(x, y, 5, TERRAIN_ALL) &&
            map_building_tiles_are_clear(x + x_offset_1, y + y_offset_1, 5, TERRAIN_ALL) &&
            map_building_tiles_are_clear(x + x_offset_2, y + y_offset_2, 5, TERRAIN_ALL) &&
            !city_buildings_has_hippodrome()) {
            mark_construction(x, y, 5, TERRAIN_ALL, 0);
        }
        // Vegetation auto-clear cost (all three 5x5 parts) is handled by the trailing
        // else branch, which calls auto_clear_for_building(HIPPODROME, ...).
    } else if (type == BUILDING_SHIPYARD || type == BUILDING_WHARF || type == BUILDING_DOCK) {
        if (!map_water_determine_orientation(x, y, building_properties_for_type(type)->size, 1, 0, 0, 1, 0)) {
            data.draw_as_constructing = 1;
        }
    } if (data.required_terrain.meadow || data.required_terrain.rock || data.required_terrain.tree ||
        data.required_terrain.water || data.required_terrain.distant_water
        || data.required_terrain.open_water) {
        // never mark as constructing
    } else {
        if (should_mark_for_construction(type)) {
            int size = building_properties_for_type(type)->size;
            mark_construction(x, y, size, TERRAIN_ALL, 0);
            // Vegetation auto-clear cost for buildings placed via
            // building_construction_place_building (forts, hippodrome, warehouse,
            // gatehouse, triumphal arch, regular buildings). Types handled by an
            // explicit branch above (routed, draggable, plaza, garden, wall, house)
            // already counted their auto-clear per-tile; skipping them here avoids
            // double-counting the hover tile that those branches also visit.
            if (!auto_clear_handled_by_explicit_branch(type)) {
                int x_tl = x, y_tl = y;
                int helper_size = (type == BUILDING_WAREHOUSE) ? 3 : size;
                building_construction_offset_start_from_orientation(&x_tl, &y_tl, helper_size);
                building_construction_auto_clear_for_building(type, x_tl, y_tl, 1);
            }
        }
    }
    current_cost += building_construction_dry_run_vegetation_cost();
    data.cost_preview = current_cost;
}

static figure_type nearby_enemy_type(int x_start, int y_start, int x_end, int y_end)
{
    int x_min, x_max, y_min, y_max;
    map_grid_start_end_to_area(x_start, y_start, x_end, y_end, &x_min, &y_min, &x_max, &y_max);

    for (unsigned int i = 1; i < figure_count(); i++) {
        figure *f = figure_get(i);
        if (config_get(CONFIG_GP_CH_WOLVES_BLOCK)) {
            if (f->state != FIGURE_STATE_ALIVE || (!figure_is_enemy(f) && f->type != FIGURE_WOLF)) {
                continue;
            }
        } else if (figure_is_dead(f) || !figure_is_enemy(f)) {
            continue;
        }

        int distance = f->type == FIGURE_WOLF ? 6 : 12;

        // Check if figure is within distance of any tile in the area
        if (f->x >= x_min - distance && f->x <= x_max + distance &&
            f->y >= y_min - distance && f->y <= y_max + distance) {
            return f->type;
        }
    }

    return FIGURE_NONE;
}

figure_type building_construction_nearby_enemy_type(grid_slice *slice)
{
    int top_left, bottom_right;
    if (!map_grid_get_corner_offsets_from_grid_slice(slice, &top_left, &bottom_right)) {
        return FIGURE_NONE;
    }
    return nearby_enemy_type(map_grid_offset_to_x(top_left), map_grid_offset_to_y(top_left),
        map_grid_offset_to_x(bottom_right), map_grid_offset_to_y(bottom_right));
}

void building_construction_offset_start_from_orientation(int *x, int *y, int size)
{
    switch (city_view_construction_orientation()) {
        case DIR_2_RIGHT: *x = *x - size + 1; break;
        case DIR_4_BOTTOM: *x = *x - size + 1; *y = *y - size + 1; break;
        case DIR_6_LEFT: *y = *y - size + 1; break;
    }
}

static unsigned int remove_aqueduct_tiles_for_reservoir(int x, int y)
{
    unsigned int removed_aqueduct_tiles = 0;
    building *aqueduct = building_first_of_type(BUILDING_AQUEDUCT);
    for (int yy = y; yy < y + 3; yy++) {
        for (int xx = x; xx < x + 3; xx++) {
            int grid_offset = map_grid_offset(xx, yy);
            if (map_terrain_is(grid_offset, TERRAIN_AQUEDUCT)) {
                if (aqueduct && aqueduct->subtype.instances > 0) {
                    aqueduct->subtype.instances--;
                }
                map_aqueduct_remove(grid_offset);
                removed_aqueduct_tiles++;
            }
        }
    }
    return removed_aqueduct_tiles;
}

/** The construction the player has asked for, while a dialog is open */
static struct {
    building_type type;
    int x_start;
    int y_start;
    int x_end;
    int y_end;
    int rotation;
    int variant;
    int road_orientation;
} clicked;

static int is_out_of_money(building_type type)
{
    if (!city_finance_out_of_money() || debt_allows_building(type)) {
        return 0;
    }
    // allow wells even when out of money, but limit to 5
    return type != BUILDING_WELL || building_count_total(BUILDING_WELL) >= 5;
}

static figure_type blocking_enemy_type(building_type type, int x_start, int y_start, int x_end, int y_end)
{
    return type == BUILDING_CLEAR_LAND ? FIGURE_NONE : nearby_enemy_type(x_start, y_start, x_end, y_end);
}

static void auto_cycle(void)
{
    if (building_construction_type_can_cycle(data.type) &&
        building_construction_is_auto_cycling(auto_cycle_group_for_type(data.type))) {
        for (int i = 0; i < building_construction_type_cycle_steps(data.type); i++) {
            building_rotation_rotate_forward();
        }
    }
}

int building_construction_execute(building_type type, int x_start, int y_start, int x_end, int y_end, int flags)
{
    building_construction_warning_reset();

    if (is_out_of_money(type)) {
        map_property_clear_constructing_and_deleted();
        city_warning_show(WARNING_OUT_OF_MONEY, NEW_WARNING_SLOT);
        return 0;
    }

    figure_type enemy_figure_type = blocking_enemy_type(type, x_start, y_start, x_end, y_end);

    if (enemy_figure_type != FIGURE_NONE) {
        if (type == BUILDING_WALL || type == BUILDING_ROAD || type == BUILDING_AQUEDUCT || type == BUILDING_HIGHWAY) {
            game_undo_restore_map(0);
        } else if (type == BUILDING_PLAZA || type == BUILDING_GARDENS ||
            type == BUILDING_OVERGROWN_GARDENS || building_is_connectable(type)) {
            game_undo_restore_map(1);
        } else if (type == BUILDING_LOW_BRIDGE || type == BUILDING_SHIP_BRIDGE) {
            map_bridge_reset_building_length();
        } else {
            map_property_clear_constructing_and_deleted();
        }
        city_warning_show(enemy_figure_type == FIGURE_WOLF ? WARNING_WOLF_NEARBY : WARNING_ENEMY_NEARBY, NEW_WARNING_SLOT);
        return 0;
    }

    int placement_cost = model_get_building(type)->cost;
    int clear_after_paying = 0;

    if (type == BUILDING_TOWER) {
        for (int x = x_end; x <= x_end + 1; x++) {
            for (int y = y_end; y <= y_end + 1; y++) {
                if (!map_terrain_is(map_grid_offset(x, y), TERRAIN_WALL)) {
                    placement_cost += model_get_building(BUILDING_WALL)->cost;
                }
            }
        }
    }

    if (type == BUILDING_CLEAR_LAND) {
        // BUG in original (keep this behaviour): if confirmation has to be asked (bridge/fort),
        // the previous cost is deducted from treasury and if user chooses 'no', they still pay for removal.
        // In an online city the player only pays for what is removed.
        int items_placed;
        int has_mini_monument;
        map_property_clear_constructing_and_deleted();
        if (!sim_is_online() &&
            building_construction_clear_land_dialog(x_start, y_start, x_end, y_end, &has_mini_monument)) {
            items_placed = building_construction_clear_select(x_start, y_start, x_end, y_end);
            clear_after_paying = 1;
        } else {
            items_placed = building_construction_clear_land(x_start, y_start, x_end, y_end, flags);
        }
        placement_cost *= items_placed;
        placement_cost += sim_rules_rock_clearing_cost() *
            rock_clearing_order(x_start, y_start, x_end, y_end, flags & CITY_CONSTRUCT_MINES);
        map_property_clear_constructing_and_deleted();
    } else if (type == BUILDING_REPAIR_LAND) {
        // The repairs are paid one by one. In the original game asking for them has a price too, even if the player
        // refuses in the end
        if (sim_is_online()) {
            placement_cost = 0;
        }
    } else if (type == BUILDING_WALL) {
        placement_cost *= place_wall(x_start, y_start, x_end, y_end, 0, 1);
    } else if (type == BUILDING_ROAD) {
        placement_cost *= building_construction_place_road(0, x_start, y_start, x_end, y_end);
    } else if (type == BUILDING_HIGHWAY) {
        placement_cost *= building_construction_place_highway(0, x_start, y_start, x_end, y_end);
        placement_cost /= 4; // Highway special case: cost is 100dn per 2x2 tiles, so it's 1/4 the price per tile
        if (city_buildings_has_working_highway_station()) {
            placement_cost /= 2;
        }
    } else if (type == BUILDING_PLAZA) {
        placement_cost *= place_plaza(x_start, y_start, x_end, y_end);
    } else if (type == BUILDING_GARDENS) {
        placement_cost *= place_garden(x_start, y_start, x_end, y_end, 0, 0);
        map_routing_update_land();
    } else if (type == BUILDING_OVERGROWN_GARDENS) {
        placement_cost *= place_garden(x_start, y_start, x_end, y_end, 1, 0);
        map_routing_update_land();
    } else if (type == BUILDING_LOW_BRIDGE) {
        int length = map_bridge_add(x_end, y_end, 0);
        if (length <= 1) {
            city_warning_show(WARNING_SHORE_NEEDED, NEW_WARNING_SLOT);
            return 0;
        }
        placement_cost *= length;
    } else if (type == BUILDING_SHIP_BRIDGE) {
        int length = map_bridge_add(x_end, y_end, 1);
        if (length <= 1) {
            city_warning_show(WARNING_SHORE_NEEDED, NEW_WARNING_SLOT);
            return 0;
        }
        placement_cost *= length;
    } else if (type == BUILDING_AQUEDUCT) {
        int cost;
        if (!building_construction_place_aqueduct(0, x_start, y_start, x_end, y_end, &cost)) {
            city_warning_show(WARNING_CLEAR_LAND_NEEDED, NEW_WARNING_SLOT);
            building_construction_auto_clear_finalize();
            return 0;
        }
        placement_cost = cost;
        map_tiles_update_all_aqueducts(0);
        map_routing_update_land();
    } else if (type == BUILDING_DRAGGABLE_RESERVOIR) {
        struct reservoir_info info;
        if (!place_reservoir_and_aqueducts(0, x_start, y_start, x_end, y_end, &info)) {
            map_property_clear_constructing_and_deleted();
            city_warning_show(WARNING_CLEAR_LAND_NEEDED, NEW_WARNING_SLOT);
            building_construction_auto_clear_finalize();
            return 0;
        }
        unsigned int removed_aqueduct_tiles = 0;
        if (info.place_reservoir_at_start == PLACE_RESERVOIR_YES) {
            building_construction_auto_clear_for_building(BUILDING_RESERVOIR,
                x_start - 1, y_start - 1, 0);
            building *reservoir = building_create(BUILDING_RESERVOIR, x_start - 1, y_start - 1);
            game_undo_add_building(reservoir);
            removed_aqueduct_tiles += remove_aqueduct_tiles_for_reservoir(x_start - 1, y_start - 1);
            map_building_tiles_add(reservoir->id, x_start - 1, y_start - 1, 3,
                image_group(GROUP_BUILDING_RESERVOIR), TERRAIN_BUILDING);
        }
        if (info.place_reservoir_at_end == PLACE_RESERVOIR_YES) {
            building_construction_auto_clear_for_building(BUILDING_RESERVOIR,
                x_end - 1, y_end - 1, 0);
            building *reservoir = building_create(BUILDING_RESERVOIR, x_end - 1, y_end - 1);
            game_undo_add_building(reservoir);
            removed_aqueduct_tiles += remove_aqueduct_tiles_for_reservoir(x_end - 1, y_end - 1);
            map_building_tiles_add(reservoir->id, x_end - 1, y_end - 1, 3,
                image_group(GROUP_BUILDING_RESERVOIR), TERRAIN_BUILDING);
            if (!map_terrain_exists_tile_in_area_with_type(x_start - 2, y_start - 2, 5, TERRAIN_WATER)
                && info.place_reservoir_at_start == PLACE_RESERVOIR_NO &&
                !map_water_supply_has_aqueduct_access(reservoir->grid_offset)) {
                building_construction_warning_check_reservoir(BUILDING_RESERVOIR);
            }
        }
        if (removed_aqueduct_tiles) {
            game_undo_disable();
        }
        placement_cost = info.cost;
        map_tiles_update_all_aqueducts(0);
        map_routing_update_land();
    } else if ((type >= BUILDING_PINE_TREE && type <= BUILDING_DATE_TREE) || type == BUILDING_WILLOW_TREE) {
        placement_cost *= place_draggable_building(x_start, y_start, x_end, y_end, type, 0);
    } else if (type >= BUILDING_PINE_PATH && type <= BUILDING_DATE_PATH) {
        int rotation = building_rotation_get_rotation_with_limit(BUILDING_CONNECTABLE_ROTATION_LIMIT_PATHS);
        placement_cost *= place_draggable_building(x_start, y_start, x_end, y_end, type, rotation);
    } else if (type >= BUILDING_GODDESS_STATUE && type <= BUILDING_SENATOR_STATUE) {
        int rotation = building_rotation_get_rotation();
        placement_cost *= place_draggable_building(x_start, y_start, x_end, y_end, type, rotation % 2);
    } else if (type >= BUILDING_HEDGE_DARK && type <= BUILDING_HEDGE_LIGHT) {
        int rotation = building_rotation_get_rotation_with_limit(BUILDING_CONNECTABLE_ROTATION_LIMIT_HEDGES);
        placement_cost *= place_draggable_building(x_start, y_start, x_end, y_end, type, rotation);
    } else if (type == BUILDING_COLONNADE) {
        int rotation = building_rotation_get_rotation_with_limit(BUILDING_CONNECTABLE_ROTATION_LIMIT_HEDGES);
        placement_cost *= place_draggable_building(x_start, y_start, x_end, y_end, type, rotation);
    } else if (type == BUILDING_GARDEN_PATH) {
        int rotation = building_rotation_get_rotation_with_limit(BUILDING_CONNECTABLE_ROTATION_LIMIT_PATHS);
        placement_cost *= place_draggable_building(x_start, y_start, x_end, y_end, type, rotation);
    } else if (type == BUILDING_LOOPED_GARDEN_WALL) {
        int rotation = building_rotation_get_rotation_with_limit(BUILDING_CONNECTABLE_ROTATION_LIMIT_PATHS);
        placement_cost *= place_draggable_building(x_start, y_start, x_end, y_end, type, rotation);
    } else if (type == BUILDING_ROOFED_GARDEN_WALL) {
        int rotation = building_rotation_get_rotation_with_limit(BUILDING_CONNECTABLE_ROTATION_LIMIT_PATHS);
        placement_cost *= place_draggable_building(x_start, y_start, x_end, y_end, type, rotation);
    } else if (type == BUILDING_PANELLED_GARDEN_WALL) {
        int rotation = building_rotation_get_rotation_with_limit(BUILDING_CONNECTABLE_ROTATION_LIMIT_PATHS);
        placement_cost *= place_draggable_building(x_start, y_start, x_end, y_end, type, rotation);
    } else if (type == BUILDING_DECORATIVE_COLUMN) {
        int variant_numbers = building_variant_get_number_of_variants(type);
        int rotation = building_rotation_get_rotation_with_limit(variant_numbers);
        placement_cost *= place_draggable_building(x_start, y_start, x_end, y_end, type, rotation);
    } else if (type == BUILDING_PALISADE) {
        int rotation = building_rotation_get_rotation_with_limit(BUILDING_CONNECTABLE_ROTATION_LIMIT_HEDGES);
        placement_cost *= place_draggable_building(x_start, y_start, x_end, y_end, type, rotation);
    } else if (type == BUILDING_HOUSE_VACANT_LOT) {
        placement_cost *= place_houses(0, x_start, y_start, x_end, y_end);
    } else if (!building_construction_place_building(type, x_end, y_end, 0)) {
        building_construction_auto_clear_finalize();
        return 0;
    }

    int has_changes = placement_cost != 0 || model_get_building(type)->cost == 0;
    if (!sim_is_online()) {
        auto_cycle();
    }
    formation_move_herds_away(x_end, y_end);
    city_finance_process_construction(placement_cost);
    building_construction_auto_clear_finalize();
    game_undo_finish_build(placement_cost);

    if (clear_after_paying) {
        building_construction_clear_land(x_start, y_start, x_end, y_end, flags);
    } else if (type == BUILDING_REPAIR_LAND && (flags & CITY_CONSTRUCT_REPAIR)) {
        has_changes = building_construction_repair_land(0, x_start, y_start, x_end, y_end, 0) > 0;
    }
    return has_changes;
}

/** Size of the building when the tile under the mouse is the one closest to the player, 1 if it is the exact tile */
static int size_from_mouse_tile(building_type type)
{
    if (building_construction_is_updatable() || building_type_is_bridge(type)) {
        return 1;
    }
    return type == BUILDING_WAREHOUSE ? 3 : building_properties_for_type(type)->size;
}

static void send_construction(int flags)
{
    building_type type = clicked.type;
    int result = city_command_construct(type, clicked.x_start, clicked.y_start, clicked.x_end, clicked.y_end,
        clicked.rotation, clicked.variant, clicked.road_orientation, flags);
    if (sim_is_online() && result == SIM_OK && data.type == type) {
        // in a single player game this is part of the construction
        if (type == BUILDING_TRIUMPHAL_ARCH) {
            building_construction_clear_type();
        } else {
            auto_cycle();
        }
    }
}

static void send_repair(int flags)
{
    // without anything to repair there is nothing to do online
    if (flags || !sim_is_online()) {
        send_construction(flags);
    }
}

void building_construction_place(void)
{
    int cost = data.cost_preview;
    building_type type = building_construction_type();
    int x_start = clicked.x_start = data.start.x;
    int y_start = clicked.y_start = data.start.y;
    int x_end = clicked.x_end = data.end.x;
    int y_end = clicked.y_end = data.end.y;
    clicked.type = type;
    building_rotation_get_state(&clicked.rotation, &clicked.variant, &clicked.road_orientation);
    data.cost_preview = 0;
    data.in_progress = 0;
    building_construction_warning_reset();
    if (sim_is_online()) {
        city_preview_discard();
    }
    if (!type) {
        return;
    }
    int is_refused = is_out_of_money(type);
    if (sim_is_online()) {
        // the command does not depend on the camera
        int size = size_from_mouse_tile(type);
        building_construction_offset_start_from_orientation(&clicked.x_end, &clicked.y_end, size);
        if (!building_construction_is_updatable()) {
            clicked.x_start = clicked.x_end;
            clicked.y_start = clicked.y_end;
        }
        // these rules are checked again when the command is applied. Here they save a useless trip
        if (is_refused ||
            (type != BUILDING_WELL && !debt_allows_building(type) && !city_finance_can_afford(cost))) {
            city_warning_show(WARNING_OUT_OF_MONEY, NEW_WARNING_SLOT);
            return;
        }
        figure_type enemy_type = blocking_enemy_type(type, x_start, y_start, x_end, y_end);
        if (enemy_type != FIGURE_NONE) {
            city_warning_show(enemy_type == FIGURE_WOLF ? WARNING_WOLF_NEARBY : WARNING_ENEMY_NEARBY,
                NEW_WARNING_SLOT);
            return;
        }
    }
    if (!is_refused && type == BUILDING_CLEAR_LAND) {
        map_property_clear_constructing_and_deleted();
        building_construction_ask_clear_land(x_start, y_start, x_end, y_end, send_construction);
    } else if (!is_refused && type == BUILDING_REPAIR_LAND &&
        blocking_enemy_type(type, x_start, y_start, x_end, y_end) == FIGURE_NONE) {
        city_preview_protect();
        building_construction_ask_repair_land(x_start, y_start, x_end, y_end, send_repair);
        city_preview_discard();
    } else {
        send_construction(0);
    }
}


static void set_warning(int *warning_id, int warning)
{
    if (warning_id) {
        *warning_id = warning;
    }
}

int building_construction_can_place_on_terrain(int x, int y, int *warning_id)
{
    if (data.required_terrain.meadow) {
        if (!map_terrain_exists_tile_in_radius_with_type(x, y, 3, 1, TERRAIN_MEADOW)) {
            set_warning(warning_id, WARNING_MEADOW_NEEDED);
            return 0;
        }
    } else if (data.required_terrain.rock) {
        if (!map_terrain_exists_rock_in_radius(x, y, 2, 1)) {
            set_warning(warning_id, WARNING_ROCK_NEEDED);
            return 0;
        }
    } else if (data.required_terrain.tree) {
        if (!map_terrain_exists_tile_in_radius_with_type(x, y, 2, 1, TERRAIN_SHRUB | TERRAIN_TREE)) {
            set_warning(warning_id, WARNING_TREE_NEEDED);
            return 0;
        }
    } else if (data.required_terrain.water) {
        if (!map_terrain_exists_tile_in_radius_with_type(x, y, 2, 3, TERRAIN_WATER | TERRAIN_BEACH)) {
            set_warning(warning_id, WARNING_WATER_NEEDED);
            return 0;
        }
    } else if (data.required_terrain.distant_water) {
        if (!map_terrain_exists_tile_in_radius_with_type(x, y, 2, 9, TERRAIN_WATER | TERRAIN_BEACH)) {
            set_warning(warning_id, WARNING_WATER_NEEDED_FOR_BUILDING);
            return 0;
        }
    } else if (data.required_terrain.open_water) {
        map_point river_entry = scenario_map_river_entry();
        map_routing_calculate_distances_water_boat(river_entry.x, river_entry.y);

        if (!map_terrain_exists_open_water_in_radius(x, y, 3, 9)) {
            set_warning(warning_id, WARNING_OPEN_WATER_NEEDED_FOR_BUILDING);
            return 0;
        }
    }
    return 1;
}

void building_construction_record_view_position(int view_x, int view_y, int grid_offset)
{
    if (grid_offset == data.start.grid_offset) {
        data.start_offset_x_view = view_x;
        data.start_offset_y_view = view_y;
    }
}

void building_construction_get_view_position(int *view_x, int *view_y)
{
    *view_x = data.start_offset_x_view;
    *view_y = data.start_offset_y_view;
}

int building_construction_get_start_grid_offset(void)
{
    return data.start.grid_offset;
}

void building_construction_reset_draw_as_constructing(void)
{
    data.draw_as_constructing = 0;
}

int building_construction_draw_as_constructing(void)
{
    return data.draw_as_constructing;
}
