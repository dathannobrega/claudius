#include "economy.h"

int economy_apply(const sim_input *input)
{
    return SIM_ERR_UNKNOWN_INPUT;
}

void economy_reset(void)
{
}

void economy_save_state(buffer *buf)
{
    buffer_init_dynamic(buf, 0);
}

int economy_load_state(buffer *buf)
{
    return 1;
}
