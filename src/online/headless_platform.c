/* Platform layer of the city worker: no window, no sound, no input, no SDL. */
#include "core/log.h"
#include "game/system.h"
#include "graphics/renderer.h"
#include "graphics/window.h"
#include "online/headless_platform.h"
#include "platform/log.h"
#include "platform/platform.h"
#include "sound/device.h"

#include <stdio.h>
#include <stdlib.h>

static void default_log(const char *message, int is_error)
{
    fprintf(stderr, "%s %s\n", is_error ? "ERROR" : "INFO", message);
}

static void (*log_output)(const char *message, int is_error) = default_log;

void platform_log_set_output_function(void (*callback)(const char *message, int is_error))
{
    log_output = callback ? callback : default_log;
}

void platform_log_message(const char *message, int is_error)
{
    log_output(message, is_error);
}

const char *platform_get_logging_path(void) { return "./"; }
const char *platform_get_pref_path(void) { return "./"; }
const char *platform_get_base_path(void) { return "./"; }
int platform_sdl_version_at_least(int major, int minor, int patch) { return 0; }

void exit_with_status(int status)
{
    exit(status);
}

const char *system_version(void) { return "headless"; }
const char *system_architecture(void) { return ""; }
const char *system_OS(void) { return ""; }
uint64_t system_get_ticks(void) { return 0; }
void system_resize(int width, int height) {}
void system_get_max_resolution(int *width, int *height) { *width = 1024; *height = 768; }
void system_center(void) {}
int system_is_fullscreen_only(void) { return 0; }
void system_set_fullscreen(int fullscreen) {}
void system_change_window_title(const char *title) {}
int system_scale_display(int scale_percentage) { return 100; }

int system_can_scale_display(int *min_scale, int *max_scale)
{
    if (min_scale) {
        *min_scale = 100;
    }
    if (max_scale) {
        *max_scale = 100;
    }
    return 0;
}

void system_init_cursors(int scale_percentage) {}
void system_set_cursor(int cursor_id) {}
void system_show_cursor(void) {}
void system_hide_cursor(void) {}
void system_update_window_grab(void) {}

void system_show_error_message_box(const char *title, const char *message)
{
    log_error(title, message, 0);
}

key_type system_keyboard_key_for_symbol(const char *name) { return KEY_TYPE_NONE; }
const char *system_keyboard_key_name(key_type key) { return ""; }
const char *system_keyboard_key_modifier_name(key_modifier_type modifier) { return ""; }
void system_keyboard_set_input_rect(int x, int y, int width, int height) {}
void system_keyboard_show(void) {}
void system_keyboard_hide(void) {}
void system_start_text_input(void) {}
void system_stop_text_input(void) {}
void system_mouse_set_relative_mode(int enabled) {}
void system_mouse_get_relative_state(int *x, int *y) { *x = 0; *y = 0; }
void system_move_mouse_cursor(int delta_x, int delta_y) {}
void system_set_mouse_position(int *x, int *y) {}
void system_setup_crash_handler(void) {}
int system_supports_select_folder_dialog(void) { return 0; }
const char *system_show_select_folder_dialog(const char *title, const char *default_path) { return 0; }

void system_exit(void)
{
    exit_with_status(0);
}

void sound_device_open(void) {}
void sound_device_close(void) {}
void sound_device_init_channels(void) {}
int sound_device_is_file_playing_on_channel(const char *filename, sound_type type) { return 0; }
void sound_device_set_music_volume(int volume_pct) {}
void sound_device_set_volume_for_type(sound_type type, int volume_pct) {}
int sound_device_play_music(const char *filename, int volume_pct, int loop) { return 0; }
int sound_device_play_track(const char *filename, int volume_pct, void (*on_finish)(void)) { return 0; }

int sound_device_play_file_on_channel_panned(const char *filename, sound_type type,
    int volume_pct, int left_pct, int right_pct, int loop)
{
    return 0;
}

int sound_device_play_file_on_channel(const char *filename, sound_type type, int volume_pct) { return 0; }
int sound_device_pause_music(void) { return 0; }
int sound_device_resume_music(void) { return 0; }
void sound_device_stop_music(void) {}
void sound_device_stop_type(sound_type type) {}
void sound_device_on_audio_finished(void (*callback)(sound_type)) {}
void sound_device_fadeout_music(int milisseconds) {}
void sound_device_use_custom_music_player(int bitdepth, int num_channels, int rate, const void *audio_data, int len) {}
void sound_device_write_custom_music_data(const void *audio_data, int len) {}
void sound_device_use_default_music_player(void) {}

/* A renderer that draws nothing. The simulation shares code with the interface, which expects one. */
static void null_clear_screen(void) {}
static void null_set_viewport(int x, int y, int width, int height) {}
static void null_reset_viewport(void) {}
static void null_set_clip_rectangle(int x, int y, int width, int height) {}
static void null_reset_clip_rectangle(void) {}
static void null_draw_line(int x_start, int x_end, int y_start, int y_end, color_t color) {}
static void null_draw_rect(int x_start, int x_end, int y_start, int y_end, color_t color) {}
static void null_fill_rect(int x_start, int x_end, int y_start, int y_end, color_t color) {}
static void null_draw_image(const image *img, int x, int y, color_t color, float scale) {}
static void null_draw_image_advanced(const image *img, float x, float y, color_t color, float scale_x, float scale_y, double angle, int disable_coord_scaling) {}
static void null_draw_silhouette(const image *img, int x, int y, color_t color, float scale) {}
static void null_create_custom_image(custom_image_type type, int width, int height, int is_yuv) {}
static int null_has_custom_image(custom_image_type type) { return 0; }
static color_t *null_get_custom_image_buffer(custom_image_type type, int *actual_texture_width) { return 0; }
static void null_release_custom_image_buffer(custom_image_type type) {}
static void null_update_custom_image(custom_image_type type) {}
static void null_update_custom_image_from(custom_image_type type, const color_t *buffer, int x_offset, int y_offset, int width, int height) {}
static void null_update_custom_image_yuv(custom_image_type type, const uint8_t *y_data, int y_width, const uint8_t *cb_data, int cb_width, const uint8_t *cr_data, int cr_width) {}
static void null_draw_custom_image(custom_image_type type, int x, int y, float scale, int disable_filtering) {}
static int null_supports_yuv_image_format(void) { return 0; }
static int null_start_tooltip_creation(int width, int height) { return 0; }
static void null_finish_tooltip_creation(void) {}
static int null_has_tooltip(void) { return 0; }
static void null_set_tooltip_position(int x, int y) {}
static void null_set_tooltip_opacity(int opacity) {}
static int null_save_image_from_screen(int image_id, int x, int y, int width, int height) { return 0; }
static void null_draw_image_to_screen(int image_id, int x, int y) {}
static int null_save_screen_buffer(color_t *pixels, int x, int y, int width, int height, int row_width) { return 0; }
static void null_get_max_image_size(int *width, int *height) { *width = 4096; *height = 4096; }
static const image_atlas_data *null_prepare_image_atlas(atlas_type type, int num_images, int last_width, int last_height) { return 0; }
static int null_create_image_atlas(const image_atlas_data *data, int delete_buffers) { return 0; }
static const image_atlas_data *null_get_image_atlas(atlas_type type) { return 0; }
static int null_has_image_atlas(atlas_type type) { return 0; }
static void null_free_image_atlas(atlas_type type) {}
static void null_load_unpacked_image(const image *img, const color_t *pixels) {}
static void null_free_unpacked_image(const image *img) {}
static int null_should_pack_image(int width, int height) { return 0; }
static void null_update_scale(int city_scale) {}

void headless_set_renderer(void)
{
    static const graphics_renderer_interface renderer = {
        null_clear_screen,
        null_set_viewport,
        null_reset_viewport,
        null_set_clip_rectangle,
        null_reset_clip_rectangle,
        null_draw_line,
        null_draw_rect,
        null_fill_rect,
        null_draw_image,
        null_draw_image_advanced,
        null_draw_silhouette,
        null_create_custom_image,
        null_has_custom_image,
        null_get_custom_image_buffer,
        null_release_custom_image_buffer,
        null_update_custom_image,
        null_update_custom_image_from,
        null_update_custom_image_yuv,
        null_draw_custom_image,
        null_supports_yuv_image_format,
        null_start_tooltip_creation,
        null_finish_tooltip_creation,
        null_has_tooltip,
        null_set_tooltip_position,
        null_set_tooltip_opacity,
        null_save_image_from_screen,
        null_draw_image_to_screen,
        null_save_screen_buffer,
        null_get_max_image_size,
        null_prepare_image_atlas,
        null_create_image_atlas,
        null_get_image_atlas,
        null_has_image_atlas,
        null_free_image_atlas,
        null_load_unpacked_image,
        null_free_unpacked_image,
        null_should_pack_image,
        null_update_scale,
    };
    graphics_renderer_set_interface(&renderer);
}

static void draw_nothing(void) {}
static void ignore_input(const mouse *m, const hotkeys *h) {}

void headless_show_window(void)
{
    // any window but the city, so nothing tries to open a dialog on top of it
    static const window_type window = { WINDOW_LOGO, draw_nothing, draw_nothing, ignore_input, 0 };
    window_show(&window);
}
