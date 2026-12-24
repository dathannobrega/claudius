#ifndef ONLINE_WAR_INTERNAL_H
#define ONLINE_WAR_INTERNAL_H

#include "figure/formation.h"
#include "map/grid.h"
#include "map/point.h"
#include "online/sim_types.h"

#include <stdint.h>

/**
 * @file
 * What war.c, war_march.c, war_battle.c and war_ai.c share
 */

#define WAR_MAX_MARCHES 32
#define WAR_MAX_RALLY_POINTS 32
#define WAR_MAX_ATTACKERS 12
#define WAR_MAX_ALLIES 12
#define WAR_MAX_PARTICIPANTS 48
#define WAR_NUM_REMEMBERED_REFS 128

typedef enum {
    WAR_REF_NONE = 0,
    WAR_REF_DISPATCH = 1,
    WAR_REF_RETURN = 2,
    WAR_REF_BATTLE_BEGIN = 3,
    WAR_REF_BATTLE_FINISH = 4,
    WAR_REF_KIND_MAX = 5
} war_ref_kind;

typedef enum {
    WAR_MARCH_NONE = 0,
    WAR_MARCH_LEAVING = 1,
    WAR_MARCH_AWAY = 2,
    WAR_MARCH_WAITING = 3,  /**< Outside, until the siege of its own city ends */
    WAR_MARCH_RETURNING = 4,
    WAR_MARCH_STATE_MAX = 5
} war_march_state;

typedef enum {
    WAR_PHASE_NONE = 0,
    WAR_PHASE_PREPARING = 1, /**< No invader has arrived yet */
    WAR_PHASE_FIGHTING = 2,
    WAR_PHASE_ENDED = 3,
    WAR_PHASE_MAX = 4
} war_phase;

/* All the state of the war is saved, hashed and validated as numbers of 32 bits, so there must be nothing else in here */

typedef struct {
    int32_t ref_lo;
    int32_t ref_hi;
    int32_t kind; /**< war_ref_kind */
} war_ref;

typedef struct {
    int32_t ref_lo;
    int32_t ref_hi;
    int32_t state;
    int32_t formation_id;
    int32_t has_fort;
    int32_t ticks; /**< in this state */
    int32_t figure_type;
    int32_t alive;
    int32_t max;
    int32_t morale;
    int32_t training;
} war_march;

typedef struct {
    int32_t formation_id;
    int32_t x;
    int32_t y;
    int32_t layout;
} war_rally_point;

typedef struct {
    int32_t faction;
    int32_t id; /**< In the events: the slot of the invading legions, the formation of those of the city */
    int32_t formation_id; /**< 0 once the legion does not exist */
    int32_t figure_type;
    int32_t initial;
    int32_t alive; /**< In the city */
    int32_t escaped; /**< Left the city alive */
    int32_t morale;
    /* What its commander has in mind when it is the computer */
    int32_t ai_order;
    int32_t ai_x;
    int32_t ai_y;
    int32_t ai_ticks;
} war_participant;

typedef struct {
    int32_t phase;
    int32_t ref_lo;
    int32_t ref_hi;
    int32_t ticks;
    int32_t duration;
    int32_t damage_cap;
    int32_t city_control;
    int32_t attacker_control;
    int32_t objective_x;
    int32_t objective_y;
    int32_t objective_size;
    int32_t capture_ticks;
    int32_t defeated_ticks; /**< For how long nobody has been defending the city */
    int32_t had_garrison;
    int32_t buildings_before;
    int32_t buildings_destroyed;
    int32_t winner;
    int32_t end_reason;
    int32_t ai_advance_x; /**< Where the legions of the computer that attacks gather before they go on. 0: not chosen yet */
    int32_t ai_advance_y;
    int32_t ai_advance_ticks;
    int32_t ai_strength; /**< Of the attackers, at their best */
    int32_t ai_defense_x; /**< Where the computer that defends expects them. 0: not chosen yet */
    int32_t ai_defense_y;
    int32_t num_participants;
    war_participant participants[WAR_MAX_PARTICIPANTS];
} war_battle;

/* What was added when the sieges became longer. Everything is 0 in one that began before that */
typedef struct {
    int32_t stage; /**< war_stage */
    int32_t wall_x; /**< The last wall, gate or tower that the attackers worked on. 0: none yet */
    int32_t wall_y;
    int32_t wall_ticks; /**< When that was, in ticks of the battle */
    int32_t ai_breach_x; /**< What the computer that attacks wants to bring down. 0: nothing */
    int32_t ai_breach_y;
    int32_t ai_inside_x; /**< The first tile behind it */
    int32_t ai_inside_y;
    int32_t ai_is_assault; /**< It has gathered in front of the walls, now it goes on whatever happens */
    int32_t ai_is_charging; /**< It formed up in front of the enemies, now it goes for them */
    int32_t ai_regroup_ticks; /**< For how long it has been waiting for the broken legions. 0: it is not */
    int32_t ai_num_regroups;
    int32_t ai_defense_ticks; /**< When the place to defend was chosen, in ticks of the battle */
    int32_t refuge_x[WAR_MAX_PARTICIPANTS]; /**< Where the legion runs to when it breaks. 0: not known yet */
    int32_t refuge_y[WAR_MAX_PARTICIPANTS];
} war_siege;

/* How the legions fight, which came later than the long sieges. Everything is 0 in a battle that began before that */
typedef struct {
    int32_t last_withdrawal_ends; /**< The last of all of them, in ticks of the battle */
    int32_t withdraws_until[WAR_MAX_PARTICIPANTS]; /**< In ticks of the battle: until then the legion runs from its fight */
    int32_t withdraws_again[WAR_MAX_PARTICIPANTS]; /**< And from then on it can do it again */
    int32_t stance[WAR_MAX_PARTICIPANTS]; /**< sim_stance */
    int32_t doing[WAR_MAX_PARTICIPANTS]; /**< war_stance_action: what the legion does because of its stance */
    int32_t doing_since[WAR_MAX_PARTICIPANTS]; /**< In ticks of the battle */
    int32_t post_x[WAR_MAX_PARTICIPANTS]; /**< Where its commander sent it. 0: nowhere yet, so there is no place to hold */
    int32_t post_y[WAR_MAX_PARTICIPANTS];
    int32_t post_layout[WAR_MAX_PARTICIPANTS];
    int32_t front[WAR_MAX_PARTICIPANTS]; /**< One more than where it looks while it holds its place. 0: it does not */
} war_tactics;

/**
 * Values of sim_war_number for this battle: there is place for more. A battle that began with an older version has fewer, and
 * those that it does not have are the usual ones. Everything is 0 in peace
 */
#define WAR_PLACES_FOR_NUMBERS 48

typedef struct {
    int32_t count;
    int32_t values[WAR_PLACES_FOR_NUMBERS];
} war_numbers;

/** In peace, for the sieges in which the computer defends the city */
typedef struct {
    int32_t formation_id;
    int32_t stance; /**< sim_stance */
} war_plan;

typedef struct {
    int32_t shield;
    int32_t doctrine;
    int32_t next_ref;
    war_ref refs[WAR_NUM_REMEMBERED_REFS];
    war_march marches[WAR_MAX_MARCHES];
    war_rally_point rally_points[WAR_MAX_RALLY_POINTS];
    war_battle battle;
    war_siege siege; /**< Some states end before it, */
    war_tactics tactics; /**< and others before this one */
    war_numbers numbers;
    war_plan plans[WAR_MAX_RALLY_POINTS];
} war_state;

extern war_state war;

/** @return The one of the two that fight: the allies of the city are on its side */
int war_side(int faction);

/** @return 0 if the formation is not a legion, of the city or of the invader */
formation *war_get_legion(int formation_id);

int war_was_ref_used(int32_t ref_lo, int32_t ref_hi, war_ref_kind kind);
void war_remember_ref(int32_t ref_lo, int32_t ref_hi, war_ref_kind kind);

const war_rally_point *war_find_rally_point(int formation_id);

/** @return SIM_OK if the legion would obey the order to go there, or another sim_result */
int war_check_move(const formation *m, int x, int y);

/** Orders, as the player gives them. @return sim_result */
int war_order_move(formation *m, int x, int y);
int war_order_layout(formation *m, int layout);
int war_order_return(formation *m);

/** @return 1 if it is an alive soldier of the formation */
int war_is_soldier_of(const figure *f, int formation_id);

/** Puts a soldier on another tile without walking */
void war_place_soldier(figure *f, int x, int y);

/* war_march.c */
int war_march_dispatch(const sim_input *input);
int war_march_return(const sim_input *input);
void war_march_update(void);
void war_march_legion_deleted(int formation_id);
int war_march_is_leaving(int formation_id);

/* war_battle.c */
int war_battle_begin(const sim_input *input);
int war_battle_add_legion(const sim_input *input);
int war_battle_control(const sim_input *input);
int war_battle_finish(const sim_input *input);
void war_battle_update(void);
void war_battle_legion_deleted(int formation_id);
/** The legion walks out of the city and does not come back */
void war_battle_retreat(formation *m);
int war_battle_retreat_all(void);
war_participant *war_battle_get_participant(int formation_id);
/** @return Distance in tiles to the building to capture */
int war_battle_distance_to_objective(int x, int y);
/**
 * A tile next to the building to capture where a legion can stand
 * @param index Of the legion, so that each one gets its own place
 */
int war_find_place_at_objective(int is_invader, int index, map_point *place);
/** @return 1 if it still has enough soldiers to come back to the fight after it broke */
int war_battle_can_rally(const war_participant *participant);
/** With this courage or less a legion that fights breaks */
#define WAR_BREAKING_MORALE 45
/** The soldiers of the legion stop fighting, and so does everybody who was in the same fight */
void war_battle_leave_fight(const formation *m);

/* war_path.c */

#define WAR_MAX_PATH (GRID_SIZE * 4)

typedef struct {
    int x;
    int y;
    int danger;      /**< Towers that can shoot there */
    int is_obstacle; /**< It has to be destroyed */
    int is_wall;     /**< It was built to be in the way */
} war_path_tile;

typedef struct {
    war_path_tile tiles[WAR_MAX_PATH]; /**< Without the first one */
    int length;
} war_path;

/** The way that costs an army the least, also through walls. Takes a millisecond. @return 0 if there is none */
int war_path_find(int x_from, int y_from, int x_to, int y_to, war_path *path);

/** @return 1 if it has to be destroyed to get through, and that takes a while: not the rubble of a wall */
int war_path_is_obstacle(int grid_offset);

/** @return 1 if it is part of a wall, a gate or a tower */
int war_is_wall(int grid_offset);

/* war_rules.c */
void war_rules_end_tick(void);

/** @return Its value in this battle */
int war_number(sim_war_number number);
/** All of them are the usual ones */
void war_reset_numbers(void);
int war_set_numbers(const sim_input *input);
int war_are_valid_numbers(const war_numbers *numbers);

int war_get_truce_ticks_left(void);

/* war_tactics.c */
int war_order_withdraw(formation *m, int x, int y);
/** @return 1 if it is running out of a fight right now */
int war_is_withdrawing(int formation_id);
int war_order_stance(formation *m, int stance);
/** Who stands in line looks there, unless he already fights: then he cannot turn */
void war_tactics_turn(formation *m, int direction);
void war_tactics_leave_line(const formation *m);
/** @return What a blow takes from who gets it, in percent: a legion that stands in line is strong in front and weak behind */
int war_blow_percentage(const figure *f, const figure *target);
/** A new legion of the battle: it has the stance that was chosen in peace */
void war_tactics_legion_added(const war_participant *participant);
/** Its commander told it to do something else, so what it did by itself is over */
void war_tactics_order_given(const formation *m, const sim_input *input);
void war_tactics_legion_deleted(int formation_id);
int war_are_valid_plans(const war_plan *plans);

/* war_ai.c */
void war_ai_update(void);

#endif // ONLINE_WAR_INTERNAL_H
