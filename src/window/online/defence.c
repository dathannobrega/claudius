#include "defence.h"

#include "city/view.h"
#include "figure/formation.h"
#include "graphics/screen.h"
#include "graphics/window.h"
#include "input/scroll.h"
#include "map/grid.h"
#include "online/client/battle_info.h"
#include "online/client/battle_orders.h"
#include "online/client/session.h"
#include "online/client/text.h"
#include "online/command.h"
#include "window/city.h"
#include "window/online/hud.h"
#include "window/online/ui.h"
#include "window/online/war_view.h"

#define BUTTON_HEIGHT WAR_BUTTON_HEIGHT
#define HOLD_HEIGHT (BUTTON_HEIGHT + 6)
#define ORDERS_HEIGHT (8 + WAR_FORMATIONS_HEIGHT + HOLD_HEIGHT)

static struct {
    int selected;
    ui_list list;
    online_battle_legion legions[WAR_MAX_LEGIONS];
    int num_legions;
} data;

static const online_battle_legion *selected_legion(void)
{
    for (int i = 0; i < data.num_legions; i++) {
        if (data.legions[i].formation_id == data.selected) {
            return &data.legions[i];
        }
    }
    return 0;
}

static void refresh(void)
{
    data.num_legions = online_battle_info_legions(SIM_FACTION_CITY, data.legions, WAR_MAX_LEGIONS);
    if (!selected_legion()) {
        data.selected = 0;
    }
}

static void send_rally_point(int formation_id, int x, int y, int layout)
{
    int32_t args[] = { formation_id, x, y, layout };
    command_send(SIM_CMD_LEGION_RALLY, 4, args);
    war_view_mark_order(x, y);
}

static void select_legion(const online_battle_legion *legion)
{
    data.selected = legion->formation_id;
    war_view_place_cursor(legion->x, legion->y);
}

/** With the mouse or with the keyboard: a legion that is there is chosen, and otherwise the chosen one will wait there */
static void act_on_tile(const map_tile *tile)
{
    int clicked = online_battle_info_own_legion_at(tile->grid_offset);
    if (clicked) {
        data.selected = clicked;
        return;
    }
    if (!data.selected) {
        return;
    }
    int x, y, layout_id;
    if (!online_battle_info_rally_point(data.selected, &x, &y, &layout_id)) {
        layout_id = formation_get(data.selected)->layout;
    }
    if (!online_battle_info_can_use_layout(data.selected, layout_id)) {
        layout_id = FORMATION_DOUBLE_LINE_1;
    }
    send_rally_point(data.selected, tile->x, tile->y, layout_id);
}

static int layout_doctrines(int x, int y, int width)
{
    static const struct {
        int doctrine;
        translation_key name;
        translation_key explanation;
    } doctrines[] = {
        { SIM_DOCTRINE_DEFEND_GATES, TR_ONLINE_DOCTRINE_GATES, TR_ONLINE_DOCTRINE_GATES_TEXT },
        { SIM_DOCTRINE_HOLD_CENTER, TR_ONLINE_DOCTRINE_CENTER, TR_ONLINE_DOCTRINE_CENTER_TEXT },
        { SIM_DOCTRINE_AGGRESSIVE_SALLY, TR_ONLINE_DOCTRINE_SALLY, TR_ONLINE_DOCTRINE_SALLY_TEXT }
    };
    ui_text_fit(translation_for(TR_ONLINE_DOCTRINE), x, y + 4, width, FONT_NORMAL_WHITE, 0);
    y += 22;
    int current = online_battle_info_doctrine();
    for (int i = 0; i < 3; i++) {
        if (ui_button(ui_name("doctrine", doctrines[i].doctrine), x, y, width, BUTTON_HEIGHT,
            translation_for(doctrines[i].name), UI_FILLED | (current == doctrines[i].doctrine ? UI_SELECTED : 0))) {
            int32_t args[] = { doctrines[i].doctrine };
            command_send(SIM_CMD_DEFENSE_DOCTRINE, 1, args);
        }
        ui_tooltip(x, y, width, BUTTON_HEIGHT, translation_for(doctrines[i].explanation));
        y += BUTTON_HEIGHT + 3;
    }
    return y;
}

/** What to do, before the chosen legion has a place */
static war_paragraph get_help(int has_chosen)
{
    return (war_paragraph) { translation_for(!data.num_legions ? TR_ONLINE_NO_LEGIONS :
        has_chosen ? TR_ONLINE_CHOOSE_RALLY : TR_ONLINE_DEFENCE_HELP), FONT_NORMAL_WHITE, 0 };
}

/** The room of the longest help, also while there are orders to give: the rows do not move when a legion is chosen */
static int get_orders_height(int width)
{
    int height = ORDERS_HEIGHT;
    for (int has_chosen = 0; has_chosen < 2; has_chosen++) {
        war_paragraph help = get_help(has_chosen);
        int help_height = 8 + war_view_paragraphs_height(&help, 1, width) + (has_chosen ? HOLD_HEIGHT : 0);
        height = help_height > height ? help_height : height;
    }
    return height;
}

/** Wherever it waits: also where the officers put it, if it has no place yet */
static void layout_hold_place(const online_battle_legion *legion, int x, int y, int width)
{
    if (ui_button("hold place", x, y, width, BUTTON_HEIGHT, translation_for(TR_ONLINE_HOLD_PLACE),
        UI_FILLED | (legion->holds_place ? UI_SELECTED : 0))) {
        online_battle_orders_hold_place(legion->formation_id, !legion->holds_place);
    }
    ui_tooltip(x, y, width, BUTTON_HEIGHT, translation_for(TR_ONLINE_HOLD_PLACE_AWAY));
}

/** Of the chosen legion: the formation in which it waits, or what to do as long as it has no place */
static void layout_rally(const online_battle_legion *legion, int x, int y, int width)
{
    int rally_x, rally_y, rally_layout;
    if (!legion || !online_battle_info_rally_point(data.selected, &rally_x, &rally_y, &rally_layout)) {
        war_paragraph help = get_help(legion != 0);
        war_view_layout_paragraphs(&help, 1, x, y, width);
        return;
    }
    online_battle_legion waiting = *legion;
    waiting.layout = rally_layout;
    int layout = war_view_layout_formations(&waiting, 1, x, y, width, 0);
    if (layout >= 0) {
        send_rally_point(data.selected, rally_x, rally_y, layout);
    }
}

/** @param bottom The last button ends above it, and the rest begins at `y` */
static void layout_orders(int x, int y, int bottom, int width)
{
    const online_battle_legion *legion = selected_legion();
    layout_rally(legion, x, y, width);
    if (legion) {
        layout_hold_place(legion, x, bottom - HOLD_HEIGHT, width);
    }
}

/** Without the mouse: Home is the legion, and End where it waits */
static void layout_field(void)
{
    const online_battle_legion *legion = selected_legion();
    legion = legion ? legion : data.num_legions ? &data.legions[0] : 0;
    if (!legion) {
        return;
    }
    map_point home = { legion->x, legion->y };
    map_point rally = home;
    int layout_id;
    online_battle_info_rally_point(legion->formation_id, &rally.x, &rally.y, &layout_id);
    map_tile tile;
    if (war_view_layout_field(&home, &rally, translation_for(TR_ONLINE_DEFENCE_FIELD_KEYS), &tile)) {
        act_on_tile(&tile);
    }
}

static void layout_panel(void)
{
    int x = war_view_panel_x() + 8;
    int width = WAR_PANEL_WIDTH - 16;
    int bottom = war_view_panel_bottom();
    int list_y = layout_doctrines(x, WAR_PANEL_CONTENT_Y, width) + 6;
    int orders_y = bottom - get_orders_height(width);
    int visible = ui_list_visible_rows(orders_y - list_y, WAR_LEGION_ROW_HEIGHT);
    int first = ui_list_begin(&data.list, x, list_y, width + 4, visible * WAR_LEGION_ROW_HEIGHT, WAR_LEGION_ROW_HEIGHT,
        data.num_legions);
    int row_width = data.num_legions > visible ? width - 28 : width;
    for (int i = first; i < data.num_legions && i < first + visible; i++) {
        if (war_view_layout_legion_row(&data.legions[i], x, list_y + (i - first) * WAR_LEGION_ROW_HEIGHT, row_width,
            data.legions[i].formation_id == data.selected ? WAR_ROW_SELECTED : 0)) {
            select_legion(&data.legions[i]);
        }
    }
    layout_field();
    layout_orders(x, orders_y + 8, bottom, width);
    if (ui_button("done", x, bottom, width, BUTTON_HEIGHT, translation_for(TR_ONLINE_BACK_TO_CITY), UI_FILLED)) {
        war_view_close();
        window_city_show();
        return;
    }
    ui_block_mouse(war_view_panel_x(), WAR_PANEL_CONTENT_Y - 4, WAR_PANEL_WIDTH, screen_height());
}

static void draw_over_map(void)
{
    for (int i = 0; i < data.num_legions; i++) {
        const online_battle_legion *legion = &data.legions[i];
        int x, y, layout;
        if (online_battle_info_rally_point(legion->formation_id, &x, &y, &layout)) {
            int is_selected = legion->formation_id == data.selected;
            color_t color = is_selected ? COLOR_FONT_YELLOW : 0xff4a78c8;
            war_view_draw_area(x, y, 1, color);
            war_view_draw_flag(x, y, online_text(TR_ONLINE_RALLY_OF, online_text_number(legion->number), 0, 0), color);
        }
        war_view_draw_banner(legion, 0, legion->formation_id == data.selected);
    }
    war_view_draw_order_mark();
}

static void layout(void)
{
    if (ui_is_drawing()) {
        draw_over_map();
    }
    war_view_layout_frame(translation_for(TR_ONLINE_DEFENCE_TITLE), translation_for(TR_ONLINE_DEFENCE_ORDERS));
    if (window_is(WINDOW_ONLINE_DEFENCE) || ui_is_drawing()) {
        layout_panel();
    }
}

static void draw_background(void)
{
    refresh();
    war_view_draw_city();
    ui_draw(layout);
    window_online_hud_draw();
}

static void draw_foreground(void)
{
    window_request_refresh();
}

static void handle_input(const mouse *m, const hotkeys *h)
{
    refresh();
    if (window_online_hud_handle_input(m, h)) {
        return;
    }
    ui_handle_input(layout, m, h);
    if (!window_is(WINDOW_ONLINE_DEFENCE)) {
        return;
    }
    map_tile tile;
    int is_right_clicked;
    if (war_view_handle_map_input(m, h, &tile, &is_right_clicked, 0)) {
        act_on_tile(&tile);
    }
    if (h->close_pressed || is_right_clicked) {
        if (data.selected) {
            data.selected = 0;
        } else {
            war_view_close();
            window_city_show();
        }
    }
}

void window_online_defence_show(void)
{
    if (!online_session_is_open() || online_session_place() != ONLINE_PLACE_CITY) {
        return;
    }
    scroll_stop();
    war_view_open();
    refresh();
    window_type window = {
        WINDOW_ONLINE_DEFENCE,
        draw_background,
        draw_foreground,
        handle_input,
        ui_get_tooltip
    };
    window_show(&window);
}
