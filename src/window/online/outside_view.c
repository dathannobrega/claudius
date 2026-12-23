#include "outside_view.h"

#include "city/map.h"
#include "core/image.h"
#include "core/image_group.h"
#include "game/resource.h"
#include "graphics/image.h"
#include "map/building.h"
#include "map/grid.h"
#include "map/property.h"
#include "map/terrain.h"
#include "online/client/net.h"
#include "online/client/session.h"

#define MAX_PILES 14
#define LOADS_PER_PILE 4             /* as in a warehouse */
#define MAX_DISTANCE 7
#define MILLIS_OF_FIRE (6 * 60 * 1000)
#define MILLIS_PER_FRAME 90
#define RUBBLE_IMAGES 9

typedef struct {
    int grid_offset;
    int image_id;
    int is_fire;
} pile;

static struct {
    pile piles[MAX_PILES];
    int num_piles;
    int64_t burned_city;
    int64_t burned_at;
    int num_fires;
} data;

static void add_piles(int64_t city)
{
    int left[RESOURCE_MAX] = { 0 };
    for (int i = 0; i < cn_outside_count(); i++) {
        cn_outside outside;
        if (cn_outside_get(i, &outside) && outside.city == city && outside.resource >= RESOURCE_MIN &&
            outside.resource < RESOURCE_MAX) {
            left[outside.resource] = outside.loads;
        }
    }
    // some of each, before there is no more place
    for (int is_any = 1; is_any;) {
        is_any = 0;
        for (int r = RESOURCE_MIN; r < RESOURCE_MAX && data.num_piles < MAX_PILES; r++) {
            if (left[r] > 0) {
                int loads = left[r] < LOADS_PER_PILE ? left[r] : LOADS_PER_PILE;
                left[r] -= loads;
                data.piles[data.num_piles].is_fire = 0;
                data.piles[data.num_piles++].image_id = resource_get_data(r)->image.storage + loads - 1;
                is_any = 1;
            }
        }
    }
}

static int is_free(int grid_offset)
{
    return !map_building_at(grid_offset) && !map_terrain_is(grid_offset, TERRAIN_NOT_CLEAR) &&
        map_property_multi_tile_size(grid_offset) == 1;
}

/** The nearest free land first, the same one in each frame as long as nobody builds there */
static void find_places(void)
{
    const map_tile *entry = city_map_entry_point();
    int found = 0;
    for (int distance = 1; distance <= MAX_DISTANCE && found < data.num_piles; distance++) {
        for (int dy = -distance; dy <= distance; dy++) {
            int step = dy == -distance || dy == distance ? 1 : 2 * distance;
            for (int dx = -distance; dx <= distance && found < data.num_piles; dx += step) {
                if (map_grid_is_inside(entry->x + dx, entry->y + dy, 1)) {
                    int grid_offset = map_grid_offset(entry->x + dx, entry->y + dy);
                    if (is_free(grid_offset)) {
                        data.piles[found++].grid_offset = grid_offset;
                    }
                }
            }
        }
    }
    data.num_piles = found;
}

void window_online_outside_view_prepare(void)
{
    data.num_piles = 0;
    if (!online_session_is_open() || online_session_place() != ONLINE_PLACE_CITY) {
        return;
    }
    int64_t city = online_session_place_id();
    add_piles(city);
    if (data.burned_city == city && cn_server_time() < data.burned_at + MILLIS_OF_FIRE) {
        for (int i = 0; i < data.num_fires && data.num_piles < MAX_PILES; i++) {
            data.piles[data.num_piles].is_fire = 1;
            data.piles[data.num_piles++].image_id = image_group(GROUP_TERRAIN_RUBBLE_GENERAL) + RUBBLE_IMAGES * (i % 4);
        }
    }
    find_places();
}

int window_online_outside_view_image(int grid_offset, int image_id)
{
    for (int i = 0; i < data.num_piles; i++) {
        if (data.piles[i].grid_offset == grid_offset) {
            return data.piles[i].image_id;
        }
    }
    return image_id;
}

void window_online_outside_view_draw_fire(int x, int y, int grid_offset, float scale)
{
    for (int i = 0; i < data.num_piles; i++) {
        if (data.piles[i].grid_offset != grid_offset || !data.piles[i].is_fire) {
            continue;
        }
        const image *img = image_get(data.piles[i].image_id);
        if (img->animation && img->animation->num_sprites > 0) {
            int frame = (int) ((cn_server_time() / MILLIS_PER_FRAME + i * 3) % img->animation->num_sprites);
            image_draw(data.piles[i].image_id + img->animation->start_offset + 1 + frame,
                x + img->animation->sprite_offset_x, y + img->animation->sprite_offset_y, COLOR_MASK_NONE, scale);
        }
    }
}

void window_online_outside_view_burn(int64_t city, int loads)
{
    data.burned_city = city;
    data.burned_at = cn_server_time();
    data.num_fires = (loads + LOADS_PER_PILE - 1) / LOADS_PER_PILE;
}
