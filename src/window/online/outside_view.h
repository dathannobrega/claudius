#ifndef WINDOW_ONLINE_OUTSIDE_VIEW_H
#define WINDOW_ONLINE_OUTSIDE_VIEW_H

/**
 * @file
 * The goods that did not fit in the city, in piles on the free land where the road enters it, and the fire that a sack leaves
 * there. Only drawn: the simulation knows nothing about it, and the player can build over it.
 */

#include <stdint.h>

/** Once in each frame, before any tile is drawn */
void window_online_outside_view_prepare(void);

/** @return what is on this tile, or `image_id` if there is nothing */
int window_online_outside_view_image(int grid_offset, int image_id);

void window_online_outside_view_draw_fire(int x, int y, int grid_offset, float scale);

/** So many loads were taken or burned */
void window_online_outside_view_burn(int64_t city, int loads);

#endif // WINDOW_ONLINE_OUTSIDE_VIEW_H
