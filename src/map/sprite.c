#include "sprite.h"

#include "map/grid.h"
#include "online/sim.h"

static grid_u8 sprite;
static grid_u8 sprite_backup;

/**
 * In an online city the animations have a grid of their own: they only exist where the city is drawn, and the other grid
 * decides where the ships can sail.
 */
static grid_u8 online_animation;

static uint8_t *animations(void)
{
    return sim_is_online() ? online_animation.items : sprite.items;
}

int map_sprite_animation_at(int grid_offset)
{
    return animations()[grid_offset];
}

void map_sprite_animation_set(int grid_offset, int value)
{
    animations()[grid_offset] = value;
}

int map_sprite_bridge_at(int grid_offset)
{
    return sprite.items[grid_offset];
}

void map_sprite_bridge_set(int grid_offset, int value)
{
    sprite.items[grid_offset] = value;
}

void map_sprite_clear_tile(int grid_offset)
{
    sprite.items[grid_offset] = 0;
    online_animation.items[grid_offset] = 0;
}

void map_sprite_clear(void)
{
    map_grid_clear_u8(sprite.items);
    map_grid_clear_u8(online_animation.items);
}

void map_sprite_backup(void)
{
    map_grid_copy_u8(sprite.items, sprite_backup.items);
}

void map_sprite_restore(void)
{
    map_grid_copy_u8(sprite_backup.items, sprite.items);
}

void map_sprite_save_state(buffer *buf, buffer *backup)
{
    map_grid_save_state_u8(sprite.items, buf);
    // there is no undo online, and the backup belongs to the preview of this player
    map_grid_save_state_u8(sim_is_online() ? sprite.items : sprite_backup.items, backup);
}

void map_sprite_load_state(buffer *buf, buffer *backup)
{
    map_grid_load_state_u8(sprite.items, buf);
    map_grid_load_state_u8(sprite_backup.items, backup);
    map_grid_clear_u8(online_animation.items);
}

int map_sprite_memory(map_memory_area *areas)
{
    int count = 0;
    areas[count++] = (map_memory_area) { &sprite, sizeof(sprite) };
    return count;
}
