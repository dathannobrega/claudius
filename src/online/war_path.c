#include "war.h"

#include "building/building.h"
#include "map/building.h"
#include "map/grid.h"
#include "map/routing_data.h"
#include "map/routing_terrain.h"
#include "online/war_internal.h"

#include <string.h>

/**
 * @file
 * The best way into a city for an army: what a commander sees who looks at the walls before he attacks them. It costs time to
 * bring something down, and more so under the towers.
 */

#define NUM_TILES (GRID_SIZE * GRID_SIZE)

/** What it costs to go over a tile. A legion walks one while it takes a twentieth of a building */
#define COST_TILE 10
#define COST_CLEARABLE 20
#define COST_BUILDING 80
#define COST_GATE 400
#define COST_WALL 550

/** A tower makes the time that one spends close to it this much longer, in tenths */
#define DANGER_OF_TOWER 4
#define TOWER_DISTANCE 13

/* All of this is calculated again every time, so it is not saved */
static uint8_t danger[NUM_TILES];
static int32_t costs[NUM_TILES];
static int8_t directions[NUM_TILES];
static struct {
    int tiles[NUM_TILES];
    int positions[NUM_TILES]; /**< In the heap, from 1. 0: not there */
    int size;
} heap;

static const int8_t DX[8] = { 0, 1, 1, 1, 0, -1, -1, -1 };
static const int8_t DY[8] = { -1, -1, 0, 1, 1, 1, 0, -1 };

static void place_in_heap(int position, int tile)
{
    heap.tiles[position] = tile;
    heap.positions[tile] = position + 1;
}

static void move_up(int position, int tile)
{
    while (position) {
        int parent = (position - 1) / 2;
        if (costs[heap.tiles[parent]] <= costs[tile]) {
            break;
        }
        place_in_heap(position, heap.tiles[parent]);
        position = parent;
    }
    place_in_heap(position, tile);
}

static void move_down(int position, int tile)
{
    while (2 * position + 1 < heap.size) {
        int child = 2 * position + 1;
        if (child + 1 < heap.size && costs[heap.tiles[child + 1]] < costs[heap.tiles[child]]) {
            child++;
        }
        if (costs[tile] <= costs[heap.tiles[child]]) {
            break;
        }
        place_in_heap(position, heap.tiles[child]);
        position = child;
    }
    place_in_heap(position, tile);
}

static int take_cheapest(void)
{
    int tile = heap.tiles[0];
    heap.positions[tile] = 0;
    heap.size--;
    if (heap.size) {
        move_down(0, heap.tiles[heap.size]);
    }
    return tile;
}

static void look_at_towers(void)
{
    memset(danger, 0, sizeof(danger));
    for (const building *b = building_first_of_type(BUILDING_TOWER); b; b = b->next_of_type) {
        if (b->state != BUILDING_STATE_IN_USE || !b->figure_id) {
            continue; // nobody is there to shoot
        }
        for (int y = b->y - TOWER_DISTANCE; y <= b->y + TOWER_DISTANCE; y++) {
            for (int x = b->x - TOWER_DISTANCE; x <= b->x + TOWER_DISTANCE; x++) {
                if (map_grid_is_inside(x, y, 1) && danger[map_grid_offset(x, y)] < 10) {
                    danger[map_grid_offset(x, y)]++;
                }
            }
        }
    }
}

/** @return 0 if the invaders cannot go over it */
static int get_cost(int grid_offset)
{
    int cost;
    switch (terrain_land_noncitizen.items[grid_offset]) {
        case NONCITIZEN_0_PASSABLE:
            cost = COST_TILE;
            break;
        case NONCITIZEN_1_BUILDING:
            cost = building_get(map_building_at(grid_offset))->type == BUILDING_TOWER ? COST_WALL : COST_BUILDING;
            break;
        case NONCITIZEN_2_CLEARABLE:
            cost = COST_CLEARABLE;
            break;
        case NONCITIZEN_3_WALL:
            cost = COST_WALL;
            break;
        case NONCITIZEN_4_GATEHOUSE:
            cost = COST_GATE;
            break;
        default:
            return 0;
    }
    if (cost != COST_TILE && !war_can_destroy(grid_offset)) {
        return 0;
    }
    return cost * (10 + DANGER_OF_TOWER * danger[grid_offset]) / 10;
}

int war_path_is_obstacle(int grid_offset)
{
    switch (terrain_land_noncitizen.items[grid_offset]) {
        case NONCITIZEN_1_BUILDING:
        case NONCITIZEN_3_WALL:
        case NONCITIZEN_4_GATEHOUSE:
            return 1;
        default:
            return 0;
    }
}

int war_path_find(int x_from, int y_from, int x_to, int y_to, war_path *path)
{
    path->length = 0;
    if (!map_grid_is_inside(x_from, y_from, 1) || !map_grid_is_inside(x_to, y_to, 1)) {
        return 0;
    }
    look_at_towers();
    memset(costs, 0, sizeof(costs));
    memset(heap.positions, 0, sizeof(heap.positions));
    heap.size = 0;
    // from the end to the beginning, so that the directions lead to the end
    int first = map_grid_offset(x_from, y_from);
    int last = map_grid_offset(x_to, y_to);
    costs[last] = 1;
    heap.size = 1;
    place_in_heap(0, last);
    while (heap.size) {
        int tile = take_cheapest();
        if (tile == first) {
            break;
        }
        int cost_of_tile = tile == last ? COST_TILE : get_cost(tile);
        for (int i = 0; i < 8; i++) {
            int next = tile + map_grid_direction_delta(i);
            if (!map_grid_is_valid_offset(next) || (next != first && !get_cost(next))) {
                continue;
            }
            int cost = costs[tile] + cost_of_tile;
            if (costs[next] && costs[next] <= cost) {
                continue;
            }
            costs[next] = cost;
            directions[next] = (int8_t) ((i + 4) % 8);
            if (!heap.positions[next]) {
                heap.size++;
                move_up(heap.size - 1, next);
            } else {
                move_up(heap.positions[next] - 1, next);
            }
        }
    }
    if (!costs[first]) {
        return 0;
    }
    for (int tile = first; tile != last && path->length < WAR_MAX_PATH; ) {
        int direction = directions[tile];
        tile += map_grid_direction_delta(direction);
        x_from += DX[direction];
        y_from += DY[direction];
        path->tiles[path->length++] = (war_path_tile) {
            .x = x_from, .y = y_from, .danger = danger[tile],
            .is_wall = war_is_wall(tile), .is_obstacle = war_path_is_obstacle(tile)
        };
    }
    return path->length;
}

int war_is_wall(int grid_offset)
{
    switch (map_routing_get_destroyable(grid_offset)) {
        case DESTROYABLE_WALL:
        case DESTROYABLE_GATEHOUSE:
            return 1;
        case DESTROYABLE_BUILDING:
            switch (building_get(map_building_at(grid_offset))->type) {
                case BUILDING_TOWER:
                case BUILDING_WATCHTOWER:
                case BUILDING_PALISADE:
                case BUILDING_PALISADE_GATE:
                    return 1;
                default:
                    return 0;
            }
        default:
            return 0;
    }
}
