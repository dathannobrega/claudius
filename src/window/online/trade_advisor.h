#ifndef WINDOW_ONLINE_TRADE_ADVISOR_H
#define WINDOW_ONLINE_TRADE_ADVISOR_H

#include "window/advisors.h"

/**
 * In the place of the original trade advisor, whose limits to import and to export do nothing online: no caravans come there.
 * Every good has a row with what the city has of it, the rule with which it buys or sells by itself, and how that goes
 */
const advisor_window_type *window_online_trade_advisor(void);

#endif // WINDOW_ONLINE_TRADE_ADVISOR_H
