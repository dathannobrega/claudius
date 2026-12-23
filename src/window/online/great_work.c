#include "great_work.h"

#include "assets/assets.h"
#include "core/image.h"
#include "game/resource.h"
#include "graphics/image.h"
#include "online/client/empire.h"
#include "online/client/goals.h"
#include "online/client/net.h"
#include "online/client/session.h"
#include "online/client/text.h"
#include "online/client/works.h"
#include "window/online/notices.h"
#include "window/online/ui.h"

#include <string.h>

#define PICTURE_WIDTH 160
#define PICTURE_HEIGHT 78
#define TITLE_X (PICTURE_WIDTH + 14)

#define PANEL_TOP 98
#define PANEL_BLOCKS 11
#define ROW_HEIGHT 56
#define VISIBLE_ROWS 3
#define SPINNER_WIDTH 170
#define GIVE_WIDTH 88
#define CONTROLS_WIDTH (SPINNER_WIDTH + 8 + GIVE_WIDTH)
#define NAME_WIDTH 104
#define STORED_WIDTH 166
#define ALLOWED_WIDTH 176

#define HINTS_TOP (PANEL_TOP + PANEL_BLOCKS * 16 + 6)
#define COLUMNS_TOP (HINTS_TOP + 54)
#define BUILDERS_WIDTH 254
#define COLUMN_GAP 18
#define LINE_HEIGHT 17
#define MAX_BUILDERS 5

#define MONUMENT_HEIGHT 38
#define MONUMENTS_TOP 100
#define MONUMENTS_BLOCKS 12

/** What the spinners begin with, and their large step */
#define USUAL_LOADS 10
#define USUAL_DENARII 1000
#define STEP_DENARII 100

#define COLOR_GOLD 0xffe8c040
/** The spinners write in black, for the stone of the windows */
#define COLOR_PLATE 0xffd2c8aa

/** On the map a building is drawn so many times smaller than in a city */
#define SIGN_SCALE 4.0f
#define ROAD_SCALE 2.0f
#define ROAD_TILES 4
#define TILE_WIDTH 58
#define TILE_HEIGHT 30

static struct {
    int quantities[RESOURCE_MAX];    /**< That the player chose, 0 = nothing yet */
    ui_list needs;
    ui_list monuments;
} data;

#define NUM_LIGHTHOUSE_IMAGES 5

static struct {
    int is_ready;
    int lighthouse[NUM_LIGHTHOUSE_IMAGES];
    int road;
    int banners[CN_WORK_KIND_MAX];
    int no_banner;
} images;

static void load_images(void)
{
    if (images.is_ready) {
        return;
    }
    images.is_ready = 1;
    static const char *phases[NUM_LIGHTHOUSE_IMAGES] = {
        "Lighthouse_Construction_01", "Lighthouse_Construction_02", "Lighthouse_Construction_03",
        "Lighthouse_Construction_04", "Lighthouse OFF"
    };
    for (int i = 0; i < NUM_LIGHTHOUSE_IMAGES; i++) {
        images.lighthouse[i] = assets_get_image_id("Monuments", phases[i]);
    }
    images.road = assets_get_image_id("Admin_Logistics", "Highway_Base_Start");
    images.banners[CN_WORK_LIGHTHOUSE] = assets_get_image_id("UI", "Lighthouse Banner");
    images.banners[CN_WORK_ROAD] = assets_get_image_id("UI", "Caravanserai Banner");
    images.no_banner = assets_get_image_id("UI", "Construction_Banner_01");
}

void window_online_great_work_reset(void)
{
    memset(&data, 0, sizeof(data));
}

/* ---- On the map ---- */

/** The buildings are in two parts, what is on the ground and what is over it */
static void draw_building(int image_id, int x, int y, float scale)
{
    const image *img = image_get(image_id);
    int tiles = (img->original.width + 2) / (TILE_WIDTH + 2);
    // both functions take the place of the first tile, which is in the middle, and the top of the ground
    int left = (int) (x * scale) - TILE_WIDTH / 2;
    int ground = (int) (y * scale) - tiles * TILE_HEIGHT;
    image_draw_isometric_footprint(image_id, left, ground, COLOR_MASK_NONE, scale);
    image_draw_isometric_top(image_id, left, ground, COLOR_MASK_NONE, scale);
}

void window_online_great_work_draw_sign(int kind, int stages_done, int stages, int x, int y)
{
    load_images();
    stages = stages > 0 ? stages : 1;
    stages_done = stages_done > stages ? stages : stages_done;
    if (kind == CN_WORK_LIGHTHOUSE) {
        draw_building(images.lighthouse[stages_done * (NUM_LIGHTHOUSE_IMAGES - 1) / stages], x, y, SIGN_SCALE);
        return;
    }
    // a road that grows to the right and down, over its own shadow: without it it is lost among the mountains
    int tiles = 1 + stages_done * (ROAD_TILES - 1) / stages;
    int left = (int) (x * ROAD_SCALE) - (tiles + 1) * (TILE_WIDTH + 2) / 4;
    int top = (int) (y * ROAD_SCALE) - (tiles + 1) * TILE_HEIGHT / 2;
    for (int i = 0; i < 2 * tiles; i++) {
        int is_shadow = i < tiles;
        int tile = i % tiles;
        image_draw_isometric_footprint(images.road + tile, left + tile * (TILE_WIDTH + 2) / 2,
            top + tile * TILE_HEIGHT / 2 + (is_shadow ? (int) (2 * ROAD_SCALE) : 0),
            is_shadow ? COLOR_BLACK : COLOR_MASK_NONE, ROAD_SCALE);
    }
}

/* ---- What there is to be given ---- */

static const uint8_t *name_of(int resource)
{
    return resource ? online_text_resource(resource) : translation_for(TR_ONLINE_WORK_DENARII);
}

static const uint8_t *why_not(const cn_work *work, const cn_work_need *need, int64_t city)
{
    if (!city) {
        return translation_for(TR_ONLINE_WORK_NO_CITY);
    }
    if (!online_works_is_open(work) || !need->asked) {
        return online_text(TR_ONLINE_WORK_NOT_BEGUN, online_text_until(work->opens), 0, 0);
    }
    if (need->asked - need->given - need->on_way <= 0) {
        return translation_for(TR_ONLINE_WORK_ENOUGH);
    }
    if (!online_works_left(work, need)) {
        return online_text(TR_ONLINE_WORK_MOST, online_text_until(work->limited_until), 0, 0);
    }
    int stored = online_works_stored(need->resource);
    int least = online_works_least(work, need);
    if (stored >= 0 && stored < least) {
        return need->resource ? translation_for(TR_ONLINE_NO_GOODS_STORED) :
            online_text(TR_ONLINE_WORK_NO_DENARII, online_text_number(least), 0, 0);
    }
    return 0;
}

static int most_at_once(const cn_work_need *need, int left)
{
    if (need->resource) {
        cn_society society;
        cn_society_get(&society);
        left = society.largest_shipment < left ? society.largest_shipment : left;
    }
    int stored = online_works_stored(need->resource);
    return stored >= 0 && stored < left ? stored : left;
}

/** Yours to choose, but never more than there is, than is missing or than one governor may give */
static int layout_quantity(const char *name, const cn_work *work, const cn_work_need *need, int x, int y)
{
    int most = most_at_once(need, online_works_left(work, need));
    int least = online_works_least(work, need);
    int *chosen = &data.quantities[need->resource];
    int usual = need->resource ? USUAL_LOADS : USUAL_DENARII;
    int quantity = *chosen ? *chosen : usual;
    quantity = quantity > most ? most : quantity;
    quantity = quantity < least ? least : quantity;
    ui_fill(x, y, SPINNER_WIDTH, 24, COLOR_PLATE);
    int changed = ui_large_spinner(name, x, y, SPINNER_WIDTH, quantity, least, most, need->resource ? 1 : STEP_DENARII,
        usual);
    if (changed != quantity) {
        *chosen = changed;
    }
    return changed;
}

static void layout_numbers(const cn_work *work, const cn_work_need *need, int x, int y, int width)
{
    int mine = x + STORED_WIDTH;
    int allowed = x + width - ALLOWED_WIDTH;
    int stored = online_works_stored(need->resource);
    if (stored >= 0) {
        ui_text_fit(online_text(need->resource ? TR_ONLINE_WORK_STORED : TR_ONLINE_WORK_TREASURY,
            online_text_number(stored), 0, 0), x, y, STORED_WIDTH - 8, FONT_NORMAL_PLAIN,
            stored ? COLOR_WHITE : UI_COLOR_DIM);
    }
    if (!online_works_is_open(work)) {
        return;
    }
    if (need->on_way > 0) {
        ui_text_fit(online_text(TR_ONLINE_WORK_MINE_COMING, online_text_number(need->mine),
            online_text_number(need->on_way), 0), mine, y, allowed - mine - 4, FONT_NORMAL_PLAIN, COLOR_GOLD);
        ui_tooltip(mine, y - 4, allowed - mine - 4, 20, online_text(TR_ONLINE_WORK_COMING_HELP,
            online_works_quantity(need->resource, need->on_way), 0, 0));
    } else {
        ui_text_fit(online_text(TR_ONLINE_WORK_MINE, online_text_number(need->mine), 0, 0), mine, y,
            allowed - mine - 4, FONT_NORMAL_PLAIN, need->mine ? COLOR_GOLD : UI_COLOR_DIM);
    }
    int left = online_works_left(work, need);
    ui_text_fit(online_text(TR_ONLINE_WORK_ALLOWED, online_text_number(left), 0, 0), allowed, y, ALLOWED_WIDTH,
        FONT_NORMAL_PLAIN, left ? COLOR_WHITE : UI_COLOR_DIM);
}

static void layout_need(const cn_work *work, const cn_work_need *need, int64_t city, int index, int x, int y, int width)
{
    int left = x + 44;
    int controls = x + width - 12 - CONTROLS_WIDTH;
    if (need->resource) {
        ui_resource_icon(need->resource, x + 10, y + 5);
    } else {
        ui_image_in(resource_get_data(RESOURCE_DENARII)->image.icon, x + 10, y + 5, 26, 26);
    }
    ui_text_fit(name_of(need->resource), left, y + 12, NAME_WIDTH, FONT_NORMAL_WHITE, 0);
    const uint8_t *reason = why_not(work, need, city);
    if (need->asked) {
        int progress = left + NAME_WIDTH + 6;
        ui_text_right(online_text(TR_ONLINE_GOALS_PROGRESS, online_text_number(need->given),
            online_text_number(need->asked), 0), progress, y + 12, controls - 14 - progress, FONT_NORMAL_PLAIN,
            COLOR_WHITE);
        ui_bar(left, y + 26, controls - 14 - left, 7, (int) ((int64_t) need->given * 100 / need->asked), COLOR_GOLD);
    }
    layout_numbers(work, need, left, y + 36, width - 56);
    ui_row(need->resource + 1);
    int quantity = 0;
    if (!reason) {
        quantity = layout_quantity(ui_name("quantity", index), work, need, controls, y + 6);
    }
    const char *name = ui_name("give", index);
    int button = controls + SPINNER_WIDTH + 8;
    ui_tooltip(button, y + 5, GIVE_WIDTH, 26, translation_for(TR_ONLINE_WORK_FOR_GOOD));
    if (ui_button_unless(name, button, y + 5, GIVE_WIDTH, 26, translation_for(TR_ONLINE_WORK_GIVE), UI_FILLED,
        reason)) {
        ui_button_waits(name, online_works_give(city, need->resource, quantity));
    }
    ui_row(0);
}

static void layout_needs(const cn_work *work, int x, int y, int width)
{
    int64_t city = online_goals_city();
    ui_inner_panel(x, y, width / 16, PANEL_BLOCKS);
    int count = cn_work_need_count();
    int first = ui_list_begin(&data.needs, x, y + 3, width, VISIBLE_ROWS * ROW_HEIGHT, ROW_HEIGHT, count);
    int row_width = count > VISIBLE_ROWS ? width - 42 : width;
    for (int i = first; i < count && i < first + VISIBLE_ROWS; i++) {
        cn_work_need need;
        if (cn_work_need_get(i, &need) && need.resource >= 0 && need.resource < RESOURCE_MAX) {
            layout_need(work, &need, city, i, x, y + 3 + (i - first) * ROW_HEIGHT, row_width);
        }
    }
}

/** How long, what it costs and what cannot be seen from here */
static void layout_hints(const cn_work *work, int x, int y, int width)
{
    const uint8_t *text;
    if (!online_works_is_open(work)) {
        text = online_text(TR_ONLINE_WORK_BEGINS, online_text_until(work->opens), 0, 0);
    } else if (online_works_is_limited(work)) {
        text = online_text(TR_ONLINE_WORK_LIMITED, online_text_until(work->limited_until), 0, 0);
    } else {
        text = online_text(TR_ONLINE_WORK_UNLIMITED, online_text_until(work->ends), 0, 0);
    }
    y += ui_text_lines(text, x, y, width, FONT_NORMAL_BLACK, 0);
    int is_seen = online_works_stored(0) >= 0 || !online_goals_city();
    ui_text_fit(translation_for(is_seen ? TR_ONLINE_WORK_FOR_GOOD : TR_ONLINE_STORED_UNKNOWN), x, y, width,
        FONT_NORMAL_BROWN, 0);
}

/* ---- Who builds it, and what for ---- */

static void layout_builders(int x, int y)
{
    ui_text(translation_for(TR_ONLINE_WORK_BUILDERS), x, y, FONT_NORMAL_BROWN, 0);
    y += LINE_HEIGHT;
    int count = cn_work_builder_count();
    if (!count) {
        ui_text_lines(translation_for(TR_ONLINE_GOALS_NOBODY), x, y, BUILDERS_WIDTH, FONT_NORMAL_BLACK, 0);
    }
    for (int i = 0; i < count && i < MAX_BUILDERS; i++) {
        cn_standing builder;
        if (!cn_work_builder_get(i, &builder)) {
            continue;
        }
        font_t font = builder.mine ? FONT_NORMAL_BROWN : FONT_NORMAL_BLACK;
        ui_text_right(online_text_number(builder.place), x, y, 14, font, 0);
        const uint8_t *value = online_text(TR_ONLINE_GOALS_DENARII, online_text_number(builder.value), 0, 0);
        int value_width = ui_text_width(value, font);
        ui_text_right(value, x + BUILDERS_WIDTH - value_width, y, value_width, font, 0);
        ui_text_fit(online_text_from_utf8(builder.name), x + 22, y, BUILDERS_WIDTH - value_width - 30, font, 0);
        y += LINE_HEIGHT;
    }
}

static void layout_boons(int x, int y, int width)
{
    for (int i = 0; i < cn_work_boon_count(); i++) {
        cn_work_boon boon;
        if (cn_work_boon_get(i, &boon)) {
            ui_text_fit(online_text(TR_ONLINE_WORK_BOON, online_works_faster(boon.kind, boon.percent),
                online_text_until(boon.until), 0), x, y, width, FONT_NORMAL_BROWN, 0);
            y += LINE_HEIGHT;
        }
    }
}

static void layout_winnings(const cn_work *work, int x, int y, int width)
{
    const uint8_t *title = translation_for(TR_ONLINE_WORK_YOU_WIN);
    ui_text(title, x, y, FONT_NORMAL_BROWN, 0);
    int bar = ui_text_width(title, FONT_NORMAL_BROWN) + 12;
    int bar_y = y + 1;
    y += LINE_HEIGHT;
    const uint8_t *faster = online_works_faster(work->kind, work->stage_percent);
    const uint8_t *text = 0;
    if (online_works_is_ready(work)) {
        // only what is won already
    } else if (!online_works_is_open(work) || work->builder_from <= 0) {
        text = online_text(TR_ONLINE_WORK_EACH_STAGE, faster, 0, 0);
    } else if (work->my_value >= work->builder_from) {
        text = online_text(TR_ONLINE_WORK_IS_BUILDER, faster, 0, 0);
    } else {
        ui_bar(x + bar, bar_y, width - bar, 10, (int) (work->my_value * 100 / work->builder_from), COLOR_GOLD);
        text = online_text(TR_ONLINE_WORK_TO_BUILDER, online_text_number(work->builder_from - work->my_value), faster,
            0);
    }
    if (text && work->stage_percent > 0) {
        y += ui_text_lines(text, x, y, width, FONT_NORMAL_BLACK, 0);
    }
    layout_boons(x, y, width);
}

/* ---- What was built before ---- */

static void layout_monuments(int x, int y, int width)
{
    ui_text(translation_for(TR_ONLINE_WORK_EARLIER), x, y, FONT_NORMAL_BROWN, 0);
    y += LINE_HEIGHT;
    ui_inner_panel(x, y, width / 16, MONUMENTS_BLOCKS);
    int count = cn_monument_count();
    if (!count) {
        ui_text_lines(translation_for(TR_ONLINE_WORK_EARLIER_NONE), x + 14, y + 14, width - 28, FONT_NORMAL_WHITE, 0);
        return;
    }
    int height = MONUMENTS_BLOCKS * 16 - 12;
    int first = ui_list_begin(&data.monuments, x, y + 6, width, height, MONUMENT_HEIGHT, count);
    int visible = ui_list_visible_rows(height, MONUMENT_HEIGHT);
    for (int i = first; i < count && i < first + visible; i++) {
        cn_monument monument;
        if (!cn_monument_get(i, &monument)) {
            continue;
        }
        int top = y + 14 + (i - first) * MONUMENT_HEIGHT;
        int text_width = width - 62;
        ui_text_fit(online_text(TR_ONLINE_WORK_MONUMENT, online_works_name(monument.kind, monument.place),
            online_text_number(monument.season), 0), x + 14, top, text_width - 130, FONT_NORMAL_WHITE, 0);
        ui_text_right(online_text(TR_ONLINE_WORK_STAGES_DONE, online_text_number(monument.stages_done),
            online_text_number(monument.stages), 0), x + 14 + text_width - 120, top, 120, FONT_NORMAL_PLAIN,
            monument.stages_done >= monument.stages ? COLOR_GOLD : UI_COLOR_DIM);
        const uint8_t *builders = online_works_monument_builders(&monument);
        if (builders) {
            ui_text_fit(builders, x + 14, top + 16, text_width, FONT_NORMAL_PLAIN, UI_COLOR_DIM);
        }
    }
}

static void layout_title(const uint8_t *title, const uint8_t *state, const uint8_t *text, int picture, int x, int y,
    int width)
{
    ui_image_in(picture, x, y, PICTURE_WIDTH, PICTURE_HEIGHT);
    ui_frame(x, y, PICTURE_WIDTH, PICTURE_HEIGHT, COLOR_BLACK);
    x += TITLE_X;
    width -= TITLE_X;
    ui_text_fit(title, x, y - 2, width, FONT_LARGE_BLACK, 0);
    y += 27;
    if (state) {
        ui_text_fit(state, x, y, width, FONT_NORMAL_BROWN, 0);
        y += LINE_HEIGHT;
    }
    ui_text_lines(text, x, y, width, FONT_NORMAL_BLACK, 0);
}

void window_online_great_work_layout(int x, int y, int width)
{
    load_images();
    online_works_was_seen();
    cn_work work;
    if (!cn_work_get(&work)) {
        cn_goals goals;
        int64_t ends = cn_goals_get(&goals) ? goals.ends : 0;
        layout_title(translation_for(TR_ONLINE_WORK_NONE), 0, online_text(TR_ONLINE_WORK_NONE_HELP,
            online_text_until(ends), 0, 0), images.no_banner, x, y, width);
        layout_monuments(x, y + MONUMENTS_TOP, width);
        layout_boons(x, y + COLUMNS_TOP, width);
        return;
    }
    const uint8_t *name = online_works_name(work.kind, work.place);
    int picture = work.kind >= 0 && work.kind < CN_WORK_KIND_MAX ? images.banners[work.kind] : images.no_banner;
    if (online_works_is_ready(&work)) {
        layout_title(name, translation_for(TR_ONLINE_WORK_READY), online_text(TR_ONLINE_WORK_READY_NEXT,
            online_text_until(work.ends), 0, 0), picture, x, y, width);
        layout_monuments(x, y + MONUMENTS_TOP, width);
        layout_builders(x, y + COLUMNS_TOP);
        if (cn_work_boon_count()) {
            layout_winnings(&work, x + BUILDERS_WIDTH + COLUMN_GAP, y + COLUMNS_TOP,
                width - BUILDERS_WIDTH - COLUMN_GAP);
        }
        return;
    }
    layout_title(name, online_works_stage(work.kind, work.stage, work.stages),
        translation_for(work.kind == CN_WORK_LIGHTHOUSE ? TR_ONLINE_WORK_HELP_SEA : TR_ONLINE_WORK_HELP_LAND), picture,
        x, y, width);
    layout_needs(&work, x, y + PANEL_TOP, width);
    layout_hints(&work, x, y + HINTS_TOP, width);
    layout_builders(x, y + COLUMNS_TOP);
    layout_winnings(&work, x + BUILDERS_WIDTH + COLUMN_GAP, y + COLUMNS_TOP, width - BUILDERS_WIDTH - COLUMN_GAP);
}
