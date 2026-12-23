#include "city_command.h"

#include "building/data_transfer.h"
#include "building/storage.h"
#include "city/warning.h"
#include "figure/formation_legion.h"
#include "online/command.h"
#include "online/war.h"

#include <string.h>

#define SEND(type, ...) \
    command_send(type, sizeof((int32_t[]) { __VA_ARGS__ }) / sizeof(int32_t), (int32_t[]) { __VA_ARGS__ })

#define SEND_TO_BUILDING(type, b, ...) SEND(type, (int32_t) (b)->id, (b)->grid_offset, __VA_ARGS__)

int city_command_construct(building_type type, int x_start, int y_start, int x_end, int y_end,
    int rotation, int variant, int road_orientation, int flags)
{
    return SEND(CITY_CMD_CONSTRUCT, type, x_start, y_start, x_end, y_end, rotation, variant, road_orientation, flags);
}

int city_command_repair(int grid_offset)
{
    return SEND(CITY_CMD_REPAIR, grid_offset);
}

int city_command_building_mothball(const building *b, int on)
{
    return SEND_TO_BUILDING(CITY_CMD_BUILDING_MOTHBALL, b, on);
}

int city_command_monument_halt(const building *b, int on)
{
    return SEND_TO_BUILDING(CITY_CMD_MONUMENT_HALT, b, on);
}

int city_command_industry_stockpile(const building *b, int on)
{
    return SEND_TO_BUILDING(CITY_CMD_INDUSTRY_STOCKPILE, b, on);
}

int city_command_distribution_good(const building *b, resource_type resource, int on)
{
    return SEND_TO_BUILDING(CITY_CMD_DISTRIBUTION_GOOD, b, resource, on);
}

int city_command_distribution_all(const building *b, int on)
{
    return SEND_TO_BUILDING(CITY_CMD_DISTRIBUTION_ALL, b, on);
}

int city_command_dock_route(const building *b, int route_id, int on)
{
    return SEND_TO_BUILDING(CITY_CMD_DOCK_ROUTE, b, route_id, on);
}

int city_command_barracks_priority(const building *b, int priority)
{
    return SEND_TO_BUILDING(CITY_CMD_BARRACKS_PRIORITY, b, priority);
}

int city_command_barracks_delivery(const building *b, int on)
{
    return SEND_TO_BUILDING(CITY_CMD_BARRACKS_DELIVERY, b, on);
}

int city_command_roadblock_permission(const building *b, int permission, int on)
{
    return SEND_TO_BUILDING(CITY_CMD_ROADBLOCK_PERMISSION, b, permission, on);
}

int city_command_roadblock_all(const building *b, int on)
{
    return SEND_TO_BUILDING(CITY_CMD_ROADBLOCK_ALL, b, on);
}

int city_command_storage_resource(const building *b, resource_type resource, int state, int quantity)
{
    return SEND_TO_BUILDING(CITY_CMD_STORAGE_RESOURCE, b, resource, state, quantity);
}

int city_command_storage_all(const building *b, int on)
{
    return SEND_TO_BUILDING(CITY_CMD_STORAGE_ALL, b, on);
}

int city_command_storage_empty(const building *b, int on)
{
    return SEND_TO_BUILDING(CITY_CMD_STORAGE_EMPTY, b, on);
}

int city_command_storage_permission(const building *b, int permission, int on)
{
    return SEND_TO_BUILDING(CITY_CMD_STORAGE_PERMISSION, b, permission, on);
}

int city_command_depot_order(const building *b, int resource, int source_id, int destination_id, int condition,
    int threshold)
{
    return SEND_TO_BUILDING(CITY_CMD_DEPOT_ORDER, b, resource, source_id, destination_id, condition, threshold);
}

int city_command_depot_refresh(const building *b)
{
    if (!city_command_depot_needs_refresh(b)) {
        return SIM_OK;
    }
    return city_command_depot_order(b, CITY_COMMAND_KEEP, CITY_COMMAND_KEEP, CITY_COMMAND_KEEP, CITY_COMMAND_KEEP,
        CITY_COMMAND_KEEP);
}

int city_command_depot_recall(const building *b, int figure_id)
{
    return SEND_TO_BUILDING(CITY_CMD_DEPOT_RECALL, b, figure_id);
}

int city_command_temple_module(const building *b, int module)
{
    return SEND_TO_BUILDING(CITY_CMD_TEMPLE_MODULE, b, module);
}

int city_command_mint_output(const building *b, resource_type resource)
{
    return SEND_TO_BUILDING(CITY_CMD_MINT_OUTPUT, b, resource);
}

int city_command_building_paste(building *b)
{
    if (!building_data_transfer_possible(b, 0)) {
        return SIM_ERR_REJECTED;
    }
    int32_t args[4 + BUILDING_DATA_TRANSFER_MAX_VALUES];
    building_data_type type;
    int mothball;
    int num_values = building_data_transfer_pack(&args[4], &type, &mothball);
    args[0] = b->id;
    args[1] = b->grid_offset;
    args[2] = type;
    args[3] = mothball;
    int result = command_send(CITY_CMD_BUILDING_PASTE, 4 + num_values, args);
    if (result == SIM_OK) {
        city_warning_show(WARNING_DATA_PASTE_SUCCESS, NEW_WARNING_SLOT);
    }
    return result;
}

int city_command_set_tax_rate(int percentage)
{
    return SEND(CITY_CMD_TAX_RATE, percentage, 0);
}

int city_command_change_tax_rate(int change)
{
    return SEND(CITY_CMD_TAX_RATE, change, 1);
}

int city_command_set_wages(int wages)
{
    return SEND(CITY_CMD_WAGES, wages, 0);
}

int city_command_change_wages(int change)
{
    return SEND(CITY_CMD_WAGES, change, 1);
}

int city_command_labor_priority(int category, int priority)
{
    return SEND(CITY_CMD_LABOR_PRIORITY, category, priority);
}

int city_command_salary(int rank)
{
    return SEND(CITY_CMD_SALARY, rank);
}

int city_command_donate(int amount)
{
    return SEND(CITY_CMD_DONATE, amount);
}

int city_command_gift(int size)
{
    return SEND(CITY_CMD_GIFT, size);
}

int city_command_festival(int god, int size)
{
    return SEND(CITY_CMD_FESTIVAL, god, size);
}

int city_command_games(int game_id)
{
    return SEND(CITY_CMD_GAMES, game_id);
}

int city_command_race_bet(int horse, int amount)
{
    return SEND(CITY_CMD_RACE_BET, horse, amount);
}

int city_command_request_dispatch(int request_id, int keep_stockpiling)
{
    return SEND(CITY_CMD_REQUEST_DISPATCH, request_id, keep_stockpiling);
}

int city_command_distant_battle(void)
{
    return command_send(CITY_CMD_DISTANT_BATTLE, 0, 0);
}

int city_command_empire_service(int formation_id, int on)
{
    return SEND(CITY_CMD_EMPIRE_SERVICE, formation_id, on);
}

int city_command_debt_agreement(void)
{
    return command_send(CITY_CMD_DEBT_AGREEMENT, 0, 0);
}

int city_command_resource_stockpile(resource_type resource, int on)
{
    return SEND(CITY_CMD_RESOURCE_STOCKPILE, resource, on);
}

int city_command_resource_mothball(resource_type resource, int on)
{
    return SEND(CITY_CMD_RESOURCE_MOTHBALL, resource, on);
}

int city_command_resource_trade(resource_type resource, resource_trade_status direction, int on)
{
    return SEND(CITY_CMD_RESOURCE_TRADE, resource, direction, on);
}

int city_command_change_resource_limit(resource_type resource, resource_trade_status direction, int change)
{
    return SEND(CITY_CMD_RESOURCE_LIMIT, resource, direction, change, 1);
}

int city_command_trade_route_open(int empire_city_id)
{
    return SEND(CITY_CMD_TRADE_ROUTE_OPEN, empire_city_id);
}

int city_command_trade_policy(trade_policy_type kind, trade_policy policy)
{
    return SEND(CITY_CMD_TRADE_POLICY, kind, policy);
}

int city_command_message_read(int sequence)
{
    return SEND(CITY_CMD_MESSAGE_READ, sequence);
}

int city_command_message_delete(int sequence)
{
    return SEND(CITY_CMD_MESSAGE_DELETE, sequence);
}

int city_command_message_delete_all(int only_read)
{
    return SEND(CITY_CMD_MESSAGE_DELETE_ALL, only_read);
}

int city_command_legion_move(const formation *m, int x, int y)
{
    return SEND(SIM_CMD_LEGION_MOVE, m->id, x, y);
}

int city_command_legion_layout(const formation *m, int layout)
{
    return SEND(SIM_CMD_LEGION_LAYOUT, m->id, layout);
}

int city_command_legion_return_home(const formation *m)
{
    return SEND(SIM_CMD_LEGION_RETURN, m->id);
}

void city_command_legion_return_home_all(void)
{
    for (int i = 1; i < formation_count(); i++) {
        const formation *m = formation_get(i);
        if (m->in_use && m->is_legion && !m->is_at_fort && !m->in_distant_battle && war_is_legion_of_player(i)) {
            city_command_legion_return_home(m);
        }
    }
}

int city_command_legion_return_to_position(const formation *m)
{
    if (!formation_legion_can_return_to_position(m)) {
        return SIM_ERR_REJECTED;
    }
    return city_command_legion_move(m, m->standard_x, m->standard_y);
}

void city_command_legion_return_to_position_all(void)
{
    for (int i = 1; i < formation_count(); i++) {
        city_command_legion_return_to_position(formation_get(i));
    }
}
