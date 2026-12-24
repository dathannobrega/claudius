#ifndef ONLINE_CLIENT_BATTLE_ORDERS_H
#define ONLINE_CLIENT_BATTLE_ORDERS_H

#include "online/sim_types.h"

/**
 * @file
 * The orders of the player to the legions of a battle, from the click to the last soldier who gets there.
 *
 * An order goes to the server and comes back in a turn, so there are three moments that must not be taken for each other:
 * it was SENT, the simulation ACCEPTED it, the legion has DONE it. Whoever looks at an order here never sees one of them
 * before it happened. What is known to be refused is not even sent.
 */

typedef enum {
    ONLINE_ORDER_OK = 0,
    ONLINE_ORDER_NOBODY,         /**< No soldier is left */
    ONLINE_ORDER_BROKEN,         /**< It runs, and will obey again if it recovers */
    ONLINE_ORDER_BROKEN_FOR_GOOD,
    ONLINE_ORDER_LEAVING,        /**< It was told to leave the city, and that is for good */
    ONLINE_ORDER_CURSED,
    ONLINE_ORDER_NO_WAY,
    ONLINE_ORDER_NOT_ITS_FORMATION,
    ONLINE_ORDER_OVER,           /**< The battle has ended */
    ONLINE_ORDER_WATCHING,       /**< The governor of the city commands */
    ONLINE_ORDER_NOT_CONNECTED,
    ONLINE_ORDER_LOST,           /**< It was sent, and never came back */
    ONLINE_ORDER_GIVEN_UP,       /**< It was accepted, and the legion has stopped before it got there */
    ONLINE_ORDER_TOO_SOON,       /**< It has just left a fight, and is in another one */
    ONLINE_ORDER_PROBLEM_MAX
} online_order_problem;

typedef enum {
    ONLINE_ORDER_NONE = 0,
    ONLINE_ORDER_SENT,
    ONLINE_ORDER_ACCEPTED,
    ONLINE_ORDER_DONE            /**< Seen for a moment, and then there is none */
} online_order_state;

/** Where a legion was told to go. A legion has one at most: the last one */
typedef struct {
    int formation_id;
    online_order_state state;
    int x;
    int y;
    int is_return;               /**< To its fort or camp */
} online_battle_order;

/** Something happened to an order since it was sent */
typedef struct {
    int formation_id;
    online_order_state state;    /**< ONLINE_ORDER_NONE if it was refused or came to nothing */
    online_order_problem problem;
    int x;
    int y;
} online_order_news;

typedef struct {
    int formation_id;
    online_order_problem problem; /**< If it is not ONLINE_ORDER_OK the rest means nothing */
    int x;
    int y;
    int is_return;               /**< The place is its own fort */
} online_order_place;

/** Another battle, or the same one loaded again: what was on its way may have been lost, what the legions do is kept */
void online_battle_orders_start(int is_same_battle);

/** @return Why the legion does not listen to any order now, ONLINE_ORDER_OK if it does */
online_order_problem online_battle_orders_problem(int formation_id);

/**
 * Where each one of several legions goes if they are sent to a tile together. They keep their places relative to each other,
 * those that are far from the rest come closer, and each one gets a tile that it can reach. With a single legion it is that
 * tile or none
 */
void online_battle_orders_find_places(int x, int y, online_order_place *places, int count);

void online_battle_orders_move(const online_order_place *place);
/** As online_battle_orders_move(), and whoever fights stops fighting. See war_get_withdrawal() */
void online_battle_orders_leave_fight(const online_order_place *place);
void online_battle_orders_return(int formation_id);
void online_battle_orders_change_layout(int formation_id, int layout);
/** Also in peace, for the sieges in which the governor is away. See war_get_stance() */
void online_battle_orders_hold_place(int formation_id, int is_on);

/** @return 0 if the legion has nowhere to go */
int online_battle_orders_get(int formation_id, online_battle_order *order);

/** @return 1 if something happened that the player was not told yet. The oldest one first */
int online_battle_orders_next_news(online_order_news *news);

/** For the session: a command of anybody was applied to the city of the battle. @param result sim_result */
void online_battle_orders_handle_result(const sim_input *input, int result);
/** For the session: the server did not take something that was sent, and the player knows it */
void online_battle_orders_drop_sent(void);
/** In every frame */
void online_battle_orders_update(void);

#endif // ONLINE_CLIENT_BATTLE_ORDERS_H
