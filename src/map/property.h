#ifndef MAP_PROPERTY_H
#define MAP_PROPERTY_H

#include "core/buffer.h"
#include "map/grid.h"

enum {
    EDGE_X0Y0 = 0,
    EDGE_X1Y0 = 1,
    EDGE_X2Y0 = 2,
    EDGE_X0Y1 = 8,
    EDGE_X1Y1 = 9,
    EDGE_X2Y1 = 10,
    EDGE_X0Y2 = 16,
    EDGE_X1Y2 = 17,
    EDGE_X2Y2 = 18
};

int map_property_is_draw_tile(int grid_offset);
int map_property_is_draw_tile_from_buffer(buffer *edge, int grid_offset);
void map_property_mark_draw_tile(int grid_offset);
void map_property_clear_draw_tile(int grid_offset);

int map_property_is_native_land(int grid_offset);
void map_property_mark_native_land(int grid_offset);
void map_property_clear_all_native_land(void);

int map_property_multi_tile_xy(int grid_offset);
int map_property_multi_tile_x(int grid_offset);
int map_property_multi_tile_y(int grid_offset);
int map_property_is_multi_tile_xy(int grid_offset, int x, int y);
void map_property_set_multi_tile_xy(int grid_offset, int x, int y, int is_draw_tile);
void map_property_clear_multi_tile_xy(int grid_offset);

int map_property_multi_tile_size(int grid_offset);
int map_property_multi_tile_size_from_buffer_8(buffer *bitfields, int grid_offset);
int map_property_multi_tile_size_from_buffer_16(buffer *bitfields, int grid_offset);
void map_property_set_multi_tile_size(int grid_offset, int size);

void map_property_init_alternate_terrain(void);
int map_property_is_alternate_terrain(int grid_offset);

int map_property_is_plaza_earthquake_or_overgrown_garden(int grid_offset);
void map_property_mark_plaza_earthquake_or_overgrown_garden(int grid_offset);
void map_property_clear_plaza_earthquake_or_overgrown_garden(int grid_offset);

int map_property_is_outskirts(int grid_offset);
void map_property_mark_outskirts(int grid_offset);
void map_property_clear_outskirts(int grid_offset);

int map_property_is_constructing(int grid_offset);
void map_property_mark_constructing(int grid_offset);
void map_property_clear_constructing(int grid_offset);

int map_property_is_deleted(int grid_offset);
void map_property_mark_deleted(int grid_offset);
void map_property_clear_deleted(int grid_offset);

void map_property_clear_constructing_and_deleted(void);

int map_property_is_future_earthquake(int grid_offset);
void map_property_mark_future_earthquake(int grid_offset);
void map_property_clear_future_earthquake(int grid_offset);

void map_property_clear(void);

void map_property_backup(void);
void map_property_restore(void);

void map_property_save_state(buffer *bitfields, buffer *edge);
void map_property_load_state(buffer *bitfields, buffer *edge);
void map_property_load_state_u8(buffer *bitfields, buffer *edge);

/**
 * @param areas Gets the memory that holds the state of this module, without its backups. At most MAP_MEMORY_MAX_AREAS
 * @return The number of areas
 */
int map_property_memory(map_memory_area *areas);

/**
 * The grids mix state of the simulation with what is only needed to draw: the draw tile, which depends on the camera,
 * the size and position inside of a multi tile image of terrain, and the marks of what the player is about to build.
 * @return The part of a value of the edge grid that the simulation reads
 */
uint8_t map_property_simulation_edge(uint8_t edge, int is_building);
/** @return The part of a value of the bitfields grid that the simulation reads */
uint16_t map_property_simulation_bits(uint16_t bits, int is_building);

/** Loads only those parts. The grid of buildings must be loaded already */
void map_property_restore_simulation_state(buffer *bitfields, buffer *edge);

#endif // MAP_PROPERTY_H
