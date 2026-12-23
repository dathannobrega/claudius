#include "updater.h"

#include "game/system.h"
#include "online/client/preferences.h"
#include "online/client/update.h"

#include <stdlib.h>

/* Both come from cmake, see Online.cmake. Only the releases have a number */
#ifndef CLAUDIUS_RELEASE
#define CLAUDIUS_RELEASE 0
#endif
#ifndef CLAUDIUS_RELEASES_PAGE
#define CLAUDIUS_RELEASES_PAGE "https://github.com/dathannobrega/claudius/releases/latest"
#endif

static struct {
    int was_checked;
    int is_restarting;
} data;

void updater_start(void)
{
    const char *address = CLAUDIUS_RELEASES_PAGE "/download";
    int number = CLAUDIUS_RELEASE;
    int is_test = 0;
#ifdef ONLINE_UI_SCRIPT
    // to try it with a directory of this computer instead of the real releases
    if (getenv("CLAUDIUS_UPDATE_ADDRESS")) {
        address = getenv("CLAUDIUS_UPDATE_ADDRESS");
        is_test = 1;
    }
#endif
    cu_start(address, number, is_test);
}

void updater_finish(void)
{
    cu_finish(data.is_restarting);
}

void updater_check_at_start(void)
{
    if (!data.was_checked && online_preferences_get()->look_for_updates) {
        data.was_checked = 1;
        cu_check();
    }
}

void updater_check_now(void)
{
    data.was_checked = 1;
    cu_check();
}

void updater_restart(void)
{
    data.is_restarting = 1;
    system_exit();
}

void updater_open_page(void)
{
    cu_open_page(CLAUDIUS_RELEASES_PAGE);
}
