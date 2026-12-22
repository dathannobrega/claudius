#include "core/time.h"

static time_millis current_time;
static time_millis update_stamp;
static int has_update_stamp;

time_millis time_get_millis(void)
{
    return current_time;
}

void time_set_millis(time_millis millis)
{
    current_time = millis;
}

time_millis time_get_update_stamp(void)
{
    return has_update_stamp ? update_stamp : current_time;
}

void time_next_update_stamp(void)
{
    update_stamp++; // never repeated, not even by another city: a cache of the last one must not look valid
    has_update_stamp = 1;
}

void time_reset_update_stamp(void)
{
    has_update_stamp = 0;
}
