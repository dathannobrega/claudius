#ifndef ONLINE_CLIENT_SOCIETY_H
#define ONLINE_CLIENT_SOCIETY_H

#include "online/client/net.h"

/**
 * @file
 * The other governors: what they want from the player, told with notices that can be answered at once, and what the
 * player asks of them, with an explanation if the server refuses.
 */

/** CN_EVENT_SOCIETY */
void online_society_handle_event(const cn_event *event);
/** Right after connecting: what waits since the last time */
void online_society_greet(void);
/** The player sees everything that waits, so there is no need for the notices about it */
void online_society_forget_notices(void);
/** The same for a conversation: with an account, or 0 for the own alliance */
void online_society_forget_messages(int64_t with);
/** How many proposals and messages the player should look at */
int online_society_attention(void);

/** Text for the button that leads to them, with their number if there are any */
const uint8_t *online_society_title(void);

/* All of them: @return the number of the request, or 0 without a connection, and then a notice says so */

int online_society_offer_peace(int64_t account);
int online_society_end_peace(int64_t account);
int online_society_answer(int64_t proposal, int is_accepted);
int online_society_withdraw(int64_t proposal);
int online_society_invite(int64_t account);
int online_society_leave_alliance(void);
int online_society_remove_member(int64_t account);
int online_society_silence(int64_t account, int is_silent);
/** @param with an account, or 0 for the own alliance */
int online_society_write(int64_t with, const char *text, void (*on_reply)(int reply_code, int64_t id));
int online_society_found_alliance(const char *name, void (*on_reply)(int reply_code, int64_t id));
int online_society_send_goods(int64_t from, int64_t to, int resource, int quantity,
    void (*on_reply)(int reply_code, int64_t id));

/** How long peace still holds after its end was announced: 24 h */
const uint8_t *online_society_notice_time(void);

/** @return how many loads the player can still send today to somebody, who may be in the same alliance */
int online_society_goods_left(int is_allied);

#endif // ONLINE_CLIENT_SOCIETY_H
