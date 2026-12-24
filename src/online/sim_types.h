#ifndef ONLINE_SIM_TYPES_H
#define ONLINE_SIM_TYPES_H

#include <stddef.h>
#include <stdint.h>

/**
 * @file
 * Types that cross the boundary between the simulation (C) and the network/world layer (Rust).
 * Everything here is plain data. No game struct may ever cross this boundary.
 *
 * Mirrored in online/crates/sim-sys/src/types.rs. A change here must bump SIM_ABI_VERSION.
 */

#define SIM_ABI_VERSION 3
#define SIM_MAX_ARGS 16
#define SIM_MAX_TRIBUTE_PERCENT 50
#define SIM_MAX_TOWN_POPULATION 2000
#define SIM_MAX_TOWN_LEGIONS 6
#define SIM_MAX_TOWN_TOWERS 12

/** Everything that changes a city from the outside enters as a sim_input, applied at a tick boundary. */
typedef struct {
    uint16_t type;    /**< sim_input_type */
    uint8_t faction;  /**< Who issued it: SIM_FACTION_* */
    uint8_t argc;
    int32_t args[SIM_MAX_ARGS];
} sim_input;

/** Everything the outside needs to know about a city leaves as a sim_event. (tick, seq) is unique and deterministic. */
typedef struct {
    uint32_t tick;
    uint32_t seq;     /**< Index of the event within the tick */
    uint16_t type;    /**< sim_event_type */
    uint16_t argc;
    int32_t args[SIM_MAX_ARGS];
} sim_event;

/**
 * The numbers of the fights of a siege. The server sends those that are not the usual ones with each battle, so it can change
 * them without a new version of the game. What each one is, and how much it can be, is in online/war_rules.c. They are saved in
 * this order: new ones go at the end
 */
typedef enum {
    SIM_WAR_TRUCE_TICKS = 0,
    SIM_WAR_MARCH_SPEED = 1,
    SIM_WAR_DAMAGE_TO_ATTACKERS = 2,
    SIM_WAR_DAMAGE_TO_CITY = 3,
    SIM_WAR_DAMAGE_OF_BOLTS = 4,
    SIM_WAR_WALL_BLOW_TICKS = 5,
    SIM_WAR_WALL_BLOWS_OF_HEAVY_INFANTRY = 6,
    SIM_WAR_WALL_BLOWS_OF_OTHERS = 7,
    SIM_WAR_TOWER_STRENGTH = 8,
    SIM_WAR_WITHDRAWAL_TICKS = 9,
    SIM_WAR_WITHDRAWAL_WAIT_TICKS = 10,
    SIM_WAR_WITHDRAWAL_MORALE = 11,
    SIM_WAR_DAMAGE_IN_LINE_OF_ATTACKERS = 12,
    SIM_WAR_DAMAGE_IN_LINE_OF_CITY = 13,
    SIM_WAR_DAMAGE_BEHIND_LINE = 14,
    SIM_WAR_NUMBER_MAX = 15
} sim_war_number;

enum {
    SIM_FACTION_NONE = 0,
    SIM_FACTION_CITY = 1,      /**< The governor of the city, the defender in a battle */
    SIM_FACTION_ATTACKER = 2,  /**< The invading player in a battle */
    SIM_FACTION_ALLY = 3       /**< Of a legion that another player sent to help the city. The governor commands it: it never gives an order */
};

/* 64-bit references (shipment, order, march and battle ids) travel as two args: low, high. */
#define SIM_REF_LO(ref) ((int32_t) (uint32_t) ((uint64_t) (ref) & 0xffffffffu))
#define SIM_REF_HI(ref) ((int32_t) (uint32_t) ((uint64_t) (ref) >> 32))
#define SIM_REF(lo, hi) (((uint64_t) (uint32_t) (hi) << 32) | (uint32_t) (lo))

/**
 * Input type ranges:
 *   0x0001 - 0x3fff  city commands, sent by the governor (see online/command.h)
 *   0x4000 - 0x4fff  military commands, sent by the governor, or by either side in a battle
 *   0x8000 - 0xffff  system inputs, only ever created by the server
 */
#define SIM_INPUT_CITY_FIRST 0x0001
#define SIM_INPUT_MILITARY_FIRST 0x4000
#define SIM_INPUT_SYSTEM_FIRST 0x8000

typedef enum {
    /* Military: accepted from the governor in peace and from both factions in a battle.
     * The formation must belong to the faction that sent the input. */
    SIM_CMD_LEGION_MOVE = 0x4000,      /**< formation_id, x, y */
    SIM_CMD_LEGION_LAYOUT,             /**< formation_id, layout (FORMATION_*) */
    SIM_CMD_LEGION_RETURN,             /**< formation_id: back to the fort, or to the retreat point for the attacker */
    SIM_CMD_BATTLE_RETREAT_ALL,        /**< ordered retreat of the whole faction; attacker only */
    SIM_CMD_LEGION_RALLY,              /**< formation_id, x, y, layout: where the legion stands when the AI defends */
    SIM_CMD_DEFENSE_DOCTRINE,          /**< doctrine (SIM_DOCTRINE_*) */
    SIM_CMD_LEGION_WITHDRAW,           /**< formation_id, x, y: as SIM_CMD_LEGION_MOVE, but it also leaves its fight */
    SIM_CMD_LEGION_STANCE,             /**< formation_id, sim_stance: what it does by itself. In a siege it is for that siege, and in peace it is
                                            for the ones in which the AI defends */

    /* System: economy. `ref` is unique, the same ref is never applied twice. */
    SIM_SYS_TREASURY_CREDIT = 0x8000,  /**< ref_lo, ref_hi, amount */
    SIM_SYS_TREASURY_DEBIT,            /**< ref_lo, ref_hi, amount -> SIM_EVT_TREASURY_DEBITED */
    SIM_SYS_EXPORT,                    /**< ref_lo, ref_hi, resource, amount, by_sea -> SIM_EVT_EXPORTED */
    SIM_SYS_IMPORT,                    /**< ref_lo, ref_hi, resource, amount, by_sea -> SIM_EVT_IMPORTED */
    SIM_SYS_TRIBUTE,                   /**< tribute_lo, tribute_hi, resource, percent: from now on this part of what the land gives leaves the city at
                                            its source, to whoever beat it in a war. It replaces the tribute that there was for the resource.
                                            0 ends it, SIM_MAX_TRIBUTE_PERCENT is the most -> SIM_EVT_TRIBUTE */

    /* System: war */
    SIM_SYS_LEGION_DISPATCH = 0x8100,  /**< march_lo, march_hi, formation_id -> SIM_EVT_LEGION_DEPARTED */
    SIM_SYS_LEGION_RETURN,             /**< march_lo, march_hi, formation_id, alive, morale: the survivors come home */
    SIM_SYS_BATTLE_BEGIN,              /**< battle_lo, battle_hi, duration_ticks, damage_cap_percent, defender_control, attacker_control */
    SIM_SYS_BATTLE_ADD_LEGION,         /**< battle_lo, battle_hi, slot, figure_type, alive, max, morale, has_military_training,
                                            and if there is more: faction (SIM_FACTION_ATTACKER, or SIM_FACTION_ALLY with slots of their own),
                                            by_road: it did not wait in the city, it arrives now */
    SIM_SYS_BATTLE_CONTROL,            /**< faction, control (SIM_CONTROL_*) */
    SIM_SYS_BATTLE_FINISH,             /**< battle_lo, battle_hi, loot_resources_percent, loot_treasury_percent: cleans up after SIM_EVT_BATTLE_ENDED */
    SIM_SYS_SET_SHIELD,                /**< shield_active: only informs the city, protection is enforced by the server */
    SIM_SYS_BATTLE_NUMBERS,            /**< battle_lo, battle_hi, and pairs: sim_war_number, value. After SIM_SYS_BATTLE_BEGIN and before the
                                            first legion. Those that nobody tells are the usual ones */

    /* System: the governor */
    SIM_SYS_SET_ABSENCE = 0x8200,      /**< is_away: until he is back nothing gets worse by itself, see online/absence.h */

    /* System: the cities that the server governs */
    SIM_SYS_RAISE_TOWN = 0x8300        /**< population, legions, soldiers of each, has_walls, towers: only before the first tick, see online/town.h */
} sim_input_type;

enum { SIM_CONTROL_HUMAN = 0, SIM_CONTROL_AI = 1 };
/** What a legion does while nobody tells it anything else */
typedef enum {
    SIM_STANCE_NONE = 0, /**< It stands there and waits for orders, and the AI does with it what it thinks best */
    SIM_STANCE_HOLD = 1, /**< It keeps the place where it was sent, in line and with its front to the enemies. It only leaves it for somebody
                              who throws at it and is alone, and comes back */
    SIM_STANCE_MAX = 2
} sim_stance;

enum { SIM_DOCTRINE_DEFEND_GATES = 0, SIM_DOCTRINE_HOLD_CENTER = 1, SIM_DOCTRINE_AGGRESSIVE_SALLY = 2 };

typedef enum {
    SIM_EVT_NONE = 0,
    SIM_EVT_CITY_REPORT,         /**< monthly: year, month, population, treasury, culture, prosperity, peace, favor, unemployment_percent, food_months, wages, num_legions,
                                      tax_percent, taxed_percent: of the people, whom the collectors reach, happiness, owed: to Rome, see online/debt.h */
    SIM_EVT_CITY_LOST,           /**< reason: the scenario would have ended. The city is never deleted online */

    SIM_EVT_TREASURY_DEBITED = 0x100,   /**< ref_lo, ref_hi, requested, taken (all or nothing) */
    SIM_EVT_EXPORTED,            /**< ref_lo, ref_hi, resource, requested, removed (may be partial) */
    SIM_EVT_IMPORTED,            /**< ref_lo, ref_hi, resource, requested, stored (may be partial) */
    SIM_EVT_TRIBUTE,             /**< tribute_lo, tribute_hi, resource, amount: taken since the last one. Every month with something to report, and
                                      when the tribute changes or ends. Never during a battle: it waits until the city is at peace */

    SIM_EVT_LEGION_DEPARTED = 0x200,    /**< march_lo, march_hi, formation_id, figure_type, alive, max, morale, has_military_training. alive = 0 if it could not leave */
    SIM_EVT_LEGION_HOME,         /**< march_lo, march_hi, formation_id, alive */
    SIM_EVT_BATTLE_LEGION,       /**< battle_lo, battle_hi, faction, slot_or_formation, figure_type, initial, alive, morale: one per legion, right before SIM_EVT_BATTLE_ENDED */
    SIM_EVT_BATTLE_ENDED,        /**< battle_lo, battle_hi, winner (SIM_FACTION_*), reason (SIM_BATTLE_END_*), buildings_destroyed, buildings_before */
    SIM_EVT_BATTLE_LOOT,         /**< battle_lo, battle_hi, resource (0 = denarii), amount: one per resource taken, after SIM_SYS_BATTLE_FINISH */
    SIM_EVT_BATTLE_FINISHED      /**< battle_lo, battle_hi: always the last one. No trace of the battle is left but the damage */
} sim_event_type;

enum {
    SIM_BATTLE_END_ATTACKER_DEFEATED = 0,
    SIM_BATTLE_END_ATTACKER_RETREATED = 1,
    SIM_BATTLE_END_TIMEOUT = 2,
    SIM_BATTLE_END_OBJECTIVE_CAPTURED = 3,
    SIM_BATTLE_END_GARRISON_DEFEATED = 4
};

typedef enum {
    SIM_OK = 0,
    SIM_ERR_UNKNOWN_INPUT = 1,
    SIM_ERR_BAD_ARGS = 2,
    SIM_ERR_NOT_ALLOWED = 3,     /**< e.g. construction during a siege, or a formation of the other faction */
    SIM_ERR_REJECTED = 4,        /**< the game rules refused it: no money, blocked terrain... */
    SIM_ERR_DUPLICATE_REF = 5,
    SIM_ERR_BAD_SNAPSHOT = 6,
    SIM_ERR_VERSION = 7,
    SIM_ERR_NO_CITY = 8,
    SIM_ERR_BAD_MAP = 9
} sim_result;

typedef struct {
    uint32_t tick;
    int32_t year, month, day;
    int32_t population;
    int32_t treasury;
    int32_t culture, prosperity, peace, favor;
    int32_t unemployment_percent;
    int32_t num_legions;
    int32_t in_battle;
    int32_t is_coastal;              /**< ships can reach the city */
    int32_t resource_count;          /**< entries used in the arrays below, indexed by resource_type */
    int32_t stored[64];              /**< units in warehouses and granaries */
    int32_t produces[64];            /**< 1 if this land can produce the food or raw material */
} sim_summary;

typedef struct {
    int32_t formation_id;
    int32_t faction;
    int32_t figure_type;
    int32_t alive, max;
    int32_t morale;
    int32_t x, y;                    /**< standard position */
    int32_t layout;
    int32_t in_city;                 /**< 0 while on a march */
    int32_t has_military_training;
} sim_legion;

#endif // ONLINE_SIM_TYPES_H
