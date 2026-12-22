#ifndef ONLINE_PORTABLE_MATH_H
#define ONLINE_PORTABLE_MATH_H

/**
 * @file
 * The last digits of log10(), pow() and the like depend on the C library, and so would the city of an online game. These
 * only use additions, multiplications and divisions, whose results are the same everywhere. In an offline game they call the
 * C library.
 */

double portable_log10(double value);

double portable_pow(double base, double exponent);

/** Removes the fraction. What does not fit gives the closest integer, and not a number gives 0. */
int portable_to_int(double value);

#endif // ONLINE_PORTABLE_MATH_H
