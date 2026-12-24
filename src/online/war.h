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
 *
 * The legions that an ally of the city sent are formations with FORMATION_FACTION_ALLY and the same figures as those of the
 * city, for as long. The city commands them, but they have no fort: they camp near its heart.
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

/* How the fights of a siege differ from the other ones. They change nothing outside of it, see war_rules.c */

/** @return Whom a soldier attacks who looks for enemies by himself, 0 if nobody is close enough */
int war_find_target(const figure *f, int max_distance);

/**
 * What a sim_war_number is
 * @param name As in the configuration of the server
 * @return 0 if there is no such number
 */
int war_describe_number(int number, const char **name, int *usual, int *min, int *max);

/** @return 0 if one of the two is running away, and the other cannot stop him */
int war_can_catch(const figure *f, const figure *opponent);

/** @return 1 in the first minute of a siege: they arrive and get their orders, and nobody can fight yet */
int war_is_truce(void);

/** @return Speed of a soldier, both in hundredths of the slowest one */
int war_march_speed(const figure *f, int speed);

/** @return What a blow takes from the soldier who gets it */
int war_blow_damage(const figure *f, const figure *target, int damage);

/** @return What a missile takes from the soldier who gets it */
int war_missile_damage(const figure *missile, const figure *target, int damage);

/** @return Where a soldier begins his next blow: the ones of a siege take longer */
int war_first_image_of_blow(const figure *f, int offset);

/**
 * An invader works to bring down what is in his way
 * @param strength How much it resists. Changed if it is another in a siege
 * @return 1 if it loses one point of it now
 */
int war_does_breach(const figure *f, int grid_offset, int *strength);

/** @return 1 if a broken legion runs to its standard, behind its own lines, instead of to its fort or camp */
int war_has_refuge(int formation_id);

/** @return How much of the change of courage of all the legions there is, when one of them breaks */
int war_shared_morale(int amount);

/* For the interface of the player. Nothing here changes the simulation */

/** What they are fighting for */
typedef enum {
    WAR_STAGE_APPROACH = 0,     /**< The attackers are on their way */
    WAR_STAGE_BREACH = 1,       /**< They are in front of the walls */
    WAR_STAGE_STREETS = 2,      /**< They are inside, or there were no walls */
    WAR_STAGE_HEART = 3,        /**< They are where they win by staying */
    WAR_STAGE_MAX = 4
} war_stage;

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
    int stage;                  /**< war_stage */
    int rout_ticks;             /**< For how long nobody has been defending the city... */
    int rout_ticks_needed;      /**< ...and when it is lost because of that */
    int wall_x;                 /**< What the attackers are bringing down, 0 if nothing */
    int wall_y;
    int truce_ticks_left;       /**< Until then nobody can fight */
} war_battle_info;

/** @return 0 if there is no battle */
int war_get_battle(war_battle_info *info);

typedef struct {
    int formation_id;
    int faction;                /**< SIM_FACTION_CITY, SIM_FACTION_ATTACKER or SIM_FACTION_ALLY */
    int slot;                   /**< As the server knows a legion of another player, 0 for those of the city */
    int figure_type;
    int initial;                /**< Soldiers when the battle began */
    int alive;                  /**< Those that left alive included */
    int morale;
    int is_broken;              /**< It lost its courage and runs, it does not obey */
    int can_rally;              /**< It will fight again if it is left alone for a while */
    int is_retreating;          /**< Leaving the city, for good */
} war_legion_info;

/**
 * Legions of the battle, in the order of the report
 * @param faction SIM_FACTION_CITY, with those of its allies, or SIM_FACTION_ATTACKER
 * @return Number of legions written
 */
int war_get_legions(int faction, war_legion_info *legions, int max);

/** What the order to withdraw, SIM_CMD_LEGION_WITHDRAW, would do now */
typedef enum {
    WAR_WITHDRAWAL_IMPOSSIBLE = 0,  /**< There is no battle, or the legion is not in it */
    WAR_WITHDRAWAL_NO_FIGHT = 1,    /**< It just goes there, as with any order to move, and at no cost */
    WAR_WITHDRAWAL_READY = 2,       /**< It leaves its fight, for a little courage */
    WAR_WITHDRAWAL_GOES_ON = 3,     /**< It is doing it right now, and can still be sent somewhere else */
    WAR_WITHDRAWAL_TOO_SOON = 4,    /**< It did it a moment ago and fights again. The order is refused */
    WAR_WITHDRAWAL_BROKEN = 5,      /**< It lost its courage and obeys nobody until it rallies */
    WAR_WITHDRAWAL_MAX = 6
} war_withdrawal_state;

typedef struct {
    int state;                  /**< war_withdrawal_state */
    int ticks_left;             /**< Until it could leave another fight */
    int morale_cost;
} war_withdrawal;

void war_get_withdrawal(int formation_id, war_withdrawal *withdrawal);

/** What a legion with a stance is doing by itself */
typedef enum {
    WAR_STANCE_IN_PLACE = 0,        /**< It is where it was told to be, or on its way back */
    WAR_STANCE_OBEYS = 1,           /**< It goes where it was told, and does nothing else until it is there */
    WAR_STANCE_ATTACKS = 2,         /**< It left its place to go for somebody */
    WAR_STANCE_ACTION_MAX = 3
} war_stance_action;

typedef struct {
    int can_choose;             /**< 0 if it is not there, or belongs to somebody who does not command it here */
    int stance;                 /**< sim_stance: the one of this siege, or in peace the one for when the computer defends */
    int action;                 /**< war_stance_action, only in a siege */
    int front;                  /**< Direction from 0 to 7, or -1 while it does not stand in line */
    int damage_in_line;         /**< What a blow takes from it while it does, in percent of the usual */
    int damage_behind_line;     /**< The same for the blows on its back */
} war_stance_info;

void war_get_stance(int formation_id, war_stance_info *info);

/** @return Where a legion that holds its place looks, -1 if it does not */
int war_front(int formation_id);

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
