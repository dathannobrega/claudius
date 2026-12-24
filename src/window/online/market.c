#include "market.h"

#include "game/resource.h"
#include "graphics/panel.h"
#include "graphics/screen.h"
#include "graphics/window.h"
#include "input/input.h"
#include "online/client/empire.h"
#include "online/client/goods.h"
#include "online/client/net.h"
#include "online/client/notices.h"
#include "online/client/session.h"
#include "online/client/text.h"
#include "online/client/trade_rules.h"
#include "online/sim.h"
#include "window/online/market_prices.h"
#include "window/online/notices.h"
#include "window/online/trade_rule.h"
#include "window/online/ui.h"

#include <stdlib.h>
#include <string.h>

#define WIDTH_BLOCKS 49
#define HEIGHT_BLOCKS 37        /* All that fits on the smallest screen */
#define MORE_BLOCKS 4           /* Rows that are easier to hit, where there is room */
#define MARGIN 16
#define LIST_WIDTH 256
#define LIST_ROW_HEIGHT 21
#define LARGE_ROW_HEIGHT 24
#define RIGHT_X (MARGIN + LIST_WIDTH + 12)
#define RIGHT_WIDTH (WIDTH_BLOCKS * 16 - RIGHT_X - MARGIN)
#define ROW_HEIGHT 20
#define NOTICES_HEIGHT 48
#define MOVEMENT_ROW_HEIGHT 40
#define MAX_SHOWN_ORDERS 200
#define MAX_QUANTITY 200
#define USUAL_QUANTITY 10
#define RULE_BUTTON_WIDTH 72

enum { SIDE_BUY = 0, SIDE_SELL = 1 };

typedef enum {
    TAB_OFFERS,
    TAB_PRICES,
    TAB_OWN_ORDERS,
    TAB_SHIPMENTS,
    NUM_TABS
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
    ui_list sell_list;
    ui_list buy_list;
    ui_list own_list;
    ui_list shipment_list;
} data = { 0, RESOURCE_WHEAT, TAB_OFFERS, SIDE_BUY, USUAL_QUANTITY, 0, USUAL_QUANTITY };

static cn_order sorted[MAX_SHOWN_ORDERS];

static int more_blocks(void)
{
    return screen_height() >= (HEIGHT_BLOCKS + MORE_BLOCKS) * BLOCK_SIZE ? MORE_BLOCKS : 0;
}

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

/** Only known inside of the city. @return 0 if not */
static int get_city(sim_summary *summary)
{
    if (!data.city || !online_session_is_open() || online_session_place() != ONLINE_PLACE_CITY ||
        online_session_place_id() != data.city) {
        return 0;
    }
    return sim_get_summary(summary) == SIM_OK;
}

/** @return how many of `quantity` more loads would have to wait outside of the walls */
static int find_overflow(int quantity)
{
    int fitting = online_goods_fitting(data.city, data.resource);
    return fitting < 0 || fitting >= quantity ? 0 : quantity - fitting;
}

/** Those that the server accepts for an order */
static void find_prices(int *lowest, int *highest)
{
    cn_rome_quota quota;
    *lowest = *highest = 1;
    if (find_rome(data.resource, &quota)) {
        *lowest = quota.lowest_price;
        *highest = quota.highest_price;
    }
}

/** The server cuts a sale down to what there is */
static int most_to_order(void)
{
    int available = data.side == SIDE_SELL ? online_goods_available(data.city, data.resource) : -1;
    return available > 0 && available < MAX_QUANTITY ? available : MAX_QUANTITY;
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

static void wait_for(const char *button, int request, void (*callback)(int reply_code, int64_t id))
{
    if (request > 0) {
        data.is_waiting = 1;
        online_session_await(request, callback);
        ui_button_waits(button, request);
    }
}

/** @return 0 if the player can ask for something */
static const uint8_t *why_no_trade(void)
{
    return !data.city ? translation_for(TR_ONLINE_MARKET_NEEDS_CITY) :
        online_session_is_reconnecting() ? translation_for(TR_ONLINE_NOT_CONNECTED) :
        data.is_waiting ? translation_for(TR_ONLINE_WAITING_HELP) : 0;
}

/** Of what the city does not have it can neither sell nor pay anything */
static const uint8_t *why_no_order(void)
{
    sim_summary summary;
    int lowest, highest;
    find_prices(&lowest, &highest);
    if (why_no_trade()) {
        return why_no_trade();
    } else if (highest <= 1) {
        return translation_for(TR_ONLINE_NOT_TRADED);
    } else if (!get_city(&summary)) {
        return 0;
    } else if (data.side == SIDE_SELL) {
        return online_goods_available(data.city, data.resource) > 0 ? 0 : online_text_reply(CN_REPLY_NO_GOODS);
    }
    return summary.treasury >= (int64_t) data.quantity * data.price ? 0 : online_text_reply(CN_REPLY_NO_MONEY);
}

/* ---- The list of goods ---- */

static void layout_goods(int x, int y)
{
    const int row_height = more_blocks() ? LARGE_ROW_HEIGHT : LIST_ROW_HEIGHT;
    const int text_y = (row_height - 11) / 2;
    ui_text(translation_for(TR_ONLINE_GOODS), x + 28, y, FONT_NORMAL_BLACK, 0);
    ui_text_right(translation_for(TR_ONLINE_BEST_BUY), x + LIST_WIDTH - 127, y, 58, FONT_NORMAL_BLACK, 0);
    ui_text_right(translation_for(TR_ONLINE_BEST_SELL), x + LIST_WIDTH - 62, y, 58, FONT_NORMAL_BLACK, 0);
    ui_tooltip(x + LIST_WIDTH - 122, y - 4, 58, 18, translation_for(TR_ONLINE_BEST_BUY_TOOLTIP));
    ui_tooltip(x + LIST_WIDTH - 62, y - 4, 58, 18, translation_for(TR_ONLINE_BEST_SELL_TOOLTIP));
    y += 16;
    ui_inner_panel(x, y, LIST_WIDTH / 16, 29 + more_blocks());
    y += 9;
    ui_group(x, y, LIST_WIDTH, row_height * (RESOURCE_MAX - RESOURCE_MIN));
    for (int resource = RESOURCE_MIN; resource < RESOURCE_MAX; resource++) {
        int state = ui_area(ui_name("goods", resource), x + 4, y, LIST_WIDTH - 8, row_height);
        int is_selected = resource == data.resource;
        if (is_selected) {
            ui_mark_selected();
            ui_fill(x + 5, y, LIST_WIDTH - 10, row_height, 0xff7a3018);
        }
        if (is_selected || (ui_is_drawing() && (state & UI_HOVERED))) {
            ui_frame(x + 5, y, LIST_WIDTH - 10, row_height, is_selected ? COLOR_FONT_YELLOW : COLOR_WHITE);
        }
        if (state & UI_CLICKED) {
            data.resource = resource;
            suggest_order();
        }
        ui_image_in(resource_get_data(resource)->image.icon, x + 8, y + (row_height - 19) / 2, 20, 19);
        ui_text_fit(online_text_resource(resource), x + 32, y + text_y, LIST_WIDTH - 156, FONT_NORMAL_WHITE, 0);
        window_online_market_prices_layout_mark(resource, x + LIST_WIDTH - 124, y, 10, row_height);
        int buy = online_empire_best_price(resource, SIDE_BUY);
        int sell = online_empire_best_price(resource, SIDE_SELL);
        const uint8_t *none = (const uint8_t *) "-";
        ui_text_right(buy ? online_text_number(buy) : none, x + LIST_WIDTH - 122, y + text_y, 54, FONT_NORMAL_WHITE, 0);
        ui_text_right(sell ? online_text_number(sell) : none, x + LIST_WIDTH - 66, y + text_y, 54, FONT_NORMAL_WHITE,
            0);
        y += row_height;
    }
}

/* ---- Rome ---- */

typedef struct {
    int side;                   /**< what the city does */
    int price;                  /**< 0 if Rome never does it */
    int part;                   /**< of each city, from one renewal to the next */
    int left_of_city;
    int left_of_empire;
    int most;                   /**< that this city can trade now */
    const uint8_t *why_not;     /**< if that is nothing */
} rome_side;

/** Both limits of Rome, and what the city has to give if we are inside of it: what is offered is never refused */
static void find_rome_side(const cn_rome_quota *quota, int side, rome_side *result)
{
    int is_sale = side == SIDE_SELL;
    cn_rome_part part = { 0, 0, 0, 0 };
    cn_rome_part_get(data.city, data.resource, &part);
    result->side = side;
    result->price = is_sale ? quota->buys_at : quota->sells_at;
    result->part = is_sale ? part.buys : part.sells;
    result->left_of_city = is_sale ? part.buys_left : part.sells_left;
    result->left_of_empire = is_sale ? quota->buys_left : quota->sells_left;
    result->most = result->left_of_city < result->left_of_empire ? result->left_of_city : result->left_of_empire;
    result->why_not = 0;
    sim_summary summary;
    if (!result->price) {
        result->most = 0;
        result->why_not = translation_for(is_sale ? TR_ONLINE_ROME_DOES_NOT_BUY : TR_ONLINE_ROME_DOES_NOT_SELL);
    } else if (result->most <= 0) {
        result->most = 0;
        result->why_not = online_text_reply(result->left_of_city <= result->left_of_empire ?
            CN_REPLY_QUOTA_EXCEEDED : CN_REPLY_EMPIRE_QUOTA_EXCEEDED);
    } else if (get_city(&summary)) {
        int available = is_sale ? online_goods_available(data.city, data.resource) : summary.treasury / result->price;
        if (available <= 0) {
            result->most = 0;
            result->why_not = online_text_reply(is_sale ? CN_REPLY_NO_GOODS : CN_REPLY_NO_MONEY);
        } else if (available < result->most) {
            result->most = available;
        }
    }
}

static void layout_rome_side(const rome_side *rome, const char *name, int x, int y, int width)
{
    int is_sale = rome->side == SIDE_SELL;
    int quantity = data.rome_quantity < rome->most ? data.rome_quantity : rome->most;
    const uint8_t *text = translation_for(is_sale ? TR_ONLINE_SELL : TR_ONLINE_BUY);
    if (!rome->price) {
        text = translation_for(is_sale ? TR_ONLINE_ROME_DOES_NOT_BUY : TR_ONLINE_ROME_DOES_NOT_SELL);
    } else if (quantity) {
        text = online_text(is_sale ? TR_ONLINE_SELL_TO_ROME : TR_ONLINE_BUY_FROM_ROME, online_text_number(quantity),
            online_text_number((int64_t) quantity * rome->price), 0);
    }
    // which of the two limits is in the way: waiting for the others or using less are not the same
    const uint8_t *why_not = rome->why_not ? rome->why_not : why_no_trade();
    const uint8_t *limits = online_text(TR_ONLINE_ROME_LIMITS, online_text_number(rome->part),
        online_text_number(rome->left_of_empire), 0);
    ui_tooltip(x, y, width, 48, why_not ? why_not : limits);
    if (ui_button_unless(name, x, y, width, 26, text, 0, why_not)) {
        wait_for(name, cn_trade_with_rome(data.city, rome->side, data.resource, quantity), on_rome_traded);
    }
    if (!rome->price) {
        return;
    }
    int is_of_city = data.city && rome->left_of_city <= rome->left_of_empire;
    int left = is_of_city ? rome->left_of_city : rome->left_of_empire;
    const uint8_t *limit = left > 0 ?
        online_text(is_of_city ? TR_ONLINE_ROME_QUOTA : TR_ONLINE_ROME_QUOTA_OF_EMPIRE, online_text_number(rome->price),
            online_text_number(left), 0) :
        translation_for(is_of_city ? TR_ONLINE_ROME_PART_USED : TR_ONLINE_ROME_EMPIRE_USED);
    ui_text_centered(limit, x, y + 32, width, FONT_NORMAL_BLACK, 0);
}

static void layout_rome(int x, int y)
{
    cn_rome_quota quota;
    ui_text(translation_for(TR_ONLINE_ROME), x, y + 6, FONT_NORMAL_BROWN, 0);
    if (!find_rome(data.resource, &quota) || (!quota.buys_at && !quota.sells_at)) {
        ui_text_fit(translation_for(TR_ONLINE_ROME_NO_TRADE), x + 60, y + 6, RIGHT_WIDTH - 60, FONT_NORMAL_BLACK, 0);
        return;
    }
    rome_side buy, sell;
    find_rome_side(&quota, SIDE_BUY, &buy);
    find_rome_side(&quota, SIDE_SELL, &sell);
    int most = buy.most > sell.most ? buy.most : sell.most;
    // what was chosen comes back with the next goods or the next quota
    int shown = data.rome_quantity < most ? data.rome_quantity : most;
    ui_text(translation_for(TR_ONLINE_QUANTITY), x + 60, y + 6, FONT_NORMAL_BLACK, 0);
    int quantity = ui_large_spinner("rome quantity", x + 150, y, 170, shown, most ? 1 : 0, most, 1, 10);
    if (quantity != shown) {
        data.rome_quantity = quantity;
    }
    ui_text_fit(online_text(TR_ONLINE_ROME_RENEWS, online_text_until_short(quota.renews), 0, 0), x + 332, y + 6,
        RIGHT_WIDTH - 332, FONT_NORMAL_BLACK, 0);
    int width = (RIGHT_WIDTH - 8) / 2;
    layout_rome_side(&buy, "buy from rome", x, y + 30, width);
    layout_rome_side(&sell, "sell to rome", x + width + 8, y + 30, width);
    int overflow = find_overflow(quantity < buy.most ? quantity : buy.most);
    if (overflow) {
        ui_text_fit(online_text(TR_ONLINE_ROME_DOES_NOT_FIT, online_text_number(overflow), 0, 0), x, y + 80, RIGHT_WIDTH,
            FONT_NORMAL_PLAIN, UI_COLOR_BAD);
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
    const int row_height = more_blocks() ? LARGE_ROW_HEIGHT : ROW_HEIGHT;
    const int text_y = (row_height - 10) / 2;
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
    int visible = ui_list_visible_rows(list_height, row_height);
    int first = ui_list_begin(list, x + 6, y + 6, width - 10, list_height, row_height, count);
    int row_width = width - 12 - (count > visible ? 30 : 0);
    for (int i = first; i < count && i < first + visible; i++) {
        int row_y = y + 7 + (i - first) * row_height;
        ui_row(sorted[i].id);
        int state = ui_area(ui_name(side == SIDE_SELL ? "sell offer" : "buy offer", i), x + 6, row_y, row_width,
            row_height);
        if (ui_is_drawing() && (state & UI_HOVERED) && !sorted[i].mine) {
            ui_frame(x + 6, row_y, row_width, row_height, COLOR_WHITE);
        }
        const online_city *trader = online_empire_find_city(sorted[i].city);
        int is_neighbour = trader && trader->net.neighbour;
        font_t font = sorted[i].mine ? FONT_NORMAL_PLAIN : FONT_NORMAL_WHITE;
        color_t color = sorted[i].mine ? UI_COLOR_DIM : 0;
        ui_text_right(online_text_number(sorted[i].unit_price), x + 6, row_y + text_y, 40, font, color);
        ui_text_right(online_text(TR_ONLINE_TIMES, online_text_number(sorted[i].remaining), 0, 0), x + 48, row_y + text_y,
            48, font, color);
        ui_text_fit(online_empire_city_name(sorted[i].city), x + 104, row_y + text_y, row_width - 102,
            is_neighbour ? FONT_NORMAL_PLAIN : font, is_neighbour ? UI_COLOR_NEIGHBOUR : color);
        ui_tooltip(x + 6, row_y, row_width, row_height, translation_for(sorted[i].mine ? TR_ONLINE_OWN_OFFER :
            is_neighbour ? TR_ONLINE_NEIGHBOUR_OFFER : TR_ONLINE_TAKE_OFFER));
        if (state & UI_CLICKED) {
            take_offer(&sorted[i]);
        }
    }
    ui_row(0);
}

/** What deserves a second thought before it is asked for, or 0 */
static const uint8_t *find_warning(void)
{
    cn_rome_quota quota;
    if (data.side == SIDE_BUY) {
        int overflow = find_overflow(data.quantity);
        return overflow ? online_text(TR_ONLINE_ORDER_DOES_NOT_FIT, online_text_number(overflow), 0, 0) : 0;
    }
    if (find_rome(data.resource, &quota) && quota.hidden_above && data.price > quota.hidden_above) {
        return online_text(TR_ONLINE_ORDER_HIDDEN, online_text_number(quota.hidden_above), 0, 0);
    }
    return 0;
}

static void layout_only_what_fits(int x, int y, int width)
{
    int overflow = data.side == SIDE_BUY ? find_overflow(data.quantity) : 0;
    int fitting = data.quantity - overflow;
    if (overflow && fitting > 0 && ui_button("only what fits", x, y, width, 25,
        online_text(TR_ONLINE_ORDER_ONLY, online_text_number(fitting), 0, 0), 0)) {
        data.quantity = fitting;
    }
    if (overflow && fitting > 0) {
        ui_tooltip(x, y, width, 25, translation_for(TR_ONLINE_ORDER_ONLY_HELP));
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
    layout_only_what_fits(x + 150 + 2 * (width + 6), y, RIGHT_WIDTH - 150 - 2 * (width + 6));
    y += 32;
    ui_text(translation_for(TR_ONLINE_QUANTITY), x, y + 6, FONT_NORMAL_BLACK, 0);
    data.quantity = ui_large_spinner("quantity", x + 84, y, 160, data.quantity, 1, most_to_order(), 1, 10);
    ui_text(translation_for(TR_ONLINE_PRICE), x + 256, y + 6, FONT_NORMAL_BLACK, 0);
    int lowest, highest;
    find_prices(&lowest, &highest);
    data.price = data.price < lowest ? lowest : data.price > highest ? highest : data.price;
    data.price = ui_large_spinner("price", x + 316, y, 160, data.price, lowest, highest, 1, 10);
    y += 34;
    const uint8_t *total = online_text_number((int64_t) data.quantity * data.price);
    const uint8_t *explanation = data.side == SIDE_BUY ? online_text(TR_ONLINE_ESCROW_BUY, total, 0, 0) :
        online_text(TR_ONLINE_ESCROW_SELL, online_text_number(data.quantity), online_text_resource(data.resource),
            total);
    const uint8_t *why_not = why_no_order();
    const uint8_t *warning = find_warning();
    if (why_not && !data.is_waiting) {
        ui_text_lines(why_not, x, y, RIGHT_WIDTH - 170, FONT_NORMAL_BLACK, 0);
    } else if (warning) {
        ui_text_lines(warning, x, y, RIGHT_WIDTH - 170, FONT_NORMAL_PLAIN, UI_COLOR_BAD);
    } else {
        ui_text_lines(explanation, x, y, RIGHT_WIDTH - 170, FONT_NORMAL_BLACK, 0);
    }
    if (ui_button_unless("place order", x + RIGHT_WIDTH - 156, y, 156, 28, translation_for(TR_ONLINE_PLACE_ORDER), 0,
        why_not)) {
        wait_for("place order", cn_place_order(data.city, data.side, data.resource, data.quantity, data.price),
            on_order_placed);
    }
}

/* ---- Own orders and shipments ---- */

/** Cancelled, it would be there again the next month */
static void layout_own_lot(const cn_order *order, int x, int y)
{
    ui_tooltip(x + RIGHT_WIDTH - 156, y + 6, 100, 25, translation_for(TR_ONLINE_RULE_LOT_HELP));
    if (ui_button(ui_name("rule of order", order->resource), x + RIGHT_WIDTH - 156, y + 6, 100, 25,
        translation_for(TR_ONLINE_RULE_BUTTON), UI_FILLED)) {
        window_online_trade_rule_show(order->city, order->resource);
    }
}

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
        ui_row(order->id);
        ui_resource_icon(order->resource, x + 12, row_y + 5);
        ui_text_fit(online_text(order->side == SIDE_SELL ? TR_ONLINE_OWN_SELL : TR_ONLINE_OWN_BUY,
            online_text_number(order->remaining), online_text_resource(order->resource),
            online_text_number(order->unit_price)), x + 48, row_y + 5, RIGHT_WIDTH - 210, FONT_NORMAL_WHITE, 0);
        ui_text_fit(cn_order_is_of_rule(order->id) ?
            online_text(TR_ONLINE_RULE_LOT, online_empire_city_name(order->city), 0, 0) :
            online_empire_city_name(order->city), x + 48, row_y + 21, RIGHT_WIDTH - 210, FONT_NORMAL_PLAIN, UI_COLOR_DIM);
        if (cn_order_is_of_rule(order->id)) {
            layout_own_lot(order, x, row_y);
            continue;
        }
        const char *name = ui_name("cancel order", i);
        if (ui_button_unless(name, x + RIGHT_WIDTH - 156, row_y + 6, 100, 25, translation_for(TR_ONLINE_CANCEL), 0,
            why_no_trade())) {
            wait_for(name, cn_cancel_order(order->id), on_reply);
        }
    }
    ui_row(0);
}

static int is_own_city(int64_t id)
{
    const online_city *city = online_empire_find_city(id);
    return city && city->net.mine;
}

/** What could not come in, first: it is lost if nobody does anything */
static void layout_outside(const cn_outside *outside, int x, int y)
{
    ui_resource_icon(outside->resource, x + 12, y + 5);
    ui_text_fit(online_text(TR_ONLINE_OUTSIDE_WAITS, online_text_number(outside->loads),
        online_text_resource(outside->resource), online_empire_city_name(outside->city)), x + 48, y + 5,
        RIGHT_WIDTH - 90, FONT_NORMAL_WHITE, 0);
    ui_text_fit(online_goods_loss(outside), x + 48, y + 21, RIGHT_WIDTH - 90, FONT_NORMAL_PLAIN, UI_COLOR_ALERT);
    ui_tooltip(x + 6, y, RIGHT_WIDTH - 42, MOVEMENT_ROW_HEIGHT, translation_for(TR_ONLINE_OUTSIDE_HELP));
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
    int num_outside = cn_outside_count();
    count += num_outside;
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
        cn_outside outside;
        if (i < num_outside) {
            if (cn_outside_get(i, &outside)) {
                layout_outside(&outside, x, row_y);
            }
            continue;
        }
        const cn_shipment *shipment = &own[i - num_outside];
        int is_incoming = is_own_city(shipment->to);
        ui_resource_icon(shipment->resource, x + 12, row_y + 5);
        ui_text_fit(online_text(is_incoming ? TR_ONLINE_COMES_FROM : TR_ONLINE_GOES_TO,
            online_text_number(shipment->quantity), online_text_resource(shipment->resource),
            online_empire_city_name(is_incoming ? shipment->from : shipment->to)), x + 48, row_y + 5, RIGHT_WIDTH - 90,
            FONT_NORMAL_WHITE, 0);
        int is_held = shipment->held_until != 0;
        translation_key key = is_held ? TR_ONLINE_HELD_FOR : shipment->by_sea ? TR_ONLINE_ARRIVES_BY_SEA :
            TR_ONLINE_ARRIVES_BY_LAND;
        ui_text_fit(online_text(key, online_text_until(is_held ? shipment->held_until : shipment->arrives), 0, 0), x + 48,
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
            FONT_NORMAL_PLAIN, UI_COLOR_BAD);
        y += 16;
    }
    window_online_notices_layout_last(x, y, width);
}

static void layout_resource_title(int x, int y)
{
    int lowest, highest;
    const uint8_t *why_no_rule = !data.city ? translation_for(TR_ONLINE_MARKET_NEEDS_CITY) :
        online_rules_price_range(data.resource, &lowest, &highest) ? 0 : translation_for(TR_ONLINE_NOT_TRADED);
    ui_tooltip(x + RIGHT_WIDTH - RULE_BUTTON_WIDTH, y - 3, RULE_BUTTON_WIDTH, 25,
        why_no_rule ? why_no_rule : translation_for(TR_ONLINE_RULE_BUTTON_HELP));
    if (ui_button_unless("rule", x + RIGHT_WIDTH - RULE_BUTTON_WIDTH, y - 3, RULE_BUTTON_WIDTH, 25,
        translation_for(TR_ONLINE_RULE_BUTTON), 0, why_no_rule)) {
        window_online_trade_rule_show(data.city, data.resource);
    }
    ui_resource_icon(data.resource, x, y - 4);
    const uint8_t *name = online_text_resource(data.resource);
    ui_text(name, x + 34, y + 4, FONT_NORMAL_BROWN, 0);
    int stored = online_goods_stored(data.city, data.resource);
    cn_outside outside;
    int num_outside = online_goods_outside(data.city, data.resource, &outside);
    const int left = x + 34 + ui_text_width(name, FONT_NORMAL_BROWN) + 8;
    const int width = x + RIGHT_WIDTH - RULE_BUTTON_WIDTH - 8 - left;
    if (stored >= 0 && num_outside) {
        ui_text_right(online_text(TR_ONLINE_STORED_AND_OUTSIDE, online_text_number(stored),
            online_text_number(num_outside), 0), left, y + 4, width, FONT_NORMAL_PLAIN, UI_COLOR_BAD);
        ui_tooltip(left, y - 2, width, 22, online_goods_loss(&outside));
    } else if (stored >= 0) {
        ui_text_right(online_text(TR_ONLINE_STORED, online_text_number(stored), 0, 0), left, y + 4, width,
            FONT_NORMAL_BLACK, 0);
    }
}

static void layout(void)
{
    int x, y;
    const int more = more_blocks() * BLOCK_SIZE;
    ui_dialog(WIDTH_BLOCKS, HEIGHT_BLOCKS + more_blocks(), (const uint8_t *) "", &x, &y);
    layout_header(x, y);
    if (ui_button("close", x + WIDTH_BLOCKS * 16 - 116, y + 12, 100, 26, translation_for(TR_ONLINE_CLOSE), 0)) {
        window_go_back();
        return;
    }
    layout_goods(x + MARGIN, y + 54);

    int right = x + RIGHT_X;
    static const translation_key names[] = { TR_ONLINE_TAB_OFFERS, TR_ONLINE_TAB_PRICES, TR_ONLINE_TAB_OWN_ORDERS,
        TR_ONLINE_TAB_SHIPMENTS };
    static const char *tabs[] = { "tab offers", "tab prices", "tab own orders", "tab shipments" };
    int tab_width = (RIGHT_WIDTH - (NUM_TABS - 1) * 6) / NUM_TABS;
    ui_group(right, y + 48, RIGHT_WIDTH, 26);
    for (int i = 0; i < NUM_TABS; i++) {
        if (ui_button(tabs[i], right + i * (tab_width + 6), y + 48, tab_width, 26, translation_for(names[i]),
            data.tab == (market_tab) i ? UI_SELECTED : 0)) {
            data.tab = (market_tab) i;
        }
    }
    int top = y + 84;
    int bottom = y + HEIGHT_BLOCKS * 16 + more - NOTICES_HEIGHT;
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
    if (data.tab == TAB_PRICES) {
        window_online_market_prices_layout(data.resource, right, top + 30, RIGHT_WIDTH, bottom - top - 30);
        return;
    }
    int list_width = (RIGHT_WIDTH - 8) / 2 / 16 * 16;
    layout_offers_side(SIDE_SELL, &data.sell_list, right, top + 28, list_width, 196 + more);
    layout_offers_side(SIDE_BUY, &data.buy_list, right + RIGHT_WIDTH - list_width, top + 28, list_width, 196 + more);
    top += more;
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

void window_online_market_show_goods(int64_t city, int resource)
{
    data.resource = resource;
    data.tab = TAB_OFFERS;
    window_online_market_show(city);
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
