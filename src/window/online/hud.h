#ifndef WINDOW_ONLINE_HUD_H
#define WINDOW_ONLINE_HUD_H

#include "input/hotkey.h"
#include "input/mouse.h"

/**
 * @file
 * What an online city or battle shows over the map, whatever the window: notices, armies that come, the state of the
 * connection. Nothing in a single player game.
 */

void window_online_hud_draw(void);
/** @return 1 if the mouse was used */
int window_online_hud_handle_input(const mouse *m, const hotkeys *h);

#endif // WINDOW_ONLINE_HUD_H
