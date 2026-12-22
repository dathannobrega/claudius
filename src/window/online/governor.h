#ifndef WINDOW_ONLINE_GOVERNOR_H
#define WINDOW_ONLINE_GOVERNOR_H

#include "online/client/net.h"

/**
 * @file
 * What the player can do with another governor: the same buttons on the map of the empire and in the diplomacy.
 */

#define WINDOW_ONLINE_GOVERNOR_HEIGHT 58

typedef enum {
    ONLINE_GOVERNOR_NOTHING = 0,
    ONLINE_GOVERNOR_WRITE,       /**< The player wants to write to them. Whoever has the buttons knows where */
    ONLINE_GOVERNOR_ELSEWHERE    /**< Another window is open now */
} online_governor_action;

/** Part of a layout function, see ui.h. @param city where goods are sent to */
online_governor_action window_online_governor_buttons(const cn_governor *governor, int64_t city, int x, int y,
    int width);

/** Between them and the player, in a few words */
const uint8_t *window_online_governor_peace(const cn_governor *governor);

#endif // WINDOW_ONLINE_GOVERNOR_H
