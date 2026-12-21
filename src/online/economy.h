#ifndef ONLINE_ECONOMY_H
#define ONLINE_ECONOMY_H

#include "core/buffer.h"
#include "online/sim_types.h"

/**
 * @file
 * What crosses between the city and the empire: denarii and goods. Handles SIM_SYS_TREASURY_*, SIM_SYS_EXPORT and
 * SIM_SYS_IMPORT, and reports the state of the city every month.
 */

int economy_apply(const sim_input *input);

void economy_reset(void);
void economy_save_state(buffer *buf);
int economy_load_state(buffer *buf);

#endif // ONLINE_ECONOMY_H
