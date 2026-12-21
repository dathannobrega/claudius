#ifndef ONLINE_CITY_COMMAND_H
#define ONLINE_CITY_COMMAND_H

#include "online/sim_types.h"

/**
 * @file
 * The commands of the governor: construction, storage, finances, religion... (0x0001 - 0x3fff)
 */

int city_command_apply(const sim_input *input);

#endif // ONLINE_CITY_COMMAND_H
