#include "sim.h"

#include "building/construction.h"
#include "city/finance.h"
#include "city/labor.h"
#include "city/population.h"
#include "city/ratings.h"
#include "city/resource.h"
#include "core/buffer.h"
#include "core/config.h"
#include "core/log.h"
#include "core/random.h"
#include "core/time.h"
#include "empire/city.h"
#include "figure/formation.h"
#include "game/file.h"
#include "game/file_io.h"
#include "game/resource.h"
#include "game/save_version.h"
#include "game/settings.h"
#include "game/tick.h"
#include "game/time.h"
#include "online/absence.h"
#include "online/city_preview.h"
#include "online/command.h"
#include "online/debt.h"
#include "online/economy.h"
#include "online/extra_state.h"
#include "online/founding.h"
#include "online/land.h"
#include "online/rock_clearing.h"
#include "online/sim_hash.h"
#include "online/sim_rules.h"
#include "online/state_check.h"
#include "online/upkeep.h"
#include "online/war.h"

#include <stdlib.h>
#include <string.h>

#define SNAPSHOT_MAGIC 0x4e534c43 // "CLSN"
/**
 * The saved game inside of the envelope does not say its version. If this array has a negative size, the version of the saved
 * games changed: give the snapshots a new version too, and load version 2 as SNAPSHOT_SAVE_GAME_VERSION.
 */
#define SNAPSHOT_VERSION 2
#define SNAPSHOT_SAVE_GAME_VERSION 0xc3
typedef char same_save_game_version[SAVE_GAME_CURRENT_VERSION == SNAPSHOT_SAVE_GAME_VERSION ? 1 : -1];
#define SNAPSHOT_CHECKSUM_OFFSET 8 // after the magic number and the version
#define SNAPSHOT_HEADER_SIZE 28 // without the rules
#define MAX_RULES_SIZE 8192
#define MAX_EVENTS 4096

#ifndef SIM_BUILD_ID
#define SIM_BUILD_ID "dev"
#endif

static struct {
    int online;
    int has_city;
    int is_running;
    int is_stepping;
    uint32_t tick;
    struct {
        sim_event items[MAX_EVENTS];
        unsigned int first;
        unsigned int count;
        uint32_t seq;
    } events;
} data;

/* Saved after the state of the game, in this order */
static const struct {
    void (*reset)(void);
    void (*save)(buffer *buf);  /**< must allocate the buffer with buffer_init_dynamic() */
    int (*load)(buffer *buf);   /**< @return 0 if the data is invalid. It may come from the network */
} SECTIONS[] = {
    { extra_state_reset, extra_state_save_state, extra_state_load_state },
    { economy_reset, economy_save_state, economy_load_state },
    { war_reset, war_save_state, war_load_state },
    { absence_reset, absence_save_state, absence_load_state },
    { rock_clearing_reset, rock_clearing_save_state, rock_clearing_load_state },
    { upkeep_reset, upkeep_save_state, upkeep_load_state },
    { debt_reset, debt_save_state, debt_load_state },
};

#define NUM_SECTIONS (sizeof(SECTIONS) / sizeof(SECTIONS[0]))
#define NUM_FIRST_SECTIONS 3 // the others are not in the oldest snapshots

const char *sim_build_id(void)
{
    return SIM_BUILD_ID;
}

int sim_is_online(void)
{
    return data.online;
}

void sim_set_online(int online)
{
    city_preview_discard();
    data.online = online;
    if (!online) {
        // the next city may be of a single player game
        war_reset();
        war_set_player_faction(SIM_FACTION_CITY);
        absence_reset();
        rock_clearing_reset();
        upkeep_reset();
        debt_reset();
        time_reset_update_stamp();
        config_stop_imposing_gameplay();
        setting_stop_imposing_rules();
    }
}

/** Whatever runs between these two must do the same on every computer */
static void begin_simulation(void)
{
    // neither what the governor is about to build nor the building selected in the menu may have any influence
    city_preview_discard();
    building_construction_enter_simulation();
    data.is_running = 1;
    time_next_update_stamp();
    random_set_deterministic(1);
}

static void end_simulation(void)
{
    random_set_deterministic(0);
    data.is_running = 0;
    building_construction_leave_simulation();
}

int sim_is_running(void)
{
    return data.is_running;
}

static void reset_sections(void)
{
    for (unsigned int i = 0; i < NUM_SECTIONS; i++) {
        SECTIONS[i].reset();
    }
}

static int load_sections(const uint8_t *bytes, size_t size)
{
    for (unsigned int i = 0; i < NUM_SECTIONS; i++) {
        if (!size && i >= NUM_FIRST_SECTIONS) {
            return 1; // the rest was reset
        }
        if (size < sizeof(uint32_t)) {
            return 0;
        }
        buffer buf;
        buffer_init(&buf, (void *) bytes, size);
        uint32_t section_size = buffer_read_u32(&buf); // includes itself
        if (section_size < sizeof(uint32_t) || section_size > size) {
            return 0;
        }
        // same bytes that `save` produced, so buffer_load_dynamic() works
        buffer_init(&buf, (void *) bytes, section_size);
        if (!SECTIONS[i].load(&buf)) {
            return 0;
        }
        bytes += section_size;
        size -= section_size;
    }
    return size == 0;
}

static void clear_events(void)
{
    data.events.first = 0;
    data.events.count = 0;
    data.events.seq = 0;
}

static int found_city(const char *map_path, uint32_t seed)
{
    static const uint8_t NAME[] = "Online";
    random_init();
    int has_started = strncmp(map_path, LAND_PREFIX, strlen(LAND_PREFIX)) == 0 ?
        game_file_start_scenario_from_land(NAME, map_path, seed) : game_file_start_scenario_from_path(NAME, map_path);
    if (!has_started) {
        return SIM_ERR_BAD_MAP;
    }
    random_seed(seed);
    founding_prepare_city(seed);
    if (sim_rules_starting_treasury() >= 0) {
        city_finance_treasury_add(sim_rules_starting_treasury() - city_finance_treasury());
    }
    if (!state_check_city()) {
        return SIM_ERR_BAD_MAP; // it could never be loaded again
    }
    data.tick = 0;
    data.has_city = 1;
    return SIM_OK;
}

int sim_new_city(const char *map_path, const char *rules, uint32_t seed)
{
    data.online = 1;
    data.has_city = 0;
    clear_events();
    if (!sim_rules_set(rules)) {
        return SIM_ERR_BAD_ARGS;
    }
    reset_sections();
    begin_simulation();
    int result = found_city(map_path, seed);
    end_simulation();
    return result;
}

static uint64_t snapshot_checksum(const uint8_t *snapshot, size_t size)
{
    size_t start = SNAPSHOT_CHECKSUM_OFFSET + sizeof(uint64_t);
    return sim_hash_bytes(snapshot + start, size - start);
}

void sim_snapshot_write_checksum(uint8_t *snapshot, size_t size)
{
    uint64_t checksum = snapshot_checksum(snapshot, size);
    for (int i = 0; i < 8; i++) {
        snapshot[SNAPSHOT_CHECKSUM_OFFSET + i] = (uint8_t) (checksum >> (8 * i));
    }
}

int sim_save(uint8_t **out, size_t *out_size)
{
    if (!data.has_city) {
        return SIM_ERR_NO_CITY;
    }
    city_preview_discard();
    static char rules[MAX_RULES_SIZE];
    size_t rules_size = sim_rules_write(rules, sizeof(rules));

    uint8_t *state;
    size_t state_size;
    if (!game_file_io_write_state_to_buffer(&state, &state_size)) {
        return SIM_ERR_BAD_SNAPSHOT;
    }
    buffer sections[NUM_SECTIONS];
    size_t size = SNAPSHOT_HEADER_SIZE + rules_size + state_size;
    for (unsigned int i = 0; i < NUM_SECTIONS; i++) {
        SECTIONS[i].save(&sections[i]);
        size += sections[i].size;
    }
    uint8_t *result = malloc(size);
    if (!result) {
        for (unsigned int i = 0; i < NUM_SECTIONS; i++) {
            free(sections[i].data);
        }
        free(state);
        return SIM_ERR_BAD_SNAPSHOT;
    }
    buffer buf;
    buffer_init(&buf, result, size);
    buffer_write_u32(&buf, SNAPSHOT_MAGIC);
    buffer_write_u32(&buf, SNAPSHOT_VERSION);
    buffer_write_u32(&buf, 0); // checksum
    buffer_write_u32(&buf, 0);
    buffer_write_u32(&buf, data.tick);
    buffer_write_u32(&buf, (uint32_t) rules_size);
    buffer_write_raw(&buf, rules, rules_size);
    buffer_write_u32(&buf, (uint32_t) state_size);
    buffer_write_raw(&buf, state, state_size);
    free(state);
    for (unsigned int i = 0; i < NUM_SECTIONS; i++) {
        buffer_write_raw(&buf, sections[i].data, sections[i].size);
        free(sections[i].data);
    }
    sim_snapshot_write_checksum(result, size);
    *out = result;
    *out_size = size;
    return SIM_OK;
}

static int load_snapshot(const uint8_t *snapshot, size_t size)
{
    static char rules[MAX_RULES_SIZE + 1];
    city_preview_discard();
    data.has_city = 0;
    data.online = 1;
    clear_events();
    if (size < SNAPSHOT_HEADER_SIZE) {
        return SIM_ERR_BAD_SNAPSHOT;
    }
    buffer buf;
    buffer_init(&buf, (void *) snapshot, size);
    if (buffer_read_u32(&buf) != SNAPSHOT_MAGIC) {
        return SIM_ERR_BAD_SNAPSHOT;
    }
    if (buffer_read_u32(&buf) != SNAPSHOT_VERSION) {
        return SIM_ERR_VERSION;
    }
    uint64_t checksum = buffer_read_u32(&buf);
    checksum |= (uint64_t) buffer_read_u32(&buf) << 32;
    if (checksum != snapshot_checksum(snapshot, size)) {
        return SIM_ERR_BAD_SNAPSHOT;
    }
    uint32_t tick = buffer_read_u32(&buf);
    uint32_t rules_size = buffer_read_u32(&buf);
    if (rules_size > MAX_RULES_SIZE || rules_size > size - SNAPSHOT_HEADER_SIZE) {
        return SIM_ERR_BAD_SNAPSHOT;
    }
    buffer_read_raw(&buf, rules, rules_size);
    rules[rules_size] = 0;
    uint32_t state_size = buffer_read_u32(&buf);
    size_t header_size = SNAPSHOT_HEADER_SIZE + rules_size;
    if (state_size > size - header_size) {
        return SIM_ERR_BAD_SNAPSHOT;
    }
    if (!sim_rules_set(rules)) {
        return SIM_ERR_BAD_SNAPSHOT;
    }
    reset_sections();
    if (!game_file_load_state(snapshot + header_size, state_size)) {
        return SIM_ERR_BAD_SNAPSHOT;
    }
    if (!load_sections(snapshot + header_size + state_size, size - header_size - state_size) || !state_check_city()) {
        return SIM_ERR_BAD_SNAPSHOT;
    }
    data.tick = tick;
    data.has_city = 1;
    return SIM_OK;
}

int sim_load(const uint8_t *snapshot, size_t size)
{
    begin_simulation();
    int result = load_snapshot(snapshot, size);
    end_simulation();
    return result;
}

void sim_free(void *ptr)
{
    free(ptr);
}

int sim_apply(const sim_input *input)
{
    if (!data.has_city) {
        return SIM_ERR_NO_CITY;
    }
    if (input->argc > SIM_MAX_ARGS) {
        return SIM_ERR_BAD_ARGS;
    }
    begin_simulation();
    int result = command_apply(input);
    end_simulation();
    return result;
}

void sim_step(void)
{
    if (!data.has_city) {
        return;
    }
    data.tick++;
    data.is_stepping = 1;
    begin_simulation();
    game_tick_run();
    end_simulation();
    data.is_stepping = 0;
    data.events.seq = 0;
}

uint32_t sim_tick(void)
{
    return data.tick;
}

void sim_emit(uint16_t type, int argc, const int32_t *args)
{
    if (!data.online) {
        return;
    }
    if (data.events.count >= MAX_EVENTS) {
        log_error("Event queue is full, dropping event", 0, type);
        return;
    }
    sim_event *event = &data.events.items[(data.events.first + data.events.count++) % MAX_EVENTS];
    memset(event, 0, sizeof(sim_event));
    // inputs are applied before the tick they belong to
    event->tick = data.is_stepping ? data.tick : data.tick + 1;
    event->seq = data.events.seq++;
    event->type = type;
    event->argc = argc > SIM_MAX_ARGS ? SIM_MAX_ARGS : argc;
    memcpy(event->args, args, event->argc * sizeof(int32_t));
}

int sim_poll_event(sim_event *out)
{
    if (!data.events.count) {
        return 0;
    }
    *out = data.events.items[data.events.first];
    data.events.first = (data.events.first + 1) % MAX_EVENTS;
    data.events.count--;
    return 1;
}

int sim_get_summary(sim_summary *out)
{
    memset(out, 0, sizeof(sim_summary));
    if (!data.has_city) {
        return SIM_ERR_NO_CITY;
    }
    out->tick = data.tick;
    out->year = game_time_year();
    out->month = game_time_month();
    out->day = game_time_day();
    out->population = city_population();
    out->treasury = city_finance_treasury();
    out->culture = city_rating_culture();
    out->prosperity = city_rating_prosperity();
    out->peace = city_rating_peace();
    out->favor = city_rating_favor();
    out->unemployment_percent = city_labor_unemployment_percentage();
    out->num_legions = formation_get_num_legions();
    out->in_battle = war_in_battle();
    out->is_coastal = founding_is_coastal();
    out->resource_count = RESOURCE_MAX;
    for (int r = RESOURCE_MIN; r < RESOURCE_MAX; r++) {
        out->stored[r] = city_resource_get_total_amount(r, 0);
        out->produces[r] = resource_is_raw_material(r) || resource_is_food(r) ?
            empire_can_produce_resource_naturally(r) : 0;
    }
    return SIM_OK;
}

int sim_get_room(int resource)
{
    int is_stored = resource >= RESOURCE_MIN && resource < RESOURCE_MAX && resource_is_storable(resource);
    return data.has_city && is_stored ? economy_room_for(resource) : 0;
}

int sim_get_legions(sim_legion *out, int max)
{
    int total = 0;
    for (int i = 1; i < formation_count() && total < max; i++) {
        const formation *m = formation_get(i);
        if (!m->in_use || !m->is_legion) {
            continue;
        }
        sim_legion *legion = &out[total++];
        memset(legion, 0, sizeof(sim_legion));
        legion->formation_id = m->id;
        legion->faction = m->faction_id;
        legion->figure_type = m->figure_type;
        legion->alive = m->num_figures;
        legion->max = m->max_figures;
        legion->morale = m->morale;
        legion->x = m->standard_x;
        legion->y = m->standard_y;
        legion->layout = m->layout;
        legion->in_city = !m->in_distant_battle;
        legion->has_military_training = m->has_military_training;
    }
    return total;
}
