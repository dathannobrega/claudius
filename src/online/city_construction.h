#ifndef ONLINE_CITY_CONSTRUCTION_H
#define ONLINE_CITY_CONSTRUCTION_H

#include <stdint.h>

/**
 * @file
 * Applies CITY_CMD_CONSTRUCT and CITY_CMD_REPAIR. In an online city nothing is taken for granted: the arguments may come
 * from a client that lies.
 */

/** @return sim_result */
int city_construction_apply(const int32_t *args, int argc);

/** @return sim_result */
int city_construction_apply_repair(int grid_offset);

#endif // ONLINE_CITY_CONSTRUCTION_H
