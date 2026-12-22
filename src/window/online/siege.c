#include "siege.h"

#include "graphics/window.h"
#include "input/input.h"
#include "online/client/empire.h"
#include "online/client/net.h"
#include "online/client/session.h"
#include "online/client/text.h"
#include "window/online/ui.h"

#define WIDTH_BLOCKS 28
#define HEIGHT_BLOCKS 17
#define MARGIN 24
#define TEXT_WIDTH (WIDTH_BLOCKS * 16 - 2 * MARGIN)

static int64_t battle_id;

static const uint8_t *enemy_name(const cn_battle *battle)
{
    for (int i = 0; i < cn_march_count(); i++) {
        cn_march march;
        if (cn_march_get(i, &march) && march.battle == battle->id) {
            return online_empire_city_name(march.from);
        }
    }
    return translation_for(TR_ONLINE_ENEMY);
}

static void layout(void)
{
    cn_battle battle;
    if (!online_empire_find_battle(battle_id, &battle)) {
        return;
    }
    int is_attacker = battle.my_faction == SIM_FACTION_ATTACKER;
    const uint8_t *city = online_empire_city_name(battle.city);
    int x, y;
    ui_dialog(WIDTH_BLOCKS, HEIGHT_BLOCKS, online_text(is_attacker ? TR_ONLINE_SIEGE_OF : TR_ONLINE_CITY_UNDER_SIEGE,
        city, 0, 0), &x, &y);
    int bottom = y + HEIGHT_BLOCKS * 16 - 44;
    x += MARGIN;
    y += 58;
    const uint8_t *text = is_attacker ? online_text(TR_ONLINE_SIEGE_ATTACKER, city, 0, 0) :
        online_text(TR_ONLINE_SIEGE_DEFENDER, city, enemy_name(&battle), 0);
    y += 10 + ui_text_lines(text, x, y, TEXT_WIDTH, FONT_NORMAL_BLACK, 0);
    y += 10 + ui_text_lines(translation_for(is_attacker ? TR_ONLINE_SIEGE_ATTACKER_WINS :
        TR_ONLINE_SIEGE_DEFENDER_WINS), x, y, TEXT_WIDTH, FONT_NORMAL_BLACK, 0);
    ui_text(online_text(TR_ONLINE_ENDS_IN, online_text_until(battle.ends), 0, 0), x, y, FONT_NORMAL_BROWN, 0);

    int width = (TEXT_WIDTH - 16) / 2;
    if (ui_button("command battle", x, bottom, width, 27,
        translation_for(is_attacker ? TR_ONLINE_COMMAND_ATTACK : TR_ONLINE_COMMAND_DEFENCE),
        battle.is_over ? UI_DISABLED : UI_IMPORTANT)) {
        online_session_enter_battle(battle_id);
        return;
    }
    if (ui_button("not now", x + width + 16, bottom, width, 27, translation_for(TR_ONLINE_NOT_NOW), 0)) {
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
    if (window_is(WINDOW_ONLINE_SIEGE) &&
        (input_go_back_requested(m, h) || !online_empire_find_battle(battle_id, &battle))) {
        window_go_back();
    }
}

void window_online_siege_show(int64_t battle)
{
    battle_id = battle;
    window_type window = {
        WINDOW_ONLINE_SIEGE,
        draw_background,
        draw_foreground,
        handle_input,
        ui_get_tooltip
    };
    window_show(&window);
}
