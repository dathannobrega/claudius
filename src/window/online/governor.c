#include "governor.h"

#include "core/string.h"
#include "online/client/empire.h"
#include "online/client/society.h"
#include "online/client/text.h"
#include "window/online/diplomacy.h"
#include "window/online/send_goods.h"
#include "window/online/ui.h"
#include "window/popup_dialog.h"

#define BUTTON_HEIGHT 25
#define ROW_HEIGHT 29

static int64_t account_to_end;

static void on_end_confirmed(int is_accepted, int is_checked)
{
    if (is_accepted) {
        online_society_end_peace(account_to_end);
    }
}

static void ask_to_end_peace(const cn_governor *governor)
{
    static uint8_t text[ONLINE_TEXT_SIZE];
    account_to_end = governor->account;
    string_copy(online_text(TR_ONLINE_END_PEACE_TEXT, online_text_from_utf8(governor->name),
        online_society_notice_time(), 0), text, ONLINE_TEXT_SIZE);
    window_popup_dialog_show_confirmation(translation_for(TR_ONLINE_END_PEACE_QUESTION), text, 0, on_end_confirmed);
}

/** @return 1 if another window is open now */
static int peace_button(const cn_governor *governor, int x, int y, int width, const uint8_t *why_not)
{
    translation_key text = TR_ONLINE_OFFER_PEACE;
    int flags = 0;
    int is_in_force = governor->peace == CN_PEACE_PACT;
    if (governor->peace == CN_PEACE_ALLIED) {
        text = TR_ONLINE_PEACE;
        why_not = translation_for(TR_ONLINE_ALLY_HELP);
    } else if (is_in_force) {
        text = TR_ONLINE_END_PEACE;
        why_not = 0; // whoever is silenced must be able to know it
    } else if (governor->offer_to_me) {
        text = TR_ONLINE_ACCEPT_PEACE;
        flags = UI_NEWS;
    } else if (governor->offer_by_me) {
        text = TR_ONLINE_WITHDRAW_PEACE;
    } else if (governor->peace == CN_PEACE_ENDING) {
        text = TR_ONLINE_KEEP_PEACE;
    }
    if (!ui_button_unless("peace", x, y, width, BUTTON_HEIGHT, translation_for(text), flags, why_not)) {
        return 0;
    }
    if (is_in_force) {
        ask_to_end_peace(governor);
        return 1;
    }
    ui_button_waits("peace", governor->offer_to_me ? online_society_answer(governor->offer_to_me, 1) :
        governor->offer_by_me ? online_society_withdraw(governor->offer_by_me) :
        online_society_offer_peace(governor->account));
    return 0;
}

static int invitation_button(const cn_governor *governor, int x, int y, int width, const uint8_t *why_not)
{
    cn_society society;
    cn_society_get(&society);
    translation_key text = TR_ONLINE_INVITE;
    int flags = 0;
    if (governor->peace == CN_PEACE_ALLIED) {
        text = TR_ONLINE_ALLY;
        why_not = translation_for(TR_ONLINE_ALLY_HELP);
    } else if (governor->invitation_to_me) {
        text = TR_ONLINE_ACCEPT_INVITATION;
        flags = UI_NEWS;
    } else if (governor->invitation_by_me) {
        text = TR_ONLINE_WITHDRAW_INVITATION;
    } else if (!society.alliance) {
        ui_tooltip(x, y, width, BUTTON_HEIGHT, translation_for(TR_ONLINE_INVITE_NEEDS_ALLIANCE));
    } else if (cn_member_count(society.alliance) >= society.max_members) {
        why_not = why_not ? why_not : translation_for(TR_ONLINE_REPLY_ALLIANCE_FULL);
    }
    if (!ui_button_unless("invite", x, y, width, BUTTON_HEIGHT, translation_for(text), flags, why_not)) {
        return 0;
    }
    if (!governor->invitation_to_me && !governor->invitation_by_me && !society.alliance) {
        window_online_diplomacy_show_alliances();
        return 1;
    }
    ui_button_waits("invite", governor->invitation_to_me ? online_society_answer(governor->invitation_to_me, 1) :
        governor->invitation_by_me ? online_society_withdraw(governor->invitation_by_me) :
        online_society_invite(governor->account));
    return 0;
}

online_governor_action window_online_governor_buttons(const cn_governor *governor, int64_t city, int x, int y,
    int width)
{
    const uint8_t *needs_city = online_empire_first_own_city() ? 0 : translation_for(TR_ONLINE_DIPLOMACY_NEEDS_CITY);
    const uint8_t *why_not = needs_city ? needs_city :
        governor->silenced ? translation_for(TR_ONLINE_SILENCE_EXPLANATION) : 0;
    int half = (width - 4) / 2;
    int right = x + width - half;
    if (ui_button_unless("write", x, y, half, BUTTON_HEIGHT, translation_for(TR_ONLINE_WRITE), 0, needs_city)) {
        return ONLINE_GOVERNOR_WRITE;
    }
    if (ui_button_unless("send goods", right, y, half, BUTTON_HEIGHT, translation_for(TR_ONLINE_SEND_GOODS), 0,
        why_not)) {
        window_online_send_goods_show(city);
        return ONLINE_GOVERNOR_ELSEWHERE;
    }
    y += ROW_HEIGHT;
    if (peace_button(governor, x, y, half, why_not) || invitation_button(governor, right, y, half, why_not)) {
        return ONLINE_GOVERNOR_ELSEWHERE;
    }
    return ONLINE_GOVERNOR_NOTHING;
}

const uint8_t *window_online_governor_peace(const cn_governor *governor)
{
    switch (governor->peace) {
        case CN_PEACE_ALLIED:
            return translation_for(TR_ONLINE_ALLY);
        case CN_PEACE_PACT:
            return translation_for(TR_ONLINE_PEACE);
        case CN_PEACE_ENDING:
            return online_text(TR_ONLINE_PEACE_LEFT, online_text_until_short(governor->peace_ends), 0, 0);
        default:
            return translation_for(TR_ONLINE_NO_PEACE);
    }
}
