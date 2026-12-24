#ifndef WINDOW_ONLINE_HUD_H
#define WINDOW_ONLINE_HUD_H

#include "graphics/tooltip.h"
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
/** @return 1 if the mouse is over something that says what it is */
int window_online_hud_get_tooltip(tooltip_context *c);

/** An army that comes or a lost connection, over the windows that hide the map. After the window was drawn */
void window_online_hud_draw_alert(void);

#endif // WINDOW_ONLINE_HUD_H
