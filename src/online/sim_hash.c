#include "sim.h"

#include "game/file_io.h"
#include "online/city_preview.h"

#include <stdio.h>
#include <stdlib.h>

static uint64_t hash_bytes(uint64_t hash, const uint8_t *bytes, size_t size)
{
    for (size_t i = 0; i < size; i++) {
        hash = (hash ^ bytes[i]) * 0x100000001b3ull;
    }
    return hash;
}

uint64_t sim_hash(void)
{
    uint8_t *state;
    size_t size;
    city_preview_discard();
    if (!game_file_io_write_state_to_buffer(&state, &size)) {
        return 0;
    }
    uint64_t hash = hash_bytes(0xcbf29ce484222325ull, state, size);
    free(state);
    return hash;
}

size_t sim_hash_report(char *out, size_t max)
{
    int size = snprintf(out, max, "state %016llx\n", (unsigned long long) sim_hash());
    return size < 0 ? 0 : (size_t) size;
}
