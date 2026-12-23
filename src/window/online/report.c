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
#define HEIGHT_BLOCKS 27
/** Whoever helped takes nothing and pays nothing */
#define HEIGHT_BLOCKS_HELPER 23
#define LOSSES_HEIGHT 20
#define MARGIN 24
#define TEXT_WIDTH (WIDTH_BLOCKS * 16 - 2 * MARGIN)
#define LOOT_COLUMNS 4
#define MAX_LOOT 12

static int64_t battle_id;

static int row(const uint8_t *label, int64_t value, int x, int y)
{
    ui_text_fit(label, x, y, TEXT_WIDTH - 60, FONT_NORMAL_BLACK, 0);
    ui_text_right(online_text_number(value), x + TEXT_WIDTH - 60, y, 60, FONT_NORMAL_BROWN, 0);
    return y + LOSSES_HEIGHT;
}

/** Every city that had legions there, but those of the player */
static int layout_allies(const cn_battle *battle, int x, int y)
{
    for (int i = 0; i < cn_helper_count(battle->id); i++) {
        cn_helper helper;
        if (!cn_helper_get(battle->id, i, &helper) || helper.mine) {
            continue;
        }
        // two armies of the same city are one row
        int is_known = 0;
        int losses = 0;
        for (int k = 0; k < cn_helper_count(battle->id); k++) {
            cn_helper other;
            if (cn_helper_get(battle->id, k, &other) && other.city == helper.city) {
                is_known |= k < i;
                losses += other.losses;
            }
        }
        if (!is_known) {
            y = row(online_text(TR_ONLINE_HELP_LOSSES_OF, online_empire_city_name(helper.city), 0, 0), losses, x, y);
        }
    }
    return y;
}

/** For whoever sent legions to help */
static void layout_thanks(const cn_battle *battle, int soldiers, int x, int y)
{
    translation_key key = soldiers <= 0 ? TR_ONLINE_HELP_REPORT_NONE :
        battle->attacker_won ? TR_ONLINE_HELP_REPORT_LOST : TR_ONLINE_HELP_REPORT_WON;
    y += ui_text_lines(online_text(key, online_empire_city_name(battle->city), 0, 0), x, y, TEXT_WIDTH,
        FONT_NORMAL_BLACK, 0) + 10;
    if (!battle->attacker_won) {
        ui_text_lines(translation_for(TR_ONLINE_HELP_REPORT_GLORY), x, y, TEXT_WIDTH, FONT_NORMAL_BROWN, 0);
    }
}

/** @return the soldiers of the player that lived, and fills how many did not */
static int count_own_help(const cn_battle *battle, int *losses)
{
    int soldiers = 0;
    *losses = 0;
    for (int i = 0; i < cn_helper_count(battle->id); i++) {
        cn_helper helper;
        if (cn_helper_get(battle->id, i, &helper) && helper.mine) {
            soldiers += helper.soldiers - helper.losses;
            *losses += helper.losses;
        }
    }
    return soldiers;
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

/** What the war was for */
static void layout_tribute(const cn_battle *battle, int is_attacker, int x, int y)
{
    cn_march march;
    if (!battle->attacker_won || !online_empire_find_march(battle->march, &march) || !march.demand) {
        return;
    }
    for (int i = 0; i < cn_tribute_count(); i++) {
        cn_tribute tribute;
        if (!cn_tribute_get(i, &tribute) || tribute.from != march.to || tribute.to != march.from ||
            tribute.resource != march.demand) {
            continue;
        }
        ui_resource_icon(tribute.resource, x, y);
        const uint8_t *text = online_text(is_attacker ? TR_ONLINE_TRIBUTE_WON : TR_ONLINE_TRIBUTE_LOST,
            online_text_number(tribute.percent), online_text_resource(tribute.resource),
            online_text_number((tribute.months + 11) / 12));
        ui_text_lines(text, x + 34, y, TEXT_WIDTH - 34, FONT_NORMAL_BROWN, 0);
        return;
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
    int is_helper = battle.my_faction == SIM_FACTION_ALLY;
    int has_won = is_attacker == (battle.attacker_won != 0);
    int blocks = is_helper ? HEIGHT_BLOCKS_HELPER : HEIGHT_BLOCKS;
    if (!is_attacker) {
        blocks += (cn_helper_count(battle.id) * LOSSES_HEIGHT + 15) / 16;
    }
    int x, y;
    ui_dialog(WIDTH_BLOCKS, blocks, translation_for(has_won ? TR_ONLINE_VICTORY : TR_ONLINE_DEFEAT), &x, &y);
    int bottom = y + blocks * 16 - 44;
    x += MARGIN;
    y += 50;
    ui_text_centered(online_text(TR_ONLINE_SIEGE_OF, online_empire_city_name(battle.city), 0, 0), x, y, TEXT_WIDTH,
        FONT_NORMAL_BROWN, 0);
    y += 28;
    if (battle.reason >= 0 && battle.reason <= SIM_BATTLE_END_GARRISON_DEFEATED) {
        y += 8 + ui_text_lines(translation_for(reasons[battle.reason]), x, y, TEXT_WIDTH, FONT_NORMAL_BLACK, 0);
    }
    int own_losses = is_attacker ? battle.attacker_losses : battle.defender_losses;
    int num_alive = is_helper ? count_own_help(&battle, &own_losses) : 0;
    y = row(translation_for(TR_ONLINE_OWN_LOSSES), own_losses, x, y);
    y = row(translation_for(TR_ONLINE_ENEMY_LOSSES), is_attacker ? battle.defender_losses + battle.ally_losses :
        battle.attacker_losses, x, y);
    if (is_helper) {
        y = row(online_text(TR_ONLINE_HELP_LOSSES_OF, online_empire_city_name(battle.city), 0, 0),
            battle.defender_losses, x, y);
    }
    if (!is_attacker) {
        y = layout_allies(&battle, x, y);
    }
    y = row(translation_for(TR_ONLINE_BUILDINGS_DESTROYED), battle.buildings_destroyed, x, y);
    if (is_helper) {
        layout_thanks(&battle, num_alive, x, y + 10);
    } else {
        layout_loot(&battle, is_attacker, x, y + 6);
        layout_tribute(&battle, is_attacker, x, y + 6 + 20 + 7 * 16 + 10);
    }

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
