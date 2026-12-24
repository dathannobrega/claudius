#include "panel.h"

#include "city/resource.h"
#include "graphics/screen.h"
#include "graphics/window.h"
#include "input/input.h"
#include "online/client/empire.h"
#include "online/client/net.h"
#include "online/client/panels.h"
#include "online/client/session.h"
#include "online/client/text.h"
#include "window/online/defence.h"
#include "window/online/diplomacy.h"
#include "window/online/empire.h"
#include "window/online/goals.h"
#include "window/online/market.h"
#include "window/online/ui.h"

#include <string.h>

/*
 * The server says what is in a panel, and this file where it goes: one thing below the other. What does not fit in the screen goes
 * to another page, and the pages of all the panels follow each other. All of them have the size of the largest one, so that the
 * buttons stay where they are.
 */

#define BLOCK 16
#define WIDTH_BLOCKS 30
#define MARGIN 24
#define TEXT_WIDTH (WIDTH_BLOCKS * BLOCK - 2 * MARGIN)
#define TOP 56
#define GAP 10
#define BAR_HEIGHT 12
#define ICON_WIDTH 34
#define ICON_HEIGHT 26
#define SPINNER_WIDTH 136
#define SPINNER_HEIGHT 24
#define PAGE_ROW 34
#define PAGE_BUTTON_WIDTH 100
#define ANSWER_HEIGHT 36
#define BUTTON_HEIGHT 27
#define BUTTON_ROW 33
#define BUTTON_GAP 8
/** One more than the server sends: the one that closes the window, if no other does */
#define MAX_BUTTONS (CN_MAX_PANEL_BUTTONS + 1)
#define MAX_PAGES (CN_MAX_PANELS * CN_MAX_PANEL_PARTS)
#define COLOR_BAR 0xffe8c040

typedef struct {
    int panel;
    int first;    /**< Of its parts */
    int end;
} page;

static struct {
    page pages[MAX_PAGES];
    int num_pages;
    int current;
    int64_t content;     /**< Of the panel that is seen */
    int parts_height;
    int buttons_height;
    int page_row;        /**< The height of the buttons that turn the pages, if there are any */
    int has_answers;
    int64_t asked_in;    /**< The panel of the last request */
    int reply;           /**< To that request, cn_reply_code, or -1 */
} data;

/* ---- One part ---- */

/** At the right of the text: the value of a row, or how full a bar is */
static const uint8_t *right_text(const cn_panel_part *part)
{
    return part->kind == CN_PART_BAR ? online_text(TR_ONLINE_WORK_PERCENT, online_text_number(part->value), 0, 0) :
        online_text_from_utf8(part->right);
}

/** What the picture, the value or the buttons leave to the text. Longer ones take another line, and none is cut */
static int text_width(const cn_panel_part *part)
{
    switch (part->kind) {
        case CN_PART_PRODUCT:
            return TEXT_WIDTH - ICON_WIDTH;
        case CN_PART_BAR:
        case CN_PART_ROW:
            return TEXT_WIDTH - ui_text_width(right_text(part), FONT_NORMAL_BROWN) - GAP;
        case CN_PART_NUMBER:
            return TEXT_WIDTH - SPINNER_WIDTH - GAP;
        default:
            return TEXT_WIDTH;
    }
}

static int text_height(const cn_panel_part *part)
{
    return ui_text_height(online_text_from_utf8(part->text), text_width(part), FONT_NORMAL_BLACK);
}

static int height_of(const cn_panel_part *part)
{
    int height = text_height(part);
    switch (part->kind) {
        case CN_PART_PRODUCT:
            return height > ICON_HEIGHT ? height : ICON_HEIGHT;
        case CN_PART_BAR:
            return height + BAR_HEIGHT;
        case CN_PART_NUMBER:
            return height > SPINNER_HEIGHT ? height : SPINNER_HEIGHT;
        default:
            return height;
    }
}

/** The resource 0 is denarii, and the server may know goods that this game does not have */
static void draw_product(int resource, int x, int y)
{
    if (!resource) {
        ui_image_in(resource_get_data(RESOURCE_DENARII)->image.icon, x, y, ICON_HEIGHT, ICON_HEIGHT);
    } else if (resource > 0 && resource < RESOURCE_MAX) {
        ui_resource_icon(resource, x, y);
    }
}

static void layout_number(int panel, int index, const cn_panel_part *part, int x, int y)
{
    int value = online_panels_chosen(panel, index);
    int changed = ui_spinner(ui_name("number", index), x, y, SPINNER_WIDTH, value, part->min, part->max, part->step);
    if (changed != value) {
        online_panels_choose(panel, index, changed);
    }
}

static void layout_part(int panel, int index, const cn_panel_part *part, int x, int y)
{
    int height = height_of(part);
    int text_x = x;
    int text_y = y;
    switch (part->kind) {
        case CN_PART_PRODUCT:
            draw_product(part->resource, x, y + (height - ICON_HEIGHT) / 2);
            text_x += ICON_WIDTH;
            text_y += (height - text_height(part)) / 2 + 2;
            break;
        case CN_PART_BAR:
            ui_bar(x, y + height - BAR_HEIGHT, TEXT_WIDTH, BAR_HEIGHT, part->value, COLOR_BAR);
            // fall through: the text and the number of a bar are those of a row
        case CN_PART_ROW:
            ui_text_right(right_text(part), x + text_width(part) + GAP, y, TEXT_WIDTH - text_width(part) - GAP,
                FONT_NORMAL_BROWN, 0);
            break;
        case CN_PART_NUMBER:
            layout_number(panel, index, part, x + TEXT_WIDTH - SPINNER_WIDTH, y + (height - SPINNER_HEIGHT) / 2);
            text_y += (height - text_height(part)) / 2 + 2;
            break;
        default:
            break;
    }
    ui_text_lines(online_text_from_utf8(part->text), text_x, text_y, text_width(part), FONT_NORMAL_BLACK, 0);
}

/* ---- The buttons ---- */

static int get_buttons(int index, const cn_panel *panel, cn_panel_button *buttons)
{
    int count = 0;
    int can_close = 0;
    for (int i = 0; i < panel->num_buttons && count < CN_MAX_PANEL_BUTTONS; i++) {
        if (online_panels_get_button(index, i, &buttons[count])) {
            can_close |= buttons[count].act == CN_ACT_CLOSE && !buttons[count].why_not[0];
            count++;
        }
    }
    if (!can_close) {
        memset(&buttons[count], 0, sizeof(buttons[count]));
        buttons[count].act = CN_ACT_CLOSE;
        count++;
    }
    return count;
}

static const uint8_t *button_text(const cn_panel_button *button)
{
    return button->text[0] ? online_text_from_utf8(button->text) : translation_for(TR_ONLINE_CLOSE);
}

/** As many beside each other as their texts allow */
static int columns_for(const cn_panel_button *buttons, int count)
{
    int widest = 0;
    for (int i = 0; i < count; i++) {
        int width = ui_text_width(button_text(&buttons[i]), FONT_NORMAL_BLACK) + 20;
        widest = width > widest ? width : widest;
    }
    int columns = count;
    while (columns > 1 && (TEXT_WIDTH - (columns - 1) * BUTTON_GAP) / columns < widest) {
        columns--;
    }
    return columns;
}

static const uint8_t *why_not(const cn_panel_button *button)
{
    if (button->why_not[0]) {
        return online_text_from_utf8(button->why_not);
    }
    if (button->act == CN_ACT_CLOSE) {
        return 0;
    }
    if (online_session_place() == ONLINE_PLACE_BATTLE) {
        return translation_for(TR_ONLINE_NOT_IN_BATTLE);
    }
    if (button->act == CN_ACT_OPEN) {
        int is_in_city = online_session_is_open() && online_session_place() == ONLINE_PLACE_CITY;
        return button->screen == CN_SCREEN_DEFENCE && !is_in_city ? online_text_reply(CN_REPLY_NOT_IN_CITY) : 0;
    }
    if (online_session_is_reconnecting()) {
        return translation_for(TR_ONLINE_RECONNECTING);
    }
    return online_empire_first_own_city() ? 0 : translation_for(TR_ONLINE_PANEL_NEEDS_CITY);
}

static void open_screen(int screen)
{
    window_go_back(); // from there to the city or the map, not to this panel
    int64_t city = online_session_place() == ONLINE_PLACE_CITY ? online_session_place_id() : 0;
    if (!city && online_empire_first_own_city()) {
        city = online_empire_first_own_city()->net.id;
    }
    switch (screen) {
        case CN_SCREEN_MAP:
            if (!window_is(WINDOW_ONLINE_EMPIRE)) {
                window_online_empire_show();
            }
            break;
        case CN_SCREEN_MARKET:
            window_online_market_show(city);
            break;
        case CN_SCREEN_REQUESTS:
            window_online_goals_show_requests();
            break;
        case CN_SCREEN_GREAT_WORK:
            window_online_goals_show_great_work();
            break;
        case CN_SCREEN_DIPLOMACY:
            window_online_diplomacy_show();
            break;
        case CN_SCREEN_DEFENCE:
            window_online_defence_show();
            break;
        default:
            break;
    }
}

static void on_reply(int reply_code, int64_t id)
{
    data.reply = reply_code;
}

/** @return 1 if this window is not there any more */
static int press(int panel, const cn_panel_button *button, const char *name)
{
    if (button->act == CN_ACT_CLOSE) {
        window_go_back();
        return 1;
    }
    if (button->act == CN_ACT_OPEN) {
        open_screen(button->screen);
        return 1;
    }
    int request = online_panels_press(panel, button);
    data.asked_in = data.content;
    data.reply = -1;
    ui_button_waits(name, request);
    online_session_await(request, on_reply);
    return 0;
}

static int layout_buttons(int panel, const cn_panel_button *buttons, int count, int x, int bottom)
{
    int columns = columns_for(buttons, count);
    int width = (TEXT_WIDTH - (columns - 1) * BUTTON_GAP) / columns;
    int y = bottom - (count + columns - 1) / columns * BUTTON_ROW + BUTTON_ROW - BUTTON_HEIGHT;
    for (int i = 0; i < count; i++) {
        const char *name = ui_name("panel button", i);
        if (ui_button_unless(name, x + i % columns * (width + BUTTON_GAP), y + i / columns * BUTTON_ROW, width,
            BUTTON_HEIGHT, button_text(&buttons[i]), 0, why_not(&buttons[i])) && press(panel, &buttons[i], name)) {
            return 1;
        }
    }
    return 0;
}

/* ---- The pages ---- */

static void add_page(int panel, int first, int end, int height)
{
    if (data.num_pages < MAX_PAGES) {
        page added = { panel, first, end };
        data.pages[data.num_pages++] = added;
        data.parts_height = height > data.parts_height ? height : data.parts_height;
    }
}

static void find_pages_of(int index, const cn_panel *panel, int room)
{
    int first = 0;
    int height = 0;
    for (int i = 0; i < panel->num_parts; i++) {
        cn_panel_part part;
        int part_height = online_panels_get_part(index, i, &part) ? height_of(&part) + GAP : 0;
        if (i > first && height + part_height > room) {
            add_page(index, first, i, height);
            first = i;
            height = 0;
        }
        height += part_height;
    }
    add_page(index, first, panel->num_parts, height);
}

static void measure_buttons(void)
{
    data.buttons_height = 0;
    data.has_answers = 0;
    for (int i = 0; i < online_panels_count(); i++) {
        cn_panel panel;
        cn_panel_button buttons[MAX_BUTTONS];
        if (!online_panels_get(i, &panel)) {
            continue;
        }
        int count = get_buttons(i, &panel, buttons);
        int columns = columns_for(buttons, count);
        int height = (count + columns - 1) / columns * BUTTON_ROW;
        data.buttons_height = height > data.buttons_height ? height : data.buttons_height;
        for (int button = 0; button < count; button++) {
            data.has_answers |= buttons[button].act == CN_ACT_ASK;
        }
    }
}

/** What is below the parts */
static int footer_height(int page_row)
{
    return (data.has_answers ? ANSWER_HEIGHT : 0) + page_row + data.buttons_height + MARGIN - GAP;
}

static void find_pages_above(int page_row)
{
    int most_blocks = (screen_height() - BLOCK) / BLOCK;
    int room = most_blocks * BLOCK - TOP - footer_height(page_row);
    data.page_row = page_row;
    data.num_pages = 0;
    data.parts_height = 0;
    for (int i = 0; i < online_panels_count(); i++) {
        cn_panel panel;
        if (online_panels_get(i, &panel)) {
            find_pages_of(i, &panel, room);
        }
    }
}

/** In every frame: the panels, the language and the size of the screen may be others */
static void find_pages(void)
{
    measure_buttons();
    find_pages_above(0);
    if (data.num_pages > 1) {
        find_pages_above(PAGE_ROW);
    }
}

static void go_to_page(int index)
{
    index = index >= data.num_pages ? data.num_pages - 1 : index < 0 ? 0 : index;
    data.current = index;
    cn_panel panel;
    data.content = online_panels_get(data.pages[index].panel, &panel) ? panel.content : 0;
}

/** After the server started again the panel that was seen may be elsewhere, or be another one */
static void follow_panel(void)
{
    cn_panel panel;
    if (data.current < data.num_pages && online_panels_get(data.pages[data.current].panel, &panel) &&
        panel.content == data.content) {
        return;
    }
    for (int i = 0; i < data.num_pages; i++) {
        if (online_panels_get(data.pages[i].panel, &panel) && panel.content == data.content) {
            go_to_page(i);
            return;
        }
    }
    go_to_page(data.current);
}

static void layout_page_buttons(int x, int y)
{
    if (!data.page_row) {
        return;
    }
    int is_first = data.current == 0;
    int is_last = data.current == data.num_pages - 1;
    if (ui_button_unless("previous page", x, y, PAGE_BUTTON_WIDTH, 24, translation_for(TR_ONLINE_PANEL_PREVIOUS), 0,
        is_first ? translation_for(TR_ONLINE_PANEL_FIRST_PAGE) : 0)) {
        go_to_page(data.current - 1);
    }
    ui_text_centered(online_text(TR_ONLINE_PANEL_PAGE, online_text_number(data.current + 1),
        online_text_number(data.num_pages), 0), x + PAGE_BUTTON_WIDTH + 8, y + 7,
        TEXT_WIDTH - 2 * PAGE_BUTTON_WIDTH - 16, FONT_NORMAL_BROWN, 0);
    if (ui_button_unless("next page", x + TEXT_WIDTH - PAGE_BUTTON_WIDTH, y, PAGE_BUTTON_WIDTH, 24,
        translation_for(TR_ONLINE_PANEL_NEXT), 0,
        is_last ? translation_for(TR_ONLINE_PANEL_LAST_PAGE) : 0)) {
        go_to_page(data.current + 1);
    }
}

/** What the server answered to the button of this panel */
static void layout_answer(int x, int y)
{
    if (data.reply < 0 || data.asked_in != data.content) {
        return;
    }
    if (data.reply == CN_REPLY_OK) {
        ui_text_lines(translation_for(TR_ONLINE_PANEL_DONE), x, y, TEXT_WIDTH, FONT_NORMAL_BROWN, 0);
    } else {
        ui_text_lines(online_text_reply(data.reply), x, y, TEXT_WIDTH, FONT_NORMAL_PLAIN, UI_COLOR_BAD);
    }
}

static void layout_title(const uint8_t *title, int x, int y)
{
    int width = WIDTH_BLOCKS * BLOCK - 2 * BLOCK;
    int is_large = ui_text_width(title, FONT_LARGE_BLACK) <= width;
    ui_text_centered(title, x + BLOCK, is_large ? y + 16 : y + 22, width, is_large ? FONT_LARGE_BLACK : FONT_NORMAL_BLACK,
        0);
}

static void layout(void)
{
    find_pages();
    if (!data.num_pages) {
        return;
    }
    follow_panel();
    const page seen = data.pages[data.current];
    cn_panel panel;
    cn_panel_button buttons[MAX_BUTTONS];
    if (!online_panels_get(seen.panel, &panel)) {
        return;
    }
    if (!ui_is_drawing()) {
        online_panels_mark_read(seen.panel);
    }
    int blocks = (TOP + data.parts_height + footer_height(data.page_row) + BLOCK - 1) / BLOCK;
    int x = (screen_width() - WIDTH_BLOCKS * BLOCK) / 2;
    int y = (screen_height() - blocks * BLOCK) / 2;
    ui_panel(x, y, WIDTH_BLOCKS, blocks);
    layout_title(online_text_from_utf8(panel.title), x, y);
    x += MARGIN;
    int bottom = y + blocks * BLOCK - MARGIN + GAP;
    // a click that was meant for a panel that is gone does nothing in the one that took its place
    ui_row(panel.content);
    int top = y + TOP;
    for (int i = seen.first; i < seen.end; i++) {
        cn_panel_part part;
        if (online_panels_get_part(seen.panel, i, &part)) {
            layout_part(seen.panel, i, &part, x, top);
            top += height_of(&part) + GAP;
        }
    }
    int count = get_buttons(seen.panel, &panel, buttons);
    int pages_top = bottom - data.buttons_height - data.page_row;
    if (data.has_answers) {
        layout_answer(x, pages_top - ANSWER_HEIGHT);
    }
    if (layout_buttons(seen.panel, buttons, count, x, bottom)) {
        return;
    }
    ui_row(0);
    layout_page_buttons(x, pages_top);
}

static void draw_background(void)
{
    ui_draw_over(layout);
}

static void draw_foreground(void)
{
    window_request_refresh();
}

static void handle_input(const mouse *m, const hotkeys *h)
{
    ui_handle_input(layout, m, h);
    if (window_is(WINDOW_ONLINE_PANEL) && (input_go_back_requested(m, h) || !online_panels_count())) {
        window_go_back();
    }
}

void window_online_panel_show(void)
{
    int first = online_panels_first_unread();
    if (first < 0) {
        return;
    }
    data.reply = -1;
    find_pages();
    for (int i = data.num_pages - 1; i >= 0; i--) {
        if (data.pages[i].panel == first) {
            go_to_page(i);
        }
    }
    window_type window = {
        WINDOW_ONLINE_PANEL,
        draw_background,
        draw_foreground,
        handle_input,
        ui_get_tooltip
    };
    window_show(&window);
}
