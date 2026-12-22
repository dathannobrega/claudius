#ifndef GAME_UNDO_H
#define GAME_UNDO_H

#include "building/building.h"

int game_can_undo(void);

void game_undo_disable(void);

void game_undo_add_building(building *b);

void game_undo_adjust_building(building *b);

void game_undo_record_building_type(building *b);

void game_undo_restore_building_types(void);

int game_undo_contains_building(int building_id);

void game_undo_restore_building_state(void);

void game_undo_restore_map(int include_properties);

int game_undo_start_build(building_type type);

void game_undo_finish_build(int cost);

void game_undo_perform(void);

void game_undo_reduce_time_available(void);

/**
 * Keeps a copy of the map: what game_undo_restore_map() goes back to
 */
void game_undo_backup_map(void);

/**
 * Forgets the last construction. In an online city nothing can be undone, and the simulation looks at this list
 */
void game_undo_forget(void);

#endif // GAME_UNDO_H
