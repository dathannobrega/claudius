#ifndef ONLINE_EXTRA_STATE_H
#define ONLINE_EXTRA_STATE_H

#include "core/buffer.h"

/**
 * @file
 * State of the engine that influences the future of the city but that the save format of Augustus does not keep, because a
 * single player game can live without it. Needed so that loading a snapshot is exact.
 *
 * Two kinds:
 *  - parts: whole things that the saved games lack (the random numbers) or calculate again when loading (routing)
 *  - differences: for each building, figure and formation, the fields that would have another value after a round trip
 *    through the save format. Usually none, but it forgets or truncates some fields depending on the type.
 */

void extra_state_reset(void);
void extra_state_save_state(buffer *buf);

/** To be called after the rest of the city is loaded. @return 0 if the data is invalid. It may come from the network */
int extra_state_load_state(buffer *buf);

/** Calls `visit` for each part. The bytes are the same in every system, and valid until the next call */
void extra_state_visit(void (*visit)(const char *name, const uint8_t *bytes, size_t size));

#endif // ONLINE_EXTRA_STATE_H
