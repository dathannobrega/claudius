#ifndef ONLINE_CLIENT_NET_H
#define ONLINE_CLIENT_NET_H

#include "online/sim_types.h"

/**
 * @file
 * The network of the desktop client. Implemented in Rust, in online/crates/net, and linked as a static library.
 *
 * Contract:
 *  - No function blocks: the network runs in its own thread. Call all of them from the main thread.
 *  - Strings are UTF-8, NUL terminated, and fit in the given arrays.
 *  - The library keeps the state of the empire. Read it with the cn_*_get functions, by index, any time. The contents only
 *    change inside cn_poll(), so indexes stay valid between two calls.
 *  - Requests return a number > 0; the answer arrives as a CN_EVENT_REPLY with the same number.
 *  - Times are milliseconds since the Unix epoch in the server's clock, see cn_server_time().
 *  - When the connection is lost the state goes back to CN_STATE_CONNECTING and the library tries again for some
 *    minutes. The empire can still be read, no tick is allowed, and the requests without an answer get
 *    CN_REPLY_INTERNAL. Once online again it enters the same city or battle by itself: a new CN_EVENT_SNAPSHOT arrives,
 *    without a reply.
 *  - With CN_STATE_FAILED and CN_STATE_OFFLINE the player is in no city. There is no CN_EVENT_STREAM_CLOSED for that.
 */

#define CN_NAME_SIZE 132
#define CN_TEXT_SIZE 1204
#define CN_FIRST_STEPS 7         /**< Requests of Rome that guide a new city */
#define CN_MIN_ARMY_SOLDIERS 10 /**< An army that leaves with fewer turns back at once, see CN_EVENT_ARMY_TOO_SMALL */

typedef enum {
    CN_STATE_OFFLINE = 0,
    CN_STATE_CONNECTING,
    CN_STATE_CONFIRM_SERVER,   /**< First visit: show cn_server_fingerprint() and call cn_confirm_server() */
    CN_STATE_LOGGING_IN,       /**< What was said lately in the empire comes now: forget the chat of before */
    CN_STATE_ONLINE,           /**< The state of the empire is complete */
    CN_STATE_FAILED            /**< See cn_error(). Call cn_connect() to try again */
} cn_state;

typedef enum {
    CN_ERROR_NONE = 0,
    CN_ERROR_BAD_ADDRESS,
    CN_ERROR_UNREACHABLE,
    CN_ERROR_SERVER_CHANGED,   /**< The server's identity is not the one we know: possible attack */
    CN_ERROR_UPDATE_NEEDED,    /**< Another simulation, or a protocol that is too old for the other side */
    CN_ERROR_NAME_INVALID,
    CN_ERROR_NAME_TAKEN,
    CN_ERROR_SERVER_FULL,
    CN_ERROR_REPLACED,
    CN_ERROR_KICKED,
    CN_ERROR_LOST
} cn_error_code;

typedef enum {
    CN_EVENT_NONE = 0,
    CN_EVENT_STATE_CHANGED,    /**< value: cn_state, text: details of the error in English, for CN_STATE_FAILED */
    CN_EVENT_WORLD_CHANGED,    /**< something in the empire changed */
    CN_EVENT_REPLY,            /**< request, value: cn_reply_code, id: of what was created */
    CN_EVENT_SNAPSHOT,         /**< the city or battle to load. id, value: 1 if battle, data, size. Then call cn_snapshot_loaded() */
    CN_EVENT_COMMAND_REFUSED,  /**< value: cn_reply_code, request: count of commands sent in this connection, or 0 */
    CN_EVENT_STREAM_CLOSED,    /**< value: cn_close_reason, id: battle to enter for CN_CLOSE_BESIEGED */
    CN_EVENT_CHAT,             /**< name, text, time, value: 1 if it was said before we came, see CN_STATE_LOGGING_IN */
    CN_EVENT_ARMY_APPROACHING, /**< id: march, city, time: arrival, value: soldiers */
    CN_EVENT_SIEGE_STARTED,    /**< id: battle, city */
    CN_EVENT_BATTLE_OVER,      /**< id: battle, city. Details with cn_battle_get() */
    CN_EVENT_TRADE_DONE,       /**< city, value: quantity, id: unit price, resource, side */
    CN_EVENT_WAREHOUSES_FULL,  /**< city, resource, value: waiting */
    CN_EVENT_SERVER_RESTART,   /**< time */
    CN_EVENT_TRADE_FAILED,     /**< an order or a trade with Rome that was accepted, but the city did not have the denarii or the goods.
                                    city, value: cn_reply_code, id: quantity, resource, side */
    CN_EVENT_ARMY_TOO_SMALL,   /**< the own army left with too few soldiers and turned back at once.
                                    id: march, city: where it was sent to, value: soldiers, maybe 0, extra: those it needs */
    CN_EVENT_FLEET_APPROACHING, /**< somebody comes to close a port. id: march, city, time: arrival, value: soldiers */
    CN_EVENT_FLEET_UNPAID,     /**< the city did not have the denarii, and the own fleet turned back.
                                    id: march, city: where it was sent to, value: denarii */
    CN_EVENT_BLOCKADE_STARTED, /**< id: blockade, city: the closed port, time: its end, value: soldiers */
    CN_EVENT_BLOCKADE_OVER,    /**< id: blockade, city: the port, value: cn_blockade_end, extra: loads that the fleet took */
    CN_EVENT_CARGO_HELD,       /**< a blockade stopped goods of the player. city: the closed port, resource,
                                    value: loads that wait, extra: loads that the fleet took, time: the end at the latest */
    CN_EVENT_SEA_BATTLE,       /**< an escort and a blockade met. city: the port, value: 1 if the side of the player won,
                                    extra: its fallen soldiers, id: those of the other side */
    CN_EVENT_AWAY,             /**< city. Before the CN_EVENT_SNAPSHOT of a city whose governor was away: see cn_away_get() */
    CN_EVENT_GOALS,            /**< side: cn_goal_event */
    CN_EVENT_SOCIETY,          /**< pacts, alliances and messages. value: cn_society_notice */
    CN_EVENT_HELP,             /**< legions in the city of an ally. side: cn_help_event */
    CN_EVENT_WORKS,            /**< the great work. side: cn_work_event */
    CN_EVENT_CARGO_LOST,       /**< goods that waited outside of the own city. city, resource, value: loads that were lost,
                                    extra: those that are still there */
    CN_EVENT_CARGO_SACKED,     /**< somebody lost a siege, and all that waited outside. id: battle, city: the one that lost it,
                                    value: loads, extra: those that the winner took. The others burned */
    CN_EVENT_NEWS,             /**< a price will change. id, resource, value: percent of the usual price, time: from then on */
    CN_EVENT_PANEL_IGNORED,    /**< the server sent a panel that this game cannot show. text: why, in English, for the log */
    CN_EVENT_PRIZE             /**< the own city resisted those who came for revenge. id: battle, city, value: denarii */
} cn_event_type;

typedef enum {
    CN_REPLY_OK = 0,
    CN_REPLY_NOT_FOUND,
    CN_REPLY_NOT_YOURS,
    CN_REPLY_TAKEN,
    CN_REPLY_INVALID,
    CN_REPLY_NO_MONEY,
    CN_REPLY_NO_GOODS,
    CN_REPLY_QUOTA_EXCEEDED,
    CN_REPLY_LIMIT_REACHED,
    CN_REPLY_RATE_LIMITED,
    CN_REPLY_SHIELDED,
    CN_REPLY_BESIEGED,
    CN_REPLY_NO_LEGIONS,
    CN_REPLY_COOLDOWN,
    CN_REPLY_NOT_IN_CITY,
    CN_REPLY_REFUSED,
    CN_REPLY_INTERNAL,
    CN_REPLY_NO_COAST,
    CN_REPLY_TRUCE,
    CN_REPLY_AT_PEACE,
    CN_REPLY_NEIGHBOUR,
    CN_REPLY_NOT_ALLIED,
    CN_REPLY_CAMP_FULL,      /**< Allies have as many legions in the city, or on their way to it, as there is room for */
    CN_REPLY_EMPIRE_QUOTA_EXCEEDED, /**< the other cities were faster. CN_REPLY_QUOTA_EXCEEDED: this one has used up its part */
    CN_REPLY_REALM_TOO_OLD   /**< The server is of an older version and does not know this. It was not sent */
} cn_reply_code;

typedef enum {
    CN_CLOSE_LEFT = 0,
    CN_CLOSE_BESIEGED,
    CN_CLOSE_BATTLE_OVER,
    CN_CLOSE_SERVER_ERROR,
    CN_CLOSE_IDLE            /**< the player did nothing for a long time */
} cn_close_reason;

typedef struct {
    int32_t type;            /**< cn_event_type */
    int32_t request;
    int32_t value;
    int32_t resource;
    int32_t side;            /**< 0 = buy, 1 = sell */
    int32_t extra;
    int64_t id;
    int64_t city;
    int64_t time;
    const uint8_t *data;     /**< valid until the next cn_poll() */
    uint64_t size;
    char name[CN_NAME_SIZE];
    char text[CN_TEXT_SIZE];
} cn_event;

typedef struct {
    int32_t id;
    int32_t x, y;            /**< thousandths of the empire map */
    int32_t coastal;
    int64_t city;            /**< 0 if free */
    int64_t produces;        /**< bit set of resources */
    char name[CN_NAME_SIZE];
} cn_slot;

typedef struct {
    int64_t id;
    int32_t slot;
    int32_t mine;
    int32_t online;
    int32_t population;
    int64_t shield_until;    /**< 0 if none */
    int32_t siege_window_start, siege_window_minutes;
    int64_t escrow;          /**< only for own cities */
    int64_t truce_until;     /**< nobody can close its port until then, 0 if somebody can */
    int32_t blockade_soldiers; /**< that a fleet needs to close its port */
    int32_t neighbour;       /**< 0 for the city of a player. The others are governed by the server, and this is how strong they are */
    int32_t allied_legions, allied_soldiers; /**< of other governors, that camp in the city to defend it */
    int32_t outside;         /**< loads that did not fit in it and wait outside: whoever wins a siege finds them there */
    char name[CN_NAME_SIZE];
    char owner[CN_NAME_SIZE];
} cn_city;

typedef struct {
    int64_t id;
    int64_t city;
    int32_t mine;
    int32_t side;
    int32_t resource;
    int32_t remaining;
    int32_t unit_price;
} cn_order;

typedef struct {
    int64_t id;
    int64_t from, to;        /**< 0 = Rome */
    int32_t resource;
    int32_t quantity;
    int32_t by_sea;
    int64_t departed, arrives;
    int64_t held_until;      /**< 0 if no blockade holds it. Otherwise the end at the latest: it waits in front of the port of
                                  `to` if it arrives at that moment, and in the port of `from` if it arrives later */
} cn_shipment;

typedef enum {
    CN_MARCH_MOBILIZING = 0,
    CN_MARCH_MARCHING,
    CN_MARCH_WAITING,
    CN_MARCH_FIGHTING,
    CN_MARCH_RETURNING,
    CN_MARCH_STATIONED,      /**< a fleet in the port where it was sent to */
    CN_MARCH_CAMPED          /**< in the city of an ally, until somebody sends it home */
} cn_march_state;

typedef enum {
    CN_MISSION_SIEGE = 0,
    CN_MISSION_BLOCKADE,     /**< a fleet that closes the port of somebody else */
    CN_MISSION_ESCORT,       /**< a fleet that keeps a port open, the own one or that of a friend */
    CN_MISSION_REINFORCE     /**< legions that defend the city of an ally */
} cn_mission;

typedef struct {
    int64_t id;
    int64_t from, to;
    int32_t mine;
    int32_t state;           /**< cn_march_state */
    int32_t soldiers;
    int64_t battle;
    int64_t departed, arrives;
    int32_t demand;          /**< resource that the attacker wants a part of if he wins, or 0 */
    int32_t mission;         /**< cn_mission */
    int64_t until;           /**< when a fleet leaves the port, 0 if it is not there */
} cn_march;

/** A closed port. Until the end its city trades by sea only with Rome */
typedef struct {
    int64_t id;
    int64_t port, from;      /**< cities */
    int32_t soldiers;
    int64_t started, ends;
} cn_blockade;

typedef enum {
    CN_BLOCKADE_TIME_OVER = 0,
    CN_BLOCKADE_RECALLED,
    CN_BLOCKADE_BROKEN,      /**< by an escort */
    CN_BLOCKADE_DEFEATED,    /**< whoever closed the port lost a siege against its owner */
    CN_BLOCKADE_SHIELDED     /**< the city got a shield */
} cn_blockade_end;

/** A part of what the land of a city that lost a war produces goes to the winner, for some time */
typedef struct {
    int64_t id;
    int64_t from, to;
    int32_t resource;
    int32_t percent;
    int32_t months;          /**< left, in the life of the city that pays: they do not pass while it sleeps */
    int64_t until;           /**< it ends then in any case */
} cn_tribute;

typedef enum {
    CN_MISSED_BOUGHT = 0,       /**< loads and denarii */
    CN_MISSED_SOLD,
    CN_MISSED_NO_MONEY,         /**< loads that were not bought, there were no denarii */
    CN_MISSED_NO_GOODS,         /**< loads that were not sold, they were not there */
    CN_MISSED_WAREHOUSES_FULL,  /**< loads that waited at the gates the last time */
    CN_MISSED_TRIBUTE_PAID,     /**< loads */
    CN_MISSED_TRIBUTE_RECEIVED,
    CN_MISSED_ATTACK_WON,       /**< battle, city: the other side, quantity: own soldiers that fell, denarii: of the loot */
    CN_MISSED_ATTACK_LOST,
    CN_MISSED_DEFENCE_WON,
    CN_MISSED_DEFENCE_LOST,
    CN_MISSED_ARMY_TOO_SMALL,   /**< city: where it was sent to, quantity: soldiers */
    CN_MISSED_FLEET_UNPAID,     /**< city: where it was sent to, denarii: that the own city did not have */
    CN_MISSED_PORT_CLOSED,      /**< a blockade of the own city is over. quantity: loads that the fleet took */
    CN_MISSED_CLOSED_PORT,      /**< that of an own fleet is over. city: the port, quantity: loads that it took */
    CN_MISSED_CARGO_TAKEN,      /**< own loads that a blockade took. city: the port */
    CN_MISSED_SEA_BATTLE_WON,   /**< city: the port, quantity: soldiers that fell on the own side */
    CN_MISSED_SEA_BATTLE_LOST,
    CN_MISSED_REQUEST_FULFILLED, /**< what Rome asked the own city for. quantity: glory, denarii: that Rome paid */
    CN_MISSED_TITLE,            /**< no city. battle: number of the season, resource: cn_ranking, quantity: place */
    CN_MISSED_GOODS_RECEIVED,   /**< loads that somebody sent for nothing. city: the one that sent them */
    CN_MISSED_PEACE_ENDING,     /**< the peace with the governor of this city is over, or will be soon */
    CN_MISSED_HELP_WON,         /**< own legions defended the city of an ally. battle, city, quantity: those that fell */
    CN_MISSED_HELP_LOST,
    CN_MISSED_STAGE_BUILT,      /**< no city. battle: season, resource: cn_work_kind, times: stages of the great work that the
                                     player helped to build, quantity: how much less time his goods take now, in percent */
    CN_MISSED_CARGO_SACKED,     /**< whoever won a siege of the own city found these loads outside of it, or hidden in the market.
                                     battle, city: the own one, quantity: loads */
    CN_MISSED_SACKED_CARGO      /**< the own soldiers carried these loads home. battle, city: the other one, quantity: loads */
} cn_missed_kind;

/** What the player was not told while he was away, added up. What does not matter for the kind is 0 */
typedef struct {
    int32_t kind;            /**< cn_missed_kind */
    int32_t resource;
    int64_t city;
    int64_t battle;
    int32_t times;
    int64_t quantity;
    int64_t denarii;
} cn_missed;

/** How a city was when its governor left */
typedef struct {
    int64_t city;
    int64_t since;           /**< 0 if the city did not notice that he had left: then the rest means nothing */
    uint32_t tick;
    int32_t population;
    int32_t treasury;
} cn_away;

typedef struct {
    int64_t id;
    int64_t city;
    int64_t march;           /**< the army that attacks */
    int32_t my_faction;      /**< SIM_FACTION_*, SIM_FACTION_NONE if not involved. SIM_FACTION_ALLY can only watch */
    int32_t is_over;
    int64_t started, ends;
    int32_t attacker_won;
    int32_t reason;          /**< SIM_BATTLE_END_* */
    int32_t attacker_losses, defender_losses, ally_losses, buildings_destroyed;
    int32_t loot[64];        /**< by resource, index 0 = denarii */
} cn_battle;

/** Legions of an ally that fight for the city */
typedef struct {
    int64_t city;            /**< where they come from */
    int32_t mine;
    int32_t first_legion, legions; /**< of those of SIM_FACTION_ALLY in the battle, from 0 on */
    int32_t soldiers;        /**< when they came into the battle */
    int32_t losses;
} cn_helper;

typedef struct {
    int32_t resource;
    int32_t buys_at, sells_at;
    int32_t buys_left, sells_left; /**< for the whole empire */
    int32_t lowest_price, highest_price; /**< that an order of a city may have */
    int32_t hidden_above;    /**< whoever wins a siege takes everything that the city offers for more than this */
    int64_t renews;
} cn_rome_quota;

/** Of one city. A trade has to fit in this, and also in what is left for the whole empire */
typedef struct {
    int32_t buys, sells;     /**< from one renewal to the next */
    int32_t buys_left, sells_left;
} cn_rome_part;

/** Of one load, in denarii */
typedef struct {
    int32_t resource;
    int32_t sells_at, buys_at; /**< the best price of the cities that the server governs, 0 if they do not trade it. Of a large
                                  order only the first loads cost this */
    int32_t last_price;      /**< of the last deal between any two cities, 0 if there was none */
    int64_t last_at;
    int32_t points;          /**< of the graph: see cn_price_point_get() */
} cn_price;

/** From this moment to the next point, the last one is the present price */
typedef struct {
    int64_t at;
    int32_t sells_at, buys_at;
} cn_price_point;

/** Always true, and everybody knows it before the price changes */
typedef struct {
    int64_t id;
    int32_t resource;
    int32_t percent;         /**< of the usual price */
    int64_t starts, ends;
} cn_news;

/** Loads of the player that did not fit in his city. What he sells, gives away or builds with leaves from here first */
typedef struct {
    int64_t city;
    int32_t resource;
    int32_t loads;
    int32_t loses;           /**< that are lost the next time */
    int64_t loses_at;        /**< 0 while no time passes for them: without the governor in his city */
} cn_outside;

/** What a rule found when the last month of its city ended */
typedef enum {
    CN_RULE_NEW = 0,         /**< it begins with the next month */
    CN_RULE_TRADING,         /**< somebody agrees with its price */
    CN_RULE_WAITING,         /**< nobody does now, or not for all */
    CN_RULE_SATISFIED,       /**< nothing is above what it keeps, or the city has or will have what it wants */
    CN_RULE_NO_MONEY,        /**< the treasury would have less than cn_rule_limits.treasury */
    CN_RULE_NO_BUDGET,       /**< see cn_rule_limits.budget */
    CN_RULE_NO_ROOM          /**< loads of this good wait outside of the walls */
} cn_rule_state;

/** With which a city of the player buys or sells by itself, month after month. A good has one at the most */
typedef struct {
    int64_t city;
    int32_t resource;
    int32_t side;
    int32_t unit_price;      /**< it never sells for less, nor buys for more */
    int32_t amount;          /**< loads that it does not sell, or up to which it buys */
    int32_t state;           /**< cn_rule_state */
    int32_t loads;           /**< that it traded in the last hour */
    int64_t denarii;
} cn_trade_rule;

/** Of all the rules of a city */
typedef struct {
    int64_t city;
    int32_t budget;          /**< denarii in an hour */
    int32_t is_paused;
    int64_t spent;           /**< in the last hour */
    int32_t treasury;        /**< that they leave in the city */
} cn_rule_limits;

/** What defends the cities that the server governs, and what whoever takes one for the first time wins */
typedef struct {
    int32_t legions, soldiers; /**< soldiers of all the legions together */
    int32_t towers;
    int32_t has_walls;
    int32_t loot;            /**< denarii, with what the goods are worth */
} cn_garrison;

/** Of a city that the server governs and that the player has beaten not long ago */
typedef struct {
    int32_t loot;            /**< denarii that he would win now, with what the goods are worth. It grows all the time */
    int32_t whole;           /**< cn_garrison.loot */
    int64_t whole_at;        /**< when there will be all of it again */
} cn_loot_left;

typedef struct {
    int32_t rtt_ms;
    int32_t is_quic;         /**< 0 = fallback over TCP */
    int32_t buffered_ticks;  /**< permitted by the server and not yet simulated */
    int32_t desyncs;         /**< since cn_connect() */
} cn_stats;

/** @param data_dir Where the player's key and the known servers are kept. @return 1 on success */
int cn_init(const char *data_dir, const char *sim_build_id);
void cn_shutdown(void);

/** @param address `host`, `host:port` or `claudius://host:port#spki=...`. @param name Used if the account is new */
void cn_connect(const char *address, const char *name);
void cn_disconnect(void);
void cn_confirm_server(int accept);
const char *cn_server_fingerprint(void);
const char *cn_server_name(void);
int cn_get_state(void);
int cn_error(void);
void cn_get_stats(cn_stats *stats);
int64_t cn_server_time(void);

/** Call every frame until it returns 0. */
int cn_poll(cn_event *event);

/* ---- the city or battle being played ---- */
/** Entering leaves the place before, also when the answer is an error. There is no CN_EVENT_STREAM_CLOSED for that. */
int cn_enter_city(int64_t city);
int cn_enter_battle(int64_t battle);
/** CN_EVENT_STREAM_CLOSED with CN_CLOSE_LEFT comes in the next cn_poll(), unless another place is entered before. */
void cn_leave(void);
/** The snapshot of CN_EVENT_SNAPSHOT was loaded, at the given tick. A failed load is reported with ok = 0. */
void cn_snapshot_loaded(int ok, uint32_t tick);
void cn_send_input(const sim_input *input);
/**
 * Asks for the next tick to simulate. When it returns 1: apply the inputs from cn_next_input(), step, then call
 * cn_tick_done(). Returns 0 while the server has not allowed the tick.
 */
int cn_can_step(uint32_t next_tick);
int cn_next_input(uint32_t tick, sim_input *input);
/** @return 1 if the hash of this tick is wanted: call cn_report_hash() */
int cn_tick_done(uint32_t tick);
/** Asks for a new snapshot by itself if the hash differs from the server's. */
void cn_report_hash(uint32_t tick, uint64_t hash);

/* ---- the empire ---- */
int cn_slot_count(void);
int cn_slot_get(int index, cn_slot *out);
int cn_city_count(void);
int cn_city_get(int index, cn_city *out);
int cn_order_count(void);
int cn_order_get(int index, cn_order *out);
int cn_shipment_count(void);
int cn_shipment_get(int index, cn_shipment *out);
int cn_march_count(void);
int cn_march_get(int index, cn_march *out);
int cn_battle_count(void);
int cn_battle_get(int index, cn_battle *out);
int cn_helper_count(int64_t battle);
int cn_helper_get(int64_t battle, int index, cn_helper *out);
int cn_rome_count(void);
int cn_rome_get(int index, cn_rome_quota *out);
/** @param city One of the player: of the others only the whole part is known. @return 0 if Rome trades nothing of it */
int cn_rome_part_get(int64_t city, int32_t resource, cn_rome_part *out);
int cn_tribute_count(void);
int cn_tribute_get(int index, cn_tribute *out);
int cn_blockade_count(void);
int cn_blockade_get(int index, cn_blockade *out);
int cn_price_count(void);
/** Sorted by resource */
int cn_price_get(int index, cn_price *out);
/** The oldest one is the first */
int cn_price_point_get(int32_t resource, int index, cn_price_point *out);
int cn_news_count(void);
int cn_news_get(int index, cn_news *out);
int cn_outside_count(void);
int cn_outside_get(int index, cn_outside *out);
int cn_trade_rule_count(void);
/** Sorted by city and resource */
int cn_trade_rule_get(int index, cn_trade_rule *out);
/** @return 0 if the city never had a rule */
int cn_rule_limits_get(int64_t city, cn_rule_limits *out);
/** @return whether a rule of the player placed this order. Without it, the rule places another one the next month */
int cn_order_is_of_rule(int64_t order);
/** @return denarii for each legion of a fleet with this cn_mission */
int32_t cn_fleet_cost(int32_t mission);
/** @param strength cn_city.neighbour. @return 0 for the city of a player */
int cn_garrison_get(int32_t strength, cn_garrison *out);
/** @return 0 if the player would win all the loot of its cn_garrison */
int cn_loot_left_get(int64_t city, cn_loot_left *out);

/** Of the last CN_EVENT_AWAY. @return 0 if there was none */
int cn_away_get(cn_away *out);
int cn_missed_count(void);
int cn_missed_get(int index, cn_missed *out);

/* ---- requests ---- */
int cn_found_city(int32_t slot, const char *name);
int cn_place_order(int64_t city, int32_t side, int32_t resource, int32_t quantity, int32_t unit_price);
int cn_cancel_order(int64_t order);
/** Instead of the one that the city had for the same good */
int cn_set_trade_rule(int64_t city, int32_t side, int32_t resource, int32_t unit_price, int32_t amount);
int cn_remove_trade_rule(int64_t city, int32_t resource);
/** @param budget Denarii that all the rules of the city may spend in an hour */
int cn_limit_trade_rules(int64_t city, int32_t budget, int32_t is_paused);
int cn_trade_with_rome(int64_t city, int32_t side, int32_t resource, int32_t quantity);
/** @param demand What the war is for: a resource that the land of the other city produces, or 0 to want only the loot */
int cn_send_march(int64_t from, int64_t to, const int32_t *formations, int32_t count, int32_t demand);
/** Between two cities with a coast. @param mission CN_MISSION_BLOCKADE or CN_MISSION_ESCORT */
int cn_send_fleet(int64_t from, int64_t to, const int32_t *formations, int32_t count, int32_t mission);
/** To the city of an ally, where they stay and defend it. Its governor commands them */
int cn_reinforce(int64_t from, int64_t to, const int32_t *formations, int32_t count);
/** Also for a fleet, that leaves the port where it is, and for those of an ally that are in an own city or on their way
 *  to it: they go home */
int cn_recall_march(int64_t march);
int cn_set_siege_window(int64_t city, int32_t start_minute);
void cn_send_chat(const char *text);

/* ---- legions of allies ---- */

/** What CN_EVENT_HELP is about. city: the one that is helped, id: the one that the legions are from, value: soldiers */
typedef enum {
    CN_HELP_COMING = 0,        /**< to an own city. time: arrival */
    CN_HELP_ARRIVED,           /**< extra: 1 if they came in the middle of a siege, and fight */
    CN_HELP_LEFT,              /**< extra: cn_help_end */
    CN_HELP_CHANGED,           /**< an own army marches against the city, and now this many soldiers of allies are in it.
                                    id: march */
    CN_HELP_WON,               /**< the own legions helped to defend it. id: battle, value: those that live, extra: fallen */
    CN_HELP_LOST               /**< the same */
} cn_help_event;

typedef enum {
    CN_HELP_END_RECALLED = 0,  /**< by whoever sent them */
    CN_HELP_END_SENT_HOME,     /**< by the governor of the city */
    CN_HELP_END_NO_ALLIANCE    /**< they are not allies any more */
} cn_help_end;

/* ---- seasons, rankings and what Rome asks for ---- */

/** What CN_EVENT_GOALS is about */
typedef enum {
    CN_GOAL_SEASON_OVER = 0,   /**< value: its number */
    CN_GOAL_FULFILLED,         /**< a request of Rome. city, value: denarii that Rome paid, extra: glory,
                                    id: cn_request_kind, resource, time: target, request: step */
    CN_GOAL_TITLE              /**< the player has one. value: place, extra: cn_ranking, id: number of the season */
} cn_goal_event;

typedef enum {
    CN_REQUEST_PEOPLE = 0,
    CN_REQUEST_FOOD,           /**< months that the food in the granaries lasts */
    CN_REQUEST_SELL,           /**< loads of the resource, 0 = any */
    CN_REQUEST_BUY,            /**< from other cities. With resource 0 anything, also from Rome */
    CN_REQUEST_LEGIONS,
    CN_REQUEST_CULTURE,
    CN_REQUEST_PROSPERITY,
    CN_REQUEST_PARTNERS,       /**< different cities to trade with */
    CN_REQUEST_VICTORY,        /**< sieges won, as attacker or as defender */
    CN_REQUEST_TAXES           /**< people whose taxes are collected, in percent */
} cn_request_kind;

typedef enum {
    CN_RANKING_PEOPLE = 0,
    CN_RANKING_TRADE,          /**< denarii */
    CN_RANKING_CULTURE,        /**< culture and prosperity together, up to 200 */
    CN_RANKING_WAR,            /**< points */
    CN_RANKING_GLORY,
    CN_RANKING_BUILDERS,       /**< denarii given to the great work, and what the goods are worth */
    CN_RANKING_MAX
} cn_ranking;

typedef struct {
    int32_t season;
    int64_t ends;
    int64_t season_glory, total_glory; /**< of the player */
} cn_goals;

typedef struct {
    int64_t id;
    int64_t city;
    int32_t kind;            /**< cn_request_kind */
    int32_t resource;
    int32_t target, progress;
    int32_t denarii, glory;
    int32_t step;            /**< 1, 2, 3... for the first steps of a new city, 0 for the others */
} cn_roman_request;

/** Of one city of the player */
typedef struct {
    int64_t city;
    int64_t next;            /**< when the missing requests come, 0 if none is missing */
    int64_t exchange;        /**< since when one of them can be exchanged */
    int32_t paid, most;      /**< denarii that Rome has paid in the last 7 days, and the most that it pays */
} cn_requests_state;

typedef struct {
    int32_t ranking;         /**< cn_ranking */
    int32_t place;
    int32_t mine;
    int64_t value;
    char name[CN_NAME_SIZE]; /**< empty for the player himself if he is not one of the first */
} cn_standing;

typedef struct {
    int32_t season;
    int32_t ranking;         /**< cn_ranking */
    int32_t place;           /**< 1 to 3 */
    int32_t mine;
    int64_t value;
    char name[CN_NAME_SIZE];
} cn_title;

/** @return 0 as long as the server has not said anything */
int cn_goals_get(cn_goals *out);
/** Of all the cities of the player */
int cn_roman_request_count(void);
int cn_roman_request_get(int index, cn_roman_request *out);
int cn_requests_state_get(int64_t city, cn_requests_state *out);
/** Another request instead of this one */
int cn_exchange_request(int64_t id);
/** The server only sends them to who asks. The first ones of each ranking, in order, and the player */
int cn_ask_rankings(void);
int cn_standing_count(void);
int cn_standing_get(int index, cn_standing *out);
/** Those of the last season, that everybody sees */
int cn_title_count(void);
int cn_title_get(int index, cn_title *out);
/** The best one that the governor of a city has. @return 0 if none */
int cn_title_of_city(int64_t city, cn_title *out);
/** Those of all seasons, only for who asks */
int cn_ask_hall(void);
int cn_hall_count(void);
int cn_hall_get(int index, cn_title *out);

/* ---- the great work, that the whole empire builds together in each season ---- */

/** What CN_EVENT_WORKS is about */
typedef enum {
    CN_WORK_STAGE_BEGINS = 0,  /**< id: cn_work_kind, name: the place, value: stage, extra: how many there are */
    CN_WORK_STAGE_DONE,        /**< the same, request: how much less time the goods of the player take from now on, in percent,
                                    0 if he is not one of the builders, time: until when */
    CN_WORK_GIVEN,             /**< the city handed them over. city, resource, value: quantity, extra: glory */
    CN_WORK_MISSING            /**< the city had nothing of it. city, resource */
} cn_work_event;

typedef enum {
    CN_WORK_LIGHTHOUSE = 0,    /**< goods travel faster by sea */
    CN_WORK_ROAD,              /**< goods travel faster by land */
    CN_WORK_KIND_MAX
} cn_work_kind;

typedef struct {
    int32_t season;
    int32_t kind;            /**< cn_work_kind */
    int32_t x, y;            /**< thousandths of the empire map */
    int32_t stage, stages;   /**< the one that is being built, from 1 on. All of them are ready when it is greater */
    int64_t opens;           /**< when this stage begins */
    int64_t limited_until;   /**< from then on everybody may give whatever is missing */
    int64_t ends;            /**< with the season */
    int64_t my_value;        /**< denarii that the player has given to this stage, and what his goods are worth */
    int64_t builder_from;    /**< with so many he is one of its builders */
    int32_t stage_percent;   /**< how much less time the goods of its builders take, for each stage */
    char place[CN_NAME_SIZE];
} cn_work;

/** Of the stage. The resource 0 is denarii */
typedef struct {
    int32_t resource;
    int32_t asked;           /**< 0 while the stage has not begun */
    int32_t given;           /**< by everybody */
    int32_t most;            /**< for one governor, until cn_work.limited_until */
    int32_t mine;            /**< given by the player... */
    int32_t on_way;          /**< ...and what his city was asked for and has not answered yet */
} cn_work_need;

/** Goods from and to the cities of the player travel faster: they take so much less time. Armies do not */
typedef struct {
    int32_t kind;            /**< cn_work_kind */
    int32_t percent;
    int64_t until;
} cn_work_boon;

#define CN_WORK_BUILDERS 3

/** The work of an earlier season, or the one of this season when it is ready */
typedef struct {
    int32_t season;
    int32_t kind;            /**< cn_work_kind */
    int32_t x, y;            /**< thousandths of the empire map */
    int32_t stages_done, stages;
    char place[CN_NAME_SIZE];
    char builders[CN_WORK_BUILDERS][CN_NAME_SIZE]; /**< who gave most, the first one first. Empty if there were fewer */
} cn_monument;

/** @return 0 if there is none until the next season */
int cn_work_get(cn_work *out);
int cn_work_need_count(void);
int cn_work_need_get(int index, cn_work_need *out);
/** Who gave most, in all the stages */
int cn_work_builder_count(void);
int cn_work_builder_get(int index, cn_standing *out);
/** Those that the player has now */
int cn_work_boon_count(void);
int cn_work_boon_get(int index, cn_work_boon *out);
/** The last one first */
int cn_monument_count(void);
int cn_monument_get(int index, cn_monument *out);
/** Loads, or denarii with the resource 0. What the city gave comes as a CN_EVENT_WORKS */
int cn_give_to_work(int64_t city, int32_t resource, int32_t quantity);

/* ---- panels: windows that the server describes. The texts are the only ones that it sends, in three languages ---- */

#define CN_MAX_PANELS 8
#define CN_MAX_PANEL_PARTS 16
#define CN_MAX_PANEL_BUTTONS 3
#define CN_PANEL_NAME_SIZE 33
#define CN_PANEL_TEXT_SIZE 804   /**< UTF-8. 400 letters are the most */

/** Any other number is English too */
typedef enum {
    CN_LANGUAGE_ENGLISH = 0,
    CN_LANGUAGE_SPANISH,
    CN_LANGUAGE_PORTUGUESE
} cn_language;

typedef enum {
    CN_PART_PARAGRAPH = 0,
    CN_PART_PRODUCT,         /**< beside the picture of `resource`, 0: denarii. The game may not have it */
    CN_PART_BAR,             /**< value: percent */
    CN_PART_ROW,             /**< a line of a list, with something at its `right` */
    CN_PART_NUMBER           /**< the player chooses from min to max. value: what is proposed. It fits in the steps */
} cn_panel_part_kind;

typedef enum {
    CN_ACT_CLOSE = 0,
    CN_ACT_OPEN,             /**< screen */
    CN_ACT_ASK               /**< cn_press_panel_button(). Only the server knows what it does */
} cn_panel_act;

typedef enum {
    CN_SCREEN_MAP = 0,
    CN_SCREEN_MARKET,
    CN_SCREEN_REQUESTS,
    CN_SCREEN_GREAT_WORK,
    CN_SCREEN_DIPLOMACY,
    CN_SCREEN_DEFENCE
} cn_panel_screen;

typedef struct {
    int64_t content;         /**< another number whenever something in it changes */
    int32_t num_parts;       /**< at least 1 */
    int32_t num_buttons;     /**< maybe none, not even to close it */
    char name[CN_PANEL_NAME_SIZE];
    char title[CN_PANEL_TEXT_SIZE];
} cn_panel;

typedef struct {
    int32_t kind;            /**< cn_panel_part_kind */
    int32_t resource;
    int32_t value, min, max, step;
    char name[CN_PANEL_NAME_SIZE]; /**< only of a number */
    char text[CN_PANEL_TEXT_SIZE];
    char right[CN_PANEL_TEXT_SIZE];
} cn_panel_part;

typedef struct {
    int32_t act;             /**< cn_panel_act */
    int32_t screen;          /**< cn_panel_screen */
    char name[CN_PANEL_NAME_SIZE];
    char text[CN_PANEL_TEXT_SIZE];
    char why_not[CN_PANEL_TEXT_SIZE]; /**< empty if it can be pressed */
} cn_panel_button;

typedef struct {
    int32_t value;
    char name[CN_PANEL_NAME_SIZE];
} cn_panel_number;

/** Those that the game can show, in the order of the server. They change with CN_EVENT_WORLD_CHANGED */
int cn_panel_count(void);
int cn_panel_get(int index, int language, cn_panel *out);
int cn_panel_part_get(int panel, int index, int language, cn_panel_part *out);
int cn_panel_button_get(int panel, int index, int language, cn_panel_button *out);
/** With all the numbers of the panel. @return the request */
int cn_press_panel_button(const char *panel, const char *button, const cn_panel_number *numbers, int count);

/* ---- pacts, alliances and messages ---- */
typedef enum {
    CN_PEACE_NONE = 0,
    CN_PEACE_ENDING,         /**< until peace_ends, and then both can attack */
    CN_PEACE_PACT,
    CN_PEACE_ALLIED
} cn_peace;

/** Somebody with a city, the player too. Accounts are numbers > 0 */
typedef struct {
    int64_t account;
    int64_t city;            /**< the oldest one */
    int64_t alliance;        /**< 0 if none */
    int64_t peace_ends;      /**< 0 but for CN_PEACE_ENDING */
    int64_t last_message;    /**< time, 0 if they never wrote to each other */
    int64_t offer_to_me, offer_by_me;            /**< open proposals of peace, or 0 */
    int64_t invitation_to_me, invitation_by_me;  /**< the same, to the alliance of whoever invites */
    int32_t is_me;
    int32_t peace;           /**< cn_peace with the player */
    int32_t online;
    int32_t population;      /**< of all the cities */
    int32_t silenced;        /**< by the player: no messages, proposals nor goods go from one to the other */
    int32_t unread;
    char name[CN_NAME_SIZE];
    char alliance_name[CN_NAME_SIZE];
} cn_governor;

/** Its members are at peace with each other */
typedef struct {
    int64_t id;
    int64_t founder;
    int32_t mine;
    int32_t members;
    char name[CN_NAME_SIZE];
    char founder_name[CN_NAME_SIZE];
} cn_alliance;

typedef struct {
    int64_t id;
    int64_t author;
    int64_t time;
    int32_t mine;
    char author_name[CN_NAME_SIZE];
    char text[CN_TEXT_SIZE];
} cn_message;

typedef struct {
    int64_t alliance;        /**< of the player, 0 if none */
    int64_t peace_notice;    /**< milliseconds that peace still holds after its end was announced */
    int64_t last_alliance_message;
    int32_t is_founder;
    int32_t waiting;         /**< proposals that the player has not answered */
    int32_t unread;          /**< messages, those of the alliance too */
    int32_t unread_alliance;
    int32_t max_members;
    int32_t goods_left, goods_left_to_allies; /**< loads that the player can still send today */
    int32_t largest_shipment;
} cn_society;

/** CN_EVENT_SOCIETY. id: account, city and name of the other governor, unless it says something else */
typedef enum {
    CN_SOCIETY_PACT_OFFERED = 0,
    CN_SOCIETY_PACT_MADE,
    CN_SOCIETY_PACT_ENDING,  /**< time */
    CN_SOCIETY_PACT_OVER,
    CN_SOCIETY_INVITED,      /**< text: the alliance */
    CN_SOCIETY_DECLINED,
    CN_SOCIETY_MEMBER_JOINED,
    CN_SOCIETY_MEMBER_LEFT,
    CN_SOCIETY_REMOVED,      /**< the player is not in the alliance any more. text: its name. Nobody else */
    CN_SOCIETY_FOUNDER,      /**< the founder left, and now it is the player. Nobody else */
    CN_SOCIETY_MESSAGE,      /**< text, extra: 1 if it is for the whole alliance */
    CN_SOCIETY_GOODS_LEFT,   /**< id: city of origin, city: destination, resource, extra: loads, time: arrival */
    CN_SOCIETY_GOODS_ARRIVED, /**< the same */
    CN_SOCIETY_GOODS_MISSING /**< the same. The city did not have a single load */
} cn_society_notice;

void cn_society_get(cn_society *out);
/** The player first, then those who wait for an answer, then the friends */
int cn_governor_count(void);
int cn_governor_get(int index, cn_governor *out);
int cn_governor_find(int64_t account, cn_governor *out);
/** @return 0 also for a city that the server governs */
int cn_governor_of_city(int64_t city, cn_governor *out);
/** The own one first, then the largest ones */
int cn_alliance_count(void);
int cn_alliance_get(int index, cn_alliance *out);
/** The oldest one first */
int cn_member_count(int64_t alliance);
int cn_member_get(int64_t alliance, int index, cn_governor *out);

/** Conversations: `with` is an account, or 0 for the own alliance. The oldest message first */
int cn_message_count(int64_t with);
int cn_message_get(int64_t with, int index, cn_message *out);
/** Call it every frame while a conversation is on the screen: brings its messages, and they are not unread any more */
void cn_see_messages(int64_t with);
int cn_send_message(int64_t with, const char *text);
int cn_silence(int64_t account, int silent);

/** Also accepts what the other one offered, and renews a pact that is ending */
int cn_offer_pact(int64_t account);
int cn_end_pact(int64_t account);
int cn_answer_proposal(int64_t proposal, int accept);
int cn_withdraw_proposal(int64_t proposal);
int cn_found_alliance(const char *name);
int cn_invite(int64_t account);
int cn_leave_alliance(void);
int cn_remove_member(int64_t account);
/** From an own city to one of somebody else, for nothing */
int cn_send_goods(int64_t from, int64_t to, int32_t resource, int32_t quantity);

/* ---- the end ---- */

#endif // ONLINE_CLIENT_NET_H
