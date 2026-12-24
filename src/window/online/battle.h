#ifndef WINDOW_ONLINE_BATTLE_H
#define WINDOW_ONLINE_BATTLE_H

/** The battle that is loaded, seen by the commander of one of its sides */
void window_online_battle_show(void);

#ifdef ONLINE_UI_SCRIPT
int window_online_battle_num_chosen(void);
#endif

#endif // WINDOW_ONLINE_BATTLE_H
