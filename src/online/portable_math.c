#include "portable_math.h"

#include "online/sim.h"

#include <limits.h>
#include <math.h>

#define LN_2 0.69314718055994530942
#define LN_10 2.30258509299404568402
#define SQRT_2 1.41421356237309504880
#define MAX_EXPONENT 1100 // of 2: further than any number of type double
#define SERIES_TERMS 24

/** @param value Must be positive and finite */
static double natural_logarithm(double value)
{
    int exponent = 0;
    while (value > SQRT_2) {
        value /= 2;
        exponent++;
    }
    while (value < SQRT_2 / 2) {
        value *= 2;
        exponent--;
    }
    double ratio = (value - 1) / (value + 1);
    double square = ratio * ratio;
    double sum = 0;
    for (int i = SERIES_TERMS; i >= 0; i--) {
        sum = sum * square + 1.0 / (2 * i + 1);
    }
    return 2 * ratio * sum + exponent * LN_2;
}

static double exponential(double value)
{
    double steps = floor(value / LN_2 + 0.5);
    if (steps > MAX_EXPONENT) {
        return HUGE_VAL;
    }
    if (steps < -MAX_EXPONENT) {
        return 0;
    }
    double rest = value - steps * LN_2;
    double sum = 1;
    for (int i = SERIES_TERMS; i > 0; i--) {
        sum = sum * rest / i + 1;
    }
    for (; steps > 0; steps--) {
        sum *= 2;
    }
    for (; steps < 0; steps++) {
        sum /= 2;
    }
    return sum;
}

double portable_log10(double value)
{
    if (!sim_is_online() || !(value > 0) || value >= HUGE_VAL) {
        return log10(value); // exact for the values that are not positive numbers
    }
    return natural_logarithm(value) / LN_10;
}

static double integer_power(double base, unsigned int exponent)
{
    double result = 1;
    while (exponent) {
        if (exponent & 1) {
            result *= base;
        }
        base *= base;
        exponent >>= 1;
    }
    return result;
}

double portable_pow(double base, double exponent)
{
    int is_integer = exponent == floor(exponent) && fabs(exponent) <= INT_MAX;
    if (!sim_is_online() || (!is_integer && (!(base > 0) || base >= HUGE_VAL))) {
        return pow(base, exponent); // exact for a base that is not a positive number
    }
    if (is_integer) {
        double result = integer_power(base, (unsigned int) fabs(exponent));
        return exponent < 0 ? 1 / result : result;
    }
    return exponential(exponent * natural_logarithm(base));
}

int portable_to_int(double value)
{
    if (value != value) {
        return 0;
    }
    if (value >= INT_MAX) {
        return INT_MAX;
    }
    return value <= INT_MIN ? INT_MIN : (int) value;
}
