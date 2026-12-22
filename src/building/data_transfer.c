#include "data_transfer.h"

#include "building/industry.h"
#include "building/properties.h"
#include "building/roadblock.h"
#include "building/storage.h"
#include "city/warning.h"
#include "figure/figure.h"
#include "game/resource.h"
#include "online/sim.h"
#include "online/sim_types.h"

#include <string.h>

typedef struct {
    building_data_type data_type;
    unsigned char resource[RESOURCE_MAX];
    building_storage storage;
    order depot_order;
    char i8;
    short i16;
    int i32;
    signed char mothball;
} transfer_data;

static transfer_data data;
static transfer_data backup_data;

void building_data_transfer_clear(int backup)
{
    if (backup) {
        memset(&backup_data, 0, sizeof(backup_data));
    } else {
        memset(&data, 0, sizeof(data));
    }
}
void building_data_transfer_backup(void)
{
    backup_data = data;
    if (sim_is_online()) {
        // repairs must not depend on what this player has copied
        building_data_transfer_clear(0);
    }
}

void building_data_transfer_restore(void)
{
    data = backup_data;
}

void building_data_transfer_restore_and_clear_backup(void)
{
    data = backup_data;
    memset(&backup_data, 0, sizeof(backup_data));
}

int building_data_transfer_possible(building *b, int supress_warnings)
{
    building_data_type data_type = building_data_transfer_data_type_from_building_type(b->type);
    if (data.data_type == DATA_TYPE_NOT_SUPPORTED || data_type == DATA_TYPE_NOT_SUPPORTED) {
        if (!supress_warnings) {
            city_warning_show(WARNING_DATA_PASTE_FAILURE, NEW_WARNING_SLOT);
        }
        return 0;
    }
    if (data.data_type != data_type) {
        if (!supress_warnings) {
            city_warning_show(WARNING_DATA_PASTE_FAILURE, NEW_WARNING_SLOT);
        }

        return 0;
    }
    return 1;
}

int building_data_transfer_copy(building *b, int supress_warnings)
{
    building_type copy_type = b->type == BUILDING_BURNING_RUIN ? b->data.rubble.og_type : b->type;
    building_data_type data_type = building_data_transfer_data_type_from_building_type(copy_type);
    if (data_type == DATA_TYPE_NOT_SUPPORTED) {

        if (!supress_warnings) {
            city_warning_show(WARNING_DATA_COPY_NOT_SUPPORTED, NEW_WARNING_SLOT);
        }
        return 0;
    } else {
        memset(&data, 0, sizeof(data));
        data.data_type = data_type;
    }

    const building_storage *storage;
    data.mothball = b->state == BUILDING_STATE_MOTHBALLED ? 1 : 0;
    switch (data_type) {
        case DATA_TYPE_ROADBLOCK:
            data.i16 = b->data.roadblock.exceptions;
            break;
        case DATA_TYPE_MARKET:
            memcpy(data.resource, b->accepted_goods, sizeof(unsigned char) * RESOURCE_MAX);
            break;
        case DATA_TYPE_TAVERN:
            memcpy(data.resource, b->accepted_goods, sizeof(unsigned char) * RESOURCE_MAX);
            break;
        case DATA_TYPE_GRANARY:
            storage = building_storage_get(b->storage_id);
            data.storage = *storage;
            data.i16 = b->data.roadblock.exceptions;
            break;
        case DATA_TYPE_WAREHOUSE:
            storage = building_storage_get(b->storage_id);
            data.storage = *storage;
            break;
        case DATA_TYPE_DOCK:
            memcpy(data.resource, b->accepted_goods, sizeof(unsigned char) * RESOURCE_MAX);
            data.i8 = b->data.dock.has_accepted_route_ids;
            data.i32 = b->data.dock.accepted_route_ids;
            break;
        case DATA_TYPE_DEPOT:
            data.depot_order = b->data.depot.current_order;
            break;
        case DATA_TYPE_RAW_RESOURCE_PRODUCER:
            data.i8 = b->data.industry.is_stockpiling;
            break;
        default:
            return 0;

    }
    if (!supress_warnings) {
        city_warning_show(WARNING_DATA_COPY_SUCCESS, NEW_WARNING_SLOT);
    }
    return 1;
}

#define GOODS_VALUES ((RESOURCE_MAX + 3) / 4)

static void pack_bytes(int32_t *values, int index, unsigned int byte)
{
    values[index / 4] = (int32_t) ((uint32_t) values[index / 4] | (byte & 0xff) << 8 * (index % 4));
}

static unsigned int unpack_byte(const int32_t *values, int index)
{
    return (uint32_t) values[index / 4] >> 8 * (index % 4) & 0xff;
}

static int count_values(building_data_type type)
{
    switch (type) {
        case DATA_TYPE_ROADBLOCK:
        case DATA_TYPE_RAW_RESOURCE_PRODUCER:
            return 1;
        case DATA_TYPE_MARKET:
        case DATA_TYPE_TAVERN:
            return GOODS_VALUES;
        case DATA_TYPE_DOCK:
            return GOODS_VALUES + 2;
        case DATA_TYPE_GRANARY:
        case DATA_TYPE_WAREHOUSE:
            return GOODS_VALUES + 3;
        case DATA_TYPE_DEPOT:
            return 5;
        default:
            return 0;
    }
}

int building_data_transfer_pack(int32_t *values, building_data_type *type, int *mothball)
{
    memset(values, 0, BUILDING_DATA_TRANSFER_MAX_VALUES * sizeof(int32_t));
    *type = data.data_type;
    *mothball = data.mothball;
    switch (data.data_type) {
        case DATA_TYPE_ROADBLOCK:
            values[0] = data.i16;
            break;
        case DATA_TYPE_RAW_RESOURCE_PRODUCER:
            values[0] = data.i8;
            break;
        case DATA_TYPE_MARKET:
        case DATA_TYPE_TAVERN:
        case DATA_TYPE_DOCK:
            for (int r = 0; r < RESOURCE_MAX; r++) {
                pack_bytes(values, r, data.resource[r]);
            }
            if (data.data_type == DATA_TYPE_DOCK) {
                values[GOODS_VALUES] = data.i8;
                values[GOODS_VALUES + 1] = data.i32;
            }
            break;
        case DATA_TYPE_GRANARY:
        case DATA_TYPE_WAREHOUSE:
            for (int r = 0; r < RESOURCE_MAX; r++) {
                const resource_storage_entry *entry = &data.storage.resource_state[r];
                pack_bytes(values, r, (entry->state & 3) | (entry->quantity & 0x3f) << 2);
            }
            values[GOODS_VALUES] = data.storage.permissions;
            values[GOODS_VALUES + 1] = data.storage.empty_all;
            values[GOODS_VALUES + 2] = data.i16;
            break;
        case DATA_TYPE_DEPOT:
            values[0] = data.depot_order.resource_type;
            values[1] = data.depot_order.src_storage_id;
            values[2] = data.depot_order.dst_storage_id;
            values[3] = data.depot_order.condition.condition_type;
            values[4] = data.depot_order.condition.threshold;
            break;
        default:
            break;
    }
    return count_values(data.data_type);
}

static int apply_goods(building *b, const int32_t *values)
{
    for (int r = 0; r < RESOURCE_MAX; r++) {
        unsigned int accepted = unpack_byte(values, r);
        // Values above 1 are a demand that the markets calculate, not a setting
        b->accepted_goods[r] = sim_is_online() && accepted > 1 ? 1 : accepted;
    }
    return SIM_OK;
}

static int apply_dock(building *b, const int32_t *values)
{
    if (values[GOODS_VALUES] != 0 && values[GOODS_VALUES] != 1) {
        return SIM_ERR_BAD_ARGS;
    }
    b->data.dock.has_accepted_route_ids = values[GOODS_VALUES];
    b->data.dock.accepted_route_ids = values[GOODS_VALUES + 1];
    return apply_goods(b, values);
}

static int apply_storage(building *b, const int32_t *values)
{
    if (b->storage_id <= 0 || b->storage_id >= building_storage_get_array_size()) {
        return SIM_ERR_BAD_ARGS;
    }
    building_storage storage = *building_storage_get(b->storage_id);
    for (int r = 0; r < RESOURCE_MAX; r++) {
        unsigned int packed = unpack_byte(values, r);
        int quantity = packed >> 2;
        if (r >= RESOURCE_MIN && sim_is_online() &&
            (quantity < BUILDING_STORAGE_QUANTITY_4 || quantity > BUILDING_STORAGE_QUANTITY_MAX ||
            quantity % BUILDING_STORAGE_QUANTITY_4)) {
            return SIM_ERR_BAD_ARGS;
        }
        storage.resource_state[r].state = packed & 3;
        storage.resource_state[r].quantity = quantity;
    }
    if (sim_is_online() && (values[GOODS_VALUES] & ~0xfff || values[GOODS_VALUES + 1] & ~1)) {
        return SIM_ERR_BAD_ARGS;
    }
    storage.permissions = values[GOODS_VALUES];
    storage.empty_all = values[GOODS_VALUES + 1];
    building_storage_set_data(b->storage_id, storage);
    b->data.roadblock.exceptions = values[GOODS_VALUES + 2];
    return SIM_OK;
}

static int storage_or_none(int building_id)
{
    if (building_id <= 0 || building_id >= building_count()) {
        return 0;
    }
    if (!sim_is_online()) {
        return building_id; // it may be waiting for repairs
    }
    const building *b = building_get(building_id);
    return b->type == BUILDING_GRANARY || b->type == BUILDING_WAREHOUSE ? building_id : 0;
}

static int depot_has_carts(const building *b)
{
    for (int i = 0; i < 3; i++) {
        int figure_id = b->data.distribution.cartpusher_ids[i];
        if (figure_id && figure_get(figure_id)->state != FIGURE_STATE_DEAD) {
            return 1;
        }
    }
    return 0;
}

static int apply_depot(building *b, const int32_t *values)
{
    if (values[0] < 0 || values[0] >= RESOURCE_MAX || (values[0] && !resource_is_storable(values[0])) ||
        values[3] < ORDER_CONDITION_NEVER || values[3] > ORDER_CONDITION_DESTINATION_HAS_LESS_THAN ||
        values[4] < 0 || values[4] > 40) {
        return SIM_ERR_BAD_ARGS;
    }
    // The order window does not allow it, but in the original game the settings can be pasted while carts are out
    if (sim_is_online() && values[0] != (int) b->data.depot.current_order.resource_type && depot_has_carts(b)) {
        return SIM_ERR_REJECTED;
    }
    order new_order = b->data.depot.current_order;
    new_order.resource_type = values[0];
    new_order.src_storage_id = storage_or_none(values[1]);
    new_order.dst_storage_id = storage_or_none(values[2]);
    new_order.condition.condition_type = values[3];
    new_order.condition.threshold = values[4];
    b->data.depot.current_order = new_order;
    return SIM_OK;
}

int building_data_transfer_apply(building *b, int type, int mothball, const int32_t *values, int num_values)
{
    building_data_type data_type = building_data_transfer_data_type_from_building_type(b->type);
    if (data_type == DATA_TYPE_NOT_SUPPORTED || type != (int) data_type || num_values != count_values(data_type) ||
        (mothball != 0 && mothball != 1)) {
        return SIM_ERR_BAD_ARGS;
    }
    int result = SIM_OK;
    switch (data_type) {
        case DATA_TYPE_ROADBLOCK:
            b->data.roadblock.exceptions = values[0];
            break;
        case DATA_TYPE_MARKET:
        case DATA_TYPE_TAVERN:
            result = apply_goods(b, values);
            break;
        case DATA_TYPE_GRANARY:
        case DATA_TYPE_WAREHOUSE:
            result = apply_storage(b, values);
            break;
        case DATA_TYPE_DOCK:
            result = apply_dock(b, values);
            break;
        case DATA_TYPE_DEPOT:
            result = apply_depot(b, values);
            break;
        default:
            if (values[0] != 0 && values[0] != 1) {
                return SIM_ERR_BAD_ARGS;
            }
            b->data.industry.is_stockpiling = values[0];
            break;
    }
    if (result == SIM_OK && (!sim_is_online() || !mothball || model_get_building(b->type)->laborers > 0)) {
        building_mothball_set(b, mothball);
    }
    return result;
}

int building_data_transfer_paste(building *b, int supress_warnings)
{
    if (!building_data_transfer_possible(b, supress_warnings)) {
        return 0;
    }
    int32_t values[BUILDING_DATA_TRANSFER_MAX_VALUES];
    building_data_type type;
    int mothball;
    int num_values = building_data_transfer_pack(values, &type, &mothball);
    if (building_data_transfer_apply(b, type, mothball, values, num_values) != SIM_OK) {
        return 0;
    }
    if (!supress_warnings) {
        city_warning_show(WARNING_DATA_PASTE_SUCCESS, NEW_WARNING_SLOT);
    }
    return 1;
}

building_data_type building_data_transfer_data_type_from_building_type(building_type type)
{
    if (building_type_is_roadblock(type) == ROADBLOCK_STANDARD) {
        return DATA_TYPE_ROADBLOCK;
    }

    if (building_is_primary_product_producer(type)) {
        return DATA_TYPE_RAW_RESOURCE_PRODUCER;
    }

    switch (type) {
        case BUILDING_DOCK:
            return DATA_TYPE_DOCK;
        case BUILDING_GRANARY:
            return DATA_TYPE_GRANARY;
        case BUILDING_WAREHOUSE:
        case BUILDING_WAREHOUSE_SPACE:
            return DATA_TYPE_WAREHOUSE;
        case BUILDING_MARKET:
            return DATA_TYPE_MARKET;
        case BUILDING_TAVERN:
            return DATA_TYPE_TAVERN;
        case BUILDING_DEPOT:
            return DATA_TYPE_DEPOT;
        default:
            return DATA_TYPE_NOT_SUPPORTED;
    }
}
