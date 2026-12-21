#include "extra_state.h"

void extra_state_reset(void)
{
}

void extra_state_save_state(buffer *buf)
{
    buffer_init_dynamic(buf, 0);
}

int extra_state_load_state(buffer *buf)
{
    return 1;
}
