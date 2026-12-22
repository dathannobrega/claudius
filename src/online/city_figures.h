#ifndef ONLINE_CITY_FIGURES_H
#define ONLINE_CITY_FIGURES_H

/**
 * Updates the figures that the advisors show and nothing else keeps up to date.
 * In single player that is done when the player opens the advisors, online once a day by the simulation:
 * what a player looks at must not change the city.
 */
void city_figures_update(void);

/** The daily update, only online */
void city_figures_update_daily(void);

#endif // ONLINE_CITY_FIGURES_H
