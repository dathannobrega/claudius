#ifndef ONLINE_CLIENT_SESSION_H
#define ONLINE_CLIENT_SESSION_H

#include <stdint.h>

/**
 * @file
 * The visit of the player to an online empire, from the connection until leaving it: which city or battle is open, and
 * which screen shows it. Everything that arrives from the server passes through here.
 */

typedef enum {
    ONLINE_PLACE_NONE = 0,
    ONLINE_PLACE_CITY,
    ONLINE_PLACE_BATTLE
} online_place;

/** @return 1 while connecting or connected: online_session_run() has to be called even if nothing is drawn */
int online_session_is_active(void);

/** Both in UTF-8 */
void online_session_connect(const char *address, const char *name);
/** Leaves the empire. The screen that comes next is chosen by the caller */
void online_session_disconnect(void);

/** In every frame: what arrived from the server, and the time of the city */
void online_session_run(void);

/** The program ends */
void online_session_shutdown(void);

/** The city or battle that is open, or being opened */
online_place online_session_place(void);
int64_t online_session_place_id(void);
/** @return 1 if the city or battle is loaded and its time runs */
int online_session_is_open(void);
/** The player, in the encoding of the game */
const uint8_t *online_session_governor_name(void);
/** @return 1 if a city or battle was asked for and did not arrive yet */
int online_session_is_entering(void);
/** @return 1 if the connection was lost and is being recovered. Nothing can be done meanwhile */
int online_session_is_reconnecting(void);

void online_session_enter_city(int64_t city);
void online_session_enter_battle(int64_t battle);
/** Closes the city or battle and shows the map of the empire */
void online_session_leave(void);

/**
 * Waits for the answer to a request of cn_*(). Without `on_reply` the player is only told if it failed, with
 * `on_reply` also after telling it: `id` is that of what was created.
 */
void online_session_await(int request, void (*on_reply)(int reply_code, int64_t id));
/** @return 1 until the answer to the request arrives */
int online_session_is_awaited(int request);
/** The same, if the usual text does not say well why it failed. `explain` returns 0 for the usual one */
void online_session_await_explained(int request, void (*on_reply)(int reply_code, int64_t id),
    const uint8_t *(*explain)(int reply_code));

#endif // ONLINE_CLIENT_SESSION_H
