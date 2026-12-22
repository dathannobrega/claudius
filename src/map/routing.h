#ifndef MAP_ROUTING_H
#define MAP_ROUTING_H

#include "core/buffer.h"
#include "map/grid.h"

typedef enum {
    ROUTED_BUILDING_ROAD = 0,
    ROUTED_BUILDING_WALL = 1,
    ROUTED_BUILDING_AQUEDUCT = 2,
    ROUTED_BUILDING_AQUEDUCT_WITHOUT_GRAPHIC = 4,
    ROUTED_BUILDING_HIGHWAY = 5,
    ROUTED_BUILDING_DRAGGABLE_RESERVOIR = 6
} routed_building_type;

typedef struct map_routing_distance_grid {
    grid_i16 possible;
    grid_i16 determined;
    int dst_x;
    int dst_y;
} map_routing_distance_grid;

const map_routing_distance_grid *map_routing_get_distance_grid(void);

void map_routing_calculate_distances(int x, int y);
void map_routing_calculate_distances_water_boat(int x, int y);
void map_routing_calculate_distances_water_flotsam(int x, int y);

int map_routing_calculate_distances_for_building(routed_building_type type, int x, int y);

void map_routing_delete_first_wall_or_aqueduct(int x, int y);

int map_routing_distance(int grid_offset);

int map_routing_citizen_can_travel_over_land(int src_x, int src_y, int dst_x, int dst_y, int num_directions, int ignore_combat);
int map_routing_citizen_can_travel_over_road_garden(int src_x, int src_y, int dst_x, int dst_y, int num_directions);
int map_routing_citizen_can_travel_over_road_garden_highway(int src_x, int src_y, int dst_x, int dst_y, int num_directions);
int map_routing_can_travel_over_walls(int src_x, int src_y, int dst_x, int dst_y, int num_directions);

int map_routing_noncitizen_can_travel_over_land(
    int src_x, int src_y, int dst_x, int dst_y, int num_directions, int only_through_building_id, int max_tiles);
int map_routing_noncitizen_can_travel_through_everything(int src_x, int src_y, int dst_x, int dst_y, int num_directions);

typedef enum {
    INVADER_ROUTE_AROUND = 0,       /**< Only the destination may be something to destroy */
    INVADER_ROUTE_THROUGH = 1,      /**< Through everything that they are allowed to destroy, but never a fort */
    INVADER_ROUTE_THROUGH_COMBAT = 2 /**< The same, and also where others are already fighting */
} invader_route_type;

/** For the legions of an invading player */
int map_routing_invader_can_travel(int src_x, int src_y, int dst_x, int dst_y, int num_directions, invader_route_type type);

/** @return 0 if the invaders have to destroy something to go from one place to the other. Fast */
int map_routing_invader_has_open_way(int src_x, int src_y, int dst_x, int dst_y);

/** @return 0 if the invaders can never get there, not even destroying all that they are allowed to destroy. Fast */
int map_routing_invader_may_reach(int src_x, int src_y, int dst_x, int dst_y);

void map_routing_block(int x, int y, int size);

void map_routing_save_state(buffer *buf);

void map_routing_load_state(buffer *buf);

/**
 * @param areas Gets the memory that holds the state of this module, without its backups. At most MAP_MEMORY_MAX_AREAS
 * @return The number of areas
 */
int map_routing_memory(map_memory_area *areas);

#endif // MAP_ROUTING_H
