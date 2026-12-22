#ifndef ONLINE_CITY_PREVIEW_H
#define ONLINE_CITY_PREVIEW_H

/**
 * @file
 * Lets the user interface of an online city draw on the map what is going to be built.
 *
 * The original game previews a construction by changing the map itself: terrain, images, marks, routing distances. In an
 * online city that would change the simulation of this client only, and it would no longer match the one of the server.
 * So the first change of a preview keeps a copy of all of that memory, and the simulation puts it back before it does
 * anything. The preview has to be made again before the next frame is drawn: city_preview_is_active() tells.
 *
 * In a single player game these functions do nothing.
 */

/** Must be called before the user interface changes the map in any way. Keeps the changes that are already there */
void city_preview_protect(void);

/** As city_preview_protect(), but starts from the state of the simulation, without the changes of the last preview */
void city_preview_restart(void);

/** @return 1 if the map may have changes that are only for the player to see */
int city_preview_is_active(void);

/** Puts the state of the simulation back. Called by the simulation before it reads or changes anything */
void city_preview_discard(void);

#endif // ONLINE_CITY_PREVIEW_H
