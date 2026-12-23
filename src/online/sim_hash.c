#include "sim.h"

#include "building/building.h"
#include "city/data_private.h"
#include "city/emperor.h"
#include "core/buffer.h"
#include "figure/figure.h"
#include "figure/formation.h"
#include "game/file_io.h"
#include "online/city_preview.h"
#include "map/grid.h"
#include "map/property.h"
#include "map/terrain.h"
#include "online/absence.h"
#include "online/debt.h"
#include "online/economy.h"
#include "online/extra_state.h"
#include "online/rock_clearing.h"
#include "online/sim_fields.h"
#include "online/sim_hash.h"
#include "online/sim_rules.h"
#include "online/upkeep.h"
#include "online/war.h"

#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#define MAX_SECTIONS 160 // for the report only, the hash has them all
#define MAX_SECTION_NAME 32
#define MAX_LINE 8192
#define MAX_RULES 4096
#define DESCRIBED_BYTES_PER_LINE 32

#define NUM_KEYS 512

static struct {
    uint64_t keys[NUM_KEYS];
    int has_keys;
    struct {
        char name[MAX_SECTION_NAME];
        uint64_t hash;
    } sections[MAX_SECTIONS];
    int num_sections;
    uint64_t hash;
    void (*write_line)(const char *line);
    const uint8_t *edge_grid;
} data;

static uint64_t mix(uint64_t value)
{
    value = (value ^ (value >> 30)) * 0xbf58476d1ce4e5b9ull;
    value = (value ^ (value >> 27)) * 0x94d049bb133111ebull;
    return value ^ (value >> 31);
}

static void init_keys(void)
{
    if (data.has_keys) {
        return;
    }
    for (int i = 0; i < NUM_KEYS; i++) {
        data.keys[i] = mix((i + 1) * 0x9e3779b97f4a7c15ull) | 1;
    }
    data.has_keys = 1;
}

static uint64_t rotate(uint64_t value, int bits)
{
    return value << bits | value >> (64 - bits);
}

/** The same bytes give the same value in every system */
static uint64_t read_word(const uint8_t *bytes)
{
    uint64_t word;
    memcpy(&word, bytes, sizeof(word));
#if defined(__BYTE_ORDER__) && __BYTE_ORDER__ == __ORDER_BIG_ENDIAN__
    word = __builtin_bswap64(word);
#endif
    return word;
}

uint64_t sim_hash_bytes(const uint8_t *bytes, size_t size)
{
    uint64_t lanes[4] = { 0x60ea27eeadc0b5d6ull, 0xc2b2ae3d27d4eb4full, 0x165667b19e3779f9ull, 0x61c8864e7a143579ull };
    uint64_t hash = size * 0x9e3779b185ebca87ull;
    size_t i = 0;
    for (; i + 32 <= size; i += 32) {
        for (int lane = 0; lane < 4; lane++) {
            lanes[lane] = rotate(lanes[lane] + read_word(bytes + i + 8 * lane) * 0xc2b2ae3d27d4eb4full, 31) *
                0x9e3779b185ebca87ull;
        }
    }
    for (int lane = 0; lane < 4; lane++) {
        hash = mix(hash ^ lanes[lane]);
    }
    for (; i < size; i++) {
        hash = (hash ^ bytes[i]) * 0x100000001b3ull;
    }
    return mix(hash);
}

static void add_section(const char *name, uint64_t hash)
{
    data.hash = mix(data.hash + 0x9e3779b97f4a7c15ull) ^ hash;
    if (data.num_sections < MAX_SECTIONS) {
        snprintf(data.sections[data.num_sections].name, MAX_SECTION_NAME, "%s", name);
        data.sections[data.num_sections].hash = hash;
        data.num_sections++;
    }
}

static void describe_bytes(const char *name, const uint8_t *bytes, size_t size)
{
    char line[MAX_SECTION_NAME + 32 + 2 * DESCRIBED_BYTES_PER_LINE];
    for (size_t i = 0; i < size; i += DESCRIBED_BYTES_PER_LINE) {
        int length = 0;
        int is_empty = 1;
        length += snprintf(line, sizeof(line), "%s %u: ", name, (unsigned int) i);
        for (size_t j = i; j < size && j < i + DESCRIBED_BYTES_PER_LINE; j++) {
            is_empty &= !bytes[j];
            length += snprintf(&line[length], sizeof(line) - length, "%02x", bytes[j]);
        }
        if (!is_empty) {
            data.write_line(line);
        }
    }
}

static void visit_bytes(const char *name, const uint8_t *bytes, size_t size)
{
    if (data.write_line) {
        describe_bytes(name, bytes, size);
    } else {
        add_section(name, sim_hash_bytes(bytes, size));
    }
}

#define HASH_FIELD(field) sum += ((uint64_t) (int64_t) item->field + 1) * data.keys[key++];
#define HASH_ARRAY(field) \
    for (unsigned int i = 0; i < sizeof(item->field) / sizeof(item->field[0]); i++) { \
        sum += ((uint64_t) (int64_t) item->field[i] + 1) * data.keys[key++]; \
    }
#define DESCRIBE_FIELD(field) \
    if (item->field && length < sizeof(line)) { \
        length += snprintf(&line[length], sizeof(line) - length, " %s=%lld", #field, (long long) item->field); \
    }
#define DESCRIBE_ARRAY(field) \
    for (unsigned int i = 0; i < sizeof(item->field) / sizeof(item->field[0]); i++) { \
        if (item->field[i] && length < sizeof(line)) { \
            length += snprintf(&line[length], sizeof(line) - length, " %s[%u]=%lld", \
                #field, i, (long long) item->field[i]); \
        } \
    }

/** Defines visit_<type>s(): one sum of products per item, which the processor calculates out of order */
#define DEFINE_VISIT(type, fields) \
static uint64_t hash_##type(const type *item) \
{ \
    uint64_t sum = 0; \
    unsigned int key = 0; \
    fields(HASH_FIELD, HASH_ARRAY) \
    return mix(sum); \
} \
\
static void describe_##type(const type *item) \
{ \
    char line[MAX_LINE]; \
    size_t length = snprintf(line, sizeof(line), #type " %u:", item->id); \
    fields(DESCRIBE_FIELD, DESCRIBE_ARRAY) \
    data.write_line(line); \
} \
\
static void visit_##type##s(unsigned int count, type *(*get)(unsigned int), int (*is_used)(const type *)) \
{ \
    uint64_t hash = count; \
    for (unsigned int i = 0; i < count; i++) { \
        const type *item = get(i); \
        if (!is_used(item)) { \
            continue; \
        } \
        if (data.write_line) { \
            describe_##type(item); \
        } else { \
            hash = rotate(hash ^ hash_##type(item), 27) * 0x9e3779b185ebca87ull; \
        } \
    } \
    if (!data.write_line) { \
        add_section(#type "s", mix(hash)); \
    } \
}

DEFINE_VISIT(building, BUILDING_FIELDS)
DEFINE_VISIT(figure, FIGURE_FIELDS)
DEFINE_VISIT(formation, FORMATION_FIELDS)

static int is_used_building(const building *b)
{
    return b->state != BUILDING_STATE_UNUSED;
}

static int is_used_figure(const figure *f)
{
    return f->state != 0;
}

static int is_used_formation(const formation *m)
{
    return m->in_use;
}

static formation *get_formation(unsigned int id)
{
    return formation_get((int) id);
}

/** Buildings are visited by type in the order of these lists */
static void visit_building_order(void)
{
    uint64_t hash = 0;
    for (building_type type = BUILDING_NONE; type < BUILDING_TYPE_MAX; type++) {
        unsigned int count = 0;
        // a broken list could be circular
        for (const building *b = building_first_of_type(type); b && count <= building_count(); b = b->next_of_type) {
            hash = rotate(hash ^ b->id, 27) * 0x9e3779b185ebca87ull + type;
            count++;
        }
    }
    if (data.write_line) {
        describe_bytes("building_order", (const uint8_t *) &hash, sizeof(hash));
    } else {
        add_section("building_order", mix(hash));
    }
}

/** The grids of map/property.c mix state of the simulation with what is needed to draw */
static void visit_properties(const uint8_t *edges, const uint8_t *bitfields)
{
    static uint8_t items[3 * GRID_SIZE * GRID_SIZE];
    for (int i = 0; i < GRID_SIZE * GRID_SIZE; i++) {
        int is_building = map_terrain_is(i, TERRAIN_BUILDING) != 0;
        uint16_t bits = bitfields[2 * i] | bitfields[2 * i + 1] << 8;
        items[3 * i] = map_property_simulation_edge(edges[i], is_building);
        bits = map_property_simulation_bits(bits, is_building);
        items[3 * i + 1] = bits & 0xff;
        items[3 * i + 2] = bits >> 8;
    }
    visit_bytes("properties", items, sizeof(items));
}

static void visit_piece(const char *name, const uint8_t *bytes, size_t size)
{
    if (strcmp(name, "edge_grid") == 0) {
        data.edge_grid = bytes;
    } else if (strcmp(name, "bitfields_grid") == 0) {
        visit_properties(data.edge_grid, bytes);
    } else {
        visit_bytes(name, bytes, size);
    }
}

/** What the windows of this player write in the data of the city */
static void clear_interface_state(void)
{
    city_data.emperor.selected_gift_size = 0;
    city_data.emperor.donate_amount = 0;
    for (int i = 0; i < GIFT_MAX; i++) {
        city_data.emperor.gifts[i].cost = 0; // always calculated before it is used
    }
    city_data.festival.selected.god = 0;
    city_data.festival.selected.size = 0;
    city_data.ratings.selected = 0;
    city_data.population.graph_order = 0;
    memset(&city_data.sound, 0, sizeof(city_data.sound));
}

/** All of it, as it is in memory: only numbers of fixed size, and what is between them is always 0 */
static void visit_city_data(void)
{
    static struct city_data_t backup;
    memcpy(&backup, &city_data, sizeof(backup));
    clear_interface_state();
    visit_bytes("city_data", (const uint8_t *) &city_data, sizeof(city_data));
    memcpy(&city_data, &backup, sizeof(backup));
}

static void visit_section(const char *name, void (*save)(buffer *buf))
{
    buffer buf;
    save(&buf);
    visit_bytes(name, buf.data, buf.size);
    free(buf.data);
}

static void visit_everything(void)
{
    char rules[MAX_RULES];

    city_preview_discard();
    init_keys();
    data.num_sections = 0;
    data.hash = 0;

    uint32_t tick = sim_tick();
    uint8_t tick_bytes[4] = { tick & 0xff, (tick >> 8) & 0xff, (tick >> 16) & 0xff, tick >> 24 };
    visit_bytes("tick", tick_bytes, sizeof(tick_bytes));
    visit_bytes("rules", (const uint8_t *) rules, sim_rules_write(rules, sizeof(rules)));

    visit_buildings(building_count(), building_get, is_used_building);
    visit_building_order();
    visit_figures(figure_count(), figure_get, is_used_figure);
    visit_formations(formation_count(), get_formation, is_used_formation);

    visit_city_data();
    game_file_io_visit_simulation_state(visit_piece);
    extra_state_visit(visit_bytes);
    visit_section("economy", economy_save_state);
    visit_section("war", war_save_state);
    visit_section("absence", absence_save_state);
    visit_section("rock_clearing", rock_clearing_save_state);
    visit_section("upkeep", upkeep_save_state);
    visit_section("debt", debt_save_state);
}

uint64_t sim_hash(void)
{
    visit_everything();
    return mix(data.hash);
}

size_t sim_hash_report(char *out, size_t max)
{
    uint64_t hash = sim_hash();
    size_t size = 0;
    for (int i = 0; i <= data.num_sections; i++) {
        char line[MAX_SECTION_NAME + 32];
        int is_total = i == data.num_sections;
        int length = snprintf(line, sizeof(line), "%s %016llx\n", is_total ? "all" : data.sections[i].name,
            (unsigned long long) (is_total ? hash : data.sections[i].hash));
        if (size + length >= max) {
            break;
        }
        memcpy(out + size, line, length + 1);
        size += length;
    }
    return size;
}

void sim_hash_describe(void (*write_line)(const char *line))
{
    data.write_line = write_line;
    visit_everything();
    data.write_line = 0;
}
