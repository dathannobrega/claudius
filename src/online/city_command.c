#include "city_command.h"

#include "building/barracks.h"
#include "building/count.h"
#include "building/data_transfer.h"
#include "building/distribution.h"
#include "building/dock.h"
#include "building/industry.h"
#include "building/menu.h"
#include "building/properties.h"
#include "building/monument.h"
#include "building/roadblock.h"
#include "building/storage.h"
#include "city/constants.h"
#include "city/data_private.h"
#include "city/emperor.h"
#include "city/festival.h"
#include "city/finance.h"
#include "city/games.h"
#include "city/labor.h"
#include "city/message.h"
#include "city/military.h"
#include "city/race_bet.h"
#include "city/ratings.h"
#include "city/request.h"
#include "city/victory.h"
#include "core/calc.h"
#include "core/config.h"
#include "empire/city.h"
#include "empire/object.h"
#include "empire/trade_route.h"
#include "figure/figure.h"
#include "figure/formation_legion.h"
#include "figuretype/depot.h"
#include "map/building.h"
#include "map/grid.h"
#include "online/city_construction.h"
#include "online/debt.h"
#include "online/sim.h"
#include "online/sim_rules.h"
#include "scenario/allowed_building.h"
#include "scenario/request.h"

#define LABOR_CATEGORIES 9
#define MAX_SALARY_RANK 10
#define MAX_TAX 25
#define MAX_WAGES 100
#define MAX_RESOURCE_LIMIT 100
#define TEMPLE_MODULE_COST 1000

typedef struct {
    int (*apply)(const int32_t *args);
    int argc;
} city_command_handler;

typedef struct {
    int (*apply)(building *b, const int32_t *args); /**< args[0] is the first one after the building */
    int argc; /**< including the two of the building */
} building_command_handler;

static int is_flag(int value)
{
    return value == 0 || value == 1;
}

static int is_resource(int value)
{
    return value >= RESOURCE_MIN && value < RESOURCE_MAX;
}

/** New value of a number that a command either sets or changes */
static int adjusted_value(int current, int value, int relative, int max)
{
    value = calc_bound(value, -max, max);
    return calc_bound(relative ? current + value : value, 0, max);
}

/** Whatever can be bought without looking at the treasury in the original game has the limit of construction online */
static int can_spend(void)
{
    return !sim_is_online() || !city_finance_out_of_money();
}

static int is_usable(const building *b)
{
    return b->state == BUILDING_STATE_IN_USE || b->state == BUILDING_STATE_MOTHBALLED ||
        b->state == BUILDING_STATE_CREATED;
}

static building *get_building(int building_id, int grid_offset)
{
    if (!map_grid_is_valid_offset(grid_offset) || building_id < 0 || building_id >= building_count()) {
        return 0;
    }
    building *b;
    if (building_id) {
        b = building_get(building_id);
        if (b->grid_offset != grid_offset) {
            return 0;
        }
    } else {
        building_id = map_building_at(grid_offset);
        if (!building_id) {
            return 0;
        }
        b = building_main(building_get(building_id));
    }
    return b->id && b->prev_part_building_id <= 0 && is_usable(b) ? b : 0;
}

static building *get_storage(int building_id)
{
    if (building_id <= 0 || building_id >= building_count()) {
        return 0;
    }
    building *b = building_get(building_id);
    if ((b->type != BUILDING_GRANARY && b->type != BUILDING_WAREHOUSE) || !is_usable(b)) {
        return 0;
    }
    return b->storage_id > 0 && b->storage_id < building_storage_get_array_size() ? b : 0;
}

static formation *get_legion(int formation_id)
{
    if (formation_id <= 0 || formation_id >= formation_count()) {
        return 0;
    }
    formation *m = formation_get(formation_id);
    return m->in_use && m->is_legion ? m : 0;
}

static int has_workers(const building *b)
{
    return model_get_building(b->type)->laborers > 0;
}

/* ---- One building ---- */

static int building_mothball(building *b, const int32_t *args)
{
    if (!is_flag(args[0]) || !has_workers(b)) {
        return SIM_ERR_BAD_ARGS;
    }
    building_mothball_set(b, args[0]);
    return SIM_OK;
}

static int monument_halt(building *b, const int32_t *args)
{
    if (!is_flag(args[0]) || !building_monument_is_monument(b)) {
        return SIM_ERR_BAD_ARGS;
    }
    if (!building_monument_is_unfinished_monument(b)) {
        return SIM_ERR_REJECTED;
    }
    if (building_monument_is_construction_halted(b) != args[0]) {
        building_monument_toggle_construction_halted(b);
    }
    return SIM_OK;
}

static int industry_stockpile(building *b, const int32_t *args)
{
    if (!is_flag(args[0]) || !building_is_primary_product_producer(b->type)) {
        return SIM_ERR_BAD_ARGS;
    }
    b->data.industry.is_stockpiling = args[0];
    return SIM_OK;
}

static int distribution_good(building *b, const int32_t *args)
{
    int resource = args[0];
    if (!is_resource(resource) || !is_flag(args[1]) || !building_type_is_distributor(b->type)) {
        return SIM_ERR_BAD_ARGS;
    }
    if (!building_distribution_resource_is_handled(resource, b->type)) {
        return SIM_ERR_REJECTED;
    }
    if (building_distribution_is_good_accepted(b, resource) != args[1]) {
        building_distribution_toggle_good_accepted(b, resource);
    }
    return SIM_OK;
}

static int distribution_all(building *b, const int32_t *args)
{
    if (!is_flag(args[0]) || !building_type_is_distributor(b->type)) {
        return SIM_ERR_BAD_ARGS;
    }
    if (args[0]) {
        building_distribution_accept_all_goods(b);
    } else {
        building_distribution_unaccept_all_goods(b);
    }
    return SIM_OK;
}

static int dock_route(building *b, const int32_t *args)
{
    int route_id = args[0];
    if (b->type != BUILDING_DOCK || !is_flag(args[1]) || route_id < 0 || route_id >= trade_route_count()) {
        return SIM_ERR_BAD_ARGS;
    }
    if (!empire_city_is_trade_route_open(route_id) || !empire_city_is_trade_route_sea(route_id)) {
        return SIM_ERR_REJECTED;
    }
    building_dock_set_can_trade_with_route(route_id, b->id, args[1]);
    return SIM_OK;
}

static int trains_soldiers(const building *b)
{
    return b->type == BUILDING_BARRACKS || b->type == BUILDING_GRAND_TEMPLE_MARS;
}

static int change_barracks_priority(building *b, const int32_t *args)
{
    if (!trains_soldiers(b) || args[0] < PRIORITY_FORT || args[0] > PRIORITY_WATCHTOWER) {
        return SIM_ERR_BAD_ARGS;
    }
    building_barracks_set_priority(b, args[0]);
    return SIM_OK;
}

static int barracks_delivery(building *b, const int32_t *args)
{
    if (!trains_soldiers(b) || !is_flag(args[0])) {
        return SIM_ERR_BAD_ARGS;
    }
    if (building_distribution_is_good_accepted(b, RESOURCE_WEAPONS) != args[0]) {
        building_barracks_toggle_delivery(b);
    }
    return SIM_OK;
}

static int roadblock_permission_set(building *b, const int32_t *args)
{
    int permission = args[0];
    if (!building_type_is_roadblock(b->type) || permission < PERMISSION_MAINTENANCE ||
        permission > PERMISSION_WATCHMAN || !is_flag(args[1])) {
        return SIM_ERR_BAD_ARGS;
    }
    if ((building_roadblock_get_permission(permission, b) != 0) != args[1]) {
        building_roadblock_set_permission(permission, b); // it is a toggle
    }
    return SIM_OK;
}

static int roadblock_all(building *b, const int32_t *args)
{
    if (!building_type_is_roadblock(b->type) || !is_flag(args[0])) {
        return SIM_ERR_BAD_ARGS;
    }
    if (args[0]) {
        building_roadblock_accept_all(b);
    } else {
        building_roadblock_accept_none(b);
    }
    return SIM_OK;
}

static int storage_resource(building *b, const int32_t *args)
{
    int resource = args[0];
    int state = args[1];
    int quantity = args[2];
    if (!get_storage(b->id) || !is_resource(resource) || !resource_is_storable(resource) ||
        (b->type == BUILDING_GRANARY && !resource_is_food(resource))) {
        return SIM_ERR_BAD_ARGS;
    }
    if (state < CITY_COMMAND_PREVIOUS || state >= BUILDING_STORAGE_STATE_MAX) {
        return SIM_ERR_BAD_ARGS;
    }
    if (quantity < CITY_COMMAND_PREVIOUS || quantity > BUILDING_STORAGE_QUANTITY_MAX ||
        (quantity >= 0 && (quantity < BUILDING_STORAGE_QUANTITY_4 || quantity % BUILDING_STORAGE_QUANTITY_4))) {
        return SIM_ERR_BAD_ARGS;
    }
    if (state == CITY_COMMAND_NEXT || state == CITY_COMMAND_PREVIOUS) {
        building_storage_cycle_resource_state(b->storage_id, resource, state == CITY_COMMAND_PREVIOUS);
    }
    if (quantity == CITY_COMMAND_NEXT || quantity == CITY_COMMAND_PREVIOUS) {
        building_storage_cycle_partial_resource_state(b->storage_id, resource, quantity == CITY_COMMAND_PREVIOUS);
    }
    if (state >= 0 || quantity >= 0) {
        building_storage storage = *building_storage_get(b->storage_id);
        if (state >= 0) {
            storage.resource_state[resource].state = state;
        }
        if (quantity >= 0) {
            storage.resource_state[resource].quantity = quantity;
        }
        building_storage_set_data(b->storage_id, storage);
    }
    return SIM_OK;
}

static int storage_all(building *b, const int32_t *args)
{
    if (!get_storage(b->id) || !is_flag(args[0])) {
        return SIM_ERR_BAD_ARGS;
    }
    if (args[0]) {
        building_storage_accept_all(b->storage_id);
    } else {
        building_storage_accept_none(b->storage_id);
    }
    return SIM_OK;
}

static int storage_empty(building *b, const int32_t *args)
{
    if (!get_storage(b->id) || !is_flag(args[0])) {
        return SIM_ERR_BAD_ARGS;
    }
    if ((building_storage_get_empty_all(b->id) != 0) != args[0]) {
        building_storage_toggle_empty_all(b->storage_id);
    }
    return SIM_OK;
}

static int storage_permission(building *b, const int32_t *args)
{
    int permission = args[0];
    if (!get_storage(b->id) || permission < BUILDING_STORAGE_PERMISSION_MARKET ||
        permission > BUILDING_STORAGE_PERMISSION_CAESAR || !is_flag(args[1])) {
        return SIM_ERR_BAD_ARGS;
    }
    if (building_storage_get_permission(permission, b) != args[1]) {
        building_storage_toggle_permission(permission, b);
    }
    return SIM_OK;
}

static int depot_has_carts(const building *b)
{
    for (int i = 0; i < 3; i++) {
        int figure_id = b->data.distribution.cartpusher_ids[i];
        if (figure_id && figure_get(figure_id)->state != FIGURE_STATE_DEAD) {
            return 1;
        }
    }
    return 0;
}

/** 0 when the storage can not be part of an order for this resource: that is what the order window does upstream */
static int depot_storage_or_none(int building_id, resource_type resource)
{
    building *b = get_storage(building_id);
    if (!b || (b->type == BUILDING_GRANARY && !resource_is_food(resource)) ||
        building_storage_get_state(b, resource, 0) == BUILDING_STORAGE_STATE_NOT_ACCEPTING) {
        return 0;
    }
    return building_id;
}

int city_command_depot_needs_refresh(const building *b)
{
    const order *current = &b->data.depot.current_order;
    return !current->resource_type ||
        depot_storage_or_none(current->src_storage_id, current->resource_type) != (int) current->src_storage_id ||
        depot_storage_or_none(current->dst_storage_id, current->resource_type) != (int) current->dst_storage_id;
}

static int depot_order(building *b, const int32_t *args)
{
    if (b->type != BUILDING_DEPOT) {
        return SIM_ERR_BAD_ARGS;
    }
    order new_order = b->data.depot.current_order;
    int resource = args[0];
    int source = args[1];
    int destination = args[2];
    int condition = args[3];
    int threshold = args[4];

    if (resource == CITY_COMMAND_KEEP) {
        if (!new_order.resource_type) {
            new_order.resource_type = RESOURCE_MIN_FOOD;
        }
    } else if (!is_resource(resource) || !resource_is_storable(resource)) {
        return SIM_ERR_BAD_ARGS;
    } else if (resource != (int) new_order.resource_type) {
        if (depot_has_carts(b)) {
            return SIM_ERR_REJECTED;
        }
        new_order.resource_type = resource;
    }

    if ((source > 0 && !get_storage(source)) || (destination > 0 && !get_storage(destination)) ||
        source < CITY_COMMAND_KEEP || destination < CITY_COMMAND_KEEP || (source > 0 && source == destination)) {
        return SIM_ERR_BAD_ARGS;
    }
    if (source != CITY_COMMAND_KEEP) {
        new_order.src_storage_id = source;
        if (source && new_order.dst_storage_id == source) {
            new_order.dst_storage_id = 0;
        }
    }
    if (destination != CITY_COMMAND_KEEP) {
        new_order.dst_storage_id = destination;
        if (destination && new_order.src_storage_id == destination) {
            new_order.src_storage_id = 0;
        }
    }
    new_order.src_storage_id = depot_storage_or_none(new_order.src_storage_id, new_order.resource_type);
    new_order.dst_storage_id = depot_storage_or_none(new_order.dst_storage_id, new_order.resource_type);

    if (condition < CITY_COMMAND_NEXT || condition > ORDER_CONDITION_DESTINATION_HAS_LESS_THAN) {
        return SIM_ERR_BAD_ARGS;
    }
    if (condition == CITY_COMMAND_NEXT) {
        new_order.condition.condition_type = (new_order.condition.condition_type + 1) % 4;
    } else if (condition != CITY_COMMAND_KEEP) {
        new_order.condition.condition_type = condition;
    }

    if (threshold < CITY_COMMAND_PREVIOUS || threshold > 40) {
        return SIM_ERR_BAD_ARGS;
    }
    int step = config_get(CONFIG_GP_STORAGE_INCREMENT_4) ? 4 : 8;
    if (threshold == CITY_COMMAND_NEXT) {
        new_order.condition.threshold = (new_order.condition.threshold + step) % (step == 4 ? 36 : 40);
    } else if (threshold == CITY_COMMAND_PREVIOUS) {
        new_order.condition.threshold -= step;
        if (new_order.condition.threshold < 0) {
            new_order.condition.threshold = 32;
        }
    } else if (threshold != CITY_COMMAND_KEEP) {
        new_order.condition.threshold = threshold;
    }
    b->data.depot.current_order = new_order;
    return SIM_OK;
}

static int depot_recall(building *b, const int32_t *args)
{
    int figure_id = args[0];
    if (b->type != BUILDING_DEPOT || figure_id < 0) {
        return SIM_ERR_BAD_ARGS;
    }
    int recalled = 0;
    for (int i = 0; i < 3; i++) {
        int cart_id = b->data.distribution.cartpusher_ids[i];
        if (!cart_id || (figure_id && cart_id != figure_id)) {
            continue;
        }
        figure *f = figure_get(cart_id);
        if (f->state != FIGURE_STATE_DEAD && f->type == FIGURE_DEPOT_CART_PUSHER) {
            figure_depot_recall(f);
            recalled = 1;
        }
    }
    return recalled ? SIM_OK : SIM_ERR_REJECTED;
}

/** Some modules make no sense without other buildings */
static building_type module_requirement(building_type temple, int module)
{
    if (module == 1) {
        switch (temple) {
            case BUILDING_GRAND_TEMPLE_NEPTUNE:
                return BUILDING_HIPPODROME;
            case BUILDING_GRAND_TEMPLE_MERCURY:
            case BUILDING_GRAND_TEMPLE_MARS:
                return BUILDING_FORT_GROUND;
            default:
                break;
        }
    }
    return BUILDING_NONE;
}

static int temple_module(building *b, const int32_t *args)
{
    int module = args[0];
    if ((!building_monument_is_grand_temple(b->type) && b->type != BUILDING_PANTHEON) || module < 1 || module > 2) {
        return SIM_ERR_BAD_ARGS;
    }
    if (!scenario_allowed_building(module_requirement(b->type, module))) {
        return SIM_ERR_NOT_ALLOWED;
    }
    if (!can_spend() || !building_monument_add_module(b, module)) {
        return SIM_ERR_REJECTED;
    }
    city_finance_process_construction(TEMPLE_MODULE_COST);
    return SIM_OK;
}

static int mint_output(building *b, const int32_t *args)
{
    int resource = args[0];
    if (b->type != BUILDING_CITY_MINT || (resource != RESOURCE_DENARII && resource != RESOURCE_GOLD)) {
        return SIM_ERR_BAD_ARGS;
    }
    if (b->monument.phase != MONUMENT_FINISHED) {
        return SIM_ERR_REJECTED;
    }
    if (b->output_resource_id != resource) {
        b->output_resource_id = resource;
        b->data.industry.progress = 0;
        b->data.industry.age_months = 0;
        b->data.industry.average_production_per_month = 0;
        b->data.industry.production_current_month = 0;
    }
    return SIM_OK;
}

/* ---- Government ---- */

static int tax_rate(const int32_t *args)
{
    if (!is_flag(args[1])) {
        return SIM_ERR_BAD_ARGS;
    }
    city_finance_set_tax_percentage(adjusted_value(city_finance_tax_percentage(), args[0], args[1], MAX_TAX));
    city_finance_estimate_taxes();
    city_finance_calculate_totals();
    return SIM_OK;
}

static int wages(const int32_t *args)
{
    if (!is_flag(args[1])) {
        return SIM_ERR_BAD_ARGS;
    }
    int current = city_labor_wages();
    city_labor_change_wages(adjusted_value(current, args[0], args[1], MAX_WAGES) - current);
    city_finance_estimate_wages();
    city_finance_calculate_totals();
    return SIM_OK;
}

static int labor_priority(const int32_t *args)
{
    if (args[0] < 0 || args[0] >= LABOR_CATEGORIES || args[1] < 0 || args[1] > LABOR_CATEGORIES) {
        return SIM_ERR_BAD_ARGS;
    }
    if (args[1] > city_labor_max_selectable_priority(args[0])) {
        return SIM_ERR_REJECTED;
    }
    city_labor_set_priority(args[0], args[1]);
    return SIM_OK;
}

/** Online there is no salary, nor what it was for: savings, gifts to Caesar and bets */
static int salary(const int32_t *args)
{
    if (sim_is_online()) {
        return SIM_ERR_NOT_ALLOWED;
    }
    if (args[0] < 0 || args[0] > MAX_SALARY_RANK) {
        return SIM_ERR_BAD_ARGS;
    }
    if (city_victory_has_won()) {
        return SIM_ERR_REJECTED;
    }
    city_emperor_set_salary_rank(args[0]);
    city_finance_update_salary();
    city_ratings_update_favor_explanation();
    return SIM_OK;
}

static int available_savings(void)
{
    return city_emperor_personal_savings() - city_data.games.bet_amount;
}

static int donate(const int32_t *args)
{
    if (sim_is_online()) {
        return SIM_ERR_NOT_ALLOWED;
    }
    if (args[0] < 0) {
        return SIM_ERR_BAD_ARGS;
    }
    if (args[0] > available_savings()) {
        return SIM_ERR_REJECTED;
    }
    city_emperor_donate_savings_to_city(args[0]);
    return SIM_OK;
}

static int gift(const int32_t *args)
{
    if (sim_is_online()) {
        return SIM_ERR_NOT_ALLOWED;
    }
    if (args[0] < GIFT_MODEST || args[0] > GIFT_LAVISH) {
        return SIM_ERR_BAD_ARGS;
    }
    city_emperor_calculate_gift_costs();
    if (!city_emperor_can_send_gift(args[0])) {
        return SIM_ERR_REJECTED;
    }
    city_emperor_send_gift(args[0]);
    return SIM_OK;
}

static int festival(const int32_t *args)
{
    if (args[0] < GOD_CERES || args[0] > GOD_VENUS || args[1] < FESTIVAL_SMALL || args[1] > FESTIVAL_GRAND) {
        return SIM_ERR_BAD_ARGS;
    }
    if (city_festival_is_planned() || city_finance_out_of_money()) {
        return SIM_ERR_REJECTED;
    }
    city_festival_calculate_costs();
    if (args[1] == FESTIVAL_GRAND && city_festival_out_of_wine()) {
        return SIM_ERR_REJECTED;
    }
    city_festival_schedule(args[0], args[1]);
    return SIM_OK;
}

static int games(const int32_t *args)
{
    int game_id = args[0];
    if (game_id < 1 || game_id > MAX_GAMES) {
        return SIM_ERR_BAD_ARGS;
    }
    if (city_festival_games_active() || city_festival_games_planning_time() || city_festival_games_cooldown()) {
        return SIM_ERR_REJECTED;
    }
    const games_type *game = city_games_get_game_type(game_id);
    const building *venue = building_first_of_type(game->building_id_required);
    if (!venue || !building_count_active(game->building_id_required) ||
        (game->water_access_required && !venue->has_water_access)) {
        return SIM_ERR_REJECTED;
    }
    if (city_games_available_money() < city_games_money_cost(game_id)) {
        return SIM_ERR_REJECTED;
    }
    for (int resource = RESOURCE_MIN; resource < RESOURCE_MAX; resource++) {
        int cost = city_games_resource_cost(game_id, resource);
        if (cost && city_resource_get_amount_including_granaries(resource, cost, 0, 1) < cost) {
            return SIM_ERR_REJECTED;
        }
    }
    city_games_schedule(game_id);
    return SIM_OK;
}

static int has_finished_hippodrome(void)
{
    for (const building *b = building_first_of_type(BUILDING_HIPPODROME); b; b = b->next_of_type) {
        if (is_usable(b) && b->monument.phase == MONUMENT_FINISHED) {
            return 1;
        }
    }
    return 0;
}

static int race_bet(const int32_t *args)
{
    if (sim_is_online()) {
        return SIM_ERR_NOT_ALLOWED;
    }
    if (args[0] < 1 || args[0] > 4 || args[1] <= 0) {
        return SIM_ERR_BAD_ARGS;
    }
    if (!has_finished_hippodrome() || has_bet_in_progress() || args[1] > city_emperor_personal_savings()) {
        return SIM_ERR_REJECTED;
    }
    city_data.games.chosen_horse = args[0];
    city_data.games.bet_amount = args[1];
    return SIM_OK;
}

static int request_dispatch(const int32_t *args)
{
    int request_id = args[0];
    if (request_id < 0 || (unsigned int) request_id >= scenario_request_count_total() || !is_flag(args[1])) {
        return SIM_ERR_BAD_ARGS;
    }
    const scenario_request *request = scenario_request_get(request_id);
    if (!request->resource || !request->visible || request->state > REQUEST_STATE_OVERDUE) {
        return SIM_ERR_REJECTED;
    }
    int requested = request->amount.requested;
    if (request->resource == RESOURCE_DENARII) {
        if (city_finance_treasury() <= requested) {
            return SIM_ERR_REJECTED;
        }
    } else if (!is_resource(request->resource) ||
        city_resource_get_amount_for_request(request->resource, requested) < requested) {
        return SIM_ERR_REJECTED;
    }
    int resource = request->resource;
    scenario_request_dispatch(request_id);
    if (!args[1] && is_resource(resource) && city_resource_is_stockpiled(resource)) {
        city_resource_toggle_stockpiled(resource);
    }
    return SIM_OK;
}

static int distant_battle(const int32_t *args)
{
    if (!city_request_has_troop_request()) {
        return SIM_ERR_REJECTED;
    }
    int legions = 0;
    for (int i = 1; i < formation_count(); i++) {
        const formation *m = get_legion(i);
        if (m && m->empire_service && m->num_figures > 0) {
            legions++;
        }
    }
    if (!legions) {
        return SIM_ERR_REJECTED;
    }
    formation_legions_dispatch_to_distant_battle();
    city_military_clear_empire_service_legions();
    return SIM_OK;
}

static int empire_service(const int32_t *args)
{
    const formation *m = get_legion(args[0]);
    if (!m || !is_flag(args[1])) {
        return SIM_ERR_BAD_ARGS;
    }
    if ((m->empire_service != 0) != args[1]) {
        formation_toggle_empire_service(m->id);
        formation_calculate_figures();
    }
    return SIM_OK;
}

static int debt_agreement(const int32_t *args)
{
    return debt_agreement_accept();
}

/* ---- Trade ---- */

static int resource_stockpile(const int32_t *args)
{
    if (!is_resource(args[0]) || !resource_is_storable(args[0]) || !is_flag(args[1])) {
        return SIM_ERR_BAD_ARGS;
    }
    if ((city_resource_is_stockpiled(args[0]) != 0) != args[1]) {
        city_resource_toggle_stockpiled(args[0]);
    }
    return SIM_OK;
}

static int resource_mothball(const int32_t *args)
{
    if (!is_resource(args[0]) || !is_flag(args[1])) {
        return SIM_ERR_BAD_ARGS;
    }
    building_type industry = resource_get_data(args[0])->industry;
    if (industry == BUILDING_NONE || building_count_total(industry) <= 0) {
        return SIM_ERR_REJECTED;
    }
    if ((city_resource_is_mothballed(args[0]) != 0) != args[1]) {
        city_resource_toggle_mothballed(args[0]);
    }
    return SIM_OK;
}

static int is_trade_direction(int value)
{
    return value == TRADE_STATUS_IMPORT || value == TRADE_STATUS_EXPORT;
}

static int resource_trade(const int32_t *args)
{
    int resource = args[0];
    int direction = args[1];
    if (!is_resource(resource) || !resource_is_storable(resource) || !is_trade_direction(direction) ||
        !is_flag(args[2])) {
        return SIM_ERR_BAD_ARGS;
    }
    if (args[2] && !(direction == TRADE_STATUS_IMPORT ?
        empire_can_import_resource(resource) : empire_can_export_resource(resource))) {
        return SIM_ERR_REJECTED;
    }
    if (((city_resource_trade_status(resource) & direction) != 0) != args[2]) {
        city_resource_cycle_trade_status(resource, direction);
    }
    return SIM_OK;
}

static int resource_limit(const int32_t *args)
{
    int resource = args[0];
    if (!is_resource(resource) || !resource_is_storable(resource) || !is_trade_direction(args[1]) ||
        !is_flag(args[3])) {
        return SIM_ERR_BAD_ARGS;
    }
    if (args[1] == TRADE_STATUS_IMPORT) {
        int current = city_resource_import_over(resource);
        city_resource_change_import_over(resource,
            adjusted_value(current, args[2], args[3], MAX_RESOURCE_LIMIT) - current);
    } else {
        int current = city_resource_export_over(resource);
        city_resource_change_export_over(resource,
            adjusted_value(current, args[2], args[3], MAX_RESOURCE_LIMIT) - current);
    }
    return SIM_OK;
}

static int trade_route_open(const int32_t *args)
{
    if (args[0] < 0 || args[0] >= empire_city_get_array_size()) {
        return SIM_ERR_BAD_ARGS;
    }
    const empire_city *city = empire_city_get(args[0]);
    if (!city->in_use) {
        return SIM_ERR_BAD_ARGS;
    }
    if (sim_is_online() && !sim_rules_npc_trade()) {
        return SIM_ERR_NOT_ALLOWED;
    }
    if (city->is_open || city->type != EMPIRE_CITY_TRADE || !can_spend()) {
        return SIM_ERR_REJECTED;
    }
    const full_empire_object *object = empire_object_get_full(city->empire_object_id);
    for (resource_type r = RESOURCE_MIN; r < RESOURCE_MAX; r++) {
        int stored = city_resource_count_warehouses_amount(r);
        if (resource_is_food(r)) {
            stored += city_resource_count_food_on_granaries(r) / RESOURCE_ONE_LOAD;
        }
        if (stored < object->route_resource_cost[r]) {
            return SIM_ERR_REJECTED;
        }
    }
    empire_city_open_trade(args[0], 1);
    building_menu_update();
    return SIM_OK;
}

static int trade_policy_change(const int32_t *args)
{
    int kind = args[0];
    int policy = args[1];
    if ((kind != LAND_TRADE_POLICY && kind != SEA_TRADE_POLICY) || policy < TRADE_POLICY_1 || policy > TRADE_POLICY_3) {
        return SIM_ERR_BAD_ARGS;
    }
    building_type required = kind == LAND_TRADE_POLICY ? BUILDING_CARAVANSERAI : BUILDING_LIGHTHOUSE;
    if (!building_monument_working(required) || (int) city_trade_policy_get(kind) == policy || !can_spend()) {
        return SIM_ERR_REJECTED;
    }
    city_trade_policy_set(kind, policy);
    city_finance_process_sundry(TRADE_POLICY_COST);
    return SIM_OK;
}

/* ---- Messages ---- */

static int message_read(const int32_t *args)
{
    int message_id = city_message_find(args[0]);
    if (message_id < 0) {
        return SIM_ERR_BAD_ARGS;
    }
    city_message_mark_read(message_id);
    return SIM_OK;
}

static int message_delete(const int32_t *args)
{
    int message_id = city_message_find(args[0]);
    if (message_id < 0) {
        return SIM_ERR_BAD_ARGS;
    }
    city_message_delete(message_id);
    return SIM_OK;
}

static int message_delete_all(const int32_t *args)
{
    if (!is_flag(args[0])) {
        return SIM_ERR_BAD_ARGS;
    }
    city_message_delete_all(args[0]);
    return SIM_OK;
}

static int repair(const int32_t *args)
{
    return city_construction_apply_repair(args[0]);
}

static const building_command_handler BUILDING_COMMANDS[] = {
    [CITY_CMD_BUILDING_MOTHBALL - CITY_CMD_BUILDING_MOTHBALL] = { building_mothball, 3 },
    [CITY_CMD_MONUMENT_HALT - CITY_CMD_BUILDING_MOTHBALL] = { monument_halt, 3 },
    [CITY_CMD_INDUSTRY_STOCKPILE - CITY_CMD_BUILDING_MOTHBALL] = { industry_stockpile, 3 },
    [CITY_CMD_DISTRIBUTION_GOOD - CITY_CMD_BUILDING_MOTHBALL] = { distribution_good, 4 },
    [CITY_CMD_DISTRIBUTION_ALL - CITY_CMD_BUILDING_MOTHBALL] = { distribution_all, 3 },
    [CITY_CMD_DOCK_ROUTE - CITY_CMD_BUILDING_MOTHBALL] = { dock_route, 4 },
    [CITY_CMD_BARRACKS_PRIORITY - CITY_CMD_BUILDING_MOTHBALL] = { change_barracks_priority, 3 },
    [CITY_CMD_BARRACKS_DELIVERY - CITY_CMD_BUILDING_MOTHBALL] = { barracks_delivery, 3 },
    [CITY_CMD_ROADBLOCK_PERMISSION - CITY_CMD_BUILDING_MOTHBALL] = { roadblock_permission_set, 4 },
    [CITY_CMD_ROADBLOCK_ALL - CITY_CMD_BUILDING_MOTHBALL] = { roadblock_all, 3 },
    [CITY_CMD_STORAGE_RESOURCE - CITY_CMD_BUILDING_MOTHBALL] = { storage_resource, 5 },
    [CITY_CMD_STORAGE_ALL - CITY_CMD_BUILDING_MOTHBALL] = { storage_all, 3 },
    [CITY_CMD_STORAGE_EMPTY - CITY_CMD_BUILDING_MOTHBALL] = { storage_empty, 3 },
    [CITY_CMD_STORAGE_PERMISSION - CITY_CMD_BUILDING_MOTHBALL] = { storage_permission, 4 },
    [CITY_CMD_DEPOT_ORDER - CITY_CMD_BUILDING_MOTHBALL] = { depot_order, 7 },
    [CITY_CMD_DEPOT_RECALL - CITY_CMD_BUILDING_MOTHBALL] = { depot_recall, 3 },
    [CITY_CMD_TEMPLE_MODULE - CITY_CMD_BUILDING_MOTHBALL] = { temple_module, 3 },
    [CITY_CMD_MINT_OUTPUT - CITY_CMD_BUILDING_MOTHBALL] = { mint_output, 3 },
};

static const city_command_handler GOVERNMENT_COMMANDS[] = {
    [CITY_CMD_TAX_RATE - CITY_CMD_TAX_RATE] = { tax_rate, 2 },
    [CITY_CMD_WAGES - CITY_CMD_TAX_RATE] = { wages, 2 },
    [CITY_CMD_LABOR_PRIORITY - CITY_CMD_TAX_RATE] = { labor_priority, 2 },
    [CITY_CMD_SALARY - CITY_CMD_TAX_RATE] = { salary, 1 },
    [CITY_CMD_DONATE - CITY_CMD_TAX_RATE] = { donate, 1 },
    [CITY_CMD_GIFT - CITY_CMD_TAX_RATE] = { gift, 1 },
    [CITY_CMD_FESTIVAL - CITY_CMD_TAX_RATE] = { festival, 2 },
    [CITY_CMD_GAMES - CITY_CMD_TAX_RATE] = { games, 1 },
    [CITY_CMD_RACE_BET - CITY_CMD_TAX_RATE] = { race_bet, 2 },
    [CITY_CMD_REQUEST_DISPATCH - CITY_CMD_TAX_RATE] = { request_dispatch, 2 },
    [CITY_CMD_DISTANT_BATTLE - CITY_CMD_TAX_RATE] = { distant_battle, 0 },
    [CITY_CMD_EMPIRE_SERVICE - CITY_CMD_TAX_RATE] = { empire_service, 2 },
    [CITY_CMD_DEBT_AGREEMENT - CITY_CMD_TAX_RATE] = { debt_agreement, 0 },
};

static const city_command_handler TRADE_COMMANDS[] = {
    [CITY_CMD_RESOURCE_STOCKPILE - CITY_CMD_RESOURCE_STOCKPILE] = { resource_stockpile, 2 },
    [CITY_CMD_RESOURCE_MOTHBALL - CITY_CMD_RESOURCE_STOCKPILE] = { resource_mothball, 2 },
    [CITY_CMD_RESOURCE_TRADE - CITY_CMD_RESOURCE_STOCKPILE] = { resource_trade, 3 },
    [CITY_CMD_RESOURCE_LIMIT - CITY_CMD_RESOURCE_STOCKPILE] = { resource_limit, 4 },
    [CITY_CMD_TRADE_ROUTE_OPEN - CITY_CMD_RESOURCE_STOCKPILE] = { trade_route_open, 1 },
    [CITY_CMD_TRADE_POLICY - CITY_CMD_RESOURCE_STOCKPILE] = { trade_policy_change, 2 },
};

static const city_command_handler MESSAGE_COMMANDS[] = {
    [CITY_CMD_MESSAGE_READ - CITY_CMD_MESSAGE_READ] = { message_read, 1 },
    [CITY_CMD_MESSAGE_DELETE - CITY_CMD_MESSAGE_READ] = { message_delete, 1 },
    [CITY_CMD_MESSAGE_DELETE_ALL - CITY_CMD_MESSAGE_READ] = { message_delete_all, 1 },
};

static const city_command_handler REPAIR_COMMAND = { repair, 1 };

#define HANDLER(table, first) \
    (type >= (first) && type < (int) ((first) + sizeof(table) / sizeof((table)[0])) ? &(table)[type - (first)] : 0)

static const city_command_handler *get_handler(int type)
{
    if (type == CITY_CMD_REPAIR) {
        return &REPAIR_COMMAND;
    }
    const city_command_handler *handler = HANDLER(GOVERNMENT_COMMANDS, CITY_CMD_TAX_RATE);
    if (!handler) {
        handler = HANDLER(TRADE_COMMANDS, CITY_CMD_RESOURCE_STOCKPILE);
    }
    if (!handler) {
        handler = HANDLER(MESSAGE_COMMANDS, CITY_CMD_MESSAGE_READ);
    }
    return handler;
}

int city_command_apply(const sim_input *input)
{
    int type = input->type;
    if (input->argc > SIM_MAX_ARGS) {
        return SIM_ERR_BAD_ARGS;
    }
    if (type == CITY_CMD_CONSTRUCT) {
        return city_construction_apply(input->args, input->argc);
    }
    if (type == CITY_CMD_BUILDING_PASTE) {
        building *b = input->argc >= 4 ? get_building(input->args[0], input->args[1]) : 0;
        if (!b) {
            return SIM_ERR_BAD_ARGS;
        }
        return building_data_transfer_apply(b, input->args[2], input->args[3], &input->args[4], input->argc - 4);
    }
    const building_command_handler *building_handler = HANDLER(BUILDING_COMMANDS, CITY_CMD_BUILDING_MOTHBALL);
    if (building_handler) {
        building *b = input->argc == building_handler->argc ? get_building(input->args[0], input->args[1]) : 0;
        return b ? building_handler->apply(b, &input->args[2]) : SIM_ERR_BAD_ARGS;
    }
    const city_command_handler *handler = get_handler(type);
    if (!handler) {
        return SIM_ERR_UNKNOWN_INPUT;
    }
    return input->argc == handler->argc ? handler->apply(input->args) : SIM_ERR_BAD_ARGS;
}
