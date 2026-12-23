#include "works.h"

#include "game/resource.h"
#include "online/client/empire.h"
#include "online/client/goods.h"
#include "online/client/notices.h"
#include "online/client/session.h"
#include "online/client/text.h"
#include "online/sim.h"
#include "window/online/goals.h"

/** Unless less is left to give */
#define LEAST_DENARII 100
#define NUM_NAMED_STAGES 3
#define NAMED_BUILDERS 3

const uint8_t *online_works_name(int kind, const char *place)
{
    return online_text(kind == CN_WORK_LIGHTHOUSE ? TR_ONLINE_WORK_LIGHTHOUSE : TR_ONLINE_WORK_ROAD,
        online_text_from_utf8(place), 0, 0);
}

const uint8_t *online_works_stage(int kind, int stage, int stages)
{
    static const translation_key names[CN_WORK_KIND_MAX][NUM_NAMED_STAGES] = {
        { TR_ONLINE_WORK_FOUNDATIONS, TR_ONLINE_WORK_TOWER, TR_ONLINE_WORK_FIRE },
        { TR_ONLINE_WORK_ROADBED, TR_ONLINE_WORK_PAVING, TR_ONLINE_WORK_BRIDGES }
    };
    const uint8_t *number = online_text_number(stage);
    const uint8_t *last = online_text_number(stages);
    // a server may build in another number of stages, and then these names are not theirs
    if (stages != NUM_NAMED_STAGES || stage < 1 || stage > stages || kind < 0 || kind >= CN_WORK_KIND_MAX) {
        return online_text(TR_ONLINE_WORK_STAGE, number, last, 0);
    }
    return online_text(TR_ONLINE_WORK_STAGE_NAMED, number, last, translation_for(names[kind][stage - 1]));
}

const uint8_t *online_works_faster(int kind, int percent)
{
    return online_text(kind == CN_WORK_LIGHTHOUSE ? TR_ONLINE_WORK_FASTER_SEA : TR_ONLINE_WORK_FASTER_LAND,
        online_text_number(percent), 0, 0);
}

const uint8_t *online_works_quantity(int resource, int quantity)
{
    const uint8_t *number = online_text_number(quantity);
    return resource ? online_text(TR_ONLINE_WORK_LOADS, number, online_text_resource(resource), 0) :
        online_text(TR_ONLINE_GOALS_DENARII, number, 0, 0);
}

static const uint8_t *add_name(const uint8_t *names, const char *name)
{
    const uint8_t *text = online_text_from_utf8(name);
    return names ? online_text(TR_ONLINE_WORK_AND, names, text, 0) : text;
}

const uint8_t *online_works_first_builders(void)
{
    const uint8_t *names = 0;
    for (int i = 0; i < cn_work_builder_count() && i < NAMED_BUILDERS; i++) {
        cn_standing builder;
        if (cn_work_builder_get(i, &builder)) {
            names = add_name(names, builder.name);
        }
    }
    return names ? online_text(TR_ONLINE_WORK_FIRST_BUILDERS, names, 0, 0) : 0;
}

const uint8_t *online_works_monument_builders(const cn_monument *monument)
{
    const uint8_t *names = 0;
    for (int i = 0; i < CN_WORK_BUILDERS && monument->builders[i][0]; i++) {
        names = add_name(names, monument->builders[i]);
    }
    return names ? online_text(TR_ONLINE_WORK_FIRST_BUILDERS, names, 0, 0) : 0;
}

int online_works_is_ready(const cn_work *work)
{
    return work->stage > work->stages;
}

int online_works_is_open(const cn_work *work)
{
    return !online_works_is_ready(work) && work->opens <= cn_server_time();
}

int online_works_percent(void)
{
    int percent = 0;
    int count = 0;
    for (int i = 0; i < cn_work_need_count(); i++) {
        cn_work_need need;
        if (cn_work_need_get(i, &need) && need.asked > 0) {
            int given = need.given < need.asked ? need.given : need.asked;
            percent += (int) ((int64_t) given * 100 / need.asked);
            count++;
        }
    }
    return count ? percent / count : 0;
}

int online_works_is_limited(const cn_work *work)
{
    return cn_server_time() < work->limited_until;
}

int online_works_left(const cn_work *work, const cn_work_need *need)
{
    // what is on its way from others is not known, and the server takes less then
    int left = need->asked - need->given - need->on_way;
    int allowed = need->most - need->mine - need->on_way;
    if (online_works_is_limited(work) && allowed < left) {
        left = allowed;
    }
    return left > 0 ? left : 0;
}

int online_works_least(const cn_work *work, const cn_work_need *need)
{
    int left = online_works_left(work, need);
    return need->resource ? 1 : left < LEAST_DENARII ? left : LEAST_DENARII;
}

int online_works_stored(int resource)
{
    if (!online_session_is_open() || online_session_place() != ONLINE_PLACE_CITY) {
        return -1;
    }
    if (resource) {
        return online_goods_available(online_session_place_id(), resource);
    }
    sim_summary summary;
    if (sim_get_summary(&summary) != SIM_OK) {
        return -1;
    }
    return summary.treasury > 0 ? summary.treasury : 0;
}

static const uint8_t *explain_refusal(int reply_code)
{
    switch (reply_code) {
        case CN_REPLY_LIMIT_REACHED:
            return translation_for(TR_ONLINE_WORK_REPLY_LIMIT);
        case CN_REPLY_REFUSED:
            return translation_for(TR_ONLINE_WORK_REPLY_CLOSED);
        default:
            return 0;
    }
}

int online_works_give(int64_t city, int resource, int quantity)
{
    int request = cn_give_to_work(city, resource, quantity);
    online_session_await_explained(request, 0, explain_refusal);
    return request;
}

static void show_work(int64_t id)
{
    window_online_goals_show_great_work();
}

void online_works_was_seen(void)
{
    online_notices_forget(show_work, 0);
}

static void tell_stage_begins(const cn_event *event)
{
    const uint8_t *text = online_text(TR_ONLINE_WORK_STAGE_BEGINS, online_works_name((int) event->id, event->name),
        online_text_number(event->value), online_text_number(event->extra));
    if (online_session_place() == ONLINE_PLACE_BATTLE) {
        online_notices_add(ONLINE_NOTICE_INFO, text);
    } else {
        online_notices_add_with_button(ONLINE_NOTICE_INFO, text, TR_ONLINE_WORK_SEE, show_work, 0);
    }
}

static void tell_stage_done(const cn_event *event)
{
    const uint8_t *text = online_text(TR_ONLINE_WORK_STAGE_DONE, online_works_name((int) event->id, event->name),
        online_text_number(event->value), online_text_number(event->extra));
    if (event->request <= 0) {
        online_notices_add(ONLINE_NOTICE_INFO, text);
        return;
    }
    online_notices_add(ONLINE_NOTICE_GOOD, online_text(TR_ONLINE_WORK_STAGE_DONE_BY_YOU, text,
        online_works_faster((int) event->id, event->request), online_text_until(event->time)));
}

void online_works_handle_event(const cn_event *event)
{
    const uint8_t *city = online_empire_city_name(event->city);
    switch (event->side) {
        case CN_WORK_STAGE_BEGINS:
            tell_stage_begins(event);
            break;
        case CN_WORK_STAGE_DONE:
            tell_stage_done(event);
            break;
        case CN_WORK_GIVEN:
            online_notices_add(ONLINE_NOTICE_GOOD, online_text(event->extra > 0 ? TR_ONLINE_WORK_GIVEN :
                TR_ONLINE_WORK_GIVEN_NO_GLORY, city, online_works_quantity(event->resource, (int) event->value),
                online_text_number(event->extra)));
            break;
        case CN_WORK_MISSING:
            online_notices_add(ONLINE_NOTICE_BAD, event->resource ? online_text(TR_ONLINE_WORK_MISSING, city,
                online_text_resource(event->resource), 0) : online_text(TR_ONLINE_WORK_MISSING_DENARII, city, 0, 0));
            break;
        default:
            break;
    }
}
