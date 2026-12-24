#ifndef ONLINE_CLIENT_PANELS_H
#define ONLINE_CLIENT_PANELS_H

#include "online/client/net.h"

/**
 * @file
 * Windows that the server describes: the texts in the language of the player, what he has already read and what he has
 * chosen in them. The window is window/online/panel.c.
 */

/** Panels, from 0 on. The server says in which order */
int online_panels_count(void);
int online_panels_get(int panel, cn_panel *out);
int online_panels_get_part(int panel, int index, cn_panel_part *out);
int online_panels_get_button(int panel, int index, cn_panel_button *out);

/** Those that the player has not opened since something in them changed */
int online_panels_unread(void);
/** @return the first one of them, or the first of all, or -1 if there is none */
int online_panels_first_unread(void);
/** Remembered in the computer of the player */
void online_panels_mark_read(int panel);

/** What is chosen in a part of the kind CN_PART_NUMBER: what the server proposed, until the player changes it */
int online_panels_chosen(int panel, int index);
void online_panels_choose(int panel, int index, int value);

/** Sends a button of the kind CN_ACT_ASK with everything that is chosen. @return the request, 0 if it could not be sent */
int online_panels_press(int panel, const cn_panel_button *button);

#endif // ONLINE_CLIENT_PANELS_H
