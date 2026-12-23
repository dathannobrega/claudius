#include "talk.h"

#include "core/encoding.h"
#include "core/string.h"
#include "game/system.h"
#include "graphics/graphics.h"
#include "graphics/text.h"
#include "graphics/window.h"
#include "online/client/empire.h"
#include "online/client/net.h"
#include "online/client/notices.h"
#include "online/client/session.h"
#include "online/client/society.h"
#include "online/client/text.h"
#include "window/online/ui.h"

#include <string.h>

#define TAB_HEIGHT 24
#define FIELD_HEIGHT 32
#define LINE_HEIGHT 16
#define SCROLL_WIDTH 30
#define BACK_WIDTH 64
#define PERSON_HEIGHT 24
#define MAX_LINES 250
#define MAX_PEOPLE 200
#define SEEN_MILLIS 500

typedef enum {
    ROOM_EMPIRE,
    ROOM_ALLIANCE,
    ROOM_PRIVATE
} talk_room;

/** What was measured: as long as it stays the same, so do the heights */
typedef struct {
    talk_room room;
    int64_t account;
    int width;
    int count;
    int64_t last;
    int64_t hour;
} talk_key;

static struct {
    talk_room room;
    int64_t account;          /**< In private with this one, 0 = the list of all */
    uint64_t seen_at;
    ui_list lines;
    ui_list people;
    talk_key key;
    int heights[MAX_LINES];
    int first_line;
    int num_lines;
    int total_height;         /**< In lines of text */
} data;

typedef struct {
    int64_t account;
    int64_t last_message;
} conversation;

static uint8_t typed[250];
static uint8_t sent[sizeof(typed)];   /**< Until the server answers */
static int64_t sent_to;
static input_box typed_box = {
    .font = FONT_NORMAL_WHITE, .allow_punctuation = 1, .text = typed, .text_length = sizeof(typed)
};

static void go_to(talk_room room, int64_t account)
{
    if (data.room == room && data.account == account) {
        return;
    }
    // what was written for one must not be sent to another
    typed[0] = 0;
    ui_release_keyboard();
    data.room = room;
    data.account = account;
    memset(&data.key, 0, sizeof(data.key));
    data.lines.is_ready = 0;
}

void window_online_talk_choose(int64_t with)
{
    go_to(with ? ROOM_PRIVATE : ROOM_ALLIANCE, with);
}

void window_online_talk_forget(void)
{
    go_to(ROOM_EMPIRE, 0);
}

int window_online_talk_shows(int64_t with)
{
    return system_get_ticks() < data.seen_at + SEEN_MILLIS && data.account == with &&
        data.room == (with ? ROOM_PRIVATE : ROOM_ALLIANCE);
}

int window_online_talk_unread(void)
{
    cn_society society;
    cn_society_get(&society);
    return online_chat_unread() + society.unread;
}

/* ---- What was said ---- */

static int count_lines(void)
{
    return data.room == ROOM_EMPIRE ? online_chat_count() : cn_message_count(data.account);
}

static const uint8_t *get_line(int index, int *is_mine)
{
    *is_mine = 0;
    if (data.room == ROOM_EMPIRE) {
        const online_chat_line *line = online_chat_get(index);
        if (!line) {
            return 0;
        }
        *is_mine = string_equals(line->name, online_session_governor_name());
        return online_text(TR_ONLINE_SAID, online_text_moment(line->time), line->name, line->text);
    }
    cn_message message;
    if (!cn_message_get(data.account, index, &message)) {
        return 0;
    }
    *is_mine = message.mine;
    return online_text(TR_ONLINE_SAID, online_text_moment(message.time), message.mine ? translation_for(TR_ONLINE_YOU) :
        online_text_from_utf8(message.author_name), online_text_from_utf8(message.text));
}

/** @return 1 if it is not what it was */
static int measure(int width)
{
    int count = count_lines();
    talk_key key;
    memset(&key, 0, sizeof(key));
    key.room = data.room;
    key.account = data.account;
    key.width = width;
    key.count = count;
    key.hour = cn_server_time() / 3600000;
    cn_message last;
    if (data.room == ROOM_EMPIRE) {
        key.last = online_chat_generation();
    } else if (cn_message_get(data.account, count - 1, &last)) {
        key.last = last.id;
    }
    if (memcmp(&key, &data.key, sizeof(key)) == 0) {
        return 0;
    }
    data.key = key;
    data.first_line = count > MAX_LINES ? count - MAX_LINES : 0;
    data.num_lines = count - data.first_line;
    data.total_height = 0;
    for (int i = 0; i < data.num_lines; i++) {
        int is_mine, largest;
        const uint8_t *text = get_line(data.first_line + i, &is_mine);
        data.heights[i] = text ? text_measure_multiline(text, width, FONT_NORMAL_PLAIN, &largest) : 0;
        data.total_height += data.heights[i];
    }
    return 1;
}

static void layout_lines(int x, int y, int width, int height)
{
    int text_width = width - SCROLL_WIDTH;
    int visible = ui_list_visible_rows(height, LINE_HEIGHT);
    int was_at_end = !data.lines.is_ready || data.lines.bar.scroll_position >= data.lines.bar.max_scroll_position;
    int has_changed = measure(text_width);
    int first = ui_list_begin(&data.lines, x, y, width, height, LINE_HEIGHT, data.total_height);
    if (has_changed && was_at_end) {
        ui_list_go_to_end(&data.lines);
        first = (int) data.lines.bar.scroll_position;
    }
    if (!ui_is_drawing()) {
        return;
    }
    if (!data.num_lines) {
        ui_text_lines(translation_for(TR_ONLINE_CHAT_EMPTY), x, y + 4, text_width, FONT_NORMAL_WHITE, 0);
        return;
    }
    // the last ones are next to the field
    int top = data.total_height < visible ? y + (visible - data.total_height) * LINE_HEIGHT : y - first * LINE_HEIGHT;
    int bottom = y + visible * LINE_HEIGHT;
    graphics_set_clip_rectangle(x, y, width, visible * LINE_HEIGHT);
    for (int i = 0; i < data.num_lines && top < bottom; i++) {
        int is_mine;
        const uint8_t *text = top + data.heights[i] * LINE_HEIGHT > y ? get_line(data.first_line + i, &is_mine) : 0;
        if (text) {
            text_draw_multiline(text, x, top + 2, text_width, 0, FONT_NORMAL_PLAIN,
                is_mine ? UI_COLOR_DIM : COLOR_WHITE);
        }
        top += data.heights[i] * LINE_HEIGHT;
    }
    graphics_reset_clip_rectangle();
}

/* ---- What the player says ---- */

static void on_sent(int reply_code, int64_t id)
{
    // nobody should have to write it again
    if (reply_code != CN_REPLY_OK && !typed[0] && data.room != ROOM_EMPIRE && data.account == sent_to) {
        int is_writing = ui_has_keyboard();
        ui_release_keyboard();
        string_copy(sent, typed, sizeof(typed));
        if (is_writing) {
            ui_focus_text_field(&typed_box);
        }
    }
}

static void send_typed(void)
{
    char message[4 * sizeof(typed)];
    if (cn_get_state() != CN_STATE_ONLINE) {
        online_notices_add(ONLINE_NOTICE_BAD, translation_for(TR_ONLINE_NOT_CONNECTED));
        return;
    }
    encoding_to_utf8(typed, message, sizeof(message), 0);
    int has_text = 0;
    for (const char *c = message; *c; c++) {
        has_text |= *c != ' ';
    }
    if (has_text && data.room == ROOM_EMPIRE) {
        cn_send_chat(message);
    } else if (has_text) {
        string_copy(typed, sent, sizeof(sent));
        sent_to = data.account;
        online_society_write(data.account, message, on_sent);
    }
    typed[0] = 0;
    ui_release_keyboard();
    ui_focus_text_field(&typed_box);
}

static void layout_conversation(int x, int y, int width, int height)
{
    layout_lines(x + 4, y, width - 4, height - FIELD_HEIGHT - 6);
    typed_box.placeholder = translation_for(TR_ONLINE_WRITE_HERE);
    if (ui_text_field("chat", &typed_box, x, y + height - FIELD_HEIGHT, width / 16)) {
        send_typed();
    }
}

/* ---- In private ---- */

static int find_conversations(conversation *found)
{
    int count = 0;
    for (int i = 0; i < cn_governor_count(); i++) {
        cn_governor governor;
        if (!cn_governor_get(i, &governor) || governor.is_me || !governor.last_message) {
            continue;
        }
        int position = count < MAX_PEOPLE ? count++ : count - 1;
        if (position == MAX_PEOPLE - 1 && found[position].last_message > governor.last_message) {
            continue;
        }
        for (; position > 0 && found[position - 1].last_message < governor.last_message; position--) {
            found[position] = found[position - 1];
        }
        found[position].account = governor.account;
        found[position].last_message = governor.last_message;
    }
    return count;
}

static void layout_people(int x, int y, int width, int height)
{
    static conversation found[MAX_PEOPLE];
    memset(found, 0, sizeof(found));
    int count = find_conversations(found);
    if (!count) {
        ui_text_lines(translation_for(TR_ONLINE_TALK_NOBODY), x + 4, y + 6, width - 8, FONT_NORMAL_WHITE, 0);
        return;
    }
    int first = ui_list_begin(&data.people, x, y, width, height, PERSON_HEIGHT, count);
    int visible = ui_list_visible_rows(height, PERSON_HEIGHT);
    int row_width = width - SCROLL_WIDTH;
    for (int i = first; i < count && i < first + visible; i++) {
        cn_governor governor;
        if (!cn_governor_find(found[i].account, &governor)) {
            continue;
        }
        int top = y + (i - first) * PERSON_HEIGHT;
        ui_row(governor.account); // whoever writes now goes up
        int state = ui_area(ui_name("conversation", i - first), x, top, row_width, PERSON_HEIGHT);
        if (ui_is_drawing() && (state & UI_HOVERED)) {
            ui_frame(x, top, row_width, PERSON_HEIGHT - 1, COLOR_WHITE);
        }
        const uint8_t *name = online_text_from_utf8(governor.name);
        if (governor.unread) {
            name = online_text(TR_ONLINE_COUNTED, name, online_text_number(governor.unread), 0);
        }
        ui_text_fit(name, x + 6, top + 7, row_width - 96, FONT_NORMAL_PLAIN,
            governor.unread ? COLOR_FONT_YELLOW : COLOR_WHITE);
        ui_text_right(online_text_moment(governor.last_message), x + row_width - 86, top + 7, 80, FONT_NORMAL_PLAIN,
            UI_COLOR_DIM);
        if (state & UI_CLICKED) {
            ui_use_input();
            go_to(ROOM_PRIVATE, governor.account);
            return;
        }
    }
    ui_row(0);
}

static void layout_private(int x, int y, int width, int height)
{
    cn_governor governor;
    if (!data.account || !cn_governor_find(data.account, &governor)) {
        layout_people(x, y, width, height);
        return;
    }
    if (ui_button("all conversations", x, y, BACK_WIDTH, 24, translation_for(TR_ONLINE_ALL_CONVERSATIONS), UI_FILLED)) {
        go_to(ROOM_PRIVATE, 0);
        return;
    }
    const uint8_t *name = online_text_from_utf8(governor.name);
    if (governor.silenced) {
        name = online_text(TR_ONLINE_TALK_SILENCED, name, 0, 0);
        if (ui_button("hear again", x + width - 130, y, 130, 24, translation_for(TR_ONLINE_HEAR_AGAIN), UI_FILLED)) {
            ui_button_waits("hear again", online_society_silence(governor.account, 0));
        }
    }
    ui_text_fit(name, x + BACK_WIDTH + 8, y + 6, width - BACK_WIDTH - 8 - (governor.silenced ? 138 : 0),
        FONT_NORMAL_PLAIN, COLOR_FONT_YELLOW);
    layout_conversation(x, y + 28, width, height - 28);
}

/* ---- The three together ---- */

static void layout_tabs(int x, int y, int width, const cn_society *society)
{
    static const char *names[] = { "talk empire", "talk alliance", "talk private" };
    static const translation_key titles[] = {
        TR_ONLINE_ROOM_EMPIRE, TR_ONLINE_ALLIANCE, TR_ONLINE_ROOM_PRIVATE
    };
    const int unread[] = {
        online_chat_unread(), society->unread_alliance, society->unread - society->unread_alliance
    };
    int tab_width = (width - 8) / 3;
    ui_group(x, y, width, TAB_HEIGHT);
    for (int i = 0; i < 3; i++) {
        const uint8_t *title = translation_for(titles[i]);
        if (unread[i] > 0) {
            title = online_text(TR_ONLINE_COUNTED, title, online_text_number(unread[i]), 0);
        }
        if (ui_button(names[i], x + i * (tab_width + 4), y, tab_width, TAB_HEIGHT, title,
            UI_FILLED | (data.room == (talk_room) i ? UI_SELECTED : 0))) {
            go_to((talk_room) i, 0);
        }
    }
}

void window_online_talk_layout(int x, int y, int width, int height, int corner)
{
    cn_society society;
    cn_society_get(&society);
    layout_tabs(x, y, width - corner, &society);
    y += TAB_HEIGHT + 6;
    height -= TAB_HEIGHT + 6;
    int is_seen = ui_is_drawing() && !window_is_drawing_underlying();
    if (data.room == ROOM_EMPIRE) {
        if (is_seen) {
            online_chat_mark_read();
        }
        layout_conversation(x, y, width, height);
        return;
    }
    if (!online_empire_first_own_city() || (data.room == ROOM_ALLIANCE && !society.alliance)) {
        ui_text_lines(translation_for(online_empire_first_own_city() ? TR_ONLINE_TALK_NO_ALLIANCE :
            TR_ONLINE_DIPLOMACY_NEEDS_CITY), x + 4, y + 6, width - 8, FONT_NORMAL_WHITE, 0);
        return;
    }
    if (is_seen && (data.account || data.room == ROOM_ALLIANCE)) {
        data.seen_at = system_get_ticks();
        cn_see_messages(data.account);
        online_society_forget_messages(data.account);
    }
    if (data.room == ROOM_ALLIANCE) {
        layout_conversation(x, y, width, height);
    } else {
        layout_private(x, y, width, height);
    }
}
