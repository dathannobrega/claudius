#include "menu.h"

#include "game/system.h"
#include "graphics/window.h"
#include "input/input.h"
#include "online/client/battle_info.h"
#include "online/client/panels.h"
#include "online/client/preferences.h"
#include "online/client/session.h"
#include "online/client/society.h"
#include "online/client/text.h"
#include "window/config.h"
#include "window/online/defence.h"
#include "window/online/diplomacy.h"
#include "window/online/empire.h"
#include "window/online/goals.h"
#include "window/online/market.h"
#include "window/online/panel.h"
#include "window/online/ui.h"
#include "window/popup_dialog.h"

#define WIDTH_BLOCKS 18
#define HEIGHT_BLOCKS 28
#define BUTTON_WIDTH 224
#define BUTTON_SPACING 35
/** With one entry more, in a menu of the same size: it has to fit in the smallest screens */
#define NARROW_SPACING 31

static struct {
    int x;
    int y;
    int spacing;
} next;

static void on_leave_confirmed(int is_accepted, int is_checked)
{
    if (is_accepted) {
        online_session_leave();
    }
}

static void on_exit_confirmed(int is_accepted, int is_checked)
{
    if (is_accepted) {
        system_exit();
    }
}

void window_online_menu_leave_city(void)
{
    int is_battle = online_session_place() == ONLINE_PLACE_BATTLE;
    if (is_battle && online_battle_info_is_watching()) {
        online_session_leave(); // nothing changes without this player
        return;
    }
    window_popup_dialog_show_confirmation(translation_for(is_battle ? TR_ONLINE_LEAVE_BATTLE_QUESTION :
        TR_ONLINE_LEAVE_CITY_QUESTION), translation_for(is_battle ? TR_ONLINE_LEAVE_BATTLE_TEXT :
        TR_ONLINE_LEAVE_CITY_TEXT), 0, on_leave_confirmed);
}

static int entry_unless(const char *name, const uint8_t *text, int flags, const uint8_t *why_not)
{
    int is_clicked = ui_button_unless(name, next.x, next.y, BUTTON_WIDTH, 27, text, flags, why_not);
    next.y += next.spacing;
    return is_clicked;
}

static int entry(const char *name, translation_key text)
{
    return entry_unless(name, translation_for(text), 0, 0);
}

static void layout(void)
{
    int is_battle = online_session_place() == ONLINE_PLACE_BATTLE;
    const uint8_t *why_not = is_battle ? translation_for(TR_ONLINE_NOT_IN_BATTLE) : 0;
    ui_dialog(WIDTH_BLOCKS, HEIGHT_BLOCKS, translation_for(TR_ONLINE_EMPIRE), &next.x, &next.y);
    next.x += (WIDTH_BLOCKS * 16 - BUTTON_WIDTH) / 2;
    next.y += 58;
    next.spacing = online_panels_count() ? NARROW_SPACING : BUTTON_SPACING;
    if (entry("continue", is_battle ? TR_ONLINE_BACK_TO_BATTLE : TR_ONLINE_BACK_TO_CITY)) {
        window_go_back();
        return;
    }
    if (entry_unless("empire", translation_for(TR_ONLINE_EMPIRE_MAP), 0, why_not)) {
        window_online_empire_show();
        return;
    }
    if (entry_unless("market", translation_for(TR_ONLINE_MARKET), 0, why_not)) {
        window_go_back(); // from the market to the city, not to this menu
        window_online_market_show(online_session_place_id());
        return;
    }
    if (entry_unless("goals", translation_for(TR_ONLINE_GOALS), 0, why_not)) {
        window_online_goals_show();
        return;
    }
    if (entry_unless("diplomacy", online_society_title(), online_society_attention() ? UI_NEWS : 0, why_not)) {
        window_online_diplomacy_show();
        return;
    }
    if (entry_unless("defence", translation_for(TR_ONLINE_DEFENCE_ORDERS), 0, why_not)) {
        window_online_defence_show();
        return;
    }
    if (online_panels_count()) {
        int unread = online_panels_unread();
        if (entry_unless("panels", unread ? online_text(TR_ONLINE_PANELS_UNREAD, online_text_number(unread), 0, 0) :
            translation_for(TR_ONLINE_PANELS), unread ? UI_NEWS : 0, 0)) {
            window_go_back();
            window_online_panel_show();
            return;
        }
    }
    if (entry("options", TR_ONLINE_OPTIONS)) {
        window_go_back();
        window_config_show(CONFIG_FIRST_PAGE, 0, 0);
        return;
    }
    if (entry("leave", is_battle ? TR_ONLINE_LEAVE_BATTLE : TR_ONLINE_LEAVE_CITY)) {
        window_online_menu_leave_city();
        return;
    }
    if (entry("exit", TR_ONLINE_EXIT_GAME)) {
        window_popup_dialog_show(POPUP_DIALOG_QUIT, on_exit_confirmed, 1);
        return;
    }
    online_preferences *preferences = online_preferences_get();
    if (ui_checkbox("show status", next.x, next.y + 4, BUTTON_WIDTH, translation_for(TR_ONLINE_SHOW_STATUS),
        preferences->show_status)) {
        preferences->show_status = !preferences->show_status;
        online_preferences_save();
    }
    if (ui_checkbox("show goals", next.x, next.y + 28, BUTTON_WIDTH, translation_for(TR_ONLINE_SHOW_GOALS),
        preferences->show_goals)) {
        preferences->show_goals = !preferences->show_goals;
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
}

static void handle_input(const mouse *m, const hotkeys *h)
{
    ui_handle_input(layout, m, h);
    if (window_is(WINDOW_ONLINE_MENU) && input_go_back_requested(m, h)) {
        window_go_back();
    }
}

void window_online_menu_show(void)
{
    window_type window = {
        WINDOW_ONLINE_MENU,
        draw_background,
        draw_foreground,
        handle_input,
        ui_get_tooltip
    };
    window_show(&window);
}
