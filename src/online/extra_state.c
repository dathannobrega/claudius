#include "extra_state.h"

#include "building/building.h"
#include "building/figure.h"
#include "building/granary.h"
#include "building/maintenance.h"
#include "building/state.h"
#include "city/culture.h"
#include "city/data_private.h"
#include "city/emperor.h"
#include "city/labor.h"
#include "core/random.h"
#include "figure/figure.h"
#include "figure/formation.h"
#include "map/road_network.h"
#include "map/routing_terrain.h"
#include "map/soldier_strength.h"
#include "online/sim_fields.h"
#include "scenario/earthquake.h"
#include "scenario/invasion.h"

#include <stddef.h>
#include <stdlib.h>
#include <string.h>

#define EXTRA_STATE_VERSION 2
#define DIFFERENCE_SIZE 10
#define GRID_BYTES (GRID_SIZE * GRID_SIZE)

typedef struct {
    size_t size;
    const char *name;
    void (*save)(buffer *buf);
    void (*load)(buffer *buf);
} state_part;

static void save_city_data(buffer *buf);
static void load_city_data(buffer *buf);

static const state_part PARTS[] = {
    { RANDOM_FULL_STATE_SIZE, "random", random_save_full_state, random_load_full_state },
    { MAP_ROUTING_TERRAIN_STATE_SIZE, "routing_terrain", map_routing_terrain_save_state, map_routing_terrain_load_state },
    { GRID_BYTES, "road_network", map_road_network_save_state, map_road_network_load_state },
    { GRID_BYTES, "soldier_strength", map_soldier_strength_save_state, map_soldier_strength_load_state },
    { BUILDING_GRANARIES_STOCKS_SIZE, "granary_stocks", building_granaries_save_stocks, building_granaries_load_stocks },
    { BUILDING_MAINTENANCE_EXTRA_STATE_SIZE, "maintenance",
        building_maintenance_save_extra_state, building_maintenance_load_extra_state },
    { BUILDING_FIGURE_EXTRA_STATE_SIZE, "building_figure",
        building_figure_save_extra_state, building_figure_load_extra_state },
    { CITY_LABOR_EXTRA_STATE_SIZE, "labor", city_labor_save_extra_state, city_labor_load_extra_state },
    { CITY_EMPEROR_EXTRA_STATE_SIZE, "emperor", city_emperor_save_extra_state, city_emperor_load_extra_state },
    { SCENARIO_EARTHQUAKE_EXTRA_STATE_SIZE, "earthquake_extra",
        scenario_earthquake_save_extra_state, scenario_earthquake_load_extra_state },
    { SCENARIO_INVASION_EXTRA_STATE_SIZE, "invasion_extra",
        scenario_invasion_save_extra_state, scenario_invasion_load_extra_state },
    { CITY_CULTURE_EXTRA_STATE_SIZE, "culture", city_culture_save_extra_state, city_culture_load_extra_state },
    { sizeof(struct city_data_t), "city_data_extra", save_city_data, load_city_data },
};

#define NUM_PARTS (sizeof(PARTS) / sizeof(PARTS[0]))
#define MAX_PART_SIZE (sizeof(struct city_data_t) + MAP_ROUTING_TERRAIN_STATE_SIZE + GRID_BYTES)

/** A number, or an array of them, inside of a struct */
typedef struct {
    uint16_t offset;
    uint8_t size;
    uint8_t count;
} field_info;

#define SIZE_OF(field) sizeof(((ITEM *) 0)->field)
#define FIELD(field) { offsetof(ITEM, field), SIZE_OF(field), 1 },
#define ARRAY_FIELD(field) { offsetof(ITEM, field), SIZE_OF(field[0]), SIZE_OF(field) / SIZE_OF(field[0]) },

#define ITEM building
static const field_info BUILDING_FIELD_INFO[] = { BUILDING_FIELDS(FIELD, ARRAY_FIELD) };
#undef ITEM
#define ITEM figure
static const field_info FIGURE_FIELD_INFO[] = { FIGURE_FIELDS(FIELD, ARRAY_FIELD) };
#undef ITEM
#define ITEM formation
static const field_info FORMATION_FIELD_INFO[] = { FORMATION_FIELDS(FIELD, ARRAY_FIELD) };
#undef ITEM

/** The id is where the item is in its list, it never changes */
#define ID_OFFSET 0
typedef char assert_offset_of_ids[offsetof(building, id) == ID_OFFSET && offsetof(figure, id) == ID_OFFSET &&
    offsetof(formation, id) == ID_OFFSET ? 1 : -1];

typedef struct {
    const field_info *fields;
    unsigned int num_fields;
    unsigned int (*count)(void);
    void *(*get)(unsigned int id);
    void (*get_as_saved)(unsigned int id, void *out);
    size_t item_size;
} item_list;

static unsigned int count_buildings(void)
{
    return building_count();
}

static void *get_building(unsigned int id)
{
    return building_get(id);
}

static void get_building_as_saved(unsigned int id, void *out)
{
    building_state_get_as_saved(building_get(id), out);
}

static void *get_figure(unsigned int id)
{
    return figure_get(id);
}

static void get_figure_as_saved(unsigned int id, void *out)
{
    figure_get_as_saved(figure_get(id), out);
}

static unsigned int count_formations(void)
{
    return formation_count();
}

static void *get_formation(unsigned int id)
{
    return formation_get(id);
}

static const item_list LISTS[] = {
    { BUILDING_FIELD_INFO, sizeof(BUILDING_FIELD_INFO) / sizeof(field_info),
        count_buildings, get_building, get_building_as_saved, sizeof(building) },
    { FIGURE_FIELD_INFO, sizeof(FIGURE_FIELD_INFO) / sizeof(field_info),
        figure_count, get_figure, get_figure_as_saved, sizeof(figure) },
    // there are few, so every field that is not 0 is kept
    { FORMATION_FIELD_INFO, sizeof(FORMATION_FIELD_INFO) / sizeof(field_info),
        count_formations, get_formation, 0, sizeof(formation) },
};

#define NUM_LISTS (sizeof(LISTS) / sizeof(LISTS[0]))

/**
 * The struct has only numbers of fixed size, and the same layout in every 64-bit system. If this fails because of a new
 * field, change the number and EXTRA_STATE_VERSION.
 */
typedef char assert_city_data_size[sizeof(struct city_data_t) == 12060 ? 1 : -1];

static void save_city_data(buffer *buf)
{
    buffer_write_raw(buf, &city_data, sizeof(city_data));
}

static void load_city_data(buffer *buf)
{
    buffer_read_raw(buf, &city_data, sizeof(city_data));
}

void extra_state_reset(void)
{
    static uint8_t zeros[MAX_PART_SIZE];
    for (unsigned int i = 0; i < NUM_PARTS; i++) {
        buffer buf;
        buffer_init(&buf, zeros, PARTS[i].size);
        PARTS[i].load(&buf);
    }
    city_culture_reset();
}

static uint32_t read_number(const void *item, const field_info *field, unsigned int index)
{
    const uint8_t *bytes = (const uint8_t *) item + field->offset + index * field->size;
    uint32_t value = 0;
    memcpy(&value, bytes, field->size);
    return value;
}

static void write_number(void *item, const field_info *field, unsigned int index, uint32_t value)
{
    memcpy((uint8_t *) item + field->offset + index * field->size, &value, field->size);
}

/** @param buf 0 to only count */
static unsigned int save_differences(const item_list *list, buffer *buf)
{
    static union {
        building b;
        figure f;
        formation m;
    } saved;
    unsigned int total = 0;
    unsigned int count = list->count();
    memset(&saved, 0, sizeof(saved));
    for (unsigned int id = 0; id < count; id++) {
        const void *item = list->get(id);
        if (list->get_as_saved) {
            list->get_as_saved(id, &saved);
        }
        for (unsigned int i = 0; i < list->num_fields; i++) {
            const field_info *field = &list->fields[i];
            if (field->offset == ID_OFFSET) {
                continue;
            }
            for (unsigned int j = 0; j < field->count; j++) {
                uint32_t value = read_number(item, field, j);
                if (value == read_number(&saved, field, j)) {
                    continue;
                }
                if (buf) {
                    buffer_write_u32(buf, id);
                    buffer_write_u8(buf, i);
                    buffer_write_u8(buf, j);
                    buffer_write_u32(buf, value);
                }
                total++;
            }
        }
    }
    return total;
}

static int load_differences(const item_list *list, buffer *buf, size_t size)
{
    unsigned int total = buffer_read_u32(buf);
    if (total > (size - buf->index) / DIFFERENCE_SIZE) {
        return 0;
    }
    unsigned int count = list->count();
    for (unsigned int i = 0; i < total; i++) {
        unsigned int id = buffer_read_u32(buf);
        unsigned int field = buffer_read_u8(buf);
        unsigned int index = buffer_read_u8(buf);
        uint32_t value = buffer_read_u32(buf);
        if (id >= count || field >= list->num_fields || index >= list->fields[field].count ||
            list->fields[field].offset == ID_OFFSET) {
            return 0;
        }
        write_number(list->get(id), &list->fields[field], index, value);
    }
    return 1;
}

void extra_state_save_state(buffer *buf)
{
    size_t size = sizeof(uint32_t);
    for (unsigned int i = 0; i < NUM_PARTS; i++) {
        size += PARTS[i].size;
    }
    unsigned int num_differences[NUM_LISTS];
    for (unsigned int i = 0; i < NUM_LISTS; i++) {
        num_differences[i] = save_differences(&LISTS[i], 0);
        size += sizeof(uint32_t) + num_differences[i] * DIFFERENCE_SIZE;
    }
    buffer_init_dynamic(buf, size);
    buffer_write_u32(buf, EXTRA_STATE_VERSION);
    for (unsigned int i = 0; i < NUM_PARTS; i++) {
        PARTS[i].save(buf);
    }
    for (unsigned int i = 0; i < NUM_LISTS; i++) {
        buffer_write_u32(buf, num_differences[i]);
        save_differences(&LISTS[i], buf);
    }
}

int extra_state_load_state(buffer *buf)
{
    size_t size = buffer_load_dynamic(buf) + sizeof(uint32_t);
    size_t min_size = 2 * sizeof(uint32_t) + NUM_LISTS * sizeof(uint32_t);
    for (unsigned int i = 0; i < NUM_PARTS; i++) {
        min_size += PARTS[i].size;
    }
    if (size != buf->size || size < min_size || buffer_read_u32(buf) != EXTRA_STATE_VERSION) {
        return 0;
    }
    for (unsigned int i = 0; i < NUM_PARTS; i++) {
        PARTS[i].load(buf);
    }
    for (unsigned int i = 0; i < NUM_LISTS; i++) {
        if (size - buf->index < sizeof(uint32_t) || !load_differences(&LISTS[i], buf, size)) {
            return 0;
        }
    }
    return buf->index == size;
}

void extra_state_visit(void (*visit)(const char *name, const uint8_t *bytes, size_t size))
{
    static uint8_t bytes[MAP_ROUTING_TERRAIN_STATE_SIZE];
    for (unsigned int i = 0; i < NUM_PARTS; i++) {
        if (PARTS[i].save == save_city_data) {
            continue; // sim_hash.c leaves out what belongs to the interface
        }
        buffer buf;
        buffer_init(&buf, bytes, PARTS[i].size);
        PARTS[i].save(&buf);
        visit(PARTS[i].name, bytes, PARTS[i].size);
    }
}
