#include "inspect.h"

#include "building/barracks.h"
#include "building/building.h"
#include "building/construction.h"
#include "building/data_transfer.h"
#include "building/destruction.h"
#include "building/granary.h"
#include "building/monument.h"
#include "building/rotation.h"
#include "building/warehouse.h"
#include "city/data_private.h"
#include "city/message.h"
#include "city/view.h"
#include "core/direction.h"
#include "empire/city.h"
#include "figure/figure.h"
#include "figure/formation.h"
#include "figure/roamer_preview.h"
#include "game/resource.h"
#include "map/bridge.h"
#include "map/building.h"
#include "map/grid.h"
#include "map/routing.h"
#include "map/terrain.h"
#include "map/water.h"
#include "online/city_command.h"
#include "online/city_preview.h"
#include "online/command.h"
#include "online/debt.h"
#include "online/land_survey.h"
#include "scenario/map.h"
#include "scenario/request.h"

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

static int count_messages(int type)
{
    int count = 0;
    for (int i = 0; i < city_message_count(); i++) {
        count += city_message_get(i)->message_type == type;
    }
    return count;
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
        { "taxed", city_data.taxes.percentage_taxed_people },
        { "tribute", city_data.finance.last_year.expenses.tribute },
        { "interest", city_data.finance.last_year.expenses.interest },
        { "balance", city_data.finance.this_year.balance },
        { "prosperity", city_data.ratings.prosperity },
        { "owed", debt_agreement_owed() },
        { "tax_messages", count_messages(MESSAGE_NOBODY_COLLECTS_TAXES) },
        { "agreement_messages", count_messages(MESSAGE_ROME_OFFERS_AGREEMENT) },
        { "employed", city_data.labor.workers_employed },
        { "salary", city_data.emperor.salary_rank },
        { "favor", city_data.ratings.favor },
        { "festival_months", city_data.festival.planned.months_to_go },
        { "festival_size", city_data.festival.planned.size },
        { "games_months", city_data.games.months_to_go },
        { "bet", city_data.games.bet_amount },
        { "horse", city_data.games.chosen_horse },
        { "land_policy", city_data.trade.land_policy },
        { "happiness", city_data.sentiment.value },
        { "health", city_data.health.value },
        { "wrath", city_data.religion.gods[0].wrath_bolts + city_data.religion.gods[1].wrath_bolts +
            city_data.religion.gods[2].wrath_bolts + city_data.religion.gods[3].wrath_bolts +
            city_data.religion.gods[4].wrath_bolts },
        { "striking", city_data.building.num_striking_industries },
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

static int take_input(uint16_t *type, int32_t *args)
{
    command_set_online_sender(0);
    if (mouse.is_sent) {
        *type = mouse.input.type;
        memcpy(args, mouse.input.args, sizeof(mouse.input.args));
    }
    return mouse.is_sent ? mouse.input.argc : 0;
}

int inspect_release_mouse(uint16_t *type, int32_t *args)
{
    mouse.is_sent = 0;
    command_set_online_sender(keep_input);
    if (building_construction_in_progress()) {
        building_construction_place();
    }
    return take_input(type, args);
}

int inspect_copy_settings(int from_id, int to_id, uint16_t *type, int32_t *args)
{
    mouse.is_sent = 0;
    command_set_online_sender(keep_input);
    if (building_data_transfer_copy(building_get(from_id), 1)) {
        city_command_building_paste(building_get(to_id));
    }
    building_data_transfer_clear(0);
    return take_input(type, args);
}

static void fill_storages(void)
{
    resource_type resource = RESOURCE_MIN;
    for (building *b = building_first_of_type(BUILDING_WAREHOUSE); b; b = b->next_of_type) {
        for (int space = 0; space < 8; space++) {
            building_warehouse_try_add_resource(b, resource, 4, 0);
            resource = resource + 1 < RESOURCE_MAX ? resource + 1 : RESOURCE_MIN;
        }
    }
    for (building *b = building_first_of_type(BUILDING_GRANARY); b; b = b->next_of_type) {
        for (resource_type food = RESOURCE_MIN_FOOD; food < RESOURCE_MAX_FOOD; food++) {
            building_granary_try_add_resource(b, food, 4, 0, 0);
        }
    }
}

void inspect_employ(void)
{
    for (int id = 1; id < building_count(); id++) {
        building *b = building_get(id);
        if (b->state == BUILDING_STATE_IN_USE && !b->house_size) {
            b->num_workers = building_get_laborers(b->type);
        }
    }
}

static void recruit(void)
{
    for (building *b = building_first_of_type(BUILDING_BARRACKS); b; b = b->next_of_type) {
        for (int i = 0; i < MAX_FORMATION_FIGURES; i++) {
            building_barracks_create_soldier(b, b->x, b->y);
        }
    }
}

void inspect_make_prosperous(void)
{
    building_monument_finish_monuments();
    fill_storages();
    inspect_employ();
    recruit();
    for (int id = 0; id < empire_city_get_array_size(); id++) {
        const empire_city *city = empire_city_get(id);
        if ((id % 2 == 0 || city->is_sea_trade) && city->in_use && city->type == EMPIRE_CITY_TRADE && !city->is_open) {
            empire_city_open_trade(id, 0);
        }
    }
    city_data.emperor.personal_savings += 10000;
    city_data.distant_battle.months_until_battle = 24;
    for (resource_type r = RESOURCE_WHEAT; r <= RESOURCE_DENARII; r += 7) {
        int id = scenario_request_new();
        if (id < 0) {
            continue;
        }
        scenario_request request = *scenario_request_get(id);
        request.resource = r;
        request.amount.min = request.amount.max = request.amount.requested = 2;
        request.deadline_years = 5;
        scenario_request_update(&request);
        scenario_request_force_start(id);
    }
}

void inspect_collapse(int building_id)
{
    building_destroy_by_collapse(building_get(building_id));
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

#define MIN_MEADOW_OF_FARM 5

static int is_room(int x, int y, int size, int *num_meadow)
{
    if (!map_grid_is_inside(x, y, size)) {
        return 0;
    }
    *num_meadow = 0;
    for (int i = 0; i < size * size; i++) {
        int grid_offset = map_grid_offset(x + i % size, y + i / size);
        if (map_terrain_is(grid_offset, TERRAIN_NOT_CLEAR & ~(TERRAIN_TREE | TERRAIN_SHRUB))) {
            return 0;
        }
        *num_meadow += map_terrain_is(grid_offset, TERRAIN_MEADOW);
    }
    return 1;
}

static int is_way_by_water_near(int x, int y, int size)
{
    for (int dy = -2; dy < size + 2; dy++) {
        for (int dx = -2; dx < size + 2; dx++) {
            if (map_grid_is_inside(x + dx, y + dy, 1) && map_routing_distance(map_grid_offset(x + dx, y + dy)) > 0) {
                return 1;
            }
        }
    }
    return 0;
}

static int count_shores(int size)
{
    int count = 0;
    for (int y = 0; y < map_grid_height(); y++) {
        for (int x = 0; x < map_grid_width(); x++) {
            count += !map_water_determine_orientation(x, y, size, 0, 0, 0, 1, 0) && is_way_by_water_near(x, y, size);
        }
    }
    return count;
}

static void count_bridges(inspect_land_uses *uses)
{
    static const struct { int x; int y; } STEPS[] = { { 0, -1 }, { 1, 0 }, { 0, 1 }, { -1, 0 } };
    static uint8_t pieces[GRID_SIZE * GRID_SIZE];
    land_survey survey;
    land_survey_measure(&survey, pieces);
    for (int y = 1; y < map_grid_height() - 1; y++) {
        for (int x = 1; x < map_grid_width() - 1; x++) {
            static grid_slice blocking;
            int length, direction;
            blocking.size = 0;
            int end = map_bridge_calculate_length_direction(x, y, &length, &direction, &blocking);
            if (!end) {
                continue;
            }
            int step = map_grid_delta(STEPS[direction / 2].x, STEPS[direction / 2].y);
            if (pieces[map_grid_offset(x, y) - step] == LAND_PIECE_MAIN && pieces[end + step] == LAND_PIECE_OTHER) {
                uses->bridges++;
                if (!uses->shortest_bridge || length < uses->shortest_bridge) {
                    uses->shortest_bridge = length;
                }
            }
        }
    }
}

static inspect_land_uses *current_uses;

static void count_wharves(int x, int y)
{
    map_routing_calculate_distances_water_boat(x, y);
    int count = count_shores(2);
    if (!current_uses->fishing_points++ || count < current_uses->wharves) {
        current_uses->wharves = count;
    }
}

void inspect_get_land_uses(inspect_land_uses *uses)
{
    current_uses = uses;
    memset(uses, 0, sizeof(inspect_land_uses));
    for (int y = 0; y < map_grid_height(); y++) {
        for (int x = 0; x < map_grid_width(); x++) {
            int meadow;
            if (is_room(x, y, 3, &meadow)) {
                uses->farms += meadow >= MIN_MEADOW_OF_FARM;
            }
            if (is_room(x, y, 2, &meadow)) {
                uses->mines += map_terrain_exists_rock_in_radius(x, y, 2, 1);
                uses->clay_pits += map_terrain_exists_tile_in_radius_with_type(x, y, 2, 3, TERRAIN_WATER);
                uses->lumber_yards +=
                    map_terrain_exists_tile_in_radius_with_type(x, y, 2, 1, TERRAIN_SHRUB | TERRAIN_TREE);
            }
        }
    }
    if (scenario_map_has_river_entry()) {
        map_point entry = scenario_map_river_entry();
        map_point exit = scenario_map_river_exit();
        map_routing_calculate_distances_water_boat(entry.x, entry.y);
        uses->docks = count_shores(3);
        uses->is_river_open = map_routing_distance(map_grid_offset(exit.x, exit.y)) > 0;
    }

    scenario_map_foreach_fishing_point(count_wharves);
    count_bridges(uses);
}
