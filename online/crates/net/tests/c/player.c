/* A whole game through net.h, without the game: founds a city, plays it, damages it once, and loses the connection.
 * The server is in tests/abi.rs, and so is the city: a number that follows the same rule on both sides. */

#include "online/client/net.h"

#include <inttypes.h>
#include <stdio.h>
#include <string.h>
#include <time.h>

#define CHECK(condition) do { \
        if (!(condition)) { \
            printf("line %d: %s\n", __LINE__, #condition); \
            return 1; \
        } \
    } while (0)

static struct {
    uint32_t tick;
    uint64_t state;
} city;

static int snapshots;
static int damaged;
static cn_event last_of[CN_EVENT_ARMY_TOO_SMALL + 1];
static int seen[CN_EVENT_ARMY_TOO_SMALL + 1];

static void mix(int32_t value)
{
    city.state = (city.state ^ (uint32_t) value) * 0x100000001b3ull;
}

static void simulate(void)
{
    while (cn_can_step(city.tick + 1)) {
        uint32_t tick = city.tick + 1;
        sim_input input;
        while (cn_next_input(tick, &input)) {
            mix(input.type);
            mix(input.faction);
            for (int i = 0; i < input.argc; i++) {
                mix(input.args[i]);
            }
        }
        city.tick = tick;
        city.state = ((city.state << 7) | (city.state >> 57)) + tick;
        if (tick == 1050 && !damaged) {
            damaged = 1;
            city.state ^= 1;
        }
        if (cn_tick_done(tick)) {
            cn_report_hash(tick, city.state ^ 0x5555);
        }
    }
}

static void load(const cn_event *event)
{
    int ok = event->size == 12 && event->data;
    if (ok) {
        // both ends of the test are little endian
        memcpy(&city.tick, event->data, 4);
        memcpy(&city.state, event->data + 4, 8);
        snapshots++;
    }
    cn_snapshot_loaded(ok, city.tick);
}

/** @return 1 when an event of this type has arrived, 0 if it takes too long */
static int wait_for(int type)
{
    for (int i = 0; i < 5000; i++) {
        cn_event event;
        while (cn_poll(&event)) {
            if (event.type == CN_EVENT_SNAPSHOT) {
                load(&event);
            }
            last_of[event.type] = event;
            seen[event.type]++;
        }
        simulate();
        if (seen[type]) {
            seen[type] = 0;
            return 1;
        }
        struct timespec pause = { 0, 3000000 };
        nanosleep(&pause, 0);
    }
    return 0;
}

static int wait_for_state(cn_state state)
{
    while (cn_get_state() != (int) state) {
        if (!wait_for(CN_EVENT_STATE_CHANGED)) {
            return 0;
        }
    }
    return 1;
}

static int check_null_arguments(void)
{
    CHECK(cn_poll(0) == 0);
    CHECK(cn_slot_get(0, 0) == 0);
    CHECK(cn_next_input(1, 0) == 0);
    cn_send_input(0);
    cn_get_stats(0);
    cn_send_chat(0);
    CHECK(cn_send_march(1, 2, 0, 3, 0) >= 0);
    CHECK(cn_send_fleet(1, 2, 0, 3, CN_MISSION_BLOCKADE) >= 0);
    CHECK(cn_blockade_get(0, 0) == 0 && cn_fleet_cost(CN_MISSION_SIEGE) == 0);
    CHECK(cn_garrison_get(1, 0) == 0);
    CHECK(cn_found_city(1, 0) >= 0);
    return 0;
}

int main(int argc, char **argv)
{
    CHECK(argc == 4);
    // before the beginning
    CHECK(cn_get_state() == CN_STATE_OFFLINE && cn_city_count() == 0 && cn_server_name()[0] == 0);
    CHECK(check_null_arguments() == 0);
    CHECK(cn_init(0, 0) == 0);

    CHECK(cn_init(argv[1], argv[3]) == 1);
    CHECK(check_null_arguments() == 0);
    cn_connect(argv[2], "Marcus");
    CHECK(wait_for_state(CN_STATE_CONFIRM_SERVER));
    printf("fingerprint %s\n", cn_server_fingerprint());
    cn_confirm_server(1);
    CHECK(wait_for_state(CN_STATE_ONLINE));
    CHECK(cn_error() == CN_ERROR_NONE);
    // now, because the server waits for us: later the connection may be gone already
    cn_stats stats;
    cn_get_stats(&stats);
    printf("server %s, quic %d\n", cn_server_name(), stats.is_quic);

    cn_slot slot;
    CHECK(cn_slot_count() == 2 && cn_slot_get(1, &slot) && !cn_slot_get(2, &slot) && !cn_slot_get(-1, &slot));
    printf("slot %d %d %d %d %" PRId64 " %" PRIx64 " %s\n", slot.id, slot.x, slot.y, slot.coastal, slot.city,
        (uint64_t) slot.produces, slot.name);
    int request = cn_found_city(slot.id, "Nova Roma");
    CHECK(request > 0);
    while (last_of[CN_EVENT_REPLY].request != request) {
        CHECK(wait_for(CN_EVENT_REPLY));
    }
    CHECK(last_of[CN_EVENT_REPLY].value == CN_REPLY_OK);
    int64_t id = last_of[CN_EVENT_REPLY].id;
    cn_city own;
    CHECK(cn_city_count() == 1 && cn_city_get(0, &own) && own.id == id && own.mine);
    printf("city %" PRId64 " %s of %s\n", own.id, own.name, own.owner);

    request = cn_enter_city(id);
    CHECK(wait_for(CN_EVENT_SNAPSHOT));
    CHECK(last_of[CN_EVENT_SNAPSHOT].id == id && last_of[CN_EVENT_SNAPSHOT].value == 0);
    sim_input input = { SIM_CMD_LEGION_MOVE, SIM_FACTION_CITY, 3, { 1, -2, 2147483647 } };
    cn_send_input(&input);
    CHECK(wait_for(CN_EVENT_STREAM_CLOSED));
    CHECK(last_of[CN_EVENT_STREAM_CLOSED].value == CN_CLOSE_BESIEGED);
    cn_get_stats(&stats);
    printf("besieged in %" PRId64 " at tick %u, state %016" PRIx64 ", %d snapshots, %d desyncs\n",
        last_of[CN_EVENT_STREAM_CLOSED].id, city.tick, city.state, snapshots, stats.desyncs);
    CHECK(cn_server_time() > 1700000000000ll);

    // the server vanishes, comes back, and does not want us any more
    CHECK(wait_for_state(CN_STATE_FAILED));
    CHECK(cn_error() == CN_ERROR_REPLACED);
    printf("the end: %s\n", last_of[CN_EVENT_STATE_CHANGED].text);
    cn_connect("what?", "");
    CHECK(cn_get_state() == CN_STATE_FAILED && cn_error() == CN_ERROR_BAD_ADDRESS);
    cn_disconnect();
    CHECK(cn_get_state() == CN_STATE_OFFLINE);
    cn_shutdown();
    cn_shutdown();
    CHECK(check_null_arguments() == 0);
    CHECK(cn_init(argv[1], argv[3]) == 1);
    cn_shutdown();
    return 0;
}
