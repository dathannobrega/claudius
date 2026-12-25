#include "fake_net.h"

#include "figure/formation.h"
#include "game/resource.h"
#include "game/system.h"
#include "online/client/battle_info.h"
#include "online/client/net.h"
#include "online/sim.h"

#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>

/*
 * An invented empire that lives in the same process, instead of the network library. It has no rules to speak of: it
 * shows the screens everything that they have to show. See README.md
 */

#define MAX_SLOTS 200
#define MAX_CITIES 80
#define MAX_LIST 600
#define MAX_EVENTS 64
#define MAX_INPUTS 1024
#define MAX_REPLIES 32
#define TICKS_PER_TURN 2
#define TURN_MILLIS 100
#define INPUT_DELAY_TICKS 4
#define FOREIGN_CITIES 55

typedef struct {
    int request;
    int code;
    int64_t id;
    uint64_t due;
    int enter;             /* 1 city, 2 battle */
} delayed_reply;

typedef struct {
    uint32_t tick;
    sim_input input;
} planned_input;

typedef struct {
    int64_t battle;
    int64_t march;
    cn_helper seen;
} known_helper;

static struct {
    int state;
    int error;
    uint64_t state_until;
    char host[256];
    char player[CN_NAME_SIZE];
    int is_known_server;
    int next_request;
    int64_t next_id;
    unsigned int random;

    cn_slot slots[MAX_SLOTS];
    int num_slots;
    cn_city cities[MAX_CITIES];
    int num_cities;
    cn_order orders[MAX_LIST];
    int num_orders;
    cn_shipment shipments[MAX_LIST];
    int num_shipments;
    cn_march marches[MAX_LIST];
    int num_marches;
    cn_battle battles[16];
    int num_battles;
    known_helper helpers[16];
    int num_helpers;
    cn_tribute tributes[16];
    int num_tributes;
    cn_away away;
    cn_missed missed[32];
    int num_missed;
    cn_blockade blockades[16];
    int num_blockades;
    int64_t port;          /* that the player closes, see sea_command() */
    cn_rome_quota rome[RESOURCE_MAX];
    int rome_used[RESOURCE_MAX][2]; /* by the city of the player: sides as in cn_order */

    cn_event events[MAX_EVENTS];
    int first_event;
    int num_events;
    delayed_reply replies[MAX_REPLIES];

    int place;             /* 0 none, 1 city, 2 battle */
    int64_t place_id;
    uint8_t *snapshot;
    size_t snapshot_size;
    int is_streaming;
    int has_dropped;
    uint32_t first_tick;
    uint32_t allowed_tick;
    uint64_t next_turn;
    uint64_t stream_started;
    uint32_t turns;
    int late_millis;
    planned_input inputs[MAX_INPUTS];
    int num_inputs;
    uint32_t inputs_sent;
    int refuse_next;             /**< A cn_reply_code */
    int refused_legion;          /**< Formation whose next order the server does not take, 0 if none */
    int lost_legion;             /**< The same, and nobody will ever hear of it */
    int num_attackers;           /**< Legions of the next siege, 0 for the usual ones */
    int64_t last_restart;
} net;

static int next_random(int max)
{
    net.random = net.random * 1103515245u + 12345u;
    return (int) ((net.random >> 16) % (unsigned int) max);
}

int64_t cn_server_time(void)
{
    static int64_t offset;
    if (!offset) {
        offset = (int64_t) time(0) * 1000 - (int64_t) system_get_ticks();
    }
    return offset + (int64_t) system_get_ticks();
}

static cn_event *push_event(int type)
{
    if (net.num_events == MAX_EVENTS) {
        net.first_event = (net.first_event + 1) % MAX_EVENTS;
        net.num_events--;
    }
    cn_event *event = &net.events[(net.first_event + net.num_events++) % MAX_EVENTS];
    memset(event, 0, sizeof(cn_event));
    event->type = type;
    return event;
}

static void world_changed(void)
{
    push_event(CN_EVENT_WORLD_CHANGED);
}

static void set_state(int state, int millis)
{
    net.state = state;
    net.state_until = millis ? system_get_ticks() + millis : 0;
    push_event(CN_EVENT_STATE_CHANGED)->value = state;
}

static int reply_later(int code, int64_t id, int millis)
{
    int request = ++net.next_request;
    for (int i = 0; i < MAX_REPLIES; i++) {
        if (!net.replies[i].request) {
            net.replies[i].request = request;
            net.replies[i].code = code;
            net.replies[i].id = id;
            net.replies[i].due = system_get_ticks() + millis;
            net.replies[i].enter = 0;
            break;
        }
    }
    return request;
}

cn_event *fake_net_event(int type)
{
    return push_event(type);
}

/* ---- The empire ---- */

static void read_atlas(void)
{
    FILE *file = fopen("online/config/atlas.toml", "r");
    const char *path = getenv("CLAUDIUS_FAKE_ATLAS");
    if (!file && path) {
        file = fopen(path, "r");
    }
    char line[300];
    cn_slot *slot = 0;
    while (file && fgets(line, sizeof(line), file)) {
        if (strncmp(line, "[[place]]", 9) == 0) {
            slot = net.num_slots < MAX_SLOTS ? &net.slots[net.num_slots++] : 0;
        } else if (slot) {
            sscanf(line, "id = %d", &slot->id);
            sscanf(line, "x = %d", &slot->x);
            sscanf(line, "y = %d", &slot->y);
            sscanf(line, "name = \"%100[^\"]\"", slot->name);
        }
    }
    if (file) {
        fclose(file);
    }
    for (int i = net.num_slots; i < 60 && !file; i++) {
        slot = &net.slots[net.num_slots++];
        slot->id = i + 1;
        slot->x = 80 + next_random(800);
        slot->y = 80 + next_random(800);
        snprintf(slot->name, CN_NAME_SIZE, "Place %d", i + 1);
    }
}

static int64_t invent_products(void)
{
    static const int common[] = {
        RESOURCE_WHEAT, RESOURCE_VEGETABLES, RESOURCE_FRUIT, RESOURCE_MEAT, RESOURCE_CLAY, RESOURCE_TIMBER,
        RESOURCE_OLIVES, RESOURCE_VINES, RESOURCE_SAND, RESOURCE_STONE
    };
    static const int rare[] = { RESOURCE_IRON, RESOURCE_MARBLE, RESOURCE_GOLD };
    int64_t products = 0;
    for (int i = 0; i < 4; i++) {
        products |= (int64_t) 1 << common[next_random(10)];
    }
    if (next_random(4) == 0) {
        products |= (int64_t) 1 << rare[next_random(3)];
    }
    return products;
}

static int blockade_soldiers(int population)
{
    int soldiers = (population + 149) / 150;
    return soldiers < 10 ? 10 : soldiers > 48 ? 48 : soldiers;
}

static cn_city *add_city(int slot, const char *name, const char *owner, int is_mine)
{
    cn_city *city = &net.cities[net.num_cities++];
    memset(city, 0, sizeof(cn_city));
    city->id = ++net.next_id;
    city->slot = net.slots[slot].id;
    city->mine = is_mine;
    city->online = is_mine || next_random(3) == 0;
    city->population = is_mine ? 0 : next_random(3) ? 200 + next_random(2500) : 3000 + next_random(9000);
    city->siege_window_start = next_random(24) * 60;
    city->siege_window_minutes = 240;
    city->blockade_soldiers = blockade_soldiers(city->population);
    snprintf(city->name, CN_NAME_SIZE, "%s", name);
    snprintf(city->owner, CN_NAME_SIZE, "%s", owner);
    net.slots[slot].city = city->id;
    return city;
}

static const cn_garrison garrisons[] = {
    { 1, 10, 0, 0, 4000 }, { 2, 28, 2, 1, 10000 }, { 4, 64, 6, 1, 24000 }
};

int cn_garrison_get(int32_t strength, cn_garrison *out)
{
    if (strength < 1 || strength > 3) {
        return 0;
    }
    *out = garrisons[strength - 1];
    return 1;
}

int cn_loot_left_get(int64_t city, cn_loot_left *out)
{
    // only the strong ones were beaten, two days ago
    for (int i = 0; i < net.num_cities; i++) {
        if (net.cities[i].id == city && net.cities[i].neighbour == 3) {
            cn_loot_left left = { 15429, 24000, cn_server_time() + 5 * 24 * 3600000LL };
            *out = left;
            return 1;
        }
    }
    return 0;
}

static void make_neighbour(cn_city *city, int strength)
{
    city->neighbour = strength;
    city->population = strength == 3 ? 800 : strength == 2 ? 500 : 300;
    city->online = 0;
    city->siege_window_minutes = 1440;
    snprintf(city->owner, CN_NAME_SIZE, "Senatus & Populus");
}

static void add_order(int64_t city, int is_mine, int side, int resource, int quantity, int price)
{
    if (net.num_orders < MAX_LIST) {
        cn_order order = { ++net.next_id, city, is_mine, side, resource, quantity, price };
        net.orders[net.num_orders++] = order;
    }
}

static void add_shipment(int64_t from, int64_t to, int resource, int quantity, int by_sea, int passed, int left)
{
    if (net.num_shipments < MAX_LIST) {
        int64_t now = cn_server_time();
        cn_shipment shipment = {
            ++net.next_id, from, to, resource, quantity, by_sea, now - passed * 1000, now + left * 1000, 0
        };
        net.shipments[net.num_shipments++] = shipment;
    }
}

static cn_march *add_march(int64_t from, int64_t to, int is_mine, int state, int soldiers, int passed, int left)
{
    int64_t now = cn_server_time();
    cn_march *march = &net.marches[net.num_marches < MAX_LIST - 1 ? net.num_marches++ : 0];
    memset(march, 0, sizeof(cn_march));
    march->id = ++net.next_id;
    march->from = from;
    march->to = to;
    march->mine = is_mine;
    march->state = state;
    march->soldiers = soldiers;
    march->departed = now - passed * 1000;
    march->arrives = now + left * 1000;
    return march;
}

static void invent_empire(void)
{
    static const char *owners[] = {
        "Lucius Verus", "Cornelia", "Marcus Aemilius", "Julia Domna", "Gaius Marius", "Livia Drusilla", "Tiberius",
        "Jos\xc3\xa9 da Concei\xc3\xa7\xc3\xa3o", "\xd0\x98\xd0\xb2\xd0\xb0\xd0\xbd",
            "Agrippina the Younger of Ara Agrippinensium",
        "Septimius", "Fl\xc3\xa1via"
    };
    int prices[RESOURCE_MAX];
    net.random = 20;
    net.next_id = 100;
    net.num_slots = net.num_cities = net.num_orders = net.num_shipments = net.num_marches = 0;
    net.num_battles = net.num_tributes = net.num_blockades = net.num_helpers = 0;
    memset(net.slots, 0, sizeof(net.slots));
    read_atlas();
    for (int i = 0; i < net.num_slots; i++) {
        net.slots[i].produces = invent_products();
        net.slots[i].coastal = next_random(2);
        if (net.slots[i].coastal) {
            net.slots[i].produces |= (int64_t) 1 << RESOURCE_FISH;
        }
    }
    int64_t now = cn_server_time();
    for (int i = 0; i < FOREIGN_CITIES && i < net.num_slots; i++) {
        int slot = 1 + next_random(net.num_slots - 1);
        if (!net.slots[slot].city) {
            cn_city *city = add_city(slot, net.slots[slot].name, owners[next_random(12)], 0);
            city->shield_until = next_random(4) == 0 ? now + (1 + next_random(70)) * 3600000ll : 0;
            // the first ones have parts in the stories below
            if (net.num_cities > 12 && net.num_cities % 3 == 0) {
                make_neighbour(city, 1 + net.num_cities / 3 % 3);
            }
        }
    }
    if (getenv("CLAUDIUS_FAKE_OWN_CITY")) {
        add_city(0, "Nova Roma", net.player, 1)->population = 1960;
        net.slots[0].coastal = 1;
    }
    for (int r = RESOURCE_MIN; r < RESOURCE_MAX; r++) {
        prices[r] = 20 + next_random(180);
        cn_rome_quota quota = { r, prices[r] / 2, prices[r] * 2, 40, 25, (prices[r] + 9) / 10, prices[r] * 10,
            prices[r] * 2, now + 5 * 3600000ll };
        if (next_random(5) == 0) {
            quota.buys_at = quota.buys_left = 0;
        }
        if (r == RESOURCE_WEAPONS) {
            quota.buys_left = quota.sells_left = 8;
        } else if (r == RESOURCE_MARBLE) {
            quota.sells_left = 1;
            quota.buys_left = 0;
        }
        net.rome[r] = quota;
        for (int i = next_random(24); i > 0; i--) {
            int side = next_random(2);
            add_order(net.cities[next_random(net.num_cities)].id, 0, side, r, 1 + next_random(60),
                prices[r] + (side ? next_random(30) : -next_random(prices[r] / 2)));
        }
    }
    for (int i = 0; i < 14; i++) {
        int from = next_random(net.num_cities);
        int to = next_random(net.num_cities);
        if (from != to) {
            add_shipment(net.cities[from].id, i % 5 ? net.cities[to].id : 0,
            RESOURCE_MIN + next_random(RESOURCE_MAX - 1),
                4 + next_random(40), next_random(2), next_random(1000), 60 + next_random(2000));
        }
    }
    add_march(net.cities[2].id, net.cities[7].id, 0, CN_MARCH_MARCHING, 48, 300, 400)->demand = RESOURCE_WHEAT;
    add_march(net.cities[5].id, net.cities[9].id, 0, CN_MARCH_RETURNING, 31, 200, 900);
    cn_battle battle = { ++net.next_id, net.cities[11].id, 0, SIM_FACTION_NONE, 0, now - 60000, now + 900000 };
    net.battles[net.num_battles++] = battle;
    net.cities[7].allied_legions = 2;
    net.cities[7].allied_soldiers = 27;
    cn_tribute tribute = { ++net.next_id, net.cities[3].id, net.cities[8].id, RESOURCE_TIMBER, 20, 700, now + 200000000ll };
    net.tributes[net.num_tributes++] = tribute;
}

static cn_city *own_city(void)
{
    for (int i = 0; i < net.num_cities; i++) {
        if (net.cities[i].mine) {
            return &net.cities[i];
        }
    }
    return 0;
}

static cn_city *foreign_city(void)
{
    return own_city() == &net.cities[4] ? &net.cities[5] : &net.cities[4];
}

/* ---- Battles ---- */

static cn_blockade *add_blockade(int64_t port, int64_t from, int soldiers, int left)
{
    int64_t now = cn_server_time();
    cn_blockade blockade = { ++net.next_id, port, from, soldiers, now, now + left * 1000ll };
    cn_blockade *place = &net.blockades[net.num_blockades < 15 ? net.num_blockades++ : 15];
    *place = blockade;
    return place;
}

static cn_city *find_city(int64_t id)
{
    for (int i = 0; i < net.num_cities; i++) {
        if (net.cities[i].id == id) {
            return &net.cities[i];
        }
    }
    return 0;
}

static cn_event *tell_help(int what, const cn_march *march)
{
    cn_event *event = push_event(CN_EVENT_HELP);
    event->side = what;
    event->city = march->to;
    event->id = march->from;
    event->value = march->soldiers;
    event->time = march->arrives;
    return event;
}

static int legions_of(const cn_march *march)
{
    return (march->soldiers + 15) / 16;
}

/** `sign` -1: they are not there any more */
static void count_camp(const cn_march *march, int sign)
{
    cn_city *city = find_city(march->to);
    if (city) {
        city->allied_legions += sign * legions_of(march);
        city->allied_soldiers += sign * march->soldiers;
    }
}

static void camp(cn_march *march)
{
    march->state = CN_MARCH_CAMPED;
    count_camp(march, 1);
    tell_help(CN_HELP_ARRIVED, march);
}

static known_helper *join_battle(cn_battle *battle, cn_march *march)
{
    int first_legion = 0;
    for (int i = 0; i < net.num_helpers; i++) {
        const cn_helper *other = &net.helpers[i].seen;
        first_legion += net.helpers[i].battle == battle->id ? other->legions : 0;
    }
    known_helper *helper = &net.helpers[net.num_helpers < 15 ? net.num_helpers++ : 15];
    helper->battle = battle->id;
    helper->march = march->id;
    cn_helper seen = { march->from, march->mine, first_legion, legions_of(march), march->soldiers, 0 };
    helper->seen = seen;
    march->state = CN_MARCH_FIGHTING;
    march->battle = battle->id;
    return helper;
}

/** What the simulation is told about its first, second... legion */
static void describe_ally(const known_helper *helper, int index, int is_late, int32_t args[10])
{
    static const int types[] = { 13, 11, 12 }; /* FIGURE_FORT_LEGIONARY, JAVELIN, MOUNTED */
    int slot = helper->seen.first_legion + index;
    int soldiers = helper->seen.soldiers - 16 * index;
    int32_t legion[10] = {
        SIM_REF_LO(helper->battle), SIM_REF_HI(helper->battle), slot, types[slot % 3], soldiers > 16 ? 16 : soldiers,
        16, is_late ? 80 : 100, 1, SIM_FACTION_ALLY, is_late
    };
    memcpy(args, legion, sizeof(legion));
}

/** The camped legions fight, and come back to the camp */
static void end_help(cn_battle *battle, int attacker_won)
{
    for (int i = 0; i < net.num_helpers; i++) {
        known_helper *helper = &net.helpers[i];
        if (helper->battle != battle->id) {
            continue;
        }
        helper->seen.losses = helper->seen.soldiers / 3;
        battle->ally_losses += helper->seen.losses;
        for (int k = 0; k < net.num_marches; k++) {
            cn_march *march = &net.marches[k];
            if (march->id != helper->march) {
                continue;
            }
            count_camp(march, -1);
            march->soldiers -= helper->seen.losses;
            march->battle = 0;
            march->state = CN_MARCH_CAMPED;
            count_camp(march, 1);
            if (march->mine) {
                tell_help(attacker_won ? CN_HELP_LOST : CN_HELP_WON, march)->extra = helper->seen.losses;
            }
        }
    }
}

static cn_battle *begin_battle(int64_t city, int my_faction)
{
    int64_t now = cn_server_time();
    cn_battle *battle = &net.battles[net.num_battles < 15 ? net.num_battles++ : 15];
    memset(battle, 0, sizeof(cn_battle));
    battle->id = ++net.next_id;
    battle->city = city;
    battle->my_faction = my_faction;
    battle->started = now;
    battle->ends = now + 20 * 60000;
    for (int i = 0; i < net.num_marches; i++) {
        if (net.marches[i].to == city && net.marches[i].state == CN_MARCH_CAMPED) {
            join_battle(battle, &net.marches[i]);
        }
    }
    cn_event *event = push_event(CN_EVENT_SIEGE_STARTED);
    event->id = battle->id;
    event->city = city;
    return battle;
}

static void close_stream(int reason, int64_t id)
{
    if (net.place) {
        net.place = 0;
        net.is_streaming = 0;
        cn_event *event = push_event(CN_EVENT_STREAM_CLOSED);
        event->value = reason;
        event->id = id;
    }
}

static void end_battle(cn_battle *battle, int attacker_won)
{
    battle->is_over = 1;
    battle->attacker_won = attacker_won;
    battle->reason = attacker_won ? SIM_BATTLE_END_OBJECTIVE_CAPTURED : SIM_BATTLE_END_ATTACKER_DEFEATED;
    battle->attacker_losses = 23;
    battle->defender_losses = 41;
    battle->buildings_destroyed = 17;
    if (attacker_won) {
        battle->loot[0] = 1840;
        battle->loot[RESOURCE_WHEAT] = 12;
        battle->loot[RESOURCE_WEAPONS] = 6;
        battle->loot[RESOURCE_POTTERY] = 9;
        battle->loot[RESOURCE_MARBLE] = 3;
    }
    cn_event *event = push_event(CN_EVENT_BATTLE_OVER);
    event->id = battle->id;
    event->city = battle->city;
    end_help(battle, attacker_won);
    for (int i = 0; i < net.num_marches; i++) {
        if (net.marches[i].battle == battle->id) {
            net.marches[i].state = CN_MARCH_RETURNING;
            net.marches[i].departed = cn_server_time();
            net.marches[i].arrives = cn_server_time() + 40000;
            if (attacker_won && net.marches[i].demand && net.num_tributes < 16) {
                cn_tribute tribute = { ++net.next_id, net.marches[i].to, net.marches[i].from, net.marches[i].demand, 20,
                    720, cn_server_time() + 1200000000ll };
                net.tributes[net.num_tributes++] = tribute;
            }
        }
    }
    if (net.place == 2 && net.place_id == battle->id) {
        close_stream(CN_CLOSE_BATTLE_OVER, battle->id);
    }
    world_changed();
}

/** A closed port opens, whoever closed it */
static void open_port(int64_t port, int reason, int captured)
{
    for (int i = 0; i < net.num_blockades; i++) {
        if (net.blockades[i].port == port) {
            cn_event *event = push_event(CN_EVENT_BLOCKADE_OVER);
            event->id = net.blockades[i].id;
            event->city = port;
            event->value = reason;
            event->extra = captured;
            net.blockades[i--] = net.blockades[--net.num_blockades];
        }
    }
    for (int i = 0; i < net.num_shipments; i++) {
        if (net.shipments[i].held_until) {
            net.shipments[i].held_until = 0;
            net.shipments[i].arrives = cn_server_time() + 90000;
        }
    }
    for (int i = 0; i < net.num_cities; i++) {
        if (net.cities[i].id == port) {
            net.cities[i].truce_until = cn_server_time() + 9 * 3600000ll;
        }
    }
}

static void announce_blockade(const cn_blockade *blockade)
{
    cn_event *event = push_event(CN_EVENT_BLOCKADE_STARTED);
    event->id = blockade->id;
    event->city = blockade->port;
    event->time = blockade->ends;
    event->value = blockade->soldiers;
}

/** @return 1 if it was something that happens at sea */
static int sea_command(const char *command, cn_city *own)
{
    cn_city *other = foreign_city();
    if (strncmp(command, "port ", 5) == 0) {
        // this city has a port, and is small enough for the few soldiers of the city that is played
        for (int i = 0; i < net.num_cities; i++) {
            cn_city *city = &net.cities[i];
            if (strcmp(city->name, command + 5) != 0) {
                continue;
            }
            net.port = city->id;
            city->shield_until = city->truce_until = 0;
            city->population = 1400;
            city->blockade_soldiers = blockade_soldiers(city->population);
            for (int j = 0; j < net.num_slots; j++) {
                net.slots[j].coastal |= net.slots[j].id == city->slot;
            }
        }
    } else if (strcmp(command, "fleet") == 0) {
        cn_march *march = add_march(other->id, own->id, 0, CN_MARCH_MARCHING, 48, 20, 95);
        march->mission = CN_MISSION_BLOCKADE;
        cn_event *event = push_event(CN_EVENT_FLEET_APPROACHING);
        event->id = march->id;
        event->city = own->id;
        event->time = march->arrives;
        event->value = march->soldiers;
    } else if (strcmp(command, "closed") == 0) {
        for (int i = 0; i < net.num_marches; i++) {
            if (net.marches[i].mission == CN_MISSION_BLOCKADE && !net.marches[i].mine) {
                net.marches[i--] = net.marches[--net.num_marches];
            }
        }
        announce_blockade(add_blockade(own->id, other->id, 48, 6 * 3600));
    } else if (strcmp(command, "cargo") == 0) {
        cn_blockade *blockade = &net.blockades[net.num_blockades - 1];
        if (!net.num_blockades) {
            return 1;
        }
        add_shipment(net.cities[9].id, own->id, RESOURCE_WINE, 16, 1, 3000, 0);
        cn_shipment held = net.shipments[net.num_shipments - 1];
        held.arrives = held.held_until = blockade->ends;
        // where it is seen without looking for it
        net.shipments[net.num_shipments - 1] = net.shipments[0];
        net.shipments[0] = held;
        cn_event *event = push_event(CN_EVENT_CARGO_HELD);
        event->city = own->id;
        event->resource = RESOURCE_WINE;
        event->value = 16;
        event->extra = 4;
        event->time = blockade->ends;
    } else if (strcmp(command, "open") == 0) {
        cn_event *event = push_event(CN_EVENT_SEA_BATTLE);
        event->city = own->id;
        event->value = 1;
        event->extra = 9;
        event->id = 24;
        open_port(own->id, CN_BLOCKADE_BROKEN, 4);
    } else if (strcmp(command, "close other") == 0) {
        cn_blockade *blockade = add_blockade(net.port, own->id, 32, 5 * 3600);
        cn_march *march = add_march(own->id, net.port, 1, CN_MARCH_STATIONED, 32, 900, 0);
        march->mission = CN_MISSION_BLOCKADE;
        march->until = blockade->ends;
        announce_blockade(blockade);
    } else if (strcmp(command, "escort") == 0) {
        cn_march *march = add_march(own->id, own->id, 1, CN_MARCH_STATIONED, 16, 60, 0);
        march->mission = CN_MISSION_ESCORT;
        march->until = cn_server_time() + 4 * 3600000ll;
    } else if (strcmp(command, "truce") == 0) {
        open_port(net.port, CN_BLOCKADE_TIME_OVER, 12);
    } else {
        return 0;
    }
    return 1;
}

/** Another governor of the alliance of the player, but not the one who attacks */
static cn_city *ally_city(int index)
{
    for (int i = 0; i < cn_governor_count(); i++) {
        cn_governor governor;
        if (cn_governor_get(i, &governor) && governor.peace == CN_PEACE_ALLIED &&
            governor.city != foreign_city()->id && !index--) {
            return find_city(governor.city);
        }
    }
    return 0;
}

static cn_march *add_help(int64_t from, int64_t to, int is_mine, int soldiers, int left)
{
    cn_march *march = add_march(from, to, is_mine, CN_MARCH_MARCHING, soldiers, 60, left);
    march->mission = CN_MISSION_REINFORCE;
    return march;
}

static void enter_battle_late(cn_march *march)
{
    for (int i = 0; i < net.num_battles; i++) {
        cn_battle *battle = &net.battles[i];
        if (battle->city != march->to || battle->is_over) {
            continue;
        }
        count_camp(march, 1);
        const known_helper *helper = join_battle(battle, march);
        tell_help(CN_HELP_ARRIVED, march)->extra = 1;
        for (int k = 0; k < helper->seen.legions && net.num_inputs < MAX_INPUTS; k++) {
            planned_input *planned = &net.inputs[net.num_inputs++];
            planned->tick = net.allowed_tick + INPUT_DELAY_TICKS;
            planned->input.type = SIM_SYS_BATTLE_ADD_LEGION;
            planned->input.faction = SIM_FACTION_ALLY;
            planned->input.argc = 10;
            describe_ally(helper, k, 1, planned->input.args);
        }
    }
}

static void help_command(const char *command, cn_city *own)
{
    cn_city *first = ally_city(0);
    cn_city *second = ally_city(1);
    if (!first || !second) {
        printf("fake net: the player has no allies\n");
        return;
    }
    if (strcmp(command, "coming") == 0) {
        tell_help(CN_HELP_COMING, add_help(first->id, own->id, 0, 24, 95));
    } else if (strcmp(command, "here") == 0) {
        camp(add_help(first->id, own->id, 0, 28, 0));
        camp(add_help(second->id, own->id, 0, 16, 0));
    } else if (strcmp(command, "there") == 0) {
        camp(add_help(own->id, first->id, 1, 30, 0));
    } else if (strcmp(command, "siege") == 0) {
        cn_battle *battle = begin_battle(first->id, SIM_FACTION_ALLY);
        cn_march *march = add_march(foreign_city()->id, first->id, 0, CN_MARCH_FIGHTING, 64, 20, 0);
        march->battle = battle->id;
        battle->march = march->id;
    } else if (strcmp(command, "enters") == 0) {
        for (int i = 0; i < net.num_marches; i++) {
            if (net.marches[i].mission == CN_MISSION_REINFORCE && net.marches[i].state == CN_MARCH_MARCHING) {
                enter_battle_late(&net.marches[i]);
            }
        }
    } else if (strcmp(command, "news") == 0) {
        // what else there is to be told
        cn_march march = { 0, own->id, first->id, 1, CN_MARCH_CAMPED, 24 };
        tell_help(CN_HELP_CHANGED, &march);
        tell_help(CN_HELP_LEFT, &march)->extra = CN_HELP_END_SENT_HOME;
        tell_help(CN_HELP_LEFT, &march)->extra = CN_HELP_END_NO_ALLIANCE;
        march.from = first->id;
        march.to = own->id;
        tell_help(CN_HELP_LEFT, &march)->extra = CN_HELP_END_RECALLED;
    }
}

/** @param number 1 for the first one in the list of the battle */
static formation *legion_of_player(int number)
{
    online_battle_legion legions[40];
    int count = online_battle_info_legions(online_battle_info_my_faction(), legions, 40);
    return formation_get(number > 0 && number <= count ? legions[number - 1].formation_id : 0);
}

void fake_net_command(const char *command)
{
    int number = 0;
    cn_city *own = own_city();
    if (strncmp(command, "goals ", 6) == 0) {
        fake_goals_command(command + 6);
    } else if (strncmp(command, "society ", 8) == 0) {
        fake_society_command(command + 8);
    } else if (strncmp(command, "works ", 6) == 0) {
        fake_works_command(command + 6);
    } else if (strncmp(command, "panels ", 7) == 0) {
        fake_panels_command(command + 7);
        world_changed();
    } else if (strncmp(command, "market ", 7) == 0 && own) {
        fake_market_command(command + 7, own, foreign_city());
        world_changed();
    } else if (strncmp(command, "update ", 7) == 0) {
        fake_update_command(command + 7);
    } else if (strcmp(command, "old version") == 0) {
        net.error = CN_ERROR_UPDATE_NEEDED;
        net.is_streaming = 0;
        set_state(CN_STATE_FAILED, 0);
    } else if (sscanf(command, "drop %d", &number) == 1) {
        net.has_dropped = 1;
        net.is_streaming = 0;
        set_state(CN_STATE_CONNECTING, number);
    } else if (sscanf(command, "late %d", &number) == 1) {
        net.late_millis = number;
    } else if (sscanf(command, "hurry %d", &number) == 1) {
        net.allowed_tick += number;
    } else if (strcmp(command, "resync") == 0) {
        net.is_streaming = 0;
        net.has_dropped = 1;
    } else if (strcmp(command, "idle") == 0) {
        close_stream(CN_CLOSE_IDLE, 0);
    } else if (strcmp(command, "lost") == 0) {
        net.error = CN_ERROR_LOST;
        net.place = 0;
        set_state(CN_STATE_FAILED, 0);
    } else if (strncmp(command, "help ", 5) == 0 && own) {
        help_command(command + 5, own);
    } else if (own && sea_command(command, own)) {
        // it is done
    } else if ((strcmp(command, "army") == 0 || strcmp(command, "army waits") == 0) && own) {
        int state = strcmp(command, "army") == 0 ? CN_MARCH_MARCHING : CN_MARCH_WAITING;
        cn_march *march = add_march(foreign_city()->id, own->id, 0, state, 64, 20, 95);
        march->demand = RESOURCE_IRON;
        cn_event *event = push_event(CN_EVENT_ARMY_APPROACHING);
        event->id = march->id;
        event->city = own->id;
        event->time = march->arrives;
        event->value = march->soldiers;
    } else if (strcmp(command, "prize") == 0 && own) {
        cn_event *event = push_event(CN_EVENT_PRIZE);
        event->city = own->id;
        event->value = 1890;
    } else if (strcmp(command, "siege") == 0 && own) {
        cn_battle *battle = begin_battle(own->id, SIM_FACTION_CITY);
        cn_march *march = add_march(foreign_city()->id, own->id, 0, CN_MARCH_FIGHTING, 64, 20, 0);
        march->battle = battle->id;
        march->demand = RESOURCE_IRON;
        battle->march = march->id;
        close_stream(CN_CLOSE_BESIEGED, battle->id);
    } else if ((strcmp(command, "attack") == 0 || sscanf(command, "attack %d", &net.num_attackers) == 1) && own) {
        cn_battle *battle = begin_battle(foreign_city()->id, SIM_FACTION_ATTACKER);
        cn_march *march = add_march(own->id, foreign_city()->id, 1, CN_MARCH_FIGHTING, 48, 20, 0);
        march->battle = battle->id;
        march->demand = RESOURCE_IRON;
        battle->march = march->id;
    } else if (strncmp(command, "end ", 4) == 0) {
        for (int i = 0; i < net.num_battles; i++) {
            if (!net.battles[i].is_over && net.battles[i].my_faction != SIM_FACTION_NONE) {
                int is_attacker = net.battles[i].my_faction == SIM_FACTION_ATTACKER;
                end_battle(&net.battles[i], (strcmp(command, "end won") == 0) == is_attacker);
            }
        }
    } else if (strcmp(command, "tribute") == 0 && own) {
        int64_t now = cn_server_time();
        cn_tribute pays = { ++net.next_id, own->id, foreign_city()->id, RESOURCE_TIMBER, 20, 650, now + 180000000ll };
        cn_tribute gets = { ++net.next_id, net.cities[9].id, own->id, RESOURCE_IRON, 20, 31, now + 90000000ll };
        net.tributes[net.num_tributes++] = pays;
        net.tributes[net.num_tributes++] = gets;
    } else if (strncmp(command, "away", 4) == 0 && own) {
        // "away quiet": nothing happened meanwhile
        cn_away away = { own->id, cn_server_time() - 30000000ll, 0, 40, 2100 };
        net.away = away;
        net.num_missed = 0;
        const cn_missed missed[] = {
            { CN_MISSED_BOUGHT, RESOURCE_IRON, own->id, 0, 3, 42, 5460 },
            { CN_MISSED_SOLD, RESOURCE_WINE, own->id, 0, 7, 120, 21600 },
            { CN_MISSED_NO_MONEY, RESOURCE_MARBLE, own->id, 0, 1, 40, 0 },
            { CN_MISSED_NO_GOODS, RESOURCE_OIL, own->id, 0, 2, 16, 0 },
            { CN_MISSED_WAREHOUSES_FULL, RESOURCE_WHEAT, own->id, 0, 9, 14, 0 },
            { CN_MISSED_TRIBUTE_PAID, RESOURCE_TIMBER, own->id, 0, 4, 38, 0 },
            { CN_MISSED_TRIBUTE_RECEIVED, RESOURCE_IRON, own->id, 0, 2, 17, 0 },
            { CN_MISSED_ATTACK_WON, 0, net.cities[8].id, 901, 1, 12, 830 },
            { CN_MISSED_DEFENCE_WON, 0, foreign_city()->id, 902, 1, 5, 0 },
            { CN_MISSED_DEFENCE_WON, 0, net.cities[6].id, 906, 1, 4, 1890 },
            { CN_MISSED_DEFENCE_LOST, 0, net.cities[9].id, 903, 1, 31, 1240 },
            { CN_MISSED_ARMY_TOO_SMALL, 0, foreign_city()->id, 0, 1, 7, 0 },
            { CN_MISSED_FLEET_UNPAID, 0, foreign_city()->id, 0, 1, 0, 750 },
            { CN_MISSED_PORT_CLOSED, 0, own->id, 0, 2, 11, 0 },
            { CN_MISSED_CLOSED_PORT, 0, net.cities[8].id, 0, 1, 6, 0 },
            { CN_MISSED_CARGO_TAKEN, RESOURCE_MARBLE, own->id, 0, 3, 11, 0 },
            { CN_MISSED_SEA_BATTLE_LOST, 0, own->id, 0, 1, 24, 0 },
            { CN_MISSED_REQUEST_FULFILLED, 0, own->id, 0, 3, 25, 1050 },
            { CN_MISSED_TITLE, CN_RANKING_TRADE, 0, 2, 1, 2, 0 },
            { CN_MISSED_STAGE_BUILT, CN_WORK_LIGHTHOUSE, 0, 7, 2, 20, 0 },
            { CN_MISSED_GOODS_RECEIVED, RESOURCE_WHEAT, foreign_city()->id, 0, 2, 35, 0 },
            { CN_MISSED_PEACE_ENDING, 0, net.cities[8].id, 0, 1, 0, 0 },
            { CN_MISSED_HELP_WON, 0, net.cities[6].id, 904, 1, 6, 0 },
            { CN_MISSED_HELP_LOST, 0, net.cities[7].id, 905, 1, 19, 0 },
            { CN_MISSED_CARGO_SACKED, 0, own->id, 903, 1, 155, 0 },
            { CN_MISSED_SACKED_CARGO, 0, net.cities[8].id, 901, 1, 48, 0 }
        };
        if (strcmp(command, "away quiet") != 0) {
            net.num_missed = sizeof(missed) / sizeof(missed[0]);
            memcpy(net.missed, missed, sizeof(missed));
        }
        push_event(CN_EVENT_AWAY)->city = own->id;
    } else if (strcmp(command, "full") == 0 && own) {
        cn_event *event = push_event(CN_EVENT_WAREHOUSES_FULL);
        event->city = own->id;
        event->resource = RESOURCE_WINE;
        event->value = 8;
    } else if (strcmp(command, "rome renews") == 0) {
        for (int r = RESOURCE_MIN; r < RESOURCE_MAX; r++) {
            net.rome[r].sells_left = net.rome[r].buys_left = r == RESOURCE_WEAPONS ? 8 : 40;
            net.rome[r].renews += 3600000;
            net.rome_used[r][0] = net.rome_used[r][1] = 0;
        }
    } else if (strcmp(command, "rome sold out") == 0) {
        for (int r = RESOURCE_MIN; r < RESOURCE_MAX; r++) {
            net.rome[r].sells_left = net.rome[r].buys_left = 0;
        }
    } else if (strcmp(command, "restart") == 0) {
        push_event(CN_EVENT_SERVER_RESTART)->time = cn_server_time() + 60000;
    } else if (strcmp(command, "refuse") == 0) {
        net.refuse_next = CN_REPLY_RATE_LIMITED;
    } else if (strcmp(command, "refuse by the rules") == 0) {
        net.refuse_next = CN_REPLY_REFUSED;
    } else if (sscanf(command, "refuse legion %d", &number) == 1) {
        net.refused_legion = legion_of_player(number)->id;
    } else if (sscanf(command, "lose legion %d", &number) == 1) {
        net.lost_legion = legion_of_player(number)->id;
    } else if (sscanf(command, "curse %d", &number) == 1) {
        legion_of_player(number)->cursed_by_mars = 96;
    } else if (sscanf(command, "break %d", &number) == 1) {
        formation_change_morale(legion_of_player(number), -100);
        legion_of_player(number)->months_low_morale = 1;
    } else if (strcmp(command, "chat") == 0) {
        static const char *lines[] = {
            "Salve! Does anybody sell marble?", "I have 20 blocks in Carrara, look at the market",
            "Ol\xc3\xa1 a todos! Algu\xc3\xa9m quer trocar vinho por ferro? Tenho muito vinho e nenhuma mina, "
            "e a guerra custa caro demais para quem s\xc3\xb3 tem um forte pequeno",
            "\xd0\x9f\xd1\x80\xd0\xb8\xd0\xb2\xd0\xb5\xd1\x82 \xe4\xbd\xa0\xe5\xa5\xbd"
        };
        for (int i = 0; i < 4; i++) {
            cn_event *event = push_event(CN_EVENT_CHAT);
            event->time = cn_server_time() - (4 - i) * 14000000ll;
            snprintf(event->name, CN_NAME_SIZE, "%s", net.cities[i].owner);
            snprintf(event->text, CN_TEXT_SIZE, "%s", lines[i]);
        }
    }
    world_changed();
}

/* ---- The city that is played ---- */

static int read_file(const char *path, uint8_t **contents, size_t *size)
{
    FILE *file = path ? fopen(path, "rb") : 0;
    if (!file) {
        return 0;
    }
    fseek(file, 0, SEEK_END);
    *size = (size_t) ftell(file);
    fseek(file, 0, SEEK_SET);
    *contents = malloc(*size);
    int is_complete = *contents && fread(*contents, 1, *size, file) == *size;
    fclose(file);
    return is_complete;
}

static void send_battle_input(int type, int faction, int count, const int32_t *args)
{
    sim_input input = { (uint16_t) type, (uint8_t) faction, (uint8_t) count };
    memcpy(input.args, args, count * sizeof(int32_t));
    int result = sim_apply(&input);
    if (result != SIM_OK) {
        // without the war in the simulation there is only the city to look at
        printf("fake net: the simulation refuses input %x: %d\n", type, result);
    }
}

static void begin_simulated_battle(int64_t id)
{
    int my_faction = SIM_FACTION_CITY;
    for (int i = 0; i < net.num_battles; i++) {
        if (net.battles[i].id == id) {
            my_faction = net.battles[i].my_faction;
        }
    }
    int32_t begin[] = {
        SIM_REF_LO(id), SIM_REF_HI(id), 20 * 60 * 20, 30,
        my_faction == SIM_FACTION_CITY ? SIM_CONTROL_HUMAN : SIM_CONTROL_AI,
        my_faction == SIM_FACTION_ATTACKER ? SIM_CONTROL_HUMAN : SIM_CONTROL_AI
    };
    send_battle_input(SIM_SYS_BATTLE_BEGIN, SIM_FACTION_CITY, 6, begin);
    static const int types[] = { 13, 11, 12, 13 }; /* FIGURE_FORT_LEGIONARY, JAVELIN, MOUNTED */
    for (int i = 0; i < (net.num_attackers ? net.num_attackers : 4); i++) {
        int32_t legion[] = { SIM_REF_LO(id), SIM_REF_HI(id), i, types[i % 4], 16, 16, 80 - 10 * (i % 4), 1 };
        send_battle_input(SIM_SYS_BATTLE_ADD_LEGION, SIM_FACTION_ATTACKER, 8, legion);
    }
    for (int i = 0; i < net.num_helpers; i++) {
        for (int k = 0; net.helpers[i].battle == id && k < net.helpers[i].seen.legions; k++) {
            int32_t legion[10];
            describe_ally(&net.helpers[i], k, 0, legion);
            send_battle_input(SIM_SYS_BATTLE_ADD_LEGION, SIM_FACTION_ALLY, 10, legion);
        }
    }
}

/** What the server would send: the city as it is */
static int make_snapshot(void)
{
    if (net.snapshot) {
        sim_free(net.snapshot);
        net.snapshot = 0;
    }
    if (!net.has_dropped) {
        uint8_t *contents = 0;
        size_t size = 0;
        int result;
        if (read_file(getenv("CLAUDIUS_FAKE_CITY"), &contents, &size)) {
            result = sim_load(contents, size);
        } else {
            const char *map = getenv("CLAUDIUS_FAKE_MAP");
            result = sim_new_city(map ? map : "res/maps/Tripontium.map", "", 7);
        }
        free(contents);
        if (result != SIM_OK) {
            printf("fake net: the city cannot be made: %d\n", result);
            return 0;
        }
        if (net.place == 2) {
            begin_simulated_battle(net.place_id);
        }
    }
    net.has_dropped = 0;
    return sim_save(&net.snapshot, &net.snapshot_size) == SIM_OK;
}

static void send_snapshot(void)
{
    if (!make_snapshot()) {
        close_stream(CN_CLOSE_SERVER_ERROR, 0);
        return;
    }
    cn_event *event = push_event(CN_EVENT_SNAPSHOT);
    event->id = net.place_id;
    event->value = net.place == 2;
    event->data = net.snapshot;
    event->size = net.snapshot_size;
}

void cn_snapshot_loaded(int ok, uint32_t tick)
{
    net.is_streaming = ok;
    net.first_tick = net.allowed_tick = tick;
    net.num_inputs = 0;
    net.turns = 0;
    net.stream_started = net.next_turn = system_get_ticks();
}

/** A turn every 100 ms, which arrives a bit later, and sometimes much later */
static void receive_turns(void)
{
    uint64_t now = system_get_ticks();
    while (net.is_streaming && now >= net.next_turn) {
        net.allowed_tick += TICKS_PER_TURN;
        net.turns++;
        uint64_t next = net.stream_started + (uint64_t) net.turns * TURN_MILLIS;
        net.next_turn = next + next_random(35) + (next_random(120) == 0 ? 250 : 0) + net.late_millis;
        net.late_millis = 0;
    }
}

int cn_can_step(uint32_t next_tick)
{
    receive_turns();
    return net.is_streaming && net.state == CN_STATE_ONLINE && next_tick <= net.allowed_tick;
}

/** The game says some orders again by itself, so that "the next one" would be of any legion */
static int is_for_legion(const sim_input *input, int *formation_id)
{
    if (!*formation_id || input->args[0] != *formation_id || (input->type != SIM_CMD_LEGION_MOVE &&
        input->type != SIM_CMD_LEGION_RETURN && input->type != SIM_CMD_LEGION_LAYOUT)) {
        return 0;
    }
    *formation_id = 0;
    return 1;
}

void cn_send_input(const sim_input *input)
{
    if (is_for_legion(input, &net.lost_legion)) {
        return;
    }
    net.inputs_sent++;
    if (is_for_legion(input, &net.refused_legion)) {
        net.refuse_next = CN_REPLY_RATE_LIMITED;
    }
    int is_watching = 0;
    for (int i = 0; net.place == 2 && i < net.num_battles; i++) {
        is_watching |= net.battles[i].id == net.place_id && net.battles[i].my_faction == SIM_FACTION_ALLY;
    }
    if (net.refuse_next || is_watching) {
        cn_event *event = push_event(CN_EVENT_COMMAND_REFUSED);
        event->value = is_watching ? CN_REPLY_REFUSED : net.refuse_next;
        event->request = (int32_t) net.inputs_sent;
        net.refuse_next = 0;
        if (is_watching || event->value != CN_REPLY_REFUSED) {
            return;
        }
        // the simulation of the server refused it, and that of the player will do it too
    }
    if (net.num_inputs < MAX_INPUTS) {
        net.inputs[net.num_inputs].tick = net.allowed_tick + INPUT_DELAY_TICKS;
        net.inputs[net.num_inputs].input = *input;
        net.inputs[net.num_inputs].input.faction = SIM_FACTION_CITY;
        for (int i = 0; net.place == 2 && i < net.num_battles; i++) {
            if (net.battles[i].id == net.place_id) {
                net.inputs[net.num_inputs].input.faction = (uint8_t) net.battles[i].my_faction;
            }
        }
        net.num_inputs++;
    }
}

int cn_next_input(uint32_t tick, sim_input *input)
{
    if (!net.num_inputs || net.inputs[0].tick > tick) {
        return 0;
    }
    *input = net.inputs[0].input;
    memmove(&net.inputs[0], &net.inputs[1], --net.num_inputs * sizeof(planned_input));
    return 1;
}

int cn_tick_done(uint32_t tick)
{
    return tick % 100 == 0;
}

void cn_report_hash(uint32_t tick, uint64_t hash)
{}

/* ---- Time passes ---- */

static void advance_connection(void)
{
    if (!net.state_until || system_get_ticks() < net.state_until) {
        return;
    }
    net.state_until = 0;
    if (net.state == CN_STATE_CONNECTING) {
        static const struct {
            const char *host;
            int error;
        } failures[] = {
            { "nobody", CN_ERROR_UNREACHABLE }, { "changed", CN_ERROR_SERVER_CHANGED },
            { "old", CN_ERROR_UPDATE_NEEDED }, { "full", CN_ERROR_SERVER_FULL }, { "taken", CN_ERROR_NAME_TAKEN }
        };
        for (int i = 0; i < 5; i++) {
            if (strcmp(net.host, failures[i].host) == 0) {
                net.error = failures[i].error;
                set_state(CN_STATE_FAILED, 0);
                return;
            }
        }
        if (net.has_dropped) {
            set_state(CN_STATE_ONLINE, 0);
        } else if (net.is_known_server) {
            set_state(CN_STATE_LOGGING_IN, 300);
        } else {
            set_state(CN_STATE_CONFIRM_SERVER, 0);
        }
    } else if (net.state == CN_STATE_LOGGING_IN) {
        invent_empire();
        fake_society_reset();
        fake_market_reset();
        set_state(CN_STATE_ONLINE, 0);
    }
}

static void advance_marches(void)
{
    int64_t now = cn_server_time();
    for (int i = 0; i < net.num_marches; i++) {
        cn_march *march = &net.marches[i];
        if (now < march->arrives || march->state == CN_MARCH_FIGHTING || march->state == CN_MARCH_WAITING ||
            march->state == CN_MARCH_STATIONED || march->state == CN_MARCH_CAMPED) {
            continue;
        }
        world_changed();
        if (march->state == CN_MARCH_MOBILIZING) {
            march->state = CN_MARCH_MARCHING;
            march->departed = now;
            march->arrives = now + 25000;
        } else if (march->state == CN_MARCH_MARCHING && march->mission == CN_MISSION_REINFORCE) {
            camp(march);
        } else if (march->state == CN_MARCH_MARCHING) {
            if (march->mine && march->mission != CN_MISSION_SIEGE) {
                march->state = CN_MARCH_STATIONED;
                march->until = now + 6 * 3600000ll;
                if (march->mission == CN_MISSION_BLOCKADE) {
                    announce_blockade(add_blockade(march->to, march->from, march->soldiers, 6 * 3600));
                }
            } else if (march->mine) {
                march->state = CN_MARCH_FIGHTING;
                march->battle = begin_battle(march->to, SIM_FACTION_ATTACKER)->id;
            } else {
                march->state = CN_MARCH_WAITING;
            }
        } else {
            net.marches[i--] = net.marches[--net.num_marches];
        }
    }
    for (int i = 0; i < net.num_shipments; i++) {
        if (now >= net.shipments[i].arrives) {
            net.shipments[i--] = net.shipments[--net.num_shipments];
            world_changed();
        }
    }
}

int cn_poll(cn_event *event)
{
    advance_connection();
    if (net.state == CN_STATE_ONLINE) {
        advance_marches();
        for (int i = 0; i < MAX_REPLIES; i++) {
            delayed_reply *reply = &net.replies[i];
            if (reply->request && system_get_ticks() >= reply->due) {
                cn_event *answer = push_event(CN_EVENT_REPLY);
                answer->request = reply->request;
                answer->value = reply->code;
                answer->id = reply->id;
                reply->request = 0;
                if (reply->enter && reply->code == CN_REPLY_OK) {
                    net.place = reply->enter;
                    net.place_id = reply->id;
                    send_snapshot();
                }
            }
        }
        if (net.has_dropped && net.place) {
            send_snapshot();
        }
        net.has_dropped = 0;
    }
    if (!net.num_events) {
        return 0;
    }
    *event = net.events[net.first_event];
    net.first_event = (net.first_event + 1) % MAX_EVENTS;
    net.num_events--;
    return 1;
}

/* ---- Connection ---- */

int cn_init(const char *data_dir, const char *sim_build_id)
{
    net.is_known_server = getenv("CLAUDIUS_FAKE_KNOWN") != 0;
    return 1;
}

void cn_shutdown(void)
{
    sim_free(net.snapshot);
    net.snapshot = 0;
}

void cn_connect(const char *address, const char *name)
{
    snprintf(net.host, sizeof(net.host), "%s", address);
    snprintf(net.player, sizeof(net.player), "%s", name);
    net.error = 0;
    net.place = 0;
    net.has_dropped = 0;
    set_state(CN_STATE_CONNECTING, 500);
}

void cn_disconnect(void)
{
    net.place = 0;
    net.is_streaming = 0;
    net.state = CN_STATE_OFFLINE;
    net.state_until = 0;
    net.num_events = 0;
    memset(net.replies, 0, sizeof(net.replies));
}

void cn_confirm_server(int accept)
{
    if (accept && net.state == CN_STATE_CONFIRM_SERVER) {
        net.is_known_server = 1;
        set_state(CN_STATE_LOGGING_IN, 300);
    }
}

const char *cn_server_fingerprint(void)
{
    return "3f1c 9ab2 77d0 e4c8 0b65 f21e 8d43 a97c";
}

const char *cn_server_name(void)
{
    return "Imperium Claudii";
}

int cn_get_state(void)
{
    return net.state;
}

int cn_error(void)
{
    return net.error;
}

void cn_get_stats(cn_stats *stats)
{
    memset(stats, 0, sizeof(cn_stats));
    stats->rtt_ms = 38;
    stats->is_quic = 1;
    stats->buffered_ticks = net.is_streaming ? (int) (net.allowed_tick - sim_tick()) : 0;
}

/* ---- Reading the empire ---- */

#define LIST(name, type, list, count) \
    int cn_##name##_count(void) \
    { \
        return count; \
    } \
    int cn_##name##_get(int index, type *out) \
    { \
        if (index < 0 || index >= count) { \
            return 0; \
        } \
        *out = list[index]; \
        return 1; \
    }

LIST(slot, cn_slot, net.slots, net.num_slots)
LIST(city, cn_city, net.cities, net.num_cities)
LIST(order, cn_order, net.orders, net.num_orders)
LIST(shipment, cn_shipment, net.shipments, net.num_shipments)
LIST(march, cn_march, net.marches, net.num_marches)
LIST(battle, cn_battle, net.battles, net.num_battles)
LIST(rome, cn_rome_quota, (&net.rome[RESOURCE_MIN]), (RESOURCE_MAX - RESOURCE_MIN))
LIST(tribute, cn_tribute, net.tributes, net.num_tributes)
LIST(missed, cn_missed, net.missed, net.num_missed)

int cn_away_get(cn_away *out)
{
    *out = net.away;
    return net.away.city != 0;
}

LIST(blockade, cn_blockade, net.blockades, net.num_blockades)

int cn_helper_count(int64_t battle)
{
    int count = 0;
    for (int i = 0; i < net.num_helpers; i++) {
        count += net.helpers[i].battle == battle;
    }
    return count;
}

int cn_helper_get(int64_t battle, int index, cn_helper *out)
{
    for (int i = 0; i < net.num_helpers; i++) {
        if (net.helpers[i].battle == battle && !index--) {
            *out = net.helpers[i].seen;
            return 1;
        }
    }
    return 0;
}

int32_t cn_fleet_cost(int32_t mission)
{
    return mission == CN_MISSION_BLOCKADE ? 250 : mission == CN_MISSION_ESCORT ? 100 : 0;
}

/* ---- Requests ---- */

static int enter(int kind, int64_t id)
{
    net.place = 0;
    net.is_streaming = 0;
    net.has_dropped = 0;
    int request = reply_later(CN_REPLY_OK, id, 700);
    for (int i = 0; i < MAX_REPLIES; i++) {
        if (net.replies[i].request == request) {
            net.replies[i].enter = kind;
        } else if (net.replies[i].enter) {
            net.replies[i].enter = 0;
        }
    }
    return request;
}

int cn_enter_city(int64_t city)
{
    return enter(1, city);
}

int cn_enter_battle(int64_t battle)
{
    return enter(2, battle);
}

void cn_leave(void)
{
    close_stream(CN_CLOSE_LEFT, 0);
}

int cn_found_city(int32_t slot, const char *name)
{
    for (int i = 0; i < net.num_slots; i++) {
        if (net.slots[i].id != slot) {
            continue;
        }
        if (net.slots[i].city) {
            return reply_later(CN_REPLY_TAKEN, 0, 200);
        }
        int64_t id = add_city(i, name, net.player, 1)->id;
        world_changed();
        return reply_later(CN_REPLY_OK, id, 300);
    }
    return reply_later(CN_REPLY_NOT_FOUND, 0, 200);
}

int cn_place_order(int64_t city, int32_t side, int32_t resource, int32_t quantity, int32_t unit_price)
{
    for (int i = 0; i < net.num_orders && quantity > 0; i++) {
        cn_order *order = &net.orders[i];
        if (order->mine || order->resource != resource || order->side == side ||
            (side ? order->unit_price < unit_price : order->unit_price > unit_price)) {
            continue;
        }
        int traded = quantity < order->remaining ? quantity : order->remaining;
        cn_event *event = push_event(CN_EVENT_TRADE_DONE);
        event->city = city;
        event->value = traded;
        event->id = order->unit_price;
        event->resource = resource;
        event->side = side;
        add_shipment(side ? city : order->city, side ? order->city : city, resource, traded, next_random(2), 0, 240);
        quantity -= traded;
        order->remaining -= traded;
        if (!order->remaining) {
            net.orders[i--] = net.orders[--net.num_orders];
        }
    }
    if (quantity > 0) {
        add_order(city, 1, side, resource, quantity, unit_price);
        for (int i = 0; i < net.num_cities && !side; i++) {
            if (net.cities[i].id == city) {
                net.cities[i].escrow += (int64_t) quantity * unit_price;
            }
        }
    }
    world_changed();
    return reply_later(CN_REPLY_OK, net.next_id, 150);
}

int cn_cancel_order(int64_t order)
{
    for (int i = 0; i < net.num_orders; i++) {
        if (net.orders[i].id == order && net.orders[i].mine) {
            net.orders[i] = net.orders[--net.num_orders];
            world_changed();
            return reply_later(CN_REPLY_OK, 0, 150);
        }
    }
    return reply_later(CN_REPLY_NOT_FOUND, 0, 150);
}

/** Of the 8 weapons of the empire a city gets 2 */
int cn_rome_part_get(int64_t city, int32_t resource, cn_rome_part *out)
{
    if (resource < RESOURCE_MIN || resource >= RESOURCE_MAX) {
        return 0;
    }
    int part = resource == RESOURCE_WEAPONS ? 2 : 12;
    int is_own = 0;
    for (int i = 0; i < net.num_cities; i++) {
        is_own |= net.cities[i].id == city && net.cities[i].mine;
    }
    out->buys = out->sells = part;
    out->sells_left = part - (is_own ? net.rome_used[resource][0] : 0);
    out->buys_left = part - (is_own ? net.rome_used[resource][1] : 0);
    return 1;
}

int cn_trade_with_rome(int64_t city, int32_t side, int32_t resource, int32_t quantity)
{
    cn_rome_quota *quota = &net.rome[resource];
    int32_t *left = side ? &quota->buys_left : &quota->sells_left;
    cn_rome_part part;
    cn_rome_part_get(city, resource, &part);
    int left_of_city = side ? part.buys_left : part.sells_left;
    if (quantity > *left || quantity > left_of_city) {
        return reply_later(left_of_city <= *left ? CN_REPLY_QUOTA_EXCEEDED : CN_REPLY_EMPIRE_QUOTA_EXCEEDED, 0, 150);
    }
    net.rome_used[resource][side ? 1 : 0] += quantity;
    *left -= quantity;
    add_shipment(side ? city : 0, side ? 0 : city, resource, quantity, 0, 0, 180);
    world_changed();
    return reply_later(CN_REPLY_OK, net.next_id, 150);
}

int cn_send_march(int64_t from, int64_t to, const int32_t *formations, int32_t count, int32_t demand)
{
    if (fake_net_refuses()) {
        return reply_later(CN_REPLY_NO_LEGIONS, 0, 200);
    }
    for (int i = 0; i < net.num_cities; i++) {
        if (net.cities[i].id == to && net.cities[i].shield_until > cn_server_time()) {
            return reply_later(CN_REPLY_SHIELDED, 0, 200);
        }
        if (net.cities[i].id == to && net.cities[i].neighbour && demand) {
            return reply_later(CN_REPLY_NEIGHBOUR, 0, 200);
        }
    }
    cn_march *march = add_march(from, to, 1, CN_MARCH_MOBILIZING, 16 * count, 0, 6);
    march->demand = demand;
    world_changed();
    return reply_later(CN_REPLY_OK, march->id, 200);
}

int cn_send_fleet(int64_t from, int64_t to, const int32_t *formations, int32_t count, int32_t mission)
{
    cn_march *march = add_march(from, to, 1, CN_MARCH_MOBILIZING, 16 * count, 0, 6);
    march->mission = mission;
    world_changed();
    return reply_later(CN_REPLY_OK, march->id, 200);
}

int cn_reinforce(int64_t from, int64_t to, const int32_t *formations, int32_t count)
{
    const cn_city *city = find_city(to);
    if (fake_net_refuses() || !city || city->allied_legions + count > 3) {
        return reply_later(CN_REPLY_CAMP_FULL, 0, 200);
    }
    cn_march *march = add_march(from, to, 1, CN_MARCH_MOBILIZING, 16 * count, 0, 6);
    march->mission = CN_MISSION_REINFORCE;
    world_changed();
    return reply_later(CN_REPLY_OK, march->id, 200);
}

int cn_recall_march(int64_t march)
{
    for (int i = 0; i < net.num_marches; i++) {
        if (net.marches[i].id == march) {
            if (net.marches[i].state == CN_MARCH_STATIONED && net.marches[i].mission == CN_MISSION_BLOCKADE) {
                open_port(net.marches[i].to, CN_BLOCKADE_RECALLED, 0);
            }
            if (net.marches[i].state == CN_MARCH_CAMPED) {
                count_camp(&net.marches[i], -1);
            }
            net.marches[i].state = CN_MARCH_RETURNING;
            net.marches[i].departed = cn_server_time();
            net.marches[i].arrives = cn_server_time() + 20000;
            world_changed();
            return reply_later(CN_REPLY_OK, 0, 150);
        }
    }
    return reply_later(CN_REPLY_NOT_FOUND, 0, 150);
}

int cn_set_siege_window(int64_t city, int32_t start_minute)
{
    for (int i = 0; i < net.num_cities; i++) {
        if (net.cities[i].id == city) {
            net.cities[i].siege_window_start = start_minute;
        }
    }
    world_changed();
    return reply_later(CN_REPLY_OK, 0, 150);
}

void cn_send_chat(const char *text)
{
    cn_event *event = push_event(CN_EVENT_CHAT);
    event->time = cn_server_time();
    snprintf(event->name, CN_NAME_SIZE, "%s", net.player);
    snprintf(event->text, CN_TEXT_SIZE, "%s", text);
}

/* ---- For the other parts ---- */

const char *fake_net_player(void)
{
    return net.player;
}

int fake_net_reply(int code)
{
    world_changed();
    return reply_later(code, 0, 150);
}

int fake_net_refuses(void)
{
    int is_refused = net.refuse_next != 0;
    net.refuse_next = 0;
    return is_refused;
}

int64_t fake_net_add_own_order(int64_t city, int side, int resource, int quantity, int price)
{
    add_order(city, 1, side, resource, quantity, price);
    return net.next_id;
}

void fake_net_remove_order(int64_t id)
{
    for (int i = 0; i < net.num_orders; i++) {
        if (net.orders[i].id == id) {
            net.orders[i] = net.orders[--net.num_orders];
            return;
        }
    }
}

void fake_net_add_shipment(int64_t from, int64_t to, int resource, int quantity)
{
    add_shipment(from, to, resource, quantity, 0, 0, 1500);
    world_changed();
}
