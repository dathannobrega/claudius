#include "fake_net.h"

#include "game/resource.h"

#include <stdio.h>
#include <string.h>

/* The part of net.h about seasons, rankings and what Rome asks for in the invented empire */

#define HOUR 3600000ll
#define NUM_TITLES (3 * CN_RANKING_MAX)
#define NUM_SEASONS 6
#define NUM_TOP 10

typedef enum {
    GOALS_USUAL = 0,
    GOALS_STEPS,
    GOALS_MANY,          /* as many as the configuration of a server allows */
    GOALS_ENOUGH,        /* enough for today */
    GOALS_NOT_YET
} situation;

static struct {
    situation situation;
    int is_first_season;
    int is_first;        /* the player, in every ranking */
    int num_exchanged;
    int64_t exchange;
    int has_rankings;
    int has_hall;
} data;

static const cn_roman_request usual[] = {
    { 1, 0, CN_REQUEST_SELL, RESOURCE_WHEAT, 25, 16, 346, 10, 0 },
    { 2, 0, CN_REQUEST_PEOPLE, 0, 2250, 1960, 346, 10, 0 },
    { 3, 0, CN_REQUEST_BUY, RESOURCE_MARBLE, 8, 0, 400, 10, 0 },
    { 4, 0, CN_REQUEST_VICTORY, 0, 1, 0, 400, 30, 0 },
    { 5, 0, CN_REQUEST_PROSPERITY, 0, 45, 38, 400, 12, 0 },
    { 6, 0, CN_REQUEST_CULTURE, 0, 60, 52, 346, 10, 0 },
    { 7, 0, CN_REQUEST_PARTNERS, 0, 3, 1, 400, 15, 0 }
};

static const cn_roman_request steps[] = {
    { 11, 0, CN_REQUEST_PEOPLE, 0, 50, 12, 150, 5, 1 },
    { 12, 0, CN_REQUEST_FOOD, 0, 1, 0, 150, 5, 2 },
    { 13, 0, CN_REQUEST_SELL, 0, 1, 0, 150, 5, 3 },
    { 14, 0, CN_REQUEST_BUY, 0, 1, 0, 150, 5, 4 },
    { 15, 0, CN_REQUEST_PEOPLE, 0, 500, 160, 150, 5, 5 },
    { 16, 0, CN_REQUEST_TAXES, 0, 50, 12, 150, 5, 6 },
    { 17, 0, CN_REQUEST_LEGIONS, 0, 1, 0, 150, 5, 7 }
};

static int64_t own_city(void)
{
    for (int i = 0; i < cn_city_count(); i++) {
        cn_city city;
        if (cn_city_get(i, &city) && city.mine) {
            return city.id;
        }
    }
    return 0;
}

/** Governors in an order of their own for each number */
static void name_of(int number, char *name)
{
    cn_city city;
    int count = cn_city_count();
    for (int i = 0; i < count; i++) {
        if (cn_city_get((number * 7 + i) % count, &city) && !city.mine) {
            snprintf(name, CN_NAME_SIZE, "%s", city.owner);
            return;
        }
    }
}

static cn_title title_of(int season, int index)
{
    cn_title title;
    memset(&title, 0, sizeof(title));
    title.season = season;
    title.ranking = index / 3;
    title.place = index % 3 + 1;
    title.value = (title.ranking == CN_RANKING_TRADE || title.ranking == CN_RANKING_BUILDERS ? 84000 : 190) / (title.place + season % 3);
    name_of(season * 5 + index, title.name);
    if (season % 2 && index == 4) {
        title.mine = 1;
        snprintf(title.name, CN_NAME_SIZE, "Quintus");
    }
    return title;
}

static void command_fulfil(int paid)
{
    cn_event *event = fake_net_event(CN_EVENT_GOALS);
    event->side = CN_GOAL_FULFILLED;
    event->city = own_city();
    event->value = paid;
    event->extra = 10;
    event->id = CN_REQUEST_SELL;
    event->resource = RESOURCE_WHEAT;
    event->time = 25;
}

void fake_goals_command(const char *command)
{
    if (strcmp(command, "steps") == 0) {
        data.situation = GOALS_STEPS;
    } else if (strcmp(command, "last steps") == 0) {
        data.situation = GOALS_STEPS;
        data.num_exchanged = 4;
    } else if (strcmp(command, "many") == 0) {
        data.situation = GOALS_MANY;
    } else if (strcmp(command, "enough") == 0) {
        data.situation = GOALS_ENOUGH;
    } else if (strcmp(command, "not yet") == 0) {
        data.situation = GOALS_NOT_YET;
    } else if (strcmp(command, "usual") == 0) {
        memset(&data, 0, sizeof(data));
    } else if (strcmp(command, "fulfil") == 0) {
        command_fulfil(346);
    } else if (strcmp(command, "fulfil unpaid") == 0) {
        command_fulfil(0);
    } else if (strcmp(command, "first season") == 0) {
        data.is_first_season = 1;
    } else if (strcmp(command, "first") == 0) {
        data.is_first = 1;
    } else if (strcmp(command, "season") == 0) {
        cn_event *event = fake_net_event(CN_EVENT_GOALS);
        event->side = CN_GOAL_SEASON_OVER;
        event->value = NUM_SEASONS;
        event = fake_net_event(CN_EVENT_GOALS);
        event->side = CN_GOAL_TITLE;
        event->value = 2;
        event->extra = CN_RANKING_TRADE;
        event->id = NUM_SEASONS;
    }
}

int cn_goals_get(cn_goals *out)
{
    cn_goals goals = { data.is_first_season ? 1 : NUM_SEASONS + 1, cn_server_time() + 300 * HOUR, 45, 1230 };
    *out = goals;
    return 1;
}

int cn_roman_request_count(void)
{
    if (!own_city() || data.situation == GOALS_NOT_YET) {
        return 0;
    }
    return data.situation == GOALS_MANY ? 5 : data.situation == GOALS_ENOUGH ? 1 : 3;
}

int cn_roman_request_get(int index, cn_roman_request *out)
{
    if (index < 0 || index >= cn_roman_request_count()) {
        return 0;
    }
    index += data.num_exchanged;
    *out = data.situation == GOALS_STEPS ? steps[index % CN_FIRST_STEPS] : usual[index % 7];
    out->city = own_city();
    return 1;
}

int cn_requests_state_get(int64_t city, cn_requests_state *out)
{
    if (!city || city != own_city()) {
        return 0;
    }
    cn_requests_state state = { city, 0, data.exchange, 2076, 12000 };
    if (data.situation == GOALS_ENOUGH) {
        state.next = cn_server_time() + 5 * HOUR;
    } else if (data.situation == GOALS_STEPS || data.situation == GOALS_NOT_YET) {
        state.paid = 0;
    }
    *out = state;
    return 1;
}

int cn_exchange_request(int64_t id)
{
    if (data.exchange > cn_server_time()) {
        return fake_net_reply(CN_REPLY_COOLDOWN);
    }
    data.num_exchanged++;
    data.exchange = cn_server_time() + 12 * HOUR;
    return fake_net_reply(CN_REPLY_OK);
}

int cn_ask_rankings(void)
{
    data.has_rankings = 1;
    return fake_net_reply(CN_REPLY_OK);
}

int cn_standing_count(void)
{
    // in the first season nobody has fought yet
    int rankings = data.is_first_season ? CN_RANKING_WAR : CN_RANKING_MAX;
    return data.has_rankings ? rankings * (NUM_TOP + 1) : 0;
}

int cn_standing_get(int index, cn_standing *out)
{
    if (index < 0 || index >= cn_standing_count()) {
        return 0;
    }
    static const int64_t best[CN_RANKING_MAX] = { 11840, 96400, 171, 430, 385, 52300 };
    memset(out, 0, sizeof(cn_standing));
    out->ranking = index / (NUM_TOP + 1);
    out->place = index % (NUM_TOP + 1) + 1;
    out->value = best[out->ranking] / (out->place + 1);
    int own_place = data.is_first ? 1 : out->ranking == CN_RANKING_TRADE ? 4 : NUM_TOP + 1;
    if (out->place == own_place) {
        out->mine = 1;
        if (own_place <= NUM_TOP) {
            snprintf(out->name, CN_NAME_SIZE, "Quintus");
        } else {
            out->place = 37;
            out->value /= 4;
        }
    } else {
        name_of(index, out->name);
    }
    return 1;
}

int cn_title_count(void)
{
    return data.is_first_season ? 0 : NUM_TITLES;
}

int cn_title_get(int index, cn_title *out)
{
    if (index < 0 || index >= cn_title_count()) {
        return 0;
    }
    *out = title_of(NUM_SEASONS, index);
    return 1;
}

int cn_title_of_city(int64_t city, cn_title *out)
{
    for (int i = 0; i < cn_city_count(); i++) {
        cn_city other;
        if (!cn_city_get(i, &other) || other.id != city) {
            continue;
        }
        for (int title = 0; title < cn_title_count(); title++) {
            cn_title_get(title, out);
            if (other.mine ? title == 4 : !other.neighbour && strcmp(out->name, other.owner) == 0) {
                return 1;
            }
        }
    }
    return 0;
}

int cn_ask_hall(void)
{
    data.has_hall = 1;
    return fake_net_reply(CN_REPLY_OK);
}

int cn_hall_count(void)
{
    return data.has_hall && !data.is_first_season ? NUM_SEASONS * NUM_TITLES : 0;
}

int cn_hall_get(int index, cn_title *out)
{
    if (index < 0 || index >= cn_hall_count()) {
        return 0;
    }
    *out = title_of(NUM_SEASONS - index / NUM_TITLES, index % NUM_TITLES);
    return 1;
}
