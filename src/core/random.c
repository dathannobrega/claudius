#include "core/random.h"

#include <string.h>
#include <stdio.h>
#include <stdlib.h>
#include <time.h>

#define MAX_RANDOM 100

static struct {
    uint32_t iv1;
    uint32_t iv2;
    int8_t random1_7bit;
    int16_t random1_15bit;
    int8_t random2_7bit;
    int16_t random2_15bit;
    int pool_index;
    int32_t pool[MAX_RANDOM];
    uint32_t calls;
    int is_deterministic;
    time_t last_seed;
} data;

void random_init(void)
{
    int is_deterministic = data.is_deterministic;
    memset(&data, 0, sizeof(data));
    data.is_deterministic = is_deterministic;
    data.iv1 = 0x54657687;
    data.iv2 = 0x72641663;
}

void random_seed(uint32_t seed)
{
    // the registers are 31 bits wide and must not be zero
    data.iv1 = ((seed * 2654435761u) & 0x7fffffff) | 1;
    data.iv2 = (((seed ^ 0x9e3779b9u) * 2246822519u) & 0x7fffffff) | 1;
    random_generate_pool();
}

void random_generate_next(void)
{
    data.calls = 0;
    data.pool[data.pool_index++] = data.random1_7bit;
    if (data.pool_index >= MAX_RANDOM) {
        data.pool_index = 0;
    }
    for (int i = 0; i < 31; i++) {
        unsigned int r1 = (((data.iv1 & 0x10) >> 4) ^ data.iv1) & 1;
        unsigned int r2 = (((data.iv2 & 0x10) >> 4) ^ data.iv2) & 1;
        data.iv1 = data.iv1 >> 1;
        data.iv2 = data.iv2 >> 1;
        if (r1) {
            data.iv1 |= 0x40000000;
        }
        if (r2) {
            data.iv2 |= 0x40000000;
        }
    }
    data.random1_7bit = data.iv1 & 0x7f;
    data.random1_15bit = data.iv1 & 0x7fff;
    data.random2_7bit = data.iv2 & 0x7f;
    data.random2_15bit = data.iv2 & 0x7fff;
}

void random_generate_pool(void)
{
    data.pool_index = 0;
    for (int i = 0; i < MAX_RANDOM; i++) {
        random_generate_next();
    }
}

int8_t random_byte(void)
{
    return data.random1_7bit;
}

int8_t random_byte_alt(void)
{
    return data.random2_7bit;
}

int16_t random_short(void)
{
    return data.random1_15bit;
}

int16_t random_short_alt(void)
{
    return data.random2_15bit;
}


int32_t random_from_pool(int index)
{
    return data.pool[(data.pool_index + index) % MAX_RANDOM];
}

void random_load_state(buffer *buf)
{
    data.iv1 = buffer_read_u32(buf);
    data.iv2 = buffer_read_u32(buf);
}

void random_save_state(buffer *buf)
{
    buffer_write_u32(buf, data.iv1);
    buffer_write_u32(buf, data.iv2);
}

void random_save_full_state(buffer *buf)
{
    buffer_write_u32(buf, data.iv1);
    buffer_write_u32(buf, data.iv2);
    buffer_write_i32(buf, data.random1_7bit);
    buffer_write_i32(buf, data.random1_15bit);
    buffer_write_i32(buf, data.random2_7bit);
    buffer_write_i32(buf, data.random2_15bit);
    buffer_write_i32(buf, data.pool_index);
    buffer_write_u32(buf, data.calls);
    for (int i = 0; i < MAX_RANDOM; i++) {
        buffer_write_i32(buf, data.pool[i]);
    }
}

void random_load_full_state(buffer *buf)
{
    data.iv1 = buffer_read_u32(buf);
    data.iv2 = buffer_read_u32(buf);
    data.random1_7bit = buffer_read_i32(buf) & 0x7f;
    data.random1_15bit = buffer_read_i32(buf) & 0x7fff;
    data.random2_7bit = buffer_read_i32(buf) & 0x7f;
    data.random2_15bit = buffer_read_i32(buf) & 0x7fff;
    data.pool_index = buffer_read_u32(buf) % MAX_RANDOM;
    data.calls = buffer_read_u32(buf);
    for (int i = 0; i < MAX_RANDOM; i++) {
        data.pool[i] = buffer_read_i32(buf) & 0x7f;
    }
}

void random_set_deterministic(int deterministic)
{
    data.is_deterministic = deterministic;
}

int random_from_simulation(void)
{
    if (!data.is_deterministic) {
        return random_from_stdlib();
    }
    uint64_t z = (((uint64_t) data.iv1 << 32) | data.iv2) + ++data.calls * 0x9e3779b97f4a7c15ull;
    z = (z ^ (z >> 30)) * 0xbf58476d1ce4e5b9ull;
    z = (z ^ (z >> 27)) * 0x94d049bb133111ebull;
    return (int) ((z ^ (z >> 31)) >> 33);
}

int random_between_from_simulation(int min, int max)
{
    return max > min ? min + random_from_simulation() % (max - min) : min;
}

int random_from_stdlib(void)
{
    time_t t;
    t = time(&t);
    if (data.last_seed != t) {
        srand((unsigned int) t);
        data.last_seed = t;
    }
    return rand();
}

int random_between_from_stdlib(int min, int max)
{
    int diff = max - min;
    int rnd = 0;
    if (diff > 0) {
        rnd = random_from_stdlib() % diff;
    }
    return min + rnd;
}

double random_fractional_from_stdlib(void)
{
    return (double) random_from_stdlib() / (double) RAND_MAX;
}
