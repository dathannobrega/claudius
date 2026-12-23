#ifndef WINDOW_ONLINE_GREAT_WORK_H
#define WINDOW_ONLINE_GREAT_WORK_H

#include "online/client/net.h"

/**
 * @file
 * The great work of the season: one of the tabs of goals.c, and what is seen of it on the map of the empire
 */

/** What the tab shows from here on is not what it showed before */
void window_online_great_work_reset(void);
/** @param width At least 640. The height is that of the tab: 442 */
void window_online_great_work_layout(int x, int y, int width);

/** Of a sign on the map, around the point where it stands */
#define WINDOW_ONLINE_GREAT_WORK_SIGN_RADIUS 28
/** As much of it as is built. In the middle at the bottom of the picture is the point */
void window_online_great_work_draw_sign(int kind, int stages_done, int stages, int x, int y);

#endif // WINDOW_ONLINE_GREAT_WORK_H
