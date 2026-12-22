#ifndef ONLINE_UPKEEP_H
#define ONLINE_UPKEEP_H

#include "building/building.h"
#include "building/type.h"
#include "core/buffer.h"
#include "figure/formation.h"

/**
 * @file
 * What a city needs for as long as it stands: weapons, or iron, for the equipment of its legions, and marble
 * for its great monuments. The goods leave the warehouses by themselves, a load at a time.
 *
 * Whoever does not have them loses nothing for good. A legion with bad equipment has less courage, and a neglected
 * monument gives less: nobody dies nor leaves, nothing falls down, and it is all as before soon after the goods
 * arrive. Nothing is used in the first years of a city, while its governor is away, during a siege, nor by legions
 * that are on the march.
 *
 * The rules `legion_upkeep`, `monument_upkeep` and `upkeep_grace_years` have the amounts, see online/sim_rules.h.
 */

/** Once per day: what is due is taken from the warehouses, and soldiers that fell take their equipment with them */
void upkeep_advance_day(void);

/** Once per month, before the morale of the legions changes */
void upkeep_advance_month(void);

/** The fort of a legion of the city is gone, and the legion with it */
void upkeep_legion_deleted(int formation_id);

void upkeep_reset(void);
void upkeep_save_state(buffer *buf);
int upkeep_load_state(buffer *buf);

/* What the engine asks. In a single player game the answer changes nothing */

/** @return The best morale that the legion can have, if it is `best_morale` with good equipment */
int upkeep_best_morale(const formation *m, int best_morale);

/** @return 1 if the monument has been without marble for so long that it gives less than it could */
int upkeep_is_neglected(building_type type);

/**
 * Entertainment that a house needs for its next level besides what that level asks for, while monuments that entertain
 * are neglected. Its level and its mood stay as they are: a worse mood brings thieves, and those are never the price.
 */
int upkeep_extra_entertainment(const building *house);

/** @return The percentage that a monument saves: half as much while it is neglected */
int upkeep_saving(building_type type, int percentage);

/* For the interface of the player. Nothing here changes the simulation */

/** More months than this are not counted */
#define UPKEEP_MAX_MONTHS 60

typedef enum {
    UPKEEP_GOOD = 0,
    UPKEEP_WORN = 1,
    UPKEEP_BAD = 2
} upkeep_condition;

typedef struct {
    int grace_months;       /**< Until then nothing is used, because the city is new */
    int months_per_load;    /**< The city uses a load every so many months, at least 1. 0 if it uses nothing now */
    int months_left;        /**< With what is stored, until the first one goes without. UPKEEP_MAX_MONTHS or fewer */
    int is_missing;         /**< Somebody needs a load now, and there is none */
    int is_stockpiled;      /**< There are goods, but the governor ordered to keep them */
} upkeep_supplies;

/** @return 0 if the city has no legions, or they need nothing in this city */
int upkeep_get_legion_supplies(upkeep_supplies *supplies);

/** @return 0 if the city has no monument of marble that is finished, or they need nothing in this city */
int upkeep_get_monument_supplies(upkeep_supplies *supplies);

upkeep_condition upkeep_get_legion_condition(int formation_id);

/** @return 1 if monuments of this type need marble in this city, once they are finished */
int upkeep_needs_marble(building_type type);

/** @return Months until the monument is neglected, if it needs marble now and there is none. Otherwise 0 */
int upkeep_months_until_neglected(building_type type);

#endif // ONLINE_UPKEEP_H
