#include "rome_advisor.h"

#include "city/finance.h"
#include "game/resource.h"
#include "graphics/button.h"
#include "graphics/generic_button.h"
#include "graphics/graphics.h"
#include "graphics/image.h"
#include "graphics/panel.h"
#include "graphics/text.h"
#include "online/client/goals.h"
#include "online/client/net.h"
#include "online/client/text.h"
#include "online/debt.h"
#include "window/online/goals.h"

#define ADVISOR_HEIGHT 27
#define TEXT_X 60
#define TEXT_WIDTH 544

#define ROWS_X 32
#define ROWS_Y 90
#define ROWS_WIDTH 576
#define ROW_HEIGHT 44
#define VISIBLE_ROWS 5
#define BAR_WIDTH 300
#define FACTS_Y 320

#define COLOR_GOLD 0xffe8c040
#define COLOR_BAR_BACKGROUND 0xff302010

static void button_show_requests(const generic_button *button);

static generic_button buttons[] = {
    { 320, 396, 288, 22, button_show_requests }
};

static unsigned int focus_button_id;

static void draw_request(const cn_roman_request *request, int y)
{
    int icon = online_goals_icon(request);
    if (icon) {
        image_draw(resource_get_data(icon)->image.icon, ROWS_X + 12, y + 8, COLOR_MASK_NONE, SCALE_NONE);
    }
    int x = ROWS_X + 48;
    int right = ROWS_X + ROWS_WIDTH - 14;
    const uint8_t *reward = online_text(TR_ONLINE_GOALS_REWARD, online_text_number(request->denarii),
        online_text_number(request->glory), 0);
    int reward_width = text_get_width(reward, FONT_NORMAL_PLAIN) + 4;
    text_draw(reward, right - reward_width, y + 6, FONT_NORMAL_PLAIN, COLOR_GOLD);
    text_draw_ellipsized(online_goals_request(request->kind, request->step, request->resource, request->target), x,
        y + 6, right - reward_width - 12 - x, FONT_NORMAL_WHITE, 0);

    graphics_fill_rect(x, y + 25, BAR_WIDTH, 8, COLOR_BAR_BACKGROUND);
    graphics_fill_rect(x, y + 25, BAR_WIDTH * online_goals_percent(request) / 100, 8, COLOR_GOLD);
    text_draw(online_text(TR_ONLINE_GOALS_PROGRESS, online_text_number(request->progress),
        online_text_number(request->target), 0), x + BAR_WIDTH + 12, y + 24, FONT_NORMAL_PLAIN, COLOR_WHITE);
}

/** @return its height */
static int draw_fact(const uint8_t *text, int y)
{
    return text_draw_multiline(text, ROWS_X, y, ROWS_WIDTH, 0, FONT_NORMAL_BLACK, 0) + 2;
}

static int draw_background(void)
{
    outer_panel_draw(0, 0, 40, ADVISOR_HEIGHT);
    image_draw(image_group(GROUP_ADVISOR_ICONS) + 2, 10, 10, COLOR_MASK_NONE, SCALE_NONE);
    text_draw(translation_for(TR_ONLINE_GOALS_TAB_REQUESTS), TEXT_X, 12, FONT_LARGE_BLACK, 0);
    text_draw_multiline(translation_for(TR_ONLINE_GOALS_EXPLAINED), TEXT_X, 48, TEXT_WIDTH, 0, FONT_NORMAL_BLACK, 0);

    inner_panel_draw(ROWS_X, ROWS_Y, ROWS_WIDTH / 16, 14);
    int64_t city = online_goals_city();
    int count = 0;
    for (int i = 0; i < cn_roman_request_count() && count < VISIBLE_ROWS; i++) {
        cn_roman_request request;
        if (cn_roman_request_get(i, &request) && request.city == city) {
            draw_request(&request, ROWS_Y + 2 + count * ROW_HEIGHT);
            count++;
        }
    }
    cn_requests_state state;
    int has_state = cn_requests_state_get(city, &state);
    if (!count) {
        text_draw_multiline(has_state && state.next ?
            online_text(TR_ONLINE_GOALS_NEXT, online_text_until(state.next), 0, 0) :
            translation_for(TR_ONLINE_GOALS_NOT_YET), ROWS_X + 16, ROWS_Y + 16, ROWS_WIDTH - 32, 0,
            FONT_NORMAL_WHITE, 0);
    }

    int y = FACTS_Y;
    if (has_state && state.most) {
        y += draw_fact(online_text(TR_ONLINE_ROME_WEEK, online_text_number(state.paid), online_text_number(state.most),
            0), y);
    }
    y += draw_fact(online_text(TR_ONLINE_ROME_TRIBUTE,
        online_text_number(city_finance_overview_last_year()->expenses.tribute), 0, 0), y);
    int offer = debt_agreement_offer();
    int owed = debt_agreement_owed();
    if (offer > 0 || owed > 0) {
        draw_fact(online_text(offer > 0 ? TR_ONLINE_DEBT_OFFER : TR_ONLINE_DEBT_OWED,
            online_text_number(offer > 0 ? offer : owed), 0, 0), y);
    } else {
        draw_fact(online_text(TR_ONLINE_ROME_NO_SALARY, online_text_number(city_finance_treasury()), 0, 0), y);
    }
    return ADVISOR_HEIGHT;
}

static void draw_foreground(void)
{
    const generic_button *button = &buttons[0];
    button_border_draw(button->x, button->y, button->width, button->height, focus_button_id == 1);
    text_draw_centered(translation_for(TR_ONLINE_ROME_SHOW_REQUESTS), button->x, button->y + 6, button->width,
        FONT_NORMAL_BLACK, 0);
}

static int handle_mouse(const mouse *m)
{
    return generic_buttons_handle_mouse(m, 0, 0, buttons, 1, &focus_button_id);
}

static void button_show_requests(const generic_button *button)
{
    window_online_goals_show_requests();
}

static void get_tooltip_text(advisor_tooltip_result *r)
{
    if (focus_button_id) {
        r->translation_key = TR_ONLINE_ROME_SHOW_REQUESTS_HELP;
    }
}

const advisor_window_type *window_online_rome_advisor(void)
{
    static const advisor_window_type window = {
        draw_background,
        draw_foreground,
        handle_mouse,
        get_tooltip_text
    };
    return &window;
}
