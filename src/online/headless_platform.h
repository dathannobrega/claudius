#ifndef ONLINE_HEADLESS_PLATFORM_H
#define ONLINE_HEADLESS_PLATFORM_H

/** Installs a renderer that draws nothing. Only exists in the city worker. */
void headless_set_renderer(void);

/** Opens a window without content: the simulation asks which one is open. */
void headless_show_window(void);

#endif // ONLINE_HEADLESS_PLATFORM_H
