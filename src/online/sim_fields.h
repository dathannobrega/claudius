#ifndef ONLINE_SIM_FIELDS_H
#define ONLINE_SIM_FIELDS_H

/**
 * @file
 * The fields of the big structs that the simulation reads: they are hashed (sim_hash.c) and kept exactly by a snapshot
 * (extra_state.c). X takes a field, ARRAY an array of numbers.
 *
 * What is left out of the lists is presentation, written by the drawing code or by the interface of one player:
 *  - building: last_update (update stamp), is_deleted, monument.secondary_frame, data.warehouse.flag_frame, fumigation_*
 *  - figure: the image ids and the position of the cart, the phrases
 * A new field of one of these structs must be added here if the simulation reads it.
 */
#define BUILDING_FIELDS(X, ARRAY) \
    X(id) X(state) X(faction_id) X(unknown_value) X(size) X(house_is_merged) X(house_size) X(x) X(y) X(grid_offset) \
    X(type) X(subtype.house_level) X(road_network_id) X(created_sequence) X(houses_covered) \
    X(percentage_houses_covered) X(house_population) X(house_population_room) X(distance_from_entry) \
    X(house_highest_population) X(house_unreachable_ticks) X(road_access_x) X(road_access_y) X(figure_id) \
    X(figure_id2) X(immigrant_figure_id) X(figure_id4) X(figure_spawn_delay) X(days_since_offering) \
    X(figure_roam_direction) X(has_water_access) X(prev_part_building_id) X(next_part_building_id) \
    X(house_sentiment_message) X(has_well_access) X(num_workers) X(labor_category) X(output_resource_id) \
    X(has_road_access) X(house_criminal_active) X(damage_risk) X(fire_risk) X(fire_duration) X(fire_proof) \
    X(house_figure_generation_delay) X(house_tax_coverage) X(house_pantheon_access) X(formation_id) X(monthly_levy) \
    X(data.dock.queued_docker_id) X(data.dock.num_ships) X(data.dock.orientation) X(data.dock.trade_ship_id) \
    X(data.dock.has_accepted_route_ids) X(data.dock.accepted_route_ids) ARRAY(data.distribution.cartpusher_ids) \
    X(data.market.fetch_inventory_id) X(data.market.is_mess_hall) X(data.industry.progress) \
    X(data.industry.blessing_days_left) X(data.industry.curse_days_left) X(data.industry.has_raw_materials) \
    X(data.industry.has_fish) X(data.industry.is_stockpiling) X(data.industry.orientation) \
    X(data.industry.fishing_boat_id) X(data.industry.age_months) X(data.industry.average_production_per_month) \
    X(data.industry.production_current_month) X(data.entertainment.num_shows) X(data.entertainment.days1) \
    X(data.entertainment.days2) X(data.entertainment.play) X(data.house.theater) X(data.house.amphitheater_actor) \
    X(data.house.amphitheater_gladiator) X(data.house.colosseum_gladiator) X(data.house.colosseum_lion) \
    X(data.house.hippodrome) X(data.house.school) X(data.house.library) X(data.house.academy) X(data.house.barber) \
    X(data.house.clinic) X(data.house.bathhouse) X(data.house.hospital) X(data.house.temple_ceres) \
    X(data.house.temple_neptune) X(data.house.temple_mercury) X(data.house.temple_mars) X(data.house.temple_venus) \
    X(data.house.no_space_to_expand) X(data.house.num_foods) X(data.house.entertainment) X(data.house.education) \
    X(data.house.health) X(data.house.num_gods) X(data.house.devolve_delay) X(data.house.evolve_text_id) \
    X(data.rubble.og_type) X(data.rubble.og_grid_offset) X(data.rubble.og_size) X(data.rubble.og_orientation) \
    X(data.roadblock.exceptions) X(data.depot.current_order.resource_type) \
    X(data.depot.current_order.src_storage_id) X(data.depot.current_order.dst_storage_id) \
    X(data.depot.current_order.condition.condition_type) X(data.depot.current_order.condition.threshold) \
    X(data.fort.orientation) X(monument.upgrades) X(monument.progress) X(monument.phase) X(tax_income_or_storage) \
    X(house_days_without_food) X(has_plague) X(desirability) X(is_close_to_water) X(storage_id) \
    X(sentiment.house_happiness) X(has_problem) X(house_tavern_wine_access) X(house_tavern_food_access) \
    X(house_arena_gladiator) X(house_arena_lion) X(is_tourism_venue) X(tourism_disabled) X(tourism_income) \
    X(tourism_income_this_year) X(variant) X(upgrade_level) X(strike_duration_days) X(sickness_level) \
    X(sickness_duration) X(sickness_doctor_cure) X(has_latrines_access) X(cooldown_advanced_sentiment) \
    ARRAY(resources) ARRAY(accepted_goods)

#define FIGURE_FIELDS(X, ARRAY) \
    X(id) X(image_offset) X(alternative_location_index) X(flotsam_visible) X(next_figure_id_on_same_tile) X(type) \
    X(resource_id) X(use_cross_country) X(is_friendly) X(state) X(faction_id) X(action_state_before_attack) \
    X(direction) X(previous_tile_direction) X(attack_direction) X(x) X(y) X(previous_tile_x) X(previous_tile_y) \
    X(missile_height) X(damage) X(grid_offset) X(destination_x) X(destination_y) X(destination_grid_offset) \
    X(source_x) X(source_y) X(formation_position_x.soldier) X(formation_position_y.soldier) X(disallow_diagonal) \
    X(wait_ticks) X(action_state) X(progress_on_tile) X(routing_path_id) X(routing_path_current_tile) \
    X(routing_path_length) X(in_building_wait_ticks) X(is_on_road) X(max_roam_length) X(roam_length) \
    X(roam_choose_destination) X(roam_random_counter) X(roam_turn_direction) X(roam_ticks_until_next_turn) \
    X(cross_country_x) X(cross_country_y) X(cc_destination_x) X(cc_destination_y) X(cc_delta_x) X(cc_delta_y) \
    X(cc_delta_xy) X(cc_direction) X(speed_multiplier) X(building_id) X(immigrant_building_id) \
    X(destination_building_id) X(formation_id) X(index_in_formation) X(formation_at_rest) X(migrant_num_people) \
    X(is_ghost) X(min_max_seen) X(progress_to_next_tick) X(beach_slowdown_accumulator) X(leading_figure_id) \
    X(attack_image_offset) X(wait_ticks_missile) X(empire_city_id) X(trader_amount_bought) X(name) X(terrain_usage) \
    X(loads_sold_or_carrying) X(is_boat) X(height_adjusted_ticks) \
    X(collecting_item_id) X(trade_ship_failed_dock_attempts) X(trader_id) X(wait_ticks_next_target) \
    X(target_figure_id) X(targeted_by_figure_id) X(created_sequence) X(target_figure_created_sequence) \
    X(figures_on_same_tile_index) X(num_attackers) X(attacker_id1) X(attacker_id2) X(opponent_id) \
    X(last_visited_index) X(last_destinatation_id) X(tourist.tourist_money_spent) \
    ARRAY(tourist.ticks_since_last_visited_id) ARRAY(tourist.visited_building_type_ids) X(tourist.tourist_rank)

#define FORMATION_FIELDS(X, ARRAY) \
    X(id) X(faction_id) X(in_use) X(is_herd) X(is_legion) X(legion_id) X(layout) X(direction) X(orientation) \
    X(morale) X(months_from_home) X(months_low_morale) X(months_very_low_morale) X(figure_type) X(num_figures) \
    X(max_figures) ARRAY(figures) X(total_damage) X(max_total_damage) X(x) X(y) X(x_home) X(y_home) X(building_id) \
    X(standard_x) X(standard_y) X(standard_figure_id) X(destination_x) X(destination_y) X(destination_building_id) \
    X(wait_ticks) X(is_halted) X(is_moving) X(is_charging) X(recent_fight) X(unknown_fired) X(missile_fired) \
    X(missile_attack_timeout) X(missile_attack_formation_id) X(started_moving_from_grid_offset) \
    X(halted_at_grid_offset) X(traveled_tiles) X(halted_for_months) X(empire_service) X(in_distant_battle) \
    X(cursed_by_mars) X(has_military_training) X(legion_recruit_type) X(is_at_fort) \
    X(mess_hall_max_morale_modifier) X(enemy_type) X(enemy_legion_index) X(attack_type) X(invasion_id) \
    X(invasion_sequence) X(enemy_state.duration_halt) X(enemy_state.duration_advance) \
    X(enemy_state.duration_regroup) X(herd_direction) X(herd_wolf_spawn_delay) X(prev.layout) X(prev.x_home) \
    X(prev.y_home) X(target_formation_id)

#endif // ONLINE_SIM_FIELDS_H
