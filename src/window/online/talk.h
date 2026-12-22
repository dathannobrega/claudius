#ifndef WINDOW_ONLINE_TALK_H
#define WINDOW_ONLINE_TALK_H

#include <stdint.h>

/**
 * @file
 * What is said in the empire, in the own alliance and in private with another governor, and a field to write. It is part
 * of the map of the empire and of the diplomacy: both show the same.
 */

/** Part of a layout function, see ui.h, over something dark. `corner`: width of the place at the right of the tabs that
 *  is left for something else */
void window_online_talk_layout(int x, int y, int width, int height, int corner);

/** The next time that it is seen. @param with an account, or 0 for the own alliance */
void window_online_talk_choose(int64_t with);

/** @return 1 if the player is reading what this account, or the own alliance, writes */
int window_online_talk_shows(int64_t with);

/** Everything that has not been read, also what was said in the empire */
int window_online_talk_unread(void);

/** Another server */
void window_online_talk_forget(void);

#endif // WINDOW_ONLINE_TALK_H
