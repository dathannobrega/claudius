#include "war_view.h"

#include "city/view.h"
#include "core/calc.h"
#include "core/image_group.h"
#include "core/string.h"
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
#include "online/client/battle_orders.h"
#include "online/client/driver.h"
#include "online/client/empire.h"
#include "online/client/formation_effects.h"
#include "online/client/session.h"
#include "online/client/text.h"
#include "sound/city.h"
#include "widget/city/city.h"
#include "widget/minimap.h"
#include "widget/sidebar/common.h"
#include "window/online/menu.h"
#include "window/online/ui.h"

#include <stdlib.h>
#include <string.h>

#define MINIMAP_Y 59
#define MINIMAP_MILLIS 500
#define ORDER_MARK_MILLIS 900
#define REFUSAL_MARK_MILLIS 1800
#define BANNER_WIDTH 58
#define BANNER_HEIGHT 34
#define TILE_WIDTH 60
#define TILE_HEIGHT 30
#define MAX_CACHED_TILES 64
#define FORMATION_IMAGE_SIZE 46
#define COLOR_ALLY 0xff40a860
#define COLOR_OWN 0xff4a78c8
#define COLOR_ENEMY 0xffc02a1a
#define ADD_BOX_WIDTH 26
/** Of the normal fonts, with the 5 pixels until the next line */
#define TEXT_LINE_HEIGHT 16
#define PARAGRAPH_GAP 4
#define NUMBER_WIDTH 22
#define CHOSEN_WIDTH 600
#define CHOSEN_HEIGHT 44
/** The sign of the connection is below */
#define CHOSEN_MARGIN 30
/** In pixels. A click with a hand that is not quiet is still a click */
#define MIN_BOX_SIZE 8
#define MAX_SOLDIERS 16
#define MILLIS_WITHOUT_HELP 8000
/** Rows of tiles, of which there are two in the height of one */
#define CURSOR_PAGE 12
#define CURSOR_MARGIN 70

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
        int is_refused;
    } order;
    struct {
        int orientation;
        int is_known;
        map_point x;
        map_point y;
    } step;
    map_point cursor;               /**< Tile of the keyboard, 0 0 if it was not used yet */
    time_millis cursor_used_at;
    struct {
        int is_pressed;             /**< The button went down over the map */
        int is_open;
        map_point start;            /**< In pixels of the whole map, which may move under it */
        map_point end;
    } box;
} data;

void war_view_open(void)
{
    data.is_minimap_ready = 0;
    data.order.is_active = 0;
    data.step.is_known = 0;
    data.cursor.x = data.cursor.y = 0;
    memset(&data.box, 0, sizeof(data.box));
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

int war_view_panel_bottom(void)
{
    return screen_height() - WAR_BUTTON_HEIGHT - 8;
}

#ifdef ONLINE_UI_SCRIPT
static void (*on_long_text)(const uint8_t *text, int missing_height);

void war_view_watch_long_texts(void (*callback)(const uint8_t *text, int missing_height))
{
    on_long_text = callback;
}
#endif

int war_view_paragraphs_height(const war_paragraph *paragraphs, int count, int width)
{
    int height = 0;
    for (int i = 0; i < count; i++) {
        int largest_width;
        height += PARAGRAPH_GAP + TEXT_LINE_HEIGHT *
            text_measure_multiline(paragraphs[i].text, width, paragraphs[i].font, &largest_width);
    }
    return height;
}

void war_view_layout_paragraphs(const war_paragraph *paragraphs, int count, int x, int y, int width)
{
    for (int i = 0; i < count; i++) {
        const war_paragraph *now = &paragraphs[i];
        ui_text_lines(now->text, x, y, width, now->font, now->color);
        y += war_view_paragraphs_height(now, 1, width);
#ifdef ONLINE_UI_SCRIPT
        int end = y - PARAGRAPH_GAP - (TEXT_LINE_HEIGHT - 11);
        if (on_long_text && ui_is_drawing() && end > war_view_panel_bottom()) {
            on_long_text(now->text, end - war_view_panel_bottom());
        }
#endif
    }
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

/** Where the next tile is in both directions of the map, in pixels at a scale of 100. It turns with the camera */
static void find_steps(void)
{
    if (data.step.is_known && data.step.orientation == city_view_orientation()) {
        return;
    }
    int x = map_grid_width() / 2;
    int y = map_grid_height() / 2;
    view_tile tiles[] = { find_view_tile(map_grid_offset(x, y)), find_view_tile(map_grid_offset(x + 1, y)),
        find_view_tile(map_grid_offset(x, y + 1)) };
    map_point pixels[3];
    for (int i = 0; i < 3; i++) {
        pixels[i].x = tiles[i].x * TILE_WIDTH - (tiles[i].y & 1 ? TILE_WIDTH / 2 : 0);
        pixels[i].y = tiles[i].y * TILE_HEIGHT / 2;
    }
    data.step.x.x = pixels[1].x - pixels[0].x;
    data.step.x.y = pixels[1].y - pixels[0].y;
    data.step.y.x = pixels[2].x - pixels[0].x;
    data.step.y.y = pixels[2].y - pixels[0].y;
    data.step.orientation = city_view_orientation();
    data.step.is_known = 1;
}

/** @param dx Tiles of the map. @return pixels at a scale of 100 */
static map_point step_to_pixels(int dx, int dy)
{
    find_steps();
    map_point pixels = { dx * data.step.x.x + dy * data.step.y.x, dx * data.step.x.y + dy * data.step.y.y };
    return pixels;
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
    return morale >= 60 ? 0xff3f9f3f : morale > ONLINE_BREAKING_MORALE ? 0xffd9a520 : 0xffc02a1a;
}

/** With a notch where the legion breaks: what is left of courage is what is beyond it */
static void draw_morale(int x, int y, int width, int height, const online_battle_legion *legion)
{
    ui_bar(x, y, width, height, legion->alive > 0 ? legion->morale : 0, morale_color(legion->morale));
    if (legion->alive > 0) {
        int notch = x + 1 + (width - 2) * ONLINE_BREAKING_MORALE / 100;
        ui_fill(notch - 1, y - 1, 3, height + 2, COLOR_BLACK);
        ui_fill(notch, y - 1, 1, height + 2, COLOR_WHITE);
    }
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
        legion->is_fighting && legion->num_fighting ? online_text(TR_ONLINE_LEGION_FIGHTING_COUNT,
            online_text_number(legion->num_fighting), 0, 0) :
        legion->is_fighting ? translation_for(TR_ONLINE_LEGION_FIGHTING) :
        legion->is_under_fire ? translation_for(TR_ONLINE_LEGION_UNDER_FIRE) : 0;
}

static void append(uint8_t *text, int size, const uint8_t *more, char separator)
{
    int length = string_length(text);
    if (length && length < size - 2) {
        text[length++] = (uint8_t) separator;
    }
    string_copy(more, text + length, size - length);
}

/** As in "9 of 16 still fighting. On the way: 5. In place: 2." */
static const uint8_t *soldiers_do(const online_battle_legion *legions, int count)
{
    static uint8_t text[ONLINE_TEXT_SIZE];
    int alive = 0, fighting = 0, marching = 0, in_place = 0, looking = 0, running = 0;
    for (int i = 0; i < count; i++) {
        const online_battle_legion *legion = &legions[i];
        int others = legion->alive - legion->num_fighting - legion->num_marching - legion->num_in_place;
        alive += legion->alive;
        fighting += legion->num_fighting;
        marching += legion->num_marching;
        in_place += legion->num_in_place;
        if (legion->is_broken || legion->is_retreating) {
            running += others;
        } else if (legion->layout == FORMATION_MOP_UP) {
            looking += others;
        }
    }
    text[0] = 0;
    if (fighting) {
        append(text, ONLINE_TEXT_SIZE, online_text(TR_ONLINE_SOLDIERS_FIGHTING, online_text_number(fighting),
            online_text_number(alive), 0), ' ');
    }
    const struct {
        int number;
        translation_key key;
    } others[] = {
        { marching, TR_ONLINE_SOLDIERS_MARCHING },
        { in_place, TR_ONLINE_SOLDIERS_IN_PLACE },
        { looking, TR_ONLINE_SOLDIERS_LOOKING },
        { running, TR_ONLINE_SOLDIERS_RUNNING },
        { alive - fighting - marching - in_place - looking - running, TR_ONLINE_SOLDIERS_WAITING }
    };
    for (int i = 0; i < (int) (sizeof(others) / sizeof(others[0])); i++) {
        if (others[i].number > 0) {
            append(text, ONLINE_TEXT_SIZE, online_text(others[i].key, online_text_number(others[i].number), 0, 0), ' ');
        }
    }
    if (count == 1 && legions[0].holds_place) {
        append(text, ONLINE_TEXT_SIZE, translation_for(TR_ONLINE_LEGION_HOLDS_PLACE), ' ');
    }
    return text;
}

/** In pixels at a scale of 100, 0 0 if every soldier looks wherever he likes */
static map_point facing_of(const online_battle_legion *legion)
{
    static const map_point steps[] = { {0, -1}, {1, -1}, {1, 0}, {1, 1}, {0, 1}, {-1, 1}, {-1, 0}, {-1, -1} };
    if (legion->alive <= 0 || legion->direction < 0 || legion->is_broken || legion->is_retreating) {
        map_point nowhere = { 0, 0 };
        return nowhere;
    }
    return step_to_pixels(steps[legion->direction].x, steps[legion->direction].y);
}

/** As the player sees it. @return 0 if it looks nowhere */
static const uint8_t *facing_text(const online_battle_legion *legion)
{
    static const translation_key names[3][3] = {
        { TR_ONLINE_LOOKS_UP_LEFT, TR_ONLINE_LOOKS_UP, TR_ONLINE_LOOKS_UP_RIGHT },
        { TR_ONLINE_LOOKS_LEFT, 0, TR_ONLINE_LOOKS_RIGHT },
        { TR_ONLINE_LOOKS_DOWN_LEFT, TR_ONLINE_LOOKS_DOWN, TR_ONLINE_LOOKS_DOWN_RIGHT }
    };
    map_point way = facing_of(legion);
    int column = way.x < 0 ? 0 : way.x > 0 ? 2 : 1;
    int row = way.y < 0 ? 0 : way.y > 0 ? 2 : 1;
    return column == 1 && row == 1 ? 0 : translation_for(names[row][column]);
}

static const uint8_t *name_of(const online_battle_legion *legion)
{
    const uint8_t *name = online_text_legion(legion->name_group, legion->name_id);
    return legion->ally_city ? online_text(TR_ONLINE_HELP_LEGION_OF, name, online_empire_city_name(legion->ally_city), 0) :
        name;
}

static const uint8_t *soldiers_of(const online_battle_legion *legion)
{
    return online_text(TR_ONLINE_SOLDIERS_OF, online_text_number(legion->alive), online_text_number(legion->initial), 0);
}

/** All that is known about the legion */
static const uint8_t *legion_tooltip(const online_battle_legion *legion)
{
    static uint8_t text[ONLINE_TEXT_SIZE];
    text[0] = 0;
    append(text, ONLINE_TEXT_SIZE, online_text(TR_ONLINE_LEGION_TOOLTIP, name_of(legion), soldiers_of(legion), 0), ' ');
    if (legion->alive <= 0) {
        return text;
    }
    append(text, ONLINE_TEXT_SIZE, online_text(TR_ONLINE_MORALE_BREAKS, online_text_number(legion->morale),
        online_text_number(ONLINE_BREAKING_MORALE), 0), '\n');
    append(text, ONLINE_TEXT_SIZE, soldiers_do(legion, 1), '\n');
    const uint8_t *facing = facing_text(legion);
    if (facing) {
        append(text, ONLINE_TEXT_SIZE, facing, '\n');
    }
    return text;
}

/** Beside the row and as tall as it: so the arrows go from row to row, and from box to box. @return 1 if it was clicked */
static int layout_add_box(const online_battle_legion *legion, int x, int y, int height, int is_selected)
{
    int state = ui_area(ui_name("add legion", legion->number), x, y, ADD_BOX_WIDTH, height);
    int left = x + 7;
    int top = y + height - 17;
    ui_fill(left, top, 14, 14, 0xff1c140c);
    ui_frame(left, top, 14, 14, ui_is_drawing() && (state & UI_HOVERED) ? COLOR_WHITE : UI_COLOR_DIM);
    if (is_selected && ui_is_drawing()) {
        for (int i = 0; i < 2; i++) {
            graphics_draw_line(left + 3, left + 6, top + 6 + i, top + 9 + i, COLOR_FONT_YELLOW);
            graphics_draw_line(left + 6, left + 11, top + 9 + i, top + 4 + i, COLOR_FONT_YELLOW);
        }
    }
    ui_tooltip(x, y, ADD_BOX_WIDTH, height, translation_for(is_selected ? TR_ONLINE_TAKE_LEGION_OUT :
        TR_ONLINE_ADD_LEGION));
    return state & UI_CLICKED ? 1 : 0;
}

/** Beside the number of soldiers, or in its place where a scrollbar leaves less room: the standards on the map have it too */
static void layout_state(const online_battle_legion *legion, const uint8_t *state, int x, int y, int width)
{
    int is_beside = ui_text_width(state, FONT_NORMAL_PLAIN) <= width - NUMBER_WIDTH;
    if (is_beside) {
        ui_text(online_text_number(legion->alive), x, y, FONT_NORMAL_WHITE, 0);
        x += NUMBER_WIDTH;
        width -= NUMBER_WIDTH;
    } else if (!legion->is_broken && !legion->is_retreating && legion->is_fighting &&
        ui_text_width(state, FONT_NORMAL_PLAIN) > width) {
        state = translation_for(TR_ONLINE_LEGION_FIGHTING); // half of a number would be another number
    }
    ui_text_fit(state, x, y, width, FONT_NORMAL_PLAIN,
        legion->is_broken || legion->is_retreating ? UI_COLOR_ALERT : UI_COLOR_DIM);
}

int war_view_layout_legion_row(const online_battle_legion *legion, int x, int y, int width, int flags)
{
    int is_selected = flags & WAR_ROW_SELECTED;
    int has_box = (flags & WAR_ROW_HAS_BOX) && legion->alive > 0;
    int height = WAR_LEGION_ROW_HEIGHT - 3;
    int state = ui_area(ui_name("legion", legion->number), x, y, has_box ? width - ADD_BOX_WIDTH : width, height);
    if (is_selected) {
        ui_mark_selected();
    }
    int is_gone = legion->alive <= 0;
    ui_fill(x, y, width, height, is_selected ? 0xff7a3018 : is_gone ? 0xff30281e : 0xff2c2114);
    if (is_selected || (ui_is_drawing() && (state & UI_HOVERED))) {
        ui_frame(x, y, width, height, is_selected ? COLOR_FONT_YELLOW : COLOR_WHITE);
    }
    if (legion->ally_city) {
        ui_fill(x + 1, y + 1, 3, height - 2, is_gone ? 0xff5a4a38 : COLOR_ALLY);
    }
    ui_image_in(legion->image_id, x + 4, y + 3, 28, 28);
    const uint8_t *legion_does = legion_state(legion);
    if (legion_does) {
        layout_state(legion, legion_does, x + 36, y + 6, width - 37);
    } else if (legion->ally_city && !is_gone) {
        ui_text(online_text_number(legion->alive), x + 36, y + 6, FONT_NORMAL_WHITE, 0);
        ui_text_fit(online_empire_city_name(legion->ally_city), x + 36 + NUMBER_WIDTH, y + 6, width - 37 - NUMBER_WIDTH,
            FONT_NORMAL_PLAIN, UI_COLOR_DIM);
    } else {
        ui_text_fit(soldiers_of(legion), x + 36, y + 6, width - 40, is_gone ? FONT_NORMAL_PLAIN : FONT_NORMAL_WHITE,
            is_gone ? 0xff9a8f80 : 0);
    }
    draw_morale(x + 36, y + 22, width - 42 - (has_box ? ADD_BOX_WIDTH - 4 : 0), 7, legion);
    ui_tooltip(x, y, width, height, legion_tooltip(legion));
    if (has_box && layout_add_box(legion, x + width - ADD_BOX_WIDTH, y, height, is_selected)) {
        return WAR_ROW_BOX_CLICKED;
    }
    return state & UI_CLICKED ? WAR_ROW_CLICKED : 0;
}

static color_t color_of(const online_battle_legion *legion, int is_enemy, int is_selected)
{
    return legion->is_broken && !is_selected ? 0xff9a9a9a : // whoever runs is no danger now, and no help
        is_enemy ? COLOR_ENEMY : is_selected ? COLOR_FONT_YELLOW : legion->ally_city ? COLOR_ALLY : COLOR_OWN;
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
    color_t color = color_of(legion, is_enemy, is_selected);
    ui_fill(left, top, BANNER_WIDTH, BANNER_HEIGHT, 0xd0201810);
    ui_frame(left, top, BANNER_WIDTH, BANNER_HEIGHT, color);
    ui_frame(left + 1, top + 1, BANNER_WIDTH - 2, BANNER_HEIGHT - 2, color);
    ui_image_in(legion->image_id, left + 3, top + 3, 24, 22);
    text_draw_number(legion->alive, 0, "", left + 30, top + 8, FONT_NORMAL_WHITE, 0);
    draw_morale(left + 3, top + BANNER_HEIGHT - 8, BANNER_WIDTH - 6, 5, legion);
    graphics_draw_line(x, x, top + BANNER_HEIGHT, y - 8, color);
    graphics_reset_clip_rectangle();
}

/** Dark around, to be seen over any building */
static void draw_thick_line(int x_start, int y_start, int x_end, int y_end, color_t color)
{
    for (int i = 0; i < 2; i++) {
        color_t now = i ? color : COLOR_BLACK;
        int size = i ? 1 : 2;
        for (int offset = -size; offset <= size; offset++) {
            graphics_draw_line(x_start + offset, x_end + offset, y_start, y_end, now);
            graphics_draw_line(x_start, x_end, y_start + offset, y_end + offset, now);
        }
    }
}

void war_view_draw_facing(const online_battle_legion *legion, int is_enemy, int is_selected)
{
    int x, y;
    map_point way = facing_of(legion);
    if (!ui_is_drawing() || (!way.x && !way.y) || !tile_to_pixels(legion->x, legion->y, &x, &y) ||
        is_far_from_map(x, y)) {
        return;
    }
    clip_to_map();
    // as long in any direction: 30 to the side and 15 down is one tile, and so are 60 to the side or 30 down
    int scale = city_view_get_scale();
    int is_diagonal = !way.x || !way.y;
    int length = is_selected ? 26 : 20;
    int end_x = x + way.x * length / (is_diagonal ? 20 : 10) * 100 / scale;
    int end_y = y + way.y * length / (is_diagonal ? 20 : 10) * 100 / scale;
    int back_x = (end_x - x) / 3;
    int back_y = (end_y - y) / 3;
    color_t color = color_of(legion, is_enemy, is_selected);
    int start_x = x + (end_x - x) / 3;
    int start_y = y + (end_y - y) / 3;
    draw_thick_line(start_x, start_y, end_x, end_y, color);
    // the ground is seen from the side, so that what goes across it is half as high
    draw_thick_line(end_x, end_y, end_x - back_x - back_y, end_y - back_y + back_x / 4, color);
    draw_thick_line(end_x, end_y, end_x - back_x + back_y, end_y - back_y - back_x / 4, color);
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
    text_draw(text ? text : string_from_ascii(""), left + 6, top + 5, FONT_NORMAL_WHITE, 0);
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

/** From the legion to its place, in dashes: a line would look like something of the city */
static void draw_way(int x_start, int y_start, int x_end, int y_end, color_t color)
{
    int width = x_end - x_start;
    int height = y_end - y_start;
    int length = abs(width) + abs(height);
    for (int at = 0; at < length; at += 18) {
        int to = at + 9 > length ? length : at + 9;
        int x = x_start + width * at / length;
        int y = y_start + height * at / length;
        if (is_far_from_map(x, y)) {
            continue;
        }
        graphics_draw_line(x + 1, x_start + width * to / length + 1, y + 1, y_start + height * to / length + 1,
            COLOR_BLACK);
        graphics_draw_line(x, x_start + width * to / length, y, y_start + height * to / length, color);
    }
}

void war_view_draw_order(const online_battle_legion *legion, const online_battle_order *order)
{
    int x, y, legion_x, legion_y;
    if (!ui_is_drawing() || !tile_to_pixels(order->x, order->y, &x, &y) ||
        !tile_to_pixels(legion->x, legion->y, &legion_x, &legion_y)) {
        return;
    }
    // until the city has taken the order nothing is sure, and nothing is counted
    color_t color = order->state == ONLINE_ORDER_SENT ? 0xffb8b8b8 : order->state == ONLINE_ORDER_DONE ? 0xff60d060 :
        COLOR_FONT_YELLOW;
    clip_to_map();
    if (order->state != ONLINE_ORDER_DONE) {
        draw_way(legion_x, legion_y, x, y, color);
    }
    graphics_reset_clip_rectangle();
    war_view_draw_area(order->x, order->y, 0, color);
    if (is_far_from_map(x, y)) {
        return;
    }
    const uint8_t *text = order->state == ONLINE_ORDER_SENT ? string_from_ascii("...") :
        online_text(TR_ONLINE_SOLDIERS_ARRIVED, online_text_number(legion->num_in_place),
            online_text_number(legion->alive), 0);
    clip_to_map();
    int width = text_get_width(text, FONT_NORMAL_WHITE) + 34;
    ui_fill(x - 1, y, 2, 20, color);
    draw_label(x - width / 2, y + 20, width, 0, color);
    ui_image_in(legion->image_id, x - width / 2 + 3, y + 21, 22, 18);
    text_draw(text, x - width / 2 + 28, y + 25, FONT_NORMAL_WHITE, 0);
    graphics_reset_clip_rectangle();
}

static void mark_tile(int x, int y, int is_refused)
{
    data.order.x = x;
    data.order.y = y;
    data.order.since = time_get_millis();
    data.order.is_active = 1;
    data.order.is_refused = is_refused;
}

void war_view_mark_order(int x, int y)
{
    mark_tile(x, y, 0);
}

void war_view_mark_refusal(int x, int y)
{
    mark_tile(x, y, 1);
}

static void draw_cross(int x, int y)
{
    int pixel_x, pixel_y;
    if (!ui_is_drawing() || !tile_to_pixels(x, y, &pixel_x, &pixel_y)) {
        return;
    }
    clip_to_map();
    draw_thick_line(pixel_x - 14, pixel_y - 9, pixel_x + 14, pixel_y + 9, 0xffff5040);
    draw_thick_line(pixel_x - 14, pixel_y + 9, pixel_x + 14, pixel_y - 9, 0xffff5040);
    graphics_reset_clip_rectangle();
}

void war_view_draw_order_mark(void)
{
    if (!data.order.is_active) {
        return;
    }
    time_millis age = time_get_millis() - data.order.since;
    if (age > (data.order.is_refused ? REFUSAL_MARK_MILLIS : ORDER_MARK_MILLIS)) {
        data.order.is_active = 0;
        return;
    }
    if (data.order.is_refused) {
        draw_cross(data.order.x, data.order.y);
    } else {
        war_view_draw_area(data.order.x, data.order.y, age / 150 % 2, COLOR_FONT_YELLOW);
    }
}

void war_view_layout_chosen(const online_battle_legion *legions, int count)
{
    if (!count || online_session_is_reconnecting() || online_driver_is_catching_up()) {
        return; // then that is what matters, and it is told there
    }
    int view_x, view_y, view_width, view_height;
    city_view_get_viewport(&view_x, &view_y, &view_width, &view_height);
    int width = view_width - 16 < CHOSEN_WIDTH ? view_width - 16 : CHOSEN_WIDTH;
    int x = view_x + (view_width - width) / 2;
    int morale = 100;
    int alive = 0;
    int num_sent = 0;
    for (int i = 0; i < count; i++) {
        online_battle_order order;
        morale = legions[i].morale < morale ? legions[i].morale : morale;
        alive += legions[i].alive;
        num_sent += online_battle_orders_get(legions[i].formation_id, &order) && order.state == ONLINE_ORDER_SENT;
    }
    uint8_t title[ONLINE_TEXT_SIZE];
    title[0] = 0;
    if (count == 1) {
        append(title, ONLINE_TEXT_SIZE, online_text(TR_ONLINE_LEGION_AND_SOLDIERS, name_of(legions),
            soldiers_of(legions), 0), ' ');
    } else {
        append(title, ONLINE_TEXT_SIZE, online_text(TR_ONLINE_LEGIONS_CHOSEN, online_text_number(count),
            online_text_number(alive), 0), ' ');
    }
    const uint8_t *courage = online_text(count == 1 ? TR_ONLINE_MORALE_BREAKS : TR_ONLINE_LOWEST_MORALE_BREAKS,
        online_text_number(morale), online_text_number(ONLINE_BREAKING_MORALE), 0);
    uint8_t doing[ONLINE_TEXT_SIZE];
    doing[0] = 0;
    if (num_sent) {
        append(doing, ONLINE_TEXT_SIZE, translation_for(TR_ONLINE_ORDER_SENT), ' ');
    }
    append(doing, ONLINE_TEXT_SIZE, soldiers_do(legions, count), ' ');
    int largest_width;
    int num_lines = text_measure_multiline(doing, width - 24, FONT_NORMAL_PLAIN, &largest_width);
    int height = CHOSEN_HEIGHT + (num_lines - 1) * TEXT_LINE_HEIGHT;
    int y = view_y + view_height - CHOSEN_MARGIN - height;
    ui_glass(x, y, width, height);
    ui_glass(x, y, width, height);
    int right_width = ui_text_width(courage, FONT_NORMAL_PLAIN);
    // where there is room for it. The arrow says it too, and the tooltip in the list
    const uint8_t *facing = count == 1 ? facing_text(legions) : 0;
    int facing_width = facing ? ui_text_width(facing, FONT_NORMAL_PLAIN) : 0;
    int title_width = ui_text_width(title, FONT_NORMAL_WHITE);
    if (facing && title_width + facing_width + right_width + 48 <= width) {
        ui_text(facing, x + 12 + title_width + 8, y + 9, FONT_NORMAL_PLAIN, UI_COLOR_DIM);
    } else if (facing && ui_text_width(doing, FONT_NORMAL_PLAIN) + facing_width + 40 <= width) {
        ui_text_right(facing, x + width - 12 - facing_width - 4, y + 27, facing_width + 4, FONT_NORMAL_PLAIN,
            UI_COLOR_DIM);
    }
    int is_low = morale <= ONLINE_BREAKING_MORALE;
    ui_text_right(courage, x + width - 12 - right_width - 4, y + 9, right_width + 4, FONT_NORMAL_PLAIN,
        is_low ? UI_COLOR_ALERT : UI_COLOR_DIM);
    ui_text_fit(title, x + 12, y + 9, width - 36 - right_width, FONT_NORMAL_WHITE, 0);
    ui_text_lines(doing, x + 12, y + 27, width - 24, FONT_NORMAL_PLAIN, UI_COLOR_DIM);
}

/* ---- Formations ---- */

/** What the simulation adds up for each blow, see formation_effects.h */
static void append_effect(uint8_t *text, int size, const online_battle_legion *legion, int layout)
{
    online_formation_effect effect;
    online_formation_effect_get(legion->figure_type, layout, &effect);
    append(text, size, online_text(TR_ONLINE_FORMATION_STANDING, online_text_number(effect.standing_attack),
        online_text_number(effect.standing_defence), 0), '\n');
    if (effect.turned_defence != effect.standing_defence) {
        append(text, size, online_text(TR_ONLINE_FORMATION_TURNED, online_text_number(effect.turned_defence), 0, 0),
            '\n');
    }
    append(text, size, online_text(TR_ONLINE_FORMATION_MARCHING, online_text_number(effect.attack),
        online_text_number(effect.defence), 0), '\n');
    if (effect.charge_bonus) {
        append(text, size, online_text(TR_ONLINE_FORMATION_CHARGING, online_text_number(effect.charge_bonus), 0, 0),
            '\n');
    }
    if (effect.is_shield_wall) {
        append(text, size, translation_for(TR_ONLINE_FORMATION_SHIELDS), '\n');
    }
    if (effect.missile_defence != effect.usual_missile_defence) {
        append(text, size, online_text(TR_ONLINE_FORMATION_MISSILES, online_text_number(effect.missile_defence),
            online_text_number(effect.usual_missile_defence), 0), '\n');
    }
    if (effect.javelin_range) {
        append(text, size, online_text(TR_ONLINE_FORMATION_THROWS, online_text_number(effect.javelin_range), 0, 0),
            '\n');
    }
}

static const uint8_t *formation_tooltip(const online_battle_legion *legions, int count, int num_able, int layout,
    translation_key name)
{
    static uint8_t text[ONLINE_TEXT_SIZE];
    const online_battle_legion *first = 0;
    int is_same_type = 1;
    for (int i = 0; i < count; i++) {
        if (online_battle_info_can_use_layout(legions[i].formation_id, layout)) {
            is_same_type = is_same_type && (!first || first->figure_type == legions[i].figure_type);
            first = first ? first : &legions[i];
        }
    }
    text[0] = 0;
    append(text, ONLINE_TEXT_SIZE, translation_for(name), ' ');
    if (count > 1 && num_able < count) {
        append(text, ONLINE_TEXT_SIZE, online_text(TR_ONLINE_FORMATION_SOME, online_text_number(num_able),
            online_text_number(count), 0), '\n');
    }
    if (first && is_same_type) {
        append_effect(text, ONLINE_TEXT_SIZE, first, layout);
    } else {
        append(text, ONLINE_TEXT_SIZE, translation_for(TR_ONLINE_FORMATION_MANY_KINDS), '\n');
    }
    return text;
}

/** Nobody of them can take the formation */
static const uint8_t *why_no_formation(const online_battle_legion *legions, int count, int layout)
{
    for (int i = 0; i < count; i++) {
        if (online_formation_is_for(legions[i].figure_type, layout)) {
            return translation_for(TR_ONLINE_FORMATION_NEEDS_TRAINING);
        }
    }
    return translation_for(layout == FORMATION_COLUMN ? TR_ONLINE_FORMATION_ONLY_INFANTRY :
        TR_ONLINE_FORMATION_NOT_INFANTRY);
}

int war_view_layout_formations(const online_battle_legion *legions, int count, int x, int y, int width,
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
    int per_row = width / FORMATION_IMAGE_SIZE;
    for (int i = 0; i < (int) (sizeof(formations) / sizeof(formations[0])); i++) {
        int layout = formations[i].layout;
        int num_able = 0;
        int num_current = 0;
        for (int n = 0; n < count; n++) {
            num_able += online_battle_info_can_use_layout(legions[n].formation_id, layout) != 0;
            num_current += legions[n].layout == layout;
        }
        int left = x + i % per_row * FORMATION_IMAGE_SIZE;
        int top = y + i / per_row * FORMATION_IMAGE_SIZE;
        const uint8_t *why = why_not ? why_not : num_able ? 0 : why_no_formation(legions, count, layout);
        if (ui_button_unless(ui_name("formation", layout), left, top, FORMATION_IMAGE_SIZE - 2,
            FORMATION_IMAGE_SIZE - 2, 0, UI_FILLED | (num_current == count ? UI_SELECTED : 0), why)) {
            clicked = layout;
        }
        ui_image_in(image_group(GROUP_FORT_FORMATIONS) +
            (is_turned ? formations[i].turned_image : formations[i].image), left + 3, top + 3,
            FORMATION_IMAGE_SIZE - 8, FORMATION_IMAGE_SIZE - 8);
        if (why && ui_is_drawing()) {
            // it stays in its place, and nobody takes it for one that can be pressed
            graphics_shade_rect(left + 3, top + 3, FORMATION_IMAGE_SIZE - 8, FORMATION_IMAGE_SIZE - 8, 5);
        }
        if (!why) {
            ui_tooltip(left, top, FORMATION_IMAGE_SIZE - 2, FORMATION_IMAGE_SIZE - 2,
                formation_tooltip(legions, count, num_able, layout, formations[i].name));
        }
    }
    return clicked;
}

/* ---- The keyboard over the map ---- */

void war_view_place_cursor(int x, int y)
{
    data.cursor.x = x;
    data.cursor.y = y;
}

/** The camera goes with it, and it does not go behind what is written over the map */
static void show_cursor(void)
{
    int x, y, view_x, view_y, width, height;
    if (!tile_to_pixels(data.cursor.x, data.cursor.y, &x, &y)) {
        return;
    }
    city_view_get_viewport(&view_x, &view_y, &width, &height);
    int left = view_x + CURSOR_MARGIN;
    int right = view_x + width - CURSOR_MARGIN;
    int top = view_y + WAR_STATUS_HEIGHT + CURSOR_MARGIN;
    int bottom = view_y + height - CHOSEN_MARGIN - CHOSEN_HEIGHT - CURSOR_MARGIN;
    int dx = x < left ? x - left : x > right ? x - right : 0;
    int dy = y < top ? y - top : y > bottom ? y - bottom : 0;
    if (dx || dy) {
        city_view_scroll(dx * city_view_get_scale() / 100, dy * city_view_get_scale() / 100);
    }
}

/** @param rows Half of the height of a tile each: the next one goes to the side too, and that way all can be reached */
static void move_cursor(int columns, int rows)
{
    view_tile view = find_view_tile(map_grid_offset(data.cursor.x, data.cursor.y));
    view.x += columns;
    view.y += rows;
    if (view.x < 0 || view.x >= VIEW_X_MAX || view.y < 0 || view.y >= VIEW_Y_MAX) {
        return;
    }
    int grid_offset = city_view_tile_to_grid_offset(&view);
    if (grid_offset > 0 && map_grid_is_inside(map_grid_offset_to_x(grid_offset), map_grid_offset_to_y(grid_offset), 1)) {
        war_view_place_cursor(map_grid_offset_to_x(grid_offset), map_grid_offset_to_y(grid_offset));
    }
}

int war_view_layout_field(const map_point *home, const map_point *end, const uint8_t *help, map_tile *tile)
{
    int x, y, width, height;
    city_view_get_viewport(&x, &y, &width, &height);
    if (!data.cursor.x && !data.cursor.y) {
        data.cursor = *home;
    }
    // over a city the arrows are for the camera, but not in a group. Its middle is that of the map and of nothing else
    ui_group(x + width / 2 - 1, y + height / 2 - 1, 3, 3);
    // the help lies over the time that is left: not while the mark is being moved
    int is_moving = data.cursor_used_at && time_get_millis() - data.cursor_used_at < MILLIS_WITHOUT_HELP;
    ui_key key = ui_key_area("field", x, y, width, height, is_moving ? (const uint8_t *) "" : help);
    switch (key) {
        case UI_KEY_UP:
            move_cursor(0, -1);
            break;
        case UI_KEY_DOWN:
            move_cursor(0, 1);
            break;
        case UI_KEY_LEFT:
            move_cursor(-1, 0);
            break;
        case UI_KEY_RIGHT:
            move_cursor(1, 0);
            break;
        case UI_KEY_PAGE_UP:
            move_cursor(0, -CURSOR_PAGE);
            break;
        case UI_KEY_PAGE_DOWN:
            move_cursor(0, CURSOR_PAGE);
            break;
        case UI_KEY_HOME:
            data.cursor = *home;
            break;
        case UI_KEY_END:
            data.cursor = *end;
            break;
        default:
            break;
    }
    if (key != UI_KEY_NONE) {
        data.cursor_used_at = time_get_millis();
        show_cursor();
    }
    if (ui_is_drawing() && ui_is_keyboard_used()) {
        war_view_draw_area(data.cursor.x, data.cursor.y, 0, COLOR_WHITE);
        war_view_draw_area(data.cursor.x, data.cursor.y, 1, COLOR_WHITE);
    }
    tile->x = data.cursor.x;
    tile->y = data.cursor.y;
    tile->grid_offset = map_grid_offset(data.cursor.x, data.cursor.y);
    return key == UI_KEY_PRESS;
}

/* ---- The mouse over the map ---- */

/** Pixels of the window in those of the whole map at the scale of now, which do not change when the camera moves */
static map_point window_to_map(int x, int y)
{
    int camera_x, camera_y, offset_x, offset_y;
    city_view_get_camera(&camera_x, &camera_y);
    city_view_get_pixel_offset(&offset_x, &offset_y);
    int scale = city_view_get_scale();
    map_point point = { x + (camera_x * TILE_WIDTH + offset_x) * 100 / scale,
        y + (camera_y * TILE_HEIGHT / 2 + offset_y) * 100 / scale };
    return point;
}

static war_box box_in_window(void)
{
    map_point origin = window_to_map(0, 0);
    const map_point *start = &data.box.start;
    const map_point *end = &data.box.end;
    war_box box = { (start->x < end->x ? start->x : end->x) - origin.x, (start->y < end->y ? start->y : end->y) - origin.y,
        abs(start->x - end->x) + 1, abs(start->y - end->y) + 1 };
    return box;
}

/** @return 1 if the button went up where it means a click on the map */
static int handle_box(const mouse *m, int is_over_map, war_box *box)
{
    memset(box, 0, sizeof(war_box));
    if (m->left.went_down) {
        data.box.is_pressed = is_over_map;
        data.box.is_open = 0;
        data.box.start = window_to_map(m->x, m->y);
    }
    if (!data.box.is_pressed || m->is_touch) {
        return is_over_map && m->left.went_up; // a finger that is dragged moves the map
    }
    data.box.end = window_to_map(m->x, m->y);
    war_box now = box_in_window();
    data.box.is_open = data.box.is_open || now.width > MIN_BOX_SIZE || now.height > MIN_BOX_SIZE;
    if (!m->left.went_up) {
        data.box.is_pressed = m->left.is_down || m->left.went_down;
        data.box.is_open = data.box.is_open && data.box.is_pressed;
        return 0;
    }
    int was_open = data.box.is_open;
    data.box.is_pressed = data.box.is_open = 0;
    if (was_open) {
        *box = now;
    }
    return is_over_map && !was_open;
}

void war_view_draw_box(void)
{
    if (!ui_is_drawing() || !data.box.is_open) {
        return;
    }
    war_box box = box_in_window();
    clip_to_map();
    graphics_draw_rect(box.x, box.y, box.width, box.height, COLOR_BLACK);
    graphics_draw_rect(box.x + 1, box.y + 1, box.width - 2, box.height - 2, COLOR_FONT_YELLOW);
    graphics_draw_rect(box.x + 2, box.y + 2, box.width - 4, box.height - 4, COLOR_BLACK);
    graphics_reset_clip_rectangle();
}

int war_view_is_in_box(const online_battle_legion *legion, const war_box *box)
{
    int x, y;
    if (!tile_to_pixels(legion->x, legion->y, &x, &y)) {
        return 0;
    }
    map_point tiles[MAX_SOLDIERS];
    int count = online_battle_info_soldiers(legion->formation_id, tiles, MAX_SOLDIERS);
    int scale = city_view_get_scale();
    for (int i = 0; i < count; i++) {
        map_point away = step_to_pixels(tiles[i].x - legion->x, tiles[i].y - legion->y);
        int soldier_x = x + away.x * 100 / scale;
        int soldier_y = y + away.y * 100 / scale;
        if (soldier_x >= box->x && soldier_x < box->x + box->width && soldier_y >= box->y &&
            soldier_y < box->y + box->height) {
            return 1;
        }
    }
    return 0;
}

int war_view_handle_map_input(const mouse *m, const hotkeys *h, map_tile *tile, int *is_right_clicked, war_box *box)
{
    *is_right_clicked = 0;
    memset(tile, 0, sizeof(map_tile));
    if (box) {
        memset(box, 0, sizeof(war_box));
    }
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
    int is_clicked = box ? handle_box(m, is_over_map, box) : is_over_map && m->left.went_up;
    return is_clicked && tile->grid_offset > 0;
}
