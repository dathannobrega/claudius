#include "formation_effects.h"

#include "figure/formation.h"
#include "figure/properties.h"

#include <string.h>

/** soldier_launch_missile() looks for somebody who is nearer than 6 tiles */
#define RANGE_OF_LEGIONARIES 5

static int is_double_line(int layout)
{
    return layout == FORMATION_DOUBLE_LINE_1 || layout == FORMATION_DOUBLE_LINE_2;
}

static int is_single_line(int layout)
{
    return layout == FORMATION_SINGLE_LINE_1 || layout == FORMATION_SINGLE_LINE_2;
}

int online_formation_is_for(int figure_type, int layout)
{
    int is_infantry = figure_type == FIGURE_FORT_LEGIONARY || figure_type == FIGURE_FORT_INFANTRY;
    return layout == FORMATION_COLUMN ? is_infantry : is_single_line(layout) ? !is_infantry :
        is_double_line(layout) || layout == FORMATION_MOP_UP;
}

void online_formation_effect_get(int figure_type, int layout, online_formation_effect *effect)
{
    const figure_properties *soldier = figure_properties_for_type(figure_type);
    memset(effect, 0, sizeof(online_formation_effect));
    effect->attack = effect->standing_attack = effect->turned_attack = soldier->attack_value;
    effect->defence = effect->standing_defence = effect->turned_defence = soldier->defense_value;
    effect->missile_defence = effect->usual_missile_defence = soldier->missile_defense_value;
    switch (figure_type) {
        case FIGURE_FORT_LEGIONARY:
            effect->standing_attack += 4;
            effect->standing_defence += layout == FORMATION_COLUMN ? 5 : is_double_line(layout) ? 2 : 0;
            effect->turned_defence -= 4;
            effect->is_shield_wall = layout == FORMATION_COLUMN;
            effect->javelin_range = is_double_line(layout) ? RANGE_OF_LEGIONARIES : 0;
            break;
        case FIGURE_FORT_INFANTRY:
            effect->standing_attack += 2;
            effect->standing_defence += layout == FORMATION_COLUMN ? 3 : is_double_line(layout) ? 1 : 0;
            effect->turned_defence -= 2;
            effect->charge_bonus = 2;
            break;
        case FIGURE_FORT_MOUNTED:
            effect->charge_bonus = 4;
            break;
        case FIGURE_FORT_JAVELIN:
        case FIGURE_FORT_ARCHER:
            effect->missile_defence += is_single_line(layout) ? 4 : 0;
            break;
        default:
            break;
    }
}
