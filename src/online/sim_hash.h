#ifndef ONLINE_SIM_HASH_H
#define ONLINE_SIM_HASH_H

/**
 * @file
 * Beyond sim_hash() and sim_hash_report() (online/sim.h): to find which element diverged.
 */

/**
 * Describes everything that goes into the hash as text, one line per element, for a line by line comparison of two
 * cities that should be equal.
 */
void sim_hash_describe(void (*write_line)(const char *line));

#endif // ONLINE_SIM_HASH_H
