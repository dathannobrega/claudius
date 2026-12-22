#ifndef TESTKIT_H
#define TESTKIT_H

#include <stdint.h>

/**
 * @file
 * Only for tests (cargo feature `testkit`): builds populated cities by calling the engine directly, instead of waiting for a
 * player to do it, and makes unusual things happen. Everything here is deterministic.
 */

typedef struct {
    int32_t buildings;
    int32_t houses;
    int32_t figures;
    int32_t population;
    int32_t legions;
    int32_t soldiers;
    int32_t enemies;
    int32_t natives;
    int32_t animals;
    int32_t bridges;
    int32_t docks;
    int32_t towers;
    int32_t gatehouses;
    int32_t ruins_on_fire;
    int32_t monuments;
    int32_t ships;
    int32_t traders;
    int32_t figure_types; /**< number of different types of figures alive */
    int32_t building_types;
} testkit_stats;

enum {
    TESTKIT_FIRE = 0,          /**< some buildings catch fire */
    TESTKIT_COLLAPSE = 1,
    TESTKIT_INVASION = 2,      /**< an enemy army arrives */
    TESTKIT_UPRISING = 3,
    TESTKIT_FESTIVAL = 4,
    TESTKIT_GAMES = 5,
    TESTKIT_PLAGUE = 6,
    TESTKIT_NATIVES = 7,       /**< natives turn hostile */
    TESTKIT_LEGIONS_OUT = 8,   /**< legions leave their forts, to where the enemies come from */
    TESTKIT_LEGIONS_HOME = 9,
    TESTKIT_CAESAR = 10,       /**< the legions of the emperor attack */
    TESTKIT_REPAIR = 11,       /**< houses again on every free tile next to a road */
    TESTKIT_UNREST = 12,       /**< nobody is happy: strikes, criminals and emigrants */
    TESTKIT_RICH = 13,         /**< goods of every kind in the warehouses, and money */
    TESTKIT_EVENT_MAX
};

/** Builds a city on the map that is loaded. @return Number of buildings placed, houses not included */
int testkit_build_city(uint32_t seed);

/** Food, goods, health and happiness for everybody. Call it every day of the game to make a city grow fast. */
void testkit_sustain_city(void);

void testkit_event(int event, uint32_t seed);

void testkit_get_stats(testkit_stats *stats);

#endif // TESTKIT_H
