#include "siege_window.h"

#include "graphics/window.h"
#include "input/input.h"
#include "online/client/empire.h"
#include "online/client/net.h"
#include "online/client/notices.h"
#include "online/client/session.h"
#include "online/client/text.h"
#include "window/online/ui.h"

#define WIDTH_BLOCKS 34
#define HEIGHT_BLOCKS 18
#define MARGIN 24
#define TEXT_WIDTH (WIDTH_BLOCKS * 16 - 2 * MARGIN)
#define HALF_HOURS 48
#define HALF_HOUR_WIDTH 10
#define DAY_MINUTES (24 * 60)
#define HOURS_WIDTH 220

static struct {
    int64_t city;
    int start;          /**< Minute of the day, for the player's clock */
    int minutes;
} data;

static int minute_of_day(int minute)
{
    return ((minute % DAY_MINUTES) + DAY_MINUTES) % DAY_MINUTES;
}

static void on_changed(int reply_code, int64_t id)
{
    if (reply_code == CN_REPLY_OK) {
        online_notices_add(ONLINE_NOTICE_GOOD, translation_for(TR_ONLINE_SIEGE_HOURS_CHANGED));
        if (window_is(WINDOW_ONLINE_SIEGE_WINDOW)) {
            window_go_back();
        }
    }
}

static void layout_day(int x, int y)
{
    int width = HALF_HOURS * HALF_HOUR_WIDTH;
    ui_fill(x - 1, y - 1, width + 2, 30, COLOR_BLACK);
    ui_group(x, y, width, 28);
    for (int i = 0; i < HALF_HOURS; i++) {
        int is_inside = minute_of_day(i * 30 - data.start) < data.minutes;
        color_t color = is_inside ? 0xffb5321e : i % 2 ? 0xffcfc3a5 : 0xffd9ceb2;
        int state = ui_area(ui_name("half hour", i), x + i * HALF_HOUR_WIDTH, y, HALF_HOUR_WIDTH, 28);
        ui_fill(x + i * HALF_HOUR_WIDTH, y, HALF_HOUR_WIDTH - 1, 28, color);
        if (ui_is_drawing() && (state & UI_HOVERED)) {
            ui_frame(x + i * HALF_HOUR_WIDTH, y, HALF_HOUR_WIDTH - 1, 28, COLOR_WHITE);
        }
        if (i == data.start / 30) {
            ui_mark_selected();
        }
        if (state & UI_CLICKED) {
            data.start = i * 30;
        }
    }
    for (int hour = 0; hour <= 24; hour += 3) {
        ui_text_centered(online_text_number(hour), x + hour * 2 * HALF_HOUR_WIDTH - 16, y + 34, 32, FONT_NORMAL_BLACK,
            0);
    }
}

/** The half hours are narrow for a finger or an unsteady hand */
static void layout_hours(int x, int y, int offset)
{
    const uint8_t *hours = online_text(TR_ONLINE_FROM_TO, online_text_clock(data.start - offset),
        online_text_clock(data.start - offset + data.minutes), 0);
    ui_text_centered(hours, x, y, TEXT_WIDTH, FONT_LARGE_BLACK, 0);
    int center = x + TEXT_WIDTH / 2;
    if (ui_button("earlier", center - HOURS_WIDTH / 2 - 26, y - 3, 26, 26, (const uint8_t *) "-", 0)) {
        data.start = minute_of_day(data.start - 30);
    }
    if (ui_button("later", center + HOURS_WIDTH / 2, y - 3, 26, 26, (const uint8_t *) "+", 0)) {
        data.start = minute_of_day(data.start + 30);
    }
}

static void layout(void)
{
    int x, y;
    ui_dialog(WIDTH_BLOCKS, HEIGHT_BLOCKS, translation_for(TR_ONLINE_SIEGE_HOURS), &x, &y);
    int bottom = y + HEIGHT_BLOCKS * 16 - 44;
    x += MARGIN;
    y += 52;
    y += 10 + ui_text_lines(translation_for(TR_ONLINE_SIEGE_HOURS_EXPLANATION), x, y, TEXT_WIDTH, FONT_NORMAL_BLACK, 0);
    int offset = online_text_utc_offset();
    layout_day(x + (TEXT_WIDTH - HALF_HOURS * HALF_HOUR_WIDTH) / 2, y);
    layout_hours(x, y + 62, offset);

    int width = (TEXT_WIDTH - 16) / 2;
    if (ui_button("save hours", x, bottom, width, 27, translation_for(TR_ONLINE_SAVE), 0)) {
        int request = cn_set_siege_window(data.city, minute_of_day(data.start - offset));
        ui_button_waits("save hours", request);
        online_session_await(request, on_changed);
    }
    if (ui_button("cancel", x + width + 16, bottom, width, 27, translation_for(TR_ONLINE_CANCEL), 0)) {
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
    if (window_is(WINDOW_ONLINE_SIEGE_WINDOW) && input_go_back_requested(m, h)) {
        window_go_back();
    }
}

void window_online_siege_window_show(int64_t city)
{
    const online_city *c = online_empire_find_city(city);
    if (!c) {
        return;
    }
    data.city = city;
    data.start = minute_of_day(c->net.siege_window_start + online_text_utc_offset());
    data.minutes = c->net.siege_window_minutes;
    window_type window = {
        WINDOW_ONLINE_SIEGE_WINDOW,
        draw_background,
        draw_foreground,
        handle_input,
        ui_get_tooltip
    };
    window_show(&window);
}
