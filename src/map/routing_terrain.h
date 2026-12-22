#ifndef MAP_ROUTING_TERRAIN_H
#define MAP_ROUTING_TERRAIN_H

#include "map/grid.h"

void map_routing_update_all(void);
void map_routing_update_land(void);
void map_routing_update_land_citizen(void);
void map_routing_update_water(void);
void map_routing_update_walls(void);

int map_routing_is_wall_passable(int grid_offset);
int map_routing_wall_tile_in_radius(int x, int y, int radius, int *x_wall, int *y_wall);

int map_routing_citizen_is_passable(int grid_offset);
int map_routing_citizen_is_road(int grid_offset);
int map_routing_citizen_is_highway(int grid_offset);
int map_routing_citizen_is_passable_terrain(int grid_offset);
int map_routing_is_gate_transformable(int grid_offset);
int map_routing_noncitizen_is_passable(int grid_offset);
int map_routing_is_destroyable(int grid_offset);

enum {
    DESTROYABLE_BUILDING,
    DESTROYABLE_AQUEDUCT_GARDEN,
    DESTROYABLE_WALL,
    DESTROYABLE_GATEHOUSE,
    DESTROYABLE_NONE,
};
int map_routing_get_destroyable(int grid_offset);

/**
 * @param areas Gets the memory that holds the state of this module, without its backups. At most MAP_MEMORY_MAX_AREAS
 * @return The number of areas
 */
int map_routing_terrain_memory(map_memory_area *areas);

#endif // MAP_ROUTING_TERRAIN_H
