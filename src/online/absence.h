#ifndef ONLINE_ABSENCE_H
#define ONLINE_ABSENCE_H

#include "core/buffer.h"
#include "online/sim_types.h"

/**
 * @file
 * The city of a player who is not there. Its people go on working for some hours, but nobody could do anything about
 * a problem, so nothing gets worse than the governor left it: no fires, collapses, crimes, strikes, diseases or curses,
 * nobody moves out, no house declines, and the officials do not ruin the treasury. What the city eats, sells and gives to
 * the winner of a war is spent as always, and it can be attacked.
 */

int absence_apply(const sim_input *input);

/** @return 1 while the governor is away, except during a siege: a war is the same for everybody. Always 0 offline */
int absence_protects_city(void);

void absence_reset(void);
void absence_save_state(buffer *buf);
int absence_load_state(buffer *buf);

#endif // ONLINE_ABSENCE_H
