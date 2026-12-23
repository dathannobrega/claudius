#ifndef ONLINE_CITY_COMMAND_H
#define ONLINE_CITY_COMMAND_H

#include "building/building.h"
#include "city/resource.h"
#include "city/trade_policy.h"
#include "figure/formation.h"
#include "game/resource.h"
#include "online/sim_types.h"

/**
 * @file
 * The commands of the governor: construction, storage, finances, religion... (0x0001 - 0x3fff)
 *
 * The first part is the protocol: what the server accepts from a client. The second part are the functions the user
 * interface calls. Every one of them fills a command and gives it to command_send(), so in a single player game it is
 * applied before the function returns, and in an online city it is applied some ticks later, or never.
 */

/**
 * Conventions of the arguments:
 *
 * - `building` stands for TWO arguments: building_id, grid_offset (the `grid_offset` field of the building:
 *   x + y * 162 plus the border of the map). Both must match, so a command never reaches a building that took the place
 *   of the one the player saw. building_id may be 0: then it is the building that covers the tile grid_offset (for
 *   scripts and bots). It is always the main part of a building with several parts.
 * - `on` is 0 or 1 and is the state wanted, not a toggle: sending the same command twice is harmless.
 * - `value, relative`: relative 0 sets the value, relative 1 adds it to the current one. The result is always brought
 *   back into the allowed range.
 * - `resource` is a resource_type, 1 to RESOURCE_MAX - 1.
 *
 * Results: SIM_ERR_BAD_ARGS for arguments that can never be valid (wrong count, out of range, no such building),
 * SIM_ERR_REJECTED when the rules of the game refuse it now (no money, blocked terrain, festival already planned),
 * SIM_ERR_NOT_ALLOWED when this city can not do it (building not available, siege in progress).
 *
 * "Not in debt" means a treasury above -5000 denarii, the limit of the original game for construction. For the commands
 * marked with (*) that limit only exists online: the original game lets the player go below it.
 */
typedef enum {
    /* ---- Map ---- */

    /** type, x1, y1, x2, y2, rotation, variant, road_orientation, flags
     * Builds, clears or repairs, as dragging the mouse from (x1, y1) to (x2, y2).
     * type: building_type. Besides the buildings: BUILDING_CLEAR_LAND, BUILDING_REPAIR_LAND, BUILDING_ROAD,
     *   BUILDING_WALL, BUILDING_AQUEDUCT, BUILDING_DRAGGABLE_RESERVOIR, BUILDING_HIGHWAY, BUILDING_LOW_BRIDGE,
     *   BUILDING_SHIP_BRIDGE, BUILDING_HOUSE_VACANT_LOT, BUILDING_PLAZA, BUILDING_GARDENS...
     * x, y: map tiles. For a building it is always its northern corner (lowest x and y), whatever the camera shows.
     *   The center for BUILDING_DRAGGABLE_RESERVOIR, the shore for a bridge.
     *   Only what is dragged (roads, walls, aqueducts, reservoirs, highways, houses, gardens, clearing...) uses both
     *   tiles. For everything else send the same tile twice.
     * rotation: 0 to 3. Orientation of forts, warehouses, hippodromes, statues...
     * variant: 0 to 63. Look of columns, watchtowers, roadblocks, paths, hedges... Only the remainder counts.
     * road_orientation: 1 or 2. Direction of gatehouses and triumphal arches with no road to follow.
     * flags: CITY_CONSTRUCT_*: the answers to the dialogs that the game shows. Whatever needs an answer that is not
     *   there is left as it is, as if the player had said no. BUILDING_REPAIR_LAND does nothing without its flag.
     * Rules: type available in the menu of this city, not in debt and the price does not lead beyond that limit (*)
     *   (wells can still be built, up to 5, and online the first forum), free terrain, no enemies nearby, and whatever
     *   each type demands. Houses, gardens... build where they can and skip the other tiles, as the original game.
     * SIM_ERR_REJECTED if nothing at all was built. A herd that rests in the way moves, so it may work the next time.
     * In a single player game the tiles are the ones under the mouse and depend on the camera, as in the original */
    CITY_CMD_CONSTRUCT = 0x0001,
    /** grid_offset: rebuilds what was in this tile of rubble. Rules: it can be repaired, it does not burn, not in debt (*) */
    CITY_CMD_REPAIR = 0x0002,

    /* ---- One building ---- */

    /** building, on. Rules: a building with workers */
    CITY_CMD_BUILDING_MOTHBALL = 0x0100,
    /** building, on: on stops the works. Rules: an unfinished monument */
    CITY_CMD_MONUMENT_HALT = 0x0101,
    /** building, on: keep the goods instead of delivering them. Rules: a farm, mine, quarry, wharf... */
    CITY_CMD_INDUSTRY_STOCKPILE = 0x0102,
    /** building, resource, on: whether the building takes it.
     * Rules: market, tavern, mess hall, caravanserai, lighthouse, temple of Ceres or Venus, dock; and a good it uses */
    CITY_CMD_DISTRIBUTION_GOOD = 0x0103,
    /** building, on: all the goods. Rules: as CITY_CMD_DISTRIBUTION_GOOD */
    CITY_CMD_DISTRIBUTION_ALL = 0x0104,
    /** building, trade_route_id, on: whether the ships of this route may use the dock. Rules: dock, open sea route */
    CITY_CMD_DOCK_ROUTE = 0x0105,
    /** building, priority (PRIORITY_*, 0 to 6). Rules: barracks or grand temple of Mars */
    CITY_CMD_BARRACKS_PRIORITY = 0x0106,
    /** building, on: whether weapons may be delivered. Rules: barracks or grand temple of Mars */
    CITY_CMD_BARRACKS_DELIVERY = 0x0107,
    /** building, permission (PERMISSION_*, 1 to 10), on: who may pass.
     * Rules: roadblock, gate, gatehouse, triumphal arch, bridge, granary or warehouse */
    CITY_CMD_ROADBLOCK_PERMISSION = 0x0108,
    /** building, on: everybody, or nobody */
    CITY_CMD_ROADBLOCK_ALL = 0x0109,
    /** building, resource, state, quantity
     * state: BUILDING_STORAGE_STATE_* (0 no, 1 accept, 2 get, 3 maintain), -1 keeps it, -2 next one, -3 previous one.
     * quantity: 4 to 32 in steps of 4, -1 keeps it, -2 next one, -3 previous one.
     * Rules: granary (only food) or warehouse */
    CITY_CMD_STORAGE_RESOURCE = 0x010a,
    /** building, on: accept every resource, or none */
    CITY_CMD_STORAGE_ALL = 0x010b,
    /** building, on: empty it */
    CITY_CMD_STORAGE_EMPTY = 0x010c,
    /** building, permission (BUILDING_STORAGE_PERMISSION_*, 0 to 11), on: who may take goods from it */
    CITY_CMD_STORAGE_PERMISSION = 0x010d,
    /** building, resource, source_building_id, destination_building_id, condition (ORDER_CONDITION_*), threshold
     * Any of them may be -1 to keep it. Source and destination may be 0: none. Condition: 0 to 3, -2 the next one.
     * Threshold: 0 to 40, -2 the next one, -3 the previous one.
     * Rules: depot. Source and destination are granaries (only for food) or warehouses. The resource can not change
     * while carts are out. With all of them -1 it only drops the storages that no longer handle the resource */
    CITY_CMD_DEPOT_ORDER = 0x010e,
    /** building, figure_id: calls back this cart, or all of them with 0. Rules: depot */
    CITY_CMD_DEPOT_RECALL = 0x010f,
    /** building, module (1 or 2). Costs 1000. Rules: finished grand temple or pantheon without a module, not in debt (*) */
    CITY_CMD_TEMPLE_MODULE = 0x0110,
    /** building, resource: RESOURCE_DENARII or RESOURCE_GOLD. The work in progress is lost. Rules: finished city mint */
    CITY_CMD_MINT_OUTPUT = 0x0111,
    /** building, kind (building_data_type), mothballed, up to 12 more depending on the kind: the settings copied from
     * another building. Filled by city_command_building_paste(). Bots do better with the commands above */
    CITY_CMD_BUILDING_PASTE = 0x0112,

    /* ---- Government ---- */

    /** value, relative: 0 to 25 percent */
    CITY_CMD_TAX_RATE = 0x0200,
    /** value, relative: 0 to 100 denarii */
    CITY_CMD_WAGES = 0x0201,
    /** category (0 to 8, as listed by the labor advisor), priority: 0 none, 1 the highest, at most the number of categories in use */
    CITY_CMD_LABOR_PRIORITY = 0x0202,
    /** rank: 0 to 10. Never online, where there is only the treasury: nor are the next two and the bet */
    CITY_CMD_SALARY = 0x0203,
    /** amount: from the savings of the governor to the city. Rules: up to the savings minus the current bet */
    CITY_CMD_DONATE = 0x0204,
    /** size: 0 modest, 1 generous, 2 lavish. Rules: its cost is up to the savings minus the current bet */
    CITY_CMD_GIFT = 0x0205,
    /** god (0 to 4), size (1 small, 2 large, 3 grand). Rules: none planned, not in debt, wine for a grand one */
    CITY_CMD_FESTIVAL = 0x0206,
    /** game_id (1 to 3). Rules: none planned nor in progress, venue working (and flooded if needed), goods, savings */
    CITY_CMD_GAMES = 0x0207,
    /** horse (1 to 4), amount. Rules: finished hippodrome, no other bet, amount up to the savings */
    CITY_CMD_RACE_BET = 0x0208,
    /** request_id, keep_stockpiling: sends to the emperor what was requested; with 0 the resource is no longer
     * stockpiled. Rules: pending request, enough goods or treasury */
    CITY_CMD_REQUEST_DISPATCH = 0x0209,
    /** (no arguments) the legions in the service of the empire leave. Rules: battle pending, legions chosen */
    CITY_CMD_DISTANT_BATTLE = 0x020a,
    /** formation_id, on: whether the legion serves the empire. Rules: a legion of the city */
    CITY_CMD_EMPIRE_SERVICE = 0x020b,
    /** (no arguments) Rome takes over the debt, and a part of the profit of each year pays it, see online/debt.h.
     * Rules: online, in debt beyond the limit, nothing left to pay of the agreement before */
    CITY_CMD_DEBT_AGREEMENT = 0x020c,

    /* ---- Trade ---- */

    /** resource, on: keep it in the warehouses */
    CITY_CMD_RESOURCE_STOCKPILE = 0x0300,
    /** resource, on: stops the whole industry of a resource */
    CITY_CMD_RESOURCE_MOTHBALL = 0x0301,
    /** resource, direction (1 import, 2 export), on. Rules: an open route sells or buys it */
    CITY_CMD_RESOURCE_TRADE = 0x0302,
    /** resource, direction (1 import, 2 export), value, relative: 0 to 100, stock to reach or to keep */
    CITY_CMD_RESOURCE_LIMIT = 0x0303,
    /** empire_city_id. Rules: closed route, enough goods, not in debt (*) */
    CITY_CMD_TRADE_ROUTE_OPEN = 0x0304,
    /** kind (0 land, 1 sea), policy (1 to 3). Costs 500. Rules: working caravanserai or lighthouse, not the current
     * policy, not in debt (*) */
    CITY_CMD_TRADE_POLICY = 0x0305,

    /* ---- Messages: they belong to the city, so reading them is a command too ---- */

    /** sequence: marks a message as read */
    CITY_CMD_MESSAGE_READ = 0x0400,
    /** sequence: deletes a message */
    CITY_CMD_MESSAGE_DELETE = 0x0401,
    /** which: 0 all but the ones of the scenario, 1 those already read */
    CITY_CMD_MESSAGE_DELETE_ALL = 0x0402
} city_command_type;

enum {
    CITY_CONSTRUCT_FORTS = 1,       /**< clearing: also delete forts */
    CITY_CONSTRUCT_MONUMENTS = 2,   /**< clearing: also delete monuments */
    CITY_CONSTRUCT_BRIDGES = 4,     /**< clearing: also delete bridges */
    CITY_CONSTRUCT_REPAIR = 8,      /**< repairing: the price is accepted */
    CITY_CONSTRUCT_MINES = 16,      /**< clearing: also the last rock beside a mine or a quarry */
    CITY_CONSTRUCT_ALL_FLAGS = 31
};

enum {
    CITY_COMMAND_KEEP = -1,
    CITY_COMMAND_NEXT = -2,
    CITY_COMMAND_PREVIOUS = -3
};

#define CITY_CONSTRUCT_MAX_VARIANT 63

/**
 * Applies a command that may come from anybody: it trusts nothing.
 * @return sim_result
 */
int city_command_apply(const sim_input *input);

/* ---- For the user interface. They return a sim_result: online SIM_OK only means that the command was sent ---- */

/** Arguments as CITY_CMD_CONSTRUCT */
int city_command_construct(building_type type, int x_start, int y_start, int x_end, int y_end,
    int rotation, int variant, int road_orientation, int flags);
int city_command_repair(int grid_offset);

int city_command_building_mothball(const building *b, int on);
int city_command_monument_halt(const building *b, int on);
int city_command_industry_stockpile(const building *b, int on);
int city_command_distribution_good(const building *b, resource_type resource, int on);
int city_command_distribution_all(const building *b, int on);
int city_command_dock_route(const building *b, int route_id, int on);
int city_command_barracks_priority(const building *b, int priority);
int city_command_barracks_delivery(const building *b, int on);
int city_command_roadblock_permission(const building *b, int permission, int on);
int city_command_roadblock_all(const building *b, int on);
int city_command_storage_resource(const building *b, resource_type resource, int state, int quantity);
int city_command_storage_all(const building *b, int on);
int city_command_storage_empty(const building *b, int on);
int city_command_storage_permission(const building *b, int permission, int on);
int city_command_depot_order(const building *b, int resource, int source_id, int destination_id, int condition,
    int threshold);
int city_command_depot_needs_refresh(const building *b);
/** Drops the storages of an order that no longer handle its resource. Sends nothing if there is nothing to change */
int city_command_depot_refresh(const building *b);
int city_command_depot_recall(const building *b, int figure_id);
int city_command_temple_module(const building *b, int module);
int city_command_mint_output(const building *b, resource_type resource);
/** Pastes the settings copied with building_data_transfer_copy(), if the building admits them. Shows the warnings */
int city_command_building_paste(building *b);

int city_command_set_tax_rate(int percentage);
int city_command_change_tax_rate(int change);
int city_command_set_wages(int wages);
int city_command_change_wages(int change);
int city_command_labor_priority(int category, int priority);
int city_command_salary(int rank);
int city_command_donate(int amount);
int city_command_gift(int size);
int city_command_festival(int god, int size);
int city_command_games(int game_id);
int city_command_race_bet(int horse, int amount);
int city_command_request_dispatch(int request_id, int keep_stockpiling);
int city_command_distant_battle(void);
int city_command_empire_service(int formation_id, int on);
int city_command_debt_agreement(void);

int city_command_resource_stockpile(resource_type resource, int on);
int city_command_resource_mothball(resource_type resource, int on);
int city_command_resource_trade(resource_type resource, resource_trade_status direction, int on);
int city_command_change_resource_limit(resource_type resource, resource_trade_status direction, int change);
int city_command_trade_route_open(int empire_city_id);
int city_command_trade_policy(trade_policy_type kind, trade_policy policy);

int city_command_message_read(int sequence);
int city_command_message_delete(int sequence);
int city_command_message_delete_all(int only_read);

/* ---- Orders to the legions: SIM_CMD_LEGION_*, applied by online/war.c ---- */

int city_command_legion_move(const formation *m, int x, int y);
int city_command_legion_layout(const formation *m, int layout);
int city_command_legion_return_home(const formation *m);
/** Every legion of the city that is out and not in a distant battle */
void city_command_legion_return_home_all(void);
/** Back to where it was before it returned to the fort */
int city_command_legion_return_to_position(const formation *m);
void city_command_legion_return_to_position_all(void);

#endif // ONLINE_CITY_COMMAND_H
