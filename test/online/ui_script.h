#ifndef TEST_ONLINE_UI_SCRIPT_H
#define TEST_ONLINE_UI_SCRIPT_H

/**
 * @file
 * Plays with the user interface as a person does, following a script, see README.md. Only built with ONLINE_UI_SCRIPT.
 */

/** Before the game runs and draws a frame: moves the mouse, presses the keys... */
void ui_script_before_frame(void);
/** Once the frame was drawn, before it is shown */
void ui_script_after_frame(void);

#endif // TEST_ONLINE_UI_SCRIPT_H
