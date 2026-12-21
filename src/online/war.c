#include "war.h"

int war_apply(const sim_input *input)
{
    return SIM_ERR_UNKNOWN_INPUT;
}

int war_in_battle(void)
{
    return 0;
}

void war_reset(void)
{
}

void war_save_state(buffer *buf)
{
    buffer_init_dynamic(buf, 0);
}

int war_load_state(buffer *buf)
{
    return 1;
}
