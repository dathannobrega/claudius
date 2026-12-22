#include "ui.h"

#include "core/image.h"
#include "core/string.h"
#include "game/resource.h"
#include "graphics/button.h"
#include "graphics/graphics.h"
#include "graphics/image.h"
#include "graphics/panel.h"
#include "graphics/renderer.h"
#include "graphics/screen.h"
#include "graphics/text.h"
#include "graphics/window.h"
#include "input/input.h"
#include "online/client/text.h"

#include <stdio.h>
#include <string.h>

#define MAX_NAMES 32
#define NAME_SIZE 48
#define TOOLTIP_SIZE 500
#define TEXT_SIZE 700
#define LINE_HEIGHT_EXTRA 5
#define SPINNER_BUTTON_WIDTH 24
#define CHECKBOX_SIZE 20
#define SCROLLBAR_WIDTH 26

static struct {
    int is_drawing;
    int is_used;
    const mouse *m;
    char names[MAX_NAMES][NAME_SIZE];
    int next_name;
    uint8_t tooltip[TOOLTIP_SIZE];
    input_box *focus;
} data;

#ifdef ONLINE_UI_SCRIPT
#define MAX_FOUND 600

static struct {
    char name[NAME_SIZE];
    int x;
    int y;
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
    num_found++;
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
#endif

void ui_draw(void (*layout)(void))
{
    const mouse *previous_mouse = data.m;
    int was_drawing = data.is_drawing;
    data.is_drawing = 1;
    data.m = mouse_get();
    layout();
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
    data.tooltip[0] = 0;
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

int ui_area(const char *name, int x, int y, int width, int height)
{
    remember_name(name, x, y, width, height);
    if (!is_inside(x, y, width, height) || (data.is_drawing && window_is_drawing_underlying())) {
        return 0;
    }
    int result = UI_HOVERED;
    if (!data.is_drawing) {
        if (data.is_used) {
            return 0;
        }
        if (data.m->left.went_up) {
            result |= UI_CLICKED;
        }
        if (data.m->right.went_up) {
            result |= UI_RIGHT_CLICKED;
        }
    }
    return result;
}

int ui_button(const char *name, int x, int y, int width, int height, const uint8_t *text, int flags)
{
    int state = ui_area(name, x, y, width, height);
    int is_enabled = !(flags & UI_DISABLED);
    if (data.is_drawing) {
        int is_focused = is_enabled && ((state & UI_HOVERED) || (flags & UI_SELECTED));
        if (flags & UI_FILLED) {
            graphics_fill_rect(x, y, width, height, is_enabled ? 0xffd2c8aa : 0xff9c917a);
        }
        button_border_draw(x, y, width, height, is_focused);
        if (flags & UI_SELECTED) {
            graphics_tint_rect(x + 3, y + 3, width - 6, height - 6, COLOR_FONT_YELLOW, 28);
        }
        font_t font = flags & UI_IMPORTANT ? FONT_NORMAL_RED : FONT_NORMAL_BLACK;
        color_t color = 0;
        if (!is_enabled) {
            font = FONT_NORMAL_PLAIN;
            color = COLOR_FONT_GRAY;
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
    int state = ui_area(name, x, y, width, CHECKBOX_SIZE);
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

int ui_spinner(const char *name, int x, int y, int width, int value, int min, int max, int step)
{
    char full_name[NAME_SIZE];
    snprintf(full_name, NAME_SIZE, "%s less", name);
    if (ui_button(full_name, x, y, SPINNER_BUTTON_WIDTH, 24, string_from_ascii("-"), value <= min ? UI_DISABLED : 0)) {
        value = value - step < min ? min : value - step;
    }
    snprintf(full_name, NAME_SIZE, "%s more", name);
    if (ui_button(full_name, x + width - SPINNER_BUTTON_WIDTH, y, SPINNER_BUTTON_WIDTH, 24, string_from_ascii("+"),
        value >= max ? UI_DISABLED : 0)) {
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
    if (ui_button(full_name, x, y, SPINNER_BUTTON_WIDTH, 24, string_from_ascii("--"), value <= min ? UI_DISABLED : 0)) {
        value = value - large_step < min ? min : value - large_step;
    }
    snprintf(full_name, NAME_SIZE, "%s much more", name);
    if (ui_button(full_name, x + width - SPINNER_BUTTON_WIDTH, y, SPINNER_BUTTON_WIDTH, 24, string_from_ascii("++"),
        value >= max ? UI_DISABLED : 0)) {
        // from 1 to 10, 20... and not to 11
        value = value < large_step ? large_step : value + large_step;
        value = value > max ? max : value;
    }
    return ui_spinner(name, x + SPINNER_BUTTON_WIDTH + 2, y, width - 2 * SPINNER_BUTTON_WIDTH - 4, value, min, max,
        step);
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
        inner_panel_draw(x, y, width_blocks, 2);
        if (*box->text) {
            ui_text_fit(box->text, x + 16, y + 10, width - 32, box->font, 0);
        } else if (box->placeholder) {
            ui_text_fit(box->placeholder, x + 16, y + 10, width - 32, FONT_NORMAL_PLAIN, COLOR_FONT_LIGHT_GRAY);
        }
        return 0;
    }
    if (data.focus == box) {
        if (input_box_handle_mouse(data.m, box)) {
            data.is_used = 1;
        }
        return input_box_is_accepted();
    }
    if (ui_area(name, x, y, width, 2 * BLOCK_SIZE) & UI_CLICKED) {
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
    if (data.is_drawing) {
        if (num_rows > visible) {
            scrollbar_draw(bar);
        }
    } else if (num_rows > visible) {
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
    if (!data.is_drawing && text && is_inside(x, y, width, height)) {
        string_copy(text, data.tooltip, TOOLTIP_SIZE);
    }
}

void ui_get_tooltip(tooltip_context *c)
{
    if (data.tooltip[0]) {
        c->type = TOOLTIP_BUTTON;
        c->high_priority = 1;
        c->precomposed_text = data.tooltip;
    }
}

/* ---- What is only seen ---- */

void ui_block_mouse(int x, int y, int width, int height)
{
    if (!data.is_drawing && is_inside(x, y, width, height)) {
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
        inner_panel_draw(x, y, width_blocks, height_blocks);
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
    }
}

void ui_text_centered(const uint8_t *text, int x, int y, int width, font_t font, color_t color)
{
    if (data.is_drawing) {
        uint8_t buffer[TEXT_SIZE];
        text_draw_centered(fitting_text(text, buffer, font, width), x, y, width, font, color);
    }
}

void ui_text_right(const uint8_t *text, int x, int y, int width, font_t font, color_t color)
{
    if (data.is_drawing) {
        uint8_t buffer[TEXT_SIZE];
        const uint8_t *fitting = fitting_text(text, buffer, font, width);
        text_draw(fitting, x + width - text_get_width(fitting, font), y, font, color);
    }
}

int ui_text_lines(const uint8_t *text, int x, int y, int width, font_t font, color_t color)
{
    if (data.is_drawing) {
        return text_draw_multiline(text, x, y, width, 0, font, color);
    }
    int largest_width;
    int num_lines = text_measure_multiline(text, width, font, &largest_width);
    return num_lines * (font_definition_for(font)->line_height + LINE_HEIGHT_EXTRA);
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
