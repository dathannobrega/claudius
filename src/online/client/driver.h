#ifndef ONLINE_CLIENT_DRIVER_H
#define ONLINE_CLIENT_DRIVER_H

#include "online/sim_types.h"

#include <stdint.h>

/**
 * @file
 * The time of an online city. The server says which ticks may be simulated and with which inputs, and this decides
 * when:
 * as evenly as possible, some moments after they arrive, so that a late packet is not noticed.
 */

typedef struct {
    uint32_t ticks;           /**< Simulated since online_driver_start() */
    uint32_t stalls;          /**< Times that a tick had to wait for the server */
    int target_buffer;        /**< Ticks that it tries to have in reserve */
    int max_ticks_per_frame;
    int max_frame_millis;     /**< The longest time spent in one call */
} online_driver_stats;

/**
 * The city was just loaded
 * @param on_applied Called with everything that the city was told to do, whoever asked for it, and what came of it
 *                   (sim_result). While it hurries that was some time ago
 */
void online_driver_start(void (*on_applied)(const sim_input *input, int result));
void online_driver_stop(void);

/** Simulates what is due. Call it in every frame, whatever the player is doing */
void online_driver_run(void);

/** @return 1 while it hurries because the city is far behind the server's */
int online_driver_is_catching_up(void);

const online_driver_stats *online_driver_get_stats(void);

#endif // ONLINE_CLIENT_DRIVER_H
