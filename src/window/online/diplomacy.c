#include "diplomacy.h"

#include "graphics/window.h"
#include "input/input.h"
#include "online/client/text.h"
#include "window/online/ui.h"

#define WIDTH_BLOCKS 40
#define HEIGHT_BLOCKS 28

static void layout(void)
{
    int x, y;
    ui_dialog(WIDTH_BLOCKS, HEIGHT_BLOCKS, translation_for(TR_ONLINE_DIPLOMACY), &x, &y);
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
    if (window_is(WINDOW_ONLINE_DIPLOMACY) && input_go_back_requested(m, h)) {
        window_go_back();
    }
}

void window_online_diplomacy_show(void)
{
    window_type window = {
        WINDOW_ONLINE_DIPLOMACY,
        draw_background,
        draw_foreground,
        handle_input,
        ui_get_tooltip
    };
    window_show(&window);
}
