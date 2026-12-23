#include "fake_net.h"

#include "game/system.h"
#include "online/client/update.h"

#include <stdio.h>
#include <string.h>

/* An invented new version of the game, for the pictures. Nothing is downloaded. */

#define SIZE 29876543
#define DOWNLOAD_MILLIS 8000

static struct {
    cu_state state;
    cu_error error;
    int newer;
    uint64_t start;
} data;

void fake_update_command(const char *command)
{
    int number = 0;
    if (strcmp(command, "new") == 0) {
        data.newer = 2012;
        data.state = CU_STATE_AVAILABLE;
    } else if (strcmp(command, "none") == 0) {
        data.newer = 0;
        data.state = CU_STATE_LATEST;
    } else if (strcmp(command, "checking") == 0) {
        data.newer = 0;
        data.state = CU_STATE_CHECKING;
    } else if (strcmp(command, "installing") == 0) {
        data.state = CU_STATE_INSTALLING;
    } else if (sscanf(command, "error %d", &number) == 1) {
        data.state = CU_STATE_FAILED;
        data.error = (cu_error) number;
    }
}

void cu_start(const char *address, int number, int is_test)
{}

int cu_is_release(void)
{
    return data.state != CU_STATE_IDLE;
}

cu_state cu_get_state(void)
{
    return data.state;
}

cu_error cu_get_error(void)
{
    return data.state == CU_STATE_FAILED ? data.error : CU_ERROR_NONE;
}

int cu_number(void)
{
    return 1987;
}

int cu_newer_number(void)
{
    return data.newer;
}

int64_t cu_size(void)
{
    return data.newer ? SIZE : 0;
}

int64_t cu_received(void)
{
    int64_t millis = (int64_t) (system_get_ticks() - data.start);
    return data.state != CU_STATE_DOWNLOADING ? 0 : millis >= DOWNLOAD_MILLIS ? SIZE : SIZE / DOWNLOAD_MILLIS * millis;
}

void cu_check(void)
{}

void cu_install(void)
{
    data.state = CU_STATE_DOWNLOADING;
    data.start = system_get_ticks();
}

void cu_cancel(void)
{
    data.state = data.newer ? CU_STATE_AVAILABLE : CU_STATE_IDLE;
}

void cu_open_page(const char *address)
{}

void cu_finish(int can_restart)
{}
