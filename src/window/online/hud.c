#include "hud.h"

#include "building/construction.h"
#include "city/view.h"
#include "graphics/screen.h"
#include "graphics/warning.h"
#include "graphics/window.h"
#include "online/client/driver.h"
#include "online/client/empire.h"
#include "online/client/goals.h"
#include "online/client/net.h"
#include "online/client/panels.h"
#include "online/client/preferences.h"
#include "online/client/session.h"
#include "online/client/text.h"
#include "online/client/works.h"
#include "window/online/defence.h"
#include "window/online/goals.h"
#include "window/online/notices.h"
#include "window/online/panel.h"
#include "window/online/ui.h"
#include "window/online/war_view.h"

#define TOP_MENU_HEIGHT 24
#define MARGIN 8
#define ARMY_WIDTH 420
#define ARMY_HEIGHT 44
#define ONE_LINE_HEIGHT 24
#define MAX_ARMIES 3
#define COLOR_HELP 0xff40a860
#define BANNER_WIDTH 380
#define ALERT_HEIGHT 24
#define GOAL_WIDTH 420
#define GOAL_HEIGHT 32
#define PANEL_SIGN_HEIGHT 24
#define COLOR_NEWS 0xffe8b020
#define MILLIS_PER_TICK 50

static int is_alert_shown;

static struct {
    int x;
    int y;
    int width;
    int height;
} view;

static int is_coming(const cn_march *march)
{
    if (march->mine || march->mission == CN_MISSION_ESCORT || march->mission == CN_MISSION_REINFORCE ||
        (march->state != CN_MARCH_MARCHING && march->state != CN_MARCH_WAITING)) {
        return 0;
    }
    return march->to == online_session_place_id();
}

/** The ships in front of the port, until they leave */
static int layout_blockade(int x, int y, int width)
{
    cn_blockade blockade;
    if (!online_empire_find_blockade(online_session_place_id(), &blockade)) {
        return y;
    }
    ui_glass(x, y, width, ARMY_HEIGHT);
    ui_glass(x, y, width, ARMY_HEIGHT);
    ui_fill(x + 1, y + 1, 5, ARMY_HEIGHT - 2, 0xffff9030);
    ui_text_fit(online_text(TR_ONLINE_PORT_CLOSED_BY, online_empire_city_name(blockade.from),
        online_text_number(blockade.soldiers), 0), x + 14, y + 8, width - 24, FONT_NORMAL_WHITE, 0);
    ui_text_fit(online_text(TR_ONLINE_PORT_CLOSED_FOR, online_text_until(blockade.ends), 0, 0), x + 14, y + 25,
        width - 24, FONT_NORMAL_PLAIN, UI_COLOR_ALERT);
    ui_block_mouse(x, y, width, ARMY_HEIGHT);
    return y + ARMY_HEIGHT + 4;
}

static int layout_armies(int x, int y, int width)
{
    int num_shown = 0;
    for (int i = 0; i < cn_march_count() && num_shown < MAX_ARMIES; i++) {
        cn_march march;
        if (!cn_march_get(i, &march) || !is_coming(&march)) {
            continue;
        }
        ui_glass(x, y, width, ARMY_HEIGHT);
        ui_glass(x, y, width, ARMY_HEIGHT);
        ui_fill(x + 1, y + 1, 5, ARMY_HEIGHT - 2, COLOR_FONT_RED);
        // the defence orders are for those who come over land
        int has_button = march.mission == CN_MISSION_SIEGE && !window_is(WINDOW_ONLINE_DEFENCE);
        int button_width = width >= 360 && has_button ?
            ui_text_width(translation_for(TR_ONLINE_DEFENCE_ORDERS), FONT_NORMAL_BLACK) + 24 : 0;
        int text_width = width - 24 - button_width;
        int is_fleet = march.mission != CN_MISSION_SIEGE;
        const uint8_t *when = march.state == CN_MARCH_WAITING ?
            translation_for(is_fleet ? TR_ONLINE_FLEET_OFF_THE_PORT : TR_ONLINE_ARMY_AT_GATES) :
            online_text(TR_ONLINE_ARMY_ARRIVES_IN, online_text_until(march.arrives), 0, 0);
        ui_text_fit(online_text(is_fleet ? TR_ONLINE_FLEET_OF : TR_ONLINE_ARMY_OF, online_empire_city_name(march.from),
            online_text_number(march.soldiers), 0), x + 14, y + 8, text_width, FONT_NORMAL_WHITE, 0);
        ui_text_fit(when, x + 14, y + 25, text_width, FONT_NORMAL_PLAIN, UI_COLOR_ALERT);
        if (button_width && ui_button(ui_name("prepare", num_shown), x + width - button_width - 6, y + 9,
            button_width, 26, translation_for(TR_ONLINE_DEFENCE_ORDERS), UI_FILLED)) {
            window_online_defence_show();
        }
        ui_block_mouse(x, y, width, ARMY_HEIGHT);
        y += ARMY_HEIGHT + 4;
        num_shown++;
    }
    return y;
}

/** Legions of allies on their way to the city, or to the battle in it
 *  @param height One line in a battle, to hide less of it, or two */
static int layout_help(int64_t city, int x, int y, int width, int height)
{
    int num_shown = 0;
    for (int i = 0; i < cn_march_count() && num_shown < MAX_ARMIES; i++) {
        cn_march march;
        if (!cn_march_get(i, &march) || march.to != city || march.mission != CN_MISSION_REINFORCE ||
            march.state != CN_MARCH_MARCHING) {
            continue;
        }
        int is_short = height < ARMY_HEIGHT;
        ui_glass(x, y, width, height);
        ui_glass(x, y, width, height);
        ui_fill(x + 1, y + 1, 5, height - 2, COLOR_HELP);
        ui_text_fit(online_text(TR_ONLINE_HELP_OF, online_empire_city_name(march.from),
            online_text_number(march.soldiers), 0), x + 14, y + (is_short ? 6 : 8), width - (is_short ? 118 : 24),
            FONT_NORMAL_WHITE, 0);
        if (is_short) {
            ui_text_right(online_text_until(march.arrives), x + width - 100, y + 6, 92, FONT_NORMAL_PLAIN,
                UI_COLOR_DIM);
        } else {
            ui_text_fit(online_text(TR_ONLINE_ARMY_ARRIVES_IN, online_text_until(march.arrives), 0, 0), x + 14, y + 25,
                width - 24, FONT_NORMAL_PLAIN, UI_COLOR_DIM);
        }
        ui_tooltip(x, y, width, height, online_text(TR_ONLINE_ARMY_ARRIVES_IN, online_text_until(march.arrives), 0, 0));
        ui_block_mouse(x, y, width, height);
        y += height + 4;
        num_shown++;
    }
    return y;
}

static void layout_status(void)
{
    if (!online_preferences_get()->show_status || online_session_is_reconnecting()) {
        return;
    }
    cn_stats stats;
    cn_get_stats(&stats);
    const uint8_t *text = online_text(stats.is_quic ? TR_ONLINE_STATUS : TR_ONLINE_STATUS_TCP,
        online_text_number(stats.rtt_ms), online_text_number(stats.buffered_ticks * MILLIS_PER_TICK), 0);
    int width = ui_text_width(text, FONT_NORMAL_WHITE) + 16;
    int y = view.y + view.height - 26;
    ui_glass(view.x + MARGIN, y, width, 22);
    ui_text(text, view.x + MARGIN + 8, y + 6, FONT_NORMAL_WHITE, 0);
}

static int is_banner_shown(void)
{
    return online_session_is_reconnecting() || online_driver_is_catching_up();
}

/** The lowest place for a sign, above the state of the connection */
static int bottom_of_signs(void)
{
    return view.y + view.height - (online_preferences_get()->show_status ? 30 : 4);
}

/** @return 1 if it was clicked */
static int layout_sign_area(const char *name, int x, int y, int width, int height, const uint8_t *help)
{
    // a road that is being built may end below it
    if (building_construction_in_progress()) {
        return 0;
    }
    int state = ui_area(name, x, y, width, height);
    ui_tooltip(x, y, width, height, help);
    if (!ui_is_drawing() && state) {
        ui_use_input();
        return state & UI_CLICKED;
    }
    return 0;
}

/** @return 1 if it was clicked */
static int layout_goal_sign(const uint8_t *text, const uint8_t *progress, int percent, const uint8_t *help)
{
    int x = view.x + MARGIN;
    int y = bottom_of_signs() - GOAL_HEIGHT;
    int progress_width = ui_text_width(progress, FONT_NORMAL_PLAIN);
    int width = ui_text_width(text, FONT_NORMAL_WHITE) + progress_width + 36;
    int most = view.width - 2 * MARGIN < GOAL_WIDTH ? view.width - 2 * MARGIN : GOAL_WIDTH;
    width = width > most ? most : width;
    ui_glass(x, y, width, GOAL_HEIGHT);
    ui_glass(x, y, width, GOAL_HEIGHT);
    ui_text_fit(text, x + 8, y + 7, width - 28 - progress_width, FONT_NORMAL_WHITE, 0);
    ui_text_right(progress, x + width - 8 - progress_width, y + 7, progress_width, FONT_NORMAL_PLAIN, UI_COLOR_DIM);
    ui_bar(x + 6, y + GOAL_HEIGHT - 9, width - 12, 5, percent, 0xffe8c040);
    return layout_sign_area("goal", x, y, width, GOAL_HEIGHT, help);
}

/** One line above the state of the connection: the next request of Rome, or the great work when Rome asks for nothing
 *  @return the height that it takes */
static int layout_goal(void)
{
    if (!online_preferences_get()->show_goals) {
        return 0;
    }
    cn_roman_request request;
    if (online_goals_next_request(online_session_place_id(), &request)) {
        if (layout_goal_sign(online_text(TR_ONLINE_GOALS_SIGN, online_goals_request(request.kind, request.step,
            request.resource, request.target), 0, 0), online_text(TR_ONLINE_GOALS_PROGRESS,
            online_text_number(request.progress), online_text_number(request.target), 0),
            online_goals_percent(&request), translation_for(TR_ONLINE_GOALS_SIGN_HELP))) {
            window_online_goals_show_requests();
        }
        return GOAL_HEIGHT + 4;
    }
    cn_work work;
    if (cn_work_get(&work) && online_works_is_open(&work)) {
        int percent = online_works_percent();
        if (layout_goal_sign(online_text(TR_ONLINE_WORK_SIGN, online_works_name(work.kind, work.place), 0, 0),
            online_text(TR_ONLINE_WORK_PERCENT, online_text_number(percent), 0, 0), percent,
            translation_for(TR_ONLINE_WORK_SIGN_HELP))) {
            window_online_goals_show_great_work();
        }
        return GOAL_HEIGHT + 4;
    }
    return 0;
}

/** The title of what the realm has to say, until the player has seen it. Then it is in the menu and on the map */
static void layout_panel_sign(int bottom)
{
    cn_panel panel;
    if (!online_panels_unread() || !online_panels_get(online_panels_first_unread(), &panel)) {
        return;
    }
    const uint8_t *title = online_text_from_utf8(panel.title);
    int x = view.x + MARGIN;
    int y = bottom - PANEL_SIGN_HEIGHT;
    int most = view.width - 2 * MARGIN < GOAL_WIDTH ? view.width - 2 * MARGIN : GOAL_WIDTH;
    int width = ui_text_width(title, FONT_NORMAL_WHITE) + 26;
    width = width > most ? most : width;
    ui_glass(x, y, width, PANEL_SIGN_HEIGHT);
    ui_glass(x, y, width, PANEL_SIGN_HEIGHT);
    ui_fill(x + 1, y + 1, 5, PANEL_SIGN_HEIGHT - 2, COLOR_NEWS);
    ui_text_fit(title, x + 14, y + 7, width - 22, FONT_NORMAL_WHITE, 0);
    if (layout_sign_area("panel", x, y, width, PANEL_SIGN_HEIGHT, translation_for(TR_ONLINE_PANEL_SIGN_HELP))) {
        window_online_panel_show();
    }
}

static void layout_signs(void)
{
    if (online_session_place() == ONLINE_PLACE_CITY && !is_banner_shown()) {
        layout_panel_sign(bottom_of_signs() - layout_goal());
    }
}

static void layout_banner(void)
{
    const uint8_t *text = 0;
    if (online_session_is_reconnecting()) {
        text = translation_for(TR_ONLINE_RECONNECTING);
    } else if (online_driver_is_catching_up()) {
        text = translation_for(TR_ONLINE_CATCHING_UP);
    }
    if (!text) {
        return;
    }
    int width = view.width - 2 * MARGIN < BANNER_WIDTH ? view.width - 2 * MARGIN : BANNER_WIDTH;
    int x = view.x + (view.width - width) / 2;
    int y = view.y + view.height - 64;
    ui_glass(x, y, width, 28);
    ui_glass(x, y, width, 28);
    ui_text_centered(text, x + 8, y + 9, width - 16, FONT_NORMAL_WHITE, 0);
}

static void layout(void)
{
    int x = view.x + MARGIN;
    int y = view.y + MARGIN;
    int width = view.width - 2 * MARGIN < ARMY_WIDTH ? view.width - 2 * MARGIN : ARMY_WIDTH;
    if (online_session_place() == ONLINE_PLACE_CITY) {
        // what the game itself says is drawn over everything
        int bottom = warning_bottom_left_of(x + width);
        y = bottom + 4 > y ? bottom + 4 : y;
        y = layout_blockade(x, y, width);
        y = layout_armies(x, y, width);
        y = layout_help(online_session_place_id(), x, y, width, ARMY_HEIGHT);
    } else {
        y += WAR_STATUS_HEIGHT + 4;
        cn_battle battle;
        if (online_empire_find_battle(online_session_place_id(), &battle) && !battle.is_over) {
            y = layout_help(battle.city, x, y, width, ONE_LINE_HEIGHT);
        }
    }
    window_online_notices_layout(x, y, width);
    layout_status();
    layout_signs();
    layout_banner();
}

static void find_view(void)
{
    city_view_get_viewport(&view.x, &view.y, &view.width, &view.height);
    if (view.y < TOP_MENU_HEIGHT) {
        view.height -= TOP_MENU_HEIGHT - view.y;
        view.y = TOP_MENU_HEIGHT;
    }
}

void window_online_hud_draw(void)
{
    if (online_session_is_open()) {
        find_view();
        ui_draw(layout);
    }
}

int window_online_hud_handle_input(const mouse *m, const hotkeys *h)
{
    if (!online_session_is_open()) {
        ui_forget_keys();
        return 0;
    }
    find_view();
    return ui_handle_input(layout, m, h);
}

int window_online_hud_get_tooltip(tooltip_context *c)
{
    if (!online_session_is_open()) {
        return 0;
    }
    ui_get_tooltip(c);
    return c->type != TOOLTIP_NONE;
}

static const uint8_t *find_alert(void)
{
    if (!online_session_is_open()) {
        return 0;
    }
    if (online_session_is_reconnecting()) {
        return translation_for(TR_ONLINE_RECONNECTING);
    }
    if (online_session_place() != ONLINE_PLACE_CITY) {
        return 0;
    }
    int64_t first = 0;
    const uint8_t *text = 0;
    for (int i = 0; i < cn_march_count(); i++) {
        cn_march march;
        if (cn_march_get(i, &march) && is_coming(&march) && (!text || march.arrives < first)) {
            first = march.arrives;
            text = online_text(TR_ONLINE_ARMY_APPROACHES, online_empire_city_name(march.to),
                online_text_until(march.arrives), 0);
        }
    }
    return text;
}

static void layout_alert(void)
{
    const uint8_t *text = find_alert();
    if (!text) {
        return;
    }
    int width = ui_text_width(text, FONT_NORMAL_WHITE) + 24;
    if (width > screen_width()) {
        width = screen_width();
    }
    int x = (screen_width() - width) / 2;
    int y = screen_height() - ALERT_HEIGHT;
    // nothing can be seen through it: most windows do not draw again what is behind
    ui_fill(x, y, width, ALERT_HEIGHT, 0xff701a10);
    ui_frame(x, y, width, ALERT_HEIGHT, COLOR_FONT_YELLOW);
    ui_text_centered(text, x + 8, y + 7, width - 16, FONT_NORMAL_WHITE, 0);
}

void window_online_hud_draw_alert(void)
{
    int is_shown = find_alert() && !window_is(WINDOW_CITY) && !window_is(WINDOW_CITY_MILITARY) &&
        !window_is(WINDOW_ONLINE_BATTLE) && !window_is(WINDOW_ONLINE_DEFENCE);
    if (is_shown) {
        ui_draw(layout_alert);
    } else if (is_alert_shown) {
        window_request_refresh();
    }
    is_alert_shown = is_shown;
}
