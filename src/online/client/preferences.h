#ifndef ONLINE_CLIENT_PREFERENCES_H
#define ONLINE_CLIENT_PREFERENCES_H

/**
 * @file
 * What the online game remembers in the player's computer. It has a directory of its own, next to the other
 * preferences,
 * where the network library also keeps the key of the player and the servers it knows.
 */

#define ONLINE_ADDRESS_SIZE 256
#define ONLINE_DEFAULT_ADDRESS "localhost"
/** The marks of sixteen panels */
#define ONLINE_READ_PANELS_SIZE (16 * 17 + 1)

typedef struct {
    char address[ONLINE_ADDRESS_SIZE]; /**< UTF-8 */
    char name[132];                    /**< UTF-8 */
    int show_status;                   /**< The state of the connection, in the city */
    int show_goals;                    /**< What Rome asks for, in the city */
    int look_for_updates;              /**< When the game opens */
    char read_panels[ONLINE_READ_PANELS_SIZE]; /**< See panels.h */
} online_preferences;

/** Loaded the first time */
online_preferences *online_preferences_get(void);
void online_preferences_save(void);

/** Ends in a slash. Created if it does not exist */
const char *online_preferences_directory(void);

#endif // ONLINE_CLIENT_PREFERENCES_H
