#include "fake_net.h"

#include "game/resource.h"

#include <string.h>

#define HOUR 3600000ll
#define NUM_POINTS (24 * 7)
#define MAX_OUTSIDE 8

static struct {
    cn_price prices[RESOURCE_MAX];
    int num_prices;
    cn_price_point points[RESOURCE_MAX][NUM_POINTS];
    cn_news news[2];
    int num_news;
    cn_outside outside[MAX_OUTSIDE];
    int num_outside;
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
