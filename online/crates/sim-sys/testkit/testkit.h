#ifndef TESTKIT_H
#define TESTKIT_H

#include <stddef.h>
#include <stdint.h>

/**
 * @file
 * Only for tests (cargo feature `testkit`): builds populated cities by calling the engine directly, instead of waiting for a
 * player to do it, and makes unusual things happen. Everything here is deterministic.
 */

#define TESTKIT_TICKS_PER_DAY 50
#define TESTKIT_TICKS_PER_MONTH 800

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

/**
 * What happens in a test city right before the tick after `tick`: help for the city every day and, with `events`, something of
 * the list above from time to time. Always the same at the same tick, so runs can be compared.
 */
void testkit_before_tick(uint32_t tick, int events);

void testkit_get_stats(testkit_stats *stats);
void testkit_print_stats(void);

/**
 * Fills the first legions of the city with soldiers that rest in their forts. The others stay without any. Those that are away
 * stay away.
 * @return Number of legions that got soldiers
 */
int testkit_set_garrison(int legions, int soldiers, int training, int morale);

/** The same with soldiers of these types, one for each legion, whatever their forts were built for */
int testkit_set_garrison_of(const int32_t *types, int legions, int soldiers, int training, int morale);

/**
 * Surrounds the senate with a square of walls, and towers with their crew. What is in the way is demolished.
 * @param has_gates 0 = the roads end at the wall
 * @return 1 + number of towers, or 0 if nothing could be placed
 */
int testkit_build_walls(int distance, int towers, int has_gates);

/** The governor removes the fort of a legion. It is gone in the next day of the game */
int testkit_delete_fort(int formation_id);

/** @return Figures and formations of other players, invaders or allies */
int testkit_count_foreigners(void);

/** @return Soldiers of the legion that rest in its fort */
int testkit_count_resting(int formation_id);

/**
 * Where the soldiers of a legion are, and not only its standard
 * @param out x and y in the middle of them, how many of them are fighting, where the legion looks, and how many of them stand
 *        and wait at their standard
 * @return Alive soldiers
 */
int testkit_look_at_legion(int formation_id, int32_t *out);

/** @return Towers that have a sentry and a ballista */
int testkit_count_manned_towers(void);

/** All the soldiers of one side die at once. @return How many */
int testkit_kill_soldiers(int is_invader);

/**
 * Mines and workshops go on strike, all those that are not yet
 * @param striker_id The figure that they have as their striker, whoever it is, as in a snapshot of a version that forgot
 *        them there. 0: what they have
 * @return How many
 */
int testkit_strike(int days, int striker_id);

/** @return Buildings on strike */
int testkit_count_strikes(void);

/**
 * The soldiers of a legion that stands next to the border of the map flee, all at once
 * @param num_outside Receives how many of them go to a place that is not on the map
 * @return How many fled
 */
int testkit_flee_at_border(int formation_id, int32_t *num_outside);

/** What the city thinks of its governor, 0 to 100, until the game calculates it again */
void testkit_set_sentiment(int value);

/** @return Natives that are on their way to attack, or that fight */
int testkit_count_natives_at_war(void);

/** The natives do not mind the city for 228 days, as if missionaries had been there. Those that attack are gone */
void testkit_pacify_natives(void);

/** @param ids Receives the figures of a type that are alive. @return How many */
int testkit_get_figures(int type, int32_t *ids, int max);

/** Walls around the exit point of the map: nobody can leave. @return Number of walls */
int testkit_block_exit(void);

/** Water all around a place, two tiles wide, at that distance. What stood there is gone */
void testkit_dig_moat(int x_center, int y_center, int distance);

/**
 * Call it before every tick, after testkit_before_tick(): one legion leaves and comes back, and then an army of another player
 * attacks, again and again. The governor also leaves and comes back. What it does only depends on the tick and on the city, so runs can be compared.
 */
void testkit_wars_before_tick(uint32_t tick);

/**
 * Makes a snapshot like those of the versions without wars, which had nothing in the section of the war, the last one that they
 * had.
 * @return The new size
 */
size_t testkit_remove_war_from_snapshot(uint8_t *snapshot, size_t size);

/**
 * Makes a snapshot like those of the versions in which a siege took two minutes: the war did not have the last parts of its
 * state, war_siege and what came after it.
 * @return The new size
 */
size_t testkit_remove_siege_from_snapshot(uint8_t *snapshot, size_t size);

/** The same with the versions in which the legions could only be moved: only war_siege is there */
size_t testkit_remove_tactics_from_snapshot(uint8_t *snapshot, size_t size);

/** @param values Receives the usual value, the least and the most. @return The name of a sim_war_number, or 0 */
const char *testkit_describe_war_number(int number, int32_t *values);

/** @param points Receives x and y of the entry point, x and y of the exit point */
void testkit_get_map_points(int32_t *points);

/**
 * Loads damaged copies of a snapshot, each one in its own process. All must be refused or give a city that works, and then
 * the good snapshot must load as always.
 * @param first Number of the first case. The same number always does the same damage
 * @param ticks To run after loading a damaged snapshot that was accepted
 * @param keep_checksum Leaves the checksum of the good snapshot, so that nothing but a refusal is right
 * @return Number of cases that failed
 */
int testkit_fuzz(const uint8_t *snapshot, size_t size, unsigned int first, unsigned int count, unsigned int ticks,
    int keep_checksum);

/** Only when built with TESTKIT_CLIENT: starts the engine like the desktop game does, with the original graphics, but no window */
int testkit_init_client(const char *data_dir);

/**
 * Only when built with TESTKIT_CLIENT: draws, on no screen, the city with another overlay at each step
 * @param open_windows Also opens the windows that a player can open, one at each step: all the advisors, panels of
 *        buildings, the empire...
 */
void testkit_draw(unsigned int step, int open_windows);

#endif // TESTKIT_H
