/* Included before everything else by online/scripts/ui-test.sh. Memory without a value would make two games look different */
#ifndef TESTKIT_ZERO_MALLOC_H
#define TESTKIT_ZERO_MALLOC_H

// map/random.c has a variable with the name of this function
#define random libc_random
#include <stdlib.h>
#undef random

static inline void *zero_malloc(size_t size)
{
    return calloc(1, size);
}

#define malloc zero_malloc

#endif // TESTKIT_ZERO_MALLOC_H
