#include "society.h"

#include "core/string.h"
#include "online/client/empire.h"
#include "online/client/notices.h"
#include "online/client/session.h"
#include "online/client/text.h"
#include "window/online/diplomacy.h"
#include "window/online/talk.h"

/* What is shown of a message in a notice */
#define MAX_QUOTE 110

/** Of the last goods that were sent, to know whose limit was reached */
static struct {
    int quantity;
    int left;
} goods;

/* ---- What the buttons of the notices do ---- */

static void accept_peace(int64_t account)
{
    cn_governor governor;
    if (cn_governor_find(account, &governor) && governor.offer_to_me) {
        online_society_answer(governor.offer_to_me, 1);
    } else {
        online_notices_add(ONLINE_NOTICE_BAD, translation_for(TR_ONLINE_REPLY_OFFER_GONE));
    }
}

static void accept_invitation(int64_t account)
{
    cn_governor governor;
    if (cn_governor_find(account, &governor) && governor.invitation_to_me) {
        online_society_answer(governor.invitation_to_me, 1);
    } else {
        online_notices_add(ONLINE_NOTICE_BAD, translation_for(TR_ONLINE_REPLY_OFFER_GONE));
    }
}

static void show_governor(int64_t account)
{
    if (online_session_place() != ONLINE_PLACE_BATTLE) {
        window_online_diplomacy_show_governor(account);
    }
}

static void answer_message(int64_t with)
{
    if (online_session_place() != ONLINE_PLACE_BATTLE) {
        window_online_diplomacy_show_talk(with);
    }
}

/** The button leads to the diplomacy, which has to wait while there is a battle */
static void add_with_way(online_notice_kind kind, const uint8_t *text, translation_key button,
    void (*on_click)(int64_t id), int64_t id)
{
    if (online_session_place() == ONLINE_PLACE_BATTLE) {
        online_notices_add(kind, text);
    } else {
        online_notices_add_with_button(kind, text, button, on_click, id);
    }
}

/* ---- What happened ---- */

static const uint8_t *quote(const char *message)
{
    static uint8_t text[MAX_QUOTE + 4];
    string_copy(online_text_from_utf8(message), text, MAX_QUOTE + 4);
    if (string_length(text) > MAX_QUOTE) {
        string_copy(string_from_ascii("..."), &text[MAX_QUOTE], 4);
    }
    return text;
}

static void announce_peace_offer(int64_t account, const char *name)
{
    online_notices_add_with_button(ONLINE_NOTICE_GOOD, online_text(TR_ONLINE_PEACE_OFFERED,
        online_text_from_utf8(name), 0, 0), TR_ONLINE_ACCEPT, accept_peace, account);
}

static void announce_invitation(int64_t account, const char *name, const char *alliance)
{
    online_notices_add_with_button(ONLINE_NOTICE_GOOD, online_text(TR_ONLINE_INVITED, online_text_from_utf8(name),
        online_text_from_utf8(alliance), 0), TR_ONLINE_ACCEPT, accept_invitation, account);
}

static void announce_message(const cn_event *event)
{
    int64_t with = event->extra ? 0 : event->id;
    if (window_online_talk_shows(with) || !event->text[0]) {
        return;
    }
    const uint8_t *text = online_text(event->extra ? TR_ONLINE_ALLIANCE_SAYS : TR_ONLINE_CHAT_LINE,
        online_text_from_utf8(event->name), quote(event->text), 0);
    add_with_way(ONLINE_NOTICE_INFO, text, TR_ONLINE_ANSWER, answer_message, with);
}

/** Both governors are told, each with the name of the other's city */
static void announce_goods(const cn_event *event)
{
    const online_city *destination = online_empire_find_city(event->city);
    int is_receiver = destination && destination->net.mine;
    int has_arrived = event->value == CN_SOCIETY_GOODS_ARRIVED;
    translation_key key = is_receiver ? (has_arrived ? TR_ONLINE_GIFT_RECEIVED : TR_ONLINE_GIFT_COMES) :
        has_arrived ? TR_ONLINE_GIFT_DELIVERED : TR_ONLINE_GIFT_LEFT;
    online_notices_add(ONLINE_NOTICE_GOOD, online_text(key, online_empire_city_name(is_receiver ? event->id :
        event->city), online_text_number(event->extra), online_text_resource(event->resource)));
}

void online_society_handle_event(const cn_event *event)
{
    const uint8_t *name = online_text_from_utf8(event->name);
    switch (event->value) {
        case CN_SOCIETY_PACT_OFFERED:
            announce_peace_offer(event->id, event->name);
            break;
        case CN_SOCIETY_PACT_MADE:
            online_notices_add(ONLINE_NOTICE_GOOD, online_text(TR_ONLINE_PEACE_MADE, name, 0, 0));
            break;
        case CN_SOCIETY_PACT_ENDING:
            add_with_way(ONLINE_NOTICE_BAD, online_text(TR_ONLINE_PEACE_ENDING, name,
                online_text_until_short(event->time), 0), TR_ONLINE_SEE, show_governor, event->id);
            break;
        case CN_SOCIETY_PACT_OVER:
            online_notices_add(ONLINE_NOTICE_BAD, online_text(TR_ONLINE_PEACE_OVER, name, 0, 0));
            break;
        case CN_SOCIETY_INVITED:
            announce_invitation(event->id, event->name, event->text);
            break;
        case CN_SOCIETY_DECLINED:
            online_notices_add(ONLINE_NOTICE_INFO, online_text(TR_ONLINE_DECLINED, name, 0, 0));
            break;
        case CN_SOCIETY_MEMBER_JOINED:
            online_notices_add(ONLINE_NOTICE_GOOD, online_text(TR_ONLINE_MEMBER_JOINED, name, 0, 0));
            break;
        case CN_SOCIETY_MEMBER_LEFT:
            online_notices_add(ONLINE_NOTICE_INFO, online_text(TR_ONLINE_MEMBER_LEFT, name, 0, 0));
            break;
        case CN_SOCIETY_REMOVED:
            online_notices_add(ONLINE_NOTICE_BAD, online_text(TR_ONLINE_ALLIANCE_REMOVED,
                online_text_from_utf8(event->text), 0, 0));
            break;
        case CN_SOCIETY_FOUNDER:
            online_notices_add(ONLINE_NOTICE_INFO, translation_for(TR_ONLINE_ALLIANCE_FOUNDER));
            break;
        case CN_SOCIETY_MESSAGE:
            announce_message(event);
            break;
        case CN_SOCIETY_GOODS_LEFT:
        case CN_SOCIETY_GOODS_ARRIVED:
            announce_goods(event);
            break;
        case CN_SOCIETY_GOODS_MISSING:
            online_notices_add(ONLINE_NOTICE_BAD, online_text(TR_ONLINE_GIFT_MISSING,
                online_text_resource(event->resource), 0, 0));
            break;
        default:
            break;
    }
}

void online_society_greet(void)
{
    cn_society society;
    cn_society_get(&society);
    cn_governor governor;
    if (society.waiting == 1) {
        // the answer is one click away
        for (int i = 0; i < cn_governor_count(); i++) {
            if (!cn_governor_get(i, &governor)) {
                continue;
            }
            if (governor.offer_to_me) {
                announce_peace_offer(governor.account, governor.name);
            } else if (governor.invitation_to_me) {
                announce_invitation(governor.account, governor.name, governor.alliance_name);
            }
        }
    } else if (society.waiting) {
        add_with_way(ONLINE_NOTICE_GOOD, online_text(TR_ONLINE_WAITING_ANSWERS,
            online_text_number(society.waiting), 0, 0), TR_ONLINE_SEE, show_governor, 0);
    }
    if (society.unread) {
        int64_t with = 0;
        for (int i = 0; i < cn_governor_count() && !society.unread_alliance && !with; i++) {
            if (cn_governor_get(i, &governor) && governor.unread) {
                with = governor.account;
            }
        }
        add_with_way(ONLINE_NOTICE_INFO, online_text(TR_ONLINE_UNREAD_MESSAGES,
            online_text_number(society.unread), 0, 0), TR_ONLINE_SEE, answer_message, with);
    }
}

void online_society_forget_notices(void)
{
    // the end of a peace, with the id of a governor, is worth being told again
    const int64_t nobody = 0;
    online_notices_forget(accept_peace, 0);
    online_notices_forget(accept_invitation, 0);
    online_notices_forget(show_governor, &nobody);
    online_notices_forget(answer_message, 0);
}

void online_society_forget_messages(int64_t with)
{
    online_notices_forget(answer_message, &with);
}

int online_society_attention(void)
{
    cn_society society;
    cn_society_get(&society);
    return society.waiting + society.unread;
}

const uint8_t *online_society_title(void)
{
    int attention = online_society_attention();
    const uint8_t *title = translation_for(TR_ONLINE_DIPLOMACY);
    return attention ? online_text(TR_ONLINE_COUNTED, title, online_text_number(attention), 0) : title;
}

/* ---- What the player asks for ---- */

static const uint8_t *explain_message(int reply_code)
{
    return reply_code == CN_REPLY_REFUSED ? translation_for(TR_ONLINE_REPLY_SILENCE) : 0;
}

static const uint8_t *explain_offer(int reply_code)
{
    if (reply_code == CN_REPLY_LIMIT_REACHED) {
        return translation_for(TR_ONLINE_REPLY_PROPOSALS);
    }
    return explain_message(reply_code);
}

static const uint8_t *explain_invitation(int reply_code)
{
    if (reply_code == CN_REPLY_INVALID) {
        return translation_for(TR_ONLINE_REPLY_ALREADY_MEMBER);
    }
    cn_society society;
    cn_society_get(&society);
    if (reply_code == CN_REPLY_LIMIT_REACHED && cn_member_count(society.alliance) >= society.max_members) {
        return translation_for(TR_ONLINE_REPLY_ALLIANCE_FULL);
    }
    return explain_offer(reply_code);
}

static const uint8_t *explain_answer(int reply_code)
{
    switch (reply_code) {
        case CN_REPLY_NOT_FOUND:
            return translation_for(TR_ONLINE_REPLY_OFFER_GONE);
        case CN_REPLY_REFUSED:
            return translation_for(TR_ONLINE_REPLY_LEAVE_FIRST);
        case CN_REPLY_LIMIT_REACHED:
            return translation_for(TR_ONLINE_REPLY_ALLIANCE_FULL);
        default:
            return 0;
    }
}

static const uint8_t *explain_foundation(int reply_code)
{
    switch (reply_code) {
        case CN_REPLY_TAKEN:
            return translation_for(TR_ONLINE_REPLY_ALLIANCE_TAKEN);
        case CN_REPLY_INVALID:
            return translation_for(TR_ONLINE_ALLIANCE_NAME_MISSING);
        case CN_REPLY_REFUSED:
            return translation_for(TR_ONLINE_REPLY_LEAVE_FIRST);
        default:
            return 0;
    }
}

static const uint8_t *explain_goods(int reply_code)
{
    switch (reply_code) {
        case CN_REPLY_REFUSED:
            return translation_for(TR_ONLINE_REPLY_GOODS_REFUSED);
        case CN_REPLY_LIMIT_REACHED:
            return translation_for(goods.quantity > goods.left ? TR_ONLINE_REPLY_SENT_ENOUGH :
                TR_ONLINE_REPLY_RECEIVED_ENOUGH);
        default:
            return 0;
    }
}

static int ask(int request, void (*on_reply)(int reply_code, int64_t id), const uint8_t *(*explain)(int reply_code))
{
    if (request <= 0) {
        online_notices_add(ONLINE_NOTICE_BAD, translation_for(TR_ONLINE_NOT_CONNECTED));
        return 0;
    }
    online_session_await_explained(request, on_reply, explain);
    return request;
}

int online_society_offer_peace(int64_t account)
{
    return ask(cn_offer_pact(account), 0, explain_offer);
}

int online_society_end_peace(int64_t account)
{
    return ask(cn_end_pact(account), 0, 0);
}

int online_society_answer(int64_t proposal, int is_accepted)
{
    return ask(cn_answer_proposal(proposal, is_accepted), 0, explain_answer);
}

int online_society_withdraw(int64_t proposal)
{
    return ask(cn_withdraw_proposal(proposal), 0, explain_answer);
}

int online_society_invite(int64_t account)
{
    return ask(cn_invite(account), 0, explain_invitation);
}

int online_society_leave_alliance(void)
{
    return ask(cn_leave_alliance(), 0, 0);
}

int online_society_remove_member(int64_t account)
{
    return ask(cn_remove_member(account), 0, 0);
}

int online_society_silence(int64_t account, int is_silent)
{
    return ask(cn_silence(account, is_silent), 0, 0);
}

int online_society_write(int64_t with, const char *text, void (*on_reply)(int reply_code, int64_t id))
{
    return ask(cn_send_message(with, text), on_reply, explain_message);
}

int online_society_found_alliance(const char *name, void (*on_reply)(int reply_code, int64_t id))
{
    return ask(cn_found_alliance(name), on_reply, explain_foundation);
}

int online_society_send_goods(int64_t from, int64_t to, int resource, int quantity,
    void (*on_reply)(int reply_code, int64_t id))
{
    cn_governor governor;
    goods.quantity = quantity;
    goods.left = online_society_goods_left(cn_governor_of_city(to, &governor) && governor.peace == CN_PEACE_ALLIED);
    return ask(cn_send_goods(from, to, resource, quantity), on_reply, explain_goods);
}

const uint8_t *online_society_notice_time(void)
{
    cn_society society;
    cn_society_get(&society);
    return online_text_until_short(cn_server_time() + society.peace_notice);
}

int online_society_goods_left(int is_allied)
{
    cn_society society;
    cn_society_get(&society);
    return is_allied ? society.goods_left_to_allies : society.goods_left;
}
