#ifndef ONLINE_CLIENT_TRADE_RULES_H
#define ONLINE_CLIENT_TRADE_RULES_H

#include "online/client/net.h"

#include <stdint.h>

/**
 * @file
 * The rules with which a city buys and sells by itself, in words for its governor. The server follows them, and says what each
 * one found at the end of the last month. What the market has now is known here, and changes sooner than that
 */

enum { ONLINE_RULE_BUYS = 0, ONLINE_RULE_SELLS = 1 }; /* as in cn_order.side */

typedef enum {
    ONLINE_RULE_IDLE,       /**< It has nothing to do, or there is none */
    ONLINE_RULE_TRADES,
    ONLINE_RULE_STOPPED     /**< The governor can do something about it */
} online_rule_mood;

typedef struct {
    online_rule_mood mood;
    const uint8_t *title;
    const uint8_t *detail;  /**< May be 0, as `help` */
    const uint8_t *help;
    int accept_price;       /**< With this limit it would trade now. 0 if the price is not what is in the way */
} online_rule_situation;

/** @return 1 and fills `rule` if the city has one for this good */
int online_rules_find(int64_t city, int resource, cn_trade_rule *rule);
/** The texts are valid as long as those of text.h */
void online_rules_describe(const cn_trade_rule *rule, online_rule_situation *situation);

/** @return the request, see online_session_await() */
int online_rules_set(const cn_trade_rule *rule);

/** What a rule could begin with: prices that somebody agrees with now */
void online_rules_suggest(int64_t city, int resource, int side, cn_trade_rule *rule);

/** Those that the server accepts. @return 0 if nobody can trade this good */
int online_rules_price_range(int resource, int *lowest, int *highest);

/** What a governor should know before he wants this. @return 0 if there is nothing to say */
const uint8_t *online_rules_warning(const cn_trade_rule *rule);

#endif // ONLINE_CLIENT_TRADE_RULES_H
