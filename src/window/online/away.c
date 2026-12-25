#include "away.h"

#include "city/finance.h"
#include "city/population.h"
#include "game/resource.h"
#include "game/time.h"
#include "graphics/window.h"
#include "input/input.h"
#include "online/client/empire.h"
#include "online/client/goals.h"
#include "online/client/net.h"
#include "online/client/text.h"
#include "online/client/works.h"
#include "online/sim.h"
#include "window/online/ui.h"

#include <string.h>

#define WIDTH_BLOCKS 34
#define HEIGHT_BLOCKS 29
#define MARGIN 24
#define TEXT_WIDTH (WIDTH_BLOCKS * 16 - 2 * MARGIN)
#define ROW_HEIGHT 40
#define LIST_BLOCKS 14

/** Whoever comes back so soon knows how the city was */
#define SHORTEST_ABSENCE_MILLIS (10 * 60 * 1000)

static struct {
    cn_away away;
    // the city goes on behind the window
    int64_t millis;
    int years;
    int months;
    int population;
    int treasury;
    ui_list list;
} data;

static const uint8_t *with_change(int before, int now)
{
    int change = now - before;
    uint8_t *text = (uint8_t *) online_text_number(change);
    if (change <= 0) {
        return online_text(TR_ONLINE_AWAY_CHANGE, online_text_number(now), text, 0);
    }
    return online_text(TR_ONLINE_AWAY_GROWTH, online_text_number(now), text, 0);
}

static int row(translation_key label, const uint8_t *value, int x, int y)
{
    ui_text(translation_for(label), x, y, FONT_NORMAL_BLACK, 0);
    ui_text_right(value, x + TEXT_WIDTH / 3, y, TEXT_WIDTH * 2 / 3, FONT_NORMAL_BROWN, 0);
    return y + 20;
}

static const uint8_t *describe(const cn_missed *missed, const uint8_t **details)
{
    const uint8_t *quantity = online_text_number(missed->quantity);
    const uint8_t *resource = online_text_resource(missed->resource);
    const uint8_t *city = online_empire_city_name(missed->city);
    const uint8_t *denarii = online_text_number(missed->denarii);
    switch (missed->kind) {
        case CN_MISSED_BOUGHT:
            *details = online_text(TR_ONLINE_MISSED_PAID, denarii, 0, 0);
            return online_text(TR_ONLINE_MISSED_BOUGHT, quantity, resource, 0);
        case CN_MISSED_SOLD:
            *details = online_text(TR_ONLINE_MISSED_EARNED, denarii, 0, 0);
            return online_text(TR_ONLINE_MISSED_SOLD, quantity, resource, 0);
        case CN_MISSED_NO_MONEY:
            *details = translation_for(TR_ONLINE_MISSED_NO_MONEY);
            return online_text(TR_ONLINE_MISSED_NOT_BOUGHT, quantity, resource, 0);
        case CN_MISSED_NO_GOODS:
            *details = translation_for(TR_ONLINE_MISSED_NO_GOODS);
            return online_text(TR_ONLINE_MISSED_NOT_SOLD, quantity, resource, 0);
        case CN_MISSED_WAREHOUSES_FULL:
            *details = online_text(TR_ONLINE_MISSED_AT_THE_GATES, quantity, resource, 0);
            return translation_for(TR_ONLINE_MISSED_WAREHOUSES_FULL);
        case CN_MISSED_TRIBUTE_PAID:
            *details = translation_for(TR_ONLINE_MISSED_TRIBUTE_PAID);
            return online_text(TR_ONLINE_MISSED_LOADS_LEFT, quantity, resource, 0);
        case CN_MISSED_TRIBUTE_RECEIVED:
            *details = translation_for(TR_ONLINE_MISSED_TRIBUTE_RECEIVED);
            return online_text(TR_ONLINE_MISSED_LOADS_CAME, quantity, resource, 0);
        case CN_MISSED_ATTACK_WON:
            *details = online_text(TR_ONLINE_MISSED_FALLEN_LOOT, quantity, denarii, 0);
            return online_text(TR_ONLINE_MISSED_ATTACK_WON, city, 0, 0);
        case CN_MISSED_ATTACK_LOST:
            *details = online_text(TR_ONLINE_MISSED_FALLEN, quantity, 0, 0);
            return online_text(TR_ONLINE_MISSED_ATTACK_LOST, city, 0, 0);
        case CN_MISSED_DEFENCE_WON:
            *details = online_text(missed->denarii ? TR_ONLINE_MISSED_FALLEN_PRIZE : TR_ONLINE_MISSED_FALLEN, quantity,
                denarii, 0);
            return online_text(TR_ONLINE_MISSED_DEFENCE_WON, city, 0, 0);
        case CN_MISSED_DEFENCE_LOST:
            *details = online_text(TR_ONLINE_MISSED_FALLEN_LOST, quantity, denarii, 0);
            return online_text(TR_ONLINE_MISSED_DEFENCE_LOST, city, 0, 0);
        case CN_MISSED_HELP_WON:
            *details = online_text(TR_ONLINE_MISSED_FALLEN, quantity, 0, 0);
            return online_text(TR_ONLINE_MISSED_HELP_WON, city, 0, 0);
        case CN_MISSED_HELP_LOST:
            *details = online_text(TR_ONLINE_MISSED_FALLEN, quantity, 0, 0);
            return online_text(TR_ONLINE_MISSED_HELP_LOST, city, 0, 0);
        case CN_MISSED_ARMY_TOO_SMALL:
            *details = online_text(TR_ONLINE_MISSED_TOO_FEW, quantity, 0, 0);
            return online_text(TR_ONLINE_MISSED_ARMY_BACK, city, 0, 0);
        case CN_MISSED_FLEET_UNPAID:
            *details = online_text(TR_ONLINE_MISSED_SHIPS_COST, denarii, 0, 0);
            return online_text(TR_ONLINE_MISSED_FLEET_BACK, city, 0, 0);
        case CN_MISSED_PORT_CLOSED:
            *details = online_text(TR_ONLINE_MISSED_LOADS_LOST, quantity, 0, 0);
            return online_text(TR_ONLINE_MISSED_PORT_CLOSED, online_text_number(missed->times), 0, 0);
        case CN_MISSED_CLOSED_PORT:
            *details = online_text(TR_ONLINE_MISSED_LOADS_TAKEN, quantity, 0, 0);
            return online_text(TR_ONLINE_MISSED_CLOSED_PORT, city, 0, 0);
        case CN_MISSED_CARGO_TAKEN:
            *details = online_text(TR_ONLINE_MISSED_BY_BLOCKADE, city, 0, 0);
            return online_text(TR_ONLINE_MISSED_CARGO_TAKEN, quantity, resource, 0);
        case CN_MISSED_SEA_BATTLE_WON:
            *details = online_text(TR_ONLINE_MISSED_FALLEN, quantity, 0, 0);
            return online_text(TR_ONLINE_MISSED_SEA_BATTLE_WON, city, 0, 0);
        case CN_MISSED_SEA_BATTLE_LOST:
            *details = online_text(TR_ONLINE_MISSED_FALLEN, quantity, 0, 0);
            return online_text(TR_ONLINE_MISSED_SEA_BATTLE_LOST, city, 0, 0);
        case CN_MISSED_REQUEST_FULFILLED:
            *details = online_text(TR_ONLINE_MISSED_REQUESTS_PAID, denarii, quantity, 0);
            return online_text(TR_ONLINE_MISSED_REQUESTS, online_text_number(missed->times), 0, 0);
        case CN_MISSED_TITLE:
            *details = translation_for(TR_ONLINE_MISSED_TITLE_HELP);
            return online_text(TR_ONLINE_MISSED_TITLE, online_text_number(missed->battle),
                online_goals_title(missed->resource, missed->quantity), 0);
        case CN_MISSED_STAGE_BUILT:
            *details = online_text(TR_ONLINE_MISSED_STAGES_HELP,
                online_works_faster(missed->resource, missed->quantity), 0, 0);
            return online_text(TR_ONLINE_MISSED_STAGES, online_text_number(missed->times), 0, 0);
        case CN_MISSED_GOODS_RECEIVED:
            *details = online_text(TR_ONLINE_MISSED_GIFT_FROM, city, 0, 0);
            return online_text(TR_ONLINE_MISSED_GIFT, quantity, resource, 0);
        case CN_MISSED_CARGO_SACKED:
            *details = translation_for(TR_ONLINE_MISSED_CARGO_SACKED_HELP);
            return online_text(TR_ONLINE_MISSED_CARGO_SACKED, quantity, 0, 0);
        case CN_MISSED_SACKED_CARGO:
            *details = translation_for(TR_ONLINE_MISSED_SACKED_CARGO_HELP);
            return online_text(TR_ONLINE_MISSED_SACKED_CARGO, city, quantity, 0);
        case CN_MISSED_PEACE_ENDING:
            *details = translation_for(TR_ONLINE_MISSED_PEACE_ENDING_TEXT);
            return online_text(TR_ONLINE_MISSED_PEACE_ENDING, city, 0, 0);
        default:
            *details = 0;
            return 0;
    }
}

static int icon_of(const cn_missed *missed)
{
    if (missed->kind == CN_MISSED_REQUEST_FULFILLED || missed->kind == CN_MISSED_TITLE) {
        return RESOURCE_GOLD;
    }
    if (missed->kind == CN_MISSED_STAGE_BUILT) {
        return RESOURCE_STONE;
    }
    return missed->resource ? missed->resource : RESOURCE_WEAPONS; // or it is about soldiers
}

static int is_bad(int kind)
{
    return kind == CN_MISSED_NO_MONEY || kind == CN_MISSED_NO_GOODS || kind == CN_MISSED_WAREHOUSES_FULL ||
        kind == CN_MISSED_ATTACK_LOST || kind == CN_MISSED_DEFENCE_LOST || kind == CN_MISSED_ARMY_TOO_SMALL ||
        kind == CN_MISSED_FLEET_UNPAID || kind == CN_MISSED_PORT_CLOSED || kind == CN_MISSED_CARGO_TAKEN ||
        kind == CN_MISSED_SEA_BATTLE_LOST || kind == CN_MISSED_PEACE_ENDING || kind == CN_MISSED_HELP_LOST ||
        kind == CN_MISSED_CARGO_SACKED;
}

static void layout_missed(int x, int y)
{
    ui_inner_panel(x, y, TEXT_WIDTH / 16, LIST_BLOCKS);
    int count = cn_missed_count();
    if (!count) {
        ui_text_lines(translation_for(TR_ONLINE_AWAY_QUIET), x + 12, y + 14, TEXT_WIDTH - 24, FONT_NORMAL_WHITE, 0);
        return;
    }
    int height = LIST_BLOCKS * 16 - 12;
    int first = ui_list_begin(&data.list, x, y + 6, TEXT_WIDTH, height, ROW_HEIGHT, count);
    int visible = ui_list_visible_rows(height, ROW_HEIGHT);
    for (int i = first; i < count && i < first + visible; i++) {
        cn_missed missed;
        const uint8_t *details = 0;
        const uint8_t *text = cn_missed_get(i, &missed) ? describe(&missed, &details) : 0;
        if (!text) {
            continue;
        }
        int top = y + 8 + (i - first) * ROW_HEIGHT;
        ui_resource_icon(icon_of(&missed), x + 8, top + 4);
        ui_text_fit(text, x + 42, top + 2, TEXT_WIDTH - 80, FONT_NORMAL_PLAIN,
            is_bad(missed.kind) ? UI_COLOR_ALERT : COLOR_WHITE);
        ui_text_fit(details, x + 42, top + 18, TEXT_WIDTH - 80, FONT_NORMAL_PLAIN, UI_COLOR_DIM);
    }
}

static void layout(void)
{
    int x, y;
    ui_dialog(WIDTH_BLOCKS, HEIGHT_BLOCKS, translation_for(TR_ONLINE_AWAY_TITLE), &x, &y);
    int bottom = y + HEIGHT_BLOCKS * 16 - 44;
    x += MARGIN;
    y += 50;
    if (data.away.since) {
        y += 6 + ui_text_lines(translation_for(TR_ONLINE_AWAY_EXPLAINED), x, y, TEXT_WIDTH, FONT_NORMAL_BLACK, 0);
        y = row(TR_ONLINE_AWAY_TIME, online_text(TR_ONLINE_AWAY_YEARS, online_text_duration(data.millis),
            online_text_number(data.years), online_text_number(data.months)), x, y);
        y = row(TR_ONLINE_POPULATION, with_change(data.away.population, data.population), x, y);
        y = row(TR_ONLINE_AWAY_TREASURY, with_change(data.away.treasury, data.treasury), x, y);
    }
    ui_text(translation_for(TR_ONLINE_AWAY_NEWS), x, y + 6, FONT_NORMAL_BLACK, 0);
    layout_missed(x, y + 26);
    int width = (TEXT_WIDTH - 16) / 2;
    if (ui_button("close", x + (TEXT_WIDTH - width) / 2, bottom, width, 27, translation_for(TR_ONLINE_CLOSE), 0)) {
        window_go_back();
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
    if (window_is(WINDOW_ONLINE_AWAY) && input_go_back_requested(m, h)) {
        window_go_back();
    }
}

void window_online_away_show(void)
{
    memset(&data, 0, sizeof(data));
    if (!cn_away_get(&data.away)) {
        return;
    }
    if (data.away.since) {
        data.millis = cn_server_time() - data.away.since;
        if (data.millis < SHORTEST_ABSENCE_MILLIS) {
            data.away.since = 0;
        }
    }
    if (!data.away.since && !cn_missed_count()) {
        return;
    }
    int ticks = (int) (sim_tick() - data.away.tick);
    int months = ticks > 0 ? ticks / (GAME_TIME_TICKS_PER_DAY * GAME_TIME_DAYS_PER_MONTH) : 0;
    data.years = months / 12;
    data.months = months % 12;
    data.population = city_population();
    data.treasury = city_finance_treasury();
    window_type window = {
        WINDOW_ONLINE_AWAY,
        draw_background,
        draw_foreground,
        handle_input,
        ui_get_tooltip
    };
    window_show(&window);
}
