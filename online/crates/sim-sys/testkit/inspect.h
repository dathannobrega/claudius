#ifndef TESTKIT_INSPECT_H
#define TESTKIT_INSPECT_H

#include <stdint.h>

/**
 * @file
 * What the tests of the commands need to see of a city, and the part of the user interface that builds. Mirrored in
 * src/inspect.rs. Only compiled with the cargo feature `testkit`.
 */

#define INSPECT_MAX_RESOURCES 32

typedef struct {
    int32_t id; /**< Of the main part, 0 if there is no building */
    int32_t type;
    int32_t state;
    int32_t x;
    int32_t y;
    int32_t size;
    int32_t grid_offset;
    int32_t num_workers;
    int32_t house_population;
    int32_t house_level;
    int32_t formation_id;
    int32_t resources[INSPECT_MAX_RESOURCES];
} inspect_building;

typedef struct {
    int32_t width;
    int32_t height;
    int32_t start_offset;
    int32_t entry_x;
    int32_t entry_y;
    int32_t exit_x;
    int32_t exit_y;
} inspect_map;

void inspect_get_map(inspect_map *map);

/** @return The terrain flags of the tile (map/terrain.h), 0xffffffff outside of the map */
uint32_t inspect_terrain(int x, int y);

/** @return 0 if there is no building with this id. The parts of a big building are not listed, only the main one */
int inspect_get_building(int id, inspect_building *building);

int inspect_building_at(int x, int y);

int inspect_building_count(void);

/** Everything that is worth money: treasury and savings of the governor */
int64_t inspect_denarii(void);

/** Units of every resource in all the buildings and carried by all the figures */
void inspect_goods(int64_t *goods);

/** A setting of the city, see the table in inspect.c. -1 if there is none with this name */
int inspect_value(const char *name);

/** Shows the preview of a construction, as when the player drags the mouse without releasing it */
void inspect_show_preview(int type, int x_start, int y_start, int x_end, int y_end, int rotation);

/** What the client does before it draws a frame */
void inspect_refresh_preview(void);

/** What the client does to draw how the walkers of a building would move */
void inspect_show_roamers(int building_type);

void inspect_hide_preview(void);

/** Releases the mouse. @return The number of arguments of the command that was sent, 0 if there was none. It is not applied */
int inspect_release_mouse(uint16_t *type, int32_t *args);

/** Turns the camera, not the map */
void inspect_rotate_camera(int quarter_turns);

/** The tile under the mouse when the northern corner of a building of this size is at x, y */
void inspect_tile_under_mouse(int building_size, int *x, int *y);

/**
 * What a city would only have after years: finished monuments, workers, legions with soldiers, all kinds of goods, savings,
 * trade routes, the emperor asking for goods and for soldiers. Not a command: only to have something to try the commands on
 */
void inspect_make_prosperous(void);

/** Every building gets all its workers, until the city calculates them again at the end of the day */
void inspect_employ(void);

/** The building falls down and leaves rubble that can be repaired */
void inspect_collapse(int building_id);

/** Copies the settings of a building and pastes them on another one. @return As inspect_release_mouse() */
int inspect_copy_settings(int from_id, int to_id, uint16_t *type, int32_t *args);

/** Where a city can work with what the land has. Places may cover each other */
typedef struct {
    int32_t farms;
    int32_t mines;
    int32_t clay_pits;
    int32_t lumber_yards;
    int32_t docks;      /**< with a way by water from the river entry */
    int32_t fishing_points;
    int32_t wharves;    /**< with a way by water to each one of the fishing points */
    int32_t bridges;    /**< from the main piece of land to another one that is large enough */
    int32_t shortest_bridge;
    int32_t is_river_open; /**< for ships, from the entry to the exit */
} inspect_land_uses;

void inspect_get_land_uses(inspect_land_uses *uses);

#endif // TESTKIT_INSPECT_H
