#ifndef WINDOW_ONLINE_UPDATE_H
#define WINDOW_ONLINE_UPDATE_H

#include "input/hotkey.h"
#include "input/mouse.h"

/** The new version of the game: the question, the download, and what went wrong */
void window_online_update_show(void);

/**
 * For the main menu: looks for a new version, asks once, and then leaves a sign for who answered "later".
 * @return 1 if the input was used
 */
int window_online_update_handle_menu(const mouse *m, const hotkeys *h);
void window_online_update_draw_menu(void);

#endif // WINDOW_ONLINE_UPDATE_H
