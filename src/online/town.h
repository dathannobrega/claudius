#ifndef ONLINE_TOWN_H
#define ONLINE_TOWN_H

#include "online/sim_types.h"

/**
 * @file
 * The town of a neighbour, one of the cities that the server governs. For the empire it is only a row in a table. When a
 * player besieges it, its land is founded as any other and this fills it: streets, houses, a few trades, forts with their
 * soldiers, and walls with gates and towers. From then on it is a city like all the others.
 *
 * The same land, seed and arguments always give the same town.
 */

/** SIM_SYS_RAISE_TOWN, only before the first tick of a city where nobody lives */
int town_raise(const sim_input *input);

#endif // ONLINE_TOWN_H
