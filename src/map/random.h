#ifndef MAP_RANDOM_H
#define MAP_RANDOM_H

#include "core/buffer.h"

void map_random_clear(void);

void map_random_init(void);

/** For a map that does not come from the random numbers of the game, see online/land.h */
void map_random_set(int grid_offset, uint8_t value);

int map_random_get(int grid_offset);

int map_random_get_from_buffer(buffer *buf, int grid_offset);

void map_random_save_state(buffer *buf);

void map_random_load_state(buffer *buf);

#endif // MAP_RANDOM_H
