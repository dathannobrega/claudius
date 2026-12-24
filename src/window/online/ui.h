#ifndef WINDOW_ONLINE_UI_H
#define WINDOW_ONLINE_UI_H

#include "graphics/font.h"
#include "graphics/color.h"
#include "graphics/scrollbar.h"
#include "graphics/tooltip.h"
#include "input/hotkey.h"
#include "input/mouse.h"
#include "widget/input_box.h"

#include <stdint.h>

/**
 * @file
 * A small toolkit for the screens of the online game.
 *
 * A screen is one function that describes all that is in it, from back to front. The same function runs to draw the
 * screen and to handle the input, so what is seen and what can be clicked are never in different places. The functions
 * that draw do nothing while the input is handled, and those that can be clicked answer 0 while drawing.
 *
 * Coordinates are those of the whole window of the game: nothing here uses the dialog of 640x480.
 *
 * Everything that can be clicked can also be reached with the keyboard, in the order in which it is laid out: Tab and
 * Shift+Tab, the arrows to what is beside it, Enter or Space to press it. That needs nothing from a screen but names that
 * are not repeated in it.
 */

/** With FONT_NORMAL_PLAIN over dark panels, where the red and the green fonts can not be read */
#define UI_COLOR_DIM 0xffece0bc
#define UI_COLOR_ALERT 0xffffa080
#define UI_COLOR_NEIGHBOUR 0xffb8f0a0
/** With the same font on parchment, where COLOR_FONT_RED has a contrast of 3:1 */
#define UI_COLOR_BAD 0xffa01000

typedef enum {
    UI_NORMAL = 0,
    UI_DISABLED = 1,
    UI_SELECTED = 2,
    UI_IMPORTANT = 4,    /**< Attack, retreat: what deserves a second look */
    UI_FILLED = 8,       /**< With its own background, for the buttons that are not over a stone panel */
    UI_NEWS = 16         /**< Something waits for the player there. Red is for what is lost or dangerous */
} ui_flags;

/** What a visible part of the screen that reacts to the mouse is doing. Bits */
enum {
    UI_CLICKED = 1,
    UI_HOVERED = 2,
    UI_RIGHT_CLICKED = 4
};

typedef enum {
    UI_KEY_NONE = 0,
    UI_KEY_TAB,
    UI_KEY_BACK_TAB,
    UI_KEY_PRESS,
    UI_KEY_UP,
    UI_KEY_DOWN,
    UI_KEY_LEFT,
    UI_KEY_RIGHT,
    UI_KEY_PAGE_UP,
    UI_KEY_PAGE_DOWN,
    UI_KEY_HOME,
    UI_KEY_END
} ui_key;

void ui_draw(void (*layout)(void));
/** For a dialog: first whatever is behind it */
void ui_draw_over(void (*layout)(void));
/** @return 1 if a button was clicked or if the mouse is over a panel: what is behind must ignore it */
int ui_handle_input(void (*layout)(void), const mouse *m, const hotkeys *h);
int ui_is_drawing(void);
/** While the input is handled: a click was already used by something */
int ui_input_was_used(void);
void ui_use_input(void);
const mouse *ui_mouse(void);
/** @return 1 if the focus is seen: the mouse was not used since the last key */
int ui_is_keyboard_used(void);
/** The screen that was handled last is not there any more, and there may be no other */
void ui_forget_keys(void);

/** Name of one of several equal things: ui_name("order", 3). Valid until some calls later */
const char *ui_name(const char *name, int number);

/* ---- What can be clicked. The names are for the scripts that test the screens ---- */

int ui_button(const char *name, int x, int y, int width, int height, const uint8_t *text, int flags);
/** @param why_not If the button is off, a sentence for the player: what is missing. Otherwise 0 */
int ui_button_unless(const char *name, int x, int y, int width, int height, const uint8_t *text, int flags,
    const uint8_t *why_not);
/** The button with this name has sent a request: until the server answers it says so, and can not be pressed again */
void ui_button_waits(const char *name, int request);
/** Nothing is drawn. @return UI_CLICKED, UI_HOVERED... Hovered also while drawing */
int ui_area(const char *name, int x, int y, int width, int height);
/** What was laid out last is what is chosen now: the Tab key goes there first */
void ui_mark_selected(void);
/** What is laid out in it from now on is one stop of the Tab key, and the arrows go through it. A list is always one */
void ui_group(int x, int y, int width, int height);
/**
 * Whose row is laid out from now on, 0 = nobody's. If a list changes, and another row comes to where the mouse is, a click
 * that was meant for the one before does nothing
 */
void ui_row(int64_t id);
/**
 * Something large that is used with the arrows, such as a map
 * @param help What the keys do in it, seen while it has the focus
 * @return the key that was pressed in it
 */
ui_key ui_key_area(const char *name, int x, int y, int width, int height, const uint8_t *help);
int ui_checkbox(const char *name, int x, int y, int width, const uint8_t *text, int is_checked);
/** - value +. @return the new value */
int ui_spinner(const char *name, int x, int y, int width, int value, int min, int max, int step);
/** The same with two more buttons for large steps */
int ui_large_spinner(const char *name, int x, int y, int width, int value, int min, int max, int step, int large_step);

/** @return 1 if Enter was pressed in it */
int ui_text_field(const char *name, input_box *box, int x, int y, int width_blocks);
void ui_focus_text_field(input_box *box);
/** Call it when the screen closes */
void ui_release_keyboard(void);
int ui_has_keyboard(void);

typedef struct {
    scrollbar_type bar;
    int is_ready;
} ui_list;

/** A list with its own scroll bar at the right of the given width. @return the first visible row */
int ui_list_begin(ui_list *list, int x, int y, int width, int height, int row_height, int num_rows);
int ui_list_visible_rows(int height, int row_height);
void ui_list_go_to_end(ui_list *list);

/** Appears if the mouse or the focus is over the area. Texts that were cut to fit are added to it by themselves */
void ui_tooltip(int x, int y, int width, int height, const uint8_t *text);
void ui_get_tooltip(tooltip_context *c);

/* ---- What is only seen ---- */

/** A panel in the middle of the window, with a title. Fills the position of its corner */
void ui_dialog(int width_blocks, int height_blocks, const uint8_t *title, int *x, int *y);
/** Call ui_block_mouse() after what is in the panel if the mouse must not reach what is behind */
void ui_panel(int x, int y, int width_blocks, int height_blocks);
void ui_inner_panel(int x, int y, int width_blocks, int height_blocks);
/** Dark and translucent, over a map */
void ui_glass(int x, int y, int width, int height);
void ui_block_mouse(int x, int y, int width, int height);
void ui_text(const uint8_t *text, int x, int y, font_t font, color_t color);
/** @return the width of the text */
int ui_text_width(const uint8_t *text, font_t font);
void ui_text_fit(const uint8_t *text, int x, int y, int width, font_t font, color_t color);
void ui_text_centered(const uint8_t *text, int x, int y, int width, font_t font, color_t color);
void ui_text_right(const uint8_t *text, int x, int y, int width, font_t font, color_t color);
/** What ui_text_lines() will take. Nothing is drawn */
int ui_text_height(const uint8_t *text, int width, font_t font);
/** @return the height of the text, also while the input is handled */
int ui_text_lines(const uint8_t *text, int x, int y, int width, font_t font, color_t color);
void ui_image(int image_id, int x, int y);
/** Centered in a square */
void ui_image_in(int image_id, int x, int y, int width, int height);
void ui_resource_icon(int resource, int x, int y);
void ui_bar(int x, int y, int width, int height, int percent, color_t color);
void ui_line(int x, int y, int width);
void ui_fill(int x, int y, int width, int height, color_t color);
void ui_frame(int x, int y, int width, int height, color_t color);

#ifdef ONLINE_UI_SCRIPT
/** @return 1 and the middle of what has this name in the screen that was drawn last */
int ui_find(const char *name, int *x, int *y);
/** @return 1 if the button can not be pressed, -1 if there is none */
int ui_is_off(const char *name);
/** @return the name of a button that is off and does not say why, 0 if there is none */
const char *ui_find_unexplained(void);
/** @return what the keyboard would press */
const char *ui_focus_name(void);
/** @return the tooltip, or what is written beside the focus */
const uint8_t *ui_hint(void);
void ui_list_names(void (*callback)(const char *name));
/** Before a new frame is drawn */
void ui_forget_names(void);
/** The callback gets every text that is drawn cut, and the pixels that it lacks */
void ui_watch_cut_texts(void (*callback)(const uint8_t *text, int missing_width));
#endif

#endif // WINDOW_ONLINE_UI_H
