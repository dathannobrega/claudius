#include "war_view.h"

#include "city/view.h"
#include "core/calc.h"
#include "core/image_group.h"
#include "core/time.h"
#include "figure/formation.h"
#include "figure/type.h"
#include "graphics/graphics.h"
#include "graphics/image.h"
#include "graphics/screen.h"
#include "graphics/text.h"
#include "input/scroll.h"
#include "input/zoom.h"
#include "map/grid.h"
#include "online/client/empire.h"
#include "online/client/text.h"
#include "sound/city.h"
#include "widget/city/city.h"
#include "widget/minimap.h"
#include "widget/sidebar/common.h"
#include "window/online/menu.h"
#include "window/online/ui.h"

#include <string.h>

#define MINIMAP_Y 59
#define MINIMAP_MILLIS 500
#define ORDER_MARK_MILLIS 900
#define BANNER_WIDTH 58
#define BANNER_HEIGHT 34
#define TILE_WIDTH 60
#define TILE_HEIGHT 30
#define MAX_CACHED_TILES 64
#define FORMATION_IMAGE_SIZE 46
#define COLOR_ALLY 0xff40a860

static struct {
    int was_sidebar_collapsed;
    int is_minimap_ready;
    time_millis last_minimap;
    struct {
        int grid_offset;
        int orientation;
        view_tile view;
    } cached[MAX_CACHED_TILES];
    int next_cached;
    struct {
        int x;
        int y;
        time_millis since;
        int is_active;
    } order;
} data;

void war_view_open(void)
{
    data.is_minimap_ready = 0;
    data.order.is_active = 0;
    if (city_view_is_sidebar_collapsed()) {
        city_view_toggle_sidebar();
        data.was_sidebar_collapsed = 1;
    }
}

void war_view_close(void)
{
    if (data.was_sidebar_collapsed && !city_view_is_sidebar_collapsed()) {
        city_view_toggle_sidebar();
    }
    data.was_sidebar_collapsed = 0;
}

void war_view_draw_city(void)
{
    widget_city_draw();
}

int war_view_panel_x(void)
{
    return screen_width() - WAR_PANEL_WIDTH;
}

/* ---- Tiles and pixels ---- */

/** The search of a tile is slow, and every banner needs it in every frame */
static view_tile find_view_tile(int grid_offset)
{
    int orientation = city_view_orientation();
    for (int i = 0; i < MAX_CACHED_TILES; i++) {
        if (data.cached[i].grid_offset == grid_offset && data.cached[i].orientation == orientation) {
            return data.cached[i].view;
        }
    }
    int index = data.next_cached;
    data.next_cached = (data.next_cached + 1) % MAX_CACHED_TILES;
    data.cached[index].grid_offset = grid_offset;
    data.cached[index].orientation = orientation;
    city_view_grid_offset_to_xy_view(grid_offset, &data.cached[index].view.x, &data.cached[index].view.y);
    return data.cached[index].view;
}

/** @return 1 and the center of the tile in the window. It may be outside of what is seen */
static int tile_to_pixels(int x, int y, int *pixel_x, int *pixel_y)
{
    if (!map_grid_is_inside(x, y, 1)) {
        return 0;
    }
    view_tile view = find_view_tile(map_grid_offset(x, y));
    int camera_x, camera_y, offset_x, offset_y, view_x, view_y, width, height;
    city_view_get_camera(&camera_x, &camera_y);
    city_view_get_pixel_offset(&offset_x, &offset_y);
    city_view_get_viewport(&view_x, &view_y, &width, &height);
    int scale = city_view_get_scale();
    int left = (view.x - camera_x) * TILE_WIDTH - offset_x;
    if ((view.y - camera_y) & 1) {
        left -= TILE_WIDTH / 2;
    }
    int top = (view.y - camera_y - 1) * TILE_HEIGHT / 2 - offset_y;
    *pixel_x = view_x + (left + TILE_WIDTH / 2) * 100 / scale;
    *pixel_y = view_y + (top + TILE_HEIGHT / 2) * 100 / scale;
    return 1;
}

static void clip_to_map(void)
{
    int x, y, width, height;
    city_view_get_viewport(&x, &y, &width, &height);
    graphics_set_clip_rectangle(x, y, width, height);
}

static int is_far_from_map(int pixel_x, int pixel_y)
{
    int x, y, width, height;
    city_view_get_viewport(&x, &y, &width, &height);
    return pixel_x < x - BANNER_WIDTH || pixel_x > x + width + BANNER_WIDTH ||
        pixel_y < y - BANNER_HEIGHT || pixel_y > y + height + 3 * BANNER_HEIGHT;
}

/* ---- Around the map ---- */

static void draw_top_bar(void)
{
    const int block_width = 24;
    int image_id = image_group(GROUP_TOP_MENU);
    for (int i = 0; i * block_width < screen_width(); i++) {
        image_draw(image_id + i % 8, i * block_width, 0, COLOR_MASK_NONE, SCALE_NONE);
    }
}

static void draw_panel(const uint8_t *title)
{
    int x = war_view_panel_x();
    image_draw(image_group(GROUP_SIDE_PANEL) + 1, x, WAR_TOP_BAR_HEIGHT, COLOR_MASK_NONE, SCALE_NONE);
    ui_fill(x + 4, WAR_TOP_BAR_HEIGHT + 4, WAR_PANEL_WIDTH - 8, 26, 0xff3a2a1a);
    ui_text_centered(title, x + 8, WAR_TOP_BAR_HEIGHT + 12, WAR_PANEL_WIDTH - 16, FONT_NORMAL_WHITE, 0);
    time_millis now = time_get_millis();
    if (!data.is_minimap_ready || now - data.last_minimap > MINIMAP_MILLIS) {
        data.is_minimap_ready = 1;
        data.last_minimap = now;
        widget_minimap_update(0);
    }
    widget_minimap_draw_decorated(x + 8, MINIMAP_Y, MINIMAP_WIDTH, MINIMAP_HEIGHT);
    int content_height = screen_height() - WAR_PANEL_CONTENT_Y;
    ui_fill(x, WAR_PANEL_CONTENT_Y - 4, WAR_PANEL_WIDTH, content_height + 4, 0xff4a3826);
    ui_frame(x, WAR_PANEL_CONTENT_Y - 4, WAR_PANEL_WIDTH, content_height + 4, COLOR_BLACK);
}

void war_view_layout_frame(const uint8_t *title, const uint8_t *panel_title)
{
    if (ui_is_drawing()) {
        draw_top_bar();
        draw_panel(panel_title);
    }
    if (ui_button("menu", 4, 1, 96, 22, translation_for(TR_ONLINE_MENU), 0)) {
        window_online_menu_show();
        return;
    }
    ui_text_fit(title, 114, 6, screen_width() - 124, FONT_NORMAL_BLACK, 0);
}

/* ---- Legions ---- */

static color_t morale_color(int morale)
{
    return morale >= 60 ? 0xff3f9f3f : morale >= 30 ? 0xffd9a520 : 0xffc02a1a;
}

/** What it is doing, in a word. @return 0 if there is nothing to say */
static const uint8_t *legion_state(const online_battle_legion *legion)
{
    if (legion->alive <= 0) {
        return 0;
    }
    return legion->is_retreating ? translation_for(TR_ONLINE_LEGION_RETREATING) :
        legion->can_rally ? translation_for(TR_ONLINE_LEGION_RALLYING) :
        legion->is_broken ? translation_for(TR_ONLINE_LEGION_BROKEN) :
        legion->is_fighting ? translation_for(TR_ONLINE_LEGION_FIGHTING) :
        legion->is_under_fire ? translation_for(TR_ONLINE_LEGION_UNDER_FIRE) : 0;
}

int war_view_layout_legion_row(const online_battle_legion *legion, int x, int y, int width, int is_selected)
{
    int state = ui_area(ui_name("legion", legion->number), x, y, width, WAR_LEGION_ROW_HEIGHT - 3);
    int is_gone = legion->alive <= 0;
    ui_fill(x, y, width, WAR_LEGION_ROW_HEIGHT - 3, is_selected ? 0xff7a3018 : is_gone ? 0xff30281e : 0xff2c2114);
    if (is_selected || (ui_is_drawing() && (state & UI_HOVERED))) {
        ui_frame(x, y, width, WAR_LEGION_ROW_HEIGHT - 3, is_selected ? COLOR_FONT_YELLOW : COLOR_WHITE);
    }
    if (legion->ally_city) {
        ui_fill(x + 1, y + 1, 3, WAR_LEGION_ROW_HEIGHT - 5, is_gone ? 0xff5a4a38 : COLOR_ALLY);
    }
    ui_image_in(legion->image_id, x + 4, y + 3, 28, 28);
    const uint8_t *soldiers = online_text(TR_ONLINE_SOLDIERS_OF, online_text_number(legion->alive),
        online_text_number(legion->initial), 0);
    const uint8_t *legion_does = legion_state(legion);
    const uint8_t *name = online_text_legion(legion->name_group, legion->name_id);
    if (legion->ally_city) {
        name = online_text(TR_ONLINE_HELP_LEGION_OF, name, online_empire_city_name(legion->ally_city), 0);
    }
    if (legion_does || (legion->ally_city && !is_gone)) {
        ui_text(online_text_number(legion->alive), x + 36, y + 6, FONT_NORMAL_WHITE, 0);
        ui_text_fit(legion_does ? legion_does : online_empire_city_name(legion->ally_city), x + 58, y + 6, width - 60,
            FONT_NORMAL_PLAIN, legion->is_broken || legion->is_retreating ? UI_COLOR_ALERT : UI_COLOR_DIM);
    } else {
        ui_text_fit(soldiers, x + 36, y + 6, width - 40, is_gone ? FONT_NORMAL_PLAIN : FONT_NORMAL_WHITE,
            is_gone ? 0xff9a8f80 : 0);
    }
    ui_bar(x + 36, y + 22, width - 42, 7, is_gone ? 0 : legion->morale, morale_color(legion->morale));
    ui_tooltip(x, y, width, WAR_LEGION_ROW_HEIGHT - 3, online_text(TR_ONLINE_LEGION_TOOLTIP, name,
        soldiers, online_text_number(legion->morale)));
    return state & UI_CLICKED ? 1 : 0;
}

void war_view_draw_banner(const online_battle_legion *legion, int is_enemy, int is_selected)
{
    int x, y;
    if (!ui_is_drawing() || legion->alive <= 0 || !tile_to_pixels(legion->x, legion->y, &x, &y) ||
        is_far_from_map(x, y)) {
        return;
    }
    clip_to_map();
    int left = x - BANNER_WIDTH / 2;
    int top = y - BANNER_HEIGHT - 46 * 100 / city_view_get_scale();
    color_t color = is_enemy ? 0xffc02a1a : is_selected ? COLOR_FONT_YELLOW :
        legion->ally_city ? COLOR_ALLY : 0xff4a78c8;
    if (legion->is_broken && !is_selected) {
        color = 0xff9a9a9a; // whoever runs is no danger now, and no help
    }
    ui_fill(left, top, BANNER_WIDTH, BANNER_HEIGHT, 0xd0201810);
    ui_frame(left, top, BANNER_WIDTH, BANNER_HEIGHT, color);
    ui_frame(left + 1, top + 1, BANNER_WIDTH - 2, BANNER_HEIGHT - 2, color);
    ui_image_in(legion->image_id, left + 3, top + 3, 24, 22);
    text_draw_number(legion->alive, 0, "", left + 30, top + 8, FONT_NORMAL_WHITE, 0);
    ui_bar(left + 3, top + BANNER_HEIGHT - 8, BANNER_WIDTH - 6, 5, legion->morale, morale_color(legion->morale));
    graphics_draw_line(x, x, top + BANNER_HEIGHT, y - 8, color);
    graphics_reset_clip_rectangle();
}

void war_view_draw_area(int x, int y, int radius, color_t color)
{
    int center_x, center_y;
    if (!ui_is_drawing() || !tile_to_pixels(x, y, &center_x, &center_y)) {
        return;
    }
    clip_to_map();
    int half_width = (2 * radius + 1) * TILE_WIDTH / 2 * 100 / city_view_get_scale();
    int half_height = half_width / 2;
    for (int i = 0; i < 2; i++) {
        graphics_draw_line(center_x - half_width, center_x, center_y + i, center_y - half_height + i, color);
        graphics_draw_line(center_x, center_x + half_width, center_y - half_height + i, center_y + i, color);
        graphics_draw_line(center_x + half_width, center_x, center_y + i, center_y + half_height + i, color);
        graphics_draw_line(center_x, center_x - half_width, center_y + half_height + i, center_y + i, color);
    }
    graphics_reset_clip_rectangle();
}

static void draw_label(int left, int top, int width, const uint8_t *text, color_t color)
{
    ui_fill(left, top, width, 20, 0xe0201810);
    ui_frame(left, top, width, 20, color);
    text_draw(text, left + 6, top + 5, FONT_NORMAL_WHITE, 0);
}

void war_view_draw_flag(int x, int y, const uint8_t *text, color_t color)
{
    int pixel_x, pixel_y;
    if (!ui_is_drawing() || !tile_to_pixels(x, y, &pixel_x, &pixel_y) || is_far_from_map(pixel_x, pixel_y)) {
        return;
    }
    clip_to_map();
    int top = pixel_y - 44;
    ui_fill(pixel_x - 1, top, 2, 44, COLOR_BLACK);
    draw_label(pixel_x, top, text_get_width(text, FONT_NORMAL_WHITE) + 12, text, color);
    graphics_reset_clip_rectangle();
}

void war_view_draw_label_below(int x, int y, const uint8_t *text, color_t color)
{
    int pixel_x, pixel_y;
    if (!ui_is_drawing() || !tile_to_pixels(x, y, &pixel_x, &pixel_y) || is_far_from_map(pixel_x, pixel_y)) {
        return;
    }
    clip_to_map();
    int width = text_get_width(text, FONT_NORMAL_WHITE) + 12;
    ui_fill(pixel_x - 1, pixel_y, 2, 24, color);
    draw_label(pixel_x - width / 2, pixel_y + 24, width, text, color);
    graphics_reset_clip_rectangle();
}

void war_view_mark_order(int x, int y)
{
    data.order.x = x;
    data.order.y = y;
    data.order.since = time_get_millis();
    data.order.is_active = 1;
}

void war_view_draw_order_mark(void)
{
    if (!data.order.is_active) {
        return;
    }
    time_millis age = time_get_millis() - data.order.since;
    if (age > ORDER_MARK_MILLIS) {
        data.order.is_active = 0;
        return;
    }
    war_view_draw_area(data.order.x, data.order.y, age / 150 % 2, COLOR_FONT_YELLOW);
}

int war_view_layout_formations(const online_battle_legion *legion, int current, int x, int y, int width,
    const uint8_t *why_not)
{
    // the images show the lines as they are seen, and they turn with the camera
    int is_turned = city_view_orientation() == DIR_2_RIGHT || city_view_orientation() == DIR_6_LEFT;
    static const struct {
        int layout;
        int image;
        int turned_image;
        translation_key name;
    } formations[] = {
        { FORMATION_COLUMN, 0, 0, TR_ONLINE_FORMATION_COLUMN },
        { FORMATION_DOUBLE_LINE_1, 2, 3, TR_ONLINE_FORMATION_DOUBLE_LINE },
        { FORMATION_DOUBLE_LINE_2, 3, 2, TR_ONLINE_FORMATION_DOUBLE_LINE },
        { FORMATION_SINGLE_LINE_1, 5, 6, TR_ONLINE_FORMATION_SINGLE_LINE },
        { FORMATION_SINGLE_LINE_2, 6, 5, TR_ONLINE_FORMATION_SINGLE_LINE },
        { FORMATION_MOP_UP, 4, 4, TR_ONLINE_FORMATION_MOP_UP }
    };
    int clicked = -1;
    int num_shown = 0;
    int per_row = width / FORMATION_IMAGE_SIZE;
    for (int i = 0; i < (int) (sizeof(formations) / sizeof(formations[0])); i++) {
        int layout = formations[i].layout;
        if (!online_battle_info_can_use_layout(legion->formation_id, layout)) {
            continue;
        }
        int left = x + num_shown % per_row * FORMATION_IMAGE_SIZE;
        int top = y + num_shown / per_row * FORMATION_IMAGE_SIZE;
        if (ui_button_unless(ui_name("formation", layout), left, top, FORMATION_IMAGE_SIZE - 2,
            FORMATION_IMAGE_SIZE - 2, 0, UI_FILLED | (current == layout ? UI_SELECTED : 0), why_not)) {
            clicked = layout;
        }
        ui_image_in(image_group(GROUP_FORT_FORMATIONS) +
            (is_turned ? formations[i].turned_image : formations[i].image), left + 3, top + 3,
            FORMATION_IMAGE_SIZE - 8, FORMATION_IMAGE_SIZE - 8);
        if (!why_not) {
            ui_tooltip(left, top, FORMATION_IMAGE_SIZE - 2, FORMATION_IMAGE_SIZE - 2,
                translation_for(formations[i].name));
        }
        num_shown++;
    }
    return clicked;
}

/* ---- The mouse over the map ---- */

int war_view_handle_map_input(const mouse *m, const hotkeys *h, map_tile *tile, int *is_right_clicked)
{
    *is_right_clicked = 0;
    memset(tile, 0, sizeof(map_tile));
    if (!ui_input_was_used() && widget_minimap_handle_mouse(m)) {
        return 0;
    }
    pixel_offset delta;
    if (scroll_get_delta(m, &delta, SCROLL_TYPE_CITY)) {
        city_view_scroll(delta.x, delta.y);
        sound_city_decay_views();
    }
    view_tile view;
    int is_over_map = !ui_input_was_used() && city_view_pixels_to_view_tile(m->x, m->y, &view);
    if (is_over_map) {
        tile->grid_offset = city_view_tile_to_grid_offset(&view);
        tile->x = map_grid_offset_to_x(tile->grid_offset);
        tile->y = map_grid_offset_to_y(tile->grid_offset);
        zoom_map(m, h, city_view_get_scale());
        if (m->right.went_down) {
            scroll_drag_start(0);
        }
    }
    if (m->right.went_up) {
        int was_dragging = scroll_drag_end();
        *is_right_clicked = is_over_map && !was_dragging;
    }
    return is_over_map && tile->grid_offset > 0 && m->left.went_up;
}
