#include "found_city.h"

#include "core/string.h"
#include "game/resource.h"
#include "graphics/window.h"
#include "input/input.h"
#include "online/client/empire.h"
#include "online/client/net.h"
#include "online/client/session.h"
#include "online/client/text.h"
#include "window/online/ui.h"

#define WIDTH_BLOCKS 28
#define HEIGHT_BLOCKS 24
#define MARGIN 24
#define TEXT_WIDTH (WIDTH_BLOCKS * 16 - 2 * MARGIN)

static uint8_t name[CN_NAME_SIZE];
static input_box name_box = {
    .font = FONT_NORMAL_WHITE, .allow_punctuation = 1, .text = name, .text_length = 33
};

static struct {
    int slot;
    int is_waiting;
    int is_name_missing;
} data;

static const online_slot *find_slot(void)
{
    for (int i = 0; i < online_empire_slot_count(); i++) {
        const online_slot *slot = online_empire_slot(i);
        if (slot->net.id == data.slot) {
            return slot;
        }
    }
    return 0;
}

static void on_founded(int reply_code, int64_t id)
{
    data.is_waiting = 0;
    if (reply_code == CN_REPLY_OK) {
        ui_release_keyboard();
        online_session_enter_city(id);
    }
}

static void found_city(void)
{
    char utf8[CN_NAME_SIZE];
    data.is_name_missing = !online_text_name_to_utf8(name, utf8);
    if (data.is_name_missing) {
        ui_release_keyboard();
        ui_focus_text_field(&name_box);
        return;
    }
    ui_release_keyboard();
    int request = cn_found_city(data.slot, utf8);
    data.is_waiting = request > 0;
    ui_button_waits("found it", request);
    online_session_await(request, on_founded);
}

static void close_window(void)
{
    ui_release_keyboard();
    window_go_back();
}

static int layout_products(const online_slot *slot, int x, int y)
{
    ui_text(translation_for(TR_ONLINE_PRODUCES), x, y, FONT_NORMAL_BLACK, 0);
    y += 20;
    int column = 0;
    for (int resource = RESOURCE_MIN; resource < RESOURCE_MAX; resource++) {
        if (!online_empire_slot_produces(slot, resource)) {
            continue;
        }
        if (column == 3) {
            column = 0;
            y += 30;
        }
        int left = x + column * (TEXT_WIDTH / 3);
        ui_resource_icon(resource, left, y);
        ui_text_fit(online_text_resource(resource), left + 32, y + 8, TEXT_WIDTH / 3 - 36, FONT_NORMAL_BLACK, 0);
        column++;
    }
    return y + 38;
}

static void layout(void)
{
    const online_slot *slot = find_slot();
    if (!slot) {
        return;
    }
    int x, y;
    ui_dialog(WIDTH_BLOCKS, HEIGHT_BLOCKS, online_text(TR_ONLINE_FOUND_CITY_IN, slot->name, 0, 0), &x, &y);
    int bottom = y + HEIGHT_BLOCKS * 16 - 44;
    x += MARGIN;
    y += 54;
    ui_text(translation_for(TR_ONLINE_CITY_NAME), x, y, FONT_NORMAL_BLACK, 0);
    int is_accepted = ui_text_field("city name", &name_box, x, y + 16, TEXT_WIDTH / 16);
    char utf8[CN_NAME_SIZE];
    data.is_name_missing = data.is_name_missing && !online_text_name_to_utf8(name, utf8);
    if (data.is_name_missing) {
        ui_text(translation_for(TR_ONLINE_NAME_MISSING), x, y + 54, FONT_NORMAL_RED, 0);
    }
    y = layout_products(slot, x, y + 76);
    y += 6 + ui_text_lines(translation_for(slot->net.coastal ? TR_ONLINE_COAST_EXPLANATION :
        TR_ONLINE_NO_COAST_EXPLANATION), x, y, TEXT_WIDTH, FONT_NORMAL_BLACK, 0);
    ui_text_lines(translation_for(TR_ONLINE_FOUND_EXPLANATION), x, y, TEXT_WIDTH, FONT_NORMAL_BLACK, 0);

    int width = (TEXT_WIDTH - 16) / 2;
    int is_founding = ui_button("found it", x, bottom, width, 27, translation_for(TR_ONLINE_FOUND_CITY), 0);
    // the city is founded even if nobody waits for the answer
    int is_cancelled = ui_button("cancel", x + width + 16, bottom, width, 27,
        translation_for(data.is_waiting ? TR_ONLINE_CLOSE : TR_ONLINE_CANCEL), 0);
    if (is_cancelled) {
        close_window();
    } else if ((is_founding || is_accepted) && !data.is_waiting) {
        found_city();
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
    if (window_is(WINDOW_ONLINE_FOUND_CITY) && input_go_back_requested(m, h)) {
        close_window();
    }
}

void window_online_found_city_show(int slot)
{
    data.slot = slot;
    data.is_waiting = 0;
    data.is_name_missing = 0;
    const online_slot *place = find_slot();
    if (!place) {
        return;
    }
    string_copy(place->name, name, name_box.text_length);
    window_type window = {
        WINDOW_ONLINE_FOUND_CITY,
        draw_background,
        draw_foreground,
        handle_input,
        ui_get_tooltip
    };
    window_show(&window);
    ui_focus_text_field(&name_box);
}
