#include "city_figures.h"

#include "city/culture.h"
#include "city/emperor.h"
#include "city/finance.h"
#include "city/gods.h"
#include "city/houses.h"
#include "city/migration.h"
#include "city/ratings.h"
#include "city/resource.h"
#include "figure/formation.h"
#include "online/sim.h"

void city_figures_update(void)
{
    city_finance_estimate_taxes();
    city_finance_estimate_wages();
    city_finance_update_interest();
    city_finance_update_salary();
    city_finance_calculate_totals();

    city_migration_determine_no_immigration_cause();

    city_houses_calculate_culture_demands();
    city_culture_update_coverage();

    city_resource_calculate_food_stocks_and_supply_wheat();
    formation_calculate_figures();

    city_ratings_update_explanations();
}

void city_figures_update_daily(void)
{
    if (!sim_is_online()) {
        return;
    }
    city_figures_update();
    city_gods_calculate_least_happy();
    city_emperor_calculate_gift_costs();
}
