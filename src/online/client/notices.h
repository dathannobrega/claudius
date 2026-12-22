#ifndef ONLINE_CLIENT_NOTICES_H
#define ONLINE_CLIENT_NOTICES_H

#include "online/client/net.h"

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
    uint64_t until;
    uint8_t text[ONLINE_NOTICE_SIZE];
} online_notice;

typedef struct {
    uint8_t name[CN_NAME_SIZE];
    uint8_t text[CN_TEXT_SIZE];
} online_chat_line;

/** The same text again only stays for longer */
void online_notices_add(online_notice_kind kind, const uint8_t *text);
/** The newest one is the last. Those that are too old are gone */
int online_notices_count(void);
const online_notice *online_notices_get(int index);
void online_notices_dismiss(int index);

void online_chat_add(const char *name, const char *text);
int online_chat_count(void);
/** From the oldest one */
const online_chat_line *online_chat_get(int index);
int online_chat_unread(void);
void online_chat_mark_read(void);

void online_notices_clear(void);

#endif // ONLINE_CLIENT_NOTICES_H
