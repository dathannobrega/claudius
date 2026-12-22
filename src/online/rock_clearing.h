#ifndef ONLINE_ROCK_CLEARING_H
#define ONLINE_ROCK_CLEARING_H

#include "core/buffer.h"

/**
 * @file
 * In an online city the tool that clears land also takes rocks. They are paid when they are ordered, and it takes the
 * workers many days to break each of them. Only some are worked on at the same time, and the others wait for their turn. The
 * price, the days and how many at the same time are rules of the city, see online/sim_rules.h.
 *
 * Slopes, the cracks of an earthquake and the flags of the entry and the exit stay. In a single player game nothing here does
 * anything: rocks stay for ever, as in the original game.
 */

typedef struct {
    int can_be_ordered;
    int is_ordered;
    int is_waiting;     /**< until other rocks are gone */
    int percent_done;
    int days_left;      /**< until it is gone, also of a rock that waits */
} rock_clearing_info;

/** The orders for all the rocks between two tiles do not go beyond the most that can be ordered at the same time */
int rock_clearing_count(int x_start, int y_start, int x_end, int y_end);

/**
 * Orders all the rocks between two tiles. The caller pays them
 * @param also_last_of_mines Otherwise the last rock beside a mine or a quarry stays
 * @return Number of rocks ordered
 */
int rock_clearing_order(int x_start, int y_start, int x_end, int y_end, int also_last_of_mines);

/** @return 1 if a mine or a quarry would have no rock left beside it. It goes on working, but could not be built again */
int rock_clearing_takes_last_of_mine(int x_start, int y_start, int x_end, int y_end);

int rock_clearing_is_ordered(int grid_offset);
void rock_clearing_get_info(int grid_offset, rock_clearing_info *info);

void rock_clearing_advance_day(void);

void rock_clearing_reset(void);
void rock_clearing_save_state(buffer *buf);
int rock_clearing_load_state(buffer *buf);

#endif // ONLINE_ROCK_CLEARING_H
