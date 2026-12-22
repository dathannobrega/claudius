#ifndef CORE_TIME_H
#define CORE_TIME_H

#include <stdint.h>

/**
 * @file
 * Time tracking functions.
 */

/**
 * Time in millisecond-precision. Use only for time difference calculations.
 */
typedef uint64_t time_millis;

/**
 * Gets the current time
 * @return Current time in milliseconds
 */
time_millis time_get_millis(void);

/**
 * Sets the current time
 * @param millis Current milliseconds
 */
void time_set_millis(time_millis millis);

/**
 * Identifies the current update of the game, for caches that are only valid while nothing changes.
 * It is the current time in single player. An online city sets a new one for every tick and every command,
 * so what the caches do does not depend on the clock.
 */
time_millis time_get_update_stamp(void);

/**
 * Starts another update. From now on the stamps have nothing to do with the clock, until time_reset_update_stamp()
 */
void time_next_update_stamp(void);

void time_reset_update_stamp(void);

#endif // CORE_TIME_H
