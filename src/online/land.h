#ifndef ONLINE_LAND_H
#define ONLINE_LAND_H

#include <stdint.h>

/**
 * @file
 * Makes the lands of the empire where cities are founded.
 *
 * A land is a pure function of its name and a seed: only integers and its own random numbers, so that it is the same on
 * every system and whatever the engine did before. Its name is "land:" and a kind, and optionally another climate than the
 * usual one of that kind: "land:valley", "land:valley-northern", "land:coast-desert".
 *
 * Rocks, lakes and hills give each land its character, but there is always room for a city: see LAND_MIN_MAIN_PERCENT.
 */

#define LAND_PREFIX "land:"

/**
 * At least this part of the map is one piece without rocks, water or slopes, that the road from the entry to the exit crosses.
 * Of the 10 maps that cities had before, one has as much, and the others between 5% and 37%
 */
#define LAND_MIN_MAIN_PERCENT 50

/** The same for the other bank of a river, where the city can grow with a bridge */
#define LAND_MIN_BANK_PERCENT 10

/** @return 1 if land_generate() knows how to make it */
int land_is_known(const char *name);

/** @return Name of the kind with this number, without a climate, or 0 if there are no more */
const char *land_kind_name(int index);

/**
 * Fills the scenario and the terrain of the map, which must be empty
 * @return 0 if there is no land with this name
 */
int land_generate(const char *name, uint32_t seed);

/** @return How many attempts the last land took. Only the tests want to know */
int land_last_attempts(void);

#endif // ONLINE_LAND_H
