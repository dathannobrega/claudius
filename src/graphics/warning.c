#include "warning.h"

#include "city/warning.h"
#include "game/state.h"
#include "graphics/image.h"
#include "graphics/panel.h"
#include "graphics/screen.h"
#include "graphics/text.h"
#include "graphics/window.h"

#define NUM_WARNINGS 5
#define LARGEST_WIDTH 460
#define HEIGHT 20

static const int TOP_OFFSETS[NUM_WARNINGS] = { 30, 55, 80, 105, 130 };

static int determine_width(const uint8_t *text)
{
    int width = text_get_width(text, FONT_NORMAL_BLACK);
    if (width <= 100) {
        return 200;
    } else if (width <= 200) {
        return 300;
    } else if (width <= 300) {
        return 400;
    } else {
        return LARGEST_WIDTH;
    }
}

static int get_center(void)
{
    return (screen_width() - 180) / 2;
}

static int get_top(int position)
{
    return TOP_OFFSETS[position] + (game_state_is_paused() ? 70 : 0);
}

int warning_bottom_left_of(int x)
{
    if (get_center() - LARGEST_WIDTH / 2 >= x) {
        return 0;
    }
    for (int i = NUM_WARNINGS - 1; i >= 0; i--) {
        if (city_has_warning_at(i)) {
            return get_top(i) + HEIGHT;
        }
    }
    return 0;
}

void warning_draw(void)
{
    if (!window_is(WINDOW_BUILDING_INFO) && !window_is(WINDOW_CITY) && !window_is(WINDOW_EDITOR_MAP)) {
        city_warning_clear_all();
        return;
    }

    int center = get_center();
    for (int i = 0; i < NUM_WARNINGS; i++) {
        const uint8_t *text = city_warning_get(i);
        if (!text) {
            continue;
        }
        int top_offset = get_top(i);
        int box_width = determine_width(text);
        label_draw(center - box_width / 2 + 1, top_offset, box_width / BLOCK_SIZE + 1, 1);
        if (box_width < LARGEST_WIDTH) {
            // ornaments at the side
            image_draw(image_group(GROUP_CONTEXT_ICONS) + 15, center - box_width / 2 + 2, top_offset + 2,
                COLOR_MASK_NONE, SCALE_NONE);
            image_draw(image_group(GROUP_CONTEXT_ICONS) + 15, center + box_width / 2 - 30, top_offset + 2,
                COLOR_MASK_NONE, SCALE_NONE);
        }
        text_draw_centered(text, center - box_width / 2 + 1, top_offset + 4, box_width, FONT_NORMAL_WHITE, 0);
    }
    city_warning_clear_outdated();
}
