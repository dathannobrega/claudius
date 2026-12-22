/*
 * A player made of random numbers: the desktop game with the original graphics and all of its windows, but the mouse, the
 * keyboard and the clock belong to this program and nothing reaches a screen. It first builds a town with the mouse and
 * then clicks everywhere. Built and started by online/scripts/ui-test.sh, in two ways:
 *
 * - With the sources of Augustus and with ours. The same input must give the same single player city, so this file may only
 *   use what both have, except where OURS is defined.
 * - Online. The commands that the interface sends wait until the action of the player ends, and until then the hash of the
 *   simulation may not change.
 *
 * ui_player <directory of the game> <map> <seed> <actions> <output> <town> [online]
 *   town   lines with `tick type x1 y1 x2 y2`, may be empty
 */

// needs the list of the pieces of a saved game, that is private
#include "game/file_io.c"

#include "building/barracks.h"
#include "building/building.h"
#include "building/construction.h"
#include "building/monument.h"
#include "building/warehouse.h"
#include "city/data_private.h"
#include "city/finance.h"
#include "city/population.h"
#include "city/view.h"
#include "core/hotkey_config.h"
#include "core/log.h"
#include "core/time.h"
#include "empire/city.h"
#include "game/game.h"
#include "game/settings.h"
#include "game/system.h"
#include "game/time.h"
#include "graphics/renderer.h"
#include "graphics/screen.h"
#include "graphics/window.h"
#include "input/hotkey.h"
#include "input/mouse.h"
#include "map/grid.h"
#include "platform/file_manager.h"
#include "window/advisors.h"
#include "window/city.h"

#include <time.h>

#define system_get_ticks headless_system_get_ticks
#define system_exit headless_system_exit
#define system_mouse_get_relative_state headless_system_mouse_get_relative_state
#include "online/headless_platform.c"
#undef system_get_ticks
#undef system_exit
#undef system_mouse_get_relative_state

#define SCREEN_WIDTH 1280
#define SCREEN_HEIGHT 800
#define MAP_RIGHT 1080
#define MILLIS_PER_FRAME 20
#define MAX_TEXTURE_SIZE 4096
#define MAX_PACKED_IMAGE_SIZE 64000
#define MAX_COMMAND_TYPES 0x10000

int game_file_start_scenario_by_name(const uint8_t *scenario_name);
int game_file_load_saved_game(const char *filename);

static struct {
    FILE *out;
    time_millis clock;
    uint64_t random;
    int is_online;
    int num_checkpoints;
    int last_action;
    int windows_opened[256];
    image_atlas_data atlas[ATLAS_MAX];
    int has_atlas[ATLAS_MAX];
} data = { .clock = 1000 };

/* ---- What the platform would do ---- */

uint64_t system_get_ticks(void)
{
    return data.clock;
}

/** The standard library asks for the time to start its random numbers */
time_t time(time_t *result)
{
    if (result) {
        *result = 12345;
    }
    return 12345;
}

void system_exit(void) {}

void system_mouse_get_relative_state(int *x, int *y)
{
    if (x) {
        *x = 0;
    }
    if (y) {
        *y = 0;
    }
}

void log_info(const char *msg, const char *param_str, int param_int)
{
    printf("INFO %s %s %d\n", msg, param_str ? param_str : "", param_int);
}

void log_error(const char *msg, const char *param_str, int param_int)
{
    printf("ERROR %s %s %d\n", msg, param_str ? param_str : "", param_int);
}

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

static int should_pack_image(int width, int height)
{
    return width * height < MAX_PACKED_IMAGE_SIZE;
}

static void set_renderer(void)
{
    static graphics_renderer_interface renderer;
    headless_set_renderer();
    renderer = *graphics_renderer();
    renderer.prepare_image_atlas = prepare_image_atlas;
    renderer.create_image_atlas = create_image_atlas;
    renderer.get_image_atlas = get_image_atlas;
    renderer.has_image_atlas = has_image_atlas;
    renderer.free_image_atlas = free_image_atlas;
    renderer.should_pack_image = should_pack_image;
    graphics_renderer_set_interface(&renderer);
}

/* ---- Commands ---- */

#ifdef OURS
#include "online/command.h"
#include "online/sim.h"

#define MAX_QUEUE 4096
#define MAX_REPORT 65536

static struct {
    sim_input queue[MAX_QUEUE];
    int queued;
    int accepted[MAX_COMMAND_TYPES];
    int refused[MAX_COMMAND_TYPES];
    char report[MAX_REPORT];
    char report_before[MAX_REPORT];
} commands;

int real_command_send(uint16_t type, int argc, const int32_t *args);

/** The script compiles command.c with another name for its function, so this one can count */
int command_send(uint16_t type, int argc, const int32_t *args)
{
    int result = real_command_send(type, argc, args);
    if (!data.is_online) {
        (result == SIM_OK ? commands.accepted : commands.refused)[type]++;
    }
    return result;
}

static void enqueue(const sim_input *input)
{
    if (commands.queued < MAX_QUEUE) {
        commands.queue[commands.queued++] = *input;
    }
}

static int start_online_city(const char *path)
{
    command_set_online_sender(enqueue);
    return sim_new_city(path, "starting_treasury=1000000\nnpc_trade=1\n", 7) == SIM_OK;
}

/** What the server does: the commands, and then the time */
static void run_online(int ticks)
{
    for (int i = 0; i < commands.queued; i++) {
        const sim_input *input = &commands.queue[i];
        (sim_apply(input) == SIM_OK ? commands.accepted : commands.refused)[input->type]++;
    }
    commands.queued = 0;
    while (ticks-- > 0) {
        sim_step();
        sim_event event;
        while (sim_poll_event(&event)) {}
    }
}

static void remember_simulation(void)
{
    sim_hash_report(commands.report_before, MAX_REPORT);
}

static int has_simulation_changed(void)
{
    sim_hash_report(commands.report, MAX_REPORT);
    if (strcmp(commands.report, commands.report_before) == 0) {
        return 0;
    }
    const char *before = commands.report_before;
    const char *after = commands.report;
    while (*before && *after) {
        int length_before = (int) strcspn(before, "\n");
        int length_after = (int) strcspn(after, "\n");
        if (length_before != length_after || memcmp(before, after, length_before)) {
            fprintf(data.out, "    %.*s -> %.*s\n", length_before, before, length_after, after);
        }
        before += length_before + (before[length_before] != 0);
        after += length_after + (after[length_after] != 0);
    }
    return 1;
}

/** Goes to the log, as the other sources know nothing about commands */
static void print_commands(void)
{
    printf("COMMANDS accepted/refused:");
    for (int type = 0; type < MAX_COMMAND_TYPES; type++) {
        if (commands.accepted[type] || commands.refused[type]) {
            printf(" %#x:%d/%d", type, commands.accepted[type], commands.refused[type]);
        }
    }
    printf("\n");
}
#else
static int start_online_city(const char *path)
{
    return 0;
}

static void run_online(int ticks) {}
static void remember_simulation(void) {}
static void print_commands(void) {}

static int has_simulation_changed(void)
{
    return 0;
}
#endif

/* ---- Hands of the player ---- */

static uint32_t random_number(void)
{
    uint64_t z = (data.random += 0x9e3779b97f4a7c15ull);
    z = (z ^ (z >> 30)) * 0xbf58476d1ce4e5b9ull;
    z = (z ^ (z >> 27)) * 0x94d049bb133111ebull;
    return (uint32_t) (z ^ (z >> 31));
}

/** From min to max, both included */
static int range(int min, int max)
{
    return min + (int) (random_number() % (uint32_t) (max - min + 1));
}

static void run_without_drawing(void)
{
    data.clock += MILLIS_PER_FRAME;
    time_set_millis(data.clock);
    game_run();
}

static void frame(void)
{
    static int last_window;
    int window = window_get_id();
    if (window != last_window) {
        data.windows_opened[window]++;
        last_window = window;
    }
    run_without_drawing();
    game_draw();
}

static void frames(int amount)
{
    for (int i = 0; i < amount; i++) {
        frame();
    }
}

static void move_mouse(int x, int y)
{
    mouse_set_position(x, y);
    frame();
}

static void left_button(int is_down)
{
    mouse_set_left_down(is_down);
    frames(2);
}

static void click(int x, int y)
{
    move_mouse(x, y);
    left_button(1);
    left_button(0);
}

static void click_anywhere(void)
{
    int x = range(0, SCREEN_WIDTH - 1);
    click(x, range(0, SCREEN_HEIGHT - 1));
}

static void right_click(int x, int y)
{
    move_mouse(x, y);
    mouse_set_right_down(1);
    frames(2);
    mouse_set_right_down(0);
    frames(2);
}

static void drag(int x_start, int y_start, int x_end, int y_end)
{
    move_mouse(x_start, y_start);
    left_button(1);
    move_mouse((x_start + x_end) / 2, (y_start + y_end) / 2);
    frame();
    move_mouse(x_end, y_end);
    frames(2);
    left_button(0);
}

static void press_key(key_type key, key_modifier_type modifiers)
{
    hotkey_key_pressed(key, modifiers, 0);
    frames(2);
    hotkey_key_released(key, modifiers);
    frame();
}

static void show_city(void)
{
    window_city_show();
    frame();
}

static void look_at(int grid_offset)
{
    city_view_go_to_grid_offset(grid_offset);
    window_invalidate();
    frames(2);
}

static int find_on_screen(int grid_offset, int *x, int *y)
{
    int x_view, y_view, width, height;
    city_view_get_viewport(&x_view, &y_view, &width, &height);
    for (*y = y_view + 40; *y < y_view + height - 10; *y += 8) {
        for (*x = x_view + 10; *x < x_view + width - 10; *x += 14) {
            view_tile tile;
            if (city_view_pixels_to_view_tile(*x, *y, &tile) && city_view_tile_to_grid_offset(&tile) == grid_offset) {
                return 1;
            }
        }
    }
    return 0;
}

static int is_playing(void)
{
    int window = window_get_id();
    return (window >= WINDOW_CITY && window < WINDOW_EDITOR_MAP) || window == WINDOW_POPUP_DIALOG ||
        window == WINDOW_PLAIN_MESSAGE_DIALOG || window == WINDOW_FILE_DIALOG || window == WINDOW_CONFIG ||
        window == WINDOW_HOTKEY_CONFIG || window == WINDOW_HOTKEY_EDITOR || window == WINDOW_CUSTOM_MESSAGE ||
        window == WINDOW_TEXT_INPUT;
}

/* ---- Comparison of the saved game ---- */

static uint64_t hash_bytes(uint64_t hash, const uint8_t *bytes, size_t size)
{
    for (size_t i = 0; i < size; i++) {
        hash = (hash ^ bytes[i]) * 1099511628211ull;
    }
    return hash;
}

/** Only the routes that belong to a figure. We also give back the last ones when they are free, Augustus does not */
static uint64_t hash_routes(uint64_t hash, const buffer *figures, const buffer *paths)
{
    size_t position = sizeof(uint32_t);
    for (uint32_t i = 0; i < figures->size / sizeof(uint32_t); i++) {
        uint32_t figure_id, length;
        memcpy(&figure_id, &figures->data[i * sizeof(uint32_t)], sizeof(uint32_t));
        memcpy(&length, &paths->data[position], sizeof(uint32_t));
        position += sizeof(uint32_t);
        if (figure_id) {
            hash = hash_bytes(hash, (const uint8_t *) &i, sizeof(uint32_t));
            hash = hash_bytes(hash, (const uint8_t *) &figure_id, sizeof(uint32_t));
            hash = hash_bytes(hash, &paths->data[position], length);
        }
        position += length;
    }
    return hash;
}

static void print_saved_game(const char *reason)
{
    const savegame_state *state = &savegame_data.state;
    resource_set_mapping(RESOURCE_CURRENT_VERSION);
    init_savegame_data(SAVE_GAME_CURRENT_VERSION);
#ifdef OURS
    savegame_save_to_state(&savegame_data.state, 1);
#else
    savegame_save_to_state(&savegame_data.state);
#endif
    fprintf(data.out, "city %d, %s:", data.num_checkpoints++, reason);
    for (int i = 0; i < savegame_data.num_pieces; i++) {
        const buffer *piece = &savegame_data.pieces[i].buf;
        if (piece == state->scenario_formulas || piece == state->scenario_texts || piece == state->route_paths) {
            // Augustus counts one more formula and text than there are. The paths are compared with their figures
            continue;
        }
        uint64_t hash = 14695981039346656037ull;
        hash = piece == state->route_figures ? hash_routes(hash, piece, state->route_paths) :
            hash_bytes(hash, piece->data, piece->size);
        fprintf(data.out, " %d:%08x", i, (unsigned int) (hash ^ (hash >> 32)));
    }
    fprintf(data.out, "\n");
    clear_savegame_pieces();
}

static void checkpoint(const char *reason)
{
    show_city();
    if (!data.is_online) {
        print_saved_game(reason);
    }
}

/* ---- The game ---- */

static int ticks_played(void)
{
    static int start = -1;
    int now = (game_time_total_months() * 16 + game_time_day()) * 50 + game_time_tick();
    if (start < 0) {
        start = now;
    }
    return now - start;
}

static void wait_until(int tick)
{
    for (int i = 0; ticks_played() < tick; i++) {
        if (data.is_online) {
            run_online(1);
        }
        if (i % 20 == 0) {
            frame();
        } else {
            run_without_drawing();
        }
        if (window_get_id() != WINDOW_CITY) {
            window_city_show();
        }
    }
}

static void put_away_tool(void)
{
    building_construction_cancel();
    building_construction_set_type(BUILDING_NONE, 0);
}

static int build_town(const char *filename)
{
    FILE *file = fopen(filename, "r");
    if (!file) {
        return 0;
    }
    int tick, type, x_start, y_start, x_end, y_end;
    int built = 0;
    int out_of_view = 0;
    while (fscanf(file, "%d %d %d %d %d %d", &tick, &type, &x_start, &y_start, &x_end, &y_end) == 6) {
        wait_until(tick);
        show_city();
        look_at(map_grid_offset((x_start + x_end) / 2, (y_start + y_end) / 2));
        int x1, y1, x2, y2;
        if (!find_on_screen(map_grid_offset(x_start, y_start), &x1, &y1) ||
            !find_on_screen(map_grid_offset(x_end, y_end), &x2, &y2)) {
            out_of_view++;
            continue;
        }
        building_construction_set_type(type, 0);
        frame();
        drag(x1, y1, x2, y2);
        if (window_get_id() != WINDOW_CITY) {
            press_key(KEY_TYPE_ENTER, KEY_MOD_NONE);
        }
        frames(2);
        put_away_tool();
        run_online(1);
        if (++built % 10 == 0) {
            checkpoint("town");
        }
    }
    fclose(file);
    fprintf(data.out, "town: %d constructions, %d out of view, population %d\n", built, out_of_view, city_population());
    return 1;
}

/** Otherwise most of the buttons would have nothing to do. Not part of the test, and the same for everybody */
static void make_prosperous(void)
{
    building_monument_finish_monuments();
    resource_type resource = RESOURCE_MIN;
    for (building *b = building_first_of_type(BUILDING_WAREHOUSE); b; b = b->next_of_type) {
        for (int space = 0; space < 8; space++) {
            building_warehouse_try_add_resource(b, resource, 4, 0);
            resource = resource + 1 < RESOURCE_MAX ? resource + 1 : RESOURCE_MIN;
        }
    }
    for (int id = 1; id < building_count(); id++) {
        building *b = building_get(id);
        if (b->state == BUILDING_STATE_IN_USE && !b->house_size) {
            b->num_workers = building_get_laborers(b->type);
        }
    }
    for (building *b = building_first_of_type(BUILDING_BARRACKS); b; b = b->next_of_type) {
        for (int i = 0; i < 16; i++) {
            building_barracks_create_soldier(b, b->x, b->y);
        }
    }
    city_data.emperor.personal_savings = 5000;
    city_data.distant_battle.months_until_battle = 24;
    for (int id = 1; id < empire_city_get_array_size(); id += 2) {
        const empire_city *city = empire_city_get(id);
        if (city->in_use && city->type == EMPIRE_CITY_TRADE && !city->is_open) {
            empire_city_open_trade(id, 0);
        }
    }
    if (city_finance_treasury() < 50000) {
        city_finance_treasury_add(100000);
    }
}

static void build_something(void)
{
    building_construction_set_type(range(1, BUILDING_TYPE_MAX - 1), 0);
    if (range(0, 2) == 0) {
        int x = range(5, map_grid_width() - 6);
        look_at(map_grid_offset(x, range(5, map_grid_height() - 6)));
    }
    int x = range(20, MAP_RIGHT);
    int y = range(40, SCREEN_HEIGHT - 40);
    int reach = range(0, 2) * 70;
    int x_end = x + range(-reach, reach);
    frame();
    drag(x, y, x_end, y + range(-reach, reach));
    if (window_get_id() != WINDOW_CITY && range(0, 1)) {
        press_key(KEY_TYPE_ENTER, KEY_MOD_NONE);
    }
    if (range(0, 3) == 0) {
        press_key(KEY_TYPE_Z, KEY_MOD_CTRL);
    }
    put_away_tool();
}

static const building *any_building(void)
{
    building_type types[BUILDING_TYPE_MAX];
    int num_types = 0;
    for (building_type type = 1; type < BUILDING_TYPE_MAX; type++) {
        if (building_first_of_type(type)) {
            types[num_types++] = type;
        }
    }
    if (!num_types) {
        return 0;
    }
    const building *b = building_first_of_type(types[range(0, num_types - 1)]);
    for (int i = range(0, 5); i > 0 && b->next_of_type; i--) {
        b = b->next_of_type;
    }
    return b;
}

static const hotkey_mapping EXTRA_HOTKEYS[] = {
    { KEY_TYPE_F1, KEY_MOD_ALT, HOTKEY_STORAGE_ORDER },
    { KEY_TYPE_F2, KEY_MOD_ALT, HOTKEY_COPY_BUILDING_SETTINGS },
    { KEY_TYPE_F3, KEY_MOD_ALT, HOTKEY_PASTE_BUILDING_SETTINGS },
    { KEY_TYPE_X, KEY_MOD_ALT, HOTKEY_MOTHBALL_TOGGLE },
};
#define NUM_EXTRA_HOTKEYS ((int) (sizeof(EXTRA_HOTKEYS) / sizeof(EXTRA_HOTKEYS[0])))

static void use_building(void)
{
    const building *b = any_building();
    if (!b || b->state != BUILDING_STATE_IN_USE) {
        return;
    }
    look_at(b->grid_offset);
    int x, y;
    if (!find_on_screen(b->grid_offset, &x, &y)) {
        return;
    }
    if (range(0, 4) == 0) {
        move_mouse(x, y);
        const hotkey_mapping *hotkey = &EXTRA_HOTKEYS[range(0, NUM_EXTRA_HOTKEYS - 1)];
        press_key(hotkey->key, hotkey->modifiers);
    } else {
        right_click(x, y);
    }
}

static void press_some_key(void)
{
    static const key_type KEYS[] = {
        KEY_TYPE_F1, KEY_TYPE_F2, KEY_TYPE_F3, KEY_TYPE_F4, KEY_TYPE_F5, KEY_TYPE_F6, KEY_TYPE_F7, KEY_TYPE_F8,
        KEY_TYPE_0, KEY_TYPE_1, KEY_TYPE_2, KEY_TYPE_3, KEY_TYPE_4, KEY_TYPE_5, KEY_TYPE_6, KEY_TYPE_7, KEY_TYPE_8,
        KEY_TYPE_9, KEY_TYPE_SPACE, KEY_TYPE_F, KEY_TYPE_D, KEY_TYPE_T, KEY_TYPE_W, KEY_TYPE_L, KEY_TYPE_R, KEY_TYPE_P,
        KEY_TYPE_Z, KEY_TYPE_C, KEY_TYPE_V, KEY_TYPE_ENTER, KEY_TYPE_ESCAPE, KEY_TYPE_HOME, KEY_TYPE_END
    };
    key_type key = KEYS[random_number() % (sizeof(KEYS) / sizeof(KEYS[0]))];
    press_key(key, range(0, 5) ? KEY_MOD_NONE : KEY_MOD_CTRL);
}

static void click_in_window(void)
{
    for (int i = range(4, 70); i > 0 && is_playing() && window_get_id() != WINDOW_CITY; i--) {
        if (range(0, 30)) {
            int x = range(320, 960);
            click(x, range(120, 680));
        } else {
            click_anywhere();
        }
        if (range(0, 12) == 0) {
            press_key(range(0, 2) ? KEY_TYPE_ENTER : KEY_TYPE_5, KEY_MOD_NONE);
        }
    }
}

static void act(void)
{
    if (!is_playing()) {
        fprintf(data.out, "left the city: window %d\n", window_get_id());
        if (!data.is_online) {
            game_file_load_saved_game("base.svx");
        }
        show_city();
        return;
    }
    if (range(0, 3)) {
        show_city();
    }
    int is_city = window_get_id() == WINDOW_CITY;
    int action = range(0, 99);
    data.last_action = action;
    if (is_city && action < 25) {
        build_something();
    } else if (is_city && action < 60) {
        use_building();
    } else if (is_city && action < 65) {
        int x = range(20, MAP_RIGHT);
        right_click(x, range(40, SCREEN_HEIGHT - 40));
    } else if (action < 72) {
        window_advisors_show_advisor(range(ADVISOR_LABOR, ADVISOR_MAX - 1));
        frames(2);
    } else if (action < 80) {
        press_some_key();
    } else if (action < 84) {
        frames(range(20, 200));
    } else {
        click_anywhere();
    }
    click_in_window();
}

static int play(int actions)
{
    int num_changes = 0;
    for (int i = 0; i < actions; i++) {
        if (i % 100 == 0) {
            window_city_show();
            make_prosperous();
        }
        if (data.is_online) {
            remember_simulation();
        }
        int window = window_get_id();
        act();
        if (data.is_online && has_simulation_changed()) {
            fprintf(data.out, "THE INTERFACE CHANGED THE SIMULATION: action %d of kind %d, window %d to %d\n", i,
                data.last_action, window, window_get_id());
            num_changes++;
        }
        run_online(3);
        fprintf(data.out, "%d: window %d\n", i, window_get_id());
        if (i % 10 == 9) {
            checkpoint("playing");
        }
    }
    return num_changes;
}

static int start(const char *directory, const char *map)
{
    set_renderer();
    screen_set_resolution(SCREEN_WIDTH, SCREEN_HEIGHT);
    time_set_millis(data.clock);
    if (!platform_file_manager_set_base_path(directory) || !game_pre_init() || !game_init()) {
        return 0;
    }
    for (int i = 0; i < NUM_EXTRA_HOTKEYS; i++) {
        hotkey_config_add_mapping(&EXTRA_HOTKEYS[i]);
    }
    hotkey_config_save();
    mouse_set_inside_window(1);
    mouse_set_window_focus(1);
    char path[FILE_NAME_MAX];
    snprintf(path, FILE_NAME_MAX, "%s/%s.map", directory, map);
    if (data.is_online ? !start_online_city(path) : !game_file_start_scenario_by_name((const uint8_t *) map)) {
        return 0;
    }
    for (int i = 0; i < 50; i++) {
        setting_increase_game_speed();
    }
    window_city_show();
    frames(3);
    return 1;
}

int main(int argc, char **argv)
{
    if (argc < 7) {
        return 2;
    }
    data.out = fopen(argv[5], "w");
    data.random = strtoull(argv[3], 0, 10);
    data.is_online = argc > 7;
    if (!data.out || !start(argv[1], argv[2])) {
        return 2;
    }
    checkpoint("start");
    if (!build_town(argv[6])) {
        return 2;
    }
    city_finance_treasury_add(300000);
    checkpoint("town built");
    if (!data.is_online) {
        game_file_io_write_saved_game("base.svx");
    }
    int num_changes = play(atoi(argv[4]));
    fprintf(data.out, "end: population %d, treasury %d, %d buildings, windows opened:", city_population(),
        city_finance_treasury(), building_count());
    for (int i = 0; i < 256; i++) {
        if (data.windows_opened[i]) {
            fprintf(data.out, " %d:%d", i, data.windows_opened[i]);
        }
    }
    fprintf(data.out, "\n");
    fclose(data.out);
    print_commands();
    return num_changes ? 1 : 0;
}
