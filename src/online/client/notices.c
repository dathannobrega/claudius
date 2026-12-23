#include "notices.h"

#include "core/string.h"
#include "game/system.h"
#include "online/client/text.h"

#include <string.h>

#define NOTICE_MILLIS 9000
#define BUTTON_MILLIS 40000
#define NEWS_MILLIS 5000
#define MAX_NEWS 2

static struct {
    online_notice notices[ONLINE_MAX_NOTICES];
    int num_notices;
    online_chat_line chat[ONLINE_MAX_CHAT];
    int first_chat;
    int num_chat;
    int unread;
    int generation;
} data;

void online_notices_dismiss(int index)
{
    if (index < 0 || index >= data.num_notices) {
        return;
    }
    data.num_notices--;
    memmove(&data.notices[index], &data.notices[index + 1], (data.num_notices - index) * sizeof(online_notice));
}

void online_notices_forget(void (*on_click)(int64_t id), const int64_t *id)
{
    for (int i = data.num_notices - 1; i >= 0; i--) {
        if (data.notices[i].on_click == on_click && (!id || data.notices[i].id == *id)) {
            online_notices_dismiss(i);
        }
    }
}

/** The oldest one, but those that wait for an answer only if there is no other */
static int least_important(void)
{
    for (int i = 0; i < data.num_notices; i++) {
        if (!data.notices[i].on_click) {
            return i;
        }
    }
    return 0;
}

static online_notice *add_notice(online_notice_kind kind, const uint8_t *text, int millis)
{
    for (int i = 0; i < data.num_notices; i++) {
        if (string_equals_until(data.notices[i].text, text, ONLINE_NOTICE_SIZE - 1)) {
            online_notices_dismiss(i);
            break;
        }
    }
    if (data.num_notices == ONLINE_MAX_NOTICES) {
        online_notices_dismiss(least_important());
    }
    online_notice *notice = &data.notices[data.num_notices++];
    memset(notice, 0, sizeof(online_notice));
    notice->kind = kind;
    notice->since = system_get_ticks();
    notice->until = notice->since + millis;
    string_copy(text, notice->text, ONLINE_NOTICE_SIZE);
    return notice;
}

void online_notices_add(online_notice_kind kind, const uint8_t *text)
{
    add_notice(kind, text, NOTICE_MILLIS);
}

void online_notices_forget_refusal(void)
{
    for (int i = data.num_notices - 1; i >= 0; i--) {
        if (data.notices[i].is_refusal) {
            online_notices_dismiss(i);
        }
    }
}

void online_notices_add_refusal(const uint8_t *text)
{
    online_notices_forget_refusal();
    add_notice(ONLINE_NOTICE_BAD, text, NOTICE_MILLIS)->is_refusal = 1;
}

void online_notices_add_with_button(online_notice_kind kind, const uint8_t *text, translation_key button,
    void (*on_click)(int64_t id), int64_t id)
{
    for (int i = 0; i < data.num_notices; i++) {
        if (data.notices[i].on_click == on_click && data.notices[i].id == id) {
            online_notices_dismiss(i);
            break;
        }
    }
    online_notice *notice = add_notice(kind, text, BUTTON_MILLIS);
    notice->on_click = on_click;
    notice->button = button;
    notice->id = id;
}

void online_notices_press(int index)
{
    if (index < 0 || index >= data.num_notices) {
        return;
    }
    online_notice notice = data.notices[index];
    online_notices_dismiss(index);
    if (notice.on_click) {
        notice.on_click(notice.id);
    }
}

int online_notices_count(void)
{
    uint64_t now = system_get_ticks();
    for (int i = data.num_notices - 1; i >= 0; i--) {
        if (data.notices[i].until <= now) {
            online_notices_dismiss(i);
        }
    }
    return data.num_notices;
}

const online_notice *online_notices_get(int index)
{
    return index >= 0 && index < data.num_notices ? &data.notices[index] : 0;
}

int online_notices_is_news(int index)
{
    return index >= data.num_notices - MAX_NEWS && index < data.num_notices &&
        system_get_ticks() - data.notices[index].since < NEWS_MILLIS;
}

void online_chat_add(const char *name, const char *text, int64_t time, int is_old)
{
    int position = (data.first_chat + data.num_chat) % ONLINE_MAX_CHAT;
    if (data.num_chat < ONLINE_MAX_CHAT) {
        data.num_chat++;
    } else {
        data.first_chat = (data.first_chat + 1) % ONLINE_MAX_CHAT;
    }
    data.generation++;
    data.chat[position].time = time;
    online_text_copy_from_utf8(name, data.chat[position].name, CN_NAME_SIZE);
    online_text_copy_from_utf8(text, data.chat[position].text, CN_TEXT_SIZE);
    if (!is_old) {
        data.unread++;
    }
}

void online_chat_clear(void)
{
    data.generation++;
    data.first_chat = 0;
    data.num_chat = 0;
}

int online_chat_count(void)
{
    return data.num_chat;
}

const online_chat_line *online_chat_get(int index)
{
    return index >= 0 && index < data.num_chat ? &data.chat[(data.first_chat + index) % ONLINE_MAX_CHAT] : 0;
}

int online_chat_generation(void)
{
    return data.generation;
}

int online_chat_unread(void)
{
    return data.unread;
}

void online_chat_mark_read(void)
{
    data.unread = 0;
}

void online_notices_clear(void)
{
    data.num_notices = 0;
    data.unread = 0;
    online_chat_clear();
}
