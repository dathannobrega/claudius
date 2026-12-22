#include "hud.h"

#include "city/view.h"
#include "online/client/driver.h"
#include "online/client/empire.h"
#include "online/client/net.h"
#include "online/client/preferences.h"
#include "online/client/session.h"
#include "online/client/text.h"
#include "window/online/defence.h"
#include "window/online/notices.h"
#include "window/online/ui.h"
#include "window/online/war_view.h"

#define TOP_MENU_HEIGHT 24
#define MARGIN 8
#define ARMY_WIDTH 420
#define ARMY_HEIGHT 44
#define MAX_ARMIES 3
#define BANNER_WIDTH 380

static struct {
    int x;
    int y;
    int width;
    int height;
} view;

static int is_coming(const cn_march *march)
{
    if (march->mine || (march->state != CN_MARCH_MARCHING && march->state != CN_MARCH_WAITING)) {
        return 0;
    }
    return march->to == online_session_place_id();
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
        int button_width = width >= 360 ? 130 : 0;
        int text_width = width - 24 - button_width;
        const uint8_t *when = march.state == CN_MARCH_WAITING ? translation_for(TR_ONLINE_ARMY_AT_GATES) :
            online_text(TR_ONLINE_ARMY_ARRIVES_IN, online_text_until(march.arrives), 0, 0);
        ui_text_fit(online_text(TR_ONLINE_ARMY_OF, online_empire_city_name(march.from),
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

static void layout_status(void)
{
    if (!online_preferences_get()->show_status || online_session_is_reconnecting()) {
        return;
    }
    cn_stats stats;
    cn_get_stats(&stats);
    const uint8_t *text = online_text(stats.is_quic ? TR_ONLINE_STATUS : TR_ONLINE_STATUS_TCP,
        online_text_number(stats.rtt_ms), online_text_number(stats.buffered_ticks), 0);
    int width = ui_text_width(text, FONT_NORMAL_WHITE) + 16;
    int y = view.y + view.height - 26;
    ui_glass(view.x + MARGIN, y, width, 22);
    ui_text(text, view.x + MARGIN + 8, y + 6, FONT_NORMAL_WHITE, 0);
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
        y = layout_armies(x, y, width);
    } else {
        y += WAR_STATUS_HEIGHT + 4;
    }
    window_online_notices_layout(x, y, width);
    layout_status();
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
        return 0;
    }
    find_view();
    return ui_handle_input(layout, m, h);
}
