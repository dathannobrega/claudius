#ifndef ONLINE_CLIENT_BATTLE_INFO_H
#define ONLINE_CLIENT_BATTLE_INFO_H

#include "online/sim_types.h"

#include <stdint.h>

/**
 * @file
 * What the screens of the war need to know about the city that is loaded: the only place of the client that asks the
 * war of the simulation (online/war.h).
 */

typedef struct {
    int is_fighting;          /**< 0 before the first invader arrives and after the end */
    int has_ended;
    int attacker_won;
    int my_faction;           /**< The side of the player: SIM_FACTION_CITY or SIM_FACTION_ATTACKER */
    int is_enemy_human;       /**< The other side has a player giving orders now */
    int64_t millis_left;
    int has_objective;        /**< What the invaders have to capture is known */
    int objective_x;
    int objective_y;
    int objective_radius;
    int capture_percent;
    int64_t capture_millis;   /**< How long the invaders have held it, and for how long they need to */
    int64_t capture_millis_needed;
    int stage;                /**< war_stage: what they are fighting for */
    int is_garrison_broken;   /**< No legion of the city fights: it is lost if none comes back in time */
    int64_t garrison_millis_left;
    int64_t truce_millis_left; /**< Until then nobody can fight, 0 if they can */
    int breach_x;             /**< The wall that is being brought down, 0 if there is none */
    int breach_y;
    int buildings_destroyed;
    int damage_percent;       /**< Of all the buildings that there were */
    int damage_cap_percent;   /**< Not more than this can be destroyed, 0 if it is not known */
} online_battle_info;

typedef struct {
    int formation_id;
    int number;               /**< 1 for the first legion of its side */
    int64_t ally_city;        /**< Where it comes from if an ally of the city sent it, 0 for the others */
    int figure_type;
    int initial;
    int alive;
    int morale;
    int is_broken;            /**< It runs, and does not obey */
    int can_rally;            /**< Broken, but it will fight again */
    int is_fighting;
    int is_under_fire;
    int is_retreating;
    int layout;
    int x;
    int y;
    int image_id;             /**< Its standard */
    int name_group;
    int name_id;
} online_battle_legion;

/** @param battle The id of the battle of the city that was just loaded, 0 if it is at peace */
void online_battle_info_start(int64_t battle);
void online_battle_info_handle_event(const sim_event *event);

/** @return 0 if there is no battle */
int online_battle_info_get(online_battle_info *info);
/** @param faction SIM_FACTION_CITY, with those of its allies, or SIM_FACTION_ATTACKER @return Number of legions written */
int online_battle_info_legions(int faction, online_battle_legion *legions, int max);
int online_battle_info_my_faction(void);
/** @return 1 if the own legions help to defend the city of an ally: its governor commands them, and the player watches */
int online_battle_info_is_watching(void);
/** @return 0 if the legion runs, or leaves: it does not listen to orders */
int online_battle_info_obeys(int formation_id);

/** @return the formation of the legion of the own side with a soldier or with its standard in the tile, or 0 */
int online_battle_info_own_legion_at(int grid_offset);
int online_battle_info_can_use_layout(int formation_id, int layout);
void online_battle_info_go_to_own_legions(void);

/* The orders for the computer, when it has to defend the city */

/** @return 0 if the player did not choose a place for this legion */
int online_battle_info_rally_point(int formation_id, int *x, int *y, int *layout);
int online_battle_info_doctrine(void);

#endif // ONLINE_CLIENT_BATTLE_INFO_H
