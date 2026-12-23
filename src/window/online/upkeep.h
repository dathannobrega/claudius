#ifndef WINDOW_ONLINE_UPKEEP_H
#define WINDOW_ONLINE_UPKEEP_H

#include "building/building.h"
#include "figure/formation.h"
#include "graphics/font.h"
#include "window/building/common.h"

/**
 * @file
 * What the windows of the original game show about the supplies of the legions and of the monuments, see
 * online/upkeep.h. Each function draws nothing, and says so with 0, in a single player game or where the rules ask
 * for nothing.
 */

/** @return 1 if there is something to say about the equipment of the legions of the city */
int window_online_upkeep_has_legions(void);

/** The state of the equipment of a legion, in one or two words, in the middle of the width */
void window_online_upkeep_draw_condition(const formation *m, int x, int y, int width, font_t font);

/** The row of the window of the legion, with its title */
void window_online_upkeep_draw_legion(const formation *m, int x_title, int x_value, int y);

/** What the legions use, how long it lasts, and what to do about it: up to three lines */
void window_online_upkeep_draw_legion_supplies(int x, int y, int width);

/** @return Height of the panel that goes below the window of the monument */
int window_online_upkeep_monument_blocks(const building *b);

void window_online_upkeep_draw_monument(const building_info_context *c);

#endif // WINDOW_ONLINE_UPKEEP_H
