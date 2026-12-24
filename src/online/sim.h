#ifndef ONLINE_SIM_H
#define ONLINE_SIM_H

#include "online/sim_types.h"

/**
 * @file
 * The simulation of one city, driven from the outside. Used by the server worker (headless) and by the client.
 *
 * Contract:
 *  - One city per process, the engine keeps its state in globals.
 *  - Given the same snapshot and the same inputs at the same ticks, every platform reaches the same sim_hash().
 *  - sim_load(sim_save()) is exact: the loaded city evolves identically to the one that kept running.
 *  - Nothing in the simulation reads the wall clock, libc rand(), the camera, or the player's local config.
 */

/** @return build identity: two peers may only share a city if this is equal */
const char *sim_build_id(void);

/**
 * Starts the engine without window, sound or the original game files. Call once per process. Server only.
 * @param work_dir Writable directory for logs
 */
int sim_init_headless(const char *work_dir);

/**
 * Founds a city.
 * @param map_path A .map, .mapx, .sav or .svx file, or the name of a land that is made for the seed, see land.h
 * @param rules Text, one `key=value` per line, see online/sim_rules.h. May be NULL for the defaults
 * @param seed Seed of the city's random numbers
 */
int sim_new_city(const char *map_path, const char *rules, uint32_t seed);

/**
 * Serializes the whole city, rules included. Uncompressed.
 * @param out Receives a buffer that must be released with sim_free()
 */
int sim_save(uint8_t **out, size_t *out_size);
int sim_load(const uint8_t *data, size_t size);
void sim_free(void *ptr);

/** Applies an input now, between two ticks. @return sim_result */
int sim_apply(const sim_input *input);

/** Advances exactly one tick. */
void sim_step(void);

/**
 * @return 1 while the simulation of an online city runs: in a tick, applying an input, founding or loading a city. What
 * the engine does at any other time, such as drawing or showing what the player is about to build, is only for this player
 */
int sim_is_running(void);

/** @return Ticks since the city was founded */
uint32_t sim_tick(void);

/** @return Hash of everything that influences the future of the city, and of nothing else (no images, no camera) */
uint64_t sim_hash(void);

/** @return 1 and fills `out` while there are pending events, in order */
int sim_poll_event(sim_event *out);

/** @return 1 from when a city was founded or loaded. What else the game wants to know of it is in online/query */
int sim_has_city(void);

int sim_get_summary(sim_summary *out);

/** @return Number of legions written, for both factions */
int sim_get_legions(sim_legion *out, int max);

/**
 * Writes one line per state section with its own hash, to find what diverged.
 * @return Number of bytes written
 */
size_t sim_hash_report(char *out, size_t max);

/** Queues an event. For use by the simulation only */
void sim_emit(uint16_t type, int argc, const int32_t *args);

/** @return 1 if the current city is an online city (rules imposed by the server, single player features off) */
int sim_is_online(void);
void sim_set_online(int online);

#endif // ONLINE_SIM_H
