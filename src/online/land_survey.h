#ifndef ONLINE_LAND_SURVEY_H
#define ONLINE_LAND_SURVEY_H

#include <stdint.h>

/**
 * @file
 * How much room a land leaves for a city. The generator of lands checks its work with this, and the tests check the generator.
 *
 * Trees, shrubs and roads count as room, because anybody can remove them. Rocks, water, elevations, ramps, marshes and
 * beaches do not.
 */

/** Smaller pieces of land are of no use */
#define LAND_SURVEY_MIN_POCKET 25

typedef struct {
    int32_t size;           /**< tiles of the map */
    int32_t free;           /**< tiles with room for a building */
    int32_t main_piece;     /**< tiles of the largest piece that can be reached by land from the entry of the road */
    int32_t main_room;      /**< tiles of the largest piece, of the same kind, in which a building of 3x3 can be moved around */
    int32_t second_piece;   /**< tiles of the largest piece that can only be reached with a bridge, or not at all */
    int32_t pockets;        /**< pieces of at least LAND_SURVEY_MIN_POCKET tiles, without the main one */
    int32_t pocket_tiles;
    int32_t rock;
    int32_t water;
    int32_t raised;         /**< elevations and ramps */
    int32_t is_exit_reached; /**< by land, from the entry */
} land_survey;

enum {
    LAND_PIECE_NONE = 0,
    LAND_PIECE_OTHER = 1,
    LAND_PIECE_MAIN = 2
};

/** @param pieces If not 0, receives a LAND_PIECE_* for each tile of the grid */
void land_survey_measure(land_survey *survey, uint8_t *pieces);

#endif // ONLINE_LAND_SURVEY_H
