#include "command.h"

#include "online/absence.h"
#include "online/city_command.h"
#include "online/economy.h"
#include "online/sim.h"
#include "online/town.h"
#include "online/war.h"

#include <string.h>

static void (*online_sender)(const sim_input *input);

int command_apply(const sim_input *input)
{
    if (input->type < SIM_INPUT_MILITARY_FIRST) {
        return war_in_battle() ? SIM_ERR_NOT_ALLOWED : city_command_apply(input);
    }
    if (input->type == SIM_SYS_SET_ABSENCE) {
        return absence_apply(input);
    }
    if (input->type == SIM_SYS_RAISE_TOWN) {
        return town_raise(input);
    }
    if (input->type < SIM_INPUT_SYSTEM_FIRST || input->type >= SIM_SYS_LEGION_DISPATCH) {
        return war_apply(input);
    }
    return economy_apply(input);
}

int command_send(uint16_t type, int argc, const int32_t *args)
{
    if (argc < 0 || argc > SIM_MAX_ARGS) {
        return SIM_ERR_BAD_ARGS;
    }
    sim_input input;
    memset(&input, 0, sizeof(sim_input));
    input.type = type;
    input.faction = SIM_FACTION_CITY;
    input.argc = argc;
    memcpy(input.args, args, argc * sizeof(int32_t));
    if (sim_is_online()) {
        if (online_sender) {
            online_sender(&input);
        }
        return SIM_OK;
    }
    return command_apply(&input);
}

void command_set_online_sender(void (*sender)(const sim_input *input))
{
    online_sender = sender;
}
