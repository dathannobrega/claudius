#include "city_construction.h"

#include "building/building.h"
#include "building/construction.h"
#include "building/menu.h"
#include "building/monument.h"
#include "building/properties.h"
#include "city/finance.h"
#include "city/warning.h"
#include "figuretype/animal.h"
#include "game/undo.h"
#include "map/bridge.h"
#include "map/building.h"
#include "map/grid.h"
#include "map/property.h"
#include "online/city_command.h"
#include "online/city_preview.h"
#include "online/debt.h"
#include "online/sim.h"
#include "scenario/allowed_building.h"

#define NUM_ARGS 9

typedef struct {
    building_type type;
    int x_start;
    int y_start;
    int x_end;
    int y_end;
    int rotation;
    int variant;
    int road_orientation;
    int flags;
} construction;

static int is_in_menu(building_type type)
{
    if (building_menu_is_enabled(type)) {
        return 1;
    }
    // rotating also reaches types that are not in the menu
    for (building_type other = BUILDING_ANY + 1; other < BUILDING_TYPE_MAX; other++) {
        if (building_construction_cycles_with(type, other) && building_menu_is_enabled(other)) {
            return 1;
        }
    }
    return 0;
}

static int is_available(building_type type)
{
    building_menu_update();
    return scenario_allowed_building(type) && is_in_menu(type);
}

static int is_valid(const construction *c)
{
    if (c->type <= BUILDING_ANY || c->type >= BUILDING_TYPE_MAX || building_menu_get_submenu_for_type(c->type)) {
        return 0;
    }
    if (!map_grid_is_inside(c->x_start, c->y_start, 1) || !map_grid_is_inside(c->x_end, c->y_end, 1)) {
        return 0;
    }
    return c->rotation >= 0 && c->rotation <= 3 && c->variant >= 0 && c->variant <= CITY_CONSTRUCT_MAX_VARIANT &&
        c->road_orientation >= 1 && c->road_orientation <= 2 && (c->flags & ~CITY_CONSTRUCT_ALL_FLAGS) == 0;
}

/** Resting animals get out of the way when the player wants to build where they are. The next attempt will succeed */
static void nudge_animals(const construction *c)
{
    int size = c->type == BUILDING_WAREHOUSE ? 3 : building_properties_for_type(c->type)->size;
    int corner = map_grid_offset(c->x_end, c->y_end);
    if (!map_grid_is_inside(c->x_end - 1, c->y_end - 1, size + 2)) {
        return;
    }
    for (int dy = 0; dy < size; dy++) {
        for (int dx = 0; dx < size; dx++) {
            figure_animal_try_nudge_at(corner, corner + map_grid_delta(dx, dy), size);
        }
    }
}

static int apply_online(construction *c)
{
    if (!is_valid(c)) {
        return SIM_ERR_BAD_ARGS;
    }
    if (!is_available(c->type)) {
        return SIM_ERR_NOT_ALLOWED;
    }
    building_construction_prepare(c->type, c->rotation, c->variant, c->road_orientation);
    int is_dragged = building_construction_is_updatable();
    if (!is_dragged) {
        c->x_start = c->x_end;
        c->y_start = c->y_end;
    }

    city_preview_restart();
    int cost = building_construction_measure(c->x_start, c->y_start, c->x_end, c->y_end);
    city_preview_discard();
    if (c->type != BUILDING_WELL && !debt_allows_building(c->type) && !city_finance_can_afford(cost)) {
        city_warning_show(WARNING_OUT_OF_MONEY, NEW_WARNING_SLOT);
        building_construction_clear_type();
        return SIM_ERR_REJECTED;
    }

    int result = SIM_ERR_REJECTED;
    if (game_undo_start_build(c->type)) {
        if (building_type_is_bridge(c->type)) {
            map_bridge_find(c->x_end, c->y_end);
        }
        if (building_construction_execute(c->type, c->x_start, c->y_start, c->x_end, c->y_end, c->flags)) {
            result = SIM_OK;
        } else if (!is_dragged) {
            nudge_animals(c);
        }
        map_property_clear_constructing_and_deleted();
    }
    game_undo_forget();
    building_construction_clear_type();
    return result;
}

int city_construction_apply(const int32_t *args, int argc)
{
    if (argc != NUM_ARGS) {
        return SIM_ERR_BAD_ARGS;
    }
    construction c = {
        .type = args[0],
        .x_start = args[1],
        .y_start = args[2],
        .x_end = args[3],
        .y_end = args[4],
        .rotation = args[5],
        .variant = args[6],
        .road_orientation = args[7],
        .flags = args[8]
    };
    if (sim_is_online()) {
        return apply_online(&c);
    }
    // the player has just chosen all of this: it is what building_construction_type() and the rest return
    building_construction_execute(c.type, c.x_start, c.y_start, c.x_end, c.y_end, c.flags);
    return SIM_OK;
}

int city_construction_apply_repair(int grid_offset)
{
    if (!map_grid_is_valid_offset(grid_offset) ||
        !map_grid_is_inside(map_grid_offset_to_x(grid_offset), map_grid_offset_to_y(grid_offset), 1)) {
        return SIM_ERR_BAD_ARGS;
    }
    if (sim_is_online()) {
        if (!map_building_rubble_building_id(grid_offset)) {
            return SIM_ERR_BAD_ARGS;
        }
        if (!city_finance_can_afford(building_repair_cost_at(grid_offset))) {
            city_warning_show(WARNING_OUT_OF_MONEY, NEW_WARNING_SLOT);
            return SIM_ERR_REJECTED;
        }
    }
    int cost = building_repair_at(grid_offset);
    if (sim_is_online()) {
        game_undo_forget();
    }
    return cost > 0 ? SIM_OK : SIM_ERR_REJECTED;
}
