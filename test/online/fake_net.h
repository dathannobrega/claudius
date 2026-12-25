#ifndef TEST_ONLINE_FAKE_NET_H
#define TEST_ONLINE_FAKE_NET_H

#include "online/client/net.h"

/**
 * Makes something happen in the invented empire: "army", "army waits", "siege", "attack", "end won", "end lost",
 * "drop 3000", "resync", "full", "restart", "chat", "late 800", "hurry 1200" (ticks), "refuse", "refuse by the rules" (of
 * the game), "lost", "idle", "tribute", "prize", "away", "away quiet", "rome sold out" (to the others), "rome renews"; at sea:
 * "port NAME", "fleet", "closed", "open", "cargo", "close other", "escort", "truce"; among allies: "help coming",
 * "help here", "help there", "help siege", "help enters", "help news"; "attack 9" (legions); in a battle, for the first
 * legion of the player: "lose legion 1" (its next order), "refuse legion 1" (the same), "break 1", "curse 1"; "old version"
 * ends the connection. See README.md
 */
void fake_net_command(const char *command);

/**
 * What comes after "goals ", after "works ", after "panels ", after "society ", after "market " and after "update ".
 * Goals: "steps", "last steps", "many", "enough", "not yet" and "usual" are what Rome asks for, "first" and "first season" change the
 * rankings, "fulfil", "fulfil unpaid" and "season" are notices.
 * Works: "usual", "road", "opens", "unlimited", "many" (goods), "small", "large" (amounts), "ready", "none" and "new" (nobody
 * has given anything yet) are the great work of the season; "hand over" is the answer of the city to the gifts, and "begins",
 * "done", "done by you" and "missing" are notices.
 * Panels: "usual" is a notice, "changed" is the same one with other words, "all" has a part of each kind, "several" are the first and the
 * last of these, "long" is the most of everything that the server may send, "opens SCREEN" has a button to a screen of the game, "none",
 * and "malformed" is one that the library left out
 * Society: "busy" for a bit of everything, "own alliance", "removed", and with the name of a governor "offer", "invite", "accept",
 * "end", "goods", "message NAME|text", "alliance NAME|text"
 * Market: "outside" and "outside of another" are goods that did not fit in a city, "lost", "sacked" and "sacks" are notices, and
 * "news" change two prices. "rules" are some of everything that a rule of trade can be doing, "month" is the end of one, in which
 * they do something, and "rules none" forgets them
 * Update: "new", "none", "checking", "installing" and "error N", see cu_error
 */
void fake_goals_command(const char *command);
void fake_works_command(const char *command);
void fake_panels_command(const char *command);
void fake_society_command(const char *command);
void fake_market_command(const char *command, cn_city *own, cn_city *other);
void fake_update_command(const char *command);

/** Another empire is invented */
void fake_society_reset(void);
void fake_market_reset(void);

/* What the other parts of the invented empire need */
const char *fake_net_player(void);
/** An event that cn_poll() gives, to be filled */
cn_event *fake_net_event(int type);
/** @return a request that is answered some time later */
int fake_net_reply(int code);
/** @return 1 once after "refuse" */
int fake_net_refuses(void);
void fake_net_add_shipment(int64_t from, int64_t to, int resource, int quantity);
/** @return its id */
int64_t fake_net_add_own_order(int64_t city, int side, int resource, int quantity, int price);
void fake_net_remove_order(int64_t id);

#endif // TEST_ONLINE_FAKE_NET_H
