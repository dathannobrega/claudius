#ifndef ONLINE_EXTRA_STATE_H
#define ONLINE_EXTRA_STATE_H

#include "core/buffer.h"

/**
 * @file
 * State of the engine that influences the future of the city but that the save format of Augustus does not keep, because a
 * single player game can live without it. Needed so that loading a snapshot is exact.
 */

void extra_state_reset(void);
void extra_state_save_state(buffer *buf);
int extra_state_load_state(buffer *buf);

#endif // ONLINE_EXTRA_STATE_H
