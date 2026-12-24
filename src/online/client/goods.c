#include "goods.h"

#include "game/resource.h"
#include "online/client/empire.h"
#include "online/client/notices.h"
#include "online/client/session.h"
#include "online/client/text.h"
#include "online/query/room.h"
#include "online/sim.h"
#include "window/online/outside_view.h"

#define MILLIS_PER_DAY (24 * 3600 * 1000LL)

static int is_here(int64_t city)
{
    return city && online_session_is_open() && online_session_place() == ONLINE_PLACE_CITY &&
        online_session_place_id() == city;
}

int online_goods_stored(int64_t city, int resource)
{
    sim_summary summary;
    if (!is_here(city) || resource < RESOURCE_MIN || resource >= RESOURCE_MAX || sim_get_summary(&summary) != SIM_OK) {
        return -1;
    }
    return summary.stored[resource] > 0 ? summary.stored[resource] : 0;
}

int online_goods_outside(int64_t city, int resource, cn_outside *out)
{
    cn_outside outside;
    for (int i = 0; i < cn_outside_count(); i++) {
        if (cn_outside_get(i, &outside) && outside.city == city && outside.resource == resource) {
            if (out) {
                *out = outside;
            }
            return outside.loads;
        }
    }
    return 0;
}

int online_goods_available(int64_t city, int resource)
{
    int stored = online_goods_stored(city, resource);
    return stored < 0 ? -1 : stored + online_goods_outside(city, resource, 0);
}

int online_goods_fitting(int64_t city, int resource)
{
    if (!is_here(city)) {
        return -1;
    }
    int room = sim_get_room(resource) - online_goods_outside(city, resource, 0);
    for (int i = 0; i < cn_shipment_count(); i++) {
        cn_shipment shipment;
        if (cn_shipment_get(i, &shipment) && shipment.to == city && shipment.resource == resource) {
            room -= shipment.quantity;
        }
    }
    for (int i = 0; i < cn_order_count(); i++) {
        cn_order order;
        if (cn_order_get(i, &order) && order.city == city && order.resource == resource && order.side == 0) {
            room -= order.remaining;
        }
    }
    return room > 0 ? room : 0;
}

const uint8_t *online_goods_loss(const cn_outside *outside)
{
    if (!outside->loses_at) {
        return translation_for(TR_ONLINE_OUTSIDE_SAFE);
    }
    return online_text(TR_ONLINE_OUTSIDE_LOSES, online_text_number(outside->loses),
        online_text_until(outside->loses_at), 0);
}

int online_goods_find_price(int resource, cn_price *price)
{
    for (int i = 0; i < cn_price_count(); i++) {
        if (cn_price_get(i, price) && price->resource == resource) {
            return 1;
        }
    }
    return 0;
}

int online_goods_find_trend(const cn_price *price, int *percent)
{
    int64_t a_day_ago = cn_server_time() - MILLIS_PER_DAY;
    int now = price->sells_at ? price->sells_at : price->buys_at;
    int before = 0;
    for (int i = 0; i < price->points; i++) {
        cn_price_point point;
        if (!cn_price_point_get(price->resource, i, &point) || point.at > a_day_ago) {
            break;
        }
        before = price->sells_at ? point.sells_at : point.buys_at;
    }
    if (!now || !before) {
        return 0;
    }
    *percent = (now - before) * 100 / before;
    return 1;
}

int online_goods_find_news(int resource, cn_news *news)
{
    for (int i = 0; i < cn_news_count(); i++) {
        if (cn_news_get(i, news) && news->resource == resource) {
            return 1;
        }
    }
    return 0;
}

const uint8_t *online_goods_news(const cn_news *news)
{
    int is_dear = news->percent > 100;
    int has_begun = news->starts <= cn_server_time();
    translation_key key = has_begun ? (is_dear ? TR_ONLINE_NEWS_SHORTAGE_NOW : TR_ONLINE_NEWS_GLUT_NOW) :
        (is_dear ? TR_ONLINE_NEWS_SHORTAGE : TR_ONLINE_NEWS_GLUT);
    return online_text(key, online_text_resource(news->resource),
        online_text_number(is_dear ? news->percent - 100 : 100 - news->percent),
        online_text_until(has_begun ? news->ends : news->starts));
}

void online_goods_handle_event(const cn_event *event)
{
    const online_city *city = online_empire_find_city(event->city);
    const uint8_t *name = online_empire_city_name(event->city);
    if (event->type == CN_EVENT_CARGO_LOST) {
        online_notices_add(ONLINE_NOTICE_BAD, online_text(TR_ONLINE_CARGO_LOST, name, online_text_number(event->value),
            online_text_resource(event->resource)));
    } else if (event->type == CN_EVENT_CARGO_SACKED && city && city->net.mine) {
        online_notices_add(ONLINE_NOTICE_BAD, online_text(TR_ONLINE_CARGO_SACKED, name,
            online_text_number(event->value), 0));
        window_online_outside_view_burn(event->city, (int) event->value);
    } else if (event->type == CN_EVENT_CARGO_SACKED) {
        online_notices_add(ONLINE_NOTICE_GOOD, online_text(TR_ONLINE_SACKED_CARGO, name,
            online_text_number(event->value), online_text_number(event->extra)));
    } else if (event->type == CN_EVENT_NEWS) {
        cn_news news;
        if (online_goods_find_news(event->resource, &news)) {
            online_notices_add(ONLINE_NOTICE_INFO, online_goods_news(&news));
        }
    }
}
