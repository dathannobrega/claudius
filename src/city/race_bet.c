#include "city/data_private.h"
#include "city/warning.h"
#include "core/random.h"
#include "festival.h"
#include "online/sim.h"
#include "race_bet.h"

static int get_random_race_result(void)
{
    return (random_from_simulation() % 4) + 1;
}

int has_bet_in_progress(void)
{
    return city_data.games.chosen_horse != NO_BET && city_data.games.bet_amount;
}

void race_bet_cancel(void)
{
    city_data.games.chosen_horse = NO_BET;
    city_data.games.bet_amount = 0;
}

void race_result_process(void)
{
    if (city_data.games.chosen_horse != NO_BET && !sim_is_online()) {
        // bet success
        if (get_random_race_result() == city_data.games.chosen_horse) {
            city_data.emperor.personal_savings += city_data.games.bet_amount * (city_festival_games_active() ? 4 : 2);
            city_warning_show(WARNING_BET_VICTORY, NEW_WARNING_SLOT);
        } else {
            if (city_data.emperor.personal_savings > city_data.games.bet_amount) {
                city_data.emperor.personal_savings -= city_data.games.bet_amount;
            } else {
                city_data.emperor.personal_savings = 0;
            }
            city_warning_show(WARNING_BET_DEFEAT, NEW_WARNING_SLOT);
        }

        race_bet_cancel();
    }
}
