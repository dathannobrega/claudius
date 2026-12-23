#ifndef WINDOW_ONLINE_MARKET_PRICES_H
#define WINDOW_ONLINE_MARKET_PRICES_H

/**
 * @file
 * The page of the market about the prices of a good: now, in the last week, and what is about to change them
 */

void window_online_market_prices_layout(int resource, int x, int y, int width, int height);

/** A mark for the goods that are in the news, in their row of the list. The news are its tooltip */
void window_online_market_prices_layout_mark(int resource, int x, int y, int width, int height);

#endif // WINDOW_ONLINE_MARKET_PRICES_H
