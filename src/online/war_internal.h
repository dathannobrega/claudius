#ifndef ONLINE_WAR_INTERNAL_H
#define ONLINE_WAR_INTERNAL_H

#include "figure/formation.h"
#include "online/sim_types.h"

#include <stdint.h>

/**
 * @file
 * What war.c, war_march.c, war_battle.c and war_ai.c share
 */

#define WAR_MAX_MARCHES 32
#define WAR_MAX_RALLY_POINTS 32
#define WAR_MAX_ATTACKERS 12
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

typedef struct {
    int32_t shield;
    int32_t doctrine;
    int32_t next_ref;
    war_ref refs[WAR_NUM_REMEMBERED_REFS];
    war_march marches[WAR_MAX_MARCHES];
    war_rally_point rally_points[WAR_MAX_RALLY_POINTS];
    war_battle battle;
} war_state;

extern war_state war;

/** @return 0 if the formation is not a legion, of the city or of the invader */
formation *war_get_legion(int formation_id);

int war_was_ref_used(int32_t ref_lo, int32_t ref_hi, war_ref_kind kind);
void war_remember_ref(int32_t ref_lo, int32_t ref_hi, war_ref_kind kind);

const war_rally_point *war_find_rally_point(int formation_id);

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

/* war_ai.c */
void war_ai_update(void);

#endif // ONLINE_WAR_INTERNAL_H
