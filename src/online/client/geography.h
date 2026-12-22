#ifndef ONLINE_CLIENT_GEOGRAPHY_H
#define ONLINE_CLIENT_GEOGRAPHY_H

/**
 * @file
 * Where a place of the empire is in the picture of the empire map.
 *
 * The coordinates of the server are linear in longitude and latitude (see online/config/atlas.toml), as distances need.
 * The picture was drawn by hand: its scale changes from one sea to another. What is known is where some capes, islands
 * and mouths of rivers are in both, and the rest follows smoothly from them.
 */

/** Positions in thousandths of the width and height: those of the server, and those in the picture */
void online_geography_project(int x, int y, float *map_x, float *map_y);

/** Moves apart the places that would cover each other, and into the picture those that are beyond its edges */
void online_geography_separate(float *map_x, float *map_y, int count);

#endif // ONLINE_CLIENT_GEOGRAPHY_H
