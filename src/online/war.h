#ifndef ONLINE_WAR_H
#define ONLINE_WAR_H

#include "core/buffer.h"
#include "online/sim_types.h"

/**
 * @file
 * Legions that leave and come back, and battles between two players inside a city.
 * Handles the military commands and the SIM_SYS_LEGION_* and SIM_SYS_BATTLE_* inputs.
 */

int war_apply(const sim_input *input);

/** @return 1 during a siege. Civil commands are refused meanwhile */
int war_in_battle(void);

void war_reset(void);
void war_save_state(buffer *buf);
int war_load_state(buffer *buf);

#endif // ONLINE_WAR_H
