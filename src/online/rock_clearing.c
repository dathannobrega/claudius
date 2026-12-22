#include "rock_clearing.h"

#include "building/building.h"
#include "city/map.h"
#include "city/warning.h"
#include "core/calc.h"
#include "core/image.h"
#include "map/building.h"
#include "map/grid.h"
#include "map/image.h"
#include "map/property.h"
#include "map/random.h"
#include "map/routing_terrain.h"
#include "map/terrain.h"
#include "map/tiles.h"
#include "online/presentation.h"
#include "online/sim.h"
#include "online/sim_rules.h"

#include <string.h>

#define MAX_ROCKS 200
#define STATE_SIZE(count) (((size_t) 1 + 2 * (count)) * sizeof(int32_t))
#define MAX_DAYS 10000 // of the rule

typedef struct {
    int grid_offset;
    int days_left; // of work
} ordered_rock;

typedef struct {
    int x_min;
    int y_min;
    int x_max;
    int y_max;
} area;

static struct {
    ordered_rock rocks[MAX_ROCKS]; // the workers are at the first ones
    int count;
} data;

static int find(int grid_offset)
{
    for (int i = 0; i < data.count; i++) {
        if (data.rocks[i].grid_offset == grid_offset) {
            return i;
        }
    }
    return -1;
}

int rock_clearing_is_ordered(int grid_offset)
{
    return data.count && map_terrain_is(grid_offset, TERRAIN_ROCK) && find(grid_offset) >= 0;
}

static int is_flag(int grid_offset)
{
    return grid_offset == city_map_entry_flag()->grid_offset || grid_offset == city_map_exit_flag()->grid_offset;
}

static int can_be_cleared(int grid_offset)
{
    return map_terrain_is(grid_offset, TERRAIN_ROCK) &&
        !map_terrain_is(grid_offset, TERRAIN_ELEVATION | TERRAIN_ACCESS_RAMP | TERRAIN_WATER | TERRAIN_BUILDING) &&
        !map_property_is_plaza_earthquake_or_overgrown_garden(grid_offset) && !is_flag(grid_offset);
}

static int can_be_ordered(int grid_offset)
{
    return sim_is_online() && sim_rules_rock_clearing_tiles() > 0 && can_be_cleared(grid_offset) &&
        find(grid_offset) < 0;
}

static area get_area(int x_start, int y_start, int x_end, int y_end)
{
    area a;
    map_grid_start_end_to_area(x_start, y_start, x_end, y_end, &a.x_min, &a.y_min, &a.x_max, &a.y_max);
    return a;
}

static int is_in_area(const area *a, int x, int y)
{
    return a && x >= a->x_min && x <= a->x_max && y >= a->y_min && y <= a->y_max;
}

int rock_clearing_count(int x_start, int y_start, int x_end, int y_end)
{
    if (!sim_is_online()) {
        return 0;
    }
    area a = get_area(x_start, y_start, x_end, y_end);
    int count = 0;
    for (int y = a.y_min; y <= a.y_max; y++) {
        for (int x = a.x_min; x <= a.x_max; x++) {
            count += can_be_ordered(map_grid_offset(x, y));
        }
    }
    return calc_bound(count, 0, MAX_ROCKS - data.count);
}

static const building *get_mine(int grid_offset)
{
    int building_id = map_grid_is_valid_offset(grid_offset) ? map_building_at(grid_offset) : 0;
    if (!building_id) {
        return 0;
    }
    const building *b = building_get(building_id);
    switch (b->type) {
        case BUILDING_MARBLE_QUARRY:
        case BUILDING_IRON_MINE:
        case BUILDING_GOLD_MINE:
        case BUILDING_STONE_QUARRY:
            return b;
        default:
            return 0;
    }
}

/** How many rocks a mine has beside it, when those that are ordered and those of the area are gone */
static int count_rocks_beside(const building *mine, const area *cleared)
{
    int x_min, y_min, x_max, y_max;
    map_grid_get_area(mine->x, mine->y, mine->size, 1, &x_min, &y_min, &x_max, &y_max);
    int count = 0;
    for (int y = y_min; y <= y_max; y++) {
        for (int x = x_min; x <= x_max; x++) {
            int grid_offset = map_grid_offset(x, y);
            if (map_terrain_is(grid_offset, TERRAIN_ROCK) && !is_flag(grid_offset) && find(grid_offset) < 0 &&
                !(is_in_area(cleared, x, y) && can_be_ordered(grid_offset))) {
                count++;
            }
        }
    }
    return count;
}

/** @param cleared More rocks that will be gone, or 0 */
static int is_last_of_a_mine(int grid_offset, const area *cleared)
{
    for (int direction = 0; direction < 8; direction++) {
        const building *mine = get_mine(grid_offset + map_grid_direction_delta(direction));
        if (mine && count_rocks_beside(mine, cleared) <= (cleared ? 0 : 1)) {
            return 1;
        }
    }
    return 0;
}

int rock_clearing_takes_last_of_mine(int x_start, int y_start, int x_end, int y_end)
{
    if (!sim_is_online()) {
        return 0;
    }
    area a = get_area(x_start, y_start, x_end, y_end);
    for (int y = a.y_min; y <= a.y_max; y++) {
        for (int x = a.x_min; x <= a.x_max; x++) {
            int grid_offset = map_grid_offset(x, y);
            if (can_be_ordered(grid_offset) && is_last_of_a_mine(grid_offset, &a)) {
                return 1;
            }
        }
    }
    return 0;
}

static int is_half_done(const ordered_rock *rock)
{
    return 2 * rock->days_left <= sim_rules_rock_clearing_days();
}

/** An ordered rock is never part of a big one, and turns into rubble halfway */
static int get_own_image(int grid_offset)
{
    if (is_flag(grid_offset)) {
        return map_image_at(grid_offset);
    }
    int index = find(grid_offset);
    if (index < 0) {
        return 0;
    }
    int group = is_half_done(&data.rocks[index]) ? GROUP_TERRAIN_RUBBLE : GROUP_TERRAIN_ROCK;
    return image_group(group) + (map_random_get(grid_offset) & 7);
}

static void update_images(void)
{
    presentation_begin_update();
    map_tiles_update_all_rocks_with(get_own_image);
    presentation_end_update();
}

int rock_clearing_order(int x_start, int y_start, int x_end, int y_end, int also_last_of_mines)
{
    if (!sim_is_online()) {
        return 0;
    }
    area a = get_area(x_start, y_start, x_end, y_end);
    int count = 0;
    int is_full = 0;
    int is_beside_mine = 0;
    for (int y = a.y_min; y <= a.y_max; y++) {
        for (int x = a.x_min; x <= a.x_max; x++) {
            int grid_offset = map_grid_offset(x, y);
            if (!can_be_ordered(grid_offset)) {
                continue;
            }
            if (!also_last_of_mines && is_last_of_a_mine(grid_offset, 0)) {
                is_beside_mine = 1;
            } else if (data.count >= MAX_ROCKS) {
                is_full = 1;
            } else {
                data.rocks[data.count++] = (ordered_rock) { grid_offset, sim_rules_rock_clearing_days() };
                count++;
            }
        }
    }
    if (count) {
        update_images();
        city_warning_show(WARNING_ROCK_CLEARING_ORDERED, NEW_WARNING_SLOT);
    }
    if (is_full) {
        city_warning_show(WARNING_ROCK_CLEARING_FULL, NEW_WARNING_SLOT);
    } else if (is_beside_mine) {
        city_warning_show(WARNING_ROCK_CLEARING_MINE, NEW_WARNING_SLOT);
    }
    return count;
}

static void clear(int grid_offset)
{
    int x = map_grid_offset_to_x(grid_offset);
    int y = map_grid_offset_to_y(grid_offset);
    map_terrain_remove(grid_offset, TERRAIN_CLEARABLE);
    map_tiles_update_region_empty_land(x, y, x, y);
    map_tiles_update_region_meadow(x, y, x, y);
}

void rock_clearing_advance_day(void)
{
    if (!sim_is_online() || !data.count) {
        return;
    }
    int num_working = calc_bound(data.count, 0, sim_rules_rock_clearing_tiles());
    int num_left = 0;
    int num_cleared = 0;
    int has_changed = 0;
    for (int i = 0; i < data.count; i++) {
        ordered_rock rock = data.rocks[i];
        if (!can_be_cleared(rock.grid_offset)) {
            has_changed = 1;
            continue;
        }
        if (i < num_working) {
            int was_half_done = is_half_done(&rock);
            rock.days_left--;
            has_changed |= was_half_done != is_half_done(&rock);
            if (rock.days_left <= 0) {
                clear(rock.grid_offset);
                num_cleared++;
                continue;
            }
        }
        data.rocks[num_left++] = rock;
    }
    data.count = num_left;
    if (num_cleared) {
        map_routing_update_land();
    }
    if (num_cleared || has_changed) {
        update_images();
    }
}

static int get_days_left(int index)
{
    int num_workers = sim_rules_rock_clearing_tiles();
    if (num_workers <= 0) {
        return 0;
    }
    // each rock that waits goes to the workers that finish first
    int free_at[MAX_ROCKS] = { 0 };
    num_workers = calc_bound(num_workers, 1, MAX_ROCKS);
    for (int i = 0; i <= index; i++) {
        int first = 0;
        for (int worker = 1; worker < num_workers; worker++) {
            if (free_at[worker] < free_at[first]) {
                first = worker;
            }
        }
        if (i < num_workers) {
            first = i;
        }
        free_at[first] += data.rocks[i].days_left;
        if (i == index) {
            return free_at[first];
        }
    }
    return 0;
}

void rock_clearing_get_info(int grid_offset, rock_clearing_info *info)
{
    memset(info, 0, sizeof(*info));
    if (!sim_is_online()) {
        return;
    }
    info->can_be_ordered = can_be_ordered(grid_offset);
    int index = find(grid_offset);
    if (index < 0) {
        return;
    }
    int days = sim_rules_rock_clearing_days();
    info->is_ordered = 1;
    info->is_waiting = index >= sim_rules_rock_clearing_tiles();
    info->percent_done = calc_bound(calc_percentage(days - data.rocks[index].days_left, days), 0, 100);
    info->days_left = get_days_left(index);
}

void rock_clearing_reset(void)
{
    memset(&data, 0, sizeof(data));
}

void rock_clearing_save_state(buffer *buf)
{
    buffer_init_dynamic(buf, STATE_SIZE(data.count));
    buffer_write_i32(buf, data.count);
    for (int i = 0; i < data.count; i++) {
        buffer_write_i32(buf, data.rocks[i].grid_offset);
        buffer_write_i32(buf, data.rocks[i].days_left);
    }
}

int rock_clearing_load_state(buffer *buf)
{
    size_t size = buffer_load_dynamic(buf);
    if (size < STATE_SIZE(0)) {
        return 0;
    }
    int count = buffer_read_i32(buf);
    if (count < 0 || count > MAX_ROCKS || size != STATE_SIZE(count)) {
        return 0;
    }
    for (int i = 0; i < count; i++) {
        ordered_rock rock;
        rock.grid_offset = buffer_read_i32(buf);
        rock.days_left = buffer_read_i32(buf);
        if (!map_grid_is_valid_offset(rock.grid_offset) || find(rock.grid_offset) >= 0 ||
            !map_grid_is_inside(map_grid_offset_to_x(rock.grid_offset), map_grid_offset_to_y(rock.grid_offset), 1) ||
            rock.days_left <= 0 || rock.days_left > MAX_DAYS) {
            return 0;
        }
        data.rocks[data.count++] = rock;
    }
    if (count) {
        update_images();
    }
    return 1;
}
