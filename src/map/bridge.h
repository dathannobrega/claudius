#ifndef MAP_BRIDGE_H
#define MAP_BRIDGE_H

#include "building/type.h"
#include "map/grid.h"

int map_bridge_building_length(void);

int building_type_is_bridge(building_type type);
//technically should be elsewhere, but this is the best place for now, to centralise bridge logic since it's an exemption. 
//similarly to roadblocks, which also have a building_type check in roadblock.c
void map_bridge_reset_building_length(void);

int map_bridge_calculate_length_direction(int x, int y, int *length, int *direction, grid_slice *blocking_tiles);

int map_bridge_get_sprite_id(int index, int length, int direction, int is_ship_bridge);
/** Looks for the bridge that starts at this tile: the one that map_bridge_add() builds */
void map_bridge_find(int x, int y);

/**
 * Adds a bridge to the terrain
 * @param x Map X
 * @param y Map Y
 * @param is_ship_bridge Whether this is a ship bridge or low bridge
 * @return Length of the bridge
 */
int map_bridge_add(int x, int y, int is_ship_bridge);

void map_bridge_remove(int grid_offset, int mark_deleted);

int map_bridge_is_ramp_sprite(int sprite);

int map_bridge_find_start_and_direction(int grid_offset, int *axis, int *axis_direction);

void map_bridge_update_after_rotate(int counter_clockwise);

/**
 * @return The part of a bridge to draw on a tile. The sprite grid already has it, except in an online city: that grid is
 * the same for everyone there, for a camera facing north
 */
int map_bridge_sprite_on_screen(int grid_offset);

void map_bridge_recalculate_buildings_from_sprites(void);

int map_bridge_has_figures(int grid_offset);

int map_is_bridge(int grid_offset);

int map_bridge_height(int grid_offset);

/**
 * @param areas Gets the memory that holds the state of this module, without its backups. At most MAP_MEMORY_MAX_AREAS
 * @return The number of areas
 */
int map_bridge_memory(map_memory_area *areas);

#endif // MAP_BRIDGE_H
