#include "notices.h"

#include "core/string.h"
#include "game/system.h"
#include "online/client/text.h"

#include <string.h>

#define NOTICE_MILLIS 9000

static struct {
    online_notice notices[ONLINE_MAX_NOTICES];
    int num_notices;
    online_chat_line chat[ONLINE_MAX_CHAT];
    int first_chat;
    int num_chat;
    int unread;
} data;

void online_notices_dismiss(int index)
{
    if (index < 0 || index >= data.num_notices) {
        return;
    }
    data.num_notices--;
    memmove(&data.notices[index], &data.notices[index + 1], (data.num_notices - index) * sizeof(online_notice));
}

void online_notices_add(online_notice_kind kind, const uint8_t *text)
{
    for (int i = 0; i < data.num_notices; i++) {
        if (string_equals_until(data.notices[i].text, text, ONLINE_NOTICE_SIZE - 1)) {
            online_notices_dismiss(i);
            break;
        }
    }
    if (data.num_notices == ONLINE_MAX_NOTICES) {
        online_notices_dismiss(0);
    }
    online_notice *notice = &data.notices[data.num_notices++];
    notice->kind = kind;
    notice->until = system_get_ticks() + NOTICE_MILLIS;
    string_copy(text, notice->text, ONLINE_NOTICE_SIZE);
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

void online_chat_add(const char *name, const char *text)
{
    int position = (data.first_chat + data.num_chat) % ONLINE_MAX_CHAT;
    if (data.num_chat < ONLINE_MAX_CHAT) {
        data.num_chat++;
    } else {
        data.first_chat = (data.first_chat + 1) % ONLINE_MAX_CHAT;
    }
    online_text_copy_from_utf8(name, data.chat[position].name, CN_NAME_SIZE);
    online_text_copy_from_utf8(text, data.chat[position].text, CN_TEXT_SIZE);
    data.unread++;
}

int online_chat_count(void)
{
    return data.num_chat;
}

const online_chat_line *online_chat_get(int index)
{
    return index >= 0 && index < data.num_chat ? &data.chat[(data.first_chat + index) % ONLINE_MAX_CHAT] : 0;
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
    data.first_chat = 0;
    data.num_chat = 0;
    data.unread = 0;
}
