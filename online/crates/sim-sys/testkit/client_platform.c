/*
 * Starts the engine as the desktop game does: compiled without CLAUDIUS_HEADLESS, with the original graphics loaded, the
 * window of the city open and the settings of a player who likes to change everything. Only the screen is missing.
 * Tests compare it with the headless engine of the server.
 */
#include "testkit.h"

#include "building/building.h"
#include "core/config.h"
#include "game/game.h"
#include "game/settings.h"
#include "game/state.h"
#include "graphics/renderer.h"
#include "graphics/screen.h"
#include "graphics/window.h"
#include "online/headless_platform.h"
#include "platform/file_manager.h"
#include "platform/prefs.h"
#include "window/advisors.h"
#include "window/building_info.h"
#include "window/city.h"
#include "window/donate_to_city.h"
#include "window/empire.h"
#include "window/gift_to_emperor.h"
#include "window/hold_festival.h"
#include "window/message_list.h"
#include "window/overlay_menu.h"
#include "window/race_bet.h"
#include "window/set_salary.h"

#include <stdlib.h>
#include <string.h>

#define MAX_TEXTURE_SIZE 4096
#define MAX_PACKED_IMAGE_SIZE 64000

static struct {
    image_atlas_data atlas[ATLAS_MAX];
    int has_atlas[ATLAS_MAX];
} data;

static void free_image_atlas(atlas_type type)
{
    image_atlas_data *atlas = &data.atlas[type];
    for (int i = 0; atlas->buffers && i < atlas->num_images; i++) {
        free(atlas->buffers[i]);
    }
    free(atlas->buffers);
    free(atlas->image_widths);
    free(atlas->image_heights);
    memset(atlas, 0, sizeof(image_atlas_data));
    atlas->type = type;
    data.has_atlas[type] = 0;
}

static const image_atlas_data *prepare_image_atlas(atlas_type type, int num_images, int last_width, int last_height)
{
    free_image_atlas(type);
    image_atlas_data *atlas = &data.atlas[type];
    atlas->num_images = num_images;
    atlas->buffers = calloc(num_images, sizeof(color_t *));
    atlas->image_widths = calloc(num_images, sizeof(int));
    atlas->image_heights = calloc(num_images, sizeof(int));
    for (int i = 0; i < num_images; i++) {
        atlas->image_widths[i] = i == num_images - 1 ? last_width : MAX_TEXTURE_SIZE;
        atlas->image_heights[i] = i == num_images - 1 ? last_height : MAX_TEXTURE_SIZE;
        atlas->buffers[i] = calloc((size_t) atlas->image_widths[i] * atlas->image_heights[i], sizeof(color_t));
        if (!atlas->buffers[i]) {
            return 0;
        }
    }
    return atlas;
}

static int create_image_atlas(const image_atlas_data *atlas, int delete_buffers)
{
    if (!atlas) {
        return 0;
    }
    for (int i = 0; delete_buffers && i < atlas->num_images; i++) {
        free(atlas->buffers[i]);
        atlas->buffers[i] = 0;
    }
    data.has_atlas[atlas->type] = 1;
    return 1;
}

static int has_image_atlas(atlas_type type)
{
    return data.has_atlas[type];
}

static const image_atlas_data *get_image_atlas(atlas_type type)
{
    return data.has_atlas[type] ? &data.atlas[type] : 0;
}

static void get_max_image_size(int *width, int *height)
{
    *width = MAX_TEXTURE_SIZE;
    *height = MAX_TEXTURE_SIZE;
}

static int should_pack_image(int width, int height)
{
    return width * height < MAX_PACKED_IMAGE_SIZE;
}

/** An online city must ignore all of these */
static void change_all_settings(void)
{
    for (int i = 0; i < CONFIG_MAX_ENTRIES; i++) {
        int value = config_get_default_value(i);
        if (value == 0 || value == 1) {
            config_set(i, !value);
        }
    }
    setting_increase_difficulty();
    setting_increase_difficulty();
    setting_toggle_gods_enabled();
    setting_toggle_monthly_autosave();
}

int testkit_init_client(const char *data_dir)
{
    static graphics_renderer_interface renderer;
    if (!platform_file_manager_set_base_path(data_dir)) {
        return 0;
    }
    headless_set_renderer();
    renderer = *graphics_renderer();
    renderer.get_max_image_size = get_max_image_size;
    renderer.prepare_image_atlas = prepare_image_atlas;
    renderer.create_image_atlas = create_image_atlas;
    renderer.get_image_atlas = get_image_atlas;
    renderer.has_image_atlas = has_image_atlas;
    renderer.free_image_atlas = free_image_atlas;
    renderer.should_pack_image = should_pack_image;
    graphics_renderer_set_interface(&renderer);
    screen_set_resolution(1280, 800);
    if (!game_pre_init()) {
        return 0;
    }
    change_all_settings();
    if (!game_init()) {
        return 0;
    }
    window_city_show();
    return 1;
}

static int next_building_offset(unsigned int step)
{
    int count = building_count();
    for (int i = 0; i < count; i++) {
        building *b = building_get((step * 7 + i) % count);
        if (b->state == BUILDING_STATE_IN_USE) {
            return b->grid_offset;
        }
    }
    return 0;
}

static void show_window(unsigned int step, int open_windows)
{
    static void (*const DIALOGS[])(void) = {
        window_message_list_show, window_gift_to_emperor_show, window_hold_festival_show, window_donate_to_city_show,
        window_set_salary_show, window_race_bet_show, window_overlay_menu_show, window_empire_show,
    };
    window_city_show();
    window_draw(1);
    unsigned int index = open_windows ? step / 4 : step;
    switch (open_windows ? step % 4 : 0) {
        case 0:
            game_state_set_overlay(OVERLAY_FIRE + index % (OVERLAY_HOUSING - OVERLAY_FIRE + 1));
            window_invalidate();
            break;
        case 1:
            window_advisors_show_advisor(ADVISOR_LABOR + index % (ADVISOR_MAX - ADVISOR_LABOR));
            break;
        case 2:
            window_building_info_show(next_building_offset(step));
            break;
        default:
            DIALOGS[index % (sizeof(DIALOGS) / sizeof(DIALOGS[0]))]();
            break;
    }
}

void testkit_draw(unsigned int step, int open_windows)
{
    show_window(step, open_windows);
    window_draw(1);
    window_draw(0);
}
