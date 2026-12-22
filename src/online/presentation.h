#ifndef ONLINE_PRESENTATION_H
#define ONLINE_PRESENTATION_H

/**
 * @file
 * The engine calculates the images of the map together with the map itself: the same functions that choose the image of a
 * tile may change its terrain or what is built on it. Harmless in a single player game, but in an online city whatever
 * happens because the camera turns or a snapshot is loaded must not change the city.
 */

/** To be called before calculating images again. Remembers the map */
void presentation_begin_update(void);

/** Puts back everything about the map that the simulation reads, and leaves the new images and draw tiles */
void presentation_end_update(void);

#endif // ONLINE_PRESENTATION_H
