#ifndef WINDOW_ONLINE_DIPLOMACY_H
#define WINDOW_ONLINE_DIPLOMACY_H

#include <stdint.h>

void window_online_diplomacy_show(void);
/** @param account 0 for nobody in particular */
void window_online_diplomacy_show_governor(int64_t account);
void window_online_diplomacy_show_alliances(void);
/** @param with an account, or 0 for the own alliance */
void window_online_diplomacy_show_talk(int64_t with);

#endif // WINDOW_ONLINE_DIPLOMACY_H
