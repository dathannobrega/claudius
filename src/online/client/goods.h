#ifndef ONLINE_CLIENT_GOODS_H
#define ONLINE_CLIENT_GOODS_H

#include "online/client/net.h"

#include <stdint.h>

/**
 * @file
 * The goods of a city as the player needs them to decide: what is stored, what did not fit and waits outside of the walls,
 * how much still fits, and what happens to the prices. The texts are valid as long as those of text.h
 */

/** Loads in the warehouses and granaries. @return -1 if they are not known: only those of the city where the player is */
int online_goods_stored(int64_t city, int resource);
/** Loads that wait outside of one of the own cities. @param out What is lost of them and when, may be 0 */
int online_goods_outside(int64_t city, int resource, cn_outside *out);
/** What the city can sell, give away or build with: both of them. @return -1 if it is not known */
int online_goods_available(int64_t city, int resource);
/** Loads that still fit after all that the city already waits for: outside, on the way, and in its orders. @return -1 if it is
 *  not known */
int online_goods_fitting(int64_t city, int resource);
/** For example: 2 loads are lost in 14 min */
const uint8_t *online_goods_loss(const cn_outside *outside);

/** @return 1 and fills `price` if the cities that Rome governs trade it */
int online_goods_find_price(int resource, cn_price *price);
/** In percent, against a day ago. @return 0 if it is not known */
int online_goods_find_trend(const cn_price *price, int *percent);
int online_goods_find_news(int resource, cn_news *news);
/** What happens, since or until when, and what it does to the price */
const uint8_t *online_goods_news(const cn_news *news);

/** CN_EVENT_CARGO_LOST, CN_EVENT_CARGO_SACKED and CN_EVENT_NEWS */
void online_goods_handle_event(const cn_event *event);

#endif // ONLINE_CLIENT_GOODS_H
