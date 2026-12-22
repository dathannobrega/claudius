#ifndef ONLINE_STATE_CHECK_H
#define ONLINE_STATE_CHECK_H

/**
 * @file
 * A snapshot can come from the network. Its checksum only finds damage by accident, so before a city that was just loaded is
 * used for anything, what the engine uses as an index without looking must be inside of its table.
 */

/** @return 0 if the city cannot be used. The reason goes to the log */
int state_check_city(void);

#endif // ONLINE_STATE_CHECK_H
