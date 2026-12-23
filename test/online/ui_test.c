/*
 * The parts of which every online window is made, without the game, its data or a screen: the keyboard, buttons that are off
 * and say why, clicks in lists that change, and orders that travel.
 *
 * cc -std=c11 -DONLINE_UI_SCRIPT -Isrc test/online/ui_test.c src/window/online/ui.c src/core/string.c src/core/calc.c \
 *     -o ui_test && ./ui_test
 */
#include "core/image.h"
#include "core/string.h"
#include "core/time.h"
#include "game/resource.h"
#include "graphics/button.h"
#include "graphics/graphics.h"
#include "graphics/image.h"
#include "graphics/panel.h"
#include "graphics/screen.h"
#include "graphics/text.h"
#include "graphics/window.h"
#include "input/keyboard.h"
#include "online/client/session.h"
#include "online/client/text.h"
#include "window/online/ui.h"

#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#define LETTER_WIDTH 8

static int num_checks;
static int num_failures;

#define CHECK(condition) check(condition, #condition, __LINE__)

static void check(int is_true, const char *text, int line)
{
    num_checks++;
    if (!is_true) {
        num_failures++;
        printf("line %d: FAILED: %s (the focus is on \"%s\", the hint is \"%s\")\n", line, text, ui_focus_name(),
            (const char *) ui_hint());
    }
}

/* ---- What the game does otherwise ---- */

static mouse m = { .x = 790, .y = 590 };
static hotkeys no_hotkeys;
static window_id window = WINDOW_ONLINE_MARKET;
static time_millis now = 1000;
static int awaited;
static input_box *typed_in;
static int (*read_key)(key_type key, key_modifier_type modifiers, int is_repeat);
static key_type defined_key;

const mouse *mouse_get(void) { return &m; }
window_id window_get_id(void) { return window; }
int window_is(window_id id) { return window == id; }
int window_is_drawing_underlying(void) { return 0; }
void window_draw_underlying_window(void) {}
time_millis time_get_millis(void) { return now; }
int screen_width(void) { return 800; }
int screen_height(void) { return 600; }
int online_session_is_awaited(int request) { return request == awaited; }
void hotkey_set_first_reader(int (*reader)(key_type, key_modifier_type, int)) { read_key = reader; }
int hotkey_is_defined(key_type key, key_modifier_type modifiers) { return key == defined_key; }
int keyboard_is_capturing(void) { return typed_in != 0; }

void input_box_start(input_box *box) { typed_in = box; }
void input_box_stop(input_box *box) { typed_in = 0; }
int input_box_is_accepted(void) { return 0; }
int input_box_handle_mouse(const mouse *mouse, const input_box *box) { return 0; }
void input_box_draw(const input_box *box) {}

void scrollbar_reset(scrollbar_type *bar, unsigned int position) { bar->scroll_position = position; }
void scrollbar_draw(scrollbar_type *bar) {}

void scrollbar_update_total_elements(scrollbar_type *bar, unsigned int total)
{
    bar->max_scroll_position = total > bar->elements_in_view ? total - bar->elements_in_view : 0;
    if (bar->scroll_position > bar->max_scroll_position) {
        bar->scroll_position = bar->max_scroll_position;
    }
}

void scrollbar_init(scrollbar_type *bar, unsigned int position, unsigned int total)
{
    bar->scroll_position = position;
    scrollbar_update_total_elements(bar, total);
}

int scrollbar_handle_mouse(scrollbar_type *bar, const mouse *mouse, int in_dialog)
{
    if (mouse->scrolled == SCROLL_DOWN && bar->scroll_position < bar->max_scroll_position) {
        bar->scroll_position++;
    }
    return 0;
}

const uint8_t *translation_for(translation_key key)
{
    return string_from_ascii(key == TR_ONLINE_WAITING_HELP ? "no answer yet" : "a text");
}

const uint8_t *online_text_number(int64_t number)
{
    static char text[30];
    snprintf(text, sizeof(text), "%lld", (long long) number);
    return string_from_ascii(text);
}

const uint8_t *online_text(translation_key key, const uint8_t *arg1, const uint8_t *arg2, const uint8_t *arg3)
{
    static char text[60];
    snprintf(text, sizeof(text), "%s %s", key == TR_ONLINE_AT_LEAST ? "at least" : "at most", (const char *) arg1);
    return string_from_ascii(text);
}

int text_get_width(const uint8_t *text, font_t font) { return LETTER_WIDTH * string_length(text); }
void text_ellipsize(uint8_t *text, font_t font, int width) { text[width / LETTER_WIDTH] = 0; }
int text_draw(const uint8_t *text, int x, int y, font_t font, color_t color) { return 0; }
void text_draw_centered(const uint8_t *text, int x, int y, int width, font_t font, color_t color) {}
void text_draw_number_centered(int value, int x, int y, int width, font_t font) {}
int text_measure_multiline(const uint8_t *text, int width, font_t font, int *widest) { *widest = width; return 1; }

int text_draw_multiline(const uint8_t *text, int x, int y, int width, int centered, font_t font, uint32_t color)
{
    return 0;
}

const font_definition *font_definition_for(font_t font)
{
    static font_definition definition;
    return &definition;
}

resource_data *resource_get_data(resource_type resource) { return 0; }
const image *image_get(int id) { return 0; }
void image_draw(int id, int x, int y, color_t color, float scale) {}
void button_border_draw(int x, int y, int width, int height, int has_focus) {}
void inner_panel_draw(int x, int y, int width_blocks, int height_blocks) {}
void outer_panel_draw(int x, int y, int width_blocks, int height_blocks) {}
void graphics_draw_line(int x1, int x2, int y1, int y2, color_t color) {}
void graphics_draw_rect(int x, int y, int width, int height, color_t color) {}
void graphics_fill_rect(int x, int y, int width, int height, color_t color) {}
void graphics_shade_rect(int x, int y, int width, int height, int darkness) {}
void graphics_tint_rect(int x, int y, int width, int height, color_t color, int alpha) {}

/* ---- The hands of the player ---- */

static void (*layout)(void);
static char pressed[30];     /**< the last button that did something */
static int num_pressed;

static void frame(void)
{
    now += 16;
    ui_forget_names();
    ui_handle_input(layout, &m, &no_hotkeys);
    ui_get_tooltip(0);
    ui_draw(layout);
    m.left.went_down = m.left.went_up = 0;
    m.scrolled = SCROLL_NONE;
}

static int key_with(key_type key, key_modifier_type modifiers, int is_repeat)
{
    int is_used = read_key(key, modifiers, is_repeat);
    frame();
    frame();
    return is_used;
}

static int key(key_type key)
{
    return key_with(key, KEY_MOD_NONE, 0);
}

static void move_to(const char *name)
{
    int x = 0, y = 0;
    CHECK(ui_find(name, &x, &y));
    m.x = x;
    m.y = y;
    frame();
}

static void mouse_down(void)
{
    m.left.went_down = m.left.is_down = 1;
    frame();
}

static void mouse_up(void)
{
    m.left.is_down = 0;
    m.left.went_up = 1;
    frame();
}

static void click(const char *name)
{
    move_to(name);
    mouse_down();
    mouse_up();
}

/** What was pressed since the last time, "" if nothing or more than one thing */
static const char *was_pressed(void)
{
    static char result[30];
    snprintf(result, sizeof(result), "%s", num_pressed == 1 ? pressed : "");
    num_pressed = 0;
    return result;
}

#define PRESSED(name) (strcmp(was_pressed(), name) == 0)
#define FOCUS(name) (strcmp(ui_focus_name(), name) == 0)
#define HINT(text) (strcmp((const char *) ui_hint(), text) == 0)

static void open_window(window_id id, void (*new_layout)(void))
{
    window = id;
    layout = new_layout;
    frame();
    frame();
}

static void press(const char *name)
{
    snprintf(pressed, sizeof(pressed), "%s", name);
    num_pressed++;
}

static void button(const char *name, int x, int y, int flags, const char *why_not)
{
    if (ui_button_unless(name, x, y, 100, 24, string_from_ascii("ok"), flags,
        why_not ? string_from_ascii(why_not) : 0)) {
        press(name);
    }
}

/* ---- A window with a bit of everything ---- */

static int is_poor;
static int number = 5;
static int64_t rows[20];
static int num_rows;
static ui_list list;
static uint8_t typed[20];
static input_box box = { .text = typed, .text_length = 20 };

static void lay_out_window(void)
{
    button("close", 600, 10, 0, 0);
    ui_group(10, 50, 340, 30);
    button("tab one", 10, 50, 0, 0);
    button("tab two", 120, 50, UI_SELECTED, 0);
    button("tab three", 230, 50, 0, 0);
    button("buy", 10, 100, 0, is_poor ? "no money" : 0);
    button("mystery", 120, 100, UI_DISABLED, 0);
    number = ui_spinner("number", 10, 140, 120, number, 1, 6, 1);
    int first = ui_list_begin(&list, 10, 200, 300, 100, 25, num_rows);
    for (int i = first; i < num_rows && i < first + 4; i++) {
        ui_row(rows[i]);
        if (ui_area(ui_name("row", i), 10, 200 + (i - first) * 25, 260, 25) & UI_CLICKED) {
            char name[30];
            snprintf(name, sizeof(name), "id %d", (int) rows[i]);
            press(name);
        }
    }
    ui_row(0);
    ui_text_field("field", &box, 10, 400, 10);
    ui_text_fit(string_from_ascii("a very long name"), 10, 450, 40, FONT_NORMAL_BLACK, 0);
    button("last", 600, 560, 0, 0);
}

static void set_rows(int count, int first_id)
{
    num_rows = count;
    for (int i = 0; i < count; i++) {
        rows[i] = first_id + i;
    }
}

static void lay_out_dialog(void)
{
    button("yes", 300, 300, 0, 0);
    button("no", 420, 300, 0, 0);
}

static void lay_out_city_sign(void)
{
    button("sign", 10, 560, 0, 0);
}

static ui_key map_key;

static void lay_out_map(void)
{
    ui_key pressed_key = ui_key_area("map", 0, 60, 800, 540, string_from_ascii("arrows"));
    map_key = pressed_key ? pressed_key : map_key;
    button("sign", 10, 560, 0, "off");
    button("market", 600, 10, 0, 0);
}

/* ---- What is expected ---- */

static void test_mouse(void)
{
    click("buy");
    CHECK(PRESSED("buy"));
    CHECK(FOCUS(""));
    // pressed on one button and released on another one: nobody wanted that
    move_to("buy");
    mouse_down();
    move_to("close");
    mouse_up();
    CHECK(PRESSED(""));
    // both in one frame, as from a script or a slow computer
    m.left.went_down = 1;
    mouse_up();
    CHECK(PRESSED("close"));
}

static void test_buttons_that_are_off(void)
{
    is_poor = 1;
    move_to("buy");
    CHECK(HINT("no money"));
    click("buy");
    CHECK(PRESSED(""));
    CHECK(ui_is_off("buy") == 1 && ui_is_off("close") == 0 && ui_is_off("nothing") == -1);
    CHECK(strcmp(ui_find_unexplained(), "mystery") == 0);
    is_poor = 0;
    frame();
    CHECK(ui_is_off("buy") == 0);
    CHECK(HINT(""));
    // the ends of a number say so
    click("number more");
    frame();
    CHECK(number == 6);
    CHECK(HINT("at most 6"));
    click("number more");
    CHECK(number == 6);
}

static void test_tab(void)
{
    set_rows(0, 0);
    click("close");
    CHECK(PRESSED("close"));
    m.x = 790;
    m.y = 590;
    frame();
    // without the Tab key nothing changes: the keys are for the game
    CHECK(!key(KEY_TYPE_SPACE) && !key(KEY_TYPE_ENTER) && !key(KEY_TYPE_DOWN) && !key(KEY_TYPE_ESCAPE));
    CHECK(PRESSED(""));
    // it goes on from what was clicked last
    static const char *order[] = { "tab two", "buy", "number less", "number more", "field", "last", "close" };
    for (int i = 0; i < 7; i++) {
        CHECK(key(KEY_TYPE_TAB));
        CHECK(FOCUS(order[i]));
    }
    CHECK(key_with(KEY_TYPE_TAB, KEY_MOD_SHIFT, 0));
    CHECK(FOCUS("last"));
    // the arrows go through the tabs, and beyond
    key(KEY_TYPE_TAB);
    key(KEY_TYPE_TAB);
    key(KEY_TYPE_LEFT);
    CHECK(FOCUS("tab one"));
    key(KEY_TYPE_LEFT);
    CHECK(FOCUS("tab one"));
    key(KEY_TYPE_RIGHT);
    key(KEY_TYPE_RIGHT);
    CHECK(FOCUS("tab three"));
    key(KEY_TYPE_LEFT);
    key(KEY_TYPE_LEFT);
    key(KEY_TYPE_DOWN);
    CHECK(FOCUS("buy"));
    CHECK(!key(KEY_TYPE_ESCAPE)); // closes the window, as always
    // the mouse takes over when it moves, not when the table shakes
    m.x -= 3;
    frame();
    CHECK(FOCUS("buy"));
    m.x -= 30;
    frame();
    CHECK(FOCUS(""));
}

static void test_pressing(void)
{
    CHECK(key(KEY_TYPE_TAB)); // it goes on from where it was
    key_with(KEY_TYPE_TAB, KEY_MOD_SHIFT, 0);
    CHECK(FOCUS("buy"));
    CHECK(key(KEY_TYPE_SPACE));
    CHECK(PRESSED("buy"));
    CHECK(key(KEY_TYPE_ENTER));
    CHECK(PRESSED("buy"));
    // a key that is held does not buy again and again
    CHECK(key_with(KEY_TYPE_SPACE, KEY_MOD_NONE, 1));
    CHECK(PRESSED(""));
    is_poor = 1;
    frame();
    frame();
    CHECK(HINT("no money"));
    key(KEY_TYPE_SPACE);
    CHECK(PRESSED(""));
    is_poor = 0;
}

static void test_waiting(void)
{
    awaited = 7;
    ui_button_waits("buy", 7);
    frame();
    CHECK(ui_is_off("buy") == 1);
    CHECK(HINT("no answer yet"));
    key(KEY_TYPE_SPACE);
    click("buy");
    CHECK(PRESSED(""));
    awaited = 0;
    frame();
    CHECK(ui_is_off("buy") == 0);
    click("buy");
    CHECK(PRESSED("buy"));
    ui_button_waits("buy", 0); // it could not even be sent
    frame();
    CHECK(ui_is_off("buy") == 0);
    // in a list, that of one row waits, and not whoever comes to its place
    awaited = 8;
    ui_row(500);
    ui_button_waits("buy", 8);
    ui_row(0);
    frame();
    CHECK(ui_is_off("buy") == 0);
    awaited = 0;
}

static void test_lists(void)
{
    set_rows(10, 100);
    frame();
    click("row 1");
    CHECK(PRESSED("id 101"));
    // another row comes to where the mouse waits: it takes a moment to see it
    set_rows(10, 99);
    frame();
    mouse_down();
    mouse_up();
    CHECK(PRESSED(""));
    now += 500;
    mouse_down();
    mouse_up();
    CHECK(PRESSED("id 100"));
    // between pressing and releasing
    mouse_down();
    set_rows(10, 200);
    mouse_up();
    CHECK(PRESSED(""));
    now += 500;
    // who turns the wheel knows that the rows move
    m.scrolled = SCROLL_DOWN;
    frame();
    mouse_down();
    mouse_up();
    CHECK(PRESSED("id 202"));

    // with the keyboard: one stop, the arrows inside, and the list moves with them
    key(KEY_TYPE_TAB);
    CHECK(FOCUS("field"));
    key_with(KEY_TYPE_TAB, KEY_MOD_SHIFT, 0);
    CHECK(FOCUS("row 1"));
    for (int i = 0; i < 5; i++) {
        key(KEY_TYPE_DOWN);
        frame();
    }
    CHECK(FOCUS("row 6"));
    CHECK(list.bar.scroll_position == 3);
    key(KEY_TYPE_SPACE);
    CHECK(PRESSED("id 206"));
    key(KEY_TYPE_END);
    CHECK(list.bar.scroll_position == 6);
    key(KEY_TYPE_HOME);
    CHECK(list.bar.scroll_position == 0);
    CHECK(FOCUS("row 0")); // what is nearest to where it was
    // the last one is not the end of the window
    key(KEY_TYPE_END);
    for (int i = 0; i < 5; i++) {
        key(KEY_TYPE_DOWN);
    }
    CHECK(FOCUS("field"));
    // the row disappears while it has the focus
    key(KEY_TYPE_TAB);
    key_with(KEY_TYPE_TAB, KEY_MOD_SHIFT, 0);
    key_with(KEY_TYPE_TAB, KEY_MOD_SHIFT, 0);
    set_rows(1, 300);
    frame();
    frame();
    CHECK(FOCUS("row 0"));
    set_rows(0, 0);
    frame();
    frame();
    CHECK(!FOCUS("") && !FOCUS("row 0"));

    // whoever has the focus may go to another place in the list: the focus goes with him
    set_rows(10, 100);
    scrollbar_reset(&list.bar, 0);
    frame();
    key(KEY_TYPE_HOME);
    key(KEY_TYPE_TAB);
    while (!FOCUS("row 0")) {
        key(KEY_TYPE_TAB);
    }
    key(KEY_TYPE_DOWN);
    CHECK(FOCUS("row 1"));
    set_rows(10, 99);
    frame();
    frame();
    CHECK(FOCUS("row 2"));
    key(KEY_TYPE_SPACE);
    CHECK(PRESSED("id 101"));
    // who is there instead of the one that is gone was not meant, not even in the same instant
    set_rows(10, 300);
    key(KEY_TYPE_SPACE);
    CHECK(PRESSED(""));
    CHECK(FOCUS("row 2"));
    key(KEY_TYPE_SPACE);
    CHECK(PRESSED(""));
    now += 500;
    key(KEY_TYPE_SPACE);
    CHECK(PRESSED("id 302"));
}

static void lay_out_text_list(void)
{
    button("close", 600, 10, 0, 0);
    ui_list_begin(&list, 10, 200, 300, 100, 25, num_rows);
}

static void test_list_that_is_only_read(void)
{
    set_rows(10, 1);
    scrollbar_reset(&list.bar, 0);
    open_window(WINDOW_ONLINE_REPORT, lay_out_text_list);
    CHECK(FOCUS("close"));
    key(KEY_TYPE_TAB);
    CHECK(!FOCUS("close"));
    key(KEY_TYPE_DOWN);
    key(KEY_TYPE_DOWN);
    CHECK(list.bar.scroll_position == 2);
    key(KEY_TYPE_PAGEDOWN);
    CHECK(list.bar.scroll_position == 5);
    set_rows(2, 1); // everything is seen
    frame();
    frame();
    key(KEY_TYPE_TAB);
    CHECK(FOCUS("close"));
    key(KEY_TYPE_TAB);
    CHECK(FOCUS("close"));
}

static void test_text_fields(void)
{
    open_window(WINDOW_ONLINE_MARKET, lay_out_window);
    m.y -= 100;
    frame();
    click("field");
    CHECK(typed_in == &box);
    // while somebody types only the Tab key goes away from there
    CHECK(!key(KEY_TYPE_SPACE) && !key(KEY_TYPE_LEFT) && !key(KEY_TYPE_ENTER));
    CHECK(PRESSED(""));
    CHECK(key(KEY_TYPE_TAB));
    CHECK(FOCUS("last") && !typed_in);
    CHECK(key_with(KEY_TYPE_TAB, KEY_MOD_SHIFT, 0));
    CHECK(FOCUS("field") && typed_in == &box);
    key(KEY_TYPE_TAB);
}

static void test_windows(void)
{
    // a window that comes back is as it was, and one that is opened begins at its first button
    CHECK(FOCUS("last"));
    open_window(WINDOW_ONLINE_FOUND_CITY, lay_out_dialog);
    CHECK(FOCUS("yes"));
    key(KEY_TYPE_RIGHT);
    CHECK(FOCUS("no"));
    open_window(WINDOW_ONLINE_MARKET, lay_out_window);
    CHECK(FOCUS("last"));
    open_window(WINDOW_ONLINE_FOUND_CITY, lay_out_dialog);
    CHECK(FOCUS("yes"));
    // another window is in front, one of the original game: the keys are for it
    window = WINDOW_POPUP_DIALOG;
    CHECK(!read_key(KEY_TYPE_TAB, KEY_MOD_NONE, 0) && !read_key(KEY_TYPE_ENTER, KEY_MOD_NONE, 0));
}

static void test_city(void)
{
    open_window(WINDOW_CITY, lay_out_city_sign);
    CHECK(key(KEY_TYPE_TAB));
    CHECK(FOCUS("sign"));
    CHECK(!key(KEY_TYPE_UP)); // moves the map
    CHECK(key(KEY_TYPE_SPACE));
    CHECK(PRESSED("sign"));
    // the mouse lies on it, but whoever uses the keyboard does not mean what is there
    m.x = 60;
    m.y = 570;
    frame();
    CHECK(ui_handle_input(lay_out_city_sign, &m, &no_hotkeys));
    key(KEY_TYPE_TAB);
    CHECK(!ui_handle_input(lay_out_city_sign, &m, &no_hotkeys));
    // the first Escape only gives the keys back to the city
    CHECK(key(KEY_TYPE_ESCAPE));
    CHECK(FOCUS(""));
    CHECK(!key(KEY_TYPE_ESCAPE) && !key(KEY_TYPE_SPACE));
    // the player chose this key for something
    defined_key = KEY_TYPE_TAB;
    CHECK(!key(KEY_TYPE_TAB));
    defined_key = KEY_TYPE_NONE;
    // a game without a server
    ui_forget_keys();
    CHECK(!read_key(KEY_TYPE_TAB, KEY_MOD_NONE, 0) && !read_key(KEY_TYPE_SPACE, KEY_MOD_NONE, 0));
}

static void test_cut_texts(void)
{
    open_window(WINDOW_ONLINE_MARKET, lay_out_window);
    m.x = 20;
    m.y = 455;
    frame();
    CHECK(HINT("a very long name"));
    m.x = 100;
    frame();
    CHECK(HINT(""));
}

static void test_map(void)
{
    open_window(WINDOW_ONLINE_EMPIRE, lay_out_map);
    // the mouse uses it as always: nothing explains the keys to it
    m.x = 400;
    m.y = 300;
    frame();
    CHECK(HINT(""));
    key(KEY_TYPE_TAB);
    // what lies over the map does not explain the map
    CHECK(FOCUS("map") && HINT("arrows"));
    map_key = UI_KEY_NONE;
    CHECK(key(KEY_TYPE_RIGHT) && map_key == UI_KEY_RIGHT && FOCUS("map"));
    CHECK(key(KEY_TYPE_PAGEDOWN) && map_key == UI_KEY_PAGE_DOWN && FOCUS("map"));
    CHECK(key(KEY_TYPE_HOME) && map_key == UI_KEY_HOME && FOCUS("map"));
    map_key = UI_KEY_NONE;
    key(KEY_TYPE_TAB);
    CHECK(FOCUS("sign") && HINT("off"));
    key(KEY_TYPE_TAB);
    CHECK(FOCUS("market") && HINT(""));
    key(KEY_TYPE_LEFT);
    CHECK(map_key == UI_KEY_NONE);
}

int main(void)
{
    open_window(WINDOW_ONLINE_MARKET, lay_out_window);
    test_mouse();
    test_buttons_that_are_off();
    test_tab();
    test_pressing();
    test_waiting();
    test_lists();
    test_list_that_is_only_read();
    test_text_fields();
    test_windows();
    test_city();
    test_cut_texts();
    test_map();
    printf("%d checks, %d failures\n", num_checks, num_failures);
    return num_failures != 0;
}
