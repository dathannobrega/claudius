#include "inspect.h"

#include "building/building.h"
#include "building/construction.h"
#include "building/monument.h"
#include "building/rotation.h"
#include "city/data_private.h"
#include "city/view.h"
#include "core/direction.h"
#include "figure/figure.h"
#include "figure/roamer_preview.h"
#include "game/resource.h"
#include "map/building.h"
#include "map/grid.h"
#include "map/terrain.h"
#include "online/city_preview.h"
#include "online/command.h"
#include "scenario/map.h"

#include <string.h>

static struct {
    int is_sent;
    sim_input input;
} mouse;

static int is_in_map(int x, int y)
{
    return x >= 0 && y >= 0 && x < map_grid_width() && y < map_grid_height();
}

void inspect_get_map(inspect_map *map)
{
    map->width = map_grid_width();
    map->height = map_grid_height();
    map->start_offset = map_grid_offset(0, 0);
    map->entry_x = scenario_map_entry().x;
    map->entry_y = scenario_map_entry().y;
    map->exit_x = scenario_map_exit().x;
    map->exit_y = scenario_map_exit().y;
}

uint32_t inspect_terrain(int x, int y)
{
    return is_in_map(x, y) ? (uint32_t) map_terrain_get(map_grid_offset(x, y)) : 0xffffffffu;
}

int inspect_get_building(int id, inspect_building *out)
{
    if (id <= 0 || id >= building_count()) {
        return 0;
    }
    building *b = building_get(id);
    if (b->state == BUILDING_STATE_UNUSED || building_main(b) != b) {
        return 0;
    }
    memset(out, 0, sizeof(*out));
    out->id = b->id;
    out->type = b->type;
    out->state = b->state;
    out->x = b->x;
    out->y = b->y;
    out->size = b->size;
    out->grid_offset = b->grid_offset;
    out->num_workers = b->num_workers;
    out->house_population = b->house_population;
    out->house_level = b->house_size ? b->subtype.house_level : 0;
    out->formation_id = b->formation_id;
    // a warehouse keeps its goods in the other parts, and what it has itself is a copy of the total
    for (int r = 0; r < RESOURCE_MAX && b->type != BUILDING_WAREHOUSE; r++) {
        out->resources[r] = b->resources[r];
    }
    for (building *part = building_next(b); part->id > 0; part = building_next(part)) {
        for (int r = 0; r < RESOURCE_MAX; r++) {
            out->resources[r] += part->resources[r];
        }
    }
    return 1;
}

int inspect_building_at(int x, int y)
{
    int building_id = is_in_map(x, y) ? map_building_at(map_grid_offset(x, y)) : 0;
    return building_id ? building_main(building_get(building_id))->id : 0;
}

int inspect_building_count(void)
{
    return building_count();
}

int64_t inspect_denarii(void)
{
    return (int64_t) city_data.finance.treasury + city_data.emperor.personal_savings;
}

static int has_goods(const building *b)
{
    if (b->state != BUILDING_STATE_IN_USE && b->state != BUILDING_STATE_MOTHBALLED &&
        b->state != BUILDING_STATE_CREATED) {
        return 0;
    }
    // what a monument has while it is built is what it still needs, and a warehouse has a copy of what is in its parts
    return b->type != BUILDING_WAREHOUSE && !building_monument_is_unfinished_monument(b);
}

void inspect_goods(int64_t *goods)
{
    memset(goods, 0, INSPECT_MAX_RESOURCES * sizeof(int64_t));
    for (int i = 1; i < building_count(); i++) {
        const building *b = building_get(i);
        if (has_goods(b)) {
            for (int r = RESOURCE_MIN; r < RESOURCE_MAX; r++) {
                goods[r] += b->resources[r];
            }
        }
    }
    for (int i = 1; i < figure_count(); i++) {
        const figure *f = figure_get(i);
        if (f->state == FIGURE_STATE_ALIVE && f->resource_id < RESOURCE_MAX) {
            goods[f->resource_id] += f->loads_sold_or_carrying;
        }
    }
}

int inspect_value(const char *name)
{
    const struct {
        const char *name;
        int value;
    } VALUES[] = {
        { "treasury", city_data.finance.treasury },
        { "savings", city_data.emperor.personal_savings },
        { "tax", city_data.finance.tax_percentage },
        { "wages", city_data.labor.wages },
        { "salary", city_data.emperor.salary_rank },
        { "favor", city_data.ratings.favor },
        { "festival_months", city_data.festival.planned.months_to_go },
        { "festival_size", city_data.festival.planned.size },
        { "games_months", city_data.games.months_to_go },
        { "bet", city_data.games.bet_amount },
        { "horse", city_data.games.chosen_horse },
        { "land_policy", city_data.trade.land_policy },
    };
    for (unsigned int i = 0; i < sizeof(VALUES) / sizeof(VALUES[0]); i++) {
        if (strcmp(VALUES[i].name, name) == 0) {
            return VALUES[i].value;
        }
    }
    return -1;
}

void inspect_show_preview(int type, int x_start, int y_start, int x_end, int y_end, int rotation)
{
    building_construction_set_type(type, 0);
    building_rotation_set_state(rotation, 0, 1);
    building_construction_start(x_start, y_start, map_grid_offset(x_start, y_start));
    if (building_construction_in_progress()) {
        building_construction_update(x_end, y_end, map_grid_offset(x_end, y_end));
    }
}

void inspect_refresh_preview(void)
{
    if (building_construction_in_progress() && !city_preview_is_active()) {
        building_construction_update(0, 0, 0);
    }
}

void inspect_show_roamers(int building_type)
{
    figure_roamer_preview_reset(building_type);
    for (building *b = building_first_of_type(building_type); b; b = b->next_of_type) {
        figure_roamer_preview_create(building_type, b->x, b->y);
    }
}

void inspect_hide_preview(void)
{
    building_construction_cancel();
    building_construction_clear_type();
}

static void keep_input(const sim_input *input)
{
    mouse.is_sent = 1;
    mouse.input = *input;
}

int inspect_release_mouse(uint16_t *type, int32_t *args)
{
    mouse.is_sent = 0;
    command_set_online_sender(keep_input);
    if (building_construction_in_progress()) {
        building_construction_place();
    }
    command_set_online_sender(0);
    if (mouse.is_sent) {
        *type = mouse.input.type;
        memcpy(args, mouse.input.args, sizeof(mouse.input.args));
    }
    return mouse.is_sent ? mouse.input.argc : 0;
}

void inspect_rotate_camera(int quarter_turns)
{
    for (int i = 0; i < (quarter_turns & 3); i++) {
        city_view_rotate_right();
    }
}

void inspect_tile_under_mouse(int building_size, int *x, int *y)
{
    int orientation = city_view_orientation();
    if (orientation == DIR_2_RIGHT || orientation == DIR_4_BOTTOM) {
        *x += building_size - 1;
    }
    if (orientation == DIR_4_BOTTOM || orientation == DIR_6_LEFT) {
        *y += building_size - 1;
    }
}
