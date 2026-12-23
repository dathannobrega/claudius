#include "send_goods.h"

#include "game/resource.h"
#include "graphics/window.h"
#include "input/input.h"
#include "online/client/empire.h"
#include "online/client/net.h"
#include "online/client/notices.h"
#include "online/client/session.h"
#include "online/client/society.h"
#include "online/client/text.h"
#include "online/sim.h"
#include "window/online/notices.h"
#include "window/online/ui.h"

#define WIDTH_BLOCKS 30
#define HEIGHT_BLOCKS 37
#define MARGIN 16
#define TEXT_WIDTH (WIDTH_BLOCKS * 16 - 2 * MARGIN)
#define COLUMNS 2
#define COLUMN_WIDTH (TEXT_WIDTH / COLUMNS)
#define ROW_HEIGHT 24
#define NUM_ROWS ((RESOURCE_MAX - RESOURCE_MIN + COLUMNS - 1) / COLUMNS)

static struct {
    int64_t city;
    int resource;
    int quantity;
} data = { 0, RESOURCE_WHEAT, 10 };

/** The city that gives: the one where the player is, or the oldest one */
static int64_t own_city(void)
{
    const online_city *here = online_session_place() == ONLINE_PLACE_CITY ?
        online_empire_find_city(online_session_place_id()) : 0;
    const online_city *city = here && here->net.mine ? here : online_empire_first_own_city();
    return city ? city->net.id : 0;
}

/** Only known inside of the city. @return -1 if not */
static int stored_in_city(int resource)
{
    if (!online_session_is_open() || online_session_place() != ONLINE_PLACE_CITY) {
        return -1;
    }
    sim_summary summary;
    sim_get_summary(&summary);
    return summary.stored[resource];
}

static void on_reply(int reply_code, int64_t id)
{
    if (reply_code != CN_REPLY_OK) {
        return;
    }
    online_notices_add(ONLINE_NOTICE_INFO, translation_for(TR_ONLINE_GOODS_ASKED));
    if (window_is(WINDOW_ONLINE_SEND_GOODS)) {
        window_go_back();
    }
}

static void layout_goods(int x, int y)
{
    ui_inner_panel(x, y, TEXT_WIDTH / 16, (NUM_ROWS * ROW_HEIGHT + 16 + 15) / 16);
    ui_group(x, y, TEXT_WIDTH, NUM_ROWS * ROW_HEIGHT + 16);
    for (int resource = RESOURCE_MIN; resource < RESOURCE_MAX; resource++) {
        int position = resource - RESOURCE_MIN;
        int left = x + 6 + position / NUM_ROWS * (COLUMN_WIDTH - 4);
        int top = y + 8 + position % NUM_ROWS * ROW_HEIGHT;
        int width = COLUMN_WIDTH - 10;
        int state = ui_area(ui_name("goods", resource), left, top, width, ROW_HEIGHT);
        int is_selected = resource == data.resource;
        if (is_selected) {
            ui_fill(left, top, width, ROW_HEIGHT, 0xff7a3018);
        }
        if (is_selected || (ui_is_drawing() && (state & UI_HOVERED))) {
            ui_frame(left, top, width, ROW_HEIGHT, is_selected ? COLOR_FONT_YELLOW : COLOR_WHITE);
        }
        if (is_selected) {
            ui_mark_selected();
        }
        if (state & UI_CLICKED) {
            data.resource = resource;
        }
        ui_image_in(resource_get_data(resource)->image.icon, left + 3, top + 2, 20, 20);
        int stored = stored_in_city(resource);
        ui_text_fit(online_text_resource(resource), left + 28, top + 7, width - 74, FONT_NORMAL_PLAIN,
            stored ? COLOR_WHITE : UI_COLOR_DIM);
        if (stored > 0) {
            ui_text_right(online_text_number(stored), left + width - 46, top + 7, 40, FONT_NORMAL_PLAIN, COLOR_WHITE);
        }
    }
}

/** @return 0 if some can be sent */
static const uint8_t *why_nothing(int is_known, int left)
{
    if (!is_known) {
        return translation_for(TR_ONLINE_REPLY_NOT_FOUND);
    }
    if (left <= 0) {
        return translation_for(TR_ONLINE_NO_GOODS_LEFT);
    }
    return stored_in_city(data.resource) ? 0 : translation_for(TR_ONLINE_NO_GOODS_STORED);
}

static int most_loads(int left)
{
    cn_society society;
    cn_society_get(&society);
    int most = left < society.largest_shipment ? left : society.largest_shipment;
    int stored = stored_in_city(data.resource);
    return stored >= 0 && stored < most ? stored : most;
}

static void layout(void)
{
    int x, y;
    ui_dialog(WIDTH_BLOCKS, HEIGHT_BLOCKS, translation_for(TR_ONLINE_SEND_GOODS), &x, &y);
    int bottom = y + HEIGHT_BLOCKS * 16;
    cn_governor governor;
    int is_known = cn_governor_of_city(data.city, &governor);
    int is_allied = is_known && governor.peace == CN_PEACE_ALLIED;
    const uint8_t *city = online_empire_city_name(data.city);
    const uint8_t *receiver = is_known ?
        online_text(TR_ONLINE_COUNTED, city, online_text_from_utf8(governor.name), 0) : city;
    x += MARGIN;
    ui_text_centered(online_text(TR_ONLINE_SEND_GOODS_TO, receiver, 0, 0), x, y + 46, TEXT_WIDTH, FONT_NORMAL_BROWN, 0);
    y += 66;
    layout_goods(x, y);
    y += (NUM_ROWS * ROW_HEIGHT + 16 + 15) / 16 * 16 + 10;

    int left = online_society_goods_left(is_allied);
    int most = most_loads(left);
    if (data.quantity > most) {
        data.quantity = most;
    }
    if (data.quantity < 1 && most > 0) {
        data.quantity = 1;
    }
    ui_resource_icon(data.resource, x, y);
    ui_text_fit(online_text_resource(data.resource), x + 32, y + 7, 200, FONT_NORMAL_BLACK, 0);
    data.quantity = ui_large_spinner("quantity", x + TEXT_WIDTH - 180, y, 180, data.quantity, most > 0, most, 1, 10);
    y += 34;
    y += ui_text_lines(online_text(is_allied ? TR_ONLINE_GOODS_LEFT_TO_ALLIES : TR_ONLINE_GOODS_LEFT_TODAY,
        online_text_number(left), 0, 0), x, y, TEXT_WIDTH, FONT_NORMAL_BLACK, 0) + 4;
    y += ui_text_lines(translation_for(TR_ONLINE_SEND_GOODS_EXPLANATION), x, y, TEXT_WIDTH, FONT_NORMAL_BLACK, 0) + 4;
    if (stored_in_city(data.resource) < 0) {
        ui_text_lines(translation_for(TR_ONLINE_STORED_UNKNOWN), x, y, TEXT_WIDTH, FONT_NORMAL_BLACK, 0);
    }

    window_online_notices_layout_last(x, bottom - 82, TEXT_WIDTH);
    int width = (TEXT_WIDTH - 16) / 2;
    if (ui_button("cancel", x, bottom - 44, width, 27, translation_for(TR_ONLINE_CANCEL), 0)) {
        window_go_back();
        return;
    }
    if (ui_button_unless("send", x + TEXT_WIDTH - width, bottom - 44, width, 27, translation_for(TR_ONLINE_SEND), 0,
        why_nothing(is_known, left))) {
        ui_button_waits("send",
            online_society_send_goods(own_city(), data.city, data.resource, data.quantity, on_reply));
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
    if (window_is(WINDOW_ONLINE_SEND_GOODS) && input_go_back_requested(m, h)) {
        window_go_back();
    }
}

void window_online_send_goods_show(int64_t city)
{
    data.city = city;
    data.quantity = 10;
    // what the city has most of
    int most = 0;
    for (int resource = RESOURCE_MIN; resource < RESOURCE_MAX; resource++) {
        int stored = stored_in_city(resource);
        if (stored > most) {
            most = stored;
            data.resource = resource;
        }
    }
    window_type window = {
        WINDOW_ONLINE_SEND_GOODS,
        draw_background,
        draw_foreground,
        handle_input,
        ui_get_tooltip
    };
    window_show(&window);
}
