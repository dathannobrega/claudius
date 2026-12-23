#ifndef ONLINE_ECONOMY_H
#define ONLINE_ECONOMY_H

#include "core/buffer.h"
#include "online/sim_types.h"

/**
 * @file
 * What crosses between the city and the empire: denarii and goods. Handles SIM_SYS_TREASURY_*, SIM_SYS_EXPORT,
 * SIM_SYS_IMPORT and SIM_SYS_TRIBUTE, and reports the state of the city every month.
 */

int economy_apply(const sim_input *input);

/**
 * A building has finished a load of something that the land gives.
 * @return 1 if the load belongs to whoever beat the city in a war: it never reaches the city
 */
int economy_take_tribute(int resource);

/**
 * How many loads would fit now, with the orders that the player gave to his warehouses and granaries. It changes nothing: the
 * server does not ask, and both have to stay the same.
 */
int economy_room_for(int resource);

/** Emits SIM_EVT_TRIBUTE and SIM_EVT_CITY_REPORT in online cities. Called at the end of every month. */
void economy_report_month(void);

void economy_reset(void);
void economy_save_state(buffer *buf);
int economy_load_state(buffer *buf);

#endif // ONLINE_ECONOMY_H
