#include "war.h"

#include "figure/formation.h"
#include "figure/formation_legion.h"
#include "map/building.h"
#include "map/grid.h"
#include "online/sim.h"

static formation *get_legion(int formation_id)
{
    if (formation_id <= 0 || formation_id >= formation_count()) {
        return 0;
    }
    formation *m = formation_get(formation_id);
    return m->in_use == 1 && m->is_legion ? m : 0;
}

static int legion_move(formation *m, int x, int y)
{
    if (!map_grid_is_inside(x, y, 1)) {
        return SIM_ERR_BAD_ARGS;
    }
    if (m->in_distant_battle || m->cursed_by_mars) {
        return SIM_ERR_REJECTED;
    }
    int other_formation_id = formation_legion_at_building(map_grid_offset(x, y));
    if (other_formation_id && other_formation_id == m->id) {
        formation_legion_return_home(m);
    } else {
        map_tile tile = { .x = x, .y = y, .grid_offset = map_grid_offset(x, y) };
        formation_legion_move_to(m, &tile);
    }
    return SIM_OK;
}

/** The formations that the window of the legion offers */
static int can_use_layout(const formation *m, int layout)
{
    int is_infantry = m->figure_type == FIGURE_FORT_LEGIONARY || m->figure_type == FIGURE_FORT_INFANTRY;
    switch (layout) {
        case FORMATION_DOUBLE_LINE_1:
        case FORMATION_DOUBLE_LINE_2:
        case FORMATION_MOP_UP:
            return 1;
        case FORMATION_COLUMN:
            return is_infantry && m->has_military_training;
        case FORMATION_SINGLE_LINE_1:
        case FORMATION_SINGLE_LINE_2:
            return !is_infantry;
        default:
            return 0;
    }
}

static int legion_layout(formation *m, int layout)
{
    if (!can_use_layout(m, layout)) {
        return SIM_ERR_BAD_ARGS;
    }
    if (m->in_distant_battle) {
        return SIM_ERR_REJECTED;
    }
    formation_legion_change_layout(m, layout);
    return SIM_OK;
}

static int legion_return(formation *m)
{
    if (m->in_distant_battle || m->cursed_by_mars) {
        return SIM_ERR_REJECTED;
    }
    formation_legion_return_home(m);
    return SIM_OK;
}

int war_apply(const sim_input *input)
{
    const int32_t *args = input->args;
    formation *m = input->argc > 0 ? get_legion(args[0]) : 0;
    switch (input->type) {
        case SIM_CMD_LEGION_MOVE:
            return m && input->argc == 3 ? legion_move(m, args[1], args[2]) : SIM_ERR_BAD_ARGS;
        case SIM_CMD_LEGION_LAYOUT:
            return m && input->argc == 2 ? legion_layout(m, args[1]) : SIM_ERR_BAD_ARGS;
        case SIM_CMD_LEGION_RETURN:
            return m && input->argc == 1 ? legion_return(m) : SIM_ERR_BAD_ARGS;
        default:
            return SIM_ERR_UNKNOWN_INPUT;
    }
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
