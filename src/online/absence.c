#include "absence.h"

#include "online/war.h"

static struct {
    int32_t is_away;
} data;

int absence_apply(const sim_input *input)
{
    if (input->argc != 1 || input->args[0] < 0 || input->args[0] > 1) {
        return SIM_ERR_BAD_ARGS;
    }
    data.is_away = input->args[0];
    return SIM_OK;
}

int absence_protects_city(void)
{
    return data.is_away && !war_in_battle();
}

void absence_reset(void)
{
    data.is_away = 0;
}

void absence_save_state(buffer *buf)
{
    buffer_init_dynamic(buf, sizeof(int32_t));
    buffer_write_i32(buf, data.is_away);
}

int absence_load_state(buffer *buf)
{
    if (buffer_load_dynamic(buf) != sizeof(int32_t)) {
        return 0;
    }
    data.is_away = buffer_read_i32(buf);
    return data.is_away == 0 || data.is_away == 1;
}
