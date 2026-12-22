#ifndef TEST_ONLINE_FAKE_NET_H
#define TEST_ONLINE_FAKE_NET_H

#include "online/client/net.h"

/**
 * Makes something happen in the invented empire: "army", "siege", "attack", "end won", "end lost", "drop 3000",
 * "resync", "full", "restart", "chat", "late 800", "refuse", "lost", "tribute", "away", "away quiet"; at sea: "port NAME",
 * "fleet", "closed", "open", "cargo", "close other", "escort", "truce". See README.md
 */
void fake_net_command(const char *command);

/**
 * What comes after "goals " and after "society ". Goals: "steps", "last steps", "many", "enough", "not yet" and "usual" are what Rome
 * asks for, "first" and "first season" change the rankings, "fulfil", "fulfil unpaid" and "season" are notices
 */
void fake_goals_command(const char *command);
void fake_society_command(const char *command);

/** An event that cn_poll() gives, to be filled */
cn_event *fake_net_event(int type);
/** @return a request that is answered some time later */
int fake_net_answer(int code);

#endif // TEST_ONLINE_FAKE_NET_H
