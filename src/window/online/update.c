#include "update.h"

#include "core/string.h"
#include "graphics/screen.h"
#include "graphics/window.h"
#include "input/input.h"
#include "online/client/preferences.h"
#include "online/client/text.h"
#include "online/client/update.h"
#include "online/client/updater.h"
#include "window/online/ui.h"

#include <stdio.h>

#define WIDTH_BLOCKS 32
#define HEIGHT_BLOCKS 17
#define MARGIN 24
#define TEXT_WIDTH (WIDTH_BLOCKS * 16 - 2 * MARGIN)
#define BUTTON_HEIGHT 28
#define BUTTON_GAP 12
#define SIGN_WIDTH 350
#define SIGN_HEIGHT 40
/** Of the version at the corner of the main menu */
#define SIGN_BOTTOM 62
#define COLOR_PROGRESS 0xffe0c040
#define MEGABYTE 1000000

/** Time to read that it ends */
#define FRAMES_BEFORE_RESTART 60

static struct {
    int was_offered;
    int frames_ready;
} data;

/** A name more than a quantity: without separators */
static const uint8_t *version(int number, char *text, size_t size)
{
    snprintf(text, size, "%d", number);
    return string_from_ascii(text);
}

static const uint8_t *megabytes(int64_t bytes)
{
    return online_text_number((bytes + MEGABYTE - 1) / MEGABYTE);
}

/** The first one is what most players want, at the right */
static int layout_button(const char *name, translation_key text, int position, int y, int x)
{
    int width = (TEXT_WIDTH - 2 * BUTTON_GAP) / 3;
    return ui_button(name, x + TEXT_WIDTH - width - position * (width + BUTTON_GAP), y, width, BUTTON_HEIGHT,
        translation_for(text), 0);
}

static void close(void)
{
    if (window_is(WINDOW_ONLINE_UPDATE)) {
        window_go_back();
    }
}

static void layout_offer(int x, int y, int bottom)
{
    char newer[16];
    char current[16];
    y += ui_text_lines(online_text(TR_ONLINE_UPDATE_OFFER, version(cu_newer_number(), newer, sizeof(newer)),
        version(cu_number(), current, sizeof(current)), megabytes(cu_size())), x, y, TEXT_WIDTH, FONT_NORMAL_BLACK, 0) + 10;
    ui_text_lines(translation_for(TR_ONLINE_UPDATE_HOW), x, y, TEXT_WIDTH, FONT_NORMAL_BLACK, 0);
    if (layout_button("update", TR_ONLINE_UPDATE_NOW, 0, bottom, x)) {
        cu_install();
    }
    if (layout_button("later", TR_ONLINE_UPDATE_LATER, 1, bottom, x)) {
        close();
    }
}

static void layout_progress(int x, int y, int bottom)
{
    int64_t size = cu_size();
    int64_t received = cu_received();
    ui_text(translation_for(TR_ONLINE_UPDATE_DOWNLOADING), x, y, FONT_NORMAL_BLACK, 0);
    ui_bar(x, y + 26, TEXT_WIDTH, 16, size > 0 ? (int) (received * 100 / size) : 0, COLOR_PROGRESS);
    ui_text(online_text(TR_ONLINE_UPDATE_PROGRESS, megabytes(received), megabytes(size), 0), x, y + 52,
        FONT_NORMAL_BLACK, 0);
    if (layout_button("cancel", TR_ONLINE_CANCEL, 0, bottom, x)) {
        cu_cancel();
    }
}

static void layout_failure(int x, int y, int bottom)
{
    ui_text(translation_for(TR_ONLINE_UPDATE_FAILED), x, y, FONT_NORMAL_PLAIN, UI_COLOR_BAD);
    ui_text_lines(translation_for(TR_ONLINE_UPDATE_ERROR_NETWORK + cu_get_error() - CU_ERROR_NETWORK), x, y + 24,
        TEXT_WIDTH, FONT_NORMAL_BLACK, 0);
    if (layout_button("retry", TR_ONLINE_UPDATE_RETRY, 0, bottom, x)) {
        if (cu_newer_number()) {
            cu_install();
        } else {
            cu_check();
        }
    }
    if (layout_button("page", TR_ONLINE_UPDATE_PAGE, 1, bottom, x)) {
        updater_open_page();
    }
    ui_tooltip(x, bottom, TEXT_WIDTH, BUTTON_HEIGHT, translation_for(TR_ONLINE_UPDATE_PAGE_HELP));
    if (layout_button("close", TR_ONLINE_CLOSE, 2, bottom, x)) {
        close();
    }
}

static void layout(void)
{
    int x, y;
    ui_dialog(WIDTH_BLOCKS, HEIGHT_BLOCKS, translation_for(TR_ONLINE_UPDATE_TITLE), &x, &y);
    int bottom = y + HEIGHT_BLOCKS * 16 - 44;
    x += MARGIN;
    y += 58;
    cu_state state = cu_get_state();
    switch (state) {
        case CU_STATE_AVAILABLE:
            layout_offer(x, y, bottom);
            break;
        case CU_STATE_DOWNLOADING:
            layout_progress(x, y, bottom);
            break;
        case CU_STATE_INSTALLING:
        case CU_STATE_READY:
            ui_text_lines(translation_for(state == CU_STATE_READY ? TR_ONLINE_UPDATE_READY :
                TR_ONLINE_UPDATE_INSTALLING), x, y, TEXT_WIDTH, FONT_NORMAL_BLACK, 0);
            break;
        case CU_STATE_FAILED:
            layout_failure(x, y, bottom);
            break;
        default:
            ui_text(translation_for(state == CU_STATE_CHECKING ? TR_ONLINE_UPDATE_CHECKING : TR_ONLINE_UPDATE_LATEST),
                x, y, FONT_NORMAL_BLACK, 0);
            if (layout_button("close", TR_ONLINE_CLOSE, 0, bottom, x)) {
                close();
            }
            break;
    }
    if (state == CU_STATE_INSTALLING || state == CU_STATE_READY) {
        return;
    }
    online_preferences *preferences = online_preferences_get();
    if (ui_checkbox("look for updates", x, bottom - 36, TEXT_WIDTH, translation_for(TR_ONLINE_UPDATE_AT_START),
        preferences->look_for_updates)) {
        preferences->look_for_updates = !preferences->look_for_updates;
        online_preferences_save();
    }
}

static void draw_background(void)
{
    ui_draw_over(layout);
}

static void draw_foreground(void)
{
    window_request_refresh();
    if (cu_get_state() == CU_STATE_READY && ++data.frames_ready == FRAMES_BEFORE_RESTART) {
        updater_restart();
    }
}

static void handle_input(const mouse *m, const hotkeys *h)
{
    ui_handle_input(layout, m, h);
    cu_state state = cu_get_state();
    if (state == CU_STATE_INSTALLING || state == CU_STATE_READY || !window_is(WINDOW_ONLINE_UPDATE)) {
        return;
    }
    if (input_go_back_requested(m, h)) {
        if (state == CU_STATE_DOWNLOADING) {
            cu_cancel();
        } else {
            close();
        }
    }
}

void window_online_update_show(void)
{
    data.was_offered = 1;
    data.frames_ready = 0;
    window_type window = {
        WINDOW_ONLINE_UPDATE,
        draw_background,
        draw_foreground,
        handle_input,
        ui_get_tooltip
    };
    window_show(&window);
}

/* ---- In the main menu ---- */

static void layout_sign(void)
{
    if (!cu_newer_number()) {
        return;
    }
    int x = 20;
    int y = screen_height() - SIGN_BOTTOM - SIGN_HEIGHT;
    ui_glass(x, y, SIGN_WIDTH, SIGN_HEIGHT);
    ui_text_fit(translation_for(TR_ONLINE_UPDATE_SIGN), x + 12, y + 14, SIGN_WIDTH - 144, FONT_NORMAL_WHITE, 0);
    if (ui_button("new version", x + SIGN_WIDTH - 124, y + 7, 116, 26, translation_for(TR_ONLINE_UPDATE_BUTTON),
        UI_FILLED)) {
        window_online_update_show();
    }
}

int window_online_update_handle_menu(const mouse *m, const hotkeys *h)
{
    updater_check_at_start();
    if (cu_get_state() == CU_STATE_AVAILABLE && !data.was_offered) {
        window_online_update_show();
        return 1;
    }
    return ui_handle_input(layout_sign, m, h);
}

void window_online_update_draw_menu(void)
{
    ui_draw(layout_sign);
}
