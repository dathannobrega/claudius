/* Damaged snapshots, see testkit_fuzz(). Needs fork(), so not for Windows. */
#include "testkit.h"

#include "online/sim.h"
#include "online/sim_hash.h"

#include <signal.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/wait.h>
#include <unistd.h>

#define MAX_PIECES 400
#define SNAPSHOT_RULES_SIZE_OFFSET 20
#define MAX_SECONDS 60
#define TICKS_OF_GOOD_CITY 60

enum {
    CASE_REFUSED = 0,
    CASE_ACCEPTED = 10,
    CASE_BROKE_THE_NEXT_LOAD = 11
};

typedef struct {
    size_t offset;
    size_t size;
} piece;

static uint64_t random_state;

static uint32_t next(void)
{
    random_state += 0x9e3779b97f4a7c15ull;
    uint64_t value = random_state;
    value = (value ^ (value >> 30)) * 0xbf58476d1ce4e5b9ull;
    value = (value ^ (value >> 27)) * 0x94d049bb133111ebull;
    return (uint32_t) ((value ^ (value >> 31)) >> 32);
}

static uint32_t read_u32(const uint8_t *bytes)
{
    return bytes[0] | (uint32_t) bytes[1] << 8 | (uint32_t) bytes[2] << 16 | (uint32_t) bytes[3] << 24;
}

static void write_u32(uint8_t *bytes, uint32_t value)
{
    for (int i = 0; i < 4; i++) {
        bytes[i] = (uint8_t) (value >> (8 * i));
    }
}

/** All parts of a snapshot that start with their size: the pieces of the saved game, and then the sections */
static int find_pieces(const uint8_t *snapshot, size_t size, piece *pieces, size_t *state_size_offset)
{
    int count = 0;
    size_t offset = SNAPSHOT_RULES_SIZE_OFFSET + 4 + read_u32(&snapshot[SNAPSHOT_RULES_SIZE_OFFSET]);
    *state_size_offset = offset;
    offset += 4;
    size_t end_of_state = offset + read_u32(&snapshot[offset - 4]);
    while (offset + 4 <= size && count < MAX_PIECES) {
        size_t piece_size = read_u32(&snapshot[offset]);
        if (offset >= end_of_state) {
            piece_size -= 4; // sections count the bytes of the size
        }
        pieces[count].offset = offset + 4;
        pieces[count].size = piece_size;
        count++;
        offset += 4 + piece_size;
    }
    return count;
}

static uint32_t unusual_number(void)
{
    static const uint32_t NUMBERS[] = {
        0, 1, 2, 0xff, 0x100, 0x7f, 0x80, 0x7fff, 0x8000, 0xffff, 0x10000, 0x7fffffff, 0x80000000, 0xffffffff, 0xfffffff0
    };
    unsigned int count = sizeof(NUMBERS) / sizeof(NUMBERS[0]);
    unsigned int index = next() % (count + 5);
    return index < count ? NUMBERS[index] : next() % 5000;
}

static void damage_bytes(uint8_t *bytes, size_t size)
{
    if (!size) {
        return;
    }
    size_t offset = next() % size;
    // the start of a piece has its counts and sizes
    if (next() % 3 == 0) {
        offset %= 64;
    }
    switch (next() % 4) {
        case 0:
            bytes[offset] ^= 1 << next() % 8;
            break;
        case 1:
            bytes[offset] = (uint8_t) unusual_number();
            break;
        case 2:
            offset &= ~(size_t) 3;
            if (offset + 4 <= size) {
                write_u32(&bytes[offset], unusual_number());
            }
            break;
        default: {
            size_t length = next() % 64;
            for (size_t i = 0; i < length && offset + i < size; i++) {
                bytes[offset + i] = (uint8_t) next();
            }
            break;
        }
    }
}

/** Removes bytes from the end of a piece, keeping all the sizes right */
static size_t shorten_piece(uint8_t *copy, size_t size, const piece *p, size_t state_size_offset)
{
    if (!p->size) {
        return size;
    }
    uint32_t state_size = read_u32(&copy[state_size_offset]);
    size_t removed = 1 + next() % (next() % 2 && p->size > 8 ? 8 : p->size);
    size_t end = p->offset + p->size;
    memmove(&copy[end - removed], &copy[end], size - end);
    write_u32(&copy[p->offset - 4], read_u32(&copy[p->offset - 4]) - (uint32_t) removed);
    if (p->offset < state_size_offset + 4 + state_size) {
        write_u32(&copy[state_size_offset], state_size - (uint32_t) removed);
    }
    return size - removed;
}

static size_t damage(uint8_t *copy, size_t size)
{
    static piece pieces[MAX_PIECES];
    size_t state_size_offset;
    int num_pieces = find_pieces(copy, size, pieces, &state_size_offset);
    const piece *p = &pieces[next() % num_pieces];
    switch (next() % 10) {
        case 0:
            return next() % size;
        case 1:
            return shorten_piece(copy, size, p, state_size_offset);
        case 2:
            damage_bytes(copy, 200); // the envelope
            return size;
        case 3:
            damage_bytes(copy, size);
            return size;
        default:
            for (int i = 1 + next() % 3; i > 0; i--) {
                damage_bytes(&copy[p->offset], p->size);
            }
            return size;
    }
}

static void run(unsigned int ticks)
{
    sim_event event;
    for (unsigned int i = 0; i < ticks; i++) {
        sim_step();
        while (sim_poll_event(&event)) {}
    }
}

static int run_case(const uint8_t *snapshot, size_t size, unsigned int number, unsigned int ticks, int keep_checksum,
    uint64_t good_hash)
{
    random_state = number * 0xd1342543de82ef95ull;
    uint8_t *copy = malloc(size);
    memcpy(copy, snapshot, size);
    size_t copy_size = damage(copy, size);
    // in a block of its exact size, so that the address sanitizer notices any reading after its end
    uint8_t *damaged = malloc(copy_size ? copy_size : 1);
    memcpy(damaged, copy, copy_size);
    free(copy);
    int is_equal = copy_size == size && !memcmp(damaged, snapshot, size);
    if (!keep_checksum && copy_size >= SNAPSHOT_RULES_SIZE_OFFSET + 8) {
        sim_snapshot_write_checksum(damaged, copy_size);
    }
    int result = CASE_REFUSED;
    if (sim_load(damaged, copy_size) == SIM_OK) {
        result = is_equal ? CASE_REFUSED : CASE_ACCEPTED;
        sim_hash();
        run(ticks);
        uint8_t *saved;
        size_t saved_size;
        if (sim_save(&saved, &saved_size) == SIM_OK) {
            free(saved);
        }
    }
    free(damaged);
    if (sim_load(snapshot, size) != SIM_OK) {
        return CASE_BROKE_THE_NEXT_LOAD;
    }
    run(TICKS_OF_GOOD_CITY);
    return sim_hash() == good_hash ? result : CASE_BROKE_THE_NEXT_LOAD;
}

int testkit_fuzz(const uint8_t *snapshot, size_t size, unsigned int first, unsigned int count, unsigned int ticks,
    int keep_checksum)
{
    int refused = 0;
    int accepted = 0;
    int failed = 0;
    if (sim_load(snapshot, size) != SIM_OK) {
        printf("the snapshot was already damaged\n");
        return 1;
    }
    run(TICKS_OF_GOOD_CITY);
    uint64_t good_hash = sim_hash();
    for (unsigned int number = first; number < first + count; number++) {
        fflush(stdout);
        pid_t child = fork();
        if (child == 0) {
            alarm(MAX_SECONDS);
            _exit(run_case(snapshot, size, number, ticks, keep_checksum, good_hash));
        }
        int status = 0;
        if (child < 0 || waitpid(child, &status, 0) != child) {
            printf("cannot start a process\n");
            return 1;
        }
        int code = WIFEXITED(status) ? WEXITSTATUS(status) : -1;
        if (code == CASE_REFUSED) {
            refused++;
        } else if (code == CASE_ACCEPTED && !keep_checksum) {
            accepted++;
        } else {
            failed++;
            const char *reason = WIFSIGNALED(status) && WTERMSIG(status) == SIGALRM ? "never ends" :
                code == CASE_ACCEPTED ? "accepted with a wrong checksum" :
                code == CASE_BROKE_THE_NEXT_LOAD ? "the next city is not right" : "crashed";
            printf("case %u: %s\n", number, reason);
        }
    }
    printf("%u damaged snapshots: %d refused, %d accepted, %d failed\n", count, refused, accepted, failed);
    return failed;
}
