#include "driver.h"

#include "game/system.h"
#include "online/client/net.h"
#include "online/sim.h"

#include <string.h>

#define MILLIS_PER_TICK 50

/* The server allows 2 ticks every 100 ms. The reserve starts at 2 turns and a half and adapts to the connection */
#define MIN_BUFFER 4
#define START_BUFFER 5
#define MAX_BUFFER 14
#define CALM_MILLIS_TO_SHRINK_BUFFER 20000

/* How much faster or slower the city goes for every tick over or under the reserve: a player does not notice it */
#define SPEED_PERCENT_PER_TICK 3
#define MIN_SPEED_PERCENT 85
#define MAX_SPEED_PERCENT 125

/* Beyond this the city hurries as much as the computer can, leaving time to draw and to react to the player */
#define CATCH_UP_TICKS 40
#define CATCH_UP_FRAME_MILLIS 24
#define CATCH_UP_FAR_TICKS 400
#define CATCH_UP_FAR_FRAME_MILLIS 60
#define NORMAL_FRAME_MILLIS 24

static struct {
    int is_running;
    int is_catching_up;
    uint64_t last_run;
    uint64_t last_stall;
    int is_stalled;
    double average_buffer;
    double pending_millis;    /**< Time of the city that is still to be simulated */
    online_driver_stats stats;
    void (*on_applied)(const sim_input *input, int result);
} data;

void online_driver_start(void (*on_applied)(const sim_input *input, int result))
{
    memset(&data, 0, sizeof(data));
    data.on_applied = on_applied;
    data.is_running = 1;
    data.last_run = system_get_ticks();
    data.last_stall = data.last_run;
    data.average_buffer = START_BUFFER;
    data.stats.target_buffer = START_BUFFER;
}

void online_driver_stop(void)
{
    data.is_running = 0;
    data.is_catching_up = 0;
}

int online_driver_is_catching_up(void)
{
    return data.is_catching_up;
}

const online_driver_stats *online_driver_get_stats(void)
{
    return &data.stats;
}

static int buffered_ticks(void)
{
    cn_stats stats;
    cn_get_stats(&stats);
    return stats.buffered_ticks;
}

static int step(void)
{
    uint32_t tick = sim_tick() + 1;
    if (!cn_can_step(tick)) {
        return 0;
    }
    sim_input input;
    while (cn_next_input(tick, &input)) {
        int result = sim_apply(&input);
        if (data.on_applied) {
            data.on_applied(&input, result);
        }
    }
    sim_step();
    if (cn_tick_done(tick)) {
        cn_report_hash(tick, sim_hash());
    }
    data.stats.ticks++;
    return 1;
}

static void adapt_reserve(int buffered, uint64_t now, int elapsed)
{
    // the average of about a second, because the ticks arrive two at a time
    double weight = elapsed >= 1000 ? 1 : elapsed / 1000.0;
    data.average_buffer += (buffered - data.average_buffer) * weight;

    if (now - data.last_stall > CALM_MILLIS_TO_SHRINK_BUFFER && data.stats.target_buffer > MIN_BUFFER) {
        data.stats.target_buffer--;
        data.last_stall = now;
    }
}

static void note_stall(uint64_t now)
{
    if (!data.is_stalled) {
        data.is_stalled = 1;
        data.stats.stalls++;
        data.last_stall = now;
        if (data.stats.target_buffer < MAX_BUFFER) {
            data.stats.target_buffer += 2;
        }
    }
}

static int speed_percent(void)
{
    int speed = 100 + (int) ((data.average_buffer - data.stats.target_buffer) * SPEED_PERCENT_PER_TICK);
    if (speed < MIN_SPEED_PERCENT) {
        return MIN_SPEED_PERCENT;
    }
    return speed > MAX_SPEED_PERCENT ? MAX_SPEED_PERCENT : speed;
}

static void catch_up(int buffered, uint64_t now)
{
    uint64_t limit = now + (buffered > CATCH_UP_FAR_TICKS ? CATCH_UP_FAR_FRAME_MILLIS : CATCH_UP_FRAME_MILLIS);
    int ticks = 0;
    while (buffered > data.stats.target_buffer && step()) {
        buffered--;
        ticks++;
        if (system_get_ticks() >= limit) {
            break;
        }
    }
    data.is_catching_up = buffered > data.stats.target_buffer;
    data.average_buffer = buffered;
    data.pending_millis = 0;
    if (ticks > data.stats.max_ticks_per_frame) {
        data.stats.max_ticks_per_frame = ticks;
    }
}

static void play(int buffered, uint64_t now, int elapsed)
{
    adapt_reserve(buffered, now, elapsed);
    data.pending_millis += elapsed * speed_percent() / 100.0;
    int ticks = 0;
    while (data.pending_millis >= MILLIS_PER_TICK) {
        if (!step()) {
            // the time that passes while waiting is not recovered in a rush: the reserve will do it slowly
            data.pending_millis = MILLIS_PER_TICK;
            note_stall(now);
            break;
        }
        data.is_stalled = 0;
        data.pending_millis -= MILLIS_PER_TICK;
        ticks++;
        if (system_get_ticks() - now >= NORMAL_FRAME_MILLIS) {
            break;
        }
    }
    if (ticks > data.stats.max_ticks_per_frame) {
        data.stats.max_ticks_per_frame = ticks;
    }
}

void online_driver_run(void)
{
    if (!data.is_running) {
        return;
    }
    uint64_t now = system_get_ticks();
    int elapsed = (int) (now - data.last_run);
    data.last_run = now;
    int buffered = buffered_ticks();
    if (data.is_catching_up || buffered > CATCH_UP_TICKS) {
        catch_up(buffered, now);
    } else {
        play(buffered, now, elapsed);
    }
    int spent = (int) (system_get_ticks() - now);
    if (spent > data.stats.max_frame_millis) {
        data.stats.max_frame_millis = spent;
    }
}
