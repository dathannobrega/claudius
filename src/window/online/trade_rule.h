#ifndef WINDOW_ONLINE_TRADE_RULE_H
#define WINDOW_ONLINE_TRADE_RULE_H

#include <stdint.h>

/** What a city of the player does by itself with a good: nothing, sell it or buy it */
void window_online_trade_rule_show(int64_t city, int resource);
/** How much all the rules of a city may spend in an hour */
void window_online_trade_rule_show_budget(int64_t city);

#endif // WINDOW_ONLINE_TRADE_RULE_H
