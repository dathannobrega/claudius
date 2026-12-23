#include "goals.h"

#include "game/resource.h"
#include "online/client/empire.h"
#include "online/client/notices.h"
#include "online/client/session.h"
#include "online/client/text.h"

int64_t online_goals_city(void)
{
    if (online_session_place() == ONLINE_PLACE_CITY) {
        return online_session_place_id();
    }
    const online_city *city = online_empire_first_own_city();
    return city ? city->net.id : 0;
}

int online_goals_percent(const cn_roman_request *request)
{
    return request->target > 0 ? (int) ((int64_t) request->progress * 100 / request->target) : 0;
}

int online_goals_icon(const cn_roman_request *request)
{
    switch (request->kind) {
        case CN_REQUEST_FOOD:
            return RESOURCE_WHEAT;
        case CN_REQUEST_LEGIONS:
        case CN_REQUEST_VICTORY:
            return RESOURCE_WEAPONS;
        default:
            return request->resource;
    }
}

static int comes_before(const cn_roman_request *request, const cn_roman_request *other)
{
    if (request->step && other->step) {
        return request->step < other->step;
    }
    if (request->step || other->step) {
        return request->step != 0;
    }
    return online_goals_percent(request) > online_goals_percent(other);
}

int online_goals_next_request(int64_t city, cn_roman_request *request)
{
    int is_found = 0;
    for (int i = 0; i < cn_roman_request_count(); i++) {
        cn_roman_request other;
        if (cn_roman_request_get(i, &other) && other.city == city && (!is_found || comes_before(&other, request))) {
            *request = other;
            is_found = 1;
        }
    }
    return is_found;
}

const uint8_t *online_goals_request(int kind, int step, int resource, int target)
{
    const uint8_t *number = online_text_number(target);
    int is_any = resource <= RESOURCE_NONE || resource >= RESOURCE_ALL;
    switch (kind) {
        case CN_REQUEST_PEOPLE:
            return online_text(step == 1 ? TR_ONLINE_REQUEST_SETTLERS : TR_ONLINE_REQUEST_PEOPLE, number, 0, 0);
        case CN_REQUEST_FOOD:
            return translation_for(TR_ONLINE_REQUEST_FOOD);
        case CN_REQUEST_SELL:
            return is_any ? translation_for(TR_ONLINE_REQUEST_SELL_ANY) :
                online_text(TR_ONLINE_REQUEST_SELL, number, online_text_resource(resource), 0);
        case CN_REQUEST_BUY:
            return is_any ? translation_for(TR_ONLINE_REQUEST_BUY_ANY) :
                online_text(TR_ONLINE_REQUEST_BUY, number, online_text_resource(resource), 0);
        case CN_REQUEST_LEGIONS:
            return translation_for(TR_ONLINE_REQUEST_LEGIONS);
        case CN_REQUEST_CULTURE:
            return online_text(TR_ONLINE_REQUEST_CULTURE, number, 0, 0);
        case CN_REQUEST_PROSPERITY:
            return online_text(TR_ONLINE_REQUEST_PROSPERITY, number, 0, 0);
        case CN_REQUEST_PARTNERS:
            return online_text(TR_ONLINE_REQUEST_PARTNERS, number, 0, 0);
        case CN_REQUEST_VICTORY:
            return translation_for(TR_ONLINE_REQUEST_VICTORY);
        case CN_REQUEST_TAXES:
            return online_text(TR_ONLINE_REQUEST_TAXES, number, 0, 0);
        default:
            return translation_for(TR_ONLINE_GOALS);
    }
}

const uint8_t *online_goals_request_help(const cn_roman_request *request)
{
    int is_any = request->resource <= RESOURCE_NONE || request->resource >= RESOURCE_ALL;
    switch (request->kind) {
        case CN_REQUEST_PEOPLE:
            return translation_for(request->step == 1 ? TR_ONLINE_REQUEST_SETTLERS_HELP :
                TR_ONLINE_REQUEST_PEOPLE_HELP);
        case CN_REQUEST_FOOD:
            return translation_for(TR_ONLINE_REQUEST_FOOD_HELP);
        case CN_REQUEST_SELL:
            return translation_for(is_any ? TR_ONLINE_REQUEST_SELL_ANY_HELP : TR_ONLINE_REQUEST_SELL_HELP);
        case CN_REQUEST_BUY:
            return translation_for(is_any ? TR_ONLINE_REQUEST_BUY_ANY_HELP : TR_ONLINE_REQUEST_BUY_HELP);
        case CN_REQUEST_LEGIONS:
            return translation_for(TR_ONLINE_REQUEST_LEGIONS_HELP);
        case CN_REQUEST_CULTURE:
            return translation_for(TR_ONLINE_REQUEST_CULTURE_HELP);
        case CN_REQUEST_PROSPERITY:
            return translation_for(TR_ONLINE_REQUEST_PROSPERITY_HELP);
        case CN_REQUEST_PARTNERS:
            return translation_for(TR_ONLINE_REQUEST_PARTNERS_HELP);
        case CN_REQUEST_VICTORY:
            return translation_for(TR_ONLINE_REQUEST_VICTORY_HELP);
        case CN_REQUEST_TAXES:
            return translation_for(TR_ONLINE_REQUEST_TAXES_HELP);
        default:
            return 0;
    }
}

const uint8_t *online_goals_ranking(int ranking)
{
    static const translation_key names[CN_RANKING_MAX] = {
        TR_ONLINE_RANKING_PEOPLE, TR_ONLINE_RANKING_TRADE, TR_ONLINE_RANKING_CULTURE, TR_ONLINE_RANKING_WAR,
        TR_ONLINE_RANKING_GLORY, TR_ONLINE_RANKING_BUILDERS
    };
    return translation_for(ranking >= 0 && ranking < CN_RANKING_MAX ? names[ranking] : TR_ONLINE_GOALS);
}

const uint8_t *online_goals_title(int ranking, int place)
{
    // in words, because the fonts of the game have no ordinal signs
    static const translation_key titles[] = {
        TR_ONLINE_GOALS_TITLE_FIRST, TR_ONLINE_GOALS_TITLE_SECOND, TR_ONLINE_GOALS_TITLE_THIRD
    };
    int index = place < 1 ? 0 : place > 3 ? 2 : place - 1;
    return online_text(titles[index], online_goals_ranking(ranking), 0, 0);
}

void online_goals_handle_event(const cn_event *event)
{
    const uint8_t *text;
    switch (event->side) {
        case CN_GOAL_FULFILLED:
            text = online_goals_request((int) event->id, event->request, event->resource, (int) event->time);
            if (event->value > 0) {
                text = online_text(TR_ONLINE_GOALS_FULFILLED, text, online_text_number(event->value),
                    online_text_number(event->extra));
            } else {
                text = online_text(TR_ONLINE_GOALS_FULFILLED_UNPAID, text, online_text_number(event->extra), 0);
            }
            online_notices_add(ONLINE_NOTICE_GOOD, text);
            break;
        case CN_GOAL_TITLE:
            online_notices_add(ONLINE_NOTICE_GOOD, online_text(TR_ONLINE_GOALS_TITLE_WON,
                online_text_number(event->id), online_goals_title(event->extra, (int) event->value), 0));
            break;
        case CN_GOAL_SEASON_OVER:
            online_notices_add(ONLINE_NOTICE_INFO, online_text(TR_ONLINE_GOALS_SEASON_OVER,
                online_text_number(event->value), 0, 0));
            break;
        default:
            break;
    }
}
