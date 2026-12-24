#ifndef WINDOW_ONLINE_WAR_VIEW_H
#define WINDOW_ONLINE_WAR_VIEW_H

#include "graphics/color.h"
#include "graphics/font.h"
#include "input/hotkey.h"
#include "input/mouse.h"
#include "map/point.h"
#include "online/client/battle_info.h"
#include "online/client/battle_orders.h"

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

/** What is seen in the row of a legion, and what was clicked in it. Bits */
enum {
    WAR_ROW_SELECTED = 1,
    WAR_ROW_HAS_BOX = 2,      /**< A small box adds the legion to the chosen ones, or takes it out */
    WAR_ROW_CLICKED = 1,
    WAR_ROW_BOX_CLICKED = 2
};

/** A part of the window, in pixels */
typedef struct {
    int x;
    int y;
    int width;
    int height;
} war_box;

/** Shows the side panel even if the player hides it in the city */
void war_view_open(void);
void war_view_close(void);

/** The map, before the layout function */
void war_view_draw_city(void);

/** The bar at the top with a button for the menu, and the side panel with the small map */
void war_view_layout_frame(const uint8_t *title, const uint8_t *panel_title);
int war_view_panel_x(void);

/** Where the last button of the panel begins. Everything else ends above it */
int war_view_panel_bottom(void);
#define WAR_BUTTON_HEIGHT 25

/** What the panel says below the list, in one of the normal fonts */
typedef struct {
    const uint8_t *text;
    font_t font;
    color_t color;
} war_paragraph;
/** With the room that they need below them */
int war_view_paragraphs_height(const war_paragraph *paragraphs, int count, int width);
void war_view_layout_paragraphs(const war_paragraph *paragraphs, int count, int x, int y, int width);

/** @param flags WAR_ROW_SELECTED, WAR_ROW_HAS_BOX @return WAR_ROW_CLICKED, WAR_ROW_BOX_CLICKED */
int war_view_layout_legion_row(const online_battle_legion *legion, int x, int y, int width, int flags);
#define WAR_LEGION_ROW_HEIGHT 38

/** The standard of a legion over its soldiers */
void war_view_draw_banner(const online_battle_legion *legion, int is_enemy, int is_selected);
/** An arrow at the feet of the legion, to where it looks: from there it defends itself, and not from the other sides */
void war_view_draw_facing(const online_battle_legion *legion, int is_enemy, int is_selected);
/** The tiles at `radius` or less from the center */
void war_view_draw_area(int x, int y, int radius, color_t color);
/** Some mark at a tile, with a short text */
void war_view_draw_flag(int x, int y, const uint8_t *text, color_t color);
/** For where legions stand: their banners would cover a flag */
void war_view_draw_label_below(int x, int y, const uint8_t *text, color_t color);
/** Where a legion goes, for as long as it goes: whose place it is, and how many are there */
void war_view_draw_order(const online_battle_legion *legion, const online_battle_order *order);
/** The tile that was clicked, for a moment */
void war_view_mark_order(int x, int y);
/** The same, with a cross: nobody goes there */
void war_view_mark_refusal(int x, int y);
void war_view_draw_order_mark(void);

/** In numbers what the soldiers of all these legions do, and where they look. Over the lower border of the map */
void war_view_layout_chosen(const online_battle_legion *legions, int count);

/**
 * One button for each formation, always in the same place. What each one gives to these soldiers is in its tooltip, or why
 * they can not take it
 * @param legions Of one side. Those of legions[].layout are shown as chosen
 * @param why_not No order is taken now. Otherwise 0
 * @return the FORMATION_* that was clicked, or -1
 */
int war_view_layout_formations(const online_battle_legion *legions, int count, int x, int y, int width,
    const uint8_t *why_not);
#define WAR_FORMATIONS_HEIGHT 92

/**
 * The map as one stop of the Tab key. The arrows move a mark over the tiles, and Home and End take it to two places that
 * matter
 * @param help What the keys do, seen while it has the focus
 * @return 1 if Enter was pressed at the tile
 */
int war_view_layout_field(const map_point *home, const map_point *end, const uint8_t *help, map_tile *tile);
/** The mark starts from there the next time */
void war_view_place_cursor(int x, int y);

/**
 * Moves the camera
 * @param box If it is not 0 the player can drag a box over the map. It has a width when that has just ended
 * @return 1 if the tile was clicked
 */
int war_view_handle_map_input(const mouse *m, const hotkeys *h, map_tile *tile, int *is_right_clicked, war_box *box);
void war_view_draw_box(void);
/** @return 1 if a soldier of the legion is in the box */
int war_view_is_in_box(const online_battle_legion *legion, const war_box *box);

#ifdef ONLINE_UI_SCRIPT
/** The callback gets every text of the panel that ends below its room, and the pixels that it lacks */
void war_view_watch_long_texts(void (*callback)(const uint8_t *text, int missing_height));
#endif

#endif // WINDOW_ONLINE_WAR_VIEW_H
