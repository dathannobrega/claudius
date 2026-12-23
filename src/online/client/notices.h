#ifndef ONLINE_CLIENT_NOTICES_H
#define ONLINE_CLIENT_NOTICES_H

#include "online/client/net.h"
#include "translation/translation.h"

#include <stdint.h>

/**
 * @file
 * What the player is told without being asked anything: short notices that go away by themselves, and the chat.
 */

#define ONLINE_NOTICE_SIZE 400
#define ONLINE_MAX_NOTICES 4
#define ONLINE_MAX_CHAT 100

typedef enum {
    ONLINE_NOTICE_INFO = 0,
    ONLINE_NOTICE_GOOD,
    ONLINE_NOTICE_BAD
} online_notice_kind;

typedef struct {
    online_notice_kind kind;
    uint64_t since;
    uint64_t until;
    uint8_t text[ONLINE_NOTICE_SIZE];
    void (*on_click)(int64_t id);    /**< Of its button, 0 if it has none */
    translation_key button;
    int64_t id;
    int is_refusal;
} online_notice;

typedef struct {
    int64_t time;
    uint8_t name[CN_NAME_SIZE];
    uint8_t text[CN_TEXT_SIZE];
} online_chat_line;

/** The same text again only stays for longer */
void online_notices_add(online_notice_kind kind, const uint8_t *text);
/** Why an order was refused: matters until the next order. There is one at most */
void online_notices_add_refusal(const uint8_t *text);
/** Another order was accepted */
void online_notices_forget_refusal(void);
/** With something that can be done about it. It stays for longer, and another one with the same button and the same `id`
 *  takes its place */
void online_notices_add_with_button(online_notice_kind kind, const uint8_t *text, translation_key button,
    void (*on_click)(int64_t id), int64_t id);
/** The newest one is the last. Those that are too old are gone */
int online_notices_count(void);
const online_notice *online_notices_get(int index);
/** @return 1 if it is one of the newest two and came a moment ago: more would hide a battle. Later it is still there */
int online_notices_is_news(int index);
void online_notices_dismiss(int index);
/** Dismisses those with this button and this id, because the player saw it elsewhere. `id` 0: whatever it is */
void online_notices_forget(void (*on_click)(int64_t id), const int64_t *id);
/** Dismisses the notice and does what its button says */
void online_notices_press(int index);

/** `is_old`: it was said before the player came, and he does not have to be told */
void online_chat_add(const char *name, const char *text, int64_t time, int is_old);
/** The server says again what was said lately */
void online_chat_clear(void);
int online_chat_count(void);
/** From the oldest one */
const online_chat_line *online_chat_get(int index);
int online_chat_unread(void);
void online_chat_mark_read(void);
/** Another number whenever the lines are not the same any more */
int online_chat_generation(void);

void online_notices_clear(void);

#endif // ONLINE_CLIENT_NOTICES_H
