#include "goals.h"

#include "game/resource.h"
#include "graphics/window.h"
#include "input/input.h"
#include "online/city_command.h"
#include "online/client/empire.h"
#include "online/client/goals.h"
#include "online/client/net.h"
#include "online/client/preferences.h"
#include "online/client/session.h"
#include "online/client/text.h"
#include "online/debt.h"
#include "window/online/great_work.h"
#include "window/online/notices.h"
#include "window/online/ui.h"

#include <string.h>

#define WIDTH_BLOCKS 44
#define HEIGHT_BLOCKS 37
#define MARGIN 24
#define TEXT_WIDTH (WIDTH_BLOCKS * 16 - 2 * MARGIN)
#define PANEL_BLOCKS (TEXT_WIDTH / 16)
#define CONTENT_TOP 108
#define SEASON_WIDTH 288

#define HEADER_HEIGHT 16

#define CARD_HEIGHT 118
#define VISIBLE_CARDS 3
#define EXCHANGE_WIDTH 124
#define DEBT_BUTTON_WIDTH 150
#define MILLIS_FOR_AN_ORDER 3000
#define PROGRESS_WIDTH 130

#define TOP_ROWS 10
#define ROW_HEIGHT 22
#define HALL_BLOCKS 21
#define MILLIS_PER_UPDATE 60000

#define COLOR_GOAL_GOLD 0xffe8c040
#define COLOR_OWN_ROW 0xff6a5520

enum {
    TAB_REQUESTS,
    TAB_WORK,
    TAB_RANKINGS,
    TAB_HALL,
    TAB_MAX
};

static struct {
    int tab;
    int ranking;
    int is_loading;
    int64_t next_update;
    int64_t agreement_sent;
    ui_list requests;
    ui_list hall;
} data;

static void on_loaded(int reply_code, int64_t id)
{
    data.is_loading = 0;
}

/** What is only sent to who asks for it. Again from time to time while it is on the screen */
static void ask(void)
{
    data.next_update = cn_server_time() + MILLIS_PER_UPDATE;
    if (data.tab == TAB_RANKINGS || data.tab == TAB_HALL) {
        int request = data.tab == TAB_RANKINGS ? cn_ask_rankings() : cn_ask_hall();
        data.is_loading = request > 0;
        online_session_await(request, on_loaded);
    }
}

static void show_tab(int tab)
{
    data.tab = tab;
    ask();
}

static void layout_season(int x, int y)
{
    cn_goals goals;
    if (!cn_goals_get(&goals)) {
        return;
    }
    ui_text_fit(online_text(TR_ONLINE_GOALS_SEASON, online_text_number(goals.season), online_text_until(goals.ends), 0),
        x, y, SEASON_WIDTH - 8, FONT_NORMAL_BLACK, 0);
    ui_text_right(online_text(TR_ONLINE_GOALS_GLORY, online_text_number(goals.season_glory),
        online_text_number(goals.total_glory), 0), x + SEASON_WIDTH, y, TEXT_WIDTH - SEASON_WIDTH, FONT_NORMAL_BLACK,
        0);
}

static void layout_tabs(int x, int y)
{
    static const struct {
        const char *name;
        translation_key text;
    } tabs[TAB_MAX] = {
        { "tab requests", TR_ONLINE_GOALS_TAB_REQUESTS },
        { "tab work", TR_ONLINE_WORK },
        { "tab rankings", TR_ONLINE_GOALS_TAB_RANKINGS },
        { "tab hall", TR_ONLINE_GOALS_TAB_HALL }
    };
    int width = (TEXT_WIDTH - (TAB_MAX - 1) * 4) / TAB_MAX;
    ui_group(x, y, TEXT_WIDTH, 27);
    for (int i = 0; i < TAB_MAX; i++) {
        if (ui_button(tabs[i].name, x + i * (width + 4), y, width, 27, translation_for(tabs[i].text),
            data.tab == i ? UI_SELECTED : 0)) {
            show_tab(i);
        }
    }
}

/* ---- What Rome asks for ---- */

static void layout_request(const cn_roman_request *request, const cn_requests_state *state, int index, int x, int y,
    int width)
{
    ui_inner_panel(x, y, width / 16, CARD_HEIGHT / 16);
    int left = x + 14;
    int icon = online_goals_icon(request);
    if (icon) {
        ui_resource_icon(icon, x + 10, y + 7);
        left += 28;
    }
    const uint8_t *reward = online_text(TR_ONLINE_GOALS_REWARD, online_text_number(request->denarii),
        online_text_number(request->glory), 0);
    int reward_width = ui_text_width(reward, FONT_NORMAL_PLAIN);
    ui_text_right(reward, x + width - 14 - reward_width, y + 12, reward_width, FONT_NORMAL_PLAIN, COLOR_GOAL_GOLD);
    const uint8_t *text = online_goals_request(request->kind, request->step, request->resource, request->target);
    if (request->step) {
        text = online_text(TR_ONLINE_GOALS_STEP, online_text_number(request->step), online_text_number(CN_FIRST_STEPS),
            text);
    }
    ui_text_fit(text, left, y + 12, x + width - 28 - reward_width - left, FONT_NORMAL_WHITE, 0);

    int text_width = width - 42 - EXCHANGE_WIDTH;
    ui_bar(x + 14, y + 36, text_width - PROGRESS_WIDTH, 12, online_goals_percent(request), COLOR_GOAL_GOLD);
    ui_text_fit(online_text(TR_ONLINE_GOALS_PROGRESS, online_text_number(request->progress),
        online_text_number(request->target), 0), x + 22 + text_width - PROGRESS_WIDTH, y + 37, PROGRESS_WIDTH - 8,
        FONT_NORMAL_PLAIN, COLOR_WHITE);
    ui_text_lines(online_goals_request_help(request), x + 14, y + 56, text_width, FONT_NORMAL_PLAIN, UI_COLOR_DIM);

    int must_wait = state->exchange > cn_server_time();
    int button_x = x + width - 14 - EXCHANGE_WIDTH;
    int button_y = y + 70;
    const char *name = ui_name("exchange", index);
    ui_row(request->id);
    ui_tooltip(button_x, button_y, EXCHANGE_WIDTH, 25, translation_for(TR_ONLINE_GOALS_EXCHANGE_HELP));
    if (ui_button_unless(name, button_x, button_y, EXCHANGE_WIDTH, 25, translation_for(TR_ONLINE_GOALS_EXCHANGE),
        UI_FILLED, must_wait ? online_text(TR_ONLINE_GOALS_EXCHANGE_WAIT, online_text_until(state->exchange), 0, 0) :
        0)) {
        int exchange = cn_exchange_request(request->id);
        ui_button_waits(name, exchange);
        online_session_await(exchange, 0);
    }
    ui_row(0);
}

/**
 * What Rome offers to a city in debt, and what the city owes it afterwards. Only the city that is played here knows it
 * @return its height, 0 if there is nothing to say
 */
static int layout_debt(int x, int y)
{
    if (online_session_place() != ONLINE_PLACE_CITY) {
        return 0;
    }
    int offer = debt_agreement_offer();
    int owed = debt_agreement_owed();
    int height = 0;
    if (offer > 0) {
        height = ui_text_lines(online_text(TR_ONLINE_DEBT_OFFER, online_text_number(offer), 0, 0), x, y,
            TEXT_WIDTH - DEBT_BUTTON_WIDTH - 12, FONT_NORMAL_BLACK, 0);
        // until the order comes back from the server the offer is still there
        int is_waiting = cn_server_time() < data.agreement_sent + MILLIS_FOR_AN_ORDER;
        if (ui_button_unless("debt agreement", x + TEXT_WIDTH - DEBT_BUTTON_WIDTH, y, DEBT_BUTTON_WIDTH, 27,
            translation_for(is_waiting ? TR_ONLINE_WAITING : TR_ONLINE_DEBT_ACCEPT), UI_NEWS,
            is_waiting ? translation_for(TR_ONLINE_WAITING_HELP) : 0)) {
            data.agreement_sent = cn_server_time();
            city_command_debt_agreement();
        }
    } else if (owed > 0) {
        height = ui_text_lines(online_text(TR_ONLINE_DEBT_OWED, online_text_number(owed), 0, 0), x, y, TEXT_WIDTH,
            FONT_NORMAL_BLACK, 0);
    }
    return height;
}

static void layout_requests(int x, int y)
{
    int64_t city = online_goals_city();
    if (!city) {
        ui_text_lines(translation_for(TR_ONLINE_GOALS_NO_CITY), x, y, TEXT_WIDTH, FONT_NORMAL_BLACK, 0);
        return;
    }
    int text_height = layout_debt(x, y);
    if (!text_height) {
        ui_text_lines(translation_for(TR_ONLINE_GOALS_EXPLAINED), x, y, TEXT_WIDTH, FONT_NORMAL_BLACK, 0);
    }
    y += text_height > 32 ? text_height + 8 : 40;
    cn_requests_state state;
    if (!cn_requests_state_get(city, &state)) {
        memset(&state, 0, sizeof(state));
    }
    int count = 0;
    for (int i = 0; i < cn_roman_request_count(); i++) {
        cn_roman_request request;
        count += cn_roman_request_get(i, &request) && request.city == city;
    }
    int height = VISIBLE_CARDS * CARD_HEIGHT;
    int first = ui_list_begin(&data.requests, x, y, TEXT_WIDTH, height, CARD_HEIGHT, count);
    int width = count > VISIBLE_CARDS ? TEXT_WIDTH - 48 : TEXT_WIDTH;
    int index = 0;
    for (int i = 0; i < cn_roman_request_count(); i++) {
        cn_roman_request request;
        if (!cn_roman_request_get(i, &request) || request.city != city) {
            continue;
        }
        if (index >= first && index < first + VISIBLE_CARDS) {
            layout_request(&request, &state, index, x, y + (index - first) * CARD_HEIGHT, width);
        }
        index++;
    }
    if (!count && !state.next) {
        ui_text_lines(translation_for(TR_ONLINE_GOALS_NOT_YET), x, y + 10, TEXT_WIDTH, FONT_NORMAL_BLACK, 0);
    } else if (count < VISIBLE_CARDS && state.next) {
        ui_text_lines(online_text(TR_ONLINE_GOALS_NEXT, online_text_until(state.next), 0, 0), x,
            y + count * CARD_HEIGHT + 10, TEXT_WIDTH, FONT_NORMAL_BLACK, 0);
    }
    if (state.most) {
        ui_text_fit(online_text(TR_ONLINE_GOALS_WEEK, online_text_number(state.paid), online_text_number(state.most),
            0), x, y + height + 4, TEXT_WIDTH, FONT_NORMAL_BROWN, 0);
    }
}

/* ---- Rankings ---- */

static const uint8_t *value_of(int ranking, int64_t value)
{
    return ranking == CN_RANKING_TRADE || ranking == CN_RANKING_BUILDERS ?
        online_text(TR_ONLINE_GOALS_DENARII, online_text_number(value), 0, 0) : online_text_number(value);
}

static void layout_standing(const cn_standing *standing, int x, int y)
{
    int width = TEXT_WIDTH - 16;
    if (standing->mine) {
        ui_fill(x + 8, y - 5, width, ROW_HEIGHT - 1, COLOR_OWN_ROW);
    }
    color_t color = standing->mine ? COLOR_GOAL_GOLD : standing->place <= 3 ? COLOR_WHITE : UI_COLOR_DIM;
    ui_text_right(online_text_number(standing->place), x + 8, y, 44, FONT_NORMAL_PLAIN, color);
    ui_text_fit(standing->name[0] ? online_text_from_utf8(standing->name) : translation_for(TR_ONLINE_GOALS_YOU),
        x + 72, y, width - 240, FONT_NORMAL_PLAIN, color);
    ui_text_right(value_of(standing->ranking, standing->value), x + width - 160, y, 150, FONT_NORMAL_PLAIN, color);
}

static void layout_rankings(int x, int y)
{
    static const translation_key help[CN_RANKING_MAX] = {
        TR_ONLINE_RANKING_PEOPLE_HELP, TR_ONLINE_RANKING_TRADE_HELP, TR_ONLINE_RANKING_CULTURE_HELP,
        TR_ONLINE_RANKING_WAR_HELP, TR_ONLINE_RANKING_GLORY_HELP, TR_ONLINE_RANKING_BUILDERS_HELP
    };
    int width = (TEXT_WIDTH - (CN_RANKING_MAX - 1) * 4) / CN_RANKING_MAX;
    ui_group(x, y, TEXT_WIDTH, 25);
    for (int i = 0; i < CN_RANKING_MAX; i++) {
        if (ui_button(ui_name("ranking", i), x + i * (width + 4), y, width, 25, online_goals_ranking(i),
            data.ranking == i ? UI_SELECTED : 0)) {
            data.ranking = i;
        }
    }
    y += 34;
    ui_text_lines(translation_for(help[data.ranking]), x, y, TEXT_WIDTH, FONT_NORMAL_BLACK, 0);
    y += 40;
    ui_text_right(translation_for(TR_ONLINE_GOALS_COLUMN_PLACE), x, y, 52, FONT_NORMAL_BROWN, 0);
    ui_text(translation_for(TR_ONLINE_GOVERNOR), x + 72, y, FONT_NORMAL_BROWN, 0);
    ui_text_right(online_goals_ranking(data.ranking), x + TEXT_WIDTH - 176, y, 150, FONT_NORMAL_BROWN, 0);
    y += HEADER_HEIGHT;
    ui_inner_panel(x, y, PANEL_BLOCKS, 17);
    int rows = 0;
    for (int i = 0; i < cn_standing_count(); i++) {
        cn_standing standing;
        if (cn_standing_get(i, &standing) && standing.ranking == data.ranking && rows <= TOP_ROWS) {
            // a little below the others if there are governors between them
            int gap = standing.place > rows + 1 ? 6 : 0;
            layout_standing(&standing, x, y + 14 + rows * ROW_HEIGHT + gap);
            rows++;
        }
    }
    if (!rows) {
        ui_text_lines(translation_for(data.is_loading ? TR_ONLINE_GOALS_LOADING : TR_ONLINE_GOALS_NOBODY), x + 14,
            y + 14, TEXT_WIDTH - 28, FONT_NORMAL_WHITE, 0);
    }
    ui_text_lines(translation_for(TR_ONLINE_GOALS_TITLES_HELP), x, y + 17 * 16 + 8, TEXT_WIDTH, FONT_NORMAL_BROWN, 0);
}

/* ---- Hall of fame ---- */

static void layout_hall(int x, int y)
{
    ui_text_lines(translation_for(TR_ONLINE_GOALS_HALL_HELP), x, y, TEXT_WIDTH, FONT_NORMAL_BLACK, 0);
    y += 40;
    ui_text_right(translation_for(TR_ONLINE_GOALS_COLUMN_SEASON), x, y, 94, FONT_NORMAL_BROWN, 0);
    ui_text(translation_for(TR_ONLINE_GOALS_TITLE_ROW), x + 118, y, FONT_NORMAL_BROWN, 0);
    ui_text(translation_for(TR_ONLINE_GOVERNOR), x + 336, y, FONT_NORMAL_BROWN, 0);
    ui_text_right(translation_for(TR_ONLINE_GOALS_COLUMN_RESULT), x + 500, y, 100, FONT_NORMAL_BROWN, 0);
    y += HEADER_HEIGHT;
    ui_inner_panel(x, y, PANEL_BLOCKS, HALL_BLOCKS);
    int count = cn_hall_count();
    if (!count) {
        ui_text_lines(translation_for(data.is_loading ? TR_ONLINE_GOALS_LOADING : TR_ONLINE_GOALS_HALL_EMPTY), x + 14,
            y + 14, TEXT_WIDTH - 28, FONT_NORMAL_WHITE, 0);
        return;
    }
    int height = HALL_BLOCKS * 16 - 12;
    int first = ui_list_begin(&data.hall, x, y + 6, TEXT_WIDTH, height, ROW_HEIGHT, count);
    int visible = ui_list_visible_rows(height, ROW_HEIGHT);
    int season = 0;
    for (int i = first; i < count && i < first + visible; i++) {
        cn_title title;
        if (!cn_hall_get(i, &title)) {
            continue;
        }
        int top = y + 14 + (i - first) * ROW_HEIGHT;
        if (title.mine) {
            ui_fill(x + 8, top - 5, TEXT_WIDTH - 56, ROW_HEIGHT - 1, COLOR_OWN_ROW);
        }
        color_t color = title.mine ? COLOR_GOAL_GOLD : title.place == 1 ? COLOR_WHITE : UI_COLOR_DIM;
        if (title.season != season) {
            season = title.season;
            ui_text_right(online_text_number(season), x + 14, top, 80, FONT_NORMAL_PLAIN, COLOR_WHITE);
        }
        ui_text_fit(online_goals_title(title.ranking, title.place), x + 118, top, 212, FONT_NORMAL_PLAIN, color);
        ui_text_fit(online_text_from_utf8(title.name), x + 336, top, 168, FONT_NORMAL_PLAIN, color);
        ui_text_right(value_of(title.ranking, title.value), x + 500, top, 100, FONT_NORMAL_PLAIN, color);
    }
}

static void layout(void)
{
    int x, y;
    ui_dialog(WIDTH_BLOCKS, HEIGHT_BLOCKS, translation_for(TR_ONLINE_GOALS), &x, &y);
    int bottom = y + HEIGHT_BLOCKS * 16 - 42;
    x += MARGIN;
    layout_season(x, y + 50);
    layout_tabs(x, y + 70);
    if (data.tab == TAB_RANKINGS) {
        layout_rankings(x, y + CONTENT_TOP);
    } else if (data.tab == TAB_HALL) {
        layout_hall(x, y + CONTENT_TOP);
    } else if (data.tab == TAB_WORK) {
        window_online_great_work_layout(x, y + CONTENT_TOP, TEXT_WIDTH);
    } else {
        layout_requests(x, y + CONTENT_TOP);
    }
    online_preferences *preferences = online_preferences_get();
    if (data.tab == TAB_WORK) {
        // what the city answered to the gifts, that would be hidden behind this window
        window_online_notices_layout_last(x, bottom, TEXT_WIDTH - 170);
    } else if (ui_checkbox("show goals", x, bottom + 3, TEXT_WIDTH - 170, translation_for(TR_ONLINE_SHOW_GOALS),
        preferences->show_goals)) {
        preferences->show_goals = !preferences->show_goals;
        online_preferences_save();
    }
    if (ui_button("close", x + TEXT_WIDTH - 160, bottom, 160, 27, translation_for(TR_ONLINE_CLOSE), 0)) {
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
    if (cn_server_time() >= data.next_update) {
        ask();
    }
    ui_handle_input(layout, m, h);
    if (window_is(WINDOW_ONLINE_GOALS) && input_go_back_requested(m, h)) {
        window_go_back();
    }
}

static void show(int tab)
{
    int ranking = data.ranking;
    memset(&data, 0, sizeof(data));
    data.ranking = ranking;
    window_online_great_work_reset();
    show_tab(tab);
    window_type window = {
        WINDOW_ONLINE_GOALS,
        draw_background,
        draw_foreground,
        handle_input,
        ui_get_tooltip
    };
    window_show(&window);
}

void window_online_goals_show(void)
{
    show(data.tab);
}

void window_online_goals_show_requests(void)
{
    show(TAB_REQUESTS);
}

void window_online_goals_show_great_work(void)
{
    show(TAB_WORK);
}
