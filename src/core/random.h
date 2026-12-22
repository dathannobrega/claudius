#ifndef CORE_RANDOM_H
#define CORE_RANDOM_H

#include <stdint.h>

#include "core/buffer.h"

/**
 * @file
 * Random number generation.
 */

/**
 * Initializes the pseudo-random number generator
 */
void random_init(void);

/**
 * Starts a new random sequence
 * @param seed Equal seeds give equal sequences
 */
void random_seed(uint32_t seed);

/**
 * Generates the next pseudo-random random_byte
 */
void random_generate_next(void);

/**
 * Generates the pool of random bytes
 */
void random_generate_pool(void);

/**
 * Gets the current random 7-bit byte
 * @return Random 7-bit byte
 */
int8_t random_byte(void);

/**
 * Gets the current alternative random 7-bit byte
 * @return Alternative random 7-bits byte
 */
int8_t random_byte_alt(void);

/**
 * Gets the current random 15-bit short
 * @return Random 15-bits short
 */
int16_t random_short(void);

/**
 * Gets the current alternative random 15-bit short
 * @return Alternative Random 15-bits short
 */
int16_t random_short_alt(void);

/**
 * Gets a random integer from the pool at the specified index
 * @param index Index to use
 * @return Random integer from the pool
 */
int32_t random_from_pool(int index);

/**
 * Save data to buffer
 * @param buf Buffer to save to
 */
void random_save_state(buffer *buf);

/**
 * Load data from buffer
 * @param buf Buffer to read from
 */
void random_load_state(buffer *buf);

/**
 * Saves everything the next numbers depend on. random_save_state() keeps the format of the save games, which lacks the pool
 * @param buf Buffer to save to, of RANDOM_FULL_STATE_SIZE bytes
 */
void random_save_full_state(buffer *buf);

/**
 * Loads what random_save_full_state() wrote
 * @param buf Buffer to read from
 */
void random_load_full_state(buffer *buf);

/** Number of bytes of the full state */
#define RANDOM_FULL_STATE_SIZE 432

/**
 * For whatever cannot influence the simulation: weather, sounds, looks
 */
int random_from_stdlib(void);

int random_between_from_stdlib(int min, int max);

double random_fractional_from_stdlib(void);

/**
 * Marks the code that must give the same result on every computer: a tick or a command of an online city.
 * Outside of it random_from_simulation() uses the standard library
 */
void random_set_deterministic(int deterministic);

/**
 * For decisions of the simulation. In an online city it depends only on the state of the generator and on the number of calls
 * since random_generate_next()
 * @return A number from 0 to, at least, 32767
 */
int random_from_simulation(void);

/**
 * @return A number from min to max - 1, or min if the range is empty
 */
int random_between_from_simulation(int min, int max);

#endif // CORE_RANDOM_H
