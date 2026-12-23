#ifndef ONLINE_DEBT_H
#define ONLINE_DEBT_H

#include "building/type.h"
#include "core/buffer.h"

/**
 * @file
 * The debt of an online city never grows faster than its governor can do something about it.
 *
 * - Only the first denarii of a debt cost interest, as many as a city may owe for what it builds.
 * - Its first forum can always be built, like the first wells: without collectors no tax rate brings anything.
 * - Rome offers an agreement to a city that owes so much that it can not build. The debt leaves the treasury, costs no
 *   interest, and a part of the profit of each year pays it. The governor decides, and there is one agreement at a time.
 *
 * In a single player game nothing here does anything.
 */

/** @return The part of a debt that costs interest */
int debt_with_interest(int debt);

/** @return 1 if this can be built even though the treasury does not allow to build */
int debt_allows_building(building_type type);

/** @return Denarii that Rome would take over now, 0 if it offers none */
int debt_agreement_offer(void);

/** Accepts the offer. @return sim_result */
int debt_agreement_accept(void);

/** @return Denarii that are still to be paid because of an agreement */
int debt_agreement_owed(void);

/** Once per year. @return What the city pays of its profit, never more than it has. The caller takes it from the treasury */
int debt_agreement_pay(int profit, int treasury);

/** Once per month, after the taxes: tells the governor what he can do */
void debt_advance_month(void);

void debt_reset(void);
void debt_save_state(buffer *buf);
int debt_load_state(buffer *buf);

#endif // ONLINE_DEBT_H
