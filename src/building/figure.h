#ifndef BUILDING_FIGURE_H
#define BUILDING_FIGURE_H

#include "core/buffer.h"

void building_figure_generate(void);

/** What the format of saved games lacks, for online cities */
#define BUILDING_FIGURE_EXTRA_STATE_SIZE 8
void building_figure_save_extra_state(buffer *buf);
void building_figure_load_extra_state(buffer *buf);

#endif // BUILDING_FIGURE_H
