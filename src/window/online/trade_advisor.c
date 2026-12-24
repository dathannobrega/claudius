#include "trade_advisor.h"

#include "city/resource.h"
#include "game/resource.h"
#include "graphics/graphics.h"
#include "graphics/image.h"
#include "graphics/screen.h"
#include "graphics/window.h"
#include "input/mouse.h"
#include "online/client/empire.h"
#include "online/client/goals.h"
#include "online/client/goods.h"
#include "online/client/net.h"
#include "online/client/notices.h"
#include "online/client/session.h"
#include "online/client/text.h"
#include "online/client/trade_rules.h"
#include "window/online/market.h"
#include "window/online/trade_rule.h"
#include "window/online/ui.h"

#define ADVISOR_HEIGHT 27
#define NUM_GOODS (RESOURCE_MAX - RESOURCE_MIN)

#define LIST_X 16
#define LIST_Y 72
#define LIST_WIDTH_BLOCKS 38
#define LIST_HEIGHT_BLOCKS 20
#define ROW_HEIGHT 43
#define FOOTER_Y 399
#define SCROLLBAR_WIDTH 30

/* From the left of the list */
#define NAME_X 40
#define NAME_WIDTH 90
#define STOCK_X 130
#define STOCK_WIDTH 48
#define RULE_X 190
#define RULE_WIDTH 142
#define MARKET_X 336
#define MARKET_WIDTH 80
#define STATE_X 416

static struct {
    int64_t city;
    int goods[NUM_GOODS];       /**< Those with a rule first. They do not change places while they are seen */
    ui_list list;
} data;

static int rank_of(int resource)
{
    cn_trade_rule rule;
    return online_rules_find(data.city, resource, &rule) ? 0 : online_goods_available(data.city, resource) > 0 ? 1 : 2;
}

static void sort_goods(void)
{
    int count = 0;
    for (int rank = 0; rank <= 2; rank++) {
        for (int resource = RESOURCE_MIN; resource < RESOURCE_MAX; resource++) {
            if (rank_of(resource) == rank) {
                data.goods[count++] = resource;
            }
        }
    }
}

static const uint8_t *why_not(void)
{
    return online_session_is_reconnecting() ? translation_for(TR_ONLINE_NOT_CONNECTED) : 0;
}

static void ask(const char *button, int request)
{
    if (request > 0) {
        online_session_await(request, 0);
        ui_button_waits(button, request);
    }
}

/** Something that is pressed, without the look of a button */
static int cell(const char *name, int x, int y, int width, const uint8_t *help)
{
    int state = ui_area(name, x, y, width, ROW_HEIGHT - 4);
    if (ui_is_drawing() && (state & UI_HOVERED)) {
        ui_frame(x, y, width, ROW_HEIGHT - 4, COLOR_WHITE);
    }
    ui_tooltip(x, y, width, ROW_HEIGHT - 4, help);
    return state & UI_CLICKED;
}

static void layout_goods(int resource, int x, int y)
{
    ui_image_in(resource_get_data(resource)->image.icon, x + 6, y, 30, ROW_HEIGHT - 4);
    translation_key note = city_resource_is_stockpiled(resource) ? TR_ONLINE_RULES_STOCKPILED :
        city_resource_is_mothballed(resource) ? TR_ONLINE_RULES_MOTHBALLED : 0;
    ui_text_fit(online_text_resource(resource), x + NAME_X, y + (note ? 6 : 14), NAME_WIDTH, FONT_NORMAL_WHITE, 0);
    if (note) {
        ui_text_fit(translation_for(note), x + NAME_X, y + 23, NAME_WIDTH + STOCK_WIDTH - 40, FONT_SMALL_PLAIN,
            UI_COLOR_ALERT);
    }
    int stored = online_goods_stored(data.city, resource);
    int num_outside = online_goods_outside(data.city, resource, 0);
    ui_text_right(stored < 0 ? (const uint8_t *) "-" : online_text_number(stored), x + STOCK_X, y + (num_outside ? 6 : 14),
        STOCK_WIDTH, FONT_NORMAL_WHITE, 0);
    if (num_outside) {
        const uint8_t *text = online_text(TR_ONLINE_RULES_OUTSIDE, online_text_number(num_outside), 0, 0);
        ui_text(text, x + STOCK_X + STOCK_WIDTH - ui_text_width(text, FONT_SMALL_PLAIN), y + 23, FONT_SMALL_PLAIN,
            UI_COLOR_ALERT);
    }
}

static void layout_rule(const cn_trade_rule *rule, int x, int y)
{
    if (!rule) {
        ui_text_fit(translation_for(TR_ONLINE_RULE_NONE), x, y + 5, RULE_WIDTH, FONT_NORMAL_PLAIN, UI_COLOR_DIM);
        ui_text_fit(translation_for(TR_ONLINE_RULE_BY_HAND), x, y + 22, RULE_WIDTH, FONT_NORMAL_PLAIN, UI_COLOR_DIM);
        return;
    }
    int is_sale = rule->side == ONLINE_RULE_SELLS;
    ui_text_fit(online_text(is_sale ? TR_ONLINE_RULE_SELL : TR_ONLINE_RULE_BUY, online_text_number(rule->unit_price), 0,
        0), x, y + 5, RULE_WIDTH, FONT_NORMAL_PLAIN, COLOR_WHITE);
    ui_text_fit(online_text(is_sale ? TR_ONLINE_RULE_KEEPS : TR_ONLINE_RULE_UP_TO, online_text_number(rule->amount), 0,
        0), x, y + 22, RULE_WIDTH, FONT_NORMAL_PLAIN, COLOR_WHITE);
}

/** What the rule looks at is bright */
static void layout_market(int resource, const cn_trade_rule *rule, int x, int y)
{
    int pay = online_empire_best_price(resource, ONLINE_RULE_BUYS);
    int ask = online_empire_best_price(resource, ONLINE_RULE_SELLS);
    int sees_pay = !rule || rule->side == ONLINE_RULE_SELLS;
    int sees_ask = !rule || rule->side == ONLINE_RULE_BUYS;
    const uint8_t *nobody = (const uint8_t *) "-";
    ui_text_fit(online_text(TR_ONLINE_RULES_PAY, pay ? online_text_number(pay) : nobody, 0, 0), x, y + 5,
        MARKET_WIDTH - 4, FONT_NORMAL_PLAIN, sees_pay && pay ? COLOR_WHITE : UI_COLOR_DIM);
    ui_text_fit(online_text(TR_ONLINE_RULES_ASK, ask ? online_text_number(ask) : nobody, 0, 0), x, y + 22,
        MARKET_WIDTH - 4, FONT_NORMAL_PLAIN, sees_ask && ask ? COLOR_WHITE : UI_COLOR_DIM);
}

static void layout_situation(const cn_trade_rule *rule, int x, int y, int width)
{
    static const color_t colors[] = { UI_COLOR_DIM, UI_COLOR_NEIGHBOUR, UI_COLOR_ALERT };
    online_rule_situation situation;
    online_rules_describe(rule, &situation);
    int has_second_line = situation.detail || situation.accept_price;
    int title_y = situation.accept_price ? 1 : has_second_line ? 3 : 14;
    ui_text_fit(situation.title, x, y + title_y, width, FONT_NORMAL_PLAIN, colors[situation.mood]);
    if (situation.help) {
        ui_tooltip(x, y, width, situation.accept_price ? 15 : ROW_HEIGHT - 4, situation.help);
    }
    if (!situation.accept_price) {
        if (situation.detail) {
            ui_text_fit(situation.detail, x, y + 22, width, FONT_NORMAL_PLAIN, COLOR_WHITE);
        }
        return;
    }
    const char *name = ui_name("accept", rule->resource);
    const uint8_t *price = online_text_number(situation.accept_price);
    ui_tooltip(x, y + 16, width, 23, online_text(TR_ONLINE_RULE_ACCEPT_HELP, price, 0, 0));
    if (ui_button_unless(name, x, y + 16, width, 23, online_text(TR_ONLINE_RULE_ACCEPT, price, 0, 0), UI_FILLED,
        why_not())) {
        cn_trade_rule accepted = *rule;
        accepted.unit_price = situation.accept_price;
        ask(name, online_rules_set(&accepted));
    }
}

static void layout_row(int resource, int x, int y, int width)
{
    cn_trade_rule found;
    const cn_trade_rule *rule = online_rules_find(data.city, resource, &found) ? &found : 0;
    int lowest, highest;
    int is_traded = online_rules_price_range(resource, &lowest, &highest);
    int opens_rule = cell(ui_name("rule", resource), x + 2, y, MARKET_X - 6, translation_for(TR_ONLINE_RULE_CHANGE));
    layout_goods(resource, x, y);
    if (!is_traded) {
        ui_text_fit(translation_for(TR_ONLINE_NOT_TRADED), x + RULE_X, y + 14, width - RULE_X, FONT_NORMAL_PLAIN,
            UI_COLOR_DIM);
    } else {
        layout_rule(rule, x + RULE_X, y);
        int opens_market = cell(ui_name("market of", resource), x + MARKET_X - 4, y, MARKET_WIDTH + 2,
            translation_for(TR_ONLINE_RULES_TO_MARKET));
        layout_market(resource, rule, x + MARKET_X, y);
        if (rule) {
            layout_situation(rule, x + STATE_X, y, width - STATE_X);
        }
        if (opens_market) {
            window_online_market_show_goods(data.city, resource);
            return;
        }
    }
    if (opens_rule) {
        window_online_trade_rule_show(data.city, resource);
    }
}

static void layout_list(int x, int y)
{
    static const struct {
        int x;
        translation_key text;
    } columns[] = {
        { NAME_X, TR_ONLINE_GOODS }, { RULE_X, TR_ONLINE_RULES_RULE }, { MARKET_X, TR_ONLINE_RULES_MARKET },
        { STATE_X, TR_ONLINE_RULES_STATE }
    };
    for (int i = 0; i < 4; i++) {
        ui_text_fit(translation_for(columns[i].text), x + columns[i].x, y - 14, i == 2 ? MARKET_WIDTH + 4 : 110,
            FONT_NORMAL_BLACK, 0);
    }
    ui_text_right(translation_for(TR_ONLINE_RULES_STOCK), x + STOCK_X, y - 14, STOCK_WIDTH, FONT_NORMAL_BLACK, 0);
    ui_inner_panel(x, y, LIST_WIDTH_BLOCKS, LIST_HEIGHT_BLOCKS);
    int height = LIST_HEIGHT_BLOCKS * 16 - 12;
    int width = LIST_WIDTH_BLOCKS * 16 - 24;
    int first = ui_list_begin(&data.list, x + 6, y + 6, width, height, ROW_HEIGHT, NUM_GOODS);
    int visible = ui_list_visible_rows(height, ROW_HEIGHT);
    for (int i = first; i < NUM_GOODS && i < first + visible; i++) {
        int row_y = y + 8 + (i - first) * ROW_HEIGHT;
        ui_row(data.goods[i]);
        if (i > first && ui_is_drawing()) {
            ui_fill(x + 8, row_y - 3, width - SCROLLBAR_WIDTH, 1, 0x40000000);
        }
        layout_row(data.goods[i], x + 4, row_y, width - SCROLLBAR_WIDTH);
    }
    ui_row(0);
}

static void layout_footer(int x, int y)
{
    cn_rule_limits limits;
    if (cn_rule_limits_get(data.city, &limits)) {
        const uint8_t *spent = online_text(TR_ONLINE_RULES_SPENT, online_text_number(limits.spent),
            online_text_number(limits.budget), 0);
        ui_tooltip(x + 48, y, 330, 25, translation_for(TR_ONLINE_RULES_SPENT_HELP));
        if (ui_button("budget", x + 48, y, 330, 25, spent, 0)) {
            window_online_trade_rule_show_budget(data.city);
            return;
        }
        const uint8_t *off = why_not();
        ui_tooltip(x + 384, y, 120, 25, off ? off :
            translation_for(limits.is_paused ? TR_ONLINE_RULES_RESUME_HELP : TR_ONLINE_RULES_PAUSE_HELP));
        if (ui_button_unless("pause", x + 384, y, 120, 25,
            translation_for(limits.is_paused ? TR_ONLINE_RULES_RESUME : TR_ONLINE_RULES_PAUSE),
            limits.is_paused ? UI_IMPORTANT : 0, off)) {
            ask("pause", cn_limit_trade_rules(data.city, limits.budget, !limits.is_paused));
        }
    } else {
        ui_text_fit(translation_for(TR_ONLINE_RULES_NO_RULES), x + 48, y + 7, 450, FONT_NORMAL_BLACK, 0);
    }
    if (ui_button("market", x + 510, y, 114, 25, translation_for(TR_ONLINE_MARKET), 0)) {
        window_online_market_show(data.city);
    }
}

/** What the server answered, or what this is for */
static void layout_news(int x, int y, int width)
{
    const online_notice *last = online_notices_count() ? online_notices_get(online_notices_count() - 1) : 0;
    if (last && !window_is_drawing_underlying()) {
        ui_text_fit(last->text, x, y, width, FONT_NORMAL_PLAIN,
            last->kind == ONLINE_NOTICE_BAD ? UI_COLOR_BAD : COLOR_BLACK);
    } else {
        ui_text_fit(translation_for(TR_ONLINE_RULES_EXPLAINED), x, y, width, FONT_NORMAL_BLACK, 0);
    }
}

static void layout(void)
{
    int x = screen_dialog_offset_x();
    int y = screen_dialog_offset_y();
    ui_panel(x, y, 40, ADVISOR_HEIGHT);
    ui_image(image_group(GROUP_ADVISOR_ICONS) + 4, x + 10, y + 10);
    ui_text_fit(translation_for(TR_ONLINE_TRADE_ADVISOR), x + 60, y + 10, 560, FONT_LARGE_BLACK, 0);
    layout_news(x + 60, y + 36, 564);
    layout_list(x + LIST_X, y + LIST_Y);
    layout_footer(x, y + FOOTER_Y);
}

static int draw_background(void)
{
    // the toolkit knows only the whole window of the game
    graphics_reset_dialog();
    ui_draw(layout);
    graphics_in_dialog();
    return ADVISOR_HEIGHT;
}

static void draw_foreground(void)
{
    window_request_refresh();
}

static int handle_mouse(const mouse *m)
{
    return ui_handle_input(layout, mouse_get(), 0);
}

static void get_tooltip_text(advisor_tooltip_result *r)
{
    tooltip_context c = { 0 };
    ui_get_tooltip(&c);
    r->precomposed_text = c.precomposed_text;
}

const advisor_window_type *window_online_trade_advisor(void)
{
    static const advisor_window_type window = {
        draw_background,
        draw_foreground,
        handle_mouse,
        get_tooltip_text
    };
    data.city = online_goals_city();
    sort_goods();
    return &window;
}
