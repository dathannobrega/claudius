#include "fake_net.h"

#include "game/resource.h"

#include <string.h>

#define HOUR 3600000ll
#define NUM_POINTS (24 * 7)
#define MAX_OUTSIDE 8

#define SIDE_BUY 0
#define SIDE_SELL 1
#define LOT 10

/** A rule of the player, and its order in the market */
typedef struct {
    cn_trade_rule rule;
    int64_t order;
} known_rule;

static struct {
    cn_price prices[RESOURCE_MAX];
    int num_prices;
    cn_price_point points[RESOURCE_MAX][NUM_POINTS];
    cn_news news[2];
    int num_news;
    cn_outside outside[MAX_OUTSIDE];
    int num_outside;
    known_rule rules[RESOURCE_MAX];
    int num_rules;
    cn_rule_limits limits;
} market;

/** A week in which each good goes its own way. Weapons are only bought, and concrete is not traded */
void fake_market_reset(void)
{
    memset(&market, 0, sizeof(market));
    unsigned int random = 77;
    int64_t now = cn_server_time();
    for (int r = RESOURCE_MIN; r < RESOURCE_MAX; r++) {
        if (r == RESOURCE_CONCRETE) {
            continue;
        }
        int usual = 40 + r * 17 % 150;
        int now_percent = 125;
        cn_price *price = &market.prices[market.num_prices++];
        price->resource = r;
        for (int i = 0; i < NUM_POINTS; i++) {
            random = random * 1103515245u + 12345u;
            now_percent += (int) ((random >> 16) % 13) - 6 + (now_percent < 115 ? 3 : now_percent > 180 ? -3 : 0);
            int is_news = r == RESOURCE_IRON && i > 100 && i < 107;
            cn_price_point *point = &market.points[r][i];
            point->at = now - (NUM_POINTS - i) * HOUR + 20 * 60000;
            point->sells_at = r == RESOURCE_WEAPONS ? 0 : usual * now_percent * (is_news ? 140 : 100) / 10000;
            point->buys_at = usual * (now_percent - 35) * (is_news ? 140 : 100) / 10000;
        }
        price->points = NUM_POINTS;
        price->sells_at = market.points[r][NUM_POINTS - 1].sells_at;
        price->buys_at = market.points[r][NUM_POINTS - 1].buys_at;
        price->last_price = (price->sells_at + price->buys_at) / 2;
        price->last_at = now - r * 1700000ll;
    }
}

static void add_outside(cn_city *own, int resource, int loads, int loses, int64_t loses_at)
{
    cn_outside outside = { own->id, resource, loads, loses, loses_at };
    market.outside[market.num_outside++] = outside;
    own->outside += loads;
}

static void announce(int64_t id, int resource, int percent, int64_t starts, int64_t ends)
{
    cn_news news = { id, resource, percent, starts, ends };
    market.news[market.num_news++] = news;
    cn_event *event = fake_net_event(CN_EVENT_NEWS);
    event->id = id;
    event->resource = resource;
    event->value = percent;
    event->time = starts;
}

/* ---- The rules of trade ---- */

static known_rule *find_rule(int64_t city, int resource)
{
    for (int i = 0; i < market.num_rules; i++) {
        if (market.rules[i].rule.city == city && market.rules[i].rule.resource == resource) {
            return &market.rules[i];
        }
    }
    return 0;
}

/** @return what the others pay for it or ask, 0 if there is nobody */
static int best_price(int resource, int side)
{
    int best = 0;
    for (int i = 0; i < cn_order_count(); i++) {
        cn_order order;
        if (cn_order_get(i, &order) && !order.mine && order.resource == resource && order.side == side &&
            (!best || (side == SIDE_BUY ? order.unit_price > best : order.unit_price < best))) {
            best = order.unit_price;
        }
    }
    return best;
}

static void take_home(known_rule *known)
{
    fake_net_remove_order(known->order);
    known->order = 0;
}

static known_rule *set_rule(int64_t city, int side, int resource, int unit_price, int amount, int state)
{
    known_rule *known = find_rule(city, resource);
    if (!known) {
        known = &market.rules[market.num_rules++];
        memset(known, 0, sizeof(*known));
    } else if (known->rule.side != side || known->rule.unit_price != unit_price) {
        take_home(known);
    }
    cn_trade_rule rule = { city, resource, side, unit_price, amount, state, known->rule.loads, known->rule.denarii };
    known->rule = rule;
    if (!market.limits.city) {
        cn_rule_limits limits = { city, 6000, 0, 0, 500 };
        market.limits = limits;
    }
    return known;
}

static void end_month(void)
{
    for (int i = 0; i < market.num_rules && !market.limits.is_paused; i++) {
        known_rule *known = &market.rules[i];
        cn_trade_rule *rule = &known->rule;
        int best = best_price(rule->resource, rule->side == SIDE_BUY ? SIDE_SELL : SIDE_BUY);
        if (best && (rule->side == SIDE_BUY ? best <= rule->unit_price : best >= rule->unit_price)) {
            rule->state = CN_RULE_TRADING;
            rule->loads += 5;
            rule->denarii += 5 * best;
            market.limits.spent += rule->side == SIDE_BUY ? 5 * best : 0;
        } else {
            rule->state = CN_RULE_WAITING;
        }
        if (!known->order) {
            known->order = fake_net_add_own_order(rule->city, rule->side, rule->resource, LOT, rule->unit_price);
        }
    }
}

/** One in each situation, with prices around those of the market */
static void add_rules(int64_t city, int64_t other)
{
    known_rule *known = set_rule(city, SIDE_SELL, RESOURCE_POTTERY, best_price(RESOURCE_POTTERY, SIDE_BUY) - 14, 10,
        CN_RULE_TRADING);
    known->rule.loads = 32;
    known->rule.denarii = 5790;
    set_rule(city, SIDE_BUY, RESOURCE_TIMBER, best_price(RESOURCE_TIMBER, SIDE_SELL) + 6, 40, CN_RULE_SATISFIED);
    fake_net_add_shipment(other, city, RESOURCE_TIMBER, 28);
    known = set_rule(city, SIDE_BUY, RESOURCE_IRON, best_price(RESOURCE_IRON, SIDE_SELL) - 11, 30, CN_RULE_WAITING);
    known->order = fake_net_add_own_order(city, SIDE_BUY, RESOURCE_IRON, LOT, known->rule.unit_price);
    known = set_rule(city, SIDE_SELL, RESOURCE_OIL, best_price(RESOURCE_OIL, SIDE_BUY) + 23, 0, CN_RULE_WAITING);
    known->order = fake_net_add_own_order(city, SIDE_SELL, RESOURCE_OIL, 4, known->rule.unit_price);
    set_rule(city, SIDE_SELL, RESOURCE_FURNITURE, 150, 1200, CN_RULE_SATISFIED);
    set_rule(city, SIDE_BUY, RESOURCE_CLAY, 62, 60, CN_RULE_NO_BUDGET);
    set_rule(city, SIDE_BUY, RESOURCE_WINE, 215, 25, CN_RULE_NO_MONEY);
    set_rule(city, SIDE_BUY, RESOURCE_MARBLE, 212, 40, CN_RULE_NO_ROOM);
    // the city of the scripts has nothing, and that is enough only for who wants nothing
    set_rule(city, SIDE_BUY, RESOURCE_WHEAT, 31, 0, CN_RULE_SATISFIED);
    set_rule(city, SIDE_SELL, RESOURCE_VEGETABLES, 44, 25, CN_RULE_NEW);
    market.limits.spent = 1850;
}

int cn_trade_rule_count(void)
{
    return market.num_rules;
}

int cn_trade_rule_get(int index, cn_trade_rule *out)
{
    if (index < 0 || index >= market.num_rules) {
        return 0;
    }
    *out = market.rules[index].rule;
    return 1;
}

int cn_rule_limits_get(int64_t city, cn_rule_limits *out)
{
    if (!city || market.limits.city != city) {
        return 0;
    }
    *out = market.limits;
    return 1;
}

int cn_order_is_of_rule(int64_t order)
{
    for (int i = 0; i < market.num_rules; i++) {
        if (order && market.rules[i].order == order) {
            return 1;
        }
    }
    return 0;
}

int cn_set_trade_rule(int64_t city, int32_t side, int32_t resource, int32_t unit_price, int32_t amount)
{
    if (fake_net_refuses()) {
        return fake_net_reply(CN_REPLY_BESIEGED);
    }
    set_rule(city, side, resource, unit_price, amount, CN_RULE_NEW);
    return fake_net_reply(CN_REPLY_OK);
}

int cn_remove_trade_rule(int64_t city, int32_t resource)
{
    known_rule *known = find_rule(city, resource);
    if (!known) {
        return fake_net_reply(CN_REPLY_NOT_FOUND);
    }
    take_home(known);
    *known = market.rules[--market.num_rules];
    return fake_net_reply(CN_REPLY_OK);
}

int cn_limit_trade_rules(int64_t city, int32_t budget, int32_t is_paused)
{
    market.limits.budget = budget;
    for (int i = 0; i < market.num_rules && market.limits.is_paused != is_paused; i++) {
        take_home(&market.rules[i]);
        market.rules[i].rule.state = CN_RULE_NEW;
    }
    market.limits.is_paused = is_paused;
    return fake_net_reply(CN_REPLY_OK);
}

void fake_market_command(const char *command, cn_city *own, cn_city *other)
{
    int64_t now = cn_server_time();
    if (strcmp(command, "outside") == 0) {
        market.num_outside = own->outside = 0;
        add_outside(own, RESOURCE_WHEAT, 34, 3, now + 14 * 60000);
        add_outside(own, RESOURCE_MARBLE, 1, 1, now + 29 * 60000);
        add_outside(own, RESOURCE_TIMBER, 120, 6, 0);
    } else if (strcmp(command, "outside of another") == 0) {
        other->outside = 57;
    } else if (strcmp(command, "lost") == 0) {
        cn_event *event = fake_net_event(CN_EVENT_CARGO_LOST);
        event->city = own->id;
        event->resource = RESOURCE_WHEAT;
        event->value = 3;
        event->extra = 31;
    } else if (strcmp(command, "sacked") == 0 || strcmp(command, "sacks") == 0) {
        int is_loser = strcmp(command, "sacked") == 0;
        cn_event *event = fake_net_event(CN_EVENT_CARGO_SACKED);
        event->city = is_loser ? own->id : other->id;
        event->value = 155;
        event->extra = 96;
        if (is_loser) {
            market.num_outside = own->outside = 0;
        }
    } else if (strcmp(command, "rules") == 0) {
        add_rules(own->id, other->id);
    } else if (strcmp(command, "rules by hand") == 0) {
        // enough for the rule, too cheap for it, and nobody sells for so little
        set_rule(own->id, SIDE_BUY, RESOURCE_CLAY, 62, 36, CN_RULE_SATISFIED);
        fake_net_add_own_order(own->id, SIDE_BUY, RESOURCE_CLAY, 36, 62);
        int price = best_price(RESOURCE_IRON, SIDE_SELL);
        set_rule(own->id, SIDE_BUY, RESOURCE_IRON, price, 36, CN_RULE_SATISFIED);
        fake_net_add_own_order(own->id, SIDE_BUY, RESOURCE_IRON, 36, price - 1);
        set_rule(own->id, SIDE_BUY, RESOURCE_MARBLE, best_price(RESOURCE_MARBLE, SIDE_SELL) - 9, 36, CN_RULE_SATISFIED);
    } else if (strcmp(command, "rules none") == 0) {
        while (market.num_rules) {
            take_home(&market.rules[--market.num_rules]);
        }
        market.limits.city = 0;
    } else if (strcmp(command, "month") == 0) {
        end_month();
    } else if (strcmp(command, "news") == 0) {
        market.num_news = 0;
        announce(1, RESOURCE_IRON, 140, now + 2 * HOUR, now + 8 * HOUR);
        announce(2, RESOURCE_WHEAT, 70, now - HOUR, now + 5 * HOUR);
    }
}

int cn_price_count(void)
{
    return market.num_prices;
}

int cn_price_get(int index, cn_price *out)
{
    if (index < 0 || index >= market.num_prices) {
        return 0;
    }
    *out = market.prices[index];
    return 1;
}

int cn_price_point_get(int32_t resource, int index, cn_price_point *out)
{
    if (resource < RESOURCE_MIN || resource >= RESOURCE_MAX || index < 0 || index >= NUM_POINTS ||
        !market.points[resource][index].at) {
        return 0;
    }
    *out = market.points[resource][index];
    return 1;
}

int cn_news_count(void)
{
    return market.num_news;
}

int cn_news_get(int index, cn_news *out)
{
    if (index < 0 || index >= market.num_news) {
        return 0;
    }
    *out = market.news[index];
    return 1;
}

int cn_outside_count(void)
{
    return market.num_outside;
}

int cn_outside_get(int index, cn_outside *out)
{
    if (index < 0 || index >= market.num_outside) {
        return 0;
    }
    *out = market.outside[index];
    return 1;
}
