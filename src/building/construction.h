#ifndef BUILDING_CONSTRUCTION_H
#define BUILDING_CONSTRUCTION_H

#include "building/type.h"
#include "figure/type.h"
#include "map/grid.h"

typedef enum {
    AUTO_CYCLE_GROUP_TEMPLES,
    AUTO_CYCLE_GROUP_GARDENS,
    AUTO_CYCLE_GROUP_MAX
} auto_cycle_group;

void building_construction_reset_cycle_steps(void);

int building_construction_cycle_forward(void);

int building_construction_cycle_back(void);

int building_construction_type_can_cycle(building_type type);

int building_construction_type_num_cycles(building_type type);

int building_construction_type_cycle_steps(building_type type);

int building_construction_type_cycled_steps(building_type type);

void building_construction_set_cost(int cost);

void building_construction_set_type(building_type type, int setup_rotation);

void building_construction_clear_type(void);

int building_construction_is_auto_cycling(auto_cycle_group group);

void building_construction_toggle_auto_cycle(auto_cycle_group group);

int building_construction_can_rotate(void);

building_type building_construction_type(void);

int building_construction_cost(void);

int building_construction_size(int *x, int *y);

int building_construction_in_progress(void);

void building_construction_start(int x, int y, int grid_offset);

int building_construction_is_updatable(void);

void building_construction_cancel(void);

void building_construction_update(int x, int y, int grid_offset);

figure_type building_construction_nearby_enemy_type(grid_slice *slice);

void building_construction_offset_start_from_orientation(int *x, int *y, int size);

/** The player has finished choosing what to build and where. Sends the command, asking for a confirmation if needed */
void building_construction_place(void);

/**
 * Builds. This is what the command of the player does in the end, with nothing from the user interface
 * @param x_start, y_start, x_end, y_end In a single player game, the tiles where the mouse was. In an online city, see
 * CITY_CMD_CONSTRUCT
 * @param flags CITY_CONSTRUCT_*
 * @return 1 if anything has changed, 0 if it was not possible
 */
int building_construction_execute(building_type type, int x_start, int y_start, int x_end, int y_end, int flags);

/** Sets what is going to be built by a command, instead of what the player has selected */
void building_construction_prepare(building_type type, int rotation, int variant, int road_orientation);

/**
 * Changes the map as the preview does
 * @return What it would cost to build the type set with building_construction_prepare()
 */
int building_construction_measure(int x_start, int y_start, int x_end, int y_end);

/**
 * While an online city is being simulated the building selected by the player, its rotation and the camera do not exist
 */
void building_construction_enter_simulation(void);
void building_construction_leave_simulation(void);

/** @return The orientation of the camera that gives a meaning to the tile clicked */
int building_construction_view_orientation(void);

/** @return 1 if the player goes from one type to the other by rotating */
int building_construction_cycles_with(building_type type, building_type other_type);


int building_construction_can_place_on_terrain(int x, int y, int *warning_id);

void building_construction_record_view_position(int view_x, int view_y, int grid_offset);
void building_construction_get_view_position(int *view_x, int *view_y);
int building_construction_get_start_grid_offset(void);

void building_construction_reset_draw_as_constructing(void);
int building_construction_draw_as_constructing(void);
/** @brief to place a single wall tile at the given grid offset. since walls are being moved to building category,
* Every tile should be handled separately with individual building IDs
*/
int building_construction_place_wall(int grid_offset);

#endif // BUILDING_CONSTRUCTION_H


