#ifndef BUILDING_DATA_TRANSFER_H
#define BUILDING_DATA_TRANSFER_H

#include "building/building.h"

#include <stdint.h>

typedef enum {
    DATA_TYPE_NOT_SUPPORTED,
    DATA_TYPE_WAREHOUSE,
    DATA_TYPE_GRANARY,
    DATA_TYPE_DOCK,
    DATA_TYPE_MARKET,
    DATA_TYPE_TAVERN,
    DATA_TYPE_ROADBLOCK,
    DATA_TYPE_DEPOT,
    DATA_TYPE_RAW_RESOURCE_PRODUCER
} building_data_type;

void building_data_transfer_clear(int backup);
void building_data_transfer_backup(void);
void building_data_transfer_restore(void);
void building_data_transfer_restore_and_clear_backup(void);

int building_data_transfer_copy(building *b, int supress_warnings);

int building_data_transfer_paste(building *b, int supress_warnings);

int building_data_transfer_possible(building *b, int supress_warnings);

building_data_type building_data_transfer_data_type_from_building_type(building_type type);

#define BUILDING_DATA_TRANSFER_MAX_VALUES 12

/**
 * Packs the copied settings into a few numbers, so they can be part of a command
 * @param values Output. Has space for BUILDING_DATA_TRANSFER_MAX_VALUES
 * @param type Output, type of the data
 * @param mothball Output, whether the original building was mothballed
 * @return amount of values
 */
int building_data_transfer_pack(int32_t *values, building_data_type *type, int *mothball);

/**
 * Applies packed settings to a building. The values may come from another computer, so all of them are checked
 * @return sim_result
 */
int building_data_transfer_apply(building *b, int type, int mothball, const int32_t *values, int num_values);

#endif // BUILDING_DATA_TRANSFER_H
