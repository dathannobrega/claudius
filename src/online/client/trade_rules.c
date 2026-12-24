#include "trade_rules.h"

#include "game/resource.h"
#include "online/client/empire.h"
#include "online/client/goods.h"
#include "online/client/text.h"

#define USUAL_AMOUNT 20

int online_rules_find(int64_t city, int resource, cn_trade_rule *rule)
{
    for (int i = 0; i < cn_trade_rule_count(); i++) {
        if (cn_trade_rule_get(i, rule) && rule->city == city && rule->resource == resource) {
            return 1;
        }
    }
    return 0;
}

static int loads_on_way(int64_t city, int resource)
{
    int loads = 0;
    for (int i = 0; i < cn_shipment_count(); i++) {
        cn_shipment shipment;
        if (cn_shipment_get(i, &shipment) && shipment.to == city && shipment.resource == resource) {
            loads += shipment.quantity;
        }
    }
    return loads;
}

/** Loads that the governor buys by himself. As the server sees it, only if he pays at least as much as the rule */
static int loads_by_hand(const cn_trade_rule *rule)
{
    int loads = 0;
    for (int i = 0; i < cn_order_count(); i++) {
        cn_order order;
        if (cn_order_get(i, &order) && order.city == rule->city && order.resource == rule->resource &&
            order.side == ONLINE_RULE_BUYS && order.unit_price >= rule->unit_price && !cn_order_is_of_rule(order.id)) {
            loads += order.remaining;
        }
    }
    return loads;
}

static const uint8_t *describe_last_hour(const cn_trade_rule *rule)
{
    return online_text(TR_ONLINE_RULE_LAST_HOUR, online_text_number(rule->loads), online_text_number(rule->denarii), 0);
}

static void set_trading(const cn_trade_rule *rule, online_rule_situation *situation)
{
    int on_way = rule->side == ONLINE_RULE_BUYS ? loads_on_way(rule->city, rule->resource) : 0;
    situation->mood = ONLINE_RULE_TRADES;
    situation->title = translation_for(rule->side == ONLINE_RULE_SELLS ? TR_ONLINE_RULE_SELLING :
        TR_ONLINE_RULE_BUYING);
    if (rule->loads) {
        situation->detail = describe_last_hour(rule);
        situation->help = translation_for(TR_ONLINE_RULE_LAST_HOUR_HELP);
    }
    if (on_way) {
        situation->help = situation->detail;
        situation->detail = online_text(TR_ONLINE_RULE_ON_WAY, online_text_number(on_way), 0, 0);
    }
}

static void set_stopped(online_rule_situation *situation, translation_key title, const uint8_t *help)
{
    situation->mood = ONLINE_RULE_STOPPED;
    situation->title = translation_for(title);
    situation->help = help;
}

/** Its order is in the market, and the others there decide */
static void describe_waiting(const cn_trade_rule *rule, online_rule_situation *situation)
{
    int is_sale = rule->side == ONLINE_RULE_SELLS;
    int best = online_empire_best_price(rule->resource, is_sale ? ONLINE_RULE_BUYS : ONLINE_RULE_SELLS);
    int missing = is_sale ? rule->unit_price - best : best - rule->unit_price;
    cn_blockade blockade;
    if (best && missing <= 0) {
        if (online_empire_find_blockade(rule->city, &blockade)) {
            set_stopped(situation, TR_ONLINE_RULE_PORT_CLOSED, translation_for(TR_ONLINE_RULE_PORT_CLOSED_HELP));
            return;
        }
        set_trading(rule, situation);
        if (!situation->detail) {
            situation->title = translation_for(TR_ONLINE_RULE_NEXT_MONTH);
            situation->help = translation_for(TR_ONLINE_RULE_NEW_HELP);
        }
    } else if (rule->loads || (!is_sale && loads_on_way(rule->city, rule->resource))) {
        // whoever wants it takes what waits in the market, and is never seen there
        set_trading(rule, situation);
    } else if (!best) {
        set_stopped(situation, is_sale ? TR_ONLINE_RULE_NOBODY_BUYS : TR_ONLINE_RULE_NOBODY_SELLS,
            translation_for(TR_ONLINE_RULE_NOBODY_HELP));
    } else {
        set_stopped(situation, TR_ONLINE_RULE_SHORT,
            online_text(is_sale ? TR_ONLINE_RULE_STOPPED_SELL : TR_ONLINE_RULE_STOPPED_BUY, online_text_number(best),
                online_text_number(rule->unit_price), 0));
        situation->title = online_text(TR_ONLINE_RULE_SHORT, online_text_number(missing), 0, 0);
        situation->accept_price = best;
    }
}

/** It had nothing to do when the month ended. Since then the city may have used what it had */
static void describe_satisfied(const cn_trade_rule *rule, online_rule_situation *situation)
{
    if (rule->side == ONLINE_RULE_SELLS) {
        situation->title = online_text(TR_ONLINE_RULE_NOTHING_TO_SELL, online_text_number(rule->amount), 0, 0);
        situation->help = translation_for(TR_ONLINE_RULE_NOTHING_HELP);
        situation->detail = rule->loads ? describe_last_hour(rule) : 0;
        return;
    }
    int on_way = loads_on_way(rule->city, rule->resource);
    int available = online_goods_available(rule->city, rule->resource);
    int by_hand = loads_by_hand(rule);
    int is_short = available >= 0 && available + on_way < rule->amount;
    if (is_short && by_hand) {
        situation->title = translation_for(TR_ONLINE_RULE_ORDER_BY_HAND);
        situation->detail = online_text(TR_ONLINE_RULE_ORDER_LOADS, online_text_number(by_hand), 0, 0);
        situation->help = translation_for(TR_ONLINE_RULE_ORDER_BY_HAND_HELP);
    } else if (on_way) {
        set_trading(rule, situation);
    } else if (is_short) {
        describe_waiting(rule, situation);
    } else {
        situation->title = translation_for(TR_ONLINE_RULE_COMPLETE);
        situation->help = translation_for(TR_ONLINE_RULE_COMPLETE_HELP);
        situation->detail = rule->loads ? describe_last_hour(rule) : 0;
    }
}

void online_rules_describe(const cn_trade_rule *rule, online_rule_situation *situation)
{
    online_rule_situation nothing = { ONLINE_RULE_IDLE, translation_for(TR_ONLINE_RULE_NEW), 0,
        translation_for(TR_ONLINE_RULE_NEW_HELP), 0 };
    *situation = nothing;
    cn_rule_limits limits = { 0, 0, 0, 0, 0 };
    cn_rule_limits_get(rule->city, &limits);
    if (limits.is_paused) {
        situation->title = translation_for(TR_ONLINE_RULE_PAUSED);
        situation->help = translation_for(TR_ONLINE_RULES_PAUSE_HELP);
        return;
    }
    switch (rule->state) {
        case CN_RULE_NEW:
            break;
        case CN_RULE_TRADING:
            set_trading(rule, situation);
            break;
        case CN_RULE_WAITING:
            describe_waiting(rule, situation);
            break;
        case CN_RULE_SATISFIED:
            describe_satisfied(rule, situation);
            break;
        case CN_RULE_NO_MONEY:
            set_stopped(situation, TR_ONLINE_RULE_NO_MONEY,
                online_text(TR_ONLINE_RULE_NO_MONEY_HELP, online_text_number(limits.treasury), 0, 0));
            break;
        case CN_RULE_NO_BUDGET:
            set_stopped(situation, TR_ONLINE_RULE_NO_BUDGET, translation_for(TR_ONLINE_RULE_NO_BUDGET_HELP));
            break;
        case CN_RULE_NO_ROOM:
            set_stopped(situation, TR_ONLINE_RULE_NO_ROOM, translation_for(TR_ONLINE_RULE_NO_ROOM_HELP));
            break;
        default:
            break;
    }
    if (!situation->detail && situation->mood == ONLINE_RULE_STOPPED && rule->loads) {
        situation->detail = describe_last_hour(rule);
    }
}

int online_rules_set(const cn_trade_rule *rule)
{
    return cn_set_trade_rule(rule->city, rule->side, rule->resource, rule->unit_price, rule->amount);
}

static int find_quota(int resource, cn_rome_quota *quota)
{
    for (int i = 0; i < cn_rome_count(); i++) {
        if (cn_rome_get(i, quota) && quota->resource == resource) {
            return 1;
        }
    }
    return 0;
}

int online_rules_price_range(int resource, int *lowest, int *highest)
{
    cn_rome_quota quota;
    *lowest = *highest = 1;
    if (!find_quota(resource, &quota) || quota.highest_price <= 1) {
        return 0;
    }
    *lowest = quota.lowest_price;
    *highest = quota.highest_price;
    return 1;
}

/** Loads that a rule still has to buy, after what the city has, waits for and has asked for */
static int find_missing(const cn_trade_rule *rule)
{
    int missing = rule->amount - online_goods_available(rule->city, rule->resource) -
        loads_on_way(rule->city, rule->resource);
    for (int i = 0; i < cn_order_count(); i++) {
        cn_order order;
        if (cn_order_get(i, &order) && order.city == rule->city && order.resource == rule->resource &&
            order.side == ONLINE_RULE_BUYS && order.unit_price >= rule->unit_price) {
            missing -= order.remaining;
        }
    }
    return missing;
}

const uint8_t *online_rules_warning(const cn_trade_rule *rule)
{
    if (rule->side == ONLINE_RULE_SELLS) {
        cn_rome_quota quota;
        int limit = find_quota(rule->resource, &quota) ? quota.hidden_above : 0;
        return limit && rule->unit_price > limit ?
            online_text(TR_ONLINE_RULE_ROME_SELLS, online_text_number(limit), 0, 0) : 0;
    }
    int fitting = online_goods_fitting(rule->city, rule->resource);
    return fitting >= 0 && find_missing(rule) > fitting ?
        online_text(TR_ONLINE_RULE_ROOM, online_text_number(fitting), 0, 0) : 0;
}

/** Something to buy, whatever it has, and never the food that the city lives on */
static int suggest_amount(int64_t city, int resource, int side)
{
    int available = online_goods_available(city, resource);
    if (available < 0) {
        available = 0;
    }
    if (side == ONLINE_RULE_BUYS) {
        return available / 10 * 10 + USUAL_AMOUNT;
    }
    int half = available / 20 * 10;
    return resource_is_food(resource) && half > USUAL_AMOUNT ? half : USUAL_AMOUNT;
}

void online_rules_suggest(int64_t city, int resource, int side, cn_trade_rule *rule)
{
    int price = online_empire_best_price(resource, side == ONLINE_RULE_BUYS ? ONLINE_RULE_SELLS : ONLINE_RULE_BUYS);
    cn_price usual;
    if (!price && online_goods_find_price(resource, &usual)) {
        price = side == ONLINE_RULE_BUYS ? usual.sells_at : usual.buys_at;
    }
    cn_rome_quota quota;
    if (!price && find_quota(resource, &quota)) {
        price = side == ONLINE_RULE_BUYS ? quota.sells_at : quota.buys_at;
    }
    int lowest, highest;
    online_rules_price_range(resource, &lowest, &highest);
    price = price < lowest ? lowest : price > highest ? highest : price;
    cn_trade_rule suggested = { city, resource, side, price, suggest_amount(city, resource, side), CN_RULE_NEW, 0, 0 };
    *rule = suggested;
}
