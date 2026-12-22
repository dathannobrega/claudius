#include "land_survey.h"

#include "map/data.h"
#include "map/grid.h"
#include "map/terrain.h"
#include "scenario/map.h"

#include <string.h>

#define NUM_TILES (GRID_SIZE * GRID_SIZE)
#define TERRAIN_WITHOUT_ROOM (TERRAIN_ROCK | TERRAIN_WATER | TERRAIN_ELEVATION | TERRAIN_ACCESS_RAMP | \
    TERRAIN_MARSHLAND | TERRAIN_BEACH | TERRAIN_BUILDING)
#define TERRAIN_WITHOUT_WAY (TERRAIN_ROCK | TERRAIN_WATER | TERRAIN_ELEVATION | TERRAIN_MARSHLAND)
#define BUILDING_SIZE 3

enum {
    IS_FREE = 1,
    IS_WALKABLE = 2,
    IS_REACHED = 4,
    FITS_BUILDING = 8
};

static struct {
    uint8_t flags[NUM_TILES];
    int piece[NUM_TILES];
    int queue[NUM_TILES];
} data;

static int is_in_map(int x, int y)
{
    return x >= 0 && y >= 0 && x < map_data.width && y < map_data.height;
}

static void look_at_terrain(land_survey *survey)
{
    memset(data.flags, 0, sizeof(data.flags));
    for (int y = 0; y < map_data.height; y++) {
        for (int x = 0; x < map_data.width; x++) {
            int grid_offset = map_grid_offset(x, y);
            int terrain = map_terrain_get(grid_offset);
            survey->rock += (terrain & TERRAIN_ROCK) != 0;
            survey->water += (terrain & TERRAIN_WATER) != 0;
            survey->raised += (terrain & (TERRAIN_ELEVATION | TERRAIN_ACCESS_RAMP)) != 0;
            if (!(terrain & TERRAIN_WITHOUT_ROOM)) {
                data.flags[grid_offset] |= IS_FREE;
                survey->free++;
            }
            // the bridges that a map already has have a road
            if (!(terrain & TERRAIN_WITHOUT_WAY) || (terrain & (TERRAIN_ROAD | TERRAIN_ACCESS_RAMP))) {
                data.flags[grid_offset] |= IS_WALKABLE;
            }
        }
    }
    for (int y = 0; y + BUILDING_SIZE <= map_data.height; y++) {
        for (int x = 0; x + BUILDING_SIZE <= map_data.width; x++) {
            int fits = 1;
            for (int i = 0; i < BUILDING_SIZE * BUILDING_SIZE && fits; i++) {
                fits = data.flags[map_grid_offset(x + i % BUILDING_SIZE, y + i / BUILDING_SIZE)] & IS_FREE;
            }
            if (fits) {
                data.flags[map_grid_offset(x, y)] |= FITS_BUILDING;
            }
        }
    }
}

/** Visits everything with the flag that is next to each other. @return Number of tiles, which are then in data.queue */
static int fill(int start, int flag, int piece)
{
    static const int DX[] = { 0, 1, 0, -1 };
    static const int DY[] = { -1, 0, 1, 0 };
    int count = 0;
    data.queue[count++] = start;
    data.piece[start] = piece;
    for (int i = 0; i < count; i++) {
        int x = map_grid_offset_to_x(data.queue[i]);
        int y = map_grid_offset_to_y(data.queue[i]);
        for (int direction = 0; direction < 4; direction++) {
            int next_x = x + DX[direction];
            int next_y = y + DY[direction];
            if (!is_in_map(next_x, next_y)) {
                continue;
            }
            int next = map_grid_offset(next_x, next_y);
            if (!data.piece[next] && (data.flags[next] & flag)) {
                data.piece[next] = piece;
                data.queue[count++] = next;
            }
        }
    }
    return count;
}

static void walk_from_entry(land_survey *survey)
{
    map_point entry = scenario_map_entry();
    map_point exit = scenario_map_exit();
    if (!is_in_map(entry.x, entry.y)) {
        return;
    }
    memset(data.piece, 0, sizeof(data.piece));
    int count = fill(map_grid_offset(entry.x, entry.y), IS_WALKABLE, 1);
    for (int i = 0; i < count; i++) {
        data.flags[data.queue[i]] |= IS_REACHED;
    }
    survey->is_exit_reached = is_in_map(exit.x, exit.y) &&
        (data.flags[map_grid_offset(exit.x, exit.y)] & IS_REACHED) != 0;
}

static int measure_room(void)
{
    static uint8_t is_counted[NUM_TILES];
    int largest = 0;
    memset(data.piece, 0, sizeof(data.piece));
    for (int y = 0; y < map_data.height; y++) {
        for (int x = 0; x < map_data.width; x++) {
            int start = map_grid_offset(x, y);
            if (data.piece[start] || (data.flags[start] & (FITS_BUILDING | IS_REACHED)) != (FITS_BUILDING | IS_REACHED)) {
                continue;
            }
            int places = fill(start, FITS_BUILDING, 1);
            int tiles = 0;
            memset(is_counted, 0, sizeof(is_counted));
            for (int i = 0; i < places; i++) {
                for (int j = 0; j < BUILDING_SIZE * BUILDING_SIZE; j++) {
                    int tile = data.queue[i] + map_grid_delta(j % BUILDING_SIZE, j / BUILDING_SIZE);
                    tiles += !is_counted[tile];
                    is_counted[tile] = 1;
                }
            }
            if (tiles > largest) {
                largest = tiles;
            }
        }
    }
    return largest;
}

void land_survey_measure(land_survey *survey, uint8_t *pieces)
{
    memset(survey, 0, sizeof(land_survey));
    survey->size = map_data.width * map_data.height;
    look_at_terrain(survey);
    walk_from_entry(survey);
    survey->main_room = measure_room();

    int main_piece = 0;
    int num_pieces = 0;
    memset(data.piece, 0, sizeof(data.piece));
    for (int y = 0; y < map_data.height; y++) {
        for (int x = 0; x < map_data.width; x++) {
            int start = map_grid_offset(x, y);
            if (data.piece[start] || !(data.flags[start] & IS_FREE)) {
                continue;
            }
            int tiles = fill(start, IS_FREE, ++num_pieces);
            int is_reached = 0;
            for (int i = 0; i < tiles && !is_reached; i++) {
                is_reached = data.flags[data.queue[i]] & IS_REACHED;
            }
            if (tiles >= LAND_SURVEY_MIN_POCKET) {
                survey->pockets++;
                survey->pocket_tiles += tiles;
            }
            if (is_reached && tiles > survey->main_piece) {
                survey->main_piece = tiles;
                main_piece = num_pieces;
            } else if (!is_reached && tiles > survey->second_piece) {
                survey->second_piece = tiles;
            }
        }
    }
    if (survey->main_piece >= LAND_SURVEY_MIN_POCKET) {
        survey->pockets--;
        survey->pocket_tiles -= survey->main_piece;
    }
    for (int i = 0; pieces && i < NUM_TILES; i++) {
        pieces[i] = !data.piece[i] ? LAND_PIECE_NONE : data.piece[i] == main_piece ? LAND_PIECE_MAIN : LAND_PIECE_OTHER;
    }
}
