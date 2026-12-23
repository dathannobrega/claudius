#ifndef WINDOW_ONLINE_ARMY_H
#define WINDOW_ONLINE_ARMY_H

#include <stdint.h>

/** Chooses the legions that march against a city of another player, and what the war is for */
void window_online_army_show(int64_t target_city);

/** Chooses the legions that defend the city of an ally */
void window_online_army_show_help(int64_t city);

/** Chooses the legions that go on ships to a port. @param mission CN_MISSION_BLOCKADE or CN_MISSION_ESCORT */
void window_online_army_show_fleet(int64_t port, int mission);

#endif // WINDOW_ONLINE_ARMY_H
