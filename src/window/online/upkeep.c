#include "upkeep.h"

#include "building/monument.h"
#include "graphics/image.h"
#include "graphics/panel.h"
#include "graphics/text.h"
#include "online/client/text.h"
#include "online/upkeep.h"

#define MONUMENT_PANEL_BLOCKS 6

int window_online_upkeep_has_legions(void)
{
    upkeep_supplies supplies;
    return upkeep_get_legion_supplies(&supplies);
}

static int get_condition_text(const formation *m)
{
    switch (upkeep_get_legion_condition(m->id)) {
        case UPKEEP_BAD: return TR_ONLINE_UPKEEP_EQUIPMENT_BAD;
        case UPKEEP_WORN: return TR_ONLINE_UPKEEP_EQUIPMENT_WORN;
        default: return TR_ONLINE_UPKEEP_EQUIPMENT_GOOD;
    }
}

void window_online_upkeep_draw_condition(const formation *m, int x, int y, int width, font_t font)
{
    if (!m->num_figures) {
        return;
    }
    const uint8_t *text = online_text(TR_ONLINE_UPKEEP_EQUIPMENT_IS, translation_for(get_condition_text(m)), 0, 0);
    text_draw_centered(text, x, y, width, font, 0);
}

void window_online_upkeep_draw_legion(const formation *m, int x_title, int x_value, int y)
{
    int is_bad = upkeep_get_legion_condition(m->id) == UPKEEP_BAD;
    text_draw(translation_for(TR_ONLINE_UPKEEP_EQUIPMENT), x_title, y, FONT_NORMAL_BLACK, 0);
    text_draw(translation_for(get_condition_text(m)), x_value, y,
        is_bad ? FONT_NORMAL_PLAIN : FONT_NORMAL_BLACK, is_bad ? COLOR_FONT_RED : 0);
}

static const uint8_t *get_duration(int months)
{
    if (months >= UPKEEP_MAX_MONTHS) {
        return online_text(TR_ONLINE_UPKEEP_LONG_TIME, online_text_number(UPKEEP_MAX_MONTHS / 12), 0, 0);
    }
    if (months >= 24) {
        return online_text(TR_ONLINE_UPKEEP_YEARS, online_text_number(months / 12), 0, 0);
    }
    return months == 1 ? translation_for(TR_ONLINE_UPKEEP_ONE_MONTH) :
        online_text(TR_ONLINE_UPKEEP_MONTHS, online_text_number(months), 0, 0);
}

static void draw_lines(const uint8_t *text, int x, int y, int width, int is_alert)
{
    text_draw_multiline(text, x, y, width, 0, is_alert ? FONT_NORMAL_PLAIN : FONT_NORMAL_BLACK,
        is_alert ? COLOR_FONT_RED : 0);
}

void window_online_upkeep_draw_legion_supplies(int x, int y, int width)
{
    upkeep_supplies supplies;
    if (!upkeep_get_legion_supplies(&supplies)) {
        return;
    }
    if (supplies.grace_months) {
        draw_lines(online_text(TR_ONLINE_UPKEEP_LEGIONS_GRACE, get_duration(supplies.grace_months), 0, 0),
            x, y, width, 0);
    } else if (supplies.is_missing) {
        draw_lines(translation_for(supplies.is_stockpiled ? TR_ONLINE_UPKEEP_LEGIONS_STOCKPILED :
            TR_ONLINE_UPKEEP_LEGIONS_MISSING), x, y, width, 1);
    } else {
        draw_lines(online_text(TR_ONLINE_UPKEEP_LEGIONS_USE, get_duration(supplies.months_per_load),
            get_duration(supplies.months_left), 0), x, y, width, 0);
    }
}

int window_online_upkeep_monument_blocks(const building *b)
{
    return upkeep_needs_marble(b->type) && b->monument.phase == MONUMENT_FINISHED ? MONUMENT_PANEL_BLOCKS : 0;
}

/** What the monument gives less of while it is neglected, also because of its epithet */
static const uint8_t *get_loss_text(const building *b)
{
    int module = b->monument.upgrades;
    int loss;
    int loss_of_module = 0;
    switch (b->type) {
        case BUILDING_GRAND_TEMPLE_CERES:
            loss = TR_ONLINE_UPKEEP_LOSS_CARTS;
            loss_of_module = module == 1 ? TR_ONLINE_UPKEEP_LOSS_FOOD : 0;
            break;
        case BUILDING_GRAND_TEMPLE_NEPTUNE:
            loss = TR_ONLINE_UPKEEP_LOSS_FOUNTAINS;
            break;
        case BUILDING_GRAND_TEMPLE_MERCURY:
            loss = TR_ONLINE_UPKEEP_LOSS_GOODS;
            break;
        case BUILDING_GRAND_TEMPLE_MARS:
            loss = TR_ONLINE_UPKEEP_LOSS_FORTS;
            loss_of_module = module == 1 ? TR_ONLINE_UPKEEP_LOSS_FORT_COSTS :
                module == 2 ? TR_ONLINE_UPKEEP_LOSS_GOODS : 0;
            break;
        case BUILDING_GRAND_TEMPLE_VENUS:
            loss = TR_ONLINE_UPKEEP_LOSS_STOCKS;
            loss_of_module = module == 2 ? TR_ONLINE_UPKEEP_LOSS_FUN : 0;
            break;
        case BUILDING_PANTHEON:
            loss = TR_ONLINE_UPKEEP_LOSS_TEMPLE_COSTS;
            break;
        default:
            loss = TR_ONLINE_UPKEEP_LOSS_FUN;
            break;
    }
    return loss_of_module ? online_text(TR_ONLINE_UPKEEP_TWO_LOSSES, translation_for(loss),
        translation_for(loss_of_module), 0) : translation_for(loss);
}

void window_online_upkeep_draw_monument(const building_info_context *c)
{
    const building *b = building_get(c->building_id);
    int blocks = window_online_upkeep_monument_blocks(b);
    if (!blocks) {
        return;
    }
    int y_panel = c->y_offset + BLOCK_SIZE * c->height_blocks;
    outer_panel_draw(c->x_offset, y_panel, c->width_blocks, blocks);
    image_draw(resource_get_data(RESOURCE_MARBLE)->image.icon, c->x_offset + 18, y_panel + 16,
        COLOR_MASK_NONE, SCALE_NONE);
    int x = c->x_offset + 50;
    int y = y_panel + 18;
    int width = BLOCK_SIZE * c->width_blocks - 66;

    upkeep_supplies supplies;
    int months_until_neglected = upkeep_months_until_neglected(b->type);
    if (upkeep_is_neglected(b->type)) {
        draw_lines(online_text(TR_ONLINE_UPKEEP_NEGLECTED, get_loss_text(b), 0, 0), x, y, width, 1);
    } else if (!upkeep_get_monument_supplies(&supplies)) {
        draw_lines(translation_for(TR_ONLINE_UPKEEP_MONUMENTS_IDLE), x, y, width, 0);
    } else if (supplies.grace_months) {
        draw_lines(online_text(TR_ONLINE_UPKEEP_MONUMENTS_GRACE, get_duration(supplies.grace_months), 0, 0),
            x, y, width, 0);
    } else if (months_until_neglected) {
        draw_lines(online_text(supplies.is_stockpiled ? TR_ONLINE_UPKEEP_MONUMENTS_STOCKPILED :
            TR_ONLINE_UPKEEP_MONUMENTS_MISSING, get_duration(months_until_neglected), 0, 0), x, y, width, 1);
    } else {
        draw_lines(online_text(TR_ONLINE_UPKEEP_MONUMENTS_USE, get_duration(supplies.months_per_load),
            get_duration(supplies.months_left), 0), x, y, width, 0);
    }
}
