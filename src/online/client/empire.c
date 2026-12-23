#include "empire.h"

#include "core/log.h"
#include "core/string.h"
#include "figure/formation.h"
#include "game/resource.h"
#include "online/client/geography.h"
#include "online/client/text.h"
#include "online/sim.h"

#include <stdlib.h>
#include <string.h>

#define MAX_REMEMBERED_CITIES 8

typedef struct {
    int64_t city;
    int count;
    online_legion legions[ONLINE_MAX_LEGIONS];
} city_legions;

static struct {
    int is_valid;
    online_slot *slots;
    int num_slots;
    int max_slots;
    float *map_x;                    /**< Of the slots in the order of the network library, for the next time */
    float *map_y;
    int max_map_x;
    int max_map_y;
    uint32_t map_signature;
    online_city *cities;
    int num_cities;
    int max_cities;
    int are_prices_valid;
    int best_prices[RESOURCE_MAX][2]; /**< By resource and side, 0 if nobody trades it */
    city_legions legions[MAX_REMEMBERED_CITIES];
    int next_legions;
} data;

static int reserve(void **list, int *max, int count, size_t size)
{
    if (count <= *max) {
        return 1;
    }
    void *larger = realloc(*list, (size_t) count * size);
    if (!larger) {
        log_error("Out of memory for the empire", 0, count);
        return 0;
    }
    *list = larger;
    *max = count;
    return 1;
}

/** They never change while the server runs, and calculating where they are in the picture takes a while */
static void place_slots(void)
{
    if (!reserve((void **) &data.map_x, &data.max_map_x, data.num_slots, sizeof(float)) ||
        !reserve((void **) &data.map_y, &data.max_map_y, data.num_slots, sizeof(float))) {
        data.num_slots = 0;
        return;
    }
    uint32_t signature = 2166136261u;
    for (int i = 0; i < data.num_slots; i++) {
        const cn_slot *slot = &data.slots[i].net;
        const int32_t values[] = { slot->id, slot->x, slot->y };
        for (int j = 0; j < 3; j++) {
            signature = (signature ^ (uint32_t) values[j]) * 16777619u;
        }
    }
    if (signature != data.map_signature) {
        data.map_signature = signature;
        for (int i = 0; i < data.num_slots; i++) {
            online_geography_project(data.slots[i].net.x, data.slots[i].net.y, &data.map_x[i], &data.map_y[i]);
        }
        online_geography_separate(data.map_x, data.map_y, data.num_slots);
    }
    for (int i = 0; i < data.num_slots; i++) {
        data.slots[i].map_x = data.map_x[i];
        data.slots[i].map_y = data.map_y[i];
    }
}

static int compare_slots(const void *a, const void *b)
{
    const online_slot *slot_a = a;
    const online_slot *slot_b = b;
    if (slot_a->map_y != slot_b->map_y) {
        return slot_a->map_y < slot_b->map_y ? -1 : 1;
    }
    return (slot_a->net.id > slot_b->net.id) - (slot_a->net.id < slot_b->net.id);
}

static void read_slots(void)
{
    int count = cn_slot_count();
    data.num_slots = 0;
    if (!reserve((void **) &data.slots, &data.max_slots, count, sizeof(online_slot))) {
        return;
    }
    for (int i = 0; i < count; i++) {
        online_slot *slot = &data.slots[data.num_slots];
        if (cn_slot_get(i, &slot->net)) {
            online_text_copy_from_utf8(slot->net.name, slot->name, CN_NAME_SIZE);
            slot->city_index = -1;
            data.num_slots++;
        }
    }
    place_slots();
    if (data.num_slots) {
        qsort(data.slots, data.num_slots, sizeof(online_slot), compare_slots);
    }
}

static void read_cities(void)
{
    int count = cn_city_count();
    data.num_cities = 0;
    if (!reserve((void **) &data.cities, &data.max_cities, count, sizeof(online_city))) {
        return;
    }
    for (int i = 0; i < count; i++) {
        online_city *city = &data.cities[data.num_cities];
        if (!cn_city_get(i, &city->net)) {
            continue;
        }
        online_text_copy_from_utf8(city->net.name, city->name, CN_NAME_SIZE);
        online_text_copy_from_utf8(city->net.owner, city->owner, CN_NAME_SIZE);
        city->slot_index = -1;
        city->battle = 0;
        if (!cn_title_of_city(city->net.id, &city->title)) {
            city->title.place = 0;
        }
        for (int slot = 0; slot < data.num_slots; slot++) {
            if (data.slots[slot].net.id == city->net.slot) {
                city->slot_index = slot;
                data.slots[slot].city_index = data.num_cities;
                break;
            }
        }
        data.num_cities++;
    }
}

static void refresh(void)
{
    if (data.is_valid) {
        return;
    }
    data.is_valid = 1;
    read_slots();
    read_cities();
    for (int i = 0; i < cn_battle_count(); i++) {
        cn_battle battle;
        if (!cn_battle_get(i, &battle) || battle.is_over) {
            continue;
        }
        for (int city = 0; city < data.num_cities; city++) {
            if (data.cities[city].net.id == battle.city) {
                data.cities[city].battle = battle.id;
            }
        }
    }
}

void online_empire_invalidate(void)
{
    data.is_valid = 0;
    data.are_prices_valid = 0;
}

void online_empire_clear(void)
{
    online_empire_invalidate();
    data.next_legions = 0;
    memset(data.legions, 0, sizeof(data.legions));
}

int online_empire_slot_count(void)
{
    refresh();
    return data.num_slots;
}

const online_slot *online_empire_slot(int index)
{
    refresh();
    return index >= 0 && index < data.num_slots ? &data.slots[index] : 0;
}

int online_empire_city_count(void)
{
    refresh();
    return data.num_cities;
}

const online_city *online_empire_city(int index)
{
    refresh();
    return index >= 0 && index < data.num_cities ? &data.cities[index] : 0;
}

const online_city *online_empire_find_city(int64_t id)
{
    refresh();
    for (int i = 0; i < data.num_cities; i++) {
        if (data.cities[i].net.id == id) {
            return &data.cities[i];
        }
    }
    return 0;
}

const online_slot *online_empire_slot_of_city(int64_t city_id)
{
    const online_city *city = online_empire_find_city(city_id);
    return city ? online_empire_slot(city->slot_index) : 0;
}

int online_empire_find_battle(int64_t id, cn_battle *battle)
{
    for (int i = 0; i < cn_battle_count(); i++) {
        if (cn_battle_get(i, battle) && battle->id == id) {
            return 1;
        }
    }
    return 0;
}

int online_empire_find_march(int64_t id, cn_march *march)
{
    for (int i = 0; i < cn_march_count(); i++) {
        if (cn_march_get(i, march) && march->id == id) {
            return 1;
        }
    }
    return 0;
}

int online_empire_is_help(const cn_march *march)
{
    return march->mission == CN_MISSION_REINFORCE && march->state != CN_MARCH_RETURNING;
}

online_help online_empire_help_between(int64_t other_city)
{
    online_help help = { 0, 0 };
    for (int i = 0; i < cn_march_count(); i++) {
        cn_march march;
        if (!cn_march_get(i, &march) || march.state != CN_MARCH_CAMPED) {
            continue;
        }
        const online_city *target = online_empire_find_city(march.to);
        if (march.mine && march.to == other_city) {
            help.mine += march.soldiers;
        } else if (march.from == other_city && target && target->net.mine) {
            help.theirs += march.soldiers;
        }
    }
    return help;
}

int online_empire_find_blockade(int64_t port, cn_blockade *blockade)
{
    for (int i = 0; i < cn_blockade_count(); i++) {
        if (cn_blockade_get(i, blockade) && blockade->port == port) {
            return 1;
        }
    }
    return 0;
}

const uint8_t *online_empire_city_name(int64_t id)
{
    if (!id) {
        return translation_for(TR_ONLINE_ROME);
    }
    const online_city *city = online_empire_find_city(id);
    return city ? city->name : (const uint8_t *) "?";
}

const online_city *online_empire_first_own_city(void)
{
    refresh();
    for (int i = 0; i < data.num_cities; i++) {
        if (data.cities[i].net.mine) {
            return &data.cities[i];
        }
    }
    return 0;
}

int online_empire_is_coastal(const online_city *city)
{
    const online_slot *slot = online_empire_slot(city->slot_index);
    return slot && slot->net.coastal;
}

const online_city *online_empire_first_own_port(void)
{
    refresh();
    for (int i = 0; i < data.num_cities; i++) {
        if (data.cities[i].net.mine && online_empire_is_coastal(&data.cities[i])) {
            return &data.cities[i];
        }
    }
    return 0;
}

int online_empire_slot_produces(const online_slot *slot, int resource)
{
    return resource > 0 && resource < 63 && ((slot->net.produces >> resource) & 1);
}

/** All of them at once: the market shows every one in each frame, and there may be thousands of orders */
static void find_best_prices(void)
{
    memset(data.best_prices, 0, sizeof(data.best_prices));
    for (int i = 0; i < cn_order_count(); i++) {
        cn_order order;
        // a city never trades with itself
        if (!cn_order_get(i, &order) || order.mine || order.resource <= RESOURCE_NONE ||
            order.resource >= RESOURCE_MAX) {
            continue;
        }
        int *best = &data.best_prices[order.resource][order.side != 0];
        if (!*best || (order.side ? order.unit_price < *best : order.unit_price > *best)) {
            *best = order.unit_price;
        }
    }
    data.are_prices_valid = 1;
}

int online_empire_best_price(int resource, int side)
{
    if (!data.are_prices_valid) {
        find_best_prices();
    }
    return resource > RESOURCE_NONE && resource < RESOURCE_MAX ? data.best_prices[resource][side != 0] : 0;
}

static city_legions *find_legions(int64_t city_id)
{
    for (int i = 0; i < MAX_REMEMBERED_CITIES; i++) {
        if (data.legions[i].city == city_id) {
            return &data.legions[i];
        }
    }
    return 0;
}

void online_empire_remember_legions(int64_t city_id)
{
    city_legions *list = find_legions(city_id);
    if (!list) {
        list = &data.legions[data.next_legions];
        data.next_legions = (data.next_legions + 1) % MAX_REMEMBERED_CITIES;
        list->city = city_id;
    }
    sim_legion legions[2 * ONLINE_MAX_LEGIONS];
    int count = sim_get_legions(legions, 2 * ONLINE_MAX_LEGIONS);
    list->count = 0;
    for (int i = 0; i < count && list->count < ONLINE_MAX_LEGIONS; i++) {
        if (legions[i].faction == SIM_FACTION_CITY) {
            const formation *m = formation_get(legions[i].formation_id);
            online_legion *legion = &list->legions[list->count++];
            legion->sim = legions[i];
            legion->image_id = m->legion_flag_id;
            legion->name_group = m->legion_name_group;
            legion->name_id = m->legion_name_id;
        }
    }
}

const online_legion *online_empire_legions(int64_t city_id, int *count)
{
    city_legions *list = city_id ? find_legions(city_id) : 0;
    *count = list ? list->count : -1;
    return list ? list->legions : 0;
}
