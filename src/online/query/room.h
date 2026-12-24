#ifndef ONLINE_QUERY_ROOM_H
#define ONLINE_QUERY_ROOM_H

/**
 * @file
 * This directory has what the game of a player asks its copy of the city, and nothing else: how much fits, what something would
 * do. The server does not ask, so the answers are no part of the identity of the simulation (online/crates/sim-id), and a game
 * with a new question enters the server that is already there.
 *
 * For that to be true, a question changes nothing that sim_save() writes or that a later tick reads, and no file of the
 * simulation includes these headers. online/crates/sim-sys/tests/queries.rs asks everything that is declared here, and compares
 * the city with one that nobody asked.
 *
 * If the city has to know the answer to go on, or if the server asks for it, it is no question: it belongs to the simulation.
 */

/**
 * With the orders that the player gave to his warehouses and granaries.
 * @return Loads of a resource that the city would take in now, 0 if there is no city
 */
int sim_get_room(int resource);

#endif // ONLINE_QUERY_ROOM_H
