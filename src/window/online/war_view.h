#ifndef WINDOW_ONLINE_WAR_VIEW_H
#define WINDOW_ONLINE_WAR_VIEW_H

#include "graphics/color.h"
#include "input/hotkey.h"
#include "input/mouse.h"
#include "map/point.h"
#include "online/client/battle_info.h"

/**
 * @file
 * What the battle and the preparation of the defence have in common: the city with legions over it, and a side panel
 * with the list of them instead of the one with the buildings. The drawing parts belong in a layout function, see ui.h.
 */

#define WAR_PANEL_WIDTH 162
/** What is written over the map at the top of a battle */
#define WAR_STATUS_HEIGHT 122
#define WAR_PANEL_CONTENT_Y 178
#define WAR_TOP_BAR_HEIGHT 24
#define WAR_MAX_LEGIONS 40

typedef enum {
    WAR_LAYOUT_COLUMN,
    WAR_LAYOUT_DOUBLE_LINE,
    WAR_LAYOUT_SINGLE_LINE,
    WAR_LAYOUT_MOP_UP
} war_layout;

/** Shows the side panel even if the player hides it in the city */
void war_view_open(void);
void war_view_close(void);

/** The map, before the layout function */
void war_view_draw_city(void);

/** The bar at the top with a button for the menu, and the side panel with the small map */
void war_view_layout_frame(const uint8_t *title, const uint8_t *panel_title);
int war_view_panel_x(void);

/** @return 1 if the legion was clicked */
int war_view_layout_legion_row(const online_battle_legion *legion, int x, int y, int width, int is_selected);
#define WAR_LEGION_ROW_HEIGHT 38

/** The standard of a legion over its soldiers */
void war_view_draw_banner(const online_battle_legion *legion, int is_enemy, int is_selected);
/** The tiles at `radius` or less from the center */
void war_view_draw_area(int x, int y, int radius, color_t color);
/** Some mark at a tile, with a short text */
void war_view_draw_flag(int x, int y, const uint8_t *text, color_t color);
/** For where legions stand: their banners would cover a flag */
void war_view_draw_label_below(int x, int y, const uint8_t *text, color_t color);
/** Where the last order was given, for a moment: the answer of the soldiers takes a bit */
void war_view_mark_order(int x, int y);
void war_view_draw_order_mark(void);

/** Buttons with the formations that the legion can take. @return the FORMATION_* that was clicked, or -1 */
int war_view_layout_formations(const online_battle_legion *legion, int current, int x, int y, int width,
    const uint8_t *why_not);

/** Moves the camera. @return 1 if the tile was clicked */
int war_view_handle_map_input(const mouse *m, const hotkeys *h, map_tile *tile, int *is_right_clicked);

#endif // WINDOW_ONLINE_WAR_VIEW_H
