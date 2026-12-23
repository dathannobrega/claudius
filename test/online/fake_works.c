#include "fake_net.h"

#include "game/resource.h"

#include <stdio.h>
#include <string.h>

/* The part of net.h about the great work in the invented empire */

#define HOUR 3600000ll
#define SEASON 7
#define MAX_NEEDS 6

typedef enum {
    WORK_BUILDING = 0,
    WORK_OPENS,          /* the stage has not begun */
    WORK_READY,
    WORK_NONE
} situation;

static struct {
    int is_set;
    situation situation;
    int kind;
    int is_unlimited;    /* the first week of the stage is over */
    int is_new;          /* nobody has given anything, and nothing was built before */
    int64_t value;
    int64_t builder_from;
    cn_work_need needs[MAX_NEEDS];
    int num_needs;
} data;

static const cn_work_need usual[] = {
    { RESOURCE_TIMBER, 60, 60, 36, 6, 0 },
    { RESOURCE_STONE, 480, 212, 90, 40, 0 },
    { RESOURCE_NONE, 72000, 31500, 13500, 2500, 0 }
};

static const cn_work_need many[] = {
    { RESOURCE_SAND, 640, 12, 120, 0, 0 },
    { RESOURCE_BRICKS, 480, 480, 90, 0, 0 },
    { RESOURCE_MARBLE, 125, 20, 24, 24, 0 },
    { RESOURCE_IRON, 300, 7, 57, 0, 0 },
    { RESOURCE_NONE, 1250000, 980500, 235000, 120000, 0 }
};

/** The first stage of a small empire, and one of a hundred governors */
static const cn_work_need small[] = {
    { RESOURCE_STONE, 3, 1, 1, 0, 0 },
    { RESOURCE_BRICKS, 1, 0, 1, 0, 0 },
    { RESOURCE_NONE, 460, 0, 60, 0, 0 }
};

static const cn_work_need large[] = {
    { RESOURCE_MARBLE, 10000, 9850, 3000, 1250, 0 },
    { RESOURCE_STONE, 12500, 11240, 3750, 1000, 1500 },
    { RESOURCE_NONE, 1250000, 1005000, 375000, 120000, 135000 }
};

static void set_needs(const cn_work_need *needs, int count)
{
    memcpy(data.needs, needs, count * sizeof(cn_work_need));
    data.num_needs = count;
}

static void set_usual(void)
{
    memset(&data, 0, sizeof(data));
    data.is_set = 1;
    data.value = 4100;
    data.builder_from = 11200;
    set_needs(usual, sizeof(usual) / sizeof(usual[0]));
}

static void prepare(void)
{
    if (!data.is_set) {
        set_usual();
    }
}

static int stage(void)
{
    return data.situation == WORK_READY ? 4 : data.is_new ? 1 : data.situation == WORK_OPENS ? 2 : 1 + !data.kind;
}

static cn_event *tell(int what)
{
    cn_event *event = fake_net_event(CN_EVENT_WORKS);
    event->side = what;
    event->id = data.kind;
    event->value = stage();
    event->extra = 3;
    snprintf(event->name, CN_NAME_SIZE, "%s", data.kind == CN_WORK_ROAD ? "Brundisium" : "Ostia");
    return event;
}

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

/** The city answers to all that it was asked for */
static void hand_over(void)
{
    for (int i = 0; i < data.num_needs; i++) {
        cn_work_need *need = &data.needs[i];
        if (!need->on_way) {
            continue;
        }
        cn_event *event = tell(CN_WORK_GIVEN);
        event->city = own_city();
        event->resource = need->resource;
        event->value = need->on_way;
        event->extra = need->resource ? need->on_way / 5 : need->on_way / 700;
        need->given += need->on_way;
        need->mine += need->on_way;
        data.value += need->resource ? need->on_way * 140 : need->on_way;
        need->on_way = 0;
    }
}

void fake_works_command(const char *command)
{
    prepare();
    if (strcmp(command, "usual") == 0) {
        set_usual();
    } else if (strcmp(command, "road") == 0) {
        data.kind = CN_WORK_ROAD;
    } else if (strcmp(command, "opens") == 0) {
        data.situation = WORK_OPENS;
        for (int i = 0; i < data.num_needs; i++) {
            cn_work_need need = { data.needs[i].resource };
            data.needs[i] = need;
        }
    } else if (strcmp(command, "ready") == 0) {
        data.situation = WORK_READY;
        data.num_needs = 0;
    } else if (strcmp(command, "none") == 0) {
        data.situation = WORK_NONE;
        data.num_needs = 0;
    } else if (strcmp(command, "new") == 0) {
        data.is_new = 1;
        data.value = 0;
        for (int i = 0; i < data.num_needs; i++) {
            data.needs[i].given = data.needs[i].mine = 0;
        }
    } else if (strcmp(command, "unlimited") == 0) {
        data.is_unlimited = 1;
    } else if (strcmp(command, "many") == 0) {
        set_needs(many, sizeof(many) / sizeof(many[0]));
    } else if (strcmp(command, "small") == 0) {
        set_needs(small, sizeof(small) / sizeof(small[0]));
        data.value = 0;
        data.builder_from = 90;
    } else if (strcmp(command, "large") == 0) {
        set_needs(large, sizeof(large) / sizeof(large[0]));
        data.value = 512000;
        data.builder_from = 1048500;
    } else if (strcmp(command, "hand over") == 0) {
        hand_over();
    } else if (strcmp(command, "begins") == 0) {
        tell(CN_WORK_STAGE_BEGINS);
    } else if (strcmp(command, "done") == 0) {
        tell(CN_WORK_STAGE_DONE);
    } else if (strcmp(command, "done by you") == 0) {
        cn_event *event = tell(CN_WORK_STAGE_DONE);
        event->request = 20;
        event->time = cn_server_time() + 1000 * HOUR;
    } else if (strcmp(command, "missing") == 0) {
        tell(CN_WORK_MISSING)->city = own_city();
        cn_event *event = tell(CN_WORK_MISSING);
        event->city = own_city();
        event->resource = RESOURCE_MARBLE;
    }
}

int cn_work_get(cn_work *out)
{
    prepare();
    if (data.situation == WORK_NONE) {
        return 0;
    }
    int64_t now = cn_server_time();
    cn_work work = {
        SEASON, data.kind, data.kind == CN_WORK_ROAD ? 497 : 407, data.kind == CN_WORK_ROAD ? 457 : 452, stage(), 3,
        now - 90 * HOUR, now + 78 * HOUR, now + 300 * HOUR, data.value, data.builder_from, 10, ""
    };
    if (data.situation == WORK_OPENS) {
        work.opens = now + 53 * HOUR;
        work.limited_until = now + 221 * HOUR;
        work.my_value = work.builder_from = 0;
    } else if (data.is_unlimited) {
        work.limited_until = now - HOUR;
    }
    snprintf(work.place, CN_NAME_SIZE, "%s", data.kind == CN_WORK_ROAD ? "Brundisium" : "Ostia");
    *out = work;
    return 1;
}

int cn_work_need_count(void)
{
    prepare();
    return data.num_needs;
}

int cn_work_need_get(int index, cn_work_need *out)
{
    if (index < 0 || index >= cn_work_need_count()) {
        return 0;
    }
    *out = data.needs[index];
    return 1;
}

int cn_work_builder_count(void)
{
    prepare();
    return data.is_new || data.situation == WORK_NONE ? 0 : 5;
}

int cn_work_builder_get(int index, cn_standing *out)
{
    static const struct {
        const char *name;
        int64_t value;
    } builders[] = {
        { "Livia Drusilla", 48600 }, { "Gaius Maecenas", 31200 }, { "Quintus", 26900 },
        { "Marcus Vipsanius Agrippa", 18450 }, { "Titus", 9200 }
    };
    if (index < 0 || index >= cn_work_builder_count()) {
        return 0;
    }
    memset(out, 0, sizeof(cn_standing));
    out->ranking = CN_RANKING_BUILDERS;
    out->place = index + 1;
    out->mine = index == 2;
    // the values fit those of the stage
    out->value = builders[index].value * data.builder_from / 11200;
    snprintf(out->name, CN_NAME_SIZE, "%s", builders[index].name);
    return 1;
}

int cn_work_boon_count(void)
{
    prepare();
    return data.is_new ? 0 : 2;
}

int cn_work_boon_get(int index, cn_work_boon *out)
{
    if (index < 0 || index >= cn_work_boon_count()) {
        return 0;
    }
    int64_t now = cn_server_time();
    cn_work_boon boons[] = {
        { CN_WORK_LIGHTHOUSE, 10, now + 972 * HOUR }, { CN_WORK_ROAD, 30, now + 2039 * HOUR }
    };
    *out = boons[index];
    return 1;
}

static const cn_monument monuments[] = {
    { 6, CN_WORK_ROAD, 497, 457, 3, 3, "Brundisium", { "Quintus", "Livia Drusilla", "Gaius Maecenas" } },
    { 5, CN_WORK_LIGHTHOUSE, 729, 736, 2, 3, "Alexandria", { "Livia Drusilla", "Titus", "" } },
    { 4, CN_WORK_ROAD, 595, 454, 1, 3, "Dyrrachium", { "Marcus Vipsanius Agrippa", "", "" } },
    { 3, CN_WORK_LIGHTHOUSE, 70, 601, 3, 3, "Gades", { "Titus", "Quintus", "Livia Drusilla" } },
    { 2, CN_WORK_ROAD, 188, 165, 3, 3, "Londinium", { "Titus", "Quintus", "Livia Drusilla" } },
    { 1, CN_WORK_LIGHTHOUSE, 407, 452, 2, 3, "Ostia", { "Gaius Maecenas", "Titus", "Quintus" } }
};

int cn_monument_count(void)
{
    prepare();
    return data.is_new ? 0 : sizeof(monuments) / sizeof(monuments[0]);
}

int cn_monument_get(int index, cn_monument *out)
{
    if (index < 0 || index >= cn_monument_count()) {
        return 0;
    }
    *out = monuments[index];
    return 1;
}

int cn_give_to_work(int64_t city, int32_t resource, int32_t quantity)
{
    prepare();
    if (fake_net_refuses()) {
        return fake_net_reply(CN_REPLY_LIMIT_REACHED);
    }
    for (int i = 0; i < data.num_needs; i++) {
        if (data.needs[i].resource == resource && data.situation == WORK_BUILDING) {
            data.needs[i].on_way += quantity;
            return fake_net_reply(CN_REPLY_OK);
        }
    }
    return fake_net_reply(CN_REPLY_REFUSED);
}
