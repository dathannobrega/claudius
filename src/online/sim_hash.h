#ifndef ONLINE_SIM_HASH_H
#define ONLINE_SIM_HASH_H

#include <stddef.h>
#include <stdint.h>

/**
 * @file
 * Beyond sim_hash() and sim_hash_report() (online/sim.h): to find which element diverged.
 */

/**
 * Describes everything that goes into the hash as text, one line per element, for a line by line comparison of two
 * cities that should be equal.
 */
void sim_hash_describe(void (*write_line)(const char *line));

/** Fast, and the same in every system. Not for protection against somebody who chooses the bytes */
uint64_t sim_hash_bytes(const uint8_t *bytes, size_t size);

/**
 * Writes the checksum of a snapshot in its header, as sim_save() does. sim_load() refuses a snapshot whose checksum is wrong,
 * so tests that damage a snapshot need this to get past that check.
 */
void sim_snapshot_write_checksum(uint8_t *snapshot, size_t size);

#endif // ONLINE_SIM_HASH_H
