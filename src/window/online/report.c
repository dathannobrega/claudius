#include "report.h"

#include "game/resource.h"
#include "graphics/window.h"
#include "input/input.h"
#include "online/client/empire.h"
#include "online/client/net.h"
#include "online/client/session.h"
#include "online/client/text.h"
#include "window/online/ui.h"

#define WIDTH_BLOCKS 30
#define HEIGHT_BLOCKS 24
#define MARGIN 24
#define TEXT_WIDTH (WIDTH_BLOCKS * 16 - 2 * MARGIN)
#define LOOT_COLUMNS 4
#define MAX_LOOT 12

static int64_t battle_id;

static int row(translation_key label, int64_t value, int x, int y)
{
    ui_text(translation_for(label), x, y, FONT_NORMAL_BLACK, 0);
    ui_text_right(online_text_number(value), x + TEXT_WIDTH / 2, y, TEXT_WIDTH / 2, FONT_NORMAL_BROWN, 0);
    return y + 20;
}

static void layout_loot(const cn_battle *battle, int is_attacker, int x, int y)
{
    ui_text(translation_for(is_attacker ? TR_ONLINE_LOOT_TAKEN : TR_ONLINE_LOOT_LOST), x, y, FONT_NORMAL_BLACK, 0);
    y += 20;
    ui_inner_panel(x, y, TEXT_WIDTH / 16, 7);
    int count = 0;
    for (int i = 0; i < 64 && count < MAX_LOOT; i++) {
        if (battle->loot[i] <= 0) {
            continue;
        }
        int left = x + 10 + count % LOOT_COLUMNS * ((TEXT_WIDTH - 20) / LOOT_COLUMNS);
        int top = y + 8 + count / LOOT_COLUMNS * 32;
        // the first one is money
        int resource = i ? i : RESOURCE_DENARII;
        ui_resource_icon(resource, left, top);
        ui_text_fit(online_text_number(battle->loot[i]), left + 32, top + 8, (TEXT_WIDTH - 20) / LOOT_COLUMNS - 36,
            FONT_NORMAL_WHITE, 0);
        ui_tooltip(left, top, 90, 28, online_text_resource(resource));
        count++;
    }
    if (!count) {
        ui_text(translation_for(TR_ONLINE_NOTHING), x + 12, y + 14, FONT_NORMAL_WHITE, 0);
    }
}

static void layout(void)
{
    static const translation_key reasons[] = {
        TR_ONLINE_END_ATTACKER_DEFEATED, TR_ONLINE_END_ATTACKER_RETREATED, TR_ONLINE_END_TIMEOUT,
        TR_ONLINE_END_OBJECTIVE_CAPTURED, TR_ONLINE_END_GARRISON_DEFEATED
    };
    cn_battle battle;
    if (!online_empire_find_battle(battle_id, &battle)) {
        return;
    }
    int is_attacker = battle.my_faction == SIM_FACTION_ATTACKER;
    int has_won = is_attacker == (battle.attacker_won != 0);
    int x, y;
    ui_dialog(WIDTH_BLOCKS, HEIGHT_BLOCKS, translation_for(has_won ? TR_ONLINE_VICTORY : TR_ONLINE_DEFEAT), &x, &y);
    int bottom = y + HEIGHT_BLOCKS * 16 - 44;
    x += MARGIN;
    y += 50;
    ui_text_centered(online_text(TR_ONLINE_SIEGE_OF, online_empire_city_name(battle.city), 0, 0), x, y, TEXT_WIDTH,
        FONT_NORMAL_BROWN, 0);
    y += 28;
    if (battle.reason >= 0 && battle.reason <= SIM_BATTLE_END_GARRISON_DEFEATED) {
        y += 8 + ui_text_lines(translation_for(reasons[battle.reason]), x, y, TEXT_WIDTH, FONT_NORMAL_BLACK, 0);
    }
    y = row(is_attacker ? TR_ONLINE_OWN_LOSSES : TR_ONLINE_ENEMY_LOSSES, battle.attacker_losses, x, y);
    y = row(is_attacker ? TR_ONLINE_ENEMY_LOSSES : TR_ONLINE_OWN_LOSSES, battle.defender_losses, x, y);
    y = row(TR_ONLINE_BUILDINGS_DESTROYED, battle.buildings_destroyed, x, y);
    layout_loot(&battle, is_attacker, x, y + 6);

    const online_city *city = online_empire_find_city(battle.city);
    int can_enter = city && city->net.mine && online_session_place() == ONLINE_PLACE_NONE;
    int width = (TEXT_WIDTH - 16) / 2;
    if (can_enter && ui_button("enter city", x, bottom, width, 27, translation_for(TR_ONLINE_ENTER_CITY), 0)) {
        online_session_enter_city(battle.city);
        return;
    }
    if (ui_button("close", can_enter ? x + width + 16 : x + (TEXT_WIDTH - width) / 2, bottom, width, 27,
        translation_for(TR_ONLINE_CLOSE), 0)) {
        window_go_back();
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
    cn_battle battle;
    if (window_is(WINDOW_ONLINE_REPORT) &&
        (input_go_back_requested(m, h) || !online_empire_find_battle(battle_id, &battle))) {
        window_go_back();
    }
}

void window_online_report_show(int64_t battle)
{
    battle_id = battle;
    window_type window = {
        WINDOW_ONLINE_REPORT,
        draw_background,
        draw_foreground,
        handle_input,
        ui_get_tooltip
    };
    window_show(&window);
}
