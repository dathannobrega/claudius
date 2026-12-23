#include "notices.h"

#include "graphics/text.h"
#include "graphics/window.h"
#include "online/client/notices.h"
#include "online/client/session.h"
#include "window/online/ui.h"

#define MAX_WIDTH 420
#define PADDING 8
#define STRIPE_WIDTH 5
#define BUTTON_WIDTH 104
#define BUTTON_HEIGHT 24

int window_online_notices_layout(int x, int y, int width)
{
    static const color_t colors[] = { COLOR_FONT_LIGHT_GRAY, COLOR_FONT_GREEN, COLOR_FONT_RED };
    if (width > MAX_WIDTH) {
        width = MAX_WIDTH;
    }
    int top = y;
    // behind a dialog they would be seen twice, and could not be read
    int count = window_is_drawing_underlying() ? 0 : online_notices_count();
    int is_battle = online_session_is_open() && online_session_place() == ONLINE_PLACE_BATTLE;
    for (int i = 0; i < count; i++) {
        if (is_battle && !online_notices_is_news(i)) {
            continue;
        }
        const online_notice *notice = online_notices_get(i);
        int text_width = width - 2 * PADDING - STRIPE_WIDTH - (notice->on_click ? BUTTON_WIDTH + PADDING : 0);
        int largest;
        int num_lines = text_measure_multiline(notice->text, text_width, FONT_NORMAL_WHITE, &largest);
        int height = num_lines * 16 + 2 * PADDING - 2;
        if (notice->on_click && height < BUTTON_HEIGHT + PADDING) {
            height = BUTTON_HEIGHT + PADDING;
        }
        // twice, to be readable over a bright map
        ui_glass(x, y, width, height);
        ui_glass(x, y, width, height);
        ui_fill(x + 1, y + 1, STRIPE_WIDTH, height - 2, colors[notice->kind]);
        ui_text_lines(notice->text, x + PADDING + STRIPE_WIDTH, y + (height - num_lines * 16) / 2 + 1, text_width,
            FONT_NORMAL_WHITE, 0);
        if (notice->on_click && ui_button(ui_name("notice button", i), x + width - BUTTON_WIDTH - PADDING,
            y + (height - BUTTON_HEIGHT) / 2, BUTTON_WIDTH, BUTTON_HEIGHT, translation_for(notice->button),
            UI_FILLED)) {
            online_notices_press(i);
            break;
        }
        int state = ui_area(ui_name("notice", i), x, y, width, height);
        ui_tooltip(x, y, width - (notice->on_click ? BUTTON_WIDTH + PADDING : 0), height,
            translation_for(TR_ONLINE_NOTICE_DISMISS));
        if (!ui_is_drawing() && state) {
            ui_use_input();
            if (state & UI_CLICKED) {
                online_notices_dismiss(i);
                break;
            }
        }
        y += height + 4;
    }
    return y - top;
}

void window_online_notices_layout_last(int x, int y, int width)
{
    static const color_t colors[] = { COLOR_BLACK, 0xff1f5a0c, UI_COLOR_BAD };
    int count = window_is_drawing_underlying() ? 0 : online_notices_count();
    if (!count) {
        return;
    }
    const online_notice *last = online_notices_get(count - 1);
    if (ui_text_width(last->text, FONT_NORMAL_PLAIN) > width) {
        ui_text_lines(last->text, x, y, width, FONT_NORMAL_PLAIN, colors[last->kind]);
        return;
    }
    int first = count > 2 ? count - 2 : 0;
    if (ui_text_width(online_notices_get(first)->text, FONT_NORMAL_PLAIN) > width) {
        first = count - 1;
    }
    for (int i = first; i < count; i++) {
        const online_notice *notice = online_notices_get(i);
        ui_text_fit(notice->text, x, y + (i - first) * 16, width, FONT_NORMAL_PLAIN, colors[notice->kind]);
    }
}
