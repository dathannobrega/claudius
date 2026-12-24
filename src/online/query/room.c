#include "room.h"

#include "building/granary.h"
#include "building/warehouse.h"
#include "game/resource.h"
#include "online/sim.h"

#include <string.h>

int sim_get_room(int resource)
{
    if (!sim_has_city() || resource < RESOURCE_MIN || resource >= RESOURCE_MAX || !resource_is_storable(resource)) {
        return 0;
    }
    int room = 0;
    for (building *b = building_first_of_type(BUILDING_WAREHOUSE); b; b = b->next_of_type) {
        // to know it, the warehouse counts what it has
        short counted[RESOURCE_MAX];
        memcpy(counted, b->resources, sizeof(counted));
        room += building_warehouse_maximum_receptible_amount(b, resource);
        memcpy(b->resources, counted, sizeof(counted));
    }
    if (resource_is_food(resource)) {
        for (building *b = building_first_of_type(BUILDING_GRANARY); b; b = b->next_of_type) {
            room += building_granary_maximum_receptible_amount(b, resource);
        }
    }
    return room;
}
