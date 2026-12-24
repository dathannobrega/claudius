#include "ui_script.h"

#include "building/construction.h"
#include "building/properties.h"
#include "city/finance.h"
#include "city/population.h"
#include "city/map.h"
#include "city/view.h"
#include "city/warning.h"
#include "core/calc.h"
#include "core/encoding.h"
#include "game/settings.h"
#include "game/system.h"
#include "graphics/renderer.h"
#include "graphics/screen.h"
#include "graphics/window.h"
#include "map/grid.h"
#include "map/terrain.h"
#include "online/client/battle_info.h"
#include "online/client/battle_orders.h"
#include "online/client/driver.h"
#include "online/client/empire.h"
#include "online/client/goods.h"
#include "online/client/net.h"
#include "online/client/notices.h"
#include "online/client/session.h"
#include "online/client/trade_rules.h"
#include "online/rock_clearing.h"
#include "online/sim.h"
#include "online/war.h"
#include "window/online/battle.h"
#include "window/online/ui.h"
#include "window/online/war_view.h"

#include "SDL.h"
#include "spng/spng.h"

#ifdef ONLINE_FAKE_NET
#include "fake_net.h"
#endif

#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#define MAX_LINE 400
#define DEFAULT_TIMEOUT 8000
#define FRAMES_PER_KEY 20
#define FRAMES_PER_TAB 4
#define DRAG_STEPS 12
#define MAX_MEASURED_FRAMES 1000
#define MAX_CUT_TEXTS 200

typedef enum {
    CONTINUE,    /* the next line in the same frame */
    NEXT_FRAME,
    REPEAT,      /* this line again in the next frame */
    FAILED
} result;

static struct {
    int is_started;
    FILE *file;
    char line[MAX_LINE];
    int line_number;
    int has_line;
    int step;                    /* of the line that takes several frames */
    uint64_t line_started;
    uint64_t frames;
    char screenshot[MAX_LINE];
    int from_x, from_y, to_x, to_y;
    int area_x, area_y;          /* what the positions of tiles are relative to */
    int mouse_x, mouse_y;
    uint64_t clicked_at;
    int num_failures;
    uint32_t remembered_tick;
    uint64_t frame_started;
    double frame_millis[MAX_MEASURED_FRAMES];
    int num_measured;            /* of the frames that "measure" waits for */
    int is_measuring;
} data;

static const struct {
    const char *name;
    window_id id;
} windows[] = {
    { "main_menu", WINDOW_MAIN_MENU }, { "city", WINDOW_CITY }, { "city_military", WINDOW_CITY_MILITARY },
    { "battle", WINDOW_ONLINE_BATTLE }, { "defence", WINDOW_ONLINE_DEFENCE }, { "connect", WINDOW_ONLINE_CONNECT },
    { "empire", WINDOW_ONLINE_EMPIRE }, { "found_city", WINDOW_ONLINE_FOUND_CITY }, { "army", WINDOW_ONLINE_ARMY },
    { "siege_window", WINDOW_ONLINE_SIEGE_WINDOW }, { "market", WINDOW_ONLINE_MARKET }, { "menu", WINDOW_ONLINE_MENU },
    { "siege", WINDOW_ONLINE_SIEGE }, { "report", WINDOW_ONLINE_REPORT }, { "away", WINDOW_ONLINE_AWAY },
    { "update", WINDOW_ONLINE_UPDATE },
    { "goals", WINDOW_ONLINE_GOALS }, { "diplomacy", WINDOW_ONLINE_DIPLOMACY }, { "popup", WINDOW_POPUP_DIALOG },
    { "message", WINDOW_PLAIN_MESSAGE_DIALOG },
    { "send_goods", WINDOW_ONLINE_SEND_GOODS }, { "trade_rule", WINDOW_ONLINE_TRADE_RULE }, { "panel", WINDOW_ONLINE_PANEL },
    { "top_menu", WINDOW_TOP_MENU }, { "config", WINDOW_CONFIG }, { "advisors", WINDOW_ADVISORS },
    { "building_info", WINDOW_BUILDING_INFO }, { "build_menu", WINDOW_BUILD_MENU },
    { "message", WINDOW_MESSAGE_DIALOG }, { "message_list", WINDOW_MESSAGE_LIST }, { "logo", WINDOW_LOGO },
    { "classic_empire", WINDOW_EMPIRE }, { "file_dialog", WINDOW_FILE_DIALOG }
};

static const char *window_name(void)
{
    static char number[32];
    for (int i = 0; i < (int) (sizeof(windows) / sizeof(windows[0])); i++) {
        if (window_is(windows[i].id)) {
            return windows[i].name;
        }
    }
    snprintf(number, sizeof(number), "window %d", window_get_id());
    return number;
}

static uint64_t line_age(void)
{
    return system_get_ticks() - data.line_started;
}

static result fail(const char *reason)
{
    printf("script line %d: FAILED: %s: %s (in %s)\n", data.line_number, data.line, reason, window_name());
    data.num_failures++;
    return FAILED;
}

static result wait_or_fail(int is_done, int timeout, const char *reason)
{
    if (is_done) {
        return CONTINUE;
    }
    return line_age() > (uint64_t) timeout ? fail(reason) : REPEAT;
}

/* ---- The hands of the player ---- */

static void move_mouse(int x, int y)
{
    SDL_Event event;
    memset(&event, 0, sizeof(event));
    data.mouse_x = x;
    data.mouse_y = y;
    event.type = SDL_MOUSEMOTION;
    event.motion.x = x;
    event.motion.y = y;
    SDL_PushEvent(&event);
}

static void press_mouse(int is_right, int is_down)
{
    SDL_Event event;
    memset(&event, 0, sizeof(event));
    event.type = is_down ? SDL_MOUSEBUTTONDOWN : SDL_MOUSEBUTTONUP;
    event.button.button = is_right ? SDL_BUTTON_RIGHT : SDL_BUTTON_LEFT;
    event.button.state = is_down ? SDL_PRESSED : SDL_RELEASED;
    event.button.clicks = 1;
    event.button.x = data.mouse_x;
    event.button.y = data.mouse_y;
    SDL_PushEvent(&event);
    data.clicked_at = is_down ? system_get_ticks() : data.clicked_at;
}

/** Also "Shift+Tab" */
static void press_key(const char *name, int is_down)
{
    SDL_Event event;
    memset(&event, 0, sizeof(event));
    if (strncmp(name, "Shift+", 6) == 0) {
        event.key.keysym.mod = KMOD_LSHIFT;
        name += 6;
    } else if (strncmp(name, "Ctrl+", 5) == 0) {
        event.key.keysym.mod = KMOD_LCTRL;
        name += 5;
    }
    event.type = is_down ? SDL_KEYDOWN : SDL_KEYUP;
    event.key.state = is_down ? SDL_PRESSED : SDL_RELEASED;
    event.key.keysym.scancode = SDL_GetScancodeFromName(name);
    event.key.keysym.sym = SDL_GetKeyFromScancode(event.key.keysym.scancode);
    SDL_PushEvent(&event);
}

static void push_window_event(int type)
{
    SDL_Event event;
    memset(&event, 0, sizeof(event));
    event.type = SDL_WINDOWEVENT;
    event.window.event = (Uint8) type;
    SDL_PushEvent(&event);
}

static Uint32 show_window(Uint32 interval, void *unused)
{
    push_window_event(SDL_WINDOWEVENT_SHOWN);
    return 0;
}

/** One frame for each part, as the game expects from a mouse */
static result click(int x, int y, int is_right)
{
    switch (data.step++) {
        case 0:
            move_mouse(x, y);
            return REPEAT;
        case 1:
            press_mouse(is_right, 1);
            return REPEAT;
        case 2:
            press_mouse(is_right, 0);
            return REPEAT;
        default:
            return NEXT_FRAME;
    }
}

static result drag(int is_released)
{
    int step = data.step++;
    if (step == 0) {
        move_mouse(data.from_x, data.from_y);
    } else if (step == 1) {
        press_mouse(0, 1);
    } else if (step < 2 + DRAG_STEPS) {
        int part = step - 1;
        move_mouse(data.from_x + (data.to_x - data.from_x) * part / DRAG_STEPS,
            data.from_y + (data.to_y - data.from_y) * part / DRAG_STEPS);
    } else if (step == 4 + DRAG_STEPS) {
        if (!is_released) {
            return NEXT_FRAME;
        }
        press_mouse(0, 0);
    } else if (step > 5 + DRAG_STEPS) {
        return NEXT_FRAME;
    }
    return REPEAT;
}

/* ---- The map ---- */

static int find_tile_in_window(int grid_offset, int *x, int *y)
{
    int view_x, view_y, width, height;
    city_view_get_viewport(&view_x, &view_y, &width, &height);
    int64_t sum_x = 0;
    int64_t sum_y = 0;
    int count = 0;
    for (int pixel_y = view_y; pixel_y < view_y + height; pixel_y += 3) {
        for (int pixel_x = view_x; pixel_x < view_x + width; pixel_x += 5) {
            view_tile tile;
            if (city_view_pixels_to_view_tile(pixel_x, pixel_y, &tile) &&
                city_view_tile_to_grid_offset(&tile) == grid_offset) {
                sum_x += pixel_x;
                sum_y += pixel_y;
                count++;
            }
        }
    }
    if (!count) {
        return 0;
    }
    *x = (int) (sum_x / count);
    *y = (int) (sum_y / count);
    return 1;
}

static int is_free_area(int x, int y, int width, int height)
{
    for (int dy = 0; dy < height; dy++) {
        for (int dx = 0; dx < width; dx++) {
            if (!map_grid_is_inside(x + dx, y + dy, 1) ||
                (map_terrain_get(map_grid_offset(x + dx, y + dy)) & TERRAIN_NOT_CLEAR)) {
                return 0;
            }
        }
    }
    return 1;
}

/** Free land beside the road that crosses every map */
static int find_area(int width, int height, int *area_x, int *area_y)
{
    for (int y = 0; y < map_grid_height(); y++) {
        for (int x = 0; x < map_grid_width(); x++) {
            if (!map_terrain_is(map_grid_offset(x, y), TERRAIN_ROAD)) {
                continue;
            }
            const int corners[4][2] = { { x + 1, y }, { x, y + 1 }, { x - width, y }, { x, y - height } };
            for (int i = 0; i < 4; i++) {
                if (is_free_area(corners[i][0], corners[i][1], width, height)) {
                    *area_x = corners[i][0];
                    *area_y = corners[i][1];
                    return 1;
                }
            }
        }
    }
    return 0;
}

/** Rocks that can be cleared, wherever they are */
static int find_rocks(int width, int height, int *area_x, int *area_y)
{
    for (int start = 0; start < map_grid_height() * map_grid_width(); start++) {
        int num_rocks = 0;
        for (int i = 0; i < width * height; i++) {
            int x = start % map_grid_width() + i % width;
            int y = start / map_grid_width() + i / width;
            rock_clearing_info info;
            if (map_grid_is_inside(x, y, 1)) {
                rock_clearing_get_info(map_grid_offset(x, y), &info);
                num_rocks += info.can_be_ordered;
            }
        }
        if (num_rocks == width * height) {
            *area_x = start % map_grid_width();
            *area_y = start / map_grid_width();
            return 1;
        }
    }
    return 0;
}

/* ---- What is asked ---- */

/** @param number 1 for the first one of the list */
static int find_own_legion(int number, online_battle_legion *legion)
{
    online_battle_legion legions[40];
    int count = online_battle_info_legions(online_battle_info_my_faction(), legions, 40);
    if (number < 1 || number > count) {
        return 0;
    }
    *legion = legions[number - 1];
    return 1;
}

static int find_order(int number, online_battle_order *order)
{
    online_battle_legion legion;
    return find_own_legion(number, &legion) && online_battle_orders_get(legion.formation_id, order);
}

static int has_order(const char *state, int number)
{
    online_battle_order order;
    int has_any = find_order(number, &order);
    return strcmp(state, "no") == 0 ? !has_any : has_any &&
        ((strcmp(state, "sent") == 0 && order.state == ONLINE_ORDER_SENT) ||
        (strcmp(state, "accepted") == 0 && order.state == ONLINE_ORDER_ACCEPTED) ||
        (strcmp(state, "done") == 0 && order.state == ONLINE_ORDER_DONE));
}

static int64_t stat_value(const char *name)
{
    int resource, number, other;
    char which[24];
    cn_stats stats;
    cn_get_stats(&stats);
    const online_driver_stats *driver = online_driver_get_stats();
    const online_city *own = online_empire_first_own_city();
    if (strcmp(name, "tick") == 0) {
        return sim_tick();
    } else if (strcmp(name, "ticks_passed") == 0) {
        return (int64_t) sim_tick() - data.remembered_tick;
    } else if (strcmp(name, "population") == 0) {
        return city_population();
    } else if (strcmp(name, "treasury") == 0) {
        return city_finance_treasury();
    } else if (strcmp(name, "desyncs") == 0) {
        return stats.desyncs;
    } else if (strcmp(name, "rtt") == 0) {
        return stats.rtt_ms;
    } else if (strcmp(name, "buffered") == 0) {
        return stats.buffered_ticks;
    } else if (strcmp(name, "stalls") == 0) {
        return driver->stalls;
    } else if (strcmp(name, "target_buffer") == 0) {
        return driver->target_buffer;
    } else if (strcmp(name, "max_ticks_per_frame") == 0) {
        return driver->max_ticks_per_frame;
    } else if (strcmp(name, "max_frame_millis") == 0) {
        return driver->max_frame_millis;
    } else if (strcmp(name, "state") == 0) {
        return cn_get_state();
    } else if (strcmp(name, "error") == 0) {
        return cn_error();
    } else if (strcmp(name, "own_city") == 0) {
        return own ? own->net.id : 0;
    } else if (strcmp(name, "cities") == 0) {
        return online_empire_city_count();
    } else if (strcmp(name, "armies") == 0) {
        // those of others that are on their way to the city of the player
        int count = 0;
        for (int i = 0; own && i < cn_march_count(); i++) {
            cn_march march;
            count += cn_march_get(i, &march) && march.to == own->net.id && march.state == CN_MARCH_MARCHING;
        }
        return count;
    } else if (sscanf(name, "cheapest_%d", &resource) == 1) {
        return online_empire_best_price(resource, 1);
    } else if (sscanf(name, "fitting_%d", &resource) == 1) {
        return online_goods_fitting(online_session_place_id(), resource);
    } else if (strcmp(name, "own_orders") == 0) {
        int count = 0;
        for (int i = 0; i < cn_order_count(); i++) {
            cn_order order;
            count += cn_order_get(i, &order) && order.mine;
        }
        return count;
    } else if (strcmp(name, "rules") == 0) {
        return cn_trade_rule_count();
    } else if (sscanf(name, "rule_price_%d", &resource) == 1) {
        cn_trade_rule rule;
        return online_rules_find(online_session_place_id(), resource, &rule) ? rule.unit_price : 0;
    } else if (strcmp(name, "rules_paused") == 0) {
        cn_rule_limits limits;
        return cn_rule_limits_get(online_session_place_id(), &limits) ? limits.is_paused : -1;
    } else if (strcmp(name, "rules_budget") == 0) {
        cn_rule_limits limits;
        return cn_rule_limits_get(online_session_place_id(), &limits) ? limits.budget : -1;
    } else if (strcmp(name, "notices") == 0) {
        return online_notices_count();
    } else if (strcmp(name, "refusals") == 0) {
        // those of the last click: the one of an order before it may still be there
        int count = 0;
        for (int i = 0; i < online_notices_count(); i++) {
            const online_notice *notice = online_notices_get(i);
            count += notice->is_refusal && notice->since >= data.clicked_at;
        }
        return count;
    } else if (sscanf(name, "broken_%d", &number) == 1) {
        online_battle_legion legion;
        return find_own_legion(number, &legion) && legion.is_broken;
    } else if (strcmp(name, "warnings") == 0) {
        int count = 0;
        for (int i = 0; i < 5; i++) {
            count += city_has_warning_at(i);
        }
        return count;
    } else if (strcmp(name, "open") == 0) {
        return online_session_is_open();
    } else if (strcmp(name, "place") == 0) {
        return online_session_place();
    } else if (strcmp(name, "online") == 0) {
        return sim_is_online();
    } else if (strcmp(name, "legions") == 0) {
        sim_legion legions[40];
        return sim_get_legions(legions, 40);
    } else if (strcmp(name, "chosen_legions") == 0) {
        return window_online_battle_num_chosen();
    } else if (strcmp(name, "asks_for_place") == 0) {
        return window_online_battle_asks_for_place();
    } else if (sscanf(name, "%23[a-z]_order_%d", which, &number) == 2) {
        // 1 if the legion with this number, from the first of the list on, has such an order
        return has_order(which, number);
    } else if (sscanf(name, "rally_%d", &number) == 1) {
        online_battle_legion legion;
        int x, y, layout;
        return find_own_legion(number, &legion) &&
            online_battle_info_rally_point(legion.formation_id, &x, &y, &layout) ? x * 1000 + y : 0;
    } else if (sscanf(name, "soldiers_%23[a-z]_%d", which, &number) == 2) {
        online_battle_legion legion;
        return !find_own_legion(number, &legion) ? -1 : strcmp(which, "fighting") == 0 ? legion.num_fighting :
            strcmp(which, "marching") == 0 ? legion.num_marching : strcmp(which, "there") == 0 ? legion.num_in_place :
            legion.alive;
    } else if (sscanf(name, "holds_place_%d", &number) == 1) {
        online_battle_legion legion;
        return find_own_legion(number, &legion) ? legion.holds_place : -1;
    } else if (sscanf(name, "withdrawal_%d", &number) == 1) {
        online_battle_legion legion;
        war_withdrawal withdrawal = { -1 };
        if (find_own_legion(number, &legion)) {
            war_get_withdrawal(legion.formation_id, &withdrawal);
        }
        return withdrawal.state;
    } else if (sscanf(name, "layout_%d", &number) == 1) {
        online_battle_legion legion;
        return find_own_legion(number, &legion) ? legion.layout : -1;
    } else if (sscanf(name, "apart_%d_%d", &number, &other) == 2) {
        // tiles between the places where two legions go
        online_battle_order a, b;
        return find_order(number, &a) && find_order(other, &b) ? calc_maximum_distance(a.x, a.y, b.x, b.y) : -1;
    } else if (strcmp(name, "speed") == 0) {
        return setting_game_speed();
    } else if (strcmp(name, "camera_x") == 0 || strcmp(name, "camera_y") == 0) {
        int x, y;
        city_view_get_camera(&x, &y);
        return name[7] == 'x' ? x : y;
    }
    return -999999;
}

static int compare(int64_t value, const char *operation, int64_t expected)
{
    switch (operation[0]) {
        case '=':
            return value == expected;
        case '!':
            return value != expected;
        case '<':
            return value < expected;
        case '>':
            return value > expected;
        default:
            return 0;
    }
}

static struct {
    char prefix[64];
    char name[64];
} search;

static void compare_name(const char *name)
{
    if (!search.name[0] && strncmp(name, search.prefix, strlen(search.prefix)) == 0) {
        snprintf(search.name, sizeof(search.name), "%s", name);
    }
}

/** "recall *" is the first one that begins like this: nobody knows the numbers of marches and orders before */
static int find_name(const char *name, int *x, int *y)
{
    size_t length = strlen(name);
    if (!length || name[length - 1] != '*' || length > sizeof(search.prefix)) {
        return ui_find(name, x, y);
    }
    search.name[0] = 0;
    snprintf(search.prefix, sizeof(search.prefix), "%.*s", (int) length - 1, name);
    ui_list_names(compare_name);
    return search.name[0] && ui_find(search.name, x, y);
}

/** @return the name as it is on the screen, also of one that ends in * */
static const char *full_name(const char *name)
{
    int x, y;
    size_t length = strlen(name);
    if (!length || name[length - 1] != '*') {
        return name;
    }
    return find_name(name, &x, &y) ? search.name : name;
}

static void print_name(const char *name)
{
    printf("  \"%s\"", name);
}

static void write_screenshot(const char *filename)
{
    int width = screen_width();
    int height = screen_height();
    color_t *pixels = malloc(sizeof(color_t) * width * height);
    uint8_t *rgb = malloc((size_t) 3 * width * height);
    FILE *file = fopen(filename, "wb");
    if (!pixels || !rgb || !file || !graphics_renderer()->save_screen_buffer(pixels, 0, 0, width, height, width)) {
        fail("no screenshot");
    } else {
        for (int i = 0; i < width * height; i++) {
            rgb[3 * i] = (uint8_t) (pixels[i] >> 16);
            rgb[3 * i + 1] = (uint8_t) (pixels[i] >> 8);
            rgb[3 * i + 2] = (uint8_t) pixels[i];
        }
        spng_ctx *context = spng_ctx_new(SPNG_CTX_ENCODER);
        struct spng_ihdr header = { 0 };
        header.width = width;
        header.height = height;
        header.bit_depth = 8;
        header.color_type = SPNG_COLOR_TYPE_TRUECOLOR;
        spng_set_png_file(context, file);
        spng_set_ihdr(context, &header);
        if (spng_encode_image(context, rgb, (size_t) 3 * width * height, SPNG_FMT_PNG, SPNG_ENCODE_FINALIZE)) {
            fail("the screenshot could not be encoded");
        }
        spng_ctx_free(context);
    }
    if (file) {
        fclose(file);
    }
    free(rgb);
    free(pixels);
}

/* ---- The script ---- */

/** " @3000" at the end: how long to wait for it. @return milliseconds, and the name without this */
static int split_timeout(const char *text, char *name)
{
    snprintf(name, MAX_LINE, "%s", text);
    char *mark = strstr(name, " @");
    if (!mark) {
        return DEFAULT_TIMEOUT;
    }
    *mark = 0;
    return atoi(mark + 2);
}

static result press_named(const char *text, int is_right)
{
    char name[MAX_LINE];
    int timeout = split_timeout(text, name);
    if (data.step == 0) {
        if (!find_name(name, &data.from_x, &data.from_y)) {
            return line_age() > (uint64_t) timeout ? fail("there is nothing with this name") : REPEAT;
        }
    }
    return click(data.from_x, data.from_y, is_right);
}

/** Tab until it has the focus, as somebody without a mouse does */
static result go_with_tab(const char *text)
{
    char name[MAX_LINE];
    int timeout = split_timeout(text, name);
    if (data.step % FRAMES_PER_TAB == 0) {
        if (strcmp(ui_focus_name(), full_name(name)) == 0) {
            return CONTINUE;
        }
        if (line_age() > (uint64_t) timeout) {
            printf("the focus is on \"%s\"\n", ui_focus_name());
            return fail("the Tab key does not go there");
        }
    }
    if (data.step % FRAMES_PER_TAB < 2) {
        press_key("Tab", data.step % FRAMES_PER_TAB == 0);
    }
    data.step++;
    return REPEAT;
}

static int compare_millis(const void *a, const void *b)
{
    double difference = *(const double *) a - *(const double *) b;
    return (difference > 0) - (difference < 0);
}

/** How long the game takes for the input and the drawing of each frame, without waiting for the screen */
static result measure_frames(int count, const char *note)
{
    count = count < 1 ? 1 : count > MAX_MEASURED_FRAMES ? MAX_MEASURED_FRAMES : count;
    if (data.step++ == 0) {
        data.num_measured = 0;
        data.is_measuring = 1;
    }
    if (data.num_measured < count) {
        return REPEAT;
    }
    data.is_measuring = 0;
    qsort(data.frame_millis, count, sizeof(double), compare_millis);
    printf("measured %s: %d frames, median %.2f ms, 95%% %.2f ms, worst %.2f ms\n", note, count,
        data.frame_millis[count / 2], data.frame_millis[count * 95 / 100], data.frame_millis[count - 1]);
    return CONTINUE;
}

static result run_line(void)
{
    char command[64] = "";
    char word[MAX_LINE] = "";
    char operation[8] = "";
    int a = 0, b = 0, c = 0, d = 0, x, y;
    long long number = 0;
    int length = 0;
    sscanf(data.line, "%63s %n", command, &length);
    char *rest = data.line + length;

    if (strcmp(command, "wait") == 0) {
        return line_age() >= (uint64_t) atoi(rest) ? CONTINUE : REPEAT;
    } else if (strcmp(command, "wait_window") == 0) {
        a = DEFAULT_TIMEOUT;
        sscanf(rest, "%s %d", word, &a);
        return wait_or_fail(strcmp(window_name(), word) == 0, a, "the window did not appear");
    } else if (strcmp(command, "wait_name") == 0) {
        a = split_timeout(rest, word);
        return wait_or_fail(find_name(word, &x, &y), a, "there is nothing with this name");
    } else if (strcmp(command, "wait_stat") == 0) {
        a = DEFAULT_TIMEOUT;
        sscanf(rest, "%s %7s %lld %d", word, operation, &number, &a);
        return wait_or_fail(compare(stat_value(word), operation, number), a, "it did not happen");
    } else if (strcmp(command, "expect_stat") == 0) {
        sscanf(rest, "%s %7s %lld", word, operation, &number);
        if (compare(stat_value(word), operation, number)) {
            return CONTINUE;
        }
        printf("%s is %lld\n", word, (long long) stat_value(word));
        return fail("it is not so");
    } else if (strcmp(command, "expect_window") == 0) {
        return strcmp(window_name(), rest) == 0 ? CONTINUE : fail("it is another window");
    } else if (strcmp(command, "expect_no_name") == 0) {
        return find_name(rest, &x, &y) ? fail("it is there") : CONTINUE;
    } else if (strcmp(command, "expect_on") == 0 || strcmp(command, "expect_off") == 0) {
        a = ui_is_off(full_name(rest));
        return a < 0 ? fail("there is nothing with this name") :
            a == (strcmp(command, "expect_off") == 0) ? CONTINUE : fail(a ? "it is off" : "it is on");
    } else if (strcmp(command, "expect_explained") == 0) {
        const char *name = ui_find_unexplained();
        if (!name) {
            return CONTINUE;
        }
        printf("\"%s\" is off\n", name);
        return fail("a button does not say why it is off");
    } else if (strcmp(command, "expect_focus") == 0) {
        if (strcmp(ui_focus_name(), full_name(rest)) == 0) {
            return CONTINUE;
        }
        printf("the focus is on \"%s\"\n", ui_focus_name());
        return fail("the focus is somewhere else");
    } else if (strcmp(command, "tab_to") == 0) {
        return go_with_tab(rest);
    } else if (strcmp(command, "hint") == 0) {
        // the renderer draws it after the pictures are taken
        if (data.step++ < 3) {
            return REPEAT;
        }
        encoding_to_utf8(ui_hint(), word, MAX_LINE, 0);
        printf("hint %s: %s\n", rest, word);
        return ui_hint()[0] ? CONTINUE : fail("there is no tooltip");
    } else if (strcmp(command, "click") == 0 || strcmp(command, "rclick") == 0) {
        sscanf(rest, "%d %d", &a, &b);
        // from the right or from the bottom, as what is drawn there
        return click(a < 0 ? screen_width() + a : a, b < 0 ? screen_height() + b : b, command[0] == 'r');
    } else if (strcmp(command, "dialog_click") == 0) {
        sscanf(rest, "%d %d", &a, &b);
        return click(a + screen_dialog_offset_x(), b + screen_dialog_offset_y(), 0);
    } else if (strcmp(command, "press") == 0) {
        return press_named(rest, 0);
    } else if (strcmp(command, "move") == 0) {
        sscanf(rest, "%d %d", &a, &b);
        move_mouse(a < 0 ? screen_width() + a : a, b < 0 ? screen_height() + b : b);
        return NEXT_FRAME;
    } else if (strcmp(command, "hover") == 0) {
        if (!find_name(rest, &x, &y)) {
            return fail("there is nothing with this name");
        }
        move_mouse(x, y);
        return NEXT_FRAME;
    } else if (strcmp(command, "drag") == 0) {
        sscanf(rest, "%d %d %d %d", &data.from_x, &data.from_y, &data.to_x, &data.to_y);
        return drag(1);
    } else if (strcmp(command, "wheel") == 0) {
        SDL_Event event;
        memset(&event, 0, sizeof(event));
        event.type = SDL_MOUSEWHEEL;
        event.wheel.y = atoi(rest);
        SDL_PushEvent(&event);
        return NEXT_FRAME;
    } else if (strcmp(command, "key") == 0) {
        press_key(rest, data.step == 0);
        return data.step++ == 0 ? REPEAT : NEXT_FRAME;
    } else if (strcmp(command, "hold") == 0 || strcmp(command, "let_go") == 0) {
        press_key(rest, command[0] == 'h');
        return NEXT_FRAME;
    } else if (strcmp(command, "key_until") == 0) {
        // messages of the city appear when they like, and the first key may only close one of them
        sscanf(rest, "%s %7s", word, operation);
        if (strcmp(window_name(), word) == 0) {
            return CONTINUE;
        }
        if (line_age() > DEFAULT_TIMEOUT) {
            return fail("the window did not appear");
        }
        if (data.step % FRAMES_PER_KEY < 2) {
            press_key(operation, data.step % FRAMES_PER_KEY == 0);
        }
        data.step++;
        return REPEAT;
    } else if (strcmp(command, "text") == 0) {
        SDL_Event event;
        memset(&event, 0, sizeof(event));
        event.type = SDL_TEXTINPUT;
        // one character at a time, as from a keyboard
        int position = 0;
        for (int i = 0; i < data.step && rest[position]; i++) {
            do {
                position++;
            } while ((rest[position] & 0xc0) == 0x80);
        }
        if (!rest[position]) {
            return NEXT_FRAME;
        }
        int bytes = 0;
        do {
            event.text.text[bytes] = rest[position + bytes];
            bytes++;
        } while ((rest[position + bytes] & 0xc0) == 0x80);
        SDL_PushEvent(&event);
        data.step++;
        return REPEAT;
    } else if (strcmp(command, "erase") == 0) {
        if (data.step >= 2 * atoi(rest)) {
            return NEXT_FRAME;
        }
        press_key("Backspace", data.step++ % 2 == 0);
        return REPEAT;
    } else if (strcmp(command, "shot") == 0) {
        if (data.step++ < 3) {
            return REPEAT; // tooltips and what the last click changed
        }
        const char *directory = getenv("CLAUDIUS_UI_SCREENS");
        snprintf(data.screenshot, sizeof(data.screenshot), "%s/%s-%dx%d.png", directory ? directory : ".", rest,
            screen_width(), screen_height());
        return NEXT_FRAME;
    } else if (strcmp(command, "size") == 0) {
        sscanf(rest, "%d %d", &a, &b);
        if (data.step++ == 0) {
            system_resize(a, b);
        }
        return wait_or_fail(screen_width() == a && screen_height() == b, DEFAULT_TIMEOUT, "the size did not change");
    } else if (strcmp(command, "hide") == 0) {
        // no frame is drawn, and the script does not go on, until it is shown again
        if (!SDL_AddTimer((Uint32) atoi(rest), show_window, 0)) {
            return fail("no timer");
        }
        push_window_event(SDL_WINDOWEVENT_HIDDEN);
        return NEXT_FRAME;
    } else if (strcmp(command, "fake") == 0) {
#ifdef ONLINE_FAKE_NET
        fake_net_command(rest);
        return NEXT_FRAME;
#else
        return fail("only with ONLINE_FAKE_NET");
#endif
    } else if (strcmp(command, "go_to_area") == 0 || strcmp(command, "go_to_rocks") == 0) {
        // from now on the tiles are relative to a free area of this size
        sscanf(rest, "%d %d", &a, &b);
        if (!(strcmp(command, "go_to_area") == 0 ? find_area(a, b, &c, &d) : find_rocks(a, b, &c, &d))) {
            return fail("there is no such area");
        }
        city_view_go_to_grid_offset(map_grid_offset(c + a / 2, d + b / 2));
        data.area_x = c;
        data.area_y = d;
        printf("free area at %d %d\n", c, d);
        return NEXT_FRAME;
    } else if (strcmp(command, "go_to_tile") == 0) {
        sscanf(rest, "%d %d", &a, &b);
        city_view_go_to_grid_offset(map_grid_offset(data.area_x + a, data.area_y + b));
        return NEXT_FRAME;
    } else if (strcmp(command, "go_to_entry") == 0) {
        const map_tile *entry = city_map_entry_point();
        city_view_go_to_grid_offset(map_grid_offset(entry->x, entry->y));
        return NEXT_FRAME;
    } else if (strcmp(command, "tile_click") == 0 || strcmp(command, "tile_rclick") == 0) {
        sscanf(rest, "%d %d", &a, &b);
        if (data.step == 0 && !find_tile_in_window(map_grid_offset(data.area_x + a, data.area_y + b), &data.to_x,
            &data.to_y)) {
            return fail("the tile is not seen");
        }
        return click(data.to_x, data.to_y, strcmp(command, "tile_rclick") == 0);
    } else if (strcmp(command, "tile_drag") == 0 || strcmp(command, "tile_hold") == 0) {
        if (data.step == 0) {
            sscanf(rest, "%d %d %d %d", &a, &b, &c, &d);
            if (!find_tile_in_window(map_grid_offset(data.area_x + a, data.area_y + b), &data.from_x, &data.from_y) ||
                !find_tile_in_window(map_grid_offset(data.area_x + c, data.area_y + d), &data.to_x, &data.to_y)) {
                return fail("the tile is not seen");
            }
        }
        return drag(strcmp(command, "tile_drag") == 0);
    } else if (strcmp(command, "release") == 0) {
        press_mouse(0, 0);
        return NEXT_FRAME;
    } else if (strcmp(command, "tool") == 0) {
        for (building_type type = BUILDING_ANY + 1; type < BUILDING_TYPE_MAX; type++) {
            // some have several names: "vacant_lot|house_small_tent|housing"
            const char *name = building_properties_for_type(type)->event_data.attr;
            size_t length = strlen(rest);
            if (name && length && strncmp(name, rest, length) == 0 && (!name[length] || name[length] == '|')) {
                building_construction_set_type(type, 1);
                return NEXT_FRAME;
            }
        }
        return fail("no building has this name");
    } else if (strcmp(command, "remember_tick") == 0) {
        data.remembered_tick = sim_tick();
        return CONTINUE;
    } else if (strcmp(command, "stats") == 0) {
        const char *names[] = {
            "tick", "population", "treasury", "desyncs", "rtt", "buffered", "stalls", "target_buffer",
            "max_ticks_per_frame", "max_frame_millis", "state", "cities"
        };
        printf("stats %s:", rest);
        for (int i = 0; i < (int) (sizeof(names) / sizeof(names[0])); i++) {
            printf(" %s=%lld", names[i], (long long) stat_value(names[i]));
        }
        printf(" frames=%llu\n", (unsigned long long) data.frames);
        return CONTINUE;
    } else if (strcmp(command, "measure") == 0) {
        a = 100;
        length = 0;
        sscanf(rest, "%d %n", &a, &length);
        return measure_frames(a, rest + length);
    } else if (strcmp(command, "names") == 0) {
        printf("names in %s:", window_name());
        ui_list_names(print_name);
        printf("\n");
        return CONTINUE;
    } else if (strcmp(command, "signal") == 0) {
        // for the program that started this one
        FILE *file = fopen(rest, "w");
        if (!file) {
            return fail("no file");
        }
        fclose(file);
        return CONTINUE;
    } else if (strcmp(command, "wait_file") == 0) {
        a = DEFAULT_TIMEOUT;
        sscanf(rest, "%s %d", word, &a);
        FILE *file = fopen(word, "r");
        if (file) {
            fclose(file);
        }
        return wait_or_fail(file != 0, a, "the file did not appear");
    } else if (strcmp(command, "quit") == 0) {
        system_exit();
        return REPEAT;
    }
    return fail("unknown command");
}

static int read_line(void)
{
    while (fgets(data.line, sizeof(data.line), data.file)) {
        data.line_number++;
        size_t length = strlen(data.line);
        while (length && (data.line[length - 1] == '\n' || data.line[length - 1] == '\r')) {
            data.line[--length] = 0;
        }
        if (length && data.line[0] != '#') {
            data.step = 0;
            data.line_started = system_get_ticks();
            return 1;
        }
    }
    return 0;
}

/** For whoever plays by hand, adding lines to the script while the game runs. It ends with "quit" */
static int is_followed(void)
{
    if (!getenv("CLAUDIUS_UI_FOLLOW")) {
        return 0;
    }
    clearerr(data.file);
    return 1;
}

/** Tells once about each text that does not fit, for whoever translates */
static void report_cut_text(const uint8_t *text, int missing_width)
{
    static char reported[MAX_CUT_TEXTS][MAX_LINE];
    static int num_reported;
    char utf8[MAX_LINE];
    encoding_to_utf8(text, utf8, MAX_LINE, 0);
    for (int i = 0; i < num_reported; i++) {
        if (strcmp(reported[i], utf8) == 0) {
            return;
        }
    }
    if (num_reported < MAX_CUT_TEXTS) {
        snprintf(reported[num_reported++], MAX_LINE, "%s", utf8);
        printf("cut text in %s, %d pixels too long: %s\n", window_name(), missing_width, utf8);
    }
}

/** What is below its room lies under a button, and nobody can read it: that is an error in any language */
static void report_long_text(const uint8_t *text, int missing_height)
{
    static char reported[MAX_CUT_TEXTS][MAX_LINE];
    static int num_reported;
    char seen[MAX_LINE];
    char utf8[MAX_LINE - 40];
    encoding_to_utf8(text, utf8, sizeof(utf8), 0);
    snprintf(seen, sizeof(seen), "at %dx%d, %d pixels: %s", screen_width(), screen_height(), missing_height, utf8);
    for (int i = 0; i < num_reported; i++) {
        if (strcmp(reported[i], seen) == 0) {
            return;
        }
    }
    if (num_reported < MAX_CUT_TEXTS) {
        snprintf(reported[num_reported++], MAX_LINE, "%s", seen);
        printf("FAILED: a text of %s ends below its room %s\n", window_name(), seen);
        data.num_failures++;
    }
}

static void finish(void)
{
    printf("script finished: %d failures\n", data.num_failures);
    fflush(stdout);
    fclose(data.file);
    data.file = 0;
    if (data.num_failures) {
        exit(1);
    }
    system_exit();
}

void ui_script_before_frame(void)
{
    data.frames++;
    if (!data.is_started) {
        data.is_started = 1;
        const char *filename = getenv("CLAUDIUS_UI_SCRIPT");
        data.file = filename ? fopen(filename, "r") : 0;
        if (filename && !data.file) {
            printf("script %s not found\n", filename);
            exit(1);
        }
        ui_watch_cut_texts(report_cut_text);
        war_view_watch_long_texts(report_long_text);
    }
    while (data.file) {
        if (!data.has_line) {
            data.has_line = read_line();
            if (!data.has_line) {
                if (!is_followed()) {
                    finish();
                }
                break;
            }
        }
        result line_result = run_line();
        fflush(stdout);
        if (line_result == REPEAT) {
            break;
        }
        data.has_line = 0;
        if (line_result == FAILED && !getenv("CLAUDIUS_UI_KEEP_GOING") && !getenv("CLAUDIUS_UI_FOLLOW")) {
            write_screenshot("failure.png");
            finish();
        }
        if (line_result == NEXT_FRAME) {
            break;
        }
    }
    ui_forget_names();
    data.frame_started = SDL_GetPerformanceCounter();
}

void ui_script_after_frame(void)
{
    if (data.is_measuring && data.num_measured < MAX_MEASURED_FRAMES) {
        data.frame_millis[data.num_measured++] =
            1000.0 * (SDL_GetPerformanceCounter() - data.frame_started) / SDL_GetPerformanceFrequency();
    }
    if (data.screenshot[0]) {
        write_screenshot(data.screenshot);
        printf("screenshot %s\n", data.screenshot);
        data.screenshot[0] = 0;
    }
}
