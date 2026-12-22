#ifndef WINDOW_ONLINE_EMPIRE_H
#define WINDOW_ONLINE_EMPIRE_H

#include <stdint.h>

/**
 * The map of the online empire: the first thing that the player sees after connecting, and what the classic map of the
 * empire becomes inside an online city.
 */
void window_online_empire_show(void);
/** Before connecting to a server: what was selected may be of another one */
void window_online_empire_forget(void);
/** The same, with a city selected */
void window_online_empire_show_city(int64_t city);

#endif // WINDOW_ONLINE_EMPIRE_H
