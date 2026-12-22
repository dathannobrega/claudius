#ifndef BUILDING_CONSTRUCTION_CLEAR_H
#define BUILDING_CONSTRUCTION_CLEAR_H

#include "graphics/color.h"

/**
 * Selects how many tiles would be cleared by clear land
 * @param x_start Start X
 * @param y_start Start Y
 * @param x_end End X
 * @param y_end End Y
 * @return Number of tiles cleared
 */
unsigned int building_construction_clear_select(int x_start, int y_start, int x_end, int y_end);

/**
 * Clears land
 * @param x_start Start X
 * @param y_start Start Y
 * @param x_end End X
 * @param y_end End Y
 * @param flags CITY_CONSTRUCT_*: whether forts, monuments and bridges are cleared too. Otherwise they stay
 * @return Number of tiles cleared
 */
unsigned int building_construction_clear_land(int x_start, int y_start, int x_end, int y_end, int flags);

/**
 * Tells what the player has to be asked about before the land is cleared
 * @param has_mini_monument Set to 1 if there are monuments which are cleared without asking
 * @return CITY_CONSTRUCT_FORTS, CITY_CONSTRUCT_MONUMENTS or CITY_CONSTRUCT_BRIDGES, 0 for nothing
 */
int building_construction_clear_land_dialog(int x_start, int y_start, int x_end, int y_end, int *has_mini_monument);

/**
 * Asks the player whether forts, monuments and bridges have to be cleared too
 * @param on_answer Called with the CITY_CONSTRUCT_* flags of the answer. Before returning, if there is nothing to ask
 */
void building_construction_ask_clear_land(int x_start, int y_start, int x_end, int y_end, void (*on_answer)(int flags));

/**
 * Gets the color used for highlighting clearing or repairing land
 * @return Color
 */
color_t building_construction_clear_color(void);

/**
 *@brief Repairs land and buildings on that land.
 *
 * @param measure_only if `1`, the function only calculates the cost and number of buildings that would be repaired without actually performing the repairs.
 * @param x_start Start X
 * @param y_start Start Y
 * @param x_end End X
 * @param y_end End Y
 * @param buildings_count Pointer to store the number of buildings that would be repaired
 * @return The total cost of repairs
 */
int building_construction_repair_land(int measure_only, int x_start, int y_start, int x_end, int y_end, int *buildings_count);

/**
 * Tells the player what the repairs cost and asks for a confirmation
 * @param on_answer Called with CITY_CONSTRUCT_REPAIR, or with 0 if the player refuses or there is nothing to repair
 */
void building_construction_ask_repair_land(int x_start, int y_start, int x_end, int y_end, void (*on_answer)(int flags));

#endif // BUILDING_CONSTRUCTION_CLEAR_H
