#ifndef ONLINE_WAR_H
#define ONLINE_WAR_H

#include "building/building.h"
#include "core/buffer.h"
#include "figure/figure.h"
#include "online/sim_types.h"

/**
 * @file
 * Legions that leave and come back, and battles between two players inside a city.
 * Handles the military commands and the SIM_SYS_LEGION_* and SIM_SYS_BATTLE_* inputs.
 *
 * The legions of the invading player are formations with FORMATION_FACTION_INVADER and figures of the usual FIGURE_FORT_*
 * types with FIGURE_FACTION_INVADER. They only exist between SIM_SYS_BATTLE_BEGIN and SIM_SYS_BATTLE_FINISH.
 */

int war_apply(const sim_input *input);

/** Once per tick, after everything moved */
void war_update(void);

/** @return 1 during a siege, from SIM_SYS_BATTLE_BEGIN to SIM_SYS_BATTLE_FINISH. Civil commands are refused meanwhile */
int war_in_battle(void);

/** @return 1 while the invaders are hostile: from the arrival of the first one to SIM_EVT_BATTLE_ENDED */
int war_is_fighting(void);

void war_reset(void);
void war_save_state(buffer *buf);
int war_load_state(buffer *buf);

/* What the engine asks and tells. Without a battle or a march these change nothing */

/** The fort of a legion of the city is gone, and the legion with it */
void war_legion_deleted(int formation_id);

/** The soldier cannot walk from the entry of the city to the fort. @return 0 if this is not a matter of the online war */
int war_place_returning_soldier(figure *f);

/** @return 0 if enemies may not destroy what is there, because of the limit of damage of the battle */
int war_can_destroy(int grid_offset);

/** @return 0 if the fire may not take this building, for the same reason */
int war_can_burn(building *b);

/** Call before the building is destroyed by enemies or by fire */
void war_building_destroyed(building *b);

/** @return 1 if a soldier can be there. An invader without destroying anything */
int war_can_stand_at(int x, int y, int is_invader);

/* For the interface of the player. Nothing here changes the simulation */

typedef struct {
    uint32_t battle_lo;
    uint32_t battle_hi;
    int is_fighting;            /**< 0 before the first invader arrives and after the end */
    int has_ended;
    int winner;                 /**< SIM_FACTION_*, once it has ended */
    int end_reason;             /**< SIM_BATTLE_END_*, once it has ended */
    int ticks_left;
    int objective_x;            /**< Tile in the middle of what the invaders have to capture */
    int objective_y;
    int objective_radius;       /**< Distance in tiles from the objective at which a soldier counts */
    int capture_ticks;          /**< For how long the invaders have been holding the objective... */
    int capture_ticks_needed;   /**< ...and for how long they must */
    int buildings_before;
    int buildings_destroyed;
    int damage_cap_percent;
    int city_control;           /**< SIM_CONTROL_* */
    int attacker_control;       /**< SIM_CONTROL_* */
} war_battle_info;

/** @return 0 if there is no battle */
int war_get_battle(war_battle_info *info);

typedef struct {
    int formation_id;
    int slot;                   /**< Of the invading legion in its march, 0 for those of the city */
    int figure_type;
    int initial;                /**< Soldiers when the battle began */
    int alive;                  /**< Those that left alive included */
    int morale;
    int is_broken;              /**< It lost its courage and runs, it does not obey */
    int is_retreating;          /**< Leaving the city, for good */
} war_legion_info;

/**
 * Legions of the battle, in the order of the report
 * @param faction SIM_FACTION_*
 * @return Number of legions written
 */
int war_get_legions(int faction, war_legion_info *legions, int max);

/** Where a legion stands when the computer defends the city. @return 0 if the player did not choose a place */
int war_get_rally_point(int formation_id, int *x, int *y, int *layout);

/** @return SIM_DOCTRINE_* */
int war_get_defense_doctrine(void);

/** @return 1 if the city cannot be attacked now, according to the server */
int war_has_shield(void);

/** @return 1 if the legion is on its way to another city, fighting there or on its way back */
int war_is_legion_on_march(int formation_id);

/** @return 1 if a legion can take the layout: what the window of the legion offers */
int war_can_use_layout(int formation_id, int layout);

/** Side of the player of this computer, for what the mouse selects. SIM_FACTION_CITY unless changed */
void war_set_player_faction(int faction);
int war_get_player_faction(void);
int war_is_legion_of_player(int formation_id);

#endif // ONLINE_WAR_H
