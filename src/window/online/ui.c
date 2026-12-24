#include "ui.h"

#include "core/image.h"
#include "core/string.h"
#include "game/resource.h"
#include "graphics/button.h"
#include "core/time.h"
#include "graphics/graphics.h"
#include "graphics/image.h"
#include "graphics/panel.h"
#include "graphics/renderer.h"
#include "graphics/screen.h"
#include "graphics/text.h"
#include "graphics/window.h"
#include "input/hotkey.h"
#include "input/input.h"
#include "input/keyboard.h"
#include "online/client/session.h"
#include "online/client/text.h"

#include <limits.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#define MAX_NAMES 32
#define NAME_SIZE 48
#define TOOLTIP_SIZE 500
#define TEXT_SIZE 700
#define LINE_HEIGHT_EXTRA 5
#define SPINNER_BUTTON_WIDTH 24
#define CHECKBOX_SIZE 20
#define SCROLLBAR_WIDTH 26

#define MAX_STOPS 500
#define MAX_GROUPS 16
#define MAX_KEYS 16
#define MAX_OPEN 12
#define MAX_PRESSED 4
#define MAX_WAITING 8
#define MOUSE_TOLERANCE 8
#define COLOR_NEWS 0xffe8b020
#define MILLIS_TO_SEE_A_CHANGE 400

typedef struct {
    int x;
    int y;
    int width;
    int height;
} area;

/** What the keyboard can reach: a button, a row, a text field */
typedef struct {
    char name[NAME_SIZE];
    area where;
    int group;               /**< 0 = none */
    int is_selected;
    int is_skipped;          /**< It can not be used, and has nothing to say */
    int is_list;             /**< Only reached if nothing in the list can be */
    int wants_keys;          /**< The arrows are for it, see ui_key_area() */
    int64_t row;
    input_box *box;
} stop;

typedef struct {
    area where;
    scrollbar_type *bar;     /**< 0 if everything is seen */
} group;

typedef struct {
    char name[NAME_SIZE];
    int64_t row;
} thing;

static struct {
    int is_drawing;
    int is_used;
    const mouse *m;
    char names[MAX_NAMES][NAME_SIZE];
    int next_name;
    uint8_t tooltip[TOOLTIP_SIZE];
    uint8_t cut_text[TEXT_SIZE];
    uint8_t shown_tooltip[TOOLTIP_SIZE + TEXT_SIZE];
    input_box *focus;

    /* The keyboard */
    window_id window;        /**< Whose keys are read, 0 = none */
    time_millis frame;       /**< A window may have several layouts, all of them in the same frame */
    int is_keyboard_used;    /**< It was the last one to be used, and not the mouse: the focus is seen */
    ui_key keys[MAX_KEYS];
    int num_keys;
    ui_key key;              /**< Of this frame, 0 = none or it was used */
    int is_second_try;       /**< After moving a list */
    stop stops[MAX_STOPS];
    int num_stops;
    group groups[MAX_GROUPS];
    int num_groups;
    char focus_name[NAME_SIZE];
    area focus_area;
    int64_t focus_row;       /**< 0 if it is not known: the one that is there now */
    time_millis focus_changed_at; /**< What it was on is gone, and another row is at its place */
    int is_focus_on_keys;    /**< On something large that is used with the arrows */
    int mouse_x;
    int mouse_y;

    /* The mouse */
    int64_t row;
    thing pressed[MAX_PRESSED];
    int num_pressed;
    int64_t row_under_mouse;
    int64_t row_before;      /**< In the last frame, 0 if the mouse moved or there was none */
    time_millis changed_at;  /**< Another row came below the mouse */
} data;

/** Those that are open, one over the other, with where the focus was */
static struct {
    window_id window;
    char focus_name[NAME_SIZE];
    area focus_area;
    int64_t focus_row;
} opened[MAX_OPEN];
static int num_opened;

static struct {
    thing button;
    int request;
} waiting[MAX_WAITING];
static int next_waiting;

#ifdef ONLINE_UI_SCRIPT
#define MAX_FOUND 600

static struct {
    char name[NAME_SIZE];
    int x;
    int y;
    int is_off;
    int is_explained;
} found[MAX_FOUND];
static int num_found;

static void remember_name(const char *name, int x, int y, int width, int height)
{
    if (!data.is_drawing || !name || num_found >= MAX_FOUND) {
        return;
    }
    snprintf(found[num_found].name, NAME_SIZE, "%s", name);
    found[num_found].x = x + width / 2;
    found[num_found].y = y + height / 2;
    found[num_found].is_off = 0;
    num_found++;
}

static void remember_state(int is_off, int is_explained)
{
    if (data.is_drawing && num_found) {
        found[num_found - 1].is_off = is_off;
        found[num_found - 1].is_explained = is_explained;
    }
}

int ui_find(const char *name, int *x, int *y)
{
    // the last one is in front
    for (int i = num_found - 1; i >= 0; i--) {
        if (strcmp(found[i].name, name) == 0) {
            *x = found[i].x;
            *y = found[i].y;
            return 1;
        }
    }
    return 0;
}

int ui_is_off(const char *name)
{
    for (int i = num_found - 1; i >= 0; i--) {
        if (strcmp(found[i].name, name) == 0) {
            return found[i].is_off;
        }
    }
    return -1;
}

const char *ui_find_unexplained(void)
{
    for (int i = 0; i < num_found; i++) {
        if (found[i].is_off && !found[i].is_explained) {
            return found[i].name;
        }
    }
    return 0;
}

const char *ui_focus_name(void)
{
    return data.is_keyboard_used ? data.focus_name : "";
}

const uint8_t *ui_hint(void)
{
    return data.shown_tooltip;
}

void ui_list_names(void (*callback)(const char *name))
{
    for (int i = 0; i < num_found; i++) {
        callback(found[i].name);
    }
}

void ui_forget_names(void)
{
    num_found = 0;
}

static void (*on_cut_text)(const uint8_t *text, int missing_width);

void ui_watch_cut_texts(void (*callback)(const uint8_t *text, int missing_width))
{
    on_cut_text = callback;
}
#else
static void remember_name(const char *name, int x, int y, int width, int height)
{}

static void remember_state(int is_off, int is_explained)
{}
#endif

/* ---- The keyboard: Tab goes from one thing to the next, the arrows to what is beside it, Enter and Space press it ---- */

static int is_in_area(int x, int y, const area *where)
{
    return x >= where->x && x < where->x + where->width && y >= where->y && y < where->y + where->height;
}

static int has_center_in(const area *one, const area *other)
{
    return is_in_area(one->x + one->width / 2, one->y + one->height / 2, other);
}

static int is_over_city(void)
{
    return window_is(WINDOW_CITY) || window_is(WINDOW_CITY_MILITARY) || window_is(WINDOW_ONLINE_BATTLE) ||
        window_is(WINDOW_ONLINE_DEFENCE);
}

static int find_stop(const char *name)
{
    for (int i = 0; i < data.num_stops; i++) {
        if (strcmp(data.stops[i].name, name) == 0) {
            return i;
        }
    }
    return -1;
}

static int is_focus_in_group(void)
{
    int current = find_stop(data.focus_name);
    return current >= 0 && data.stops[current].group;
}

static int read_key(key_type key, key_modifier_type modifiers, int is_repeat)
{
    if (!data.window || window_get_id() != data.window) {
        return 0;
    }
    ui_key pressed = UI_KEY_NONE;
    if (key == KEY_TYPE_TAB && (modifiers == KEY_MOD_NONE || modifiers == KEY_MOD_SHIFT)) {
        if (!data.num_stops || (is_over_city() && hotkey_is_defined(key, modifiers))) {
            return 0;
        }
        pressed = modifiers ? UI_KEY_BACK_TAB : UI_KEY_TAB;
    } else if (!data.is_keyboard_used || modifiers != KEY_MOD_NONE || keyboard_is_capturing()) {
        return 0;
    } else if (is_over_city() && key != KEY_TYPE_ENTER && key != KEY_TYPE_SPACE && key != KEY_TYPE_ESCAPE &&
        !is_focus_in_group()) {
        return 0; // the arrows move the map
    } else {
        switch (key) {
            case KEY_TYPE_ENTER:
            case KEY_TYPE_SPACE:
                if (is_repeat) {
                    return 1; // nobody wants to buy again and again
                }
                pressed = UI_KEY_PRESS;
                break;
            case KEY_TYPE_UP:
                pressed = UI_KEY_UP;
                break;
            case KEY_TYPE_DOWN:
                pressed = UI_KEY_DOWN;
                break;
            case KEY_TYPE_LEFT:
                pressed = UI_KEY_LEFT;
                break;
            case KEY_TYPE_RIGHT:
                pressed = UI_KEY_RIGHT;
                break;
            case KEY_TYPE_PAGEUP:
                pressed = UI_KEY_PAGE_UP;
                break;
            case KEY_TYPE_PAGEDOWN:
                pressed = UI_KEY_PAGE_DOWN;
                break;
            case KEY_TYPE_HOME:
                pressed = UI_KEY_HOME;
                break;
            case KEY_TYPE_END:
                pressed = UI_KEY_END;
                break;
            case KEY_TYPE_ESCAPE:
                if (is_over_city()) {
                    data.is_keyboard_used = 0; // back to the city, where these keys do other things
                    return 1;
                }
                return 0;
            default:
                return 0;
        }
    }
    if (data.num_keys < MAX_KEYS) {
        data.keys[data.num_keys++] = pressed;
    }
    return 1;
}

static void next_key(void)
{
    data.key = UI_KEY_NONE;
    if (data.num_keys) {
        data.key = data.keys[0];
        data.num_keys--;
        memmove(data.keys, data.keys + 1, data.num_keys * sizeof(data.keys[0]));
    }
}

/** A window that is opened begins at its first button, and one that comes back is as it was */
static void enter_window(window_id window)
{
    if (num_opened) {
        snprintf(opened[num_opened - 1].focus_name, NAME_SIZE, "%s", data.focus_name);
        opened[num_opened - 1].focus_area = data.focus_area;
        opened[num_opened - 1].focus_row = data.focus_row;
    }
    data.num_pressed = 0;
    data.row_under_mouse = 0;
    data.focus_name[0] = 0;
    memset(&data.focus_area, 0, sizeof(data.focus_area));
    data.focus_row = 0;
    data.focus_changed_at = 0;
    for (int i = 0; i < num_opened; i++) {
        if (opened[i].window == window) {
            num_opened = i + 1;
            snprintf(data.focus_name, NAME_SIZE, "%s", opened[i].focus_name);
            data.focus_area = opened[i].focus_area;
            data.focus_row = opened[i].focus_row;
            return;
        }
    }
    if (num_opened == MAX_OPEN) {
        num_opened--;
        memmove(opened, opened + 1, num_opened * sizeof(opened[0]));
    }
    opened[num_opened].focus_row = 0;
    opened[num_opened++].window = window;
}

static int is_focused(const char *name)
{
    return data.is_keyboard_used && name && strcmp(name, data.focus_name) == 0;
}

static stop *add_stop(const char *name, int x, int y, int width, int height)
{
    static stop unknown;
    if (data.is_drawing || !name || data.num_stops >= MAX_STOPS) {
        return &unknown;
    }
    stop *added = &data.stops[data.num_stops++];
    memset(added, 0, sizeof(*added));
    snprintf(added->name, NAME_SIZE, "%s", name);
    area where = { x, y, width, height };
    added->where = where;
    added->row = data.row;
    for (int i = data.num_groups; i > 0; i--) {
        if (has_center_in(&where, &data.groups[i - 1].where)) {
            added->group = i;
            break;
        }
    }
    return added;
}

static int can_reach(const stop *candidate)
{
    if (candidate->is_skipped) {
        return 0;
    }
    if (!candidate->is_list) {
        return 1;
    }
    for (int i = 0; i < data.num_stops; i++) {
        if (data.stops[i].group == candidate->group && !data.stops[i].is_list && !data.stops[i].is_skipped) {
            return 0;
        }
    }
    return 1;
}

static void set_focus(const stop *target)
{
    snprintf(data.focus_name, NAME_SIZE, "%s", target->name);
    data.focus_area = target->where;
    data.focus_row = target->row;
    data.focus_changed_at = 0;
    data.is_focus_on_keys = target->wants_keys;
    if (target->box) {
        ui_focus_text_field(target->box);
    } else {
        ui_release_keyboard();
    }
}

/** A group is a single stop of the Tab key: at what is selected, or at its first part */
static int entry_of_group(int index)
{
    int number = data.stops[index].group;
    int first = -1;
    for (int i = 0; number && i < data.num_stops; i++) {
        if (data.stops[i].group == number && can_reach(&data.stops[i])) {
            if (data.stops[i].is_selected) {
                return i;
            }
            first = first < 0 ? i : first;
        }
    }
    return first < 0 ? index : first;
}

static int find_next(int current, int direction)
{
    for (int i = 1; i <= data.num_stops; i++) {
        int index = current < 0 ? (direction > 0 ? i - 1 : data.num_stops - i) :
            (current + direction * i + data.num_stops * 2) % data.num_stops;
        const stop *candidate = &data.stops[index];
        if (can_reach(candidate) &&
            (current < 0 || !candidate->group || candidate->group != data.stops[current].group)) {
            return entry_of_group(index);
        }
    }
    return current;
}

static int gap(int start, int length, int other_start, int other_length)
{
    if (other_start >= start + length) {
        return other_start - start - length + 1;
    }
    return start >= other_start + other_length ? start - other_start - other_length + 1 : 0;
}

/** The nearest one in the direction of an arrow. @return -1 if there is none */
static int find_beside(const area *from, int number, int dx, int dy)
{
    int best = -1;
    int best_distance = INT_MAX;
    for (int i = 0; i < data.num_stops; i++) {
        const area *to = &data.stops[i].where;
        if (!can_reach(&data.stops[i]) || (number && data.stops[i].group != number) ||
            memcmp(to, from, sizeof(area)) == 0) {
            continue;
        }
        int along = dx * (2 * to->x + to->width - 2 * from->x - from->width) +
            dy * (2 * to->y + to->height - 2 * from->y - from->height);
        int across = dx ? gap(from->y, from->height, to->y, to->height) : gap(from->x, from->width, to->x, to->width);
        // beyond the border, or a button inside of the row
        int is_beyond = dx > 0 ? to->x + 4 > from->x + from->width : dx < 0 ? to->x + to->width < from->x + 4 :
            dy > 0 ? to->y + 4 > from->y + from->height : to->y + to->height < from->y + 4;
        int is_around = dx && (has_center_in(to, from) || has_center_in(from, to));
        if (along <= 0 || !(is_beyond || is_around)) {
            continue;
        }
        int distance = along + 6 * across;
        if (distance < best_distance) {
            best = i;
            best_distance = distance;
        }
    }
    return best;
}

/** @return 1 if there was something more to see */
static int move_list(scrollbar_type *bar, int rows)
{
    int position = (int) bar->scroll_position + rows;
    int last = (int) bar->max_scroll_position;
    position = position < 0 ? 0 : position > last ? last : position;
    if (position == (int) bar->scroll_position) {
        return 0;
    }
    scrollbar_reset(bar, position);
    data.focus_row = 0;
    return 1;
}

/** That of the focus, or else the first one */
static scrollbar_type *find_list(int current)
{
    if (current >= 0 && data.stops[current].group && data.groups[data.stops[current].group - 1].bar) {
        return data.groups[data.stops[current].group - 1].bar;
    }
    for (int i = 0; i < data.num_groups; i++) {
        if (data.groups[i].bar) {
            return data.groups[i].bar;
        }
    }
    return 0;
}

static void go_beside(int current, int dx, int dy)
{
    const stop from = data.stops[current];
    scrollbar_type *bar = from.group ? data.groups[from.group - 1].bar : 0;
    int target = from.group && !from.is_list ? find_beside(&from.where, from.group, dx, dy) : -1;
    if (target < 0 && bar && dy && !data.is_second_try && move_list(bar, dy)) {
        if (!from.is_list) {
            // the row that is there now, when it has been laid out
            data.is_second_try = 1;
            memmove(data.keys + 1, data.keys, (MAX_KEYS - 1) * sizeof(data.keys[0]));
            data.keys[0] = data.key;
            data.num_keys += data.num_keys < MAX_KEYS;
        }
        return;
    }
    if (target < 0 && !data.is_second_try) {
        target = find_beside(&from.where, 0, dx, dy);
    }
    data.is_second_try = 0;
    if (target >= 0) {
        set_focus(&data.stops[target]);
    }
}

/** The names are those of the places in a list: whoever was at that of the focus may have gone to another
 *  @return where the focus is now */
static int follow_row(int current)
{
    int64_t row = data.focus_row;
    data.focus_row = data.stops[current].row;
    if (!row || row == data.focus_row) {
        return current;
    }
    const char *number = strrchr(data.focus_name, ' ');
    size_t length = number ? (size_t) (number - data.focus_name) + 1 : strlen(data.focus_name);
    for (int i = 0; i < data.num_stops; i++) {
        if (data.stops[i].row == row && strncmp(data.stops[i].name, data.focus_name, length) == 0) {
            set_focus(&data.stops[i]);
            return i;
        }
    }
    data.focus_changed_at = time_get_millis();
    return current;
}

/** With what there was in the frame before, that is complete */
static void move_focus(void)
{
    int current = find_stop(data.focus_name);
    if (current >= 0) {
        current = follow_row(current);
    }
    if (current < 0 && data.is_keyboard_used && data.num_stops) {
        // it is not there any more: what is nearest to where it was
        int best_distance = INT_MAX;
        for (int i = 0; i < data.num_stops; i++) {
            const area *where = &data.stops[i].where;
            int distance = data.focus_area.width ? abs(where->x - data.focus_area.x) +
                abs(where->y - data.focus_area.y) : i;
            if (can_reach(&data.stops[i]) && distance < best_distance) {
                current = i;
                best_distance = distance;
            }
        }
        if (current >= 0) {
            current = data.focus_area.width ? current : entry_of_group(current);
            set_focus(&data.stops[current]);
        }
    }
    if (current >= 0) {
        data.focus_area = data.stops[current].where;
        data.is_focus_on_keys = data.stops[current].wants_keys;
        if (data.stops[current].wants_keys && data.key != UI_KEY_TAB && data.key != UI_KEY_BACK_TAB) {
            return;
        }
    }
    scrollbar_type *bar = find_list(current);
    int page = bar && bar->elements_in_view > 1 ? (int) bar->elements_in_view - 1 : 1;
    switch (data.key) {
        case UI_KEY_TAB:
        case UI_KEY_BACK_TAB:
            data.is_keyboard_used = 1;
            current = find_next(current, data.key == UI_KEY_TAB ? 1 : -1);
            if (current >= 0) {
                set_focus(&data.stops[current]);
            }
            break;
        case UI_KEY_UP:
        case UI_KEY_DOWN:
        case UI_KEY_LEFT:
        case UI_KEY_RIGHT:
            if (current >= 0) {
                go_beside(current, (data.key == UI_KEY_RIGHT) - (data.key == UI_KEY_LEFT),
                    (data.key == UI_KEY_DOWN) - (data.key == UI_KEY_UP));
            }
            break;
        case UI_KEY_PAGE_UP:
        case UI_KEY_PAGE_DOWN:
            if (bar) {
                move_list(bar, data.key == UI_KEY_PAGE_UP ? -page : page);
            }
            break;
        case UI_KEY_HOME:
        case UI_KEY_END:
            if (bar) {
                move_list(bar, data.key == UI_KEY_HOME ? INT_MIN / 2 : INT_MAX / 2);
            }
            break;
        default:
            return; // for the button that has the focus
    }
    data.key = UI_KEY_NONE;
}

static void begin_frame(const mouse *m)
{
    int is_same_window = window_get_id() == data.window;
    if (is_same_window && data.frame == time_get_millis()) {
        return;
    }
    data.frame = time_get_millis();
    data.tooltip[0] = 0;
    data.cut_text[0] = 0;
    hotkey_set_first_reader(read_key);
    if (!is_same_window) {
        data.window = window_get_id();
        data.num_keys = 0;
        data.num_stops = 0;
        enter_window(data.window);
    }

    if (m->left.went_down || m->right.went_down || m->scrolled != SCROLL_NONE ||
        abs(m->x - data.mouse_x) + abs(m->y - data.mouse_y) > MOUSE_TOLERANCE) {
        data.is_keyboard_used = 0;
    }
    int is_moved = m->x != data.mouse_x || m->y != data.mouse_y || m->scrolled != SCROLL_NONE;
    if (is_moved) {
        data.changed_at = 0;
    }
    data.row_before = is_moved ? 0 : data.row_under_mouse;
    data.row_under_mouse = 0;
    if (!data.is_keyboard_used) {
        data.mouse_x = m->x;
        data.mouse_y = m->y;
    }
    if (m->left.went_down || !(m->left.is_down || m->left.went_up)) {
        data.num_pressed = 0;
    }

    next_key();
    if (data.num_stops) {
        move_focus();
    }
    data.num_stops = data.num_groups = 0;
}

/** Bright and dark, to be seen on stone, on a map and on a dark panel */
static void draw_focus(void)
{
    const area *where = &data.focus_area;
    if (!where->width) {
        return;
    }
    for (int i = 0; i < 4; i++) {
        graphics_draw_rect(where->x - i, where->y - i, where->width + 2 * i, where->height + 2 * i,
            i == 0 || i == 3 ? COLOR_BLACK : 0xffffe840);
    }
    ui_get_tooltip(0);
    if (!data.shown_tooltip[0]) {
        return;
    }
    int width = 300;
    int lines = text_measure_multiline(data.shown_tooltip, width, FONT_SMALL_PLAIN, &width);
    int height = 16 * lines + 10;
    width += 16;
    int x = where->x + width > screen_width() - 4 ? screen_width() - 4 - width : where->x;
    int y = where->y + where->height + 6;
    if (y + height > screen_height() - 4) {
        y = where->y - height - 6;
    }
    if (data.is_focus_on_keys) {
        x = where->x + where->width - width - 6;
        y = where->y + 6;
    }
    x = x < 4 ? 4 : x;
    y = y < 4 ? 4 : y;
    graphics_draw_rect(x, y, width, height, COLOR_BLACK);
    graphics_fill_rect(x + 1, y + 1, width - 2, height - 2, COLOR_WHITE);
    text_draw_multiline(data.shown_tooltip, x + 8, y + 8, width - 15, 0, FONT_SMALL_PLAIN, COLOR_TOOLTIP);
}

int ui_is_keyboard_used(void)
{
    return data.is_keyboard_used;
}

void ui_forget_keys(void)
{
    data.window = 0;
    data.num_keys = 0;
    data.is_keyboard_used = 0;
}

void ui_draw(void (*layout)(void))
{
    const mouse *previous_mouse = data.m;
    int was_drawing = data.is_drawing;
    data.is_drawing = 1;
    data.m = mouse_get();
    layout();
    if (data.is_keyboard_used && !window_is_drawing_underlying() && window_get_id() == data.window) {
        draw_focus();
    }
    data.m = previous_mouse;
    data.is_drawing = was_drawing;
}

void ui_draw_over(void (*layout)(void))
{
    window_draw_underlying_window();
    ui_draw(layout);
}

int ui_handle_input(void (*layout)(void), const mouse *m, const hotkeys *h)
{
    data.is_drawing = 0;
    data.is_used = 0;
    data.m = m;
    begin_frame(m);
    data.row = 0;
    layout();
    return data.is_used;
}

int ui_is_drawing(void)
{
    return data.is_drawing;
}

int ui_input_was_used(void)
{
    return data.is_used;
}

void ui_use_input(void)
{
    data.is_used = 1;
}

const mouse *ui_mouse(void)
{
    return data.m ? data.m : mouse_get();
}

const char *ui_name(const char *name, int number)
{
    data.next_name = (data.next_name + 1) % MAX_NAMES;
    snprintf(data.names[data.next_name], NAME_SIZE, "%s %d", name, number);
    return data.names[data.next_name];
}

static int is_inside(int x, int y, int width, int height)
{
    const mouse *m = ui_mouse();
    return m->x >= x && m->x < x + width && m->y >= y && m->y < y + height;
}

/** By the mouse, or by the focus if the keyboard was used last */
static int is_pointed_at(int x, int y, int width, int height)
{
    if (!data.is_keyboard_used) {
        return is_inside(x, y, width, height);
    }
    area where = { x, y, width, height };
    // what lies over a map does not belong to it
    return data.focus_area.width && !data.is_focus_on_keys &&
        (has_center_in(&data.focus_area, &where) || has_center_in(&where, &data.focus_area));
}

/** @return 1 if a list has just put another row where the mouse is: nobody can have meant it */
static int is_new_row(void)
{
    if (!data.row) {
        return 0;
    }
    data.row_under_mouse = data.row;
    if (data.row_before && data.row_before != data.row) {
        data.row_before = data.row;
        data.changed_at = time_get_millis();
    }
    return data.changed_at && time_get_millis() - data.changed_at < MILLIS_TO_SEE_A_CHANGE;
}

static int was_pressed(const char *name)
{
    for (int i = 0; i < data.num_pressed; i++) {
        if (strcmp(data.pressed[i].name, name) == 0 && data.pressed[i].row == data.row) {
            return 1;
        }
    }
    return 0;
}

static int state_of(const char *name, int x, int y, int width, int height)
{
    if (data.is_drawing) {
        if (window_is_drawing_underlying()) {
            return 0;
        }
        return (data.is_keyboard_used ? is_focused(name) : is_inside(x, y, width, height)) ? UI_HOVERED : 0;
    }
    if (data.key == UI_KEY_PRESS && is_focused(name)) {
        data.key = UI_KEY_NONE;
        int is_another = (data.focus_row && data.row != data.focus_row) || (data.focus_changed_at &&
            time_get_millis() - data.focus_changed_at < MILLIS_TO_SEE_A_CHANGE);
        return is_another ? UI_HOVERED : UI_HOVERED | UI_CLICKED;
    }
    // where the mouse was left does not matter to who uses the keyboard
    if (data.is_used || data.is_keyboard_used || !is_inside(x, y, width, height)) {
        return 0;
    }
    int result = UI_HOVERED;
    int is_new = is_new_row();
    if (data.m->left.went_down && !is_new && data.num_pressed < MAX_PRESSED) {
        snprintf(data.pressed[data.num_pressed].name, NAME_SIZE, "%s", name);
        data.pressed[data.num_pressed++].row = data.row;
    }
    if (data.m->left.went_up && !is_new && was_pressed(name)) {
        // the Tab key goes on from here
        area where = { x, y, width, height };
        snprintf(data.focus_name, NAME_SIZE, "%s", name);
        data.focus_area = where;
        data.focus_row = data.row;
        data.focus_changed_at = 0;
        result |= UI_CLICKED;
    }
    if (data.m->right.went_up) {
        result |= UI_RIGHT_CLICKED;
    }
    return result;
}

int ui_area(const char *name, int x, int y, int width, int height)
{
    name = name ? name : "";
    remember_name(name, x, y, width, height);
    add_stop(name, x, y, width, height);
    return state_of(name, x, y, width, height);
}

void ui_mark_selected(void)
{
    if (!data.is_drawing && data.num_stops) {
        data.stops[data.num_stops - 1].is_selected = 1;
    }
}

void ui_group(int x, int y, int width, int height)
{
    if (!data.is_drawing && data.num_groups < MAX_GROUPS) {
        group *added = &data.groups[data.num_groups++];
        area where = { x, y, width, height };
        added->where = where;
        added->bar = 0;
    }
}

void ui_row(int64_t id)
{
    data.row = id;
}

ui_key ui_key_area(const char *name, int x, int y, int width, int height, const uint8_t *help)
{
    remember_name(name, x, y, width, height);
    add_stop(name, x, y, width, height)->wants_keys = 1;
    if (data.is_drawing || !is_focused(name)) {
        return UI_KEY_NONE;
    }
    string_copy(help, data.tooltip, TOOLTIP_SIZE);
    ui_key key = data.key;
    data.key = UI_KEY_NONE;
    return key;
}

/* ---- Buttons ---- */

void ui_button_waits(const char *name, int request)
{
    if (request > 0) {
        snprintf(waiting[next_waiting].button.name, NAME_SIZE, "%s", name);
        waiting[next_waiting].button.row = data.row;
        waiting[next_waiting].request = request;
        next_waiting = (next_waiting + 1) % MAX_WAITING;
    }
}

static int is_waiting(const char *name)
{
    for (int i = 0; i < MAX_WAITING; i++) {
        if (waiting[i].request && waiting[i].button.row == data.row && strcmp(waiting[i].button.name, name) == 0) {
            if (online_session_is_awaited(waiting[i].request)) {
                return 1;
            }
            waiting[i].request = 0;
        }
    }
    return 0;
}

int ui_button(const char *name, int x, int y, int width, int height, const uint8_t *text, int flags)
{
    return ui_button_unless(name, x, y, width, height, text, flags, 0);
}

int ui_button_unless(const char *name, int x, int y, int width, int height, const uint8_t *text, int flags,
    const uint8_t *why_not)
{
    if (is_waiting(name)) {
        flags |= UI_DISABLED;
        why_not = translation_for(TR_ONLINE_WAITING_HELP);
        text = translation_for(TR_ONLINE_WAITING);
    } else if (why_not) {
        flags |= UI_DISABLED;
    }
    int state = ui_area(name, x, y, width, height);
    int is_enabled = !(flags & UI_DISABLED);
    remember_state(!is_enabled, why_not != 0);
    if (!data.is_drawing && data.num_stops) {
        data.stops[data.num_stops - 1].is_skipped = !is_enabled && !why_not;
        data.stops[data.num_stops - 1].is_selected = (flags & UI_SELECTED) != 0;
    }
    if (why_not) {
        ui_tooltip(x, y, width, height, why_not);
    }
    if (data.is_drawing) {
        int is_focused = is_enabled && ((state & UI_HOVERED) || (flags & UI_SELECTED));
        if (flags & UI_FILLED) {
            graphics_fill_rect(x, y, width, height, is_enabled ? 0xffd2c8aa : 0xff9c917a);
        }
        button_border_draw(x, y, width, height, is_focused);
        if (flags & UI_SELECTED) {
            graphics_tint_rect(x + 3, y + 3, width - 6, height - 6, COLOR_FONT_YELLOW, 28);
        }
        if (is_enabled && (flags & UI_NEWS)) {
            graphics_tint_rect(x + 3, y + 3, width - 6, height - 6, COLOR_NEWS, 130);
        }
        if (is_enabled && (state & UI_HOVERED) && !data.is_keyboard_used && ui_mouse()->left.is_down) {
            graphics_shade_rect(x + 3, y + 3, width - 6, height - 6, 2);
        }
        font_t font = flags & UI_IMPORTANT ? FONT_NORMAL_RED : FONT_NORMAL_BLACK;
        color_t color = 0;
        if (!is_enabled) {
            font = FONT_NORMAL_PLAIN;
            color = flags & UI_FILLED ? 0xff5c5340 : COLOR_FONT_GRAY;
        }
        if (text) {
            ui_text_centered(text, x + 4, y + (height - 12) / 2, width - 8, font, color);
        }
        return 0;
    }
    if (state) {
        data.is_used = 1;
    }
    return is_enabled && (state & UI_CLICKED) ? 1 : 0;
}

int ui_checkbox(const char *name, int x, int y, int width, const uint8_t *text, int is_checked)
{
    // two of them may be 24 below each other
    int state = ui_area(name, x, y - 2, width, CHECKBOX_SIZE + 4);
    if (data.is_drawing) {
        button_border_draw(x, y, CHECKBOX_SIZE, CHECKBOX_SIZE, state & UI_HOVERED);
        if (is_checked) {
            text_draw(string_from_ascii("x"), x + 6, y + 3, FONT_NORMAL_BLACK, 0);
        }
        ui_text_fit(text, x + CHECKBOX_SIZE + 8, y + 5, width - CHECKBOX_SIZE - 8, FONT_NORMAL_BLACK, 0);
        return 0;
    }
    return state & UI_CLICKED ? 1 : 0;
}

static int spinner_button(const char *name, int x, int y, const char *sign, const uint8_t *why_not)
{
    return ui_button_unless(name, x, y, SPINNER_BUTTON_WIDTH, 24, string_from_ascii(sign), 0, why_not);
}

int ui_spinner(const char *name, int x, int y, int width, int value, int min, int max, int step)
{
    char full_name[NAME_SIZE];
    snprintf(full_name, NAME_SIZE, "%s less", name);
    if (spinner_button(full_name, x, y, "-", value <= min ? online_text(TR_ONLINE_AT_LEAST, online_text_number(min), 0,
        0) : 0)) {
        value = value - step < min ? min : value - step;
    }
    snprintf(full_name, NAME_SIZE, "%s more", name);
    if (spinner_button(full_name, x + width - SPINNER_BUTTON_WIDTH, y, "+", value >= max ?
        online_text(TR_ONLINE_AT_MOST, online_text_number(max), 0, 0) : 0)) {
        value = value + step > max ? max : value + step;
    }
    if (data.is_drawing) {
        ui_text_centered(online_text_number(value), x + SPINNER_BUTTON_WIDTH, y + 6, width - 2 * SPINNER_BUTTON_WIDTH,
            FONT_NORMAL_BLACK, 0);
    }
    return value;
}

int ui_large_spinner(const char *name, int x, int y, int width, int value, int min, int max, int step, int large_step)
{
    char full_name[NAME_SIZE];
    snprintf(full_name, NAME_SIZE, "%s much less", name);
    if (spinner_button(full_name, x, y, "--", value <= min ? online_text(TR_ONLINE_AT_LEAST, online_text_number(min), 0,
        0) : 0)) {
        value = value - large_step < min ? min : value - large_step;
    }
    snprintf(full_name, NAME_SIZE, "%s much more", name);
    if (spinner_button(full_name, x + width - SPINNER_BUTTON_WIDTH, y, "++", value >= max ?
        online_text(TR_ONLINE_AT_MOST, online_text_number(max), 0, 0) : 0)) {
        // from 1 to 10, 20... and not to 11
        value = value < large_step ? large_step : value + large_step;
        value = value > max ? max : value;
    }
    return ui_spinner(name, x + SPINNER_BUTTON_WIDTH + 2, y, width - 2 * SPINNER_BUTTON_WIDTH - 4, value, min, max,
        step);
}

/** On the bare stone white text has a contrast of 3:1, and coloured text less */
static void draw_dark_panel(int x, int y, int width_blocks, int height_blocks)
{
    inner_panel_draw(x, y, width_blocks, height_blocks);
    graphics_shade_rect(x + 2, y + 2, width_blocks * BLOCK_SIZE - 4, height_blocks * BLOCK_SIZE - 4, 8);
}

/* ---- Text fields: only one of them has the keyboard ---- */

void ui_release_keyboard(void)
{
    if (data.focus) {
        input_box_stop(data.focus);
        data.focus = 0;
    }
}

void ui_focus_text_field(input_box *box)
{
    if (data.focus == box) {
        return;
    }
    ui_release_keyboard();
    data.focus = box;
    input_box_start(box);
}

int ui_has_keyboard(void)
{
    return data.focus != 0;
}

int ui_text_field(const char *name, input_box *box, int x, int y, int width_blocks)
{
    int is_moved = box->x != x || box->y != y || box->width_blocks != width_blocks;
    box->x = x;
    box->y = y;
    box->width_blocks = width_blocks;
    box->height_blocks = 2;
    int width = width_blocks * BLOCK_SIZE;
    if (data.is_drawing) {
        remember_name(name, x, y, width, 2 * BLOCK_SIZE);
        if (data.focus == box) {
            if (is_moved) {
                input_box_stop(box);
                input_box_start(box);
            }
            input_box_draw(box);
            return 0;
        }
        draw_dark_panel(x, y, width_blocks, 2);
        if (*box->text) {
            ui_text_fit(box->text, x + 16, y + 10, width - 32, box->font, 0);
        } else if (box->placeholder) {
            ui_text_fit(box->placeholder, x + 16, y + 10, width - 32, FONT_NORMAL_PLAIN, UI_COLOR_DIM);
        }
        return 0;
    }
    if (data.focus == box) {
        stop *own = add_stop(name, x, y, width, 2 * BLOCK_SIZE);
        own->box = box;
        snprintf(data.focus_name, NAME_SIZE, "%s", own->name);
        data.focus_area = own->where;
        if (input_box_handle_mouse(data.m, box)) {
            data.is_used = 1;
        }
        return input_box_is_accepted();
    }
    int state = ui_area(name, x, y, width, 2 * BLOCK_SIZE);
    if (data.num_stops) {
        data.stops[data.num_stops - 1].box = box;
    }
    if (state & UI_CLICKED) {
        data.is_used = 1;
        ui_focus_text_field(box);
    }
    return 0;
}

/* ---- Lists ---- */

int ui_list_visible_rows(int height, int row_height)
{
    return height / row_height;
}

int ui_list_begin(ui_list *list, int x, int y, int width, int height, int row_height, int num_rows)
{
    scrollbar_type *bar = &list->bar;
    int visible = ui_list_visible_rows(height, row_height);
    bar->x = x + width - SCROLLBAR_WIDTH;
    bar->y = y;
    bar->length = height;
    bar->scrollable_width = width - SCROLLBAR_WIDTH;
    bar->elements_in_view = visible;
    if (!list->is_ready) {
        list->is_ready = 1;
        scrollbar_init(bar, 0, num_rows);
    } else {
        scrollbar_update_total_elements(bar, num_rows);
    }
    ui_group(x, y, width, height);
    if (data.is_drawing) {
        if (num_rows > visible) {
            scrollbar_draw(bar);
        }
    } else if (num_rows > visible) {
        data.groups[data.num_groups - 1].bar = bar;
        stop *own = add_stop(ui_name("list", data.num_groups), x, y, width, height);
        own->is_list = 1;
        own->group = data.num_groups;
        mouse m = *data.m;
        if (!is_inside(x, y, width, height)) {
            m.scrolled = SCROLL_NONE;
        }
        if (!data.is_used && scrollbar_handle_mouse(bar, &m, 0)) {
            data.is_used = 1;
        }
    }
    return (int) bar->scroll_position;
}

void ui_list_go_to_end(ui_list *list)
{
    if (list->is_ready) {
        scrollbar_reset(&list->bar, list->bar.max_scroll_position);
    }
}

/* ---- Tooltips ---- */

void ui_tooltip(int x, int y, int width, int height, const uint8_t *text)
{
    if (!data.is_drawing && text && is_pointed_at(x, y, width, height)) {
        string_copy(text, data.tooltip, TOOLTIP_SIZE);
    }
}

/** What did not fit is read whole in the tooltip */
static void show_if_cut(const uint8_t *text, int x, int y, int width, font_t font)
{
    if (text && is_pointed_at(x, y - 5, width, 20) && text_get_width(text, font) > width) {
        int length = string_length(data.cut_text);
        if (length && length < TEXT_SIZE - 2) {
            data.cut_text[length++] = '\n';
        }
        string_copy(text, data.cut_text + length, TEXT_SIZE - length);
    }
}

void ui_get_tooltip(tooltip_context *c)
{
    int length = 0;
    data.shown_tooltip[0] = 0;
    if (data.cut_text[0]) {
        string_copy(data.cut_text, data.shown_tooltip, TEXT_SIZE);
        length = string_length(data.shown_tooltip);
    }
    if (data.tooltip[0]) {
        if (length) {
            data.shown_tooltip[length++] = '\n';
        }
        string_copy(data.tooltip, data.shown_tooltip + length, TOOLTIP_SIZE);
    }
    // with the keyboard it is beside the focus, see draw_focus()
    if (c && data.shown_tooltip[0] && !data.is_keyboard_used) {
        c->type = TOOLTIP_BUTTON;
        c->high_priority = 1;
        c->precomposed_text = data.shown_tooltip;
    }
}

/* ---- What is only seen ---- */

void ui_block_mouse(int x, int y, int width, int height)
{
    if (!data.is_drawing && !data.is_keyboard_used && is_inside(x, y, width, height)) {
        data.is_used = 1;
    }
}

void ui_dialog(int width_blocks, int height_blocks, const uint8_t *title, int *x, int *y)
{
    *x = (screen_width() - width_blocks * BLOCK_SIZE) / 2;
    *y = (screen_height() - height_blocks * BLOCK_SIZE) / 2;
    ui_panel(*x, *y, width_blocks, height_blocks);
    ui_text_centered(title, *x + 16, *y + 16, (width_blocks - 2) * BLOCK_SIZE, FONT_LARGE_BLACK, 0);
}

void ui_panel(int x, int y, int width_blocks, int height_blocks)
{
    if (data.is_drawing) {
        outer_panel_draw(x, y, width_blocks, height_blocks);
    }
}

void ui_inner_panel(int x, int y, int width_blocks, int height_blocks)
{
    if (data.is_drawing) {
        draw_dark_panel(x, y, width_blocks, height_blocks);
    }
}

void ui_glass(int x, int y, int width, int height)
{
    if (data.is_drawing) {
        graphics_shade_rect(x, y, width, height, 6);
        graphics_draw_rect(x, y, width, height, COLOR_BORDER_BROWN);
    }
}

void ui_text(const uint8_t *text, int x, int y, font_t font, color_t color)
{
    if (data.is_drawing) {
        text_draw(text, x, y, font, color);
    }
}

int ui_text_width(const uint8_t *text, font_t font)
{
    return text_get_width(text, font);
}

static const uint8_t *fitting_text(const uint8_t *text, uint8_t *buffer, font_t font, int width)
{
    if (text_get_width(text, font) <= width) {
        return text;
    }
#ifdef ONLINE_UI_SCRIPT
    if (on_cut_text) {
        on_cut_text(text, text_get_width(text, font) - width);
    }
#endif
    string_copy(text, buffer, TEXT_SIZE);
    text_ellipsize(buffer, font, width);
    return buffer;
}

void ui_text_fit(const uint8_t *text, int x, int y, int width, font_t font, color_t color)
{
    if (data.is_drawing) {
        uint8_t buffer[TEXT_SIZE];
        text_draw(fitting_text(text, buffer, font, width), x, y, font, color);
    } else {
        show_if_cut(text, x, y, width, font);
    }
}

void ui_text_centered(const uint8_t *text, int x, int y, int width, font_t font, color_t color)
{
    if (data.is_drawing) {
        uint8_t buffer[TEXT_SIZE];
        text_draw_centered(fitting_text(text, buffer, font, width), x, y, width, font, color);
    } else {
        show_if_cut(text, x, y, width, font);
    }
}

void ui_text_right(const uint8_t *text, int x, int y, int width, font_t font, color_t color)
{
    if (data.is_drawing) {
        uint8_t buffer[TEXT_SIZE];
        const uint8_t *fitting = fitting_text(text, buffer, font, width);
        text_draw(fitting, x + width - text_get_width(fitting, font), y, font, color);
    } else {
        show_if_cut(text, x, y, width, font);
    }
}

int ui_text_height(const uint8_t *text, int width, font_t font)
{
    int largest_width;
    int num_lines = text_measure_multiline(text, width, font, &largest_width);
    return num_lines * (font_definition_for(font)->line_height + LINE_HEIGHT_EXTRA);
}

int ui_text_lines(const uint8_t *text, int x, int y, int width, font_t font, color_t color)
{
    return data.is_drawing ? text_draw_multiline(text, x, y, width, 0, font, color) : ui_text_height(text, width, font);
}

void ui_image(int image_id, int x, int y)
{
    if (data.is_drawing) {
        image_draw(image_id, x, y, COLOR_MASK_NONE, SCALE_NONE);
    }
}

void ui_image_in(int image_id, int x, int y, int width, int height)
{
    if (!data.is_drawing) {
        return;
    }
    const image *img = image_get(image_id);
    int image_width = img->original.width;
    int image_height = img->original.height;
    if (!image_width || !image_height) {
        return;
    }
    float scale = 1.0f;
    if (image_width > width || image_height > height) {
        float horizontal = image_width / (float) width;
        float vertical = image_height / (float) height;
        scale = horizontal > vertical ? horizontal : vertical;
    }
    int draw_x = x + (int) (width - image_width / scale) / 2;
    int draw_y = y + (int) (height - image_height / scale) / 2;
    image_draw(image_id, (int) (draw_x * scale), (int) (draw_y * scale), COLOR_MASK_NONE, scale);
}

void ui_resource_icon(int resource, int x, int y)
{
    if (data.is_drawing && resource > RESOURCE_NONE && resource < RESOURCE_ALL) {
        ui_image_in(resource_get_data(resource)->image.icon, x, y, 26, 26);
    }
}

void ui_bar(int x, int y, int width, int height, int percent, color_t color)
{
    if (!data.is_drawing) {
        return;
    }
    percent = percent < 0 ? 0 : percent > 100 ? 100 : percent;
    graphics_fill_rect(x, y, width, height, COLOR_BLACK);
    int filled = (width - 2) * percent / 100;
    if (filled > 0) {
        graphics_fill_rect(x + 1, y + 1, filled, height - 2, color);
    }
}

void ui_line(int x, int y, int width)
{
    if (data.is_drawing) {
        graphics_draw_line(x, x + width - 1, y, y, COLOR_BORDER_BROWN);
    }
}

void ui_fill(int x, int y, int width, int height, color_t color)
{
    if (data.is_drawing) {
        graphics_fill_rect(x, y, width, height, color);
    }
}

void ui_frame(int x, int y, int width, int height, color_t color)
{
    if (data.is_drawing) {
        graphics_draw_rect(x, y, width, height, color);
    }
}
