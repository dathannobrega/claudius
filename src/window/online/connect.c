#include "connect.h"

#include "core/config.h"
#include "core/encoding.h"
#include "core/image_group.h"
#include "core/string.h"
#include "game/game.h"
#include "graphics/image.h"
#include "graphics/screen.h"
#include "graphics/window.h"
#include "input/input.h"
#include "online/client/net.h"
#include "online/client/preferences.h"
#include "online/client/session.h"
#include "online/client/text.h"
#include "online/client/update.h"
#include "online/client/updater.h"
#include "translation/language_choice.h"
#include "window/main_menu.h"
#include "window/online/ui.h"
#include "window/online/update.h"

#include <stdio.h>
#include <string.h>

#define WIDTH_BLOCKS 32
#define HEIGHT_BLOCKS 28
#define MARGIN 24
#define LANGUAGE_GAP 8
#define FINGERPRINT_GROUPS_PER_LINE 4
#define FINGERPRINT_BLOCKS 4
#define MAX_FINGERPRINT 200

static uint8_t address[ONLINE_ADDRESS_SIZE];
static uint8_t name[CN_NAME_SIZE];

static input_box address_box = {
    .font = FONT_NORMAL_WHITE, .text = address, .text_length = ONLINE_ADDRESS_SIZE,
    .allowed_chars = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-.:/=#[]_"
};
static input_box name_box = {
    .font = FONT_NORMAL_WHITE, .allow_punctuation = 1, .text = name, .text_length = 33
};

static struct {
    int x;
    int y;
    int width;
    int is_name_missing;
    int has_looked_for_update;
} data;

static void go_back(void)
{
    ui_release_keyboard();
    online_session_disconnect();
    window_main_menu_show(0);
}

static void connect(void)
{
    ui_release_keyboard();
    online_preferences *preferences = online_preferences_get();
    encoding_to_utf8(address, preferences->address, sizeof(preferences->address), 0);
    data.is_name_missing = !online_text_name_to_utf8(name, preferences->name);
    if (data.is_name_missing) {
        ui_focus_text_field(&name_box);
        return;
    }
    if (!preferences->address[0]) {
        snprintf(preferences->address, sizeof(preferences->address), "%s", ONLINE_DEFAULT_ADDRESS);
        encoding_from_utf8(preferences->address, address, ONLINE_ADDRESS_SIZE);
    }
    online_preferences_save();
    data.has_looked_for_update = 0;
    online_session_connect(preferences->address, preferences->name);
}

static int draw_paragraph(translation_key key, int y, font_t font)
{
    return y + ui_text_lines(translation_for(key), data.x + MARGIN, y, data.width - 2 * MARGIN, font, 0) + 6;
}

static void draw_two_buttons(const char *name1, translation_key text1, int *is_clicked1,
    const char *name2, translation_key text2, int *is_clicked2)
{
    int y = data.y + HEIGHT_BLOCKS * 16 - 48;
    int width = (data.width - 3 * MARGIN) / 2;
    *is_clicked1 = ui_button(name1, data.x + MARGIN, y, width, 28, translation_for(text1), 0);
    *is_clicked2 = ui_button(name2, data.x + 2 * MARGIN + width, y, width, 28, translation_for(text2), 0);
}

static void draw_fingerprint(int y)
{
    char lines[MAX_FINGERPRINT];
    const char *fingerprint = cn_server_fingerprint();
    ui_inner_panel(data.x + MARGIN, y, (data.width - 2 * MARGIN) / 16, FINGERPRINT_BLOCKS);
    // grouped so that two people can compare it by voice
    int length = 0;
    int groups = 0;
    int line_y = y + 14;
    int digits = 0;
    for (const char *c = fingerprint; ; c++) {
        if (!*c || groups == FINGERPRINT_GROUPS_PER_LINE) {
            lines[length] = 0;
            ui_text_centered(string_from_ascii(lines), data.x + MARGIN, line_y, data.width - 2 * MARGIN,
                FONT_NORMAL_WHITE, 0);
            line_y += 18;
            length = 0;
            groups = 0;
        }
        if (!*c) {
            break;
        }
        if (*c == ':' || *c == ' ' || *c == '-') {
            continue;
        }
        if (length < MAX_FINGERPRINT - 4) {
            lines[length++] = *c;
        }
        if (++digits % 4 == 0) {
            lines[length++] = ' ';
            lines[length++] = ' ';
            groups++;
        }
    }
}

static void layout_confirm(void)
{
    int y = data.y + 60;
    y = draw_paragraph(TR_ONLINE_FIRST_VISIT, y, FONT_NORMAL_BLACK);
    draw_fingerprint(y);
    draw_paragraph(TR_ONLINE_FIRST_VISIT_CHECK, y + FINGERPRINT_BLOCKS * 16 + 14, FONT_NORMAL_BLACK);
    int is_accepted;
    int is_refused;
    draw_two_buttons("accept", TR_ONLINE_TRUST_SERVER, &is_accepted, "refuse", TR_ONLINE_DO_NOT_CONNECT, &is_refused);
    if (is_accepted) {
        cn_confirm_server(1);
    } else if (is_refused) {
        cn_confirm_server(0);
        online_session_disconnect();
    }
}

static void layout_connecting(void)
{
    const uint8_t *text = online_text(cn_get_state() == CN_STATE_LOGGING_IN ? TR_ONLINE_LOGGING_IN :
        TR_ONLINE_CONNECTING, online_text_from_utf8(online_preferences_get()->address), 0, 0);
    ui_text_centered(text, data.x + MARGIN, data.y + 160, data.width - 2 * MARGIN, FONT_NORMAL_BLACK, 0);
    int width = 160;
    if (ui_button("cancel", data.x + (data.width - width) / 2, data.y + HEIGHT_BLOCKS * 16 - 48, width, 28,
        translation_for(TR_ONLINE_CANCEL), 0)) {
        online_session_disconnect();
    }
}

/** The server has another version. @return 0 if this game can not look for one, and only the usual text is left */
static int layout_update(int x, int y, int width)
{
    if (!cu_is_release()) {
        return 0;
    }
    if (!data.has_looked_for_update && !ui_is_drawing()) {
        data.has_looked_for_update = 1;
        updater_check_now();
    }
    cu_state state = cu_get_state();
    if (cu_newer_number()) {
        ui_text_lines(translation_for(TR_ONLINE_UPDATE_FOR_SERVER), x, y, width, FONT_NORMAL_WHITE, 0);
        if (ui_button("update", x, y + 44, 200, 28, translation_for(TR_ONLINE_UPDATE_NOW), UI_FILLED)) {
            ui_release_keyboard();
            window_online_update_show();
        }
        return 1;
    }
    if (state == CU_STATE_CHECKING || state == CU_STATE_LATEST) {
        ui_text_lines(translation_for(state == CU_STATE_CHECKING ? TR_ONLINE_UPDATE_CHECKING :
            TR_ONLINE_UPDATE_SERVER_OLD), x, y, width, FONT_NORMAL_WHITE, 0);
        return 1;
    }
    return 0;
}

static void layout_status(int y)
{
    int width = data.width - 2 * MARGIN;
    char utf8[CN_NAME_SIZE];
    data.is_name_missing = data.is_name_missing && !online_text_name_to_utf8(name, utf8);
    if (cn_get_state() != CN_STATE_FAILED && !data.is_name_missing) {
        y += ui_text_lines(translation_for(TR_ONLINE_KEY_EXPLANATION), data.x + MARGIN, y, width, FONT_NORMAL_BLACK, 0);
        if (language_choice_is_possible() && language_choice_get() != LANGUAGE_CHOICE_AUTOMATIC) {
            ui_text_lines(translation_for(TR_ONLINE_LANGUAGE_HELP), data.x + MARGIN, y + 12, width, FONT_NORMAL_BROWN, 0);
        }
        return;
    }
    int error = data.is_name_missing ? CN_ERROR_NAME_INVALID : cn_error();
    int is_dangerous = error == CN_ERROR_SERVER_CHANGED;
    int was_inside = error == CN_ERROR_REPLACED || error == CN_ERROR_KICKED || error == CN_ERROR_LOST;
    ui_inner_panel(data.x + MARGIN - 8, y - 4, (width + 16) / 16, is_dangerous ? 9 : 7);
    translation_key title = is_dangerous ? TR_ONLINE_DANGER :
        was_inside ? TR_ONLINE_DISCONNECTED : TR_ONLINE_NOT_POSSIBLE;
    ui_text(translation_for(title), data.x + MARGIN + 4, y + 6, FONT_NORMAL_PLAIN, UI_COLOR_ALERT);
    if (error == CN_ERROR_UPDATE_NEEDED && layout_update(data.x + MARGIN + 4, y + 26, width - 8)) {
        return;
    }
    ui_text_lines(online_text_error(error), data.x + MARGIN + 4, y + 26, width - 8, FONT_NORMAL_WHITE, 0);
}

/** Whoever does not understand the game yet has to find it: no list to open, and each language written in itself */
static int layout_languages(int y)
{
    if (!language_choice_is_possible()) {
        return y;
    }
    int width = (data.width - 2 * MARGIN - (LANGUAGE_CHOICE_MAX - 1) * LANGUAGE_GAP) / LANGUAGE_CHOICE_MAX;
    language_choice current = language_choice_get();
    ui_text(translation_for(TR_ONLINE_LANGUAGE), data.x + MARGIN, y, FONT_NORMAL_BLACK, 0);
    ui_group(data.x + MARGIN, y + 16, data.width - 2 * MARGIN, 26);
    for (int i = 0; i < LANGUAGE_CHOICE_MAX; i++) {
        if (ui_button(ui_name("language", i), data.x + MARGIN + i * (width + LANGUAGE_GAP), y + 16, width, 26,
            language_choice_name(i), i == current ? UI_SELECTED : 0) && i != current) {
            game_choose_text_language(i);
            config_save();
            window_invalidate();
        }
    }
    ui_tooltip(data.x + MARGIN, y, data.width - 2 * MARGIN, 42, translation_for(TR_ONLINE_LANGUAGE_HELP));
    return y + 60;
}

static void layout_form(void)
{
    int blocks = (data.width - 2 * MARGIN) / 16;
    int y = data.y + 60;
    ui_text(translation_for(TR_ONLINE_SERVER_ADDRESS), data.x + MARGIN, y, FONT_NORMAL_BLACK, 0);
    int is_accepted = ui_text_field("address", &address_box, data.x + MARGIN, y + 16, blocks);
    ui_text(translation_for(TR_ONLINE_GOVERNOR_NAME), data.x + MARGIN, y + 60, FONT_NORMAL_BLACK, 0);
    is_accepted |= ui_text_field("name", &name_box, data.x + MARGIN, y + 76, blocks);
    layout_status(layout_languages(y + 122));
    int is_connecting;
    int is_leaving;
    draw_two_buttons("connect", TR_ONLINE_CONNECT, &is_connecting, "back", TR_ONLINE_MAIN_MENU, &is_leaving);
    if (is_connecting || is_accepted) {
        connect();
    } else if (is_leaving) {
        go_back();
    }
}

static void layout(void)
{
    data.width = WIDTH_BLOCKS * 16;
    data.x = (screen_width() - data.width) / 2;
    data.y = (screen_height() - HEIGHT_BLOCKS * 16) / 2;
    ui_panel(data.x, data.y, WIDTH_BLOCKS, HEIGHT_BLOCKS);
    ui_text_centered(translation_for(TR_ONLINE_EMPIRE), data.x, data.y + 18, data.width, FONT_LARGE_BLACK, 0);
    switch (cn_get_state()) {
        case CN_STATE_CONFIRM_SERVER:
            layout_confirm();
            break;
        case CN_STATE_CONNECTING:
        case CN_STATE_LOGGING_IN:
        case CN_STATE_ONLINE:
            layout_connecting();
            break;
        default:
            layout_form();
            break;
    }
}

static void draw_background(void)
{
    image_draw_fullscreen_background(image_group(GROUP_INTERMEZZO_BACKGROUND));
    ui_draw(layout);
}

static void draw_foreground(void)
{
    window_request_refresh();
}

static void handle_input(const mouse *m, const hotkeys *h)
{
    ui_handle_input(layout, m, h);
    if (window_is(WINDOW_ONLINE_CONNECT) && input_go_back_requested(m, h)) {
        if (online_session_is_active()) {
            online_session_disconnect();
        } else {
            go_back();
        }
    }
}

void window_online_connect_show(void)
{
    const online_preferences *preferences = online_preferences_get();
    encoding_from_utf8(preferences->address, address, ONLINE_ADDRESS_SIZE);
    encoding_from_utf8(preferences->name, name, name_box.text_length);
    data.is_name_missing = 0;
    window_type window = {
        WINDOW_ONLINE_CONNECT,
        draw_background,
        draw_foreground,
        handle_input,
        ui_get_tooltip
    };
    window_show(&window);
    if (!*name) {
        ui_focus_text_field(&name_box);
    }
}
