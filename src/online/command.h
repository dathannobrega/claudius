#ifndef ONLINE_COMMAND_H
#define ONLINE_COMMAND_H

#include "online/sim_types.h"

/**
 * @file
 * Everything the player can do to a city, as data.
 *
 * The user interface never changes the city directly: it calls command_send(). In a single player game the command is
 * applied right away. In an online city it goes to the server and is applied by every copy of the city at the same tick.
 */

/** Applies an input to the city now. @return sim_result */
int command_apply(const sim_input *input);

/** Called by the user interface. Applies the command or sends it to the server, depending on the kind of game. */
int command_send(uint16_t type, int argc, const int32_t *args);

/** Where command_send() delivers the commands of an online city. */
void command_set_online_sender(void (*sender)(const sim_input *input));

#endif // ONLINE_COMMAND_H
