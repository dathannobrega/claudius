#ifndef WINDOW_ONLINE_MARKET_H
#define WINDOW_ONLINE_MARKET_H

#include <stdint.h>

/** Trade with the other players and with Rome. @param city The own city that trades, 0 to only look */
void window_online_market_show(int64_t city);
/** The same, at the offers of a good */
void window_online_market_show_goods(int64_t city, int resource);

#endif // WINDOW_ONLINE_MARKET_H
