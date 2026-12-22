#include "battle.h"

#include "city/view.h"
#include "figure/formation.h"
#include "figure/formation_legion.h"
#include "game/orientation.h"
#include "graphics/screen.h"
#include "graphics/window.h"
#include "input/scroll.h"
#include "map/grid.h"
#include "online/city_command.h"
#include "online/client/battle_info.h"
#include "online/client/empire.h"
#include "online/client/session.h"
#include "online/client/text.h"
#include "online/command.h"
#include "sound/speech.h"
#include "window/online/hud.h"
#include "window/online/menu.h"
#include "window/online/ui.h"
#include "window/online/war_view.h"
#include "window/popup_dialog.h"

#include <string.h>

#define STATUS_WIDTH 440
#define ORDERS_HEIGHT 172
#define BUTTON_HEIGHT 25

static struct {
    int selected;                   /**< Formation, 0 = none */
    ui_list list;
    online_battle_info info;
    online_battle_legion own[WAR_MAX_LEGIONS];
    int num_own;
    online_battle_legion enemies[WAR_MAX_LEGIONS];
    int num_enemies;
} data;

static const online_battle_legion *selected_legion(void)
{
    for (int i = 0; i < data.num_own; i++) {
        if (data.own[i].formation_id == data.selected && data.own[i].alive > 0) {
            return &data.own[i];
        }
    }
    return 0;
}

static void refresh(void)
{
    if (!online_battle_info_get(&data.info)) {
        memset(&data.info, 0, sizeof(data.info));
        data.info.my_faction = online_battle_info_my_faction();
    }
    int my_faction = data.info.my_faction;
    int enemy_faction = my_faction == SIM_FACTION_ATTACKER ? SIM_FACTION_CITY : SIM_FACTION_ATTACKER;
    data.num_own = online_battle_info_legions(my_faction, data.own, WAR_MAX_LEGIONS);
    data.num_enemies = online_battle_info_legions(enemy_faction, data.enemies, WAR_MAX_LEGIONS);
    if (!selected_legion()) {
        data.selected = 0;
    }
}

static int is_attacker(void)
{
    return data.info.my_faction == SIM_FACTION_ATTACKER;
}

/** @return 1 if there is somebody left who can still be told to leave */
static int has_legions_to_retreat(void)
{
    for (int i = 0; i < data.num_own; i++) {
        if (data.own[i].alive > 0 && !data.own[i].is_retreating) {
            return 1;
        }
    }
    return 0;
}

static int can_give_orders(void)
{
    return !data.info.has_ended && !online_session_is_reconnecting();
}

/* ---- Orders ---- */

static void go_to_legion(const online_battle_legion *legion)
{
    city_view_go_to_grid_offset(map_grid_offset(legion->x, legion->y));
}

static void select_legion(int formation_id, int is_camera_moved)
{
    int was_selected = data.selected == formation_id;
    data.selected = formation_id;
    const online_battle_legion *legion = selected_legion();
    if (legion && is_camera_moved && was_selected) {
        go_to_legion(legion);
    }
}

static void order_move(int x, int y, int grid_offset)
{
    const formation *m = formation_get(data.selected);
    if (!is_attacker() && formation_legion_at_building(grid_offset) == data.selected) {
        city_command_legion_return_home(m);
    } else {
        city_command_legion_move(m, x, y);
    }
    war_view_mark_order(x, y);
    sound_speech_play_file("wavs/cohort5.wav");
}

static void on_retreat_all_confirmed(int is_accepted, int is_checked)
{
    if (!is_accepted || !can_give_orders()) {
        return;
    }
    if (is_attacker()) {
        command_send(SIM_CMD_BATTLE_RETREAT_ALL, 0, 0);
    } else {
        city_command_legion_return_home_all();
    }
}

/* ---- What is seen ---- */

static void layout_status(void)
{
    int view_x, view_y, view_width, view_height;
    city_view_get_viewport(&view_x, &view_y, &view_width, &view_height);
    int width = view_width - 16 < STATUS_WIDTH ? view_width - 16 : STATUS_WIDTH;
    int x = view_x + (view_width - width) / 2;
    int y = view_y + 8;
    ui_glass(x, y, width, WAR_STATUS_HEIGHT);
    ui_glass(x, y, width, WAR_STATUS_HEIGHT);
    const uint8_t *time;
    if (data.info.has_ended) {
        int has_won = is_attacker() == (data.info.attacker_won != 0);
        time = translation_for(has_won ? TR_ONLINE_VICTORY : TR_ONLINE_DEFEAT);
    } else if (!data.info.is_fighting) {
        time = translation_for(TR_ONLINE_BATTLE_NOT_STARTED);
    } else {
        time = online_text(TR_ONLINE_TIME_LEFT, online_text_duration(data.info.millis_left), 0, 0);
    }
    ui_text(time, x + 12, y + 8, FONT_NORMAL_WHITE, 0);
    int num_enemies = 0;
    for (int i = 0; i < data.num_enemies; i++) {
        num_enemies += data.enemies[i].alive;
    }
    ui_text_right(online_text(data.info.is_enemy_human ? TR_ONLINE_ENEMY_IS_PLAYER : TR_ONLINE_ENEMY_IS_COMPUTER,
        online_text_number(num_enemies), 0, 0), x + 160, y + 8, width - 172, FONT_NORMAL_PLAIN, UI_COLOR_DIM);

    int label_width = 150;
    int bar_width = width - label_width - 80;
    ui_text_fit(translation_for(TR_ONLINE_OBJECTIVE_HELD), x + 12, y + 30, label_width - 8, FONT_NORMAL_WHITE, 0);
    ui_bar(x + 12 + label_width, y + 30, bar_width, 12, data.info.capture_percent, 0xffc02a1a);
    ui_text_right(online_text(TR_ONLINE_PERCENT, online_text_number(data.info.capture_percent), 0, 0),
        x + width - 62, y + 30, 50, FONT_NORMAL_WHITE, 0);

    ui_text_fit(translation_for(TR_ONLINE_DAMAGE), x + 12, y + 50, label_width - 8, FONT_NORMAL_WHITE, 0);
    int damage = data.info.damage_percent;
    int cap = data.info.damage_cap_percent;
    ui_bar(x + 12 + label_width, y + 50, bar_width, 12, cap > 0 ? damage * 100 / cap : damage, 0xffd9a520);
    ui_text_right(online_text(TR_ONLINE_PERCENT, online_text_number(damage), 0, 0), x + width - 62, y + 50, 50,
        FONT_NORMAL_WHITE, 0);
    if (data.info.has_objective) {
        ui_tooltip(x, y + 24, width, 22, translation_for(TR_ONLINE_OBJECTIVE_TOOLTIP));
    }
    if (cap > 0) {
        ui_tooltip(x, y + 46, width, 20, online_text(TR_ONLINE_DAMAGE_CAP, online_text_number(cap),
            online_text_number(data.info.buildings_destroyed), 0));
    }
    int is_objective_clicked = ui_area("objective", x, y, width, WAR_STATUS_HEIGHT) & UI_CLICKED;
    if (is_objective_clicked && data.info.has_objective) {
        city_view_go_to_grid_offset(map_grid_offset(data.info.objective_x, data.info.objective_y));
    }
    ui_block_mouse(x, y, width, WAR_STATUS_HEIGHT);
}

static void layout_orders(int x, int y, int width)
{
    const online_battle_legion *legion = selected_legion();
    if (!legion) {
        ui_text_lines(translation_for(TR_ONLINE_SELECT_LEGION), x, y + 6, width, FONT_NORMAL_WHITE, 0);
        return;
    }
    int is_obeying = can_give_orders() && !legion->is_broken && !legion->is_retreating;
    int layout = war_view_layout_formations(legion, formation_get(data.selected)->layout, x, y, width);
    if (layout >= 0 && is_obeying) {
        city_command_legion_layout(formation_get(data.selected), layout);
    }
    y += 96;
    int flags = UI_FILLED | (is_obeying ? 0 : UI_DISABLED);
    if (ui_button("retreat legion", x, y, width, BUTTON_HEIGHT,
        translation_for(is_attacker() ? TR_ONLINE_RETREAT_LEGION : TR_ONLINE_RETURN_TO_FORT), flags)) {
        city_command_legion_return_home(formation_get(data.selected));
    }
}

static void layout_panel(void)
{
    int x = war_view_panel_x() + 8;
    int width = WAR_PANEL_WIDTH - 16;
    int bottom = screen_height() - BUTTON_HEIGHT - 8;
    int list_y = WAR_PANEL_CONTENT_Y + 2;
    int list_height = bottom - ORDERS_HEIGHT + 32 - list_y;
    int visible = ui_list_visible_rows(list_height, WAR_LEGION_ROW_HEIGHT);
    int first = ui_list_begin(&data.list, x, list_y, width + 4, visible * WAR_LEGION_ROW_HEIGHT, WAR_LEGION_ROW_HEIGHT,
        data.num_own);
    int row_width = data.num_own > visible ? width - 28 : width;
    for (int i = first; i < data.num_own && i < first + visible; i++) {
        if (war_view_layout_legion_row(&data.own[i], x, list_y + (i - first) * WAR_LEGION_ROW_HEIGHT, row_width,
            data.own[i].formation_id == data.selected) && data.own[i].alive > 0) {
            select_legion(data.own[i].formation_id, 1);
        }
    }
    layout_orders(x, bottom - ORDERS_HEIGHT + 38, width);
    if (data.info.has_ended) {
        if (ui_button("leave battle", x, bottom, width, BUTTON_HEIGHT, translation_for(TR_ONLINE_LEAVE_BATTLE),
            UI_FILLED)) {
            online_session_leave();
        }
    } else if (ui_button("retreat all", x, bottom, width, BUTTON_HEIGHT,
        translation_for(is_attacker() ? TR_ONLINE_RETREAT_ALL : TR_ONLINE_ALL_TO_FORTS),
        UI_FILLED | (can_give_orders() && has_legions_to_retreat() ? UI_IMPORTANT : UI_DISABLED))) {
        window_popup_dialog_show_confirmation(translation_for(is_attacker() ? TR_ONLINE_RETREAT_ALL_QUESTION :
            TR_ONLINE_ALL_TO_FORTS_QUESTION), translation_for(is_attacker() ? TR_ONLINE_RETREAT_ALL_TEXT :
            TR_ONLINE_ALL_TO_FORTS_TEXT), 0, on_retreat_all_confirmed);
        return;
    }
    ui_block_mouse(war_view_panel_x(), WAR_PANEL_CONTENT_Y - 4, WAR_PANEL_WIDTH, screen_height());
}

static void draw_over_map(void)
{
    if (data.info.has_objective) {
        war_view_draw_area(data.info.objective_x, data.info.objective_y, data.info.objective_radius, COLOR_FONT_YELLOW);
    }
    war_view_draw_order_mark();
    for (int i = 0; i < data.num_enemies; i++) {
        war_view_draw_banner(&data.enemies[i], 1, 0);
    }
    for (int i = 0; i < data.num_own; i++) {
        war_view_draw_banner(&data.own[i], 0, data.own[i].formation_id == data.selected);
    }
}

static void layout(void)
{
    if (ui_is_drawing()) {
        draw_over_map();
    }
    layout_status();
    const uint8_t *city = translation_for(TR_ONLINE_UNKNOWN_CITY);
    cn_battle battle;
    if (online_empire_find_battle(online_session_place_id(), &battle)) {
        city = online_empire_city_name(battle.city);
    }
    war_view_layout_frame(online_text(TR_ONLINE_SIEGE_OF, city, 0, 0),
        translation_for(is_attacker() ? TR_ONLINE_INVADING_COMMANDER : TR_ONLINE_DEFENDING_COMMANDER));
    if (window_is(WINDOW_ONLINE_BATTLE) || ui_is_drawing()) {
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

static void cycle_legion(void)
{
    int start = 0;
    for (int i = 0; i < data.num_own; i++) {
        if (data.own[i].formation_id == data.selected) {
            start = i + 1;
        }
    }
    for (int i = 0; i < data.num_own; i++) {
        const online_battle_legion *legion = &data.own[(start + i) % data.num_own];
        if (legion->alive > 0) {
            data.selected = legion->formation_id;
            go_to_legion(legion);
            return;
        }
    }
}

static void handle_hotkeys(const hotkeys *h)
{
    if (h->cycle_legion) {
        cycle_legion();
    }
    if (h->rotate_map_left) {
        game_orientation_rotate_left();
    }
    if (h->rotate_map_right) {
        game_orientation_rotate_right();
    }
    if (h->rotate_map_north) {
        game_orientation_rotate_north();
    }
}

static void handle_input(const mouse *m, const hotkeys *h)
{
    refresh();
    if (window_online_hud_handle_input(m, h)) {
        return;
    }
    ui_handle_input(layout, m, h);
    if (!window_is(WINDOW_ONLINE_BATTLE)) {
        return;
    }
    handle_hotkeys(h);
    map_tile tile;
    int is_right_clicked;
    if (war_view_handle_map_input(m, h, &tile, &is_right_clicked)) {
        int clicked = online_battle_info_own_legion_at(tile.grid_offset);
        if (clicked) {
            select_legion(clicked, 0);
        } else if (selected_legion() && can_give_orders()) {
            order_move(tile.x, tile.y, tile.grid_offset);
        }
    }
    if (is_right_clicked) {
        data.selected = 0;
    }
    if (h->close_pressed) {
        if (data.selected) {
            data.selected = 0;
        } else {
            window_online_menu_show();
        }
    }
}

void window_online_battle_show(void)
{
    scroll_stop();
    war_view_open();
    refresh();
    window_type window = {
        WINDOW_ONLINE_BATTLE,
        draw_background,
        draw_foreground,
        handle_input,
        ui_get_tooltip
    };
    window_show(&window);
}
