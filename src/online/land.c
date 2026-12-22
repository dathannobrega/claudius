#include "land.h"

#include "figure/type.h"
#include "map/elevation.h"
#include "map/grid.h"
#include "map/image.h"
#include "map/property.h"
#include "map/random.h"
#include "map/terrain.h"
#include "map/tiles.h"
#include "online/land_survey.h"
#include "scenario/data.h"
#include "scenario/editor.h"
#include "scenario/empire.h"
#include "scenario/map.h"

#include <stdlib.h>
#include <string.h>

#define SIZE 120
#define EDITOR_SIZE_INDEX 4 // 120x120
#define NUM_TILES (SIZE * SIZE)
#define PERMILLE(n) ((n) * NUM_TILES / 1000)

#define FIELD_MAX 4095
#define NOISE_MAX 1023

#define INITIAL_FUNDS 5000
#define START_YEAR -20

#define FORD_LENGTH 13
#define HARBOR_LENGTH 14
#define LAKE_QUAY 8
#define RIVER_RADIUS 4
#define SEA_DEPTH 25
#define SHORE_WITHOUT_ROCK 4
#define ROAD_MARGIN 1
#define ENTRY_MARGIN 7
#define CENTER_RADIUS 24
#define MIN_POCKET 12
#define MIN_PLATEAU 40
#define FAR 9999
#define WILD_DEPTH 40
#define MAX_ATTEMPTS 3
#define NUM_FLAGS 2

typedef enum {
    WATER_LAKE,
    WATER_RIVER,
    WATER_SEA
} water_kind;

/* Numbers are thousandths of the map, unless they say otherwise */
typedef struct {
    const char *name;
    scenario_climate climate;
    water_kind water;
    int lake;
    int num_ponds;
    int raised;     // elevations, with the flat land on top of them
    int rock;
    int num_outcrops; // small rocks near the middle, for the mines of a young city
    int meadow;
    int trees;
    int shrub;
    int num_fishing_points;
} land_kind;

static const land_kind KINDS[] = {
    { "valley", CLIMATE_CENTRAL, WATER_RIVER, 0, 0, 90, 60, 3, 170, 130, 40, 3 },
    { "coast", CLIMATE_CENTRAL, WATER_SEA, 0, 0, 90, 60, 3, 130, 120, 40, 5 },
    { "plain", CLIMATE_CENTRAL, WATER_LAKE, 30, 2, 35, 45, 4, 250, 90, 40, 0 },
    { "hills", CLIMATE_CENTRAL, WATER_LAKE, 18, 1, 300, 90, 4, 100, 150, 50, 0 },
    { "forest", CLIMATE_NORTHERN, WATER_LAKE, 40, 3, 90, 55, 4, 90, 360, 50, 2 },
    { "desert", CLIMATE_DESERT, WATER_LAKE, 24, 0, 140, 95, 5, 70, 30, 40, 0 }
};

#define NUM_KINDS ((int) (sizeof(KINDS) / sizeof(KINDS[0])))

static const struct {
    const char *name;
    scenario_climate climate;
} CLIMATES[] = {
    { "central", CLIMATE_CENTRAL },
    { "northern", CLIMATE_NORTHERN },
    { "desert", CLIMATE_DESERT }
};

#define NUM_CLIMATES ((int) (sizeof(CLIMATES) / sizeof(CLIMATES[0])))

enum {
    IS_WATER = 1,
    IS_ROCK = 2,
    IS_SLOPE = 4,
    IS_RAMP = 8,
    IS_ROAD = 16,
    IS_MEADOW = 32,
    IS_TREE = 64,
    IS_SHRUB = 128
};

#define IS_CLOSED (IS_WATER | IS_ROCK | IS_SLOPE | IS_RAMP)

/* Why a tile has to stay as it is */
enum {
    KEEP_CLEAR = 1,     // no rocks, hills or trees
    KEEP_WALKABLE = 2   // no rocks or hills
};

typedef struct {
    int x;
    int y;
} point;

enum { SALT_RIVER = 1, SALT_SEA, SALT_LAKE, SALT_RAISED, SALT_ROCK, SALT_MEADOW, SALT_TREES, SALT_SHRUB, SALT_ROAD, SALT_TILES };

/* The river always runs from the left to the right and the sea is at the bottom. The finished land is then turned around */
static struct {
    const land_kind *kind;
    uint64_t seed;
    uint64_t random_state;
    int attempts;
    uint8_t tiles[NUM_TILES];
    uint8_t height[NUM_TILES];
    uint8_t keep[NUM_TILES];
    int field[NUM_TILES];
    int water_distance[NUM_TILES];
    int piece[NUM_TILES];
    int previous[NUM_TILES];
    int queue[NUM_TILES];
    int num_pieces;
    int side_wildness[4];
    point center;
    point entry;
    point exit;
    point river_entry;
    point river_exit;
    int num_fishing_points;
    point fishing_points[MAX_FISH_POINTS];
    int num_herds;
    point herds[MAX_HERD_POINTS];
} land;

static const point DIRECTIONS[] = { { 0, -1 }, { 1, 0 }, { 0, 1 }, { -1, 0 } };

static uint64_t mix(uint64_t z)
{
    z = (z ^ (z >> 30)) * 0xbf58476d1ce4e5b9ull;
    z = (z ^ (z >> 27)) * 0x94d049bb133111ebull;
    return z ^ (z >> 31);
}

/** @return From 0 up to and without the limit */
static int next_random(int limit)
{
    return (int) ((mix(land.random_state += 0x9e3779b97f4a7c15ull) >> 33) % (unsigned int) limit);
}

static int random_between(int min, int max)
{
    return min + next_random(max - min + 1);
}

/* A function, because in { random(), random() } every compiler may begin where it likes */
static point random_point(int margin_x, int margin_y)
{
    point p;
    p.x = random_between(margin_x, SIZE - 1 - margin_x);
    p.y = random_between(margin_y, SIZE - 1 - margin_y);
    return p;
}

static int random_at(int salt, int x, int y)
{
    uint64_t position = ((uint64_t) salt << 40) + ((uint64_t) (x + 1024) << 20) + (uint64_t) (y + 1024);
    return (int) (mix(land.seed + position * 0x9e3779b97f4a7c15ull) >> 33);
}

/** @return Value between 0 and NOISE_MAX that changes slowly: hills and valleys as large as the cell */
static int noise(int salt, int x, int y, int cell)
{
    int column = x / cell;
    int row = y / cell;
    int dx = x % cell * 256 / cell;
    int dy = y % cell * 256 / cell;
    dx = dx * dx * (768 - 2 * dx) >> 16;
    dy = dy * dy * (768 - 2 * dy) >> 16;
    int salted = salt * 64 + cell;
    int top = (random_at(salted, column, row) & NOISE_MAX) * (256 - dx) +
        (random_at(salted, column + 1, row) & NOISE_MAX) * dx;
    int bottom = (random_at(salted, column, row + 1) & NOISE_MAX) * (256 - dx) +
        (random_at(salted, column + 1, row + 1) & NOISE_MAX) * dx;
    return (top * (256 - dy) + bottom * dy) >> 16;
}

static int rough_noise(int salt, int x, int y, int cell)
{
    return (4 * noise(salt, x, y, cell) + 2 * noise(salt, x, y, cell / 2) + noise(salt, x, y, cell / 4)) / 7;
}

static int is_inside(int x, int y)
{
    return x >= 0 && y >= 0 && x < SIZE && y < SIZE;
}

static int index_of(int x, int y)
{
    return x + y * SIZE;
}

static int min_of(int a, int b)
{
    return a < b ? a : b;
}

static int max_of(int a, int b)
{
    return a > b ? a : b;
}

static int distance_to_edge(int x, int y)
{
    return min_of(min_of(x, SIZE - 1 - x), min_of(y, SIZE - 1 - y));
}

static int square_root(int n)
{
    int root = 0;
    for (int bit = 1 << 15; bit; bit >>= 1) {
        if ((root + bit) * (root + bit) <= n) {
            root += bit;
        }
    }
    return root;
}

static int distance(point a, int x, int y)
{
    return square_root((a.x - x) * (a.x - x) + (a.y - y) * (a.y - y));
}

/** Every land has a side with mountains and another one that is open */
static void choose_wild_sides(void)
{
    static const int WILDNESS[] = { 30, 20, 12, 5 };
    memcpy(land.side_wildness, WILDNESS, sizeof(WILDNESS));
    for (int i = 3; i > 0; i--) {
        int j = next_random(i + 1);
        int other = land.side_wildness[i];
        land.side_wildness[i] = land.side_wildness[j];
        land.side_wildness[j] = other;
    }
}

/** @return Up to 1200 near the edges of the map, 0 where the city should be */
static int wildness(int x, int y)
{
    int distances[] = { y, SIZE - 1 - x, SIZE - 1 - y, x };
    int highest = 0;
    for (int side = 0; side < 4; side++) {
        if (distances[side] < WILD_DEPTH) {
            highest = max_of(highest, (WILD_DEPTH - distances[side]) * land.side_wildness[side]);
        }
    }
    return highest;
}

static void mark(uint8_t *grid, point center, int radius, int flag)
{
    for (int y = max_of(center.y - radius, 0); y <= min_of(center.y + radius, SIZE - 1); y++) {
        for (int x = max_of(center.x - radius, 0); x <= min_of(center.x + radius, SIZE - 1); x++) {
            if (distance(center, x, y) <= radius) {
                grid[index_of(x, y)] |= flag;
            }
        }
    }
}

static int count_around(const uint8_t *grid, int flags, int x, int y, int radius)
{
    int count = 0;
    for (int dy = -radius; dy <= radius; dy++) {
        for (int dx = -radius; dx <= radius; dx++) {
            if ((dx || dy) && is_inside(x + dx, y + dy) && (grid[index_of(x + dx, y + dy)] & flags)) {
                count++;
            }
        }
    }
    return count;
}

/** Marks the tiles with the highest values of the field. Tiles with a negative value are never marked */
static void mark_highest(uint8_t *grid, int count, int flag)
{
    static int histogram[FIELD_MAX + 1];
    memset(histogram, 0, sizeof(histogram));
    for (int i = 0; i < NUM_TILES; i++) {
        if (land.field[i] >= 0) {
            histogram[land.field[i] = min_of(land.field[i], FIELD_MAX)]++;
        }
    }
    int limit = FIELD_MAX;
    int total = 0;
    while (limit > 0 && total + histogram[limit] <= count) {
        total += histogram[limit--];
    }
    for (int i = 0; i < NUM_TILES; i++) {
        if (land.field[i] > limit) {
            grid[i] |= flag;
        }
    }
}

/** Numbers the pieces of tiles that are next to each other. @return Number of tiles of the largest one */
static int find_pieces(const uint8_t *grid, int closed_flags, int *largest)
{
    int max_tiles = 0;
    land.num_pieces = 0;
    memset(land.piece, 0, sizeof(land.piece));
    for (int start = 0; start < NUM_TILES; start++) {
        if (land.piece[start] || (grid[start] & closed_flags)) {
            continue;
        }
        int count = 0;
        land.piece[start] = ++land.num_pieces;
        land.queue[count++] = start;
        for (int i = 0; i < count; i++) {
            int x = land.queue[i] % SIZE;
            int y = land.queue[i] / SIZE;
            for (int d = 0; d < 4; d++) {
                int next = index_of(x + DIRECTIONS[d].x, y + DIRECTIONS[d].y);
                if (is_inside(x + DIRECTIONS[d].x, y + DIRECTIONS[d].y) && !land.piece[next] &&
                    !(grid[next] & closed_flags)) {
                    land.piece[next] = land.num_pieces;
                    land.queue[count++] = next;
                }
            }
        }
        if (count > max_tiles) {
            max_tiles = count;
            *largest = land.num_pieces;
        }
    }
    return max_tiles;
}

static void measure_distance_to_water(void)
{
    int count = 0;
    for (int i = 0; i < NUM_TILES; i++) {
        land.water_distance[i] = FAR;
        if (land.tiles[i] & IS_WATER) {
            land.water_distance[i] = 0;
            land.queue[count++] = i;
        }
    }
    for (int i = 0; i < count; i++) {
        int x = land.queue[i] % SIZE;
        int y = land.queue[i] / SIZE;
        for (int d = 0; d < 4; d++) {
            int next = index_of(x + DIRECTIONS[d].x, y + DIRECTIONS[d].y);
            if (is_inside(x + DIRECTIONS[d].x, y + DIRECTIONS[d].y) && land.water_distance[next] == FAR) {
                land.water_distance[next] = land.water_distance[land.queue[i]] + 1;
                land.queue[count++] = next;
            }
        }
    }
}

/* Water */

static void dig_river(void)
{
    static int bends[SIZE];
    int middle = random_between(79, 85);
    int ford = random_between(40, SIZE - 40 - FORD_LENGTH);
    int total = 0;
    for (int x = 0; x < SIZE; x++) {
        // the river does not bend at the ford: a bridge needs two straight banks in front of each other
        int position = x < ford ? x : x < ford + FORD_LENGTH ? ford : x - FORD_LENGTH;
        bends[x] = (noise(SALT_RIVER, position, 0, 36) - NOISE_MAX / 2) * 32 / NOISE_MAX +
            (noise(SALT_RIVER, position, 0, 13) - NOISE_MAX / 2) * 10 / NOISE_MAX;
        total += bends[x];
    }
    // both banks are as large as they should be, however the river bends
    middle -= total / SIZE;
    int last_y = 0;
    for (int x = 0; x < SIZE; x++) {
        int y = min_of(middle + bends[x], SIZE - 18);
        for (int step = x ? last_y : y; ; step += step < y ? 1 : -1) {
            point p = { x, step };
            mark(land.tiles, p, RIVER_RADIUS, IS_WATER);
            if (step == y) {
                break;
            }
        }
        last_y = y;
        if (x == ford + FORD_LENGTH / 2) {
            for (int side = -1; side <= 1; side += 2) {
                point end = { x, y + side * (RIVER_RADIUS + 3) };
                mark(land.keep, end, 4, KEEP_CLEAR | KEEP_WALKABLE);
            }
        }
        if (x == 0) {
            land.river_entry.x = x;
            land.river_entry.y = y;
        }
    }
    land.river_exit.x = SIZE - 1;
    land.river_exit.y = last_y;
}

static void flood_coast(void)
{
    int tilt = random_between(-12, 12);
    int harbor = random_between(30, SIZE - 30 - HARBOR_LENGTH);
    for (int x = 0; x < SIZE; x++) {
        // docks need a straight shore, as a bridge does
        int position = x < harbor ? x : x < harbor + HARBOR_LENGTH ? harbor : x - HARBOR_LENGTH;
        int depth = SEA_DEPTH + tilt * (position - SIZE / 2) / (SIZE / 2) +
            (noise(SALT_SEA, position, 0, 30) - NOISE_MAX / 2) * 30 / NOISE_MAX +
            (noise(SALT_SEA, position, 0, 11) - NOISE_MAX / 2) * 10 / NOISE_MAX;
        if (x >= harbor + 3 && x < harbor + HARBOR_LENGTH - 3) {
            point shore = { x, SIZE - 1 - max_of(depth, 8) };
            mark(land.keep, shore, 3, KEEP_CLEAR | KEEP_WALKABLE);
        }
        for (int y = SIZE - max_of(depth, 8); y < SIZE; y++) {
            land.tiles[index_of(x, y)] |= IS_WATER;
        }
    }
    land.river_entry.x = 0;
    land.river_exit.x = SIZE - 1;
    land.river_entry.y = land.river_exit.y = SIZE - 4;
    for (int attempt = 0; attempt < 30; attempt++) {
        point island = random_point(15, 15);
        int radius = random_between(3, 5);
        int around = 2 * (radius + 4) + 1;
        // ships pass between it and the coast, and between it and the edge of the map
        if (count_around(land.tiles, IS_WATER, island.x, island.y, radius + 4) == around * around - 1) {
            for (int i = 0; i < NUM_TILES; i++) {
                int x = i % SIZE;
                int y = i / SIZE;
                if (distance(island, x, y) * 256 + noise(SALT_SEA + 100, x, y, 4) / 2 < radius * 256) {
                    land.tiles[i] &= ~IS_WATER;
                }
            }
        }
    }
}

/** @param quay Distance from the middle to a straight shore, for the wharves */
static void dig_lake(point middle, int count, int quay)
{
    for (int i = 0; i < NUM_TILES; i++) {
        int x = i % SIZE;
        int y = i / SIZE;
        int d = distance(middle, x, y);
        land.field[i] = d > 24 || middle.y - y > quay ? -1 : 2400 - d * 90 + rough_noise(SALT_LAKE, x, y, 14) * 5 / 4;
    }
    mark_highest(land.tiles, count, IS_WATER);
    if (quay < FAR) {
        point shore = { middle.x, middle.y - quay };
        mark(land.keep, shore, 4, KEEP_CLEAR | KEEP_WALKABLE);
    }
}

static void dig_lakes(void)
{
    // around the middle, where the city is going to be
    static const point PLACES[] = { { -38, 0 }, { -30, 28 }, { 0, 38 }, { 30, 28 }, { 38, 0 }, { 30, -28 }, { 0, -38 }, { -30, -28 } };
    int first = next_random(8);
    int count = 0;
    for (int i = 0; i < 8 && count <= land.kind->num_ponds; i++) {
        const point *place = &PLACES[(first + i * 3) % 8];
        point middle = random_point(SIZE / 2 - 4, SIZE / 2 - 4);
        middle.x += place->x;
        middle.y += place->y;
        // at most half of the places are near the entry or the exit
        if (distance(land.entry, middle.x, middle.y) >= 33 && distance(land.exit, middle.x, middle.y) >= 33) {
            dig_lake(middle, count ? random_between(40, 90) : PERMILLE(land.kind->lake),
                land.kind->num_fishing_points && !count ? LAKE_QUAY : FAR);
            count++;
        }
    }
}

/** A shore without single tiles that stick out: docks and wharves need a straight one */
static void smooth_shores(void)
{
    static uint8_t before[NUM_TILES];
    for (int pass = 0; pass < 3; pass++) {
        memcpy(before, land.tiles, sizeof(before));
        for (int i = 0; i < NUM_TILES; i++) {
            int x = i % SIZE;
            int y = i / SIZE;
            if (distance_to_edge(x, y) == 0) {
                continue;
            }
            int around = count_around(before, IS_WATER, x, y, 1);
            if (around >= 5) {
                land.tiles[i] |= IS_WATER;
            } else if (around <= 2) {
                land.tiles[i] &= ~IS_WATER;
            }
        }
    }
}

/* Entry and exit */

static point point_on_side(int side)
{
    point p = random_point(35, 35);
    if (land.kind->water != WATER_LAKE && (side == 1 || side == 3)) {
        p.y = random_between(20, 45); // far from the water
    }
    if (side == 0) {
        p.y = 0;
    } else if (side == 1) {
        p.x = SIZE - 1;
    } else if (side == 2) {
        p.y = SIZE - 1;
    } else {
        p.x = 0;
    }
    return p;
}

static void choose_center(void)
{
    // away from the river and the sea
    int is_at_side = land.kind->water != WATER_LAKE;
    land.center.x = random_between(52, 68);
    land.center.y = land.kind->water == WATER_RIVER ? 38 : is_at_side ? 48 : random_between(55, 65);
}

static void choose_entry_and_exit(void)
{
    // the river and the sea leave no room at the bottom
    int num_sides = land.kind->water == WATER_LAKE ? 4 : 3;
    int entry_side = next_random(num_sides);
    int exit_side = (entry_side + random_between(1, num_sides - 1)) % num_sides;
    if (num_sides == 3) {
        entry_side = (entry_side + 3) % 4;
        exit_side = (exit_side + 3) % 4;
    }
    land.entry = point_on_side(entry_side);
    land.exit = point_on_side(exit_side);
}

/** Whoever comes in must reach the city: no wall of hills in between */
static void keep_ways_open(void)
{
    const point *ends[] = { &land.entry, &land.exit };
    for (int i = 0; i < 2; i++) {
        mark(land.keep, *ends[i], ENTRY_MARGIN, KEEP_WALKABLE);
        mark(land.keep, *ends[i], 3, KEEP_CLEAR);
    }
    mark(land.keep, land.center, CENTER_RADIUS, KEEP_WALKABLE);
    for (int i = 0; i < 2; i++) {
        for (int step = 0; step <= SIZE; step++) {
            point p = {
                ends[i]->x + (land.center.x - ends[i]->x) * step / SIZE,
                ends[i]->y + (land.center.y - ends[i]->y) * step / SIZE
            };
            mark(land.keep, p, 4, KEEP_WALKABLE);
        }
    }
}

/* Elevations */

static void smooth_mask(uint8_t *mask)
{
    static uint8_t before[NUM_TILES];
    for (int pass = 0; pass < 4; pass++) {
        memcpy(before, mask, sizeof(before));
        for (int i = 0; i < NUM_TILES; i++) {
            int around = 0;
            for (int dy = -1; dy <= 1; dy++) {
                for (int dx = -1; dx <= 1; dx++) {
                    int x = i % SIZE + dx;
                    int y = i / SIZE + dy;
                    around += before[is_inside(x, y) ? index_of(x, y) : i] != 0;
                }
            }
            mask[i] = around >= 5;
        }
    }
}

static int has_lower_neighbor(int i)
{
    for (int dy = -1; dy <= 1; dy++) {
        for (int dx = -1; dx <= 1; dx++) {
            int x = i % SIZE + dx;
            int y = i / SIZE + dy;
            if (is_inside(x, y) && land.height[index_of(x, y)] < land.height[i]) {
                return 1;
            }
        }
    }
    return 0;
}

static void find_slopes(void)
{
    for (int i = 0; i < NUM_TILES; i++) {
        land.tiles[i] &= ~(IS_SLOPE | IS_RAMP);
        if (land.height[i] && has_lower_neighbor(i)) {
            land.tiles[i] |= IS_SLOPE;
        }
    }
}

static void raise_land(int amount)
{
    static uint8_t mask[NUM_TILES];
    static uint8_t upper[NUM_TILES];
    memset(land.height, 0, sizeof(land.height));
    if (!amount) {
        return;
    }
    for (int i = 0; i < NUM_TILES; i++) {
        int x = i % SIZE;
        int y = i / SIZE;
        int is_kept = (land.keep[i] & KEEP_WALKABLE) || land.water_distance[i] < 6;
        land.field[i] = is_kept ? -1 : 2 * noise(SALT_RAISED, x, y, 26) + noise(SALT_RAISED, x, y, 13) / 2 + wildness(x, y);
    }
    memset(mask, 0, sizeof(mask));
    mark_highest(mask, amount, 1);
    smooth_mask(mask);

    // what is too small for a flat top looks like a mistake
    int largest;
    for (int i = 0; i < NUM_TILES; i++) {
        upper[i] = !mask[i];
    }
    find_pieces(upper, 1, &largest);
    static int count[NUM_TILES + 1];
    memset(count, 0, sizeof(count));
    for (int i = 0; i < NUM_TILES; i++) {
        count[land.piece[i]]++;
    }
    for (int i = 0; i < NUM_TILES; i++) {
        land.height[i] = mask[i] && count[land.piece[i]] >= 2 * MIN_PLATEAU;
    }

    // a second level where the first one is wide enough
    for (int i = 0; i < NUM_TILES; i++) {
        int x = i % SIZE;
        int y = i / SIZE;
        upper[i] = land.height[i] && noise(SALT_RAISED + 100, x, y, 16) > NOISE_MAX / 2;
        for (int dy = -5; dy <= 5 && upper[i]; dy++) {
            for (int dx = -5; dx <= 5; dx++) {
                if (is_inside(x + dx, y + dy) && !land.height[index_of(x + dx, y + dy)]) {
                    upper[i] = 0;
                }
            }
        }
    }
    smooth_mask(upper);
    for (int i = 0; i < NUM_TILES; i++) {
        land.height[i] += land.height[i] && upper[i];
    }
}

/**
 * A ramp covers the slope and the tile in front of it, two tiles wide
 * @param x Tile of the slope
 * @param d Direction in which it goes up
 */
static int can_place_ramp(int x, int y, int d)
{
    const point up = DIRECTIONS[d];
    const point side = { up.y ? 1 : 0, up.y ? 0 : 1 };
    int height = is_inside(x, y) ? land.height[index_of(x, y)] : 0;
    for (int i = -1; i <= 2; i++) {
        // from two tiles in front of it to two tiles on top of it
        for (int j = -2; j <= 2; j++) {
            int tile_x = x + i * side.x + j * up.x;
            int tile_y = y + i * side.y + j * up.y;
            if (!is_inside(tile_x, tile_y) || distance_to_edge(tile_x, tile_y) == 0) {
                return 0;
            }
            int tile = index_of(tile_x, tile_y);
            int is_slope = (land.tiles[tile] & IS_SLOPE) != 0;
            if ((land.tiles[tile] & (IS_WATER | IS_RAMP)) || is_slope != (j == 0) ||
                land.height[tile] != (j < 0 ? height - 1 : height)) {
                return 0;
            }
        }
    }
    return 1;
}

static void place_ramp(int x, int y, int d)
{
    const point up = DIRECTIONS[d];
    const point side = { up.y ? 1 : 0, up.y ? 0 : 1 };
    for (int i = 0; i < 2; i++) {
        for (int j = -1; j <= 0; j++) {
            land.tiles[index_of(x + i * side.x + j * up.x, y + i * side.y + j * up.y)] |= IS_RAMP;
        }
        for (int j = -4; j <= 3; j++) {
            point p = { x + i * side.x + j * up.x, y + i * side.y + j * up.y };
            mark(land.keep, p, 1, KEEP_CLEAR | KEEP_WALKABLE);
        }
    }
}

/** Two ways up to each flat top, as far from each other as they can be. A top without any is left to the rocks */
static void place_ramps(void)
{
    static int num_tiles[NUM_TILES + 1];
    static int top[NUM_TILES];
    int largest;
    find_pieces(land.tiles, IS_CLOSED, &largest);
    int num_tops = land.num_pieces;
    memcpy(top, land.piece, sizeof(top));
    memset(num_tiles, 0, sizeof(num_tiles));
    for (int i = 0; i < NUM_TILES; i++) {
        num_tiles[top[i]] += land.height[i] > 0;
    }
    for (int piece = 1; piece <= num_tops; piece++) {
        if (num_tiles[piece] < MIN_PLATEAU) {
            continue;
        }
        point first = land.center;
        for (int ramp = 0; ramp < 2; ramp++) {
            int best = -1;
            int best_direction = 0;
            int best_score = 0;
            for (int i = 0; i < NUM_TILES; i++) {
                if (!(land.tiles[i] & IS_SLOPE)) {
                    continue;
                }
                int x = i % SIZE;
                int y = i / SIZE;
                // the first one towards the city, the other one away from it
                int score = ramp ? distance(first, x, y) : 2 * SIZE - distance(first, x, y);
                if (score <= best_score || (ramp && score < 15)) {
                    continue;
                }
                for (int d = 0; d < 4; d++) {
                    int top_x = x + DIRECTIONS[d].x;
                    int top_y = y + DIRECTIONS[d].y;
                    if (is_inside(top_x, top_y) && top[index_of(top_x, top_y)] == piece &&
                        land.height[index_of(top_x, top_y)] == land.height[i] && can_place_ramp(x, y, d)) {
                        best = i;
                        best_direction = d;
                        best_score = score;
                    }
                }
            }
            if (best < 0) {
                break;
            }
            place_ramp(best % SIZE, best / SIZE, best_direction);
            first.x = best % SIZE;
            first.y = best / SIZE;
        }
    }
}

/* Rocks */

static void place_rocks(int amount, int num_outcrops)
{
    for (int i = 0; i < NUM_TILES; i++) {
        int x = i % SIZE;
        int y = i / SIZE;
        int is_kept = (land.tiles[i] & IS_CLOSED) || land.keep[i] || land.water_distance[i] <= SHORE_WITHOUT_ROCK;
        land.field[i] = is_kept ? -1 : 2 * rough_noise(SALT_ROCK, x, y, 16) + wildness(x, y);
    }
    mark_highest(land.tiles, amount, IS_ROCK);

    point placed[8];
    int count = 0;
    for (int attempt = 0; attempt < 60 && count < num_outcrops; attempt++) {
        point p = random_point(22, 22);
        int is_good = distance(land.center, p.x, p.y) >= 17 && land.water_distance[index_of(p.x, p.y)] > 7;
        for (int i = 0; i < count && is_good; i++) {
            is_good = distance(placed[i], p.x, p.y) >= 25; // never a chain
        }
        if (!is_good || count_around(land.tiles, IS_CLOSED, p.x, p.y, 5)) {
            continue;
        }
        int radius = random_between(3, 5);
        for (int y = p.y - 5; y <= p.y + 5; y++) {
            for (int x = p.x - 5; x <= p.x + 5; x++) {
                int i = index_of(x, y);
                if (distance(p, x, y) * 256 + noise(SALT_ROCK + 100, x, y, 4) * 3 / 4 < radius * 256 &&
                    !(land.keep[i] & KEEP_CLEAR)) {
                    land.tiles[i] |= IS_ROCK;
                }
            }
        }
        placed[count++] = p;
    }

    // single rocks here and there are only in the way
    for (int i = 0; i < NUM_TILES; i++) {
        if ((land.tiles[i] & IS_ROCK) && count_around(land.tiles, IS_ROCK, i % SIZE, i / SIZE, 1) <= 1) {
            land.tiles[i] &= ~IS_ROCK;
        }
    }
}

static void remove_rocks_around(int x, int y, int radius)
{
    for (int dy = -radius; dy <= radius; dy++) {
        for (int dx = -radius; dx <= radius; dx++) {
            if (is_inside(x + dx, y + dy)) {
                land.tiles[index_of(x + dx, y + dy)] &= ~IS_ROCK;
            }
        }
    }
}

/** Opens a way through the rocks from a pocket of land to the piece it belongs to */
static void open_pocket(int pocket, int piece)
{
    int count = 0;
    memset(land.previous, -1, sizeof(land.previous));
    for (int i = 0; i < NUM_TILES; i++) {
        if (land.piece[i] == pocket) {
            land.previous[i] = i;
            land.queue[count++] = i;
        }
    }
    for (int i = 0; i < count; i++) {
        int tile = land.queue[i];
        if (land.piece[tile] == piece) {
            while (land.previous[tile] != tile) {
                remove_rocks_around(tile % SIZE, tile / SIZE, 1);
                tile = land.previous[tile];
            }
            return;
        }
        for (int d = 0; d < 4; d++) {
            int x = tile % SIZE + DIRECTIONS[d].x;
            int y = tile / SIZE + DIRECTIONS[d].y;
            if (is_inside(x, y) && land.previous[index_of(x, y)] < 0 &&
                !(land.tiles[index_of(x, y)] & (IS_CLOSED & ~IS_ROCK))) {
                land.previous[index_of(x, y)] = tile;
                land.queue[count++] = index_of(x, y);
            }
        }
    }
}

/** Rocks never cut the land into pieces: water and slopes may, because there are bridges and ramps */
static void join_pockets(void)
{
    static int region[NUM_TILES];
    static int num_tiles[NUM_TILES + 1];
    static int main_piece[NUM_TILES + 1];
    int largest;
    find_pieces(land.tiles, IS_CLOSED & ~IS_ROCK, &largest);
    int num_regions = land.num_pieces;
    memcpy(region, land.piece, sizeof(region));
    find_pieces(land.tiles, IS_CLOSED, &largest);
    memset(num_tiles, 0, sizeof(num_tiles));
    memset(main_piece, 0, (num_regions + 1) * sizeof(int));
    for (int i = 0; i < NUM_TILES; i++) {
        num_tiles[land.piece[i]]++;
    }
    for (int i = 0; i < NUM_TILES; i++) {
        int piece = land.piece[i];
        if (piece && (!main_piece[region[i]] || num_tiles[piece] > num_tiles[main_piece[region[i]]])) {
            main_piece[region[i]] = piece;
        }
    }
    for (int i = 0; i < NUM_TILES; i++) {
        int piece = land.piece[i];
        if (!piece || main_piece[region[i]] == piece || !num_tiles[piece]) {
            continue;
        }
        if (num_tiles[piece] >= MIN_POCKET) {
            open_pocket(piece, main_piece[region[i]]);
        } else {
            for (int j = i; j < NUM_TILES; j++) {
                land.tiles[j] |= land.piece[j] == piece ? IS_ROCK : 0;
            }
        }
        num_tiles[piece] = 0;
    }
}

/* Road: the cheapest way, where every turn has a price */

#define NUM_STATES (4 * NUM_TILES)

static struct {
    int heap[NUM_STATES];
    int size;
    int position[NUM_STATES];
    int cost[NUM_STATES];
    int previous[NUM_STATES];
} way;

static int is_before(int a, int b)
{
    return way.cost[a] < way.cost[b] || (way.cost[a] == way.cost[b] && a < b);
}

static void put_in_heap(int position, int state)
{
    way.heap[position] = state;
    way.position[state] = position;
}

static void move_up(int state)
{
    int position = way.position[state];
    while (position && is_before(state, way.heap[(position - 1) / 2])) {
        put_in_heap(position, way.heap[(position - 1) / 2]);
        position = (position - 1) / 2;
    }
    put_in_heap(position, state);
}

static int take_first(void)
{
    int first = way.heap[0];
    way.position[first] = -1;
    int last = way.heap[--way.size];
    if (way.size) {
        int position = 0;
        while (1) {
            int child = 2 * position + 1;
            if (child >= way.size) {
                break;
            }
            if (child + 1 < way.size && is_before(way.heap[child + 1], way.heap[child])) {
                child++;
            }
            if (!is_before(way.heap[child], last)) {
                break;
            }
            put_in_heap(position, way.heap[child]);
            position = child;
        }
        put_in_heap(position, last);
    }
    return first;
}

static int cost_of_road(int tile, int is_turn)
{
    if (land.tiles[tile] & (IS_WATER | IS_SLOPE | IS_RAMP)) {
        return -1;
    }
    if (land.tiles[tile] & IS_ROAD) {
        return is_turn ? 4 : 1;
    }
    int x = tile % SIZE;
    int y = tile / SIZE;
    return 8 + noise(SALT_ROAD, x, y, 9) / 96 + (is_turn ? 14 : 0) + (land.tiles[tile] & IS_ROCK ? 60 : 0) +
        (land.water_distance[tile] < 4 ? 20 : 0) + 8 * count_around(land.tiles, IS_ROAD, x, y, 1) + (distance_to_edge(x, y) < 3 ? 20 : 0);
}

static void reach(int state, int cost, int previous)
{
    if (way.cost[state] <= cost) {
        return;
    }
    if (way.position[state] < 0) {
        way.position[state] = way.size++;
    }
    way.cost[state] = cost;
    way.previous[state] = previous;
    move_up(state);
}

static int lay_road(point from, point to)
{
    way.size = 0;
    for (int i = 0; i < NUM_STATES; i++) {
        way.cost[i] = 1 << 30;
        way.position[i] = -1;
    }
    for (int d = 0; d < 4; d++) {
        reach(4 * index_of(from.x, from.y) + d, 0, -1);
    }
    while (way.size) {
        int state = take_first();
        int tile = state / 4;
        if (tile == index_of(to.x, to.y)) {
            for (; state >= 0; state = way.previous[state]) {
                land.tiles[state / 4] |= IS_ROAD;
            }
            return 1;
        }
        for (int d = 0; d < 4; d++) {
            int x = tile % SIZE + DIRECTIONS[d].x;
            int y = tile / SIZE + DIRECTIONS[d].y;
            int cost = is_inside(x, y) ? cost_of_road(index_of(x, y), d != state % 4) : -1;
            if (cost >= 0) {
                reach(4 * index_of(x, y) + d, way.cost[state] + cost, state);
            }
        }
    }
    return 0;
}

static void remove_dead_ends(void)
{
    const int entry = index_of(land.entry.x, land.entry.y);
    const int exit = index_of(land.exit.x, land.exit.y);
    for (int i = 0; i < NUM_TILES; i++) {
        int tile = i;
        while (tile >= 0 && (land.tiles[tile] & IS_ROAD) && tile != entry && tile != exit) {
            int count = 0;
            int next = -1;
            for (int d = 0; d < 4; d++) {
                int x = tile % SIZE + DIRECTIONS[d].x;
                int y = tile / SIZE + DIRECTIONS[d].y;
                if (is_inside(x, y) && (land.tiles[index_of(x, y)] & IS_ROAD)) {
                    count++;
                    next = index_of(x, y);
                }
            }
            if (count > 1) {
                break;
            }
            land.tiles[tile] &= ~IS_ROAD;
            tile = next;
        }
    }
}

static int lay_roads(void)
{
    if (!lay_road(land.entry, land.center) || !lay_road(land.center, land.exit)) {
        return 0;
    }
    remove_dead_ends();
    for (int i = 0; i < NUM_TILES; i++) {
        if (land.tiles[i] & IS_ROAD) {
            point p = { i % SIZE, i / SIZE };
            remove_rocks_around(p.x, p.y, ROAD_MARGIN + 1);
            mark(land.keep, p, ROAD_MARGIN, KEEP_CLEAR);
        }
    }
    return 1;
}

/* Plants */

static void place_plants(void)
{
    int taken = IS_CLOSED | IS_ROAD;
    int city_piece;
    find_pieces(land.tiles, IS_CLOSED, &city_piece);
    city_piece = land.piece[index_of(land.entry.x, land.entry.y)];
    for (int i = 0; i < NUM_TILES; i++) {
        int x = i % SIZE;
        int y = i / SIZE;
        int is_free = !(land.tiles[i] & taken) && land.piece[i] == city_piece && !(land.keep[i] & KEEP_CLEAR);
        land.field[i] = is_free ? 1200 + 2 * rough_noise(SALT_MEADOW, x, y, 18) - 25 * min_of(land.water_distance[i], 40) -
            wildness(x, y) / 2 : -1;
    }
    mark_highest(land.tiles, PERMILLE(land.kind->meadow), IS_MEADOW);

    for (int i = 0; i < NUM_TILES; i++) {
        int x = i % SIZE;
        int y = i / SIZE;
        int is_free = !(land.tiles[i] & (taken | IS_MEADOW)) && !(land.keep[i] & KEEP_CLEAR);
        int middle = distance(land.center, x, y);
        land.field[i] = is_free ? 600 + 2 * rough_noise(SALT_TREES, x, y, 13) + wildness(x, y) / 2 + random_at(SALT_TREES, x, y) % 250 -
            (middle < 14 ? 40 * (14 - middle) : 0) : -1;
    }
    mark_highest(land.tiles, PERMILLE(land.kind->trees), IS_TREE);

    for (int i = 0; i < NUM_TILES; i++) {
        int x = i % SIZE;
        int y = i / SIZE;
        int is_free = !(land.tiles[i] & (taken | IS_MEADOW | IS_TREE)) && !(land.keep[i] & KEEP_CLEAR);
        land.field[i] = is_free ? noise(SALT_SHRUB, x, y, 7) + random_at(SALT_SHRUB, x, y) % 700 : -1;
    }
    mark_highest(land.tiles, PERMILLE(land.kind->shrub), IS_SHRUB);
}

/* Animals */

static void place_fishing_points(void)
{
    if (!land.kind->num_fishing_points) {
        return;
    }
    // of the largest water, in case there are ponds
    static uint8_t is_land[NUM_TILES];
    int water;
    for (int i = 0; i < NUM_TILES; i++) {
        is_land[i] = !(land.tiles[i] & IS_WATER);
    }
    find_pieces(is_land, 1, &water);
    for (int attempt = 0; attempt < 4000 && land.num_fishing_points < land.kind->num_fishing_points; attempt++) {
        point p = random_point(4, 4);
        int is_good = land.piece[index_of(p.x, p.y)] == water && count_around(land.tiles, IS_WATER, p.x, p.y, 2) == 24;
        for (int i = 0; i < land.num_fishing_points && is_good; i++) {
            is_good = distance(land.fishing_points[i], p.x, p.y) >= (attempt < 2000 ? 18 : 6);
        }
        if (is_good) {
            land.fishing_points[land.num_fishing_points++] = p;
        }
    }
}

static void place_herds(void)
{
    // wolves are enough of a problem in one place
    int wanted = scenario.climate == CLIMATE_NORTHERN ? 1 : 2;
    int largest;
    find_pieces(land.tiles, IS_CLOSED, &largest);
    int city_piece = land.piece[index_of(land.entry.x, land.entry.y)];
    for (int attempt = 0; attempt < 1000 && land.num_herds < wanted; attempt++) {
        point p = random_point(8, 8);
        int is_good = land.piece[index_of(p.x, p.y)] == city_piece && distance(land.center, p.x, p.y) >= 30 &&
            distance(land.entry, p.x, p.y) >= 20 && distance(land.exit, p.x, p.y) >= 20 &&
            !count_around(land.tiles, IS_CLOSED | IS_ROAD | IS_TREE, p.x, p.y, 2);
        for (int i = 0; i < land.num_herds && is_good; i++) {
            is_good = distance(land.herds[i], p.x, p.y) >= 40;
        }
        if (is_good) {
            land.herds[land.num_herds++] = p;
        }
    }
}

/* The land on the map */

static void shape_land(int attempt)
{
    const land_kind *kind = land.kind;
    memset(land.tiles, 0, sizeof(land.tiles));
    memset(land.keep, 0, sizeof(land.keep));
    land.num_fishing_points = 0;
    land.num_herds = 0;
    land.random_state = land.seed;
    choose_wild_sides();
    choose_center();
    choose_entry_and_exit();
    if (kind->water == WATER_RIVER) {
        dig_river();
    } else if (kind->water == WATER_SEA) {
        flood_coast();
    } else {
        dig_lakes();
    }
    smooth_shores();
    keep_ways_open();
    measure_distance_to_water();
    // with every attempt there is less in the way, and with the last one next to nothing
    raise_land(attempt < MAX_ATTEMPTS - 1 ? PERMILLE(kind->raised) >> attempt : 0);
    find_slopes();
    place_ramps();
    place_rocks(attempt < MAX_ATTEMPTS - 1 ? PERMILLE(kind->rock) >> attempt : PERMILLE(10), kind->num_outcrops);
    join_pockets();
    lay_roads();
    place_plants();
    place_fishing_points();
    place_herds();
}

static point turn_around(point p, int turn)
{
    point result = { turn & 1 ? SIZE - 1 - p.x : p.x, turn & 2 ? SIZE - 1 - p.y : p.y };
    if (turn & 4) {
        point swapped = { result.y, result.x };
        return swapped;
    }
    return result;
}

static map_point to_map(point p, int turn)
{
    p = turn_around(p, turn);
    map_point result = { p.x, p.y };
    return result;
}

static uint32_t terrain_of(int tiles)
{
    uint32_t terrain = 0;
    terrain |= tiles & IS_WATER ? TERRAIN_WATER : 0;
    terrain |= tiles & IS_ROCK ? TERRAIN_ROCK : 0;
    terrain |= tiles & IS_SLOPE ? TERRAIN_ELEVATION : 0;
    terrain |= tiles & IS_RAMP ? TERRAIN_ACCESS_RAMP : 0;
    terrain |= tiles & IS_ROAD ? TERRAIN_ROAD : 0;
    terrain |= tiles & IS_MEADOW ? TERRAIN_MEADOW : 0;
    terrain |= tiles & IS_TREE ? TERRAIN_TREE : 0;
    terrain |= tiles & IS_SHRUB ? TERRAIN_SHRUB : 0;
    return terrain;
}

static void write_to_map(void)
{
    int turn = random_at(SALT_TILES, -1, -1) % 8;
    map_terrain_clear();
    map_elevation_clear();
    map_image_clear();
    map_property_clear();
    map_grid_init(SIZE, SIZE, scenario.map.grid_start, scenario.map.grid_border_size);
    map_terrain_init_outside_map();
    map_image_init_edges();
    for (int y = 0; y < GRID_SIZE; y++) {
        for (int x = 0; x < GRID_SIZE; x++) {
            map_random_set(x + y * GRID_SIZE, random_at(SALT_TILES, x, y) & 0xff);
        }
    }
    for (int i = 0; i < NUM_TILES; i++) {
        point p = { i % SIZE, i / SIZE };
        p = turn_around(p, turn);
        int grid_offset = map_grid_offset(p.x, p.y);
        map_terrain_set(grid_offset, terrain_of(land.tiles[i]));
        map_elevation_set(grid_offset, land.height[i]);
        // as in every map: the engine never marks the tiles of the flags beside the road, which would be black
        map_property_mark_draw_tile(grid_offset);
    }
    map_property_init_alternate_terrain();
    // the rest of the images are updated when a scenario starts
    map_tiles_update_region_trees(0, 0, SIZE - 1, SIZE - 1);
    map_tiles_update_region_shrub(0, 0, SIZE - 1, SIZE - 1);
    map_terrain_mark_original_trees();

    scenario.entry_point = to_map(land.entry, turn);
    scenario.exit_point = to_map(land.exit, turn);
    for (int i = 0; i < land.num_fishing_points; i++) {
        scenario.fishing_points[i] = to_map(land.fishing_points[i], turn);
    }
    for (int i = 0; i < land.num_herds; i++) {
        scenario.herd_points[i] = to_map(land.herds[i], turn);
    }
    if (land.kind->water != WATER_LAKE) {
        int is_reversed = next_random(2);
        scenario.river_entry_point = to_map(is_reversed ? land.river_exit : land.river_entry, turn);
        scenario.river_exit_point = to_map(is_reversed ? land.river_entry : land.river_exit, turn);
        scenario.flotsam_enabled = 1;
    }
}

static void prepare_scenario(scenario_climate climate)
{
    scenario_editor_create(EDITOR_SIZE_INDEX);
    // these are in the language of the player
    memset(scenario.brief_description, 0, sizeof(scenario.brief_description));
    memset(scenario.briefing, 0, sizeof(scenario.briefing));
    scenario.climate = climate;
    scenario.initial_funds = INITIAL_FUNDS;
    scenario.start_year = START_YEAR;
    scenario.enemy_id = climate == CLIMATE_NORTHERN ? ENEMY_4_GOTH : climate == CLIMATE_DESERT ? ENEMY_9_EGYPTIAN : ENEMY_2_GAUL;
    // without the files of the original game there is no other
    scenario.empire.id = SCENARIO_CUSTOM_EMPIRE;
}

static int is_good(void)
{
    land_survey survey;
    land_survey_measure(&survey, 0);
    survey.main_piece -= NUM_FLAGS; // which come later
    return survey.is_exit_reached && 100 * survey.main_piece >= LAND_MIN_MAIN_PERCENT * survey.size &&
        (land.kind->water != WATER_RIVER || 100 * survey.second_piece >= LAND_MIN_BANK_PERCENT * survey.size);
}

static const land_kind *find_kind(const char *name, scenario_climate *climate)
{
    size_t prefix = strlen(LAND_PREFIX);
    if (!name || strncmp(name, LAND_PREFIX, prefix) != 0) {
        return 0;
    }
    name += prefix;
    for (int i = 0; i < NUM_KINDS; i++) {
        size_t length = strlen(KINDS[i].name);
        if (strncmp(name, KINDS[i].name, length) != 0) {
            continue;
        }
        *climate = KINDS[i].climate;
        if (!name[length]) {
            return &KINDS[i];
        }
        for (int j = 0; name[length] == '-' && j < NUM_CLIMATES; j++) {
            if (strcmp(name + length + 1, CLIMATES[j].name) == 0) {
                *climate = CLIMATES[j].climate;
                return &KINDS[i];
            }
        }
    }
    return 0;
}

int land_is_known(const char *name)
{
    scenario_climate climate;
    return find_kind(name, &climate) != 0;
}

const char *land_kind_name(int index)
{
    return index >= 0 && index < NUM_KINDS ? KINDS[index].name : 0;
}

int land_generate(const char *name, uint32_t seed)
{
    scenario_climate climate;
    land.kind = find_kind(name, &climate);
    if (!land.kind) {
        return 0;
    }
    // the climate changes how a land looks and lives, not its shape
    land.seed = mix(((uint64_t) (land.kind - KINDS + 1) << 32) + seed);
    for (land.attempts = 1; ; land.attempts++) {
        prepare_scenario(climate);
        shape_land(land.attempts - 1);
        write_to_map();
        if (land.attempts == MAX_ATTEMPTS || is_good()) {
            return 1;
        }
    }
}

int land_last_attempts(void)
{
    return land.attempts;
}
