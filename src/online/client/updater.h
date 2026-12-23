#ifndef ONLINE_CLIENT_UPDATER_H
#define ONLINE_CLIENT_UPDATER_H

/**
 * @file
 * When the game looks for a newer release of itself. The dialog is window/online/update.h
 */

/** When the program starts, before it changes its directory */
void updater_start(void);
/** When it has closed everything */
void updater_finish(void);

/** Looks once for a newer release, if the player did not turn it off */
void updater_check_at_start(void);
/** A server refused this version: looks now, whatever the player chose */
void updater_check_now(void);

/** Ends the game to start the new one */
void updater_restart(void);
void updater_open_page(void);

#endif // ONLINE_CLIENT_UPDATER_H
