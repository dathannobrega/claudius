#ifndef MAP_ROUTING_TERRAIN_H
#define MAP_ROUTING_TERRAIN_H

#include "core/buffer.h"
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

/** @return A number that changes when what enemies can walk on changes, to know if what was calculated from it is still valid */
unsigned int map_routing_noncitizen_version(void);

/** Inside a fort no enemy can reach the soldiers */
int map_routing_is_fort(int grid_offset);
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
/** For online cities: single player calculates these grids again when loading, which can change the future */
#define MAP_ROUTING_TERRAIN_STATE_SIZE (4 * GRID_SIZE * GRID_SIZE)
/** To be called after writing the memory of the terrain of the enemies from outside */
void map_routing_noncitizen_invalidate(void);

/** @return 0 if there is no way, not even by destroying everything on it: water, rocks or cliffs are between them */
int map_routing_noncitizen_may_find_a_way(int src_offset, int dst_offset);

void map_routing_terrain_save_state(buffer *buf);
void map_routing_terrain_load_state(buffer *buf);

#endif // MAP_ROUTING_TERRAIN_H
