#ifndef GAME_GAME_H
#define GAME_GAME_H

#include "translation/language_choice.h"

int game_pre_init(void);

int game_init(void);

int game_init_editor(void);

int game_reload_language(void);

/** Changes our own texts at once, also inside of an online city: nothing else is loaded again. config_save() is needed */
void game_choose_text_language(language_choice choice);

void game_run(void);

/**
 * Instead of game_run() while the window is hidden
 * @return 1 if it has to be called again soon: an online city does not wait for its player
 */
int game_run_in_background(void);

void game_draw(void);

void game_display_fps(int fps);

void game_exit_editor(void);

void game_exit(void);

#endif // GAME_GAME_H
