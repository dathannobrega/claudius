#include "presentation.h"

#include "core/buffer.h"
#include "map/aqueduct.h"
#include "map/building.h"
#include "map/grid.h"
#include "map/property.h"
#include "map/sprite.h"
#include "map/terrain.h"

#define NUM_TILES (GRID_SIZE * GRID_SIZE)

typedef struct {
    uint8_t terrain[NUM_TILES * sizeof(uint32_t)];
    uint8_t buildings[NUM_TILES * sizeof(uint32_t)];
    uint8_t rubble[NUM_TILES * sizeof(uint32_t)];
    uint8_t bitfields[NUM_TILES * sizeof(uint16_t)];
    uint8_t edge[NUM_TILES];
    uint8_t damage[NUM_TILES];
    uint8_t aqueduct[NUM_TILES];
    uint8_t aqueduct_backup[NUM_TILES];
    uint8_t sprite[NUM_TILES];
    uint8_t sprite_backup[NUM_TILES];
} map_copy;

typedef struct {
    buffer terrain;
    buffer buildings;
    buffer rubble;
    buffer bitfields;
    buffer edge;
    buffer damage;
    buffer aqueduct;
    buffer aqueduct_backup;
    buffer sprite;
    buffer sprite_backup;
} map_buffers;

static map_copy before;

static map_buffers get_buffers(map_copy *copy)
{
    map_buffers buffers;
#define INIT_BUFFER(name) buffer_init(&buffers.name, copy->name, sizeof(copy->name))
    INIT_BUFFER(terrain);
    INIT_BUFFER(buildings);
    INIT_BUFFER(rubble);
    INIT_BUFFER(bitfields);
    INIT_BUFFER(edge);
    INIT_BUFFER(damage);
    INIT_BUFFER(aqueduct);
    INIT_BUFFER(aqueduct_backup);
    INIT_BUFFER(sprite);
    INIT_BUFFER(sprite_backup);
#undef INIT_BUFFER
    return buffers;
}

void presentation_begin_update(void)
{
    map_buffers buffers = get_buffers(&before);
    map_terrain_save_state(&buffers.terrain);
    map_building_save_state(&buffers.buildings, &buffers.damage, &buffers.rubble);
    map_property_save_state(&buffers.bitfields, &buffers.edge);
    map_aqueduct_save_state(&buffers.aqueduct, &buffers.aqueduct_backup);
    map_sprite_save_state(&buffers.sprite, &buffers.sprite_backup);
}

void presentation_end_update(void)
{
    map_buffers buffers = get_buffers(&before);
    map_terrain_load_grid(&buffers.terrain);
    map_building_load_state(&buffers.buildings, &buffers.damage, &buffers.rubble, SAVE_GAME_CURRENT_VERSION);
    map_property_restore_simulation_state(&buffers.bitfields, &buffers.edge);
    map_aqueduct_load_state(&buffers.aqueduct, &buffers.aqueduct_backup);
    map_sprite_load_state(&buffers.sprite, &buffers.sprite_backup);
}
