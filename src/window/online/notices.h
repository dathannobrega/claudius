#ifndef WINDOW_ONLINE_NOTICES_H
#define WINDOW_ONLINE_NOTICES_H

/** Part of a layout function, see ui.h. A click makes a notice go away. @return the height that they take */
int window_online_notices_layout(int x, int y, int width);
/** The last two in one line each, for the windows that have a place for them */
void window_online_notices_layout_last(int x, int y, int width);

#endif // WINDOW_ONLINE_NOTICES_H
