#ifndef ONLINE_CLIENT_EMPIRE_H
#define ONLINE_CLIENT_EMPIRE_H

#include "online/client/net.h"

/**
 * @file
 * The empire as the screens need it: found by id, and with the names in the encoding of the fonts.
 * The network library stays the owner of everything. This is a copy, made again whenever something changes.
 */

#define ONLINE_MAX_LEGIONS 20

typedef struct {
    cn_slot net;
    uint8_t name[CN_NAME_SIZE];
    int city_index;                  /**< -1 if it is free, or if the city is not known */
    float map_x;                     /**< In the picture of the empire map, in thousandths of its size */
    float map_y;
} online_slot;

typedef struct {
    cn_city net;
    uint8_t name[CN_NAME_SIZE];
    uint8_t owner[CN_NAME_SIZE];
    int slot_index;                  /**< -1 if it is not known */
    int64_t battle;                  /**< The one that is being fought in the city, or 0 */
    cn_title title;                  /**< The best one of its governor, with place = 0 if there is none */
} online_city;

typedef struct {
    sim_legion sim;
    int image_id;                    /**< Its standard */
    int name_group;                  /**< For online_text_legion */
    int name_id;
} online_legion;

/** Soldiers that are in the city of an ally to help him. Those on their way are not there yet */
typedef struct {
    int mine;                        /**< Those of the player in the other city */
    int theirs;                      /**< Those of the other city in one of the player */
} online_help;

/** Something in the empire changed: everything is read again before it is used the next time */
void online_empire_invalidate(void);
/** Forgets the legions too: another server */
void online_empire_clear(void);

/** From north to south */
int online_empire_slot_count(void);
const online_slot *online_empire_slot(int index);
int online_empire_city_count(void);
const online_city *online_empire_city(int index);

/** @return 0 if it does not exist */
const online_city *online_empire_find_city(int64_t id);
const online_slot *online_empire_slot_of_city(int64_t city_id);
/** @return 1 and fills `battle` if it exists */
int online_empire_find_battle(int64_t id, cn_battle *battle);
int online_empire_find_march(int64_t id, cn_march *march);
/** @return 1 and fills `blockade` if somebody closes the port of this city */
int online_empire_find_blockade(int64_t port, cn_blockade *blockade);

/** @return 1 if these legions defend the city of an ally, or are on their way there */
int online_empire_is_help(const cn_march *march);
online_help online_empire_help_between(int64_t other_city);

/** Rome for 0, a question mark if it is not known */
const uint8_t *online_empire_city_name(int64_t id);

/** The first city of the player, or 0 */
const online_city *online_empire_first_own_city(void);
/** The first one that can send ships, or 0 */
const online_city *online_empire_first_own_port(void);
int online_empire_is_coastal(const online_city *city);

int online_empire_slot_produces(const online_slot *slot, int resource);

/** @return the best price of the orders of others in the market, or 0. side: that of the orders, 0 = buy, 1 = sell */
int online_empire_best_price(int resource, int side);

/** The legions of the city that the simulation has now: they are remembered to send them from the map of the empire */
void online_empire_remember_legions(int64_t city_id);
/** @return the last known legions of a city, 0 with `count` = -1 if the player was not there yet */
const online_legion *online_empire_legions(int64_t city_id, int *count);

#endif // ONLINE_CLIENT_EMPIRE_H
