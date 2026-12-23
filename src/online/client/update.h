#ifndef ONLINE_CLIENT_UPDATE_H
#define ONLINE_CLIENT_UPDATE_H

#include <stdint.h>

/**
 * @file
 * The game replaces itself with its last release. Written in Rust, like the network: online/crates/net/src/update.rs, over
 * online/crates/update. All the functions are for the main thread and return at once, except cu_finish().
 *
 * Nothing is downloaded before cu_install(). If something fails, the game that is there stays as it was.
 */

#ifdef __cplusplus
extern "C" {
#endif

typedef enum {
    CU_STATE_IDLE = 0,
    CU_STATE_CHECKING,
    CU_STATE_LATEST,      /**< There is nothing newer than this game */
    CU_STATE_AVAILABLE,   /**< cu_install() gets it */
    CU_STATE_DOWNLOADING,
    CU_STATE_INSTALLING,
    CU_STATE_READY,       /**< The new game is in place, and starts when this one ends */
    CU_STATE_FAILED       /**< See cu_get_error(). cu_install() or cu_check() try again */
} cu_state;

typedef enum {
    CU_ERROR_NONE = 0,
    CU_ERROR_NETWORK,
    CU_ERROR_DAMAGED,       /**< What arrived is not what the release says */
    CU_ERROR_MOVE_THE_GAME, /**< It cannot write where it is */
    CU_ERROR_DISK_FULL,
    CU_ERROR_FILE,          /**< A file could not be replaced */
    CU_ERROR_NOT_POSSIBLE   /**< Not one of the packages: the system installed it, for example */
} cu_error;

/**
 * Before anything else of the game: it remembers the arguments and the directory, and undoes an update that was interrupted.
 * @param address Where the files of the last release are
 * @param number Of this game. 0 is a game that was compiled at home, that is never replaced
 * @param is_test Allows an address without encryption
 */
void cu_start(const char *address, int number, int is_test);

/** @return 0 if this game is none of the releases, and then nothing here does anything */
int cu_is_release(void);

cu_state cu_get_state(void);
cu_error cu_get_error(void);

int cu_number(void);
/** Of the newer release, 0 if there is none */
int cu_newer_number(void);
int64_t cu_size(void);
int64_t cu_received(void);

void cu_check(void);
void cu_install(void);
/** What is being installed goes on */
void cu_cancel(void);

/** Shows the releases in the browser of the player */
void cu_open_page(const char *address);

/**
 * The very last thing that the game does. Waits for files that are being replaced.
 * @param can_restart If the new game is ready, starts it
 */
void cu_finish(int can_restart);

#ifdef __cplusplus
}
#endif

#endif // ONLINE_CLIENT_UPDATE_H
