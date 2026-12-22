#include "city_preview.h"

#include "core/log.h"
#include "figure/route.h"
#include "map/aqueduct.h"
#include "map/bridge.h"
#include "map/building.h"
#include "map/image.h"
#include "map/property.h"
#include "map/routing.h"
#include "map/routing_terrain.h"
#include "map/sprite.h"
#include "map/terrain.h"
#include "online/sim.h"

#include <stdint.h>
#include <stdlib.h>
#include <string.h>

static int (*const MODULES[])(map_memory_area *areas) = {
    map_terrain_memory,
    map_aqueduct_memory,
    map_property_memory,
    map_image_memory,
    map_sprite_memory,
    map_building_memory,
    map_routing_memory,
    map_routing_terrain_memory,
    map_bridge_memory,
    figure_route_memory
};

#define NUM_MODULES (sizeof(MODULES) / sizeof(MODULES[0]))

static struct {
    int is_active;
    map_memory_area areas[NUM_MODULES * MAP_MEMORY_MAX_AREAS];
    int num_areas;
    uint8_t *copy;
} data;

static int init(void)
{
    if (data.copy) {
        return 1;
    }
    size_t size = 0;
    data.num_areas = 0;
    for (unsigned int i = 0; i < NUM_MODULES; i++) {
        int count = MODULES[i](&data.areas[data.num_areas]);
        for (int j = 0; j < count; j++) {
            size += data.areas[data.num_areas++].size;
        }
    }
    data.copy = malloc(size);
    if (!data.copy) {
        log_error("Unable to allocate the copy of the map for the construction preview", 0, 0);
        return 0;
    }
    return 1;
}

static void restore(void)
{
    const uint8_t *copy = data.copy;
    for (int i = 0; i < data.num_areas; i++) {
        memcpy(data.areas[i].data, copy, data.areas[i].size);
        copy += data.areas[i].size;
    }
    map_routing_noncitizen_invalidate();
}

void city_preview_protect(void)
{
    if (data.is_active || !sim_is_online() || !init()) {
        return;
    }
    uint8_t *copy = data.copy;
    for (int i = 0; i < data.num_areas; i++) {
        memcpy(copy, data.areas[i].data, data.areas[i].size);
        copy += data.areas[i].size;
    }
    data.is_active = 1;
}

void city_preview_restart(void)
{
    if (data.is_active) {
        restore();
    } else {
        city_preview_protect();
    }
}

int city_preview_is_active(void)
{
    return data.is_active;
}

void city_preview_discard(void)
{
    if (data.is_active) {
        restore();
        data.is_active = 0;
    }
}
