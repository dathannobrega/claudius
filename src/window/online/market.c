#include "market.h"

#include "game/resource.h"
#include "graphics/screen.h"
#include "graphics/window.h"
#include "input/input.h"
#include "online/client/empire.h"
#include "online/client/net.h"
#include "online/client/notices.h"
#include "online/client/session.h"
#include "online/client/text.h"
#include "online/sim.h"
#include "window/online/notices.h"
#include "window/online/ui.h"

#include <stdlib.h>
#include <string.h>

#define WIDTH_BLOCKS 49
#define HEIGHT_BLOCKS 37
#define MARGIN 16
#define LIST_WIDTH 256
#define LIST_ROW_HEIGHT 21
#define RIGHT_X (MARGIN + LIST_WIDTH + 12)
#define RIGHT_WIDTH (WIDTH_BLOCKS * 16 - RIGHT_X - MARGIN)
#define ROW_HEIGHT 20
#define NOTICES_HEIGHT 48
#define MOVEMENT_ROW_HEIGHT 40
#define MAX_SHOWN_ORDERS 200
#define MAX_QUANTITY 200
#define USUAL_QUANTITY 10
#define MAX_PRICE 10000

enum { SIDE_BUY = 0, SIDE_SELL = 1 };

typedef enum {
    TAB_OFFERS,
    TAB_OWN_ORDERS,
    TAB_SHIPMENTS
} market_tab;

static struct {
    int64_t city;
    int resource;
    market_tab tab;
    int side;
    int quantity;
    int price;
    int rome_quantity;
    int is_waiting;
    int64_t order_to_cancel;
    ui_list sell_list;
    ui_list buy_list;
    ui_list own_list;
    ui_list shipment_list;
} data = { 0, RESOURCE_WHEAT, TAB_OFFERS, SIDE_BUY, USUAL_QUANTITY, 0, USUAL_QUANTITY };

static cn_order sorted[MAX_SHOWN_ORDERS];

/* ---- What there is ---- */

static int compare_ascending(const void *a, const void *b)
{
    const cn_order *order_a = a;
    const cn_order *order_b = b;
    if (order_a->unit_price != order_b->unit_price) {
        return order_a->unit_price < order_b->unit_price ? -1 : 1;
    }
    return order_a->id < order_b->id ? -1 : order_a->id > order_b->id;
}

static int compare_descending(const void *a, const void *b)
{
    const cn_order *order_a = a;
    const cn_order *order_b = b;
    if (order_a->unit_price != order_b->unit_price) {
        return order_a->unit_price > order_b->unit_price ? -1 : 1;
    }
    return order_a->id < order_b->id ? -1 : order_a->id > order_b->id;
}

/** The best ones first */
static int find_orders(int side)
{
    int count = 0;
    for (int i = 0; i < cn_order_count() && count < MAX_SHOWN_ORDERS; i++) {
        if (cn_order_get(i, &sorted[count]) && sorted[count].side == side && sorted[count].resource == data.resource) {
            count++;
        }
    }
    qsort(sorted, count, sizeof(cn_order), side == SIDE_SELL ? compare_ascending : compare_descending);
    return count;
}

static int find_rome(int resource, cn_rome_quota *quota)
{
    for (int i = 0; i < cn_rome_count(); i++) {
        if (cn_rome_get(i, quota) && quota->resource == resource) {
            return 1;
        }
    }
    return 0;
}

/** Only known inside of the city. @return -1 if not */
static int stored_in_city(int resource)
{
    if (!data.city || !online_session_is_open() || online_session_place() != ONLINE_PLACE_CITY ||
        online_session_place_id() != data.city) {
        return -1;
    }
    sim_summary summary;
    sim_get_summary(&summary);
    return summary.stored[resource];
}

/** The server cuts a sale down to what is stored */
static int most_to_order(void)
{
    int stored = data.side == SIDE_SELL ? stored_in_city(data.resource) : -1;
    return stored > 0 && stored < MAX_QUANTITY ? stored : MAX_QUANTITY;
}

static void suggest_order(void)
{
    data.quantity = most_to_order() < USUAL_QUANTITY ? most_to_order() : USUAL_QUANTITY;
    // what would be served at once, or else what Rome pays
    int price = online_empire_best_price(data.resource, data.side == SIDE_BUY ? SIDE_SELL : SIDE_BUY);
    if (!price) {
        price = online_empire_best_price(data.resource, data.side);
    }
    cn_rome_quota quota;
    if (!price && find_rome(data.resource, &quota)) {
        price = data.side == SIDE_BUY ? quota.sells_at : quota.buys_at;
    }
    data.price = price > 0 ? price : 50;
}

/* ---- What the player asks for ---- */

static void on_reply(int reply_code, int64_t id)
{
    data.is_waiting = 0;
}

static void on_order_placed(int reply_code, int64_t id)
{
    data.is_waiting = 0;
    if (reply_code == CN_REPLY_OK) {
        online_notices_add(ONLINE_NOTICE_GOOD, translation_for(TR_ONLINE_ORDER_PLACED));
    }
}

static void on_rome_traded(int reply_code, int64_t id)
{
    data.is_waiting = 0;
    if (reply_code == CN_REPLY_OK) {
        online_notices_add(ONLINE_NOTICE_GOOD, translation_for(TR_ONLINE_ROME_ACCEPTED));
    }
}

static void wait_for(int request, void (*callback)(int reply_code, int64_t id))
{
    if (request > 0) {
        data.is_waiting = 1;
        online_session_await(request, callback);
    }
}

static int can_trade(void)
{
    return data.city && !data.is_waiting && !online_session_is_reconnecting();
}

/* ---- The list of goods ---- */

static void layout_goods(int x, int y)
{
    ui_text(translation_for(TR_ONLINE_GOODS), x + 28, y, FONT_NORMAL_BLACK, 0);
    ui_text_right(translation_for(TR_ONLINE_BEST_BUY), x + LIST_WIDTH - 127, y, 58, FONT_NORMAL_BLACK, 0);
    ui_text_right(translation_for(TR_ONLINE_BEST_SELL), x + LIST_WIDTH - 62, y, 58, FONT_NORMAL_BLACK, 0);
    ui_tooltip(x + LIST_WIDTH - 122, y - 4, 58, 18, translation_for(TR_ONLINE_BEST_BUY_TOOLTIP));
    ui_tooltip(x + LIST_WIDTH - 62, y - 4, 58, 18, translation_for(TR_ONLINE_BEST_SELL_TOOLTIP));
    y += 16;
    ui_inner_panel(x, y, LIST_WIDTH / 16, 29);
    y += 9;
    for (int resource = RESOURCE_MIN; resource < RESOURCE_MAX; resource++) {
        int state = ui_area(ui_name("goods", resource), x + 4, y, LIST_WIDTH - 8, LIST_ROW_HEIGHT);
        int is_selected = resource == data.resource;
        if (is_selected) {
            ui_fill(x + 5, y, LIST_WIDTH - 10, LIST_ROW_HEIGHT, 0xff7a3018);
        }
        if (is_selected || (ui_is_drawing() && (state & UI_HOVERED))) {
            ui_frame(x + 5, y, LIST_WIDTH - 10, LIST_ROW_HEIGHT, is_selected ? COLOR_FONT_YELLOW : COLOR_WHITE);
        }
        if (state & UI_CLICKED) {
            data.resource = resource;
            suggest_order();
        }
        ui_image_in(resource_get_data(resource)->image.icon, x + 8, y + 1, 20, 19);
        ui_text_fit(online_text_resource(resource), x + 32, y + 5, LIST_WIDTH - 156, FONT_NORMAL_WHITE, 0);
        int buy = online_empire_best_price(resource, SIDE_BUY);
        int sell = online_empire_best_price(resource, SIDE_SELL);
        const uint8_t *none = (const uint8_t *) "-";
        ui_text_right(buy ? online_text_number(buy) : none, x + LIST_WIDTH - 122, y + 5, 54, FONT_NORMAL_WHITE, 0);
        ui_text_right(sell ? online_text_number(sell) : none, x + LIST_WIDTH - 66, y + 5, 54, FONT_NORMAL_WHITE, 0);
        y += LIST_ROW_HEIGHT;
    }
}

/* ---- Rome ---- */

static void layout_rome(int x, int y)
{
    cn_rome_quota quota;
    ui_text(translation_for(TR_ONLINE_ROME), x, y + 6, FONT_NORMAL_BROWN, 0);
    if (!find_rome(data.resource, &quota) || (!quota.buys_at && !quota.sells_at)) {
        ui_text_fit(translation_for(TR_ONLINE_ROME_NO_TRADE), x + 60, y + 6, RIGHT_WIDTH - 60, FONT_NORMAL_BLACK, 0);
        return;
    }
    int most = quota.sells_left > quota.buys_left ? quota.sells_left : quota.buys_left;
    ui_text(translation_for(TR_ONLINE_QUANTITY), x + 60, y + 6, FONT_NORMAL_BLACK, 0);
    data.rome_quantity = ui_large_spinner("rome quantity", x + 150, y, 170, data.rome_quantity, 1, most > 1 ? most : 1,
        1, 10);
    ui_text_fit(online_text(TR_ONLINE_ROME_RENEWS, online_text_until_short(quota.renews), 0, 0), x + 332, y + 6,
        RIGHT_WIDTH - 332, FONT_NORMAL_BLACK, 0);
    y += 30;
    int width = (RIGHT_WIDTH - 8) / 2;
    int quantity = data.rome_quantity;
    int can_buy = can_trade() && quota.sells_at > 0 && quota.sells_left >= quantity;
    int can_sell = can_trade() && quota.buys_at > 0 && quota.buys_left >= quantity;
    if (ui_button("buy from rome", x, y, width, 26, quota.sells_at > 0 ? online_text(TR_ONLINE_BUY_FROM_ROME,
        online_text_number((int64_t) quantity * quota.sells_at), 0, 0) : translation_for(TR_ONLINE_ROME_DOES_NOT_SELL),
        can_buy ? 0 : UI_DISABLED)) {
        wait_for(cn_trade_with_rome(data.city, SIDE_BUY, data.resource, quantity), on_rome_traded);
    }
    if (ui_button("sell to rome", x + width + 8, y, width, 26, quota.buys_at > 0 ? online_text(TR_ONLINE_SELL_TO_ROME,
        online_text_number((int64_t) quantity * quota.buys_at), 0, 0) : translation_for(TR_ONLINE_ROME_DOES_NOT_BUY),
        can_sell ? 0 : UI_DISABLED)) {
        wait_for(cn_trade_with_rome(data.city, SIDE_SELL, data.resource, quantity), on_rome_traded);
    }
    y += 32;
    if (quota.sells_at > 0) {
        ui_text_centered(online_text(TR_ONLINE_ROME_QUOTA, online_text_number(quota.sells_at),
            online_text_number(quota.sells_left), 0), x, y, width, FONT_NORMAL_BLACK, 0);
    }
    if (quota.buys_at > 0) {
        ui_text_centered(online_text(TR_ONLINE_ROME_QUOTA, online_text_number(quota.buys_at),
            online_text_number(quota.buys_left), 0), x + width + 8, y, width, FONT_NORMAL_BLACK, 0);
    }
}

/* ---- The offers of the players ---- */

static void take_offer(const cn_order *order)
{
    if (order->mine) {
        return;
    }
    data.side = order->side == SIDE_SELL ? SIDE_BUY : SIDE_SELL;
    data.price = order->unit_price;
    data.quantity = order->remaining > most_to_order() ? most_to_order() : order->remaining;
}

/** Cities that the server governs sell what their land gives, and buy the rest but concrete, which has no price */
static int is_traded_by_neighbours(int resource, int side)
{
    if (resource == RESOURCE_CONCRETE) {
        return 0;
    }
    for (int i = 0; i < online_empire_city_count(); i++) {
        const online_city *city = online_empire_city(i);
        const online_slot *slot = online_empire_slot(city->slot_index);
        if (city->net.neighbour && slot && online_empire_slot_produces(slot, resource) == (side == SIDE_SELL)) {
            return 1;
        }
    }
    return 0;
}

static void layout_offers_side(int side, ui_list *list, int x, int y, int width, int height)
{
    ui_text_fit(translation_for(side == SIDE_SELL ? TR_ONLINE_OFFERS_SELL : TR_ONLINE_OFFERS_BUY), x, y, width,
        FONT_NORMAL_BLACK, 0);
    y += 16;
    height = (height - 16) / 16 * 16;
    ui_inner_panel(x, y, width / 16, height / 16);
    int count = find_orders(side);
    if (!count) {
        translation_key key = is_traded_by_neighbours(data.resource, side) ? TR_ONLINE_NEIGHBOUR_NO_OFFERS :
            TR_ONLINE_NO_OFFERS;
        ui_text_lines(translation_for(key), x + 10, y + 12, width - 24, FONT_NORMAL_PLAIN,
            UI_COLOR_DIM);
        return;
    }
    int list_height = height - 12;
    int visible = ui_list_visible_rows(list_height, ROW_HEIGHT);
    int first = ui_list_begin(list, x + 6, y + 6, width - 10, list_height, ROW_HEIGHT, count);
    int row_width = width - 12 - (count > visible ? 30 : 0);
    for (int i = first; i < count && i < first + visible; i++) {
        int row_y = y + 7 + (i - first) * ROW_HEIGHT;
        int state = ui_area(ui_name(side == SIDE_SELL ? "sell offer" : "buy offer", i), x + 6, row_y, row_width,
            ROW_HEIGHT);
        if (ui_is_drawing() && (state & UI_HOVERED) && !sorted[i].mine) {
            ui_frame(x + 6, row_y, row_width, ROW_HEIGHT, COLOR_WHITE);
        }
        const online_city *trader = online_empire_find_city(sorted[i].city);
        int is_neighbour = trader && trader->net.neighbour;
        font_t font = sorted[i].mine ? FONT_NORMAL_PLAIN : FONT_NORMAL_WHITE;
        color_t color = sorted[i].mine ? UI_COLOR_DIM : 0;
        ui_text_right(online_text_number(sorted[i].unit_price), x + 6, row_y + 5, 40, font, color);
        ui_text_right(online_text(TR_ONLINE_TIMES, online_text_number(sorted[i].remaining), 0, 0), x + 48, row_y + 5,
            48,
            font, color);
        ui_text_fit(online_empire_city_name(sorted[i].city), x + 104, row_y + 5, row_width - 102,
            is_neighbour ? FONT_NORMAL_PLAIN : font, is_neighbour ? UI_COLOR_NEIGHBOUR : color);
        ui_tooltip(x + 6, row_y, row_width, ROW_HEIGHT, translation_for(sorted[i].mine ? TR_ONLINE_OWN_OFFER :
            is_neighbour ? TR_ONLINE_NEIGHBOUR_OFFER : TR_ONLINE_TAKE_OFFER));
        if (state & UI_CLICKED) {
            take_offer(&sorted[i]);
        }
    }
}

static void layout_new_order(int x, int y)
{
    ui_text(translation_for(TR_ONLINE_NEW_ORDER), x, y + 6, FONT_NORMAL_BROWN, 0);
    int width = 110;
    int sides[] = { SIDE_BUY, SIDE_SELL };
    static const char *names[] = { "side buy", "side sell" };
    static const translation_key texts[] = { TR_ONLINE_BUY, TR_ONLINE_SELL };
    for (int i = 0; i < 2; i++) {
        if (ui_button(names[i], x + 150 + i * (width + 6), y, width, 25, translation_for(texts[i]),
            data.side == sides[i] ? UI_SELECTED : 0)) {
            data.side = sides[i];
            suggest_order();
        }
    }
    y += 32;
    ui_text(translation_for(TR_ONLINE_QUANTITY), x, y + 6, FONT_NORMAL_BLACK, 0);
    data.quantity = ui_large_spinner("quantity", x + 84, y, 160, data.quantity, 1, most_to_order(), 1, 10);
    ui_text(translation_for(TR_ONLINE_PRICE), x + 256, y + 6, FONT_NORMAL_BLACK, 0);
    data.price = ui_large_spinner("price", x + 316, y, 160, data.price, 1, MAX_PRICE, 1, 10);
    y += 34;
    const uint8_t *total = online_text_number((int64_t) data.quantity * data.price);
    const uint8_t *explanation = data.side == SIDE_BUY ? online_text(TR_ONLINE_ESCROW_BUY, total, 0, 0) :
        online_text(TR_ONLINE_ESCROW_SELL, online_text_number(data.quantity), online_text_resource(data.resource),
            total);
    ui_text_lines(explanation, x, y, RIGHT_WIDTH - 170, FONT_NORMAL_BLACK, 0);
    int can_place = can_trade();
    if (ui_button("place order", x + RIGHT_WIDTH - 156, y, 156, 28,
        translation_for(data.is_waiting ? TR_ONLINE_WAITING : TR_ONLINE_PLACE_ORDER), can_place ? 0 : UI_DISABLED)) {
        wait_for(cn_place_order(data.city, data.side, data.resource, data.quantity, data.price), on_order_placed);
    }
}

/* ---- Own orders and shipments ---- */

static void layout_own_orders(int x, int y, int height)
{
    height = height / 16 * 16;
    ui_inner_panel(x, y, RIGHT_WIDTH / 16, height / 16);
    int count = 0;
    for (int i = 0; i < cn_order_count() && count < MAX_SHOWN_ORDERS; i++) {
        if (cn_order_get(i, &sorted[count]) && sorted[count].mine) {
            count++;
        }
    }
    if (!count) {
        ui_text_lines(translation_for(TR_ONLINE_NO_OWN_ORDERS), x + 14, y + 14, RIGHT_WIDTH - 40, FONT_NORMAL_WHITE, 0);
        return;
    }
    int list_height = height - 12;
    int visible = ui_list_visible_rows(list_height, MOVEMENT_ROW_HEIGHT);
    int first = ui_list_begin(&data.own_list, x + 6, y + 6, RIGHT_WIDTH - 24, list_height, MOVEMENT_ROW_HEIGHT, count);
    for (int i = first; i < count && i < first + visible; i++) {
        const cn_order *order = &sorted[i];
        int row_y = y + 8 + (i - first) * MOVEMENT_ROW_HEIGHT;
        ui_resource_icon(order->resource, x + 12, row_y + 5);
        ui_text_fit(online_text(order->side == SIDE_SELL ? TR_ONLINE_OWN_SELL : TR_ONLINE_OWN_BUY,
            online_text_number(order->remaining), online_text_resource(order->resource),
            online_text_number(order->unit_price)), x + 48, row_y + 5, RIGHT_WIDTH - 210, FONT_NORMAL_WHITE, 0);
        ui_text_fit(online_empire_city_name(order->city), x + 48, row_y + 21, RIGHT_WIDTH - 210, FONT_NORMAL_PLAIN,
            UI_COLOR_DIM);
        if (ui_button(ui_name("cancel order", i), x + RIGHT_WIDTH - 156, row_y + 6, 100, 25,
            translation_for(TR_ONLINE_CANCEL), can_trade() ? 0 : UI_DISABLED)) {
            wait_for(cn_cancel_order(order->id), on_reply);
        }
    }
}

static int is_own_city(int64_t id)
{
    const online_city *city = online_empire_find_city(id);
    return city && city->net.mine;
}

static void layout_shipments(int x, int y, int height)
{
    static cn_shipment own[MAX_SHOWN_ORDERS];
    height = height / 16 * 16;
    ui_inner_panel(x, y, RIGHT_WIDTH / 16, height / 16);
    int count = 0;
    for (int i = 0; i < cn_shipment_count() && count < MAX_SHOWN_ORDERS; i++) {
        if (cn_shipment_get(i, &own[count]) && (is_own_city(own[count].from) || is_own_city(own[count].to))) {
            count++;
        }
    }
    if (!count) {
        ui_text_lines(translation_for(TR_ONLINE_NO_SHIPMENTS), x + 14, y + 14, RIGHT_WIDTH - 40, FONT_NORMAL_WHITE, 0);
        return;
    }
    int list_height = height - 12;
    int visible = ui_list_visible_rows(list_height, MOVEMENT_ROW_HEIGHT);
    int first = ui_list_begin(&data.shipment_list, x + 6, y + 6, RIGHT_WIDTH - 24, list_height, MOVEMENT_ROW_HEIGHT,
        count);
    for (int i = first; i < count && i < first + visible; i++) {
        int row_y = y + 8 + (i - first) * MOVEMENT_ROW_HEIGHT;
        int is_incoming = is_own_city(own[i].to);
        ui_resource_icon(own[i].resource, x + 12, row_y + 5);
        ui_text_fit(online_text(is_incoming ? TR_ONLINE_COMES_FROM : TR_ONLINE_GOES_TO,
            online_text_number(own[i].quantity), online_text_resource(own[i].resource),
            online_empire_city_name(is_incoming ? own[i].from : own[i].to)), x + 48, row_y + 5, RIGHT_WIDTH - 90,
            FONT_NORMAL_WHITE, 0);
        int is_held = own[i].held_until != 0;
        translation_key key = is_held ? TR_ONLINE_HELD_FOR : own[i].by_sea ? TR_ONLINE_ARRIVES_BY_SEA :
            TR_ONLINE_ARRIVES_BY_LAND;
        ui_text_fit(online_text(key, online_text_until(is_held ? own[i].held_until : own[i].arrives), 0, 0), x + 48,
            row_y + 21, RIGHT_WIDTH - 90, FONT_NORMAL_PLAIN, is_held ? UI_COLOR_ALERT : UI_COLOR_DIM);
    }
}

/* ---- The window ---- */

static void layout_header(int x, int y)
{
    const online_city *city = online_empire_find_city(data.city);
    ui_text_fit(city ? online_text(TR_ONLINE_MARKET_OF, city->name, 0, 0) : translation_for(TR_ONLINE_MARKET),
        x + MARGIN, y + 14, 400, FONT_LARGE_BLACK, 0);
    if (city) {
        ui_text_right(online_text(TR_ONLINE_ESCROW_IS, online_text_number(city->net.escrow), 0, 0),
            x + 420, y + 20, WIDTH_BLOCKS * 16 - 420 - 134, FONT_NORMAL_BLACK, 0);
        ui_tooltip(x + 420, y + 12, WIDTH_BLOCKS * 16 - 420 - 134, 24, translation_for(TR_ONLINE_ESCROW_TOOLTIP));
    }
}

/** The newest notices, after what matters the most to a merchant: that no ship leaves or arrives */
static void layout_messages(int x, int y, int width)
{
    cn_blockade blockade;
    if (data.city && online_notices_count() < 2 && online_empire_find_blockade(data.city, &blockade)) {
        ui_text_fit(online_text(TR_ONLINE_MARKET_CLOSED, online_text_until(blockade.ends), 0, 0), x, y, width,
            FONT_NORMAL_PLAIN, 0xffa01000);
        y += 16;
    }
    window_online_notices_layout_last(x, y, width);
}

static void layout_resource_title(int x, int y)
{
    ui_resource_icon(data.resource, x, y - 4);
    ui_text(online_text_resource(data.resource), x + 34, y + 4, FONT_NORMAL_BROWN, 0);
    int stored = stored_in_city(data.resource);
    if (stored >= 0) {
        ui_text_right(online_text(TR_ONLINE_STORED, online_text_number(stored), 0, 0), x + RIGHT_WIDTH / 2, y + 4,
            RIGHT_WIDTH / 2, FONT_NORMAL_BLACK, 0);
    }
}

static void layout(void)
{
    int x, y;
    ui_dialog(WIDTH_BLOCKS, HEIGHT_BLOCKS, (const uint8_t *) "", &x, &y);
    layout_header(x, y);
    if (ui_button("close", x + WIDTH_BLOCKS * 16 - 116, y + 12, 100, 26, translation_for(TR_ONLINE_CLOSE), 0)) {
        window_go_back();
        return;
    }
    layout_goods(x + MARGIN, y + 54);

    int right = x + RIGHT_X;
    static const translation_key names[] = { TR_ONLINE_TAB_OFFERS, TR_ONLINE_TAB_OWN_ORDERS, TR_ONLINE_TAB_SHIPMENTS };
    static const char *tabs[] = { "tab offers", "tab own orders", "tab shipments" };
    int tab_width = (RIGHT_WIDTH - 12) / 3;
    for (int i = 0; i < 3; i++) {
        if (ui_button(tabs[i], right + i * (tab_width + 6), y + 48, tab_width, 26, translation_for(names[i]),
            data.tab == (market_tab) i ? UI_SELECTED : 0)) {
            data.tab = (market_tab) i;
        }
    }
    int top = y + 84;
    int bottom = y + HEIGHT_BLOCKS * 16 - NOTICES_HEIGHT;
    layout_messages(x + MARGIN + 4, bottom + 5, WIDTH_BLOCKS * 16 - 2 * MARGIN - 8);
    if (data.tab == TAB_OWN_ORDERS) {
        layout_own_orders(right, top, bottom - top);
        return;
    }
    if (data.tab == TAB_SHIPMENTS) {
        layout_shipments(right, top, bottom - top);
        return;
    }
    layout_resource_title(right, top);
    int list_width = (RIGHT_WIDTH - 8) / 2 / 16 * 16;
    layout_offers_side(SIDE_SELL, &data.sell_list, right, top + 28, list_width, 196);
    layout_offers_side(SIDE_BUY, &data.buy_list, right + RIGHT_WIDTH - list_width, top + 28, list_width, 196);
    ui_line(right, top + 232, RIGHT_WIDTH);
    layout_new_order(right, top + 240);
    ui_line(right, top + 356, RIGHT_WIDTH);
    layout_rome(right, top + 364);
}

static void draw_background(void)
{
    ui_draw_over(layout);
}

static void draw_foreground(void)
{
    window_request_refresh();
}

static void handle_input(const mouse *m, const hotkeys *h)
{
    ui_handle_input(layout, m, h);
    if (window_is(WINDOW_ONLINE_MARKET) && input_go_back_requested(m, h)) {
        window_go_back();
    }
}

void window_online_market_show(int64_t city)
{
    if (!is_own_city(city)) {
        city = 0;
    }
    data.city = city;
    data.is_waiting = 0;
    suggest_order();
    window_type window = {
        WINDOW_ONLINE_MARKET,
        draw_background,
        draw_foreground,
        handle_input,
        ui_get_tooltip
    };
    window_show(&window);
}
