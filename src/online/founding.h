#ifndef ONLINE_FOUNDING_H
#define ONLINE_FOUNDING_H

#include <stdint.h>

/**
 * @file
 * Turns the scenario that was just loaded into a city of the online empire: nothing to win or lose, no events of its own,
 * every building allowed, and the raw materials that its land can give.
 */

void founding_prepare_city(uint32_t seed);

/** @return 1 if ships can reach the city */
int founding_is_coastal(void);

#endif // ONLINE_FOUNDING_H
