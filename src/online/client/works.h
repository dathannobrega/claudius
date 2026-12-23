#ifndef ONLINE_CLIENT_WORKS_H
#define ONLINE_CLIENT_WORKS_H

#include "online/client/net.h"

#include <stdint.h>

/**
 * @file
 * The great work of the season, in words and in the numbers that a player needs. The texts are valid as long as those
 * of text.h
 */

/** For example: Lighthouse of Ostia. The place comes from the server */
const uint8_t *online_works_name(int kind, const char *place);
/** For example: Stage 2 of 3: the tower */
const uint8_t *online_works_stage(int kind, int stage, int stages);
/** What its builders get, for example: 10% less time by sea */
const uint8_t *online_works_faster(int kind, int percent);
/** Loads, or denarii with the resource 0 */
const uint8_t *online_works_quantity(int resource, int quantity);
/** Who gave most to the one of this season, as many as fit in a tooltip. 0 if nobody has given anything */
const uint8_t *online_works_first_builders(void);
/** The same of one of an earlier season */
const uint8_t *online_works_monument_builders(const cn_monument *monument);

int online_works_is_ready(const cn_work *work);
/** The stage has begun and is not ready */
int online_works_is_open(const cn_work *work);
/** Of what the stage needs, all goods and denarii alike */
int online_works_percent(void);
/** Until then nobody can give more than cn_work_need.most */
int online_works_is_limited(const cn_work *work);
/** @return what the player may still give of it, 0 if nothing is missing */
int online_works_left(const cn_work *work, const cn_work_need *need);
/** @return the least that the server takes at once */
int online_works_least(const cn_work *work, const cn_work_need *need);

/** Loads in the warehouses of the city where the player is and outside of its walls, or its denarii. @return -1 if it is not
 *  one of the own cities */
int online_works_stored(int resource);

/** @return the request */
int online_works_give(int64_t city, int resource, int quantity);

/** CN_EVENT_WORKS */
void online_works_handle_event(const cn_event *event);
/** The player looks at it, and does not have to be told that a stage has begun */
void online_works_was_seen(void);

#endif // ONLINE_CLIENT_WORKS_H
