#ifndef ONLINE_CLIENT_GOALS_H
#define ONLINE_CLIENT_GOALS_H

#include "online/client/net.h"

#include <stdint.h>

/**
 * @file
 * What Rome asks for, the rankings and the titles, in words. The texts are valid as long as those of text.h
 */

/** The city of the player whose requests matter now: the open one, or the first one. 0 if there is none */
int64_t online_goals_city(void);

/** The one to look at first: the first steps in their order, or else the one that is nearly done. @return 0 if none */
int online_goals_next_request(int64_t city, cn_roman_request *request);

int online_goals_percent(const cn_roman_request *request);
/** @return the resource whose icon stands for it, 0 if none */
int online_goals_icon(const cn_roman_request *request);

/** For example: Sell 12 loads of wheat */
const uint8_t *online_goals_request(int kind, int step, int resource, int target);
/** How to do it, in one or two sentences */
const uint8_t *online_goals_request_help(const cn_roman_request *request);

const uint8_t *online_goals_ranking(int ranking);
/** A place in a ranking, as everybody reads it beside the name of a governor */
const uint8_t *online_goals_title(int ranking, int place);

/** CN_EVENT_GOALS */
void online_goals_handle_event(const cn_event *event);

#endif // ONLINE_CLIENT_GOALS_H
