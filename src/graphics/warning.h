#ifndef GRAPHICS_WARNING_H
#define GRAPHICS_WARNING_H

void warning_draw(void);

/** @return Where the lowest warning ends, or 0 if there is none or if none of them can reach this far to the left */
int warning_bottom_left_of(int x);

#endif // GRAPHICS_WARNING_H
