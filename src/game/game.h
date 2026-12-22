#ifndef GAME_GAME_H
#define GAME_GAME_H

int game_pre_init(void);

int game_init(void);

int game_init_editor(void);

int game_reload_language(void);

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
