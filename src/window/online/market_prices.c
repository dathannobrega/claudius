#include "market_prices.h"

#include "game/resource.h"
#include "online/client/goods.h"
#include "online/client/net.h"
#include "online/client/text.h"
#include "window/online/ui.h"

#define MILLIS_PER_DAY (24 * 3600 * 1000LL)
#define DAYS 7
#define ROW_HEIGHT 18
#define GRAPH_BLOCKS 11
#define AXIS_WIDTH 44
#define MAX_SHOWN_NEWS 3
#define COLOR_SELLS 0xffffc040
#define COLOR_BUYS 0xff70c8ff
#define COLOR_GRID 0x30ffffff
#define COLOR_DEAR 0xffe86030
#define COLOR_CHEAP 0xff50b860

typedef struct {
    int x;
    int y;
    int width;
    int height;
    int64_t from;
    int64_t to;
    int lowest;
    int highest;
} graph_area;

static int row(translation_key label, const uint8_t *value, int x, int y, int width)
{
    int label_width = ui_text_width(translation_for(label), FONT_NORMAL_BLACK);
    ui_text(translation_for(label), x, y, FONT_NORMAL_BLACK, 0);
    ui_text_right(value, x + label_width + 8, y, width - label_width - 8, FONT_NORMAL_BROWN, 0);
    return y + ROW_HEIGHT;
}

static const uint8_t *in_denarii(int price, translation_key if_none)
{
    return price ? online_text(TR_ONLINE_GOALS_DENARII, online_text_number(price), 0, 0) : translation_for(if_none);
}

static int graph_x(const graph_area *area, int64_t time)
{
    if (time <= area->from) {
        return area->x;
    }
    return area->x + (int) ((time - area->from) * area->width / (area->to - area->from));
}

static int graph_y(const graph_area *area, int price)
{
    return area->y + area->height - (price - area->lowest) * area->height / (area->highest - area->lowest);
}

static void fit_prices(graph_area *area, const cn_price *price)
{
    area->lowest = area->highest = 0;
    for (int i = 0; i < price->points; i++) {
        cn_price_point point;
        if (!cn_price_point_get(price->resource, i, &point)) {
            continue;
        }
        const int values[] = { point.sells_at, point.buys_at };
        for (int j = 0; j < 2; j++) {
            if (values[j] && (!area->lowest || values[j] < area->lowest)) {
                area->lowest = values[j];
            }
            area->highest = values[j] > area->highest ? values[j] : area->highest;
        }
    }
    // a price that never moves is a line in the middle
    int space = (area->highest - area->lowest) / 8 + 2;
    area->lowest = area->lowest > space ? area->lowest - space : 0;
    area->highest += space;
}

/** A price stays the same until the next one, so the line has steps */
static void draw_line(const graph_area *area, const cn_price *price, int is_sale, color_t color)
{
    int last_y = -1;
    for (int i = 0; i < price->points; i++) {
        cn_price_point point, next;
        if (!cn_price_point_get(price->resource, i, &point)) {
            continue;
        }
        int value = is_sale ? point.sells_at : point.buys_at;
        if (!value) {
            last_y = -1;
            continue;
        }
        int64_t until = cn_price_point_get(price->resource, i + 1, &next) ? next.at : area->to;
        if (until <= area->from) {
            continue;
        }
        int left = graph_x(area, point.at);
        int right = graph_x(area, until);
        int y = graph_y(area, value);
        if (last_y >= 0 && last_y != y) {
            ui_fill(left, y < last_y ? y : last_y, 2, (y < last_y ? last_y - y : y - last_y) + 2, color);
        }
        ui_fill(left, y, right - left + 1, 2, color);
        last_y = y;
    }
}

/** The prices of the moment under the mouse */
static void show_moment(const graph_area *area, const cn_price *price)
{
    int x = ui_mouse()->x;
    if (x < area->x || x >= area->x + area->width) {
        return;
    }
    int64_t time = area->from + (x - area->x) * (area->to - area->from) / area->width;
    cn_price_point point;
    int found = -1;
    for (int i = 0; i < price->points && cn_price_point_get(price->resource, i, &point) && point.at <= time; i++) {
        found = i;
    }
    if (found >= 0 && cn_price_point_get(price->resource, found, &point)) {
        ui_tooltip(x, area->y, 1, area->height, online_text(TR_ONLINE_PRICES_MOMENT, online_text_moment(time),
            in_denarii(point.sells_at, TR_ONLINE_PRICES_NONE), in_denarii(point.buys_at, TR_ONLINE_PRICES_NONE)));
    }
}

static void layout_graph(const cn_price *price, int x, int y, int width)
{
    int height = GRAPH_BLOCKS * 16;
    ui_inner_panel(x, y, width / 16, GRAPH_BLOCKS);
    if (!price->points) {
        ui_text_lines(translation_for(TR_ONLINE_PRICES_NO_HISTORY), x + 14, y + 14, width - 28, FONT_NORMAL_WHITE, 0);
        return;
    }
    graph_area area = { x + AXIS_WIDTH, y + 12, width / 16 * 16 - AXIS_WIDTH - 14, height - 38 };
    area.to = cn_server_time();
    area.from = area.to - DAYS * MILLIS_PER_DAY;
    fit_prices(&area, price);
    for (int i = 0; i <= 2; i++) {
        int value = area.lowest + (area.highest - area.lowest) * i / 2;
        int line_y = graph_y(&area, value);
        ui_fill(area.x, line_y, area.width, 1, COLOR_GRID);
        ui_text_right(online_text_number(value), x + 4, line_y - 5, AXIS_WIDTH - 10, FONT_NORMAL_PLAIN, UI_COLOR_DIM);
    }
    for (int day = 0; day <= DAYS; day++) {
        int line_x = area.x + area.width * day / DAYS;
        ui_fill(line_x, area.y, 1, area.height, COLOR_GRID);
        if (day > 0 && day < DAYS) {
            ui_text_centered(online_text(TR_ONLINE_PRICES_DAYS_AGO, online_text_number(DAYS - day), 0, 0), line_x - 30,
                area.y + area.height + 8, 60, FONT_NORMAL_PLAIN, UI_COLOR_DIM);
        }
    }
    ui_text_right(translation_for(TR_ONLINE_PRICES_NOW), area.x + area.width - 50, area.y + area.height + 8, 54,
        FONT_NORMAL_PLAIN, UI_COLOR_DIM);
    draw_line(&area, price, 0, COLOR_BUYS);
    draw_line(&area, price, 1, COLOR_SELLS);
    show_moment(&area, price);
}

/** @return what is right of it */
static int layout_key(translation_key text, color_t color, int x, int y)
{
    ui_fill(x, y + 1, 14, 8, 0xff302010);
    ui_fill(x + 1, y + 2, 12, 6, color);
    ui_text(translation_for(text), x + 20, y, FONT_NORMAL_BLACK, 0);
    return x + 40 + ui_text_width(translation_for(text), FONT_NORMAL_BLACK);
}

static int layout_news(int x, int y, int width)
{
    ui_text(translation_for(TR_ONLINE_NEWS_TITLE), x, y, FONT_NORMAL_BROWN, 0);
    y += 18;
    int count = cn_news_count() < MAX_SHOWN_NEWS ? cn_news_count() : MAX_SHOWN_NEWS;
    if (!count) {
        return y + ui_text_lines(translation_for(TR_ONLINE_NEWS_NONE), x, y, width, FONT_NORMAL_BLACK, 0) + 6;
    }
    for (int i = 0; i < count; i++) {
        cn_news news;
        if (cn_news_get(i, &news)) {
            ui_image_in(resource_get_data(news.resource)->image.icon, x, y - 4, 20, 19);
            y += ui_text_lines(online_goods_news(&news), x + 26, y, width - 26, FONT_NORMAL_BLACK, 0) + 6;
        }
    }
    return y;
}

void window_online_market_prices_layout(int resource, int x, int y, int width, int height)
{
    cn_price price;
    if (!online_goods_find_price(resource, &price)) {
        y += ui_text_lines(translation_for(TR_ONLINE_PRICES_NOT_TRADED), x, y, width, FONT_NORMAL_BLACK, 0) + 10;
        layout_news(x, y, width);
        return;
    }
    y = row(TR_ONLINE_PRICES_SELLS, in_denarii(price.sells_at, TR_ONLINE_PRICES_NONE), x, y, width);
    y = row(TR_ONLINE_PRICES_BUYS, in_denarii(price.buys_at, TR_ONLINE_PRICES_NONE), x, y, width);
    y = row(TR_ONLINE_PRICES_LAST, price.last_price ? online_text(TR_ONLINE_PRICES_LAST_AT,
        online_text_number(price.last_price), online_text_moment(price.last_at), 0) :
        translation_for(TR_ONLINE_PRICES_NONE), x, y, width);
    int percent;
    const uint8_t *trend = translation_for(TR_ONLINE_PRICES_NONE);
    if (online_goods_find_trend(&price, &percent)) {
        trend = online_text(percent > 0 ? TR_ONLINE_PRICES_ROSE : percent < 0 ? TR_ONLINE_PRICES_FELL :
            TR_ONLINE_PRICES_SAME, online_text_number(percent < 0 ? -percent : percent), 0, 0);
    }
    y = row(TR_ONLINE_PRICES_TREND, trend, x, y, width) + 4;
    layout_graph(&price, x, y, width);
    y += GRAPH_BLOCKS * 16 + 8;
    layout_key(TR_ONLINE_PRICES_KEY_BUYS, COLOR_BUYS, layout_key(TR_ONLINE_PRICES_KEY_SELLS, COLOR_SELLS, x, y), y);
    y = layout_news(x, y + 20, width);
    ui_text_lines(translation_for(TR_ONLINE_PRICES_HELP), x, y, width, FONT_NORMAL_BLACK, 0);
}

void window_online_market_prices_layout_mark(int resource, int x, int y, int width, int height)
{
    cn_news news;
    if (!online_goods_find_news(resource, &news)) {
        return;
    }
    // a triangle, because the color alone does not say it to everybody
    int is_dear = news.percent > 100;
    for (int i = 0; i < 5; i++) {
        int row_y = y + height / 2 - 3 + (is_dear ? i : 4 - i);
        ui_fill(x + 4 - i, row_y, 2 * i + 1, 1, is_dear ? COLOR_DEAR : COLOR_CHEAP);
    }
    ui_tooltip(x, y, width, height, online_goods_news(&news));
}
