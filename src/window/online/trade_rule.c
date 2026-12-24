#include "trade_rule.h"

#include "game/resource.h"
#include "graphics/window.h"
#include "input/input.h"
#include "online/client/empire.h"
#include "online/client/goods.h"
#include "online/client/net.h"
#include "online/client/notices.h"
#include "online/client/session.h"
#include "online/client/text.h"
#include "online/client/trade_rules.h"
#include "window/online/market.h"
#include "window/online/notices.h"
#include "window/online/ui.h"
#include "window/resource_settings.h"

#define WIDTH_BLOCKS 34
#define RULE_HEIGHT_BLOCKS 24
#define BUDGET_HEIGHT_BLOCKS 15
#define MARGIN 24
#define TEXT_WIDTH (WIDTH_BLOCKS * 16 - 2 * MARGIN)
#define LABEL_WIDTH 90
#define SPINNER_WIDTH 170
#define MOST_LOADS 10000
#define MOST_BUDGET 1000000

enum { SIDE_NONE = -1 };

static struct {
    int is_budget;
    cn_trade_rule rule;         /**< As the player wants it. Its side may be SIDE_NONE */
    cn_trade_rule before;
    int budget;
    int is_waiting;
} data;

static int is_changed(void)
{
    if (data.is_budget) {
        cn_rule_limits limits;
        return cn_rule_limits_get(data.rule.city, &limits) && limits.budget != data.budget;
    }
    return data.rule.side != data.before.side || (data.rule.side != SIDE_NONE &&
        (data.rule.unit_price != data.before.unit_price || data.rule.amount != data.before.amount));
}

static const uint8_t *why_not_saved(void)
{
    return online_session_is_reconnecting() ? translation_for(TR_ONLINE_NOT_CONNECTED) :
        data.is_waiting ? translation_for(TR_ONLINE_WAITING_HELP) :
        is_changed() ? 0 : translation_for(TR_ONLINE_RULE_UNCHANGED);
}

static void on_saved(int reply_code, int64_t id)
{
    data.is_waiting = 0;
    if (reply_code != CN_REPLY_OK) {
        return;
    }
    if (!data.is_budget) {
        online_notices_add(ONLINE_NOTICE_GOOD, online_text(data.rule.side == SIDE_NONE ? TR_ONLINE_RULE_REMOVED :
            TR_ONLINE_RULE_SAVED, online_text_resource(data.rule.resource), 0, 0));
    }
    if (window_is(WINDOW_ONLINE_TRADE_RULE)) {
        window_go_back();
    }
}

static void save(void)
{
    cn_rule_limits limits;
    int request;
    if (data.is_budget) {
        request = cn_rule_limits_get(data.rule.city, &limits) ?
            cn_limit_trade_rules(data.rule.city, data.budget, limits.is_paused) : 0;
    } else if (data.rule.side == SIDE_NONE) {
        request = cn_remove_trade_rule(data.rule.city, data.rule.resource);
    } else {
        request = online_rules_set(&data.rule);
    }
    if (request > 0) {
        data.is_waiting = 1;
        online_session_await(request, on_saved);
        ui_button_waits("save", request);
    }
}

/** What he had chosen for the other side is not what this one needs */
static void choose_side(int side)
{
    if (side == data.rule.side) {
        return;
    }
    if (side == data.before.side) {
        data.rule = data.before;
    } else if (side == SIDE_NONE) {
        data.rule.side = SIDE_NONE;
    } else {
        online_rules_suggest(data.rule.city, data.rule.resource, side, &data.rule);
    }
}

static int large_step(int amount)
{
    return amount >= 1000 ? 500 : amount >= 200 ? 50 : 10;
}

static void layout_buttons(int x, int bottom)
{
    int width = (TEXT_WIDTH - 16) / 2;
    window_online_notices_layout_last(x, bottom - 80, TEXT_WIDTH);
    if (ui_button("cancel", x, bottom - 44, width, 28, translation_for(TR_ONLINE_CANCEL), 0)) {
        window_go_back();
        return;
    }
    if (ui_button_unless("save", x + width + 16, bottom - 44, width, 28, translation_for(TR_ONLINE_SAVE), 0,
        why_not_saved())) {
        save();
    }
}

static void layout_budget(void)
{
    int x, y;
    ui_dialog(WIDTH_BLOCKS, BUDGET_HEIGHT_BLOCKS, translation_for(TR_ONLINE_RULES_BUDGET), &x, &y);
    int bottom = y + BUDGET_HEIGHT_BLOCKS * 16;
    x += MARGIN;
    y += 58;
    ui_text_fit(translation_for(TR_ONLINE_RULES_BUDGET_LABEL), x, y + 7, TEXT_WIDTH - SPINNER_WIDTH - 40,
        FONT_NORMAL_BLACK, 0);
    data.budget = ui_large_spinner("budget", x + TEXT_WIDTH - SPINNER_WIDTH - 30, y, SPINNER_WIDTH + 30, data.budget, 0,
        MOST_BUDGET, 100, data.budget >= 20000 ? 5000 : 1000);
    cn_rule_limits limits = { 0, 0, 0, 0, 0 };
    cn_rule_limits_get(data.rule.city, &limits);
    ui_text_lines(online_text(TR_ONLINE_RULES_BUDGET_TEXT, online_text_number(limits.treasury), 0, 0), x, y + 38,
        TEXT_WIDTH, FONT_NORMAL_BLACK, 0);
    layout_buttons(x, bottom);
}

static void layout_sides(int x, int y, const uint8_t *why_not)
{
    static const struct {
        int side;
        const char *name;
        translation_key text;
    } sides[] = {
        { SIDE_NONE, "side none", TR_ONLINE_RULE_NONE },
        { ONLINE_RULE_SELLS, "side sell", TR_ONLINE_SELL },
        { ONLINE_RULE_BUYS, "side buy", TR_ONLINE_BUY }
    };
    int width = (TEXT_WIDTH - 16) / 3;
    ui_group(x, y, TEXT_WIDTH, 26);
    for (int i = 0; i < 3; i++) {
        int is_selected = data.rule.side == sides[i].side;
        if (ui_button_unless(sides[i].name, x + i * (width + 8), y, width, 26, translation_for(sides[i].text),
            is_selected ? UI_SELECTED : 0, sides[i].side == SIDE_NONE ? 0 : why_not)) {
            choose_side(sides[i].side);
        }
        if (is_selected) {
            ui_mark_selected();
        }
    }
}

/** What the others do now, beside the price: it is what this is compared with */
static void layout_price(int x, int y, int lowest, int highest)
{
    int is_sale = data.rule.side == ONLINE_RULE_SELLS;
    ui_text_fit(translation_for(TR_ONLINE_PRICE), x, y + 7, LABEL_WIDTH, FONT_NORMAL_BLACK, 0);
    data.rule.unit_price = ui_large_spinner("price", x + LABEL_WIDTH, y, SPINNER_WIDTH, data.rule.unit_price, lowest,
        highest, 1, 10);
    int best = online_empire_best_price(data.rule.resource, is_sale ? ONLINE_RULE_BUYS : ONLINE_RULE_SELLS);
    int left = x + LABEL_WIDTH + SPINNER_WIDTH + 14;
    int width = x + TEXT_WIDTH - left;
    const uint8_t *number = online_text_number(best);
    if (!best) {
        ui_text_fit(translation_for(is_sale ? TR_ONLINE_RULE_NOBODY_BUYS : TR_ONLINE_RULE_NOBODY_SELLS), left, y + 7, width,
            FONT_NORMAL_BLACK, 0);
    } else if (best == data.rule.unit_price) {
        ui_text_fit(online_text(is_sale ? TR_ONLINE_RULE_THEY_PAY : TR_ONLINE_RULE_THEY_ASK, number, 0, 0), left, y + 7, width,
            FONT_NORMAL_BLACK, 0);
    } else {
        ui_tooltip(left, y, width, 25, translation_for(is_sale ? TR_ONLINE_BEST_BUY_TOOLTIP :
            TR_ONLINE_BEST_SELL_TOOLTIP));
        if (ui_button("best price", left, y, width, 25, online_text(is_sale ? TR_ONLINE_RULE_THEY_PAY : TR_ONLINE_RULE_THEY_ASK,
            number, 0, 0), 0)) {
            data.rule.unit_price = best;
        }
    }
}

static void layout_amount(int x, int y)
{
    int is_sale = data.rule.side == ONLINE_RULE_SELLS;
    ui_text_fit(translation_for(is_sale ? TR_ONLINE_RULE_KEEP_LABEL : TR_ONLINE_RULE_UP_TO_LABEL), x, y + 7, LABEL_WIDTH,
        FONT_NORMAL_BLACK, 0);
    data.rule.amount = ui_large_spinner("amount", x + LABEL_WIDTH, y, SPINNER_WIDTH, data.rule.amount, is_sale ? 0 : 1,
        MOST_LOADS, 1, large_step(data.rule.amount));
    int stored = online_goods_available(data.rule.city, data.rule.resource);
    if (stored >= 0) {
        ui_text_fit(online_text(TR_ONLINE_STORED, online_text_number(stored), 0, 0),
            x + LABEL_WIDTH + SPINNER_WIDTH + 14, y + 7, TEXT_WIDTH - LABEL_WIDTH - SPINNER_WIDTH - 14, FONT_NORMAL_BLACK,
            0);
    }
}

static void layout_explanation(int x, int y)
{
    if (data.rule.side == SIDE_NONE) {
        ui_text_lines(translation_for(TR_ONLINE_RULE_NONE_TEXT), x, y, TEXT_WIDTH, FONT_NORMAL_BLACK, 0);
        return;
    }
    y += ui_text_lines(online_text(data.rule.side == ONLINE_RULE_SELLS ? TR_ONLINE_RULE_SELL_TEXT :
        TR_ONLINE_RULE_BUY_TEXT, online_text_number(data.rule.amount), online_text_number(data.rule.unit_price), 0), x, y,
        TEXT_WIDTH, FONT_NORMAL_BLACK, 0) + 6;
    const uint8_t *warning = online_rules_warning(&data.rule);
    if (warning) {
        ui_text_lines(warning, x, y, TEXT_WIDTH, FONT_NORMAL_PLAIN, UI_COLOR_BAD);
    }
}

static void layout_rule(void)
{
    int x, y;
    int resource = data.rule.resource;
    ui_dialog(WIDTH_BLOCKS, RULE_HEIGHT_BLOCKS, online_text(TR_ONLINE_RULE_OF, online_text_resource(resource), 0, 0), &x,
        &y);
    int bottom = y + RULE_HEIGHT_BLOCKS * 16;
    x += MARGIN;
    ui_resource_icon(resource, x, y + 12);
    int lowest, highest;
    int is_traded = online_rules_price_range(resource, &lowest, &highest);
    y += 54;
    layout_sides(x, y, is_traded ? 0 : translation_for(TR_ONLINE_NOT_TRADED));
    y += 40;
    if (data.rule.side != SIDE_NONE) {
        layout_price(x, y, lowest, highest);
        layout_amount(x, y + 34);
    }
    layout_explanation(x, y + (data.rule.side == SIDE_NONE ? 6 : 74));

    int width = (TEXT_WIDTH - 16) / 2;
    if (ui_button("see market", x, bottom - 118, width, 26, translation_for(TR_ONLINE_RULE_TO_MARKET), 0)) {
        window_online_market_show_goods(data.rule.city, resource);
        return;
    }
    ui_tooltip(x + width + 16, bottom - 118, width, 26, translation_for(TR_ONLINE_RULE_SETTINGS_HELP));
    if (ui_button("settings", x + width + 16, bottom - 118, width, 26, translation_for(TR_ONLINE_RULE_TO_SETTINGS), 0)) {
        window_resource_settings_show(resource);
        return;
    }
    layout_buttons(x, bottom);
}

static void layout(void)
{
    if (data.is_budget) {
        layout_budget();
    } else {
        layout_rule();
    }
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
    if (window_is(WINDOW_ONLINE_TRADE_RULE) && input_go_back_requested(m, h)) {
        window_go_back();
    }
}

static void show(void)
{
    data.is_waiting = 0;
    window_type window = {
        WINDOW_ONLINE_TRADE_RULE,
        draw_background,
        draw_foreground,
        handle_input,
        ui_get_tooltip
    };
    window_show(&window);
}

void window_online_trade_rule_show(int64_t city, int resource)
{
    data.is_budget = 0;
    if (!online_rules_find(city, resource, &data.before)) {
        cn_trade_rule none = { city, resource, SIDE_NONE, 0, 0, CN_RULE_NEW, 0, 0 };
        data.before = none;
    }
    data.rule = data.before;
    show();
}

void window_online_trade_rule_show_budget(int64_t city)
{
    cn_rule_limits limits;
    if (!cn_rule_limits_get(city, &limits)) {
        return;
    }
    data.is_budget = 1;
    data.rule.city = city;
    data.budget = limits.budget;
    show();
}
