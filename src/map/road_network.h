#ifndef MAP_ROAD_NETWORK_H
#define MAP_ROAD_NETWORK_H

#include "core/buffer.h"

void map_road_network_clear(void);

int map_road_network_get(int grid_offset);

void map_road_network_update(void);

/** For online cities: single player calculates the networks again when loading */
void map_road_network_save_state(buffer *buf);
void map_road_network_load_state(buffer *buf);

#endif // MAP_ROAD_NETWORK_H
