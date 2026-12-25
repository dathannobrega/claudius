#include "empire.h"

#include "assets/assets.h"
#include "city/view.h"
#include "core/image.h"
#include "core/image_group.h"
#include "core/string.h"
#include "core/time.h"
#include "game/resource.h"
#include "graphics/graphics.h"
#include "graphics/image.h"
#include "graphics/panel.h"
#include "graphics/screen.h"
#include "graphics/text.h"
#include "graphics/window.h"
#include "input/input.h"
#include "input/scroll.h"
#include "online/client/empire.h"
#include "online/client/geography.h"
#include "online/client/goals.h"
#include "online/client/net.h"
#include "online/client/notices.h"
#include "online/client/panels.h"
#include "online/client/session.h"
#include "online/client/society.h"
#include "online/client/text.h"
#include "online/client/works.h"
#include "window/city.h"
#include "window/online/army.h"
#include "window/online/connect.h"
#include "window/online/diplomacy.h"
#include "window/online/found_city.h"
#include "window/online/goals.h"
#include "window/online/governor.h"
#include "window/online/great_work.h"
#include "window/online/market.h"
#include "window/online/notices.h"
#include "window/online/panel.h"
#include "window/online/siege_window.h"
#include "window/online/talk.h"
#include "window/online/ui.h"
#include "window/popup_dialog.h"

#include <math.h>

#define BAR_HEIGHT 40
#define FILTER_HEIGHT 30
#define MIN_NAME_WIDTH 100
#define MAP_TOP (BAR_HEIGHT + FILTER_HEIGHT)
#define PANEL_BLOCKS 19
#define PANEL_WIDTH (PANEL_BLOCKS * 16)
#define PANEL_MARGIN 14
#define PANEL_TEXT_WIDTH (PANEL_WIDTH - 2 * PANEL_MARGIN)
#define ROW_HEIGHT 18
#define HELPER_HEIGHT 34
#define SEND_HOME_WIDTH 90
/* Three rows of products and three buttons */
#define HEIGHT_BELOW_HELPERS 215

#define MAX_ZOOM 2.0f
#define ZOOM_STEP 1.2f
#define DRAG_THRESHOLD 5
#define MAX_NAMES 300
#define MAX_TITLES 60
#define FLAG_FRAMES 6
#define MILLIS_PER_FRAME 130

/* Thousandths of the map. A bit away from Ostia, which is one of the places */
#define ROME_X 400
#define ROME_Y 512

/** With the keys: what is nearer to the border is brought to the middle */
#define KEY_MARGIN 70

#define CHAT_HEIGHT 236
#define CHAT_MAX_WIDTH 468

typedef enum {
    TAB_PLACE,
    TAB_MOVEMENTS,
    TAB_TRIBUTES
} panel_tab;

typedef enum {
    FLAG_YELLOW,
    FLAG_BLUE,
    FLAG_RED,
    FLAG_MAX
} flag_color;

/* Makes a green flag of a yellow one, for the cities that the server governs */
#define NEIGHBOUR_FLAG_MASK 0xff40d040

static struct {
    int is_ready;
    float zoom;
    float x;                  /**< Of the map, in pixels, at the left border of the window */
    float y;
    int width;                /**< Of the part of the window with the map */
    int height;
    int is_dragging;
    int drag_moved;
    int drag_x;
    int drag_y;
    int hovered_slot;         /**< Ids, 0 = none */
    int hovered_work;         /**< See work_at() */
    int selected_slot;
    int resource;             /**< Its producers stand out, 0 = none */
    panel_tab tab;
    int is_chat_open;
    ui_list movements;
    ui_list tributes;
    int64_t march_to_recall;
    int is_help_to_send_home;          /**< It is of an ally */
} data;

static struct {
    int is_ready;
    int city_small;
    int city_medium;
    int city_large;
    int village;
    int town;
    int rome;
    int flags[FLAG_MAX][FLAG_FRAMES];
    int shield;
    int land;
    int sea;
} images;

typedef struct {
    int x;
    int y;
    int width;
    int height;
} name_area;

static struct {
    name_area areas[MAX_NAMES];
    int count;
} names;

static void load_images(void)
{
    if (images.is_ready) {
        return;
    }
    images.is_ready = 1;
    images.city_small = assets_get_image_id("UI", "Empire_Icon_Roman_01");
    images.city_medium = assets_get_image_id("UI", "Empire_Icon_Roman_05");
    images.city_large = assets_get_image_id("UI", "Empire_Icon_Roman_07");
    images.village = assets_get_image_id("UI", "Empire_Icon_Distant_02");
    images.town = assets_get_image_id("UI", "Empire_Icon_Distant_01");
    images.rome = assets_get_image_id("UI", "Empire_Icon_Roman_06");
    images.shield = assets_get_image_id("UI", "GoldShield");
    images.land = assets_get_image_id("UI", "Empire_Icon_Trade_02");
    images.sea = assets_get_image_id("UI", "Empire_Icon_Trade_01");
    static const char *names[FLAG_MAX][FLAG_FRAMES] = {
        { "city_flag_yellow_01", "city_flag_yellow_02", "city_flag_yellow_03",
            "city_flag_yellow_04", "city_flag_yellow_05", "city_flag_yellow_06" },
        { "city_flag_blue_01", "city_flag_blue_02", "city_flag_blue_03",
            "city_flag_blue_04", "city_flag_blue_05", "city_flag_blue_06" },
        { "city_flag_red_01", "city_flag_red_02", "city_flag_red_03",
            "city_flag_red_04", "city_flag_red_05", "city_flag_red_06" }
    };
    for (int color = 0; color < FLAG_MAX; color++) {
        for (int frame = 0; frame < FLAG_FRAMES; frame++) {
            images.flags[color][frame] = assets_get_image_id("UI", names[color][frame]);
        }
    }
}

/* ---- The map ---- */

static int map_width(void)
{
    return image_get(image_group(GROUP_EMPIRE_MAP))->original.width;
}

static int map_height(void)
{
    return image_get(image_group(GROUP_EMPIRE_MAP))->original.height;
}

static void keep_map_in_place(void)
{
    data.width = screen_width() - PANEL_WIDTH;
    data.height = screen_height() - MAP_TOP;
    // without holes around the map
    float min_zoom = data.width / (float) map_width();
    if (data.height / (float) map_height() > min_zoom) {
        min_zoom = data.height / (float) map_height();
    }
    if (data.zoom < min_zoom) {
        data.zoom = min_zoom;
    }
    if (data.zoom > MAX_ZOOM) {
        data.zoom = MAX_ZOOM;
    }
    float max_x = map_width() * data.zoom - data.width;
    float max_y = map_height() * data.zoom - data.height;
    data.x = data.x > max_x ? max_x : data.x;
    data.y = data.y > max_y ? max_y : data.y;
    data.x = data.x < 0 ? 0 : data.x;
    data.y = data.y < 0 ? 0 : data.y;
}

static void go_to(float x, float y)
{
    keep_map_in_place();
    data.x = x * map_width() * data.zoom / 1000 - data.width / 2;
    data.y = y * map_height() * data.zoom / 1000 - data.height / 2;
    keep_map_in_place();
}

static int screen_x(float x)
{
    return (int) (x * map_width() * data.zoom / 1000 - data.x);
}

static int screen_y(float y)
{
    return (int) (y * map_height() * data.zoom / 1000 - data.y) + MAP_TOP;
}

static void change_zoom(float factor, int x, int y)
{
    float map_x = (data.x + x) / data.zoom;
    float map_y = (data.y + y - MAP_TOP) / data.zoom;
    data.zoom *= factor;
    keep_map_in_place();
    data.x = map_x * data.zoom - x;
    data.y = map_y * data.zoom - y + MAP_TOP;
    keep_map_in_place();
}

static const online_slot *find_slot(int id)
{
    for (int i = 0; id && i < online_empire_slot_count(); i++) {
        const online_slot *slot = online_empire_slot(i);
        if (slot->net.id == id) {
            return slot;
        }
    }
    return 0;
}

static int position_of_city(int64_t id, float *x, float *y)
{
    if (!id) {
        *x = ROME_X;
        *y = ROME_Y;
        return 1;
    }
    const online_slot *slot = online_empire_slot_of_city(id);
    if (!slot) {
        return 0;
    }
    *x = slot->map_x;
    *y = slot->map_y;
    return 1;
}

static int is_own_city(int64_t id)
{
    const online_city *city = online_empire_find_city(id);
    return city && city->net.mine;
}

static int slot_at(int x, int y)
{
    int best = 0;
    int best_distance = 0;
    for (int i = 0; i < online_empire_slot_count(); i++) {
        const online_slot *slot = online_empire_slot(i);
        int dx = screen_x(slot->map_x) - x;
        int dy = screen_y(slot->map_y) - y;
        int radius = slot->city_index >= 0 ? 22 : 12;
        int distance = dx * dx + dy * dy;
        if (distance <= radius * radius && (!best || distance < best_distance)) {
            best = slot->net.id;
            best_distance = distance;
        }
    }
    return best;
}

/* Neither the work of the season nor one of before is under the mouse */
#define NO_WORK (-2)
/* The one of the season. From 0 on they are the monuments */
#define CURRENT_WORK (-1)

/** Those of several seasons may be at the same place: the last one hides the others */
static int is_monument_seen(int index, cn_monument *monument)
{
    if (!cn_monument_get(index, monument)) {
        return 0;
    }
    cn_work work;
    if (cn_work_get(&work) && work.x == monument->x && work.y == monument->y) {
        return 0;
    }
    for (int i = 0; i < index; i++) {
        cn_monument newer;
        if (cn_monument_get(i, &newer) && newer.x == monument->x && newer.y == monument->y) {
            return 0;
        }
    }
    return 1;
}

/** Where it stands on the ground, in the window. The cities are moved apart, the works stay where the server has them */
static void position_of_work(int x, int y, int *work_x, int *work_y)
{
    float map_x, map_y;
    online_geography_project(x, y, &map_x, &map_y);
    *work_x = screen_x(map_x);
    *work_y = screen_y(map_y);
}

static int is_work_at(int map_x, int map_y, int x, int y)
{
    int work_x, work_y;
    position_of_work(map_x, map_y, &work_x, &work_y);
    int dx = work_x - x;
    int dy = work_y - WINDOW_ONLINE_GREAT_WORK_SIGN_RADIUS / 2 - y;
    return dx * dx + dy * dy <= WINDOW_ONLINE_GREAT_WORK_SIGN_RADIUS * WINDOW_ONLINE_GREAT_WORK_SIGN_RADIUS;
}

static int work_at(int x, int y)
{
    cn_work work;
    if (cn_work_get(&work) && is_work_at(work.x, work.y, x, y)) {
        return CURRENT_WORK;
    }
    for (int i = 0; i < cn_monument_count(); i++) {
        cn_monument monument;
        if (is_monument_seen(i, &monument) && is_work_at(monument.x, monument.y, x, y)) {
            return i;
        }
    }
    return NO_WORK;
}

static void draw_shadowed(const uint8_t *text, int x, int y, color_t color)
{
    int left = x - text_get_width(text, FONT_NORMAL_PLAIN) / 2;
    text_draw(text, left + 1, y + 1, FONT_NORMAL_PLAIN, COLOR_BLACK);
    text_draw(text, left, y, FONT_NORMAL_PLAIN, color);
}

static void draw_mark(int x, int y, int radius, color_t color)
{
    for (int i = 0; i < 2; i++) {
        graphics_draw_rect(x - radius - i, y - radius - i, 2 * (radius + i) + 1, 2 * (radius + i) + 1, color);
    }
}

static void draw_free_slot(const online_slot *slot, int x, int y, int is_producer)
{
    int is_dimmed = data.resource && !is_producer;
    int radius = is_producer || slot->net.id == data.hovered_slot ? 5 : 3;
    color_t border = is_dimmed ? 0x60000000 : COLOR_BLACK;
    color_t fill = is_producer ? COLOR_FONT_YELLOW : is_dimmed ? 0x60ffffff : 0xffe8dcc0;
    graphics_fill_rect(x - radius - 1, y - radius - 1, 2 * radius + 3, 2 * radius + 3, border);
    graphics_fill_rect(x - radius, y - radius, 2 * radius + 1, 2 * radius + 1, fill);
}

static flag_color flag_of(const online_city *city)
{
    if (city->battle) {
        return FLAG_RED;
    }
    return city->net.mine ? FLAG_YELLOW : FLAG_BLUE;
}

static int city_image(const online_city *city)
{
    if (city->net.neighbour) {
        return city->net.neighbour > 1 ? images.town : images.village;
    }
    if (city->net.population >= 5000) {
        return images.city_large;
    }
    return city->net.population >= 1500 ? images.city_medium : images.city_small;
}

/** As many red squares as it is strong */
static void draw_strength(int strength, int x, int y, color_t color)
{
    for (int i = 0; i < strength; i++) {
        graphics_fill_rect(x + 7 * i, y, 6, 6, COLOR_BLACK & color);
        graphics_fill_rect(x + 7 * i + 1, y + 1, 4, 4, 0xffff5030 & color);
    }
}

/** Goods that did not fit in the city, for everybody to see: some boxes beside it */
static void draw_boxes(int x, int y, color_t mask)
{
    static const int places[][2] = { { 0, 7 }, { 9, 7 }, { 4, 0 } };
    int alpha = (int) (mask >> 24);
    for (int i = 0; i < 3; i++) {
        int left = x + places[i][0];
        int top = y + places[i][1];
        graphics_fill_rect(left, top, 9, 8, ((color_t) alpha << 24) | 0x3a2410);
        graphics_fill_rect(left + 1, top + 1, 7, 6, ((color_t) alpha << 24) | 0xb07a38);
        graphics_fill_rect(left + 1, top + 3, 7, 1, ((color_t) alpha << 24) | 0x6a4420);
    }
}

static void draw_city(const online_city *city, int x, int y, int is_producer)
{
    color_t color = data.resource && !is_producer && !city->net.mine ? 0x70ffffff : COLOR_MASK_NONE;
    int image_id = city_image(city);
    int flag_x = city->net.neighbour ? 11 : image_id == images.city_small ? 17 : 16;
    const image *img = image_get(image_id);
    int left = x - img->original.width / 2;
    int top = y - img->original.height * 2 / 3;
    image_draw(image_id, left, top, color, SCALE_NONE);
    int frame = (int) ((time_get_millis() / MILLIS_PER_FRAME + city->net.id) % FLAG_FRAMES);
    if (city->net.neighbour) {
        image_draw(images.flags[city->battle ? FLAG_RED : FLAG_YELLOW][frame], left + flag_x, top + 5,
            city->battle ? color : color & NEIGHBOUR_FLAG_MASK, SCALE_NONE);
        draw_strength(city->net.neighbour, left + img->original.width + 1, top + img->original.height - 7, color);
    } else {
        image_draw(images.flags[flag_of(city)][frame], left + flag_x, top + 6, color, SCALE_NONE);
    }
    if (city->net.outside) {
        draw_boxes(left + img->original.width, top + img->original.height - 16, color);
    }
    if (city->net.shield_until > cn_server_time()) {
        // three times its size
        image_draw(images.shield, (left - 8) / 3, (y - 4) / 3, color, 1 / 3.0f);
    }
    if (city->battle && time_get_millis() / 400 % 2) {
        draw_mark(x, y - 4, 26, COLOR_FONT_RED);
    }
}

/** What the empire built together, and what it is building now */
static void draw_works(void)
{
    int x, y;
    for (int i = cn_monument_count() - 1; i >= 0; i--) {
        cn_monument monument;
        if (is_monument_seen(i, &monument)) {
            position_of_work(monument.x, monument.y, &x, &y);
            window_online_great_work_draw_sign(monument.kind, monument.stages_done, monument.stages, x, y);
        }
    }
    cn_work work;
    if (!cn_work_get(&work)) {
        return;
    }
    position_of_work(work.x, work.y, &x, &y);
    window_online_great_work_draw_sign(work.kind, work.stage - 1, work.stages, x, y);
    if (online_works_is_ready(&work)) {
        return;
    }
    // how much of the stage is there
    const int width = 38;
    int filled = (width - 2) * online_works_percent() / 100;
    graphics_fill_rect(x - width / 2, y + 2, width, 6, COLOR_BLACK);
    graphics_fill_rect(x - width / 2 + 1, y + 3, filled, 4, 0xffe8c040);
}

static void draw_ship(int x, int y, flag_color flag, int64_t id)
{
    image_draw(images.sea, x - 20, y - 28, COLOR_MASK_NONE, SCALE_NONE);
    int frame = (int) ((time_get_millis() / MILLIS_PER_FRAME + id) % FLAG_FRAMES);
    image_draw(images.flags[flag][frame], x - 2, y - 38, COLOR_MASK_NONE, SCALE_NONE);
}

/** Everybody sees which ports are closed: the ships are in front of them */
static void draw_blockades(void)
{
    for (int i = 0; i < cn_blockade_count(); i++) {
        cn_blockade blockade;
        float map_x, map_y;
        if (!cn_blockade_get(i, &blockade) || !position_of_city(blockade.port, &map_x, &map_y)) {
            continue;
        }
        int x = screen_x(map_x);
        int y = screen_y(map_y);
        graphics_draw_rect(x - 25, y - 30, 51, 51, COLOR_BLACK);
        draw_mark(x, y - 5, 23, 0xffff9030);
        draw_ship(x + 34, y + 14, is_own_city(blockade.from) ? FLAG_YELLOW : FLAG_RED, blockade.id);
    }
}

static int draw_name(const uint8_t *text, int x, int y, color_t color)
{
    int width = text_get_width(text, FONT_NORMAL_PLAIN);
    name_area area = { x - width / 2 - 2, y - 1, width + 4, 13 };
    for (int i = 0; i < names.count; i++) {
        const name_area *other = &names.areas[i];
        if (area.x < other->x + other->width && other->x < area.x + area.width &&
            area.y < other->y + other->height && other->y < area.y + area.height) {
            return 0;
        }
    }
    if (names.count >= MAX_NAMES) {
        return 0;
    }
    names.areas[names.count++] = area;
    draw_shadowed(text, x, y, color);
    return 1;
}

/** Only below its name, or it would seem to be of another city */
static void draw_titles(const online_slot *const *slots, int count)
{
    for (int i = 0; i < count; i++) {
        const online_city *city = online_empire_city(slots[i]->city_index);
        int height = image_get(city_image(city))->original.height;
        draw_name(online_goals_title(city->title.ranking, city->title.place), screen_x(slots[i]->map_x),
            screen_y(slots[i]->map_y) - height * 2 / 3 + height + 15, 0xffe8c040);
    }
}

/** The names that matter the most first: one that would cover another is not drawn */
static void draw_names(void)
{
    static const int smallest_population[] = { 0, 5000, 1500, 0 };
    const online_slot *titled[MAX_TITLES];
    int num_titled = 0;
    names.count = 0;
    for (int pass = 0; pass < 4; pass++) {
        for (int i = 0; i < online_empire_slot_count(); i++) {
            const online_slot *slot = online_empire_slot(i);
            const online_city *city = online_empire_city(slot->city_index);
            if (!city || city->net.population < smallest_population[pass]) {
                continue;
            }
            int is_first = city->net.mine || slot->net.id == data.selected_slot || slot->net.id == data.hovered_slot;
            int is_dimmed = data.resource && !online_empire_slot_produces(slot, data.resource);
            if (is_first != (pass == 0) || (!is_first && (is_dimmed ||
                (pass > 1 && city->net.population >= smallest_population[pass - 1])))) {
                continue;
            }
            int height = image_get(city_image(city))->original.height;
            int is_drawn = draw_name(city->name, screen_x(slot->map_x),
                screen_y(slot->map_y) - height * 2 / 3 + height + 1,
                city->net.mine ? COLOR_FONT_YELLOW : city->net.neighbour ? UI_COLOR_NEIGHBOUR : COLOR_WHITE);
            if (is_drawn && city->title.place && num_titled < MAX_TITLES) {
                titled[num_titled++] = slot;
            }
        }
        if (pass == 0) {
            draw_name(translation_for(TR_ONLINE_ROME), screen_x(ROME_X),
                screen_y(ROME_Y) - image_get(images.rome)->original.height * 2 / 3 - 12, 0xffffb0a0);
        }
    }
    draw_titles(titled, num_titled);
    cn_work work;
    if (cn_work_get(&work) && !online_works_is_ready(&work)) {
        int x, y;
        position_of_work(work.x, work.y, &x, &y);
        // over it when the name of a city is in the way
        if (!draw_name(translation_for(TR_ONLINE_WORK), x, y + 11, 0xffe8c040)) {
            draw_name(translation_for(TR_ONLINE_WORK), x, y - 2 * WINDOW_ONLINE_GREAT_WORK_SIGN_RADIUS + 6, 0xffe8c040);
        }
    }
}

static void draw_route(float from_x, float from_y, float to_x, float to_y, color_t color)
{
    int x1 = screen_x(from_x);
    int y1 = screen_y(from_y);
    int dx = screen_x(to_x) - x1;
    int dy = screen_y(to_y) - y1;
    int num_dots = (int) (sqrtf((float) (dx * dx + dy * dy)) / 11);
    for (int i = 1; i < num_dots; i++) {
        graphics_fill_rect(x1 + dx * i / num_dots - 1, y1 + dy * i / num_dots - 1, 3, 3, color);
    }
}

static float travelled(int64_t departed, int64_t arrives)
{
    int64_t now = cn_server_time();
    if (now <= departed || arrives <= departed) {
        return 0;
    }
    return now >= arrives ? 1 : (now - departed) / (float) (arrives - departed);
}

static void draw_shipments(void)
{
    for (int i = 0; i < cn_shipment_count(); i++) {
        cn_shipment shipment;
        float from_x, from_y, to_x, to_y;
        if (!cn_shipment_get(i, &shipment) || !position_of_city(shipment.from, &from_x, &from_y) ||
            !position_of_city(shipment.to, &to_x, &to_y)) {
            continue;
        }
        draw_route(from_x, from_y, to_x, to_y, shipment.by_sea ? 0xff5aa7e8 : 0xffc89858);
        float part = travelled(shipment.departed, shipment.arrives);
        int x = screen_x(from_x + (to_x - from_x) * part);
        int y = screen_y(from_y + (to_y - from_y) * part);
        image_draw(shipment.by_sea ? images.sea : images.land, x - 20, y - 28, COLOR_MASK_NONE, SCALE_NONE);
        image_draw(resource_get_data(shipment.resource)->image.icon, x + 10, y - 22, COLOR_MASK_NONE, SCALE_NONE);
    }
}

static int is_against_player(const cn_march *march)
{
    if (march->mine || march->state == CN_MARCH_RETURNING || march->mission == CN_MISSION_ESCORT ||
        march->mission == CN_MISSION_REINFORCE) {
        return 0;
    }
    return is_own_city(march->to);
}

/** Legions of an ally that defend a city of the player, or will */
static int is_for_player(const cn_march *march)
{
    return !march->mine && online_empire_is_help(march) && is_own_city(march->to);
}

static void draw_marches(void)
{
    for (int i = 0; i < cn_march_count(); i++) {
        cn_march march;
        float from_x, from_y, to_x, to_y;
        if (!cn_march_get(i, &march) || !position_of_city(march.from, &from_x, &from_y) ||
            !position_of_city(march.to, &to_x, &to_y)) {
            continue;
        }
        color_t color = march.mine ? COLOR_FONT_YELLOW : is_against_player(&march) ? COLOR_FONT_RED :
            is_for_player(&march) ? UI_COLOR_NEIGHBOUR : COLOR_WHITE;
        // whoever camps may stay for weeks
        if (march.state != CN_MARCH_CAMPED) {
            draw_route(from_x, from_y, to_x, to_y, color);
        }
        float part = 0;
        if (march.state == CN_MARCH_STATIONED && march.mission == CN_MISSION_BLOCKADE) {
            // drawn for everybody
            continue;
        }
        if (march.state == CN_MARCH_WAITING || march.state == CN_MARCH_FIGHTING ||
            march.state == CN_MARCH_STATIONED || march.state == CN_MARCH_CAMPED) {
            part = 1;
        } else if (march.state == CN_MARCH_MARCHING) {
            part = travelled(march.departed, march.arrives);
        } else if (march.state == CN_MARCH_RETURNING) {
            part = 1 - travelled(march.departed, march.arrives);
        }
        int x = screen_x(from_x + (to_x - from_x) * part);
        int y = screen_y(from_y + (to_y - from_y) * part);
        int is_help = march.mission == CN_MISSION_REINFORCE;
        if (march.mission != CN_MISSION_SIEGE && !is_help) {
            draw_ship(x + (part >= 1 ? 34 : 0), y + (part >= 1 ? 14 : 0),
                march.mine ? FLAG_YELLOW : is_against_player(&march) ? FLAG_RED : FLAG_BLUE, march.id);
            continue;
        }
        const image *img = image_get(image_group(GROUP_EMPIRE_ROMAN_ARMY));
        if (is_help && part >= 1) {
            // beside the city, that is still seen
            x += 34;
            y += 14;
        }
        image_draw(image_group(march.mine || is_help ? GROUP_EMPIRE_ROMAN_ARMY : GROUP_EMPIRE_ENEMY_ARMY),
            x - img->original.width / 2, y - img->original.height + 6, COLOR_MASK_NONE, SCALE_NONE);
    }
}

static void draw_rome(void)
{
    int x = screen_x(ROME_X);
    int y = screen_y(ROME_Y);
    const image *img = image_get(images.rome);
    image_draw(images.rome, x - img->original.width / 2, y - img->original.height * 2 / 3, COLOR_MASK_NONE, SCALE_NONE);
    int frame = (int) (time_get_millis() / MILLIS_PER_FRAME % FLAG_FRAMES);
    image_draw(images.flags[FLAG_RED][frame], x - img->original.width / 2 + 16,
        y - img->original.height * 2 / 3 + 6, COLOR_MASK_NONE, SCALE_NONE);
}

static void draw_map(void)
{
    graphics_set_clip_rectangle(0, MAP_TOP, data.width, data.height);
    float scale = 1 / data.zoom;
    image_draw(image_group(GROUP_EMPIRE_MAP), (int) (-data.x * scale), (int) ((MAP_TOP - data.y) * scale),
        COLOR_MASK_NONE, scale);
    draw_works();
    draw_shipments();
    // the cities over the free places, and those of the south over those of the north
    int is_rome_drawn = 0;
    for (int pass = 0; pass < 2; pass++) {
        for (int i = 0; i < online_empire_slot_count(); i++) {
            const online_slot *slot = online_empire_slot(i);
            const online_city *city = online_empire_city(slot->city_index);
            if ((city != 0) != pass) {
                continue;
            }
            int x = screen_x(slot->map_x);
            int y = screen_y(slot->map_y);
            int is_producer = data.resource && online_empire_slot_produces(slot, data.resource);
            if (city && !is_rome_drawn && slot->map_y > ROME_Y) {
                is_rome_drawn = 1;
                draw_rome();
            }
            if (city) {
                draw_city(city, x, y, is_producer);
            } else {
                draw_free_slot(slot, x, y, is_producer);
            }
            if (is_producer) {
                draw_mark(x, y - (city ? 6 : 0), city ? 24 : 8, COLOR_FONT_YELLOW);
            }
            if (slot->net.id == data.selected_slot) {
                draw_mark(x, y - (city ? 6 : 0), city ? 28 : 11, COLOR_WHITE);
            }
        }
    }
    if (!is_rome_drawn) {
        draw_rome();
    }
    draw_names();
    draw_blockades();
    draw_marches();
    graphics_reset_clip_rectangle();
}

static void handle_map_input(const mouse *m, const hotkeys *h)
{
    pixel_offset delta;
    if (!ui_has_keyboard() && scroll_get_delta(m, &delta, SCROLL_TYPE_EMPIRE)) {
        data.x += delta.x;
        data.y += delta.y;
        keep_map_in_place();
    }
    data.hovered_slot = 0;
    data.hovered_work = NO_WORK;
    if (data.is_dragging) {
        int dx = m->x - data.drag_x;
        int dy = m->y - data.drag_y;
        if (data.drag_moved || dx * dx + dy * dy > DRAG_THRESHOLD * DRAG_THRESHOLD) {
            data.drag_moved = 1;
            data.x -= dx;
            data.y -= dy;
            data.drag_x = m->x;
            data.drag_y = m->y;
            keep_map_in_place();
        }
        if (!m->left.is_down) {
            data.is_dragging = 0;
            if (!data.drag_moved && !slot_at(m->x, m->y) && work_at(m->x, m->y) == CURRENT_WORK) {
                window_online_goals_show_great_work();
            } else if (!data.drag_moved) {
                data.selected_slot = slot_at(m->x, m->y);
                data.tab = TAB_PLACE;
            }
        }
        return;
    }
    if (ui_input_was_used() || m->x >= data.width || m->y < MAP_TOP) {
        return;
    }
    data.hovered_slot = slot_at(m->x, m->y);
    data.hovered_work = data.hovered_slot ? NO_WORK : work_at(m->x, m->y);
    if (m->scrolled == SCROLL_UP || h->zoom_in) {
        change_zoom(ZOOM_STEP, m->x, m->y);
    } else if (m->scrolled == SCROLL_DOWN || h->zoom_out) {
        change_zoom(1 / ZOOM_STEP, m->x, m->y);
    }
    if (m->left.went_down) {
        ui_release_keyboard();
        data.is_dragging = 1;
        data.drag_moved = 0;
        data.drag_x = m->x;
        data.drag_y = m->y;
    }
}

static void select_place(const online_slot *slot)
{
    data.selected_slot = slot->net.id;
    data.tab = TAB_PLACE;
    int x = screen_x(slot->map_x);
    int y = screen_y(slot->map_y);
    if (x < KEY_MARGIN || x > data.width - KEY_MARGIN || y < MAP_TOP + KEY_MARGIN ||
        y > MAP_TOP + data.height - KEY_MARGIN) {
        go_to(slot->map_x, slot->map_y);
    }
}

/** The nearest place in that direction, rather one straight ahead than one at the side */
static void select_beside(int dx, int dy)
{
    const online_slot *selected = find_slot(data.selected_slot);
    int from_x = selected ? screen_x(selected->map_x) : data.width / 2;
    int from_y = selected ? screen_y(selected->map_y) : MAP_TOP + data.height / 2;
    const online_slot *best = 0;
    int64_t best_distance = 0;
    for (int i = 0; i < online_empire_slot_count(); i++) {
        const online_slot *slot = online_empire_slot(i);
        int64_t x = screen_x(slot->map_x) - from_x;
        int64_t y = screen_y(slot->map_y) - from_y;
        int64_t ahead = x * dx + y * dy;
        int64_t aside = 2 * (x * dy + y * dx);
        int64_t distance = ahead * ahead + aside * aside;
        if (slot != selected && ahead > 0 && (!best || distance < best_distance)) {
            best = slot;
            best_distance = distance;
        }
    }
    if (best) {
        select_place(best);
    }
}

/** What the player looks at stays where it is */
static void change_zoom_with_keys(float factor)
{
    const online_slot *slot = find_slot(data.selected_slot);
    int x = slot ? screen_x(slot->map_x) : -1;
    int y = slot ? screen_y(slot->map_y) : -1;
    int is_seen = x >= 0 && x < data.width && y >= MAP_TOP && y < MAP_TOP + data.height;
    change_zoom(factor, is_seen ? x : data.width / 2, is_seen ? y : MAP_TOP + data.height / 2);
}

static void layout_map_keys(void)
{
    const online_city *own;
    switch (ui_key_area("map", 0, MAP_TOP, data.width, data.height, translation_for(TR_ONLINE_MAP_KEYS))) {
        case UI_KEY_LEFT:
            select_beside(-1, 0);
            break;
        case UI_KEY_RIGHT:
            select_beside(1, 0);
            break;
        case UI_KEY_UP:
            select_beside(0, -1);
            break;
        case UI_KEY_DOWN:
            select_beside(0, 1);
            break;
        case UI_KEY_PAGE_UP:
            change_zoom_with_keys(ZOOM_STEP);
            break;
        case UI_KEY_PAGE_DOWN:
            change_zoom_with_keys(1 / ZOOM_STEP);
            break;
        case UI_KEY_HOME:
            own = online_empire_first_own_city();
            if (own && online_empire_slot(own->slot_index)) {
                select_place(online_empire_slot(own->slot_index));
            }
            break;
        default:
            break;
    }
}

/* ---- What the panel tells ---- */

static int panel_x(void)
{
    return screen_width() - PANEL_WIDTH + PANEL_MARGIN;
}

static int row(translation_key label, const uint8_t *value, int y)
{
    int width = ui_text_width(translation_for(label), FONT_NORMAL_BLACK) + 8;
    ui_text(translation_for(label), panel_x(), y, FONT_NORMAL_BLACK, 0);
    ui_text_right(value, panel_x() + width, y, PANEL_TEXT_WIDTH - width, FONT_NORMAL_BROWN, 0);
    return y + ROW_HEIGHT;
}

static int paragraph(const uint8_t *text, int y, font_t font)
{
    return y + ui_text_lines(text, panel_x(), y, PANEL_TEXT_WIDTH, font, 0) + 4;
}

static int panel_button(const char *name, translation_key text, int y, int flags)
{
    return ui_button(name, panel_x(), y, PANEL_TEXT_WIDTH, 25, translation_for(text), flags);
}

/** @param why_not 0 if the button can be pressed */
static int panel_button_unless(const char *name, translation_key text, int y, int flags, translation_key why_not)
{
    return ui_button_unless(name, panel_x(), y, PANEL_TEXT_WIDTH, 25, translation_for(text), flags,
        why_not ? translation_for(why_not) : 0);
}

static int products(const online_slot *slot, int y)
{
    ui_text(translation_for(TR_ONLINE_PRODUCES), panel_x(), y, FONT_NORMAL_BLACK, 0);
    y += 16;
    int column = 0;
    for (int resource = RESOURCE_MIN; resource < RESOURCE_MAX; resource++) {
        if (!online_empire_slot_produces(slot, resource)) {
            continue;
        }
        if (column == 2) {
            column = 0;
            y += 28;
        }
        int x = panel_x() + column * (PANEL_TEXT_WIDTH / 2);
        ui_resource_icon(resource, x, y);
        ui_text_fit(online_text_resource(resource), x + 30, y + 8, PANEL_TEXT_WIDTH / 2 - 32, FONT_NORMAL_BLACK, 0);
        column++;
    }
    return y + 34;
}

static int city_tributes(int64_t city, int y)
{
    int num_shown = 0;
    for (int i = 0; i < cn_tribute_count() && num_shown < 3; i++) {
        cn_tribute tribute;
        if (!cn_tribute_get(i, &tribute) || (tribute.from != city && tribute.to != city)) {
            continue;
        }
        int is_payer = tribute.from == city;
        uint8_t percent[16];
        string_from_int(percent, tribute.percent, 0);
        const uint8_t *text = online_text(is_payer ? TR_ONLINE_TRIBUTE_PAYS : TR_ONLINE_TRIBUTE_GETS, percent,
            online_text_resource(tribute.resource), online_empire_city_name(is_payer ? tribute.to : tribute.from));
        y += ui_text_lines(text, panel_x(), y, PANEL_TEXT_WIDTH, FONT_NORMAL_BROWN, 0);
        num_shown++;
    }
    return num_shown ? y + 4 : y;
}

static void layout_free_place(const online_slot *slot, int y)
{
    y = row(TR_ONLINE_PLACE, translation_for(TR_ONLINE_FREE), y);
    y = row(TR_ONLINE_COAST, translation_for(slot->net.coastal ? TR_ONLINE_HAS_COAST : TR_ONLINE_NO_COAST), y) + 6;
    y = products(slot, y);
    int has_city = online_empire_first_own_city() != 0;
    if (panel_button_unless("found", TR_ONLINE_FOUND_CITY, y, 0, has_city ? TR_ONLINE_FOUND_ONLY_ONE : 0)) {
        window_online_found_city_show(slot->net.id);
        return;
    }
    paragraph(translation_for(has_city ? TR_ONLINE_FOUND_ONLY_ONE : TR_ONLINE_FOUND_HINT), y + 34, FONT_NORMAL_BLACK);
}

static void enter_city(int64_t city)
{
    if (online_session_is_open() && online_session_place() == ONLINE_PLACE_CITY && online_session_place_id() == city) {
        window_city_show();
    } else {
        online_session_enter_city(city);
    }
}

/** What whoever wins a siege finds before he comes to the walls */
static int outside_row(const online_city *city, int y)
{
    if (!city->net.outside) {
        return y;
    }
    ui_tooltip(panel_x(), y, PANEL_TEXT_WIDTH, ROW_HEIGHT, translation_for(TR_ONLINE_OUTSIDE_HELP));
    return row(TR_ONLINE_OUTSIDE, online_text(TR_ONLINE_OUTSIDE_LOADS, online_text_number(city->net.outside), 0, 0), y);
}

static int shield_and_siege_rows(const online_city *city, int y)
{
    if (city->net.shield_until > cn_server_time()) {
        y = row(TR_ONLINE_SHIELD, online_text_until(city->net.shield_until), y);
    }
    const uint8_t *hours = city->net.siege_window_minutes >= 24 * 60 ? translation_for(TR_ONLINE_ANY_HOUR) :
        online_text(TR_ONLINE_FROM_TO, online_text_clock(city->net.siege_window_start),
            online_text_clock(city->net.siege_window_start + city->net.siege_window_minutes), 0);
    return row(TR_ONLINE_SIEGE_HOURS, hours, y);
}

/** Who closes the port, or how long nobody can */
static int port_state(const online_city *city, int y)
{
    cn_blockade blockade;
    if (online_empire_find_blockade(city->net.id, &blockade)) {
        return paragraph(online_text(TR_ONLINE_PORT_CLOSED, online_empire_city_name(blockade.from),
            online_text_number(blockade.soldiers), online_text_until(blockade.ends)), y + 4, FONT_NORMAL_RED);
    }
    if (city->net.truce_until > cn_server_time()) {
        y = row(TR_ONLINE_PORT_TRUCE, online_text_until(city->net.truce_until), y);
    }
    return y;
}

/** The same button for the own port and for that of another governor. @return 1 if the panel is no longer there */
static int escort_button(const online_city *city, int y)
{
    if (!panel_button_unless("escort port", TR_ONLINE_ESCORT_PORT, y, 0,
        online_empire_first_own_port() ? 0 : TR_ONLINE_NEEDS_COAST)) {
        return 0;
    }
    window_online_army_show_fleet(city->net.id, CN_MISSION_ESCORT);
    return 1;
}

/** What its governor won in the last season */
static int title_row(const online_city *city, int y)
{
    return city->title.place ? row(TR_ONLINE_GOALS_TITLE_ROW,
        online_goals_title(city->title.ranking, city->title.place), y) : y;
}

/** Everybody may know that there are legions of others in the city */
static int allies_row(const online_city *city, int y)
{
    return city->net.allied_legions ? row(TR_ONLINE_HELP_ALLIES, online_text(TR_ONLINE_LEGIONS_SOLDIERS,
        online_text_number(city->net.allied_legions), online_text_number(city->net.allied_soldiers), 0), y) : y;
}

static const char *recall_button(int64_t march, int is_help)
{
    return ui_name(is_help ? "send home" : "recall", (int) march);
}

static void on_recall_confirmed(int is_accepted, int is_checked)
{
    if (is_accepted) {
        int request = cn_recall_march(data.march_to_recall);
        online_session_await(request, 0);
        ui_row(data.march_to_recall);
        ui_button_waits(recall_button(data.march_to_recall, data.is_help_to_send_home), request);
        ui_row(0);
    }
}

/** Those of the player come home, and those of an ally go home */
static void ask_to_recall(const cn_march *march, int is_help)
{
    static uint8_t text[ONLINE_TEXT_SIZE];
    data.march_to_recall = march->id;
    data.is_help_to_send_home = is_help;
    string_copy(online_text(TR_ONLINE_RECALL_TEXT, online_empire_city_name(march->from),
        online_empire_city_name(march->to), 0), text, ONLINE_TEXT_SIZE);
    window_popup_dialog_show_confirmation(translation_for(is_help ? TR_ONLINE_HELP_SEND_HOME_QUESTION :
        TR_ONLINE_RECALL_QUESTION), text, 0, on_recall_confirmed);
}

static int is_helper(const cn_march *march, int64_t city)
{
    return march->to == city && march->state != CN_MARCH_MOBILIZING && is_for_player(march);
}

/** Who defends the city with its governor, who can send them home. @return 0 if the panel is no longer there */
static int layout_helpers(int64_t city, int y)
{
    cn_march march;
    int count = 0;
    for (int i = 0; i < cn_march_count(); i++) {
        count += cn_march_get(i, &march) && is_helper(&march, city);
    }
    // the buttons below have to fit in the screen too
    int most = (screen_height() - y - HEIGHT_BELOW_HELPERS) / HELPER_HEIGHT;
    most = most < 1 ? 1 : most;
    int num_shown = 0;
    for (int i = 0; i < cn_march_count() && num_shown < most; i++) {
        if (!cn_march_get(i, &march) || !is_helper(&march, city)) {
            continue;
        }
        int width = PANEL_TEXT_WIDTH - SEND_HOME_WIDTH - 4;
        ui_text_fit(online_empire_city_name(march.from), panel_x(), y + 3, width, FONT_NORMAL_BROWN, 0);
        ui_text_fit(online_text(march.state == CN_MARCH_MARCHING ? TR_ONLINE_HELP_SOON : TR_ONLINE_HELP_NOW,
            online_text_number(march.soldiers), online_text_until_short(march.arrives), 0), panel_x(), y + 17,
            width, FONT_NORMAL_BLACK, 0);
        ui_row(march.id);
        int is_clicked = march.state != CN_MARCH_FIGHTING && ui_button(recall_button(march.id, 1),
            panel_x() + width + 4, y + 3, SEND_HOME_WIDTH, 25, translation_for(TR_ONLINE_HELP_SEND_HOME), 0);
        ui_row(0);
        if (is_clicked) {
            ask_to_recall(&march, 1);
            return 0;
        }
        y += HELPER_HEIGHT;
        num_shown++;
    }
    if (count > num_shown) {
        ui_text_fit(online_text(TR_ONLINE_HELP_MORE, online_text_number(count - num_shown),
            translation_for(TR_ONLINE_TAB_MOVEMENTS), 0), panel_x(), y + 3, PANEL_TEXT_WIDTH,
            FONT_NORMAL_BLACK, 0);
        y += ROW_HEIGHT;
    }
    return y;
}

static void layout_own_city(const online_city *city, const online_slot *slot, int y)
{
    y = title_row(city, y);
    y = row(TR_ONLINE_POPULATION, online_text_number(city->net.population), y);
    y = outside_row(city, y);
    y = shield_and_siege_rows(city, y);
    y = port_state(city, y);
    if (city->net.escrow) {
        y = row(TR_ONLINE_ESCROW, online_text_number(city->net.escrow), y);
    }
    int num_legions;
    const online_legion *legions = online_empire_legions(city->net.id, &num_legions);
    if (num_legions >= 0) {
        int soldiers = 0;
        for (int i = 0; i < num_legions; i++) {
            soldiers += legions[i].sim.alive;
        }
        y = row(TR_ONLINE_LEGIONS, online_text(TR_ONLINE_LEGIONS_SOLDIERS, online_text_number(num_legions),
            online_text_number(soldiers), 0), y);
    }
    y = layout_helpers(city->net.id, allies_row(city, y));
    if (!y) {
        return;
    }
    y = products(slot, y + 6);
    y = city_tributes(city->net.id, y);
    if (city->battle) {
        y = paragraph(translation_for(TR_ONLINE_CITY_BESIEGED), y, FONT_NORMAL_RED);
        if (panel_button("defend", TR_ONLINE_COMMAND_DEFENCE, y, UI_IMPORTANT)) {
            online_session_enter_battle(city->battle);
            return;
        }
        y += 31;
    } else {
        int is_here = online_session_place() == ONLINE_PLACE_CITY && online_session_place_id() == city->net.id;
        if (panel_button("enter", is_here ? TR_ONLINE_BACK_TO_CITY : TR_ONLINE_ENTER_CITY, y, 0)) {
            enter_city(city->net.id);
            return;
        }
        y += 31;
    }
    if (panel_button("siege window", TR_ONLINE_CHANGE_SIEGE_HOURS, y, 0)) {
        window_online_siege_window_show(city->net.id);
        return;
    }
    if (slot->net.coastal) {
        escort_button(city, y + 31);
    }
}

/** What the player can do with whoever governs the city. @return 1 if the panel is no longer there */
static int layout_dealings(const cn_governor *governor, int64_t city, int y)
{
    switch (window_online_governor_buttons(governor, city, panel_x(), y, PANEL_TEXT_WIDTH)) {
        case ONLINE_GOVERNOR_WRITE:
            window_online_talk_choose(governor->account);
            data.is_chat_open = 1;
            return 0;
        case ONLINE_GOVERNOR_ELSEWHERE:
            ui_release_keyboard();
            return 1;
        default:
            return 0;
    }
}

/** Everybody may know what waits behind the walls of a city that the server governs */
static int garrison_rows(const online_city *city, int y)
{
    y = row(TR_ONLINE_NEIGHBOUR_STRENGTH, online_text_number(city->net.neighbour), y);
    cn_garrison garrison;
    if (!cn_garrison_get(city->net.neighbour, &garrison)) {
        return y;
    }
    y = row(TR_ONLINE_LEGIONS, online_text(TR_ONLINE_LEGIONS_SOLDIERS,
        online_text_number(garrison.legions), online_text_number(garrison.soldiers), 0), y);
    y = row(TR_ONLINE_NEIGHBOUR_WALLS, garrison.has_walls ? online_text(TR_ONLINE_NEIGHBOUR_TOWERS,
        online_text_number(garrison.towers), 0, 0) : translation_for(TR_ONLINE_NEIGHBOUR_NO_WALLS), y);
    cn_loot_left left;
    if (cn_loot_left_get(city->net.id, &left)) {
        return row(TR_ONLINE_NEIGHBOUR_LOOT, online_text(TR_ONLINE_NEIGHBOUR_LOOT_LEFT, online_text_number(left.loot),
            online_text_number(left.whole), 0), y);
    }
    return row(TR_ONLINE_NEIGHBOUR_LOOT, online_text(TR_ONLINE_NEIGHBOUR_LOOT_WORTH,
        online_text_number(garrison.loot), 0, 0), y);
}

/** For the city of an ally. @return 1 if the panel is no longer there */
static int help_button(const online_city *city, int y)
{
    if (!panel_button_unless("reinforce", TR_ONLINE_HELP_REINFORCE, y, 0,
        online_empire_first_own_city() ? 0 : TR_ONLINE_NEEDS_CITY)) {
        return 0;
    }
    window_online_army_show_help(city->net.id);
    return 1;
}

static void layout_foreign_siege(const online_city *city, int is_ally, int y)
{
    cn_battle battle;
    int my_faction = online_empire_find_battle(city->battle, &battle) ? battle.my_faction : SIM_FACTION_NONE;
    if (my_faction == SIM_FACTION_ATTACKER) {
        if (panel_button("attack", TR_ONLINE_COMMAND_ATTACK, y, UI_IMPORTANT)) {
            online_session_enter_battle(city->battle);
        }
        return;
    }
    y = paragraph(translation_for(TR_ONLINE_CITY_BESIEGED), y, FONT_NORMAL_RED);
    if (my_faction == SIM_FACTION_ALLY) {
        if (panel_button("watch battle", TR_ONLINE_HELP_WATCH, y, UI_IMPORTANT)) {
            online_session_enter_battle(city->battle);
            return;
        }
        y += 31;
    }
    if (is_ally) {
        help_button(city, y);
    }
}

static void layout_foreign_city(const online_city *city, const online_slot *slot, int y)
{
    cn_governor governor;
    int is_known = !city->net.neighbour && cn_governor_of_city(city->net.id, &governor);
    int has_peace = is_known && governor.peace != CN_PEACE_NONE;
    int is_ally = is_known && governor.peace == CN_PEACE_ALLIED;
    if (city->net.neighbour) {
        y = garrison_rows(city, y);
    } else {
        y = row(TR_ONLINE_GOVERNOR, city->owner, y);
        y = title_row(city, y);
        y = row(TR_ONLINE_GOVERNOR_IS, translation_for(city->net.online ? TR_ONLINE_PRESENT : TR_ONLINE_ABSENT), y);
        if (is_known && governor.alliance) {
            y = row(TR_ONLINE_ALLIANCE, online_text_from_utf8(governor.alliance_name), y);
        }
        if (has_peace) {
            y = row(TR_ONLINE_BETWEEN_YOU, window_online_governor_peace(&governor), y);
        }
        y = row(TR_ONLINE_POPULATION, online_text_number(city->net.population), y);
        y = outside_row(city, y);
        y = allies_row(city, y);
    }
    y = shield_and_siege_rows(city, y);
    y = port_state(city, y);
    y = products(slot, y + 6);
    y = city_tributes(city->net.id, y);
    if (is_known) {
        if (layout_dealings(&governor, city->net.id, y)) {
            return;
        }
        y += WINDOW_ONLINE_GOVERNOR_HEIGHT + 4;
    }
    if (city->battle) {
        layout_foreign_siege(city, is_ally, y);
        return;
    }
    int has_shield = city->net.shield_until > cn_server_time();
    int has_city = online_empire_first_own_city() != 0;
    translation_key why_not = has_peace ? TR_ONLINE_PEACE_NO_WAR : has_shield ? TR_ONLINE_SHIELD_EXPLANATION :
        !has_city ? TR_ONLINE_NEEDS_CITY : 0;
    if (is_ally) {
        if (help_button(city, y)) {
            return;
        }
    } else if (panel_button_unless("send army", TR_ONLINE_SEND_ARMY, y, UI_IMPORTANT, why_not)) {
        window_online_army_show(city->net.id);
        return;
    }
    y += 31;
    if (slot->net.coastal && !city->net.neighbour) {
        cn_blockade blockade;
        int is_mine = online_empire_find_blockade(city->net.id, &blockade) && is_own_city(blockade.from);
        if (!why_not) {
            why_not = !online_empire_first_own_port() ? TR_ONLINE_NEEDS_COAST : is_mine ? TR_ONLINE_PORT_CLOSED_BY_YOU :
                city->net.truce_until > cn_server_time() ? TR_ONLINE_REPLY_TRUCE : 0;
        }
        if (panel_button_unless("close port", TR_ONLINE_CLOSE_PORT, y, UI_IMPORTANT, why_not)) {
            window_online_army_show_fleet(city->net.id, CN_MISSION_BLOCKADE);
            return;
        }
        y += 31;
        if (escort_button(city, y)) {
            return;
        }
        y += 31;
    }
    y += 3;
    if (has_peace) {
        online_help help = online_empire_help_between(city->net.id);
        paragraph(help.mine ? online_text(TR_ONLINE_HELP_MINE, online_text_number(help.mine), 0, 0) :
            translation_for(is_ally ? TR_ONLINE_HELP_HINT : TR_ONLINE_PEACE_NO_WAR), y, FONT_NORMAL_BLACK);
    } else if (has_shield) {
        paragraph(translation_for(TR_ONLINE_SHIELD_EXPLANATION), y, FONT_NORMAL_BLACK);
    } else if (!has_city) {
        paragraph(translation_for(TR_ONLINE_NEEDS_CITY), y, FONT_NORMAL_BLACK);
    } else if (city->net.neighbour) {
        paragraph(translation_for(TR_ONLINE_NEIGHBOUR_HELP), y, FONT_NORMAL_BLACK);
    } else if (slot->net.coastal && !online_empire_first_own_port()) {
        paragraph(translation_for(TR_ONLINE_NEEDS_COAST), y, FONT_NORMAL_BLACK);
    }
}

static void layout_welcome(int y)
{
    const online_city *own = online_empire_first_own_city();
    if (own) {
        int num_own = 0;
        for (int i = 0; i < online_empire_city_count(); i++) {
            const online_city *city = online_empire_city(i);
            if (!city->net.mine) {
                continue;
            }
            ui_text_fit(city->name, panel_x(), y, PANEL_TEXT_WIDTH, FONT_LARGE_BLACK, 0);
            y += 28;
            if (city->battle) {
                y = paragraph(translation_for(TR_ONLINE_CITY_BESIEGED), y, FONT_NORMAL_RED);
            }
            if (ui_button(ui_name("see city", num_own++), panel_x(), y, PANEL_TEXT_WIDTH, 25,
                translation_for(TR_ONLINE_SEE_ON_MAP), 0)) {
                const online_slot *slot = online_empire_slot(city->slot_index);
                if (slot) {
                    data.selected_slot = slot->net.id;
                    go_to(slot->map_x, slot->map_y);
                }
                return;
            }
            y += 38;
        }
        paragraph(translation_for(TR_ONLINE_EMPIRE_HELP), y, FONT_NORMAL_BLACK);
    } else {
        ui_text_fit(translation_for(TR_ONLINE_WELCOME), panel_x(), y, PANEL_TEXT_WIDTH, FONT_LARGE_BLACK, 0);
        paragraph(translation_for(TR_ONLINE_WELCOME_HELP), y + 34, FONT_NORMAL_BLACK);
    }
}

static void layout_place_tab(int y)
{
    const online_slot *slot = find_slot(data.selected_slot);
    if (!slot) {
        layout_welcome(y);
        return;
    }
    const online_city *city = online_empire_city(slot->city_index);
    ui_text_fit(city ? city->name : slot->name, panel_x(), y, PANEL_TEXT_WIDTH, FONT_LARGE_BLACK, 0);
    y += 26;
    // a city that the server governs has the name of its place, and so do those whose founder kept it
    if (city && (city->net.neighbour || !string_equals(city->name, slot->name))) {
        ui_text_fit(city->net.neighbour ? translation_for(TR_ONLINE_NEIGHBOUR) : slot->name, panel_x(), y,
            PANEL_TEXT_WIDTH, FONT_NORMAL_BROWN, 0);
        y += ROW_HEIGHT;
    }
    y += 4;
    if (!city) {
        layout_free_place(slot, y);
    } else if (city->net.mine) {
        layout_own_city(city, slot, y);
    } else {
        layout_foreign_city(city, slot, y);
    }
}

static int march_priority(const cn_march *march)
{
    return is_against_player(march) ? 0 : march->mine || is_for_player(march) ? 1 : 2;
}

static const uint8_t *purpose_of(const cn_march *march)
{
    const uint8_t *soldiers = online_text_number(march->soldiers);
    switch (march->mission) {
        case CN_MISSION_BLOCKADE:
            return march->soldiers > 0 ? online_text(TR_ONLINE_SOLDIERS_CLOSE_PORT, soldiers, 0, 0) :
                translation_for(TR_ONLINE_CLOSE_PORT);
        case CN_MISSION_ESCORT:
            return march->soldiers > 0 ? online_text(TR_ONLINE_SOLDIERS_ESCORT, soldiers, 0, 0) :
                translation_for(TR_ONLINE_ESCORT_PORT);
        case CN_MISSION_REINFORCE:
            return march->soldiers > 0 ? online_text(TR_ONLINE_HELP_SOLDIERS, soldiers, 0, 0) :
                translation_for(TR_ONLINE_HELP_PURPOSE);
        default:
            break;
    }
    if (march->soldiers > 0) {
        return online_text(march->demand ? TR_ONLINE_SOLDIERS_DEMAND : TR_ONLINE_SOLDIERS_LOOT, soldiers,
            online_text_resource(march->demand), 0);
    }
    return march->demand ? online_text(TR_ONLINE_MARCH_FOR, online_text_resource(march->demand), 0, 0) :
        translation_for(TR_ONLINE_MARCH_FOR_LOOT);
}

static void layout_march(const cn_march *march, int y)
{
    static const translation_key states[] = {
        TR_ONLINE_MARCH_MOBILIZING, TR_ONLINE_MARCH_MARCHING, TR_ONLINE_MARCH_WAITING, TR_ONLINE_MARCH_FIGHTING,
        TR_ONLINE_MARCH_RETURNING, TR_ONLINE_FLEET_STATIONED, TR_ONLINE_HELP_CAMPED
    };
    int x = panel_x() + 6;
    int width = PANEL_TEXT_WIDTH - 40;
    ui_text_fit(purpose_of(march), x, y + 22, width, FONT_NORMAL_PLAIN, UI_COLOR_DIM);
    font_t font = march->mine ? FONT_NORMAL_WHITE : FONT_NORMAL_PLAIN;
    int is_for_me = is_for_player(march);
    color_t color = is_against_player(march) ? UI_COLOR_ALERT : march->mine ? 0 :
        is_for_me ? UI_COLOR_NEIGHBOUR : UI_COLOR_DIM;
    ui_text_fit(online_text(TR_ONLINE_ROUTE, online_empire_city_name(march->from), online_empire_city_name(march->to),
        0),
        x, y + 6, width, font, color);
    int can_recall = march->mine && (march->state == CN_MARCH_MOBILIZING || march->state == CN_MARCH_MARCHING ||
        march->state == CN_MARCH_WAITING || march->state == CN_MARCH_STATIONED || march->state == CN_MARCH_CAMPED);
    int can_send_home = !can_recall && is_for_me &&
        (march->state == CN_MARCH_MARCHING || march->state == CN_MARCH_CAMPED);
    // until all the soldiers are out of the city nobody knows when they arrive, nor how many they are
    int is_in_port = march->state == CN_MARCH_STATIONED;
    int has_time = march->state == CN_MARCH_MARCHING || march->state == CN_MARCH_RETURNING || is_in_port;
    int is_fleet_waiting = march->state == CN_MARCH_WAITING && march->mission != CN_MISSION_SIEGE;
    const uint8_t *state = translation_for(is_fleet_waiting ? TR_ONLINE_FLEET_WAITING :
        states[march->state >= 0 && march->state <= CN_MARCH_CAMPED ? march->state : 0]);
    int button_width = can_recall ? 80 : can_send_home ? SEND_HOME_WIDTH : 0;
    // hours in a port, and a button leaves no space for minutes with seconds
    int is_short = button_width && march->arrives - cn_server_time() > 60000;
    const uint8_t *time = is_in_port ? online_text_until_short(march->until) :
        is_short ? online_text_until_short(march->arrives) : online_text_until(march->arrives);
    ui_text_fit(has_time ? online_text(TR_ONLINE_STATE_TIME, state, time, 0) : state, x, y + 40,
        button_width ? width - button_width - 4 : width, FONT_NORMAL_PLAIN, UI_COLOR_DIM);
    ui_row(march->id);
    if (button_width && ui_button(recall_button(march->id, can_send_home), x + width - button_width + 2, y + 35,
        button_width, 24, translation_for(can_recall ? TR_ONLINE_RECALL : TR_ONLINE_HELP_SEND_HOME), UI_FILLED)) {
        ask_to_recall(march, can_send_home);
    }
    ui_row(0);
}

static void layout_movements_tab(int y)
{
    int height = (screen_height() - y - 14) / 16 * 16;
    ui_inner_panel(panel_x() - 2, y, (PANEL_TEXT_WIDTH + 4) / 16, height / 16);
    const int row_height = 63;
    int count = cn_march_count() + cn_shipment_count();
    if (!count) {
        ui_text_lines(translation_for(TR_ONLINE_NO_MOVEMENTS), panel_x() + 8, y + 12, PANEL_TEXT_WIDTH - 20,
            FONT_NORMAL_WHITE, 0);
        return;
    }
    int list_height = height - 12;
    int first = ui_list_begin(&data.movements, panel_x(), y + 6, PANEL_TEXT_WIDTH, list_height, row_height, count);
    int visible = ui_list_visible_rows(list_height, row_height);
    int index = 0;
    for (int priority = 0; priority < 3; priority++) {
        for (int i = 0; i < cn_march_count(); i++) {
            cn_march march;
            if (!cn_march_get(i, &march) || march_priority(&march) != priority) {
                continue;
            }
            if (index >= first && index < first + visible) {
                layout_march(&march, y + 6 + (index - first) * row_height);
            }
            index++;
        }
    }
    for (int i = 0; i < cn_shipment_count(); i++, index++) {
        cn_shipment shipment;
        if (index < first || index >= first + visible || !cn_shipment_get(i, &shipment)) {
            continue;
        }
        int row_y = y + 6 + (index - first) * row_height;
        ui_resource_icon(shipment.resource, panel_x() + 4, row_y + 10);
        ui_text_fit(online_text(TR_ONLINE_ROUTE, online_empire_city_name(shipment.from),
            online_empire_city_name(shipment.to), 0), panel_x() + 36, row_y + 6, PANEL_TEXT_WIDTH - 70,
            FONT_NORMAL_WHITE, 0);
        ui_text_fit(online_text(shipment.held_until ? TR_ONLINE_SHIPMENT_HELD : TR_ONLINE_SHIPMENT_TIME,
            online_text_number(shipment.quantity), online_text_resource(shipment.resource),
            online_text_until_short(shipment.arrives)), panel_x() + 36, row_y + 24, PANEL_TEXT_WIDTH - 70,
            FONT_NORMAL_PLAIN, shipment.held_until ? UI_COLOR_ALERT : UI_COLOR_DIM);
    }
}

static void layout_tributes_tab(int y)
{
    int height = (screen_height() - y - 14) / 16 * 16;
    ui_inner_panel(panel_x() - 2, y, (PANEL_TEXT_WIDTH + 4) / 16, height / 16);
    int count = cn_tribute_count();
    if (!count) {
        ui_text_lines(translation_for(TR_ONLINE_NO_TRIBUTES), panel_x() + 8, y + 12, PANEL_TEXT_WIDTH - 20,
            FONT_NORMAL_WHITE, 0);
        return;
    }
    const int row_height = 60;
    int list_height = height - 12;
    int first = ui_list_begin(&data.tributes, panel_x(), y + 6, PANEL_TEXT_WIDTH, list_height, row_height, count);
    int visible = ui_list_visible_rows(list_height, row_height);
    int index = 0;
    for (int pass = 0; pass < 3; pass++) {
        for (int i = 0; i < count; i++) {
            cn_tribute tribute;
            if (!cn_tribute_get(i, &tribute)) {
                continue;
            }
            int is_payer = is_own_city(tribute.from);
            int kind = is_payer ? 0 : is_own_city(tribute.to) ? 1 : 2;
            if (kind != pass) {
                continue;
            }
            int row_y = y + 6 + (index - first) * row_height;
            if (index++ < first || index > first + visible) {
                continue;
            }
            static const translation_key titles[] = { TR_ONLINE_YOU_PAY, TR_ONLINE_YOU_RECEIVE, TR_ONLINE_OTHERS };
            ui_resource_icon(tribute.resource, panel_x() + 4, row_y + 12);
            ui_text_fit(online_text(titles[kind], online_text_number(tribute.percent),
                online_text_resource(tribute.resource), 0), panel_x() + 36, row_y + 6, PANEL_TEXT_WIDTH - 70,
                kind == 0 ? FONT_NORMAL_PLAIN : FONT_NORMAL_WHITE, kind == 0 ? UI_COLOR_ALERT : 0);
            ui_text_fit(online_text(TR_ONLINE_ROUTE, online_empire_city_name(tribute.from),
                online_empire_city_name(tribute.to), 0), panel_x() + 36, row_y + 22, PANEL_TEXT_WIDTH - 70,
                FONT_NORMAL_PLAIN, UI_COLOR_DIM);
            ui_text_fit(online_text(TR_ONLINE_TRIBUTE_YEARS, online_text_number((tribute.months + 11) / 12), 0, 0),
                panel_x() + 36, row_y + 38, PANEL_TEXT_WIDTH - 70, FONT_NORMAL_PLAIN, UI_COLOR_DIM);
            ui_tooltip(panel_x(), row_y, PANEL_TEXT_WIDTH - 34, row_height, translation_for(TR_ONLINE_TRIBUTE_TERM));
        }
    }
}

/* ---- The other parts of the screen ---- */

static int64_t city_for_market(void)
{
    if (online_session_place() == ONLINE_PLACE_CITY) {
        return online_session_place_id();
    }
    const online_slot *slot = find_slot(data.selected_slot);
    const online_city *city = slot ? online_empire_city(slot->city_index) : 0;
    if (!city || !city->net.mine) {
        city = online_empire_first_own_city();
    }
    return city ? city->net.id : 0;
}

static void on_leave_confirmed(int is_accepted, int is_checked)
{
    if (is_accepted) {
        ui_release_keyboard();
        online_session_disconnect();
        window_online_connect_show();
    }
}

static void go_back(void)
{
    ui_release_keyboard();
    if (online_session_is_open() && online_session_place() == ONLINE_PLACE_CITY) {
        window_city_show();
    } else {
        window_popup_dialog_show_confirmation(translation_for(TR_ONLINE_LEAVE_EMPIRE_QUESTION), 0, 0,
            on_leave_confirmed);
    }
}

static void layout_bar(void)
{
    if (ui_is_drawing()) {
        large_label_draw_bg(0, 0, screen_width(), BAR_HEIGHT);
        graphics_draw_line(0, screen_width(), BAR_HEIGHT - 1, BAR_HEIGHT - 1, COLOR_BLACK);
    }
    int is_in_city = online_session_is_open() && online_session_place() == ONLINE_PLACE_CITY;
    int x = screen_width() - 8;
    x -= 150;
    if (ui_button("leave", x, 7, 150, 26, translation_for(is_in_city ? TR_ONLINE_BACK_TO_CITY : TR_ONLINE_DISCONNECT),
        0)) {
        go_back();
        return;
    }
    x -= 118;
    if (ui_button("market", x, 7, 110, 26, translation_for(TR_ONLINE_MARKET), 0)) {
        ui_release_keyboard();
        window_online_market_show(city_for_market());
        return;
    }
    x -= 148;
    if (ui_button("goals", x, 7, 140, 26, translation_for(TR_ONLINE_GOALS), 0)) {
        ui_release_keyboard();
        window_online_goals_show();
        return;
    }
    x -= 138;
    if (ui_button("diplomacy", x, 7, 130, 26, online_society_title(), online_society_attention() ? UI_NEWS : 0)) {
        ui_release_keyboard();
        window_online_diplomacy_show();
        return;
    }
    const uint8_t *server = online_text_from_utf8(cn_server_name());
    int is_large = ui_text_width(server, FONT_LARGE_BLACK) <= x - 24;
    if (is_large || x > MIN_NAME_WIDTH) {
        ui_text_fit(server, 14, is_large ? 9 : 14, x - 24, is_large ? FONT_LARGE_BLACK : FONT_NORMAL_BLACK, 0);
    }
    ui_block_mouse(0, 0, screen_width(), BAR_HEIGHT);
}

static void layout_filter(void)
{
    static const int resources[] = {
        RESOURCE_WHEAT, RESOURCE_VEGETABLES, RESOURCE_FRUIT, RESOURCE_MEAT, RESOURCE_FISH, RESOURCE_CLAY,
        RESOURCE_TIMBER, RESOURCE_OLIVES, RESOURCE_VINES, RESOURCE_SAND, RESOURCE_STONE, RESOURCE_IRON,
        RESOURCE_MARBLE, RESOURCE_GOLD
    };
    const int count = sizeof(resources) / sizeof(resources[0]);
    const int size = 28;
    int x = data.width - count * size - 4;
    int y = BAR_HEIGHT;
    if (ui_is_drawing()) {
        graphics_fill_rect(0, y, data.width, FILTER_HEIGHT, 0xff3f3424);
        graphics_draw_line(0, data.width, y + FILTER_HEIGHT - 1, y + FILTER_HEIGHT - 1, COLOR_BLACK);
    }
    const uint8_t *title = data.resource ?
        online_text(TR_ONLINE_PRODUCERS_OF, online_text_resource(data.resource), 0, 0) :
        translation_for(TR_ONLINE_WHO_PRODUCES);
    if (ui_text_width(title, FONT_NORMAL_WHITE) > x - 12) {
        title = data.resource ? online_text_resource(data.resource) : translation_for(TR_ONLINE_WHO_HAS);
    }
    // on the smallest screens the hints of the goods have to do
    if (ui_text_width(title, FONT_NORMAL_WHITE) <= x - 12) {
        ui_text(title, 8, y + 10, FONT_NORMAL_WHITE, 0);
    }
    ui_group(x, y, count * size, size);
    for (int i = 0; i < count; i++) {
        int left = x + i * size;
        int top = y + 1;
        int state = ui_area(ui_name("filter", resources[i]), left, top, size, size);
        if (data.resource == resources[i]) {
            ui_mark_selected();
        }
        if (ui_is_drawing()) {
            if (data.resource == resources[i]) {
                graphics_tint_rect(left + 1, top + 1, size - 2, size - 2, COLOR_FONT_YELLOW, 90);
                graphics_draw_rect(left + 1, top + 1, size - 2, size - 2, COLOR_FONT_YELLOW);
            } else if (state & UI_HOVERED) {
                graphics_draw_rect(left + 1, top + 1, size - 2, size - 2, COLOR_WHITE);
            }
        } else if (state & UI_CLICKED) {
            data.resource = data.resource == resources[i] ? 0 : resources[i];
        }
        ui_resource_icon(resources[i], left + 1, top + 1);
        ui_tooltip(left, top, size, size, online_text_resource(resources[i]));
    }
    ui_block_mouse(0, y, data.width, FILTER_HEIGHT);
}

/** Only if the realm has something to say */
static void layout_panels_button(int x, int y)
{
    if (!online_panels_count()) {
        return;
    }
    int unread = online_panels_unread();
    const uint8_t *text = unread ? online_text(TR_ONLINE_PANELS_UNREAD, online_text_number(unread), 0, 0) :
        translation_for(TR_ONLINE_PANELS);
    int width = ui_text_width(text, FONT_NORMAL_BLACK) + 24;
    if (ui_is_drawing()) {
        large_label_draw_bg(x, y, width, 26);
    }
    if (ui_button("panels", x, y, width, 26, text, unread ? UI_NEWS : 0)) {
        ui_release_keyboard();
        window_online_panel_show();
    }
}

static void layout_chat(void)
{
    int width = data.width - 16 < CHAT_MAX_WIDTH ? data.width - 16 : CHAT_MAX_WIDTH;
    int x = 8;
    if (!data.is_chat_open) {
        int y = screen_height() - 34;
        int unread = window_online_talk_unread();
        const uint8_t *text = unread ? online_text(TR_ONLINE_CHAT_UNREAD, online_text_number(unread), 0, 0) :
            translation_for(TR_ONLINE_CHAT);
        if (ui_is_drawing()) {
            large_label_draw_bg(x, y, 130, 26);
        }
        if (ui_button("open chat", x, y, 130, 26, text, unread ? UI_NEWS : 0)) {
            data.is_chat_open = 1;
        }
        layout_panels_button(x + 138, y);
        return;
    }
    int y = screen_height() - CHAT_HEIGHT - 8;
    ui_glass(x, y, width, CHAT_HEIGHT);
    ui_glass(x, y, width, CHAT_HEIGHT);
    if (ui_button("close chat", x + width - 30, y + 6, 24, 24, string_from_ascii("x"), UI_FILLED)) {
        data.is_chat_open = 0;
        ui_release_keyboard();
        return;
    }
    window_online_talk_layout(x + 6, y + 6, width - 12, CHAT_HEIGHT - 12, 32);
    ui_block_mouse(x, y, width, CHAT_HEIGHT);
}

static void layout_panel(void)
{
    int x = screen_width() - PANEL_WIDTH;
    int blocks = (screen_height() - BAR_HEIGHT + 15) / 16;
    ui_panel(x, BAR_HEIGHT, PANEL_BLOCKS, blocks);
    static const translation_key names[] = { TR_ONLINE_TAB_PLACE, TR_ONLINE_TAB_MOVEMENTS, TR_ONLINE_TAB_TRIBUTES };
    static const char *tabs[] = { "tab place", "tab movements", "tab tributes" };
    int width = (PANEL_TEXT_WIDTH - 8) / 3;
    ui_group(panel_x(), BAR_HEIGHT + 12, PANEL_TEXT_WIDTH, 25);
    for (int i = 0; i < 3; i++) {
        if (ui_button(tabs[i], panel_x() + i * (width + 4), BAR_HEIGHT + 12, width, 25, translation_for(names[i]),
            data.tab == (panel_tab) i ? UI_SELECTED : 0)) {
            data.tab = (panel_tab) i;
        }
    }
    int y = BAR_HEIGHT + 48;
    if (data.tab == TAB_PLACE) {
        layout_place_tab(y);
    } else if (data.tab == TAB_MOVEMENTS) {
        layout_movements_tab(y);
    } else {
        layout_tributes_tab(y);
    }
    ui_block_mouse(x, BAR_HEIGHT, PANEL_WIDTH, screen_height());
}

static void layout_entering(void)
{
    int width = 26 * 16;
    int x = (data.width - width) / 2;
    int y = screen_height() / 2 - 60;
    ui_panel(x, y, 26, 7);
    int is_battle = online_session_place() == ONLINE_PLACE_BATTLE;
    ui_text_centered(translation_for(is_battle ? TR_ONLINE_ENTERING_BATTLE : TR_ONLINE_ENTERING_CITY), x, y + 26, width,
        FONT_NORMAL_BLACK, 0);
    if (ui_button("cancel entering", x + (width - 140) / 2, y + 64, 140, 26, translation_for(TR_ONLINE_CANCEL), 0)) {
        online_session_leave();
    }
    ui_block_mouse(0, 0, screen_width(), screen_height());
}

/** Everybody reads who built it */
static const uint8_t *work_tooltip(void)
{
    const uint8_t *text = 0;
    const uint8_t *builders = 0;
    cn_work work;
    cn_monument monument;
    if (data.hovered_work == CURRENT_WORK && cn_work_get(&work)) {
        const uint8_t *name = online_works_name(work.kind, work.place);
        text = online_works_is_ready(&work) ? online_text(TR_ONLINE_WORK_TOOLTIP_READY, name, 0, 0) :
            online_text(TR_ONLINE_WORK_TOOLTIP, name, online_works_stage(work.kind, work.stage, work.stages), 0);
        builders = online_works_first_builders();
    } else if (data.hovered_work >= 0 && cn_monument_get(data.hovered_work, &monument)) {
        text = online_text(TR_ONLINE_WORK_TOOLTIP_MONUMENT, online_works_name(monument.kind, monument.place),
            online_text_number(monument.season), online_text(TR_ONLINE_WORK_STAGES_DONE,
            online_text_number(monument.stages_done), online_text_number(monument.stages), 0));
        builders = online_works_monument_builders(&monument);
    }
    return builders ? online_text(TR_ONLINE_WORK_SENTENCES, text, builders, 0) : text;
}

static void layout_tooltip(void)
{
    const online_slot *slot = find_slot(data.hovered_slot);
    if (!slot) {
        const uint8_t *work = work_tooltip();
        if (work) {
            ui_tooltip(ui_mouse()->x, ui_mouse()->y, 1, 1, work);
        }
        return;
    }
    const online_city *city = online_empire_city(slot->city_index);
    const uint8_t *text;
    cn_blockade blockade;
    if (city && online_empire_find_blockade(city->net.id, &blockade)) {
        text = online_text(TR_ONLINE_TOOLTIP_CLOSED, city->name, online_empire_city_name(blockade.from),
            online_text_until(blockade.ends));
    } else if (!city) {
        text = online_text(TR_ONLINE_TOOLTIP_FREE, slot->name, 0, 0);
    } else if (city->net.mine) {
        text = online_text(TR_ONLINE_TOOLTIP_OWN, city->name, online_text_number(city->net.population), 0);
    } else if (city->net.neighbour) {
        text = online_text(TR_ONLINE_NEIGHBOUR_TOOLTIP, city->name, online_text_number(city->net.neighbour), 0);
    } else {
        const uint8_t *owner = city->title.place ? online_text(TR_ONLINE_GOALS_GOVERNOR_TITLE, city->owner,
            online_goals_title(city->title.ranking, city->title.place), 0) : city->owner;
        text = online_text(TR_ONLINE_TOOLTIP_CITY, city->name, owner, online_text_number(city->net.population));
    }
    if (city && city->net.outside) {
        text = online_text(TR_ONLINE_WORK_SENTENCES, text,
            online_text(TR_ONLINE_TOOLTIP_OUTSIDE, online_text_number(city->net.outside), 0, 0), 0);
    }
    const mouse *m = ui_mouse();
    ui_tooltip(m->x, m->y, 1, 1, text);
}

static void layout(void)
{
    if (ui_is_drawing()) {
        keep_map_in_place();
        draw_map();
    }
    if (online_session_is_entering()) {
        if (ui_is_drawing()) {
            layout_filter();
            layout_bar();
            layout_panel();
        }
        layout_entering();
        window_online_notices_layout(8, MAP_TOP + 8, data.width - 16);
        return;
    }
    // in the order in which who has no mouse needs them
    layout_map_keys();
    layout_panel();
    if (window_get_id() == WINDOW_ONLINE_EMPIRE || ui_is_drawing()) {
        layout_chat();
        layout_filter();
        layout_bar();
    }
    window_online_notices_layout(8, MAP_TOP + 8, data.width - 16);
    layout_tooltip();
}

static void draw_background(void)
{
    ui_draw(layout);
}

static void draw_foreground(void)
{
    window_request_refresh();
}

static void handle_input(const mouse *m, const hotkeys *h)
{
    ui_handle_input(layout, m, h);
    if (!window_is(WINDOW_ONLINE_EMPIRE) || online_session_is_entering()) {
        return;
    }
    handle_map_input(m, h);
    if (h->close_pressed) {
        if (ui_has_keyboard()) {
            ui_release_keyboard();
        } else {
            go_back();
        }
    } else if (m->right.went_up && !ui_input_was_used()) {
        data.selected_slot = 0;
    }
    if (h->show_empire_map && !ui_has_keyboard() && online_session_is_open()) {
        go_back();
    }
}

void window_online_empire_forget(void)
{
    data.is_ready = 0;
    window_online_talk_forget();
}

void window_online_empire_show(void)
{
    load_images();
    scroll_stop();
    if (!data.is_ready) {
        data.is_ready = 1;
        data.zoom = 1;
        const online_city *own = online_empire_first_own_city();
        const online_slot *slot = own ? online_empire_slot(own->slot_index) : 0;
        data.selected_slot = slot ? slot->net.id : 0;
        data.tab = TAB_PLACE;
        go_to(slot ? slot->map_x : ROME_X, slot ? slot->map_y : ROME_Y);
    }
    data.is_dragging = 0;
    data.hovered_work = NO_WORK;
    window_type window = {
        WINDOW_ONLINE_EMPIRE,
        draw_background,
        draw_foreground,
        handle_input,
        ui_get_tooltip
    };
    window_show(&window);
}

void window_online_empire_show_city(int64_t city)
{
    const online_slot *slot = online_empire_slot_of_city(city);
    window_online_empire_show();
    if (slot) {
        data.selected_slot = slot->net.id;
        data.tab = TAB_PLACE;
        go_to(slot->map_x, slot->map_y);
    }
}
