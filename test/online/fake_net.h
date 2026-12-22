#ifndef TEST_ONLINE_FAKE_NET_H
#define TEST_ONLINE_FAKE_NET_H

/**
 * Makes something happen in the invented empire: "army", "siege", "attack", "end won", "end lost", "drop 3000",
 * "resync", "full", "restart", "chat", "late 800", "hurry 1200" (ticks), "refuse", "lost", "tribute", "away", "away quiet"; at sea: "port NAME",
 * "fleet", "closed", "open", "cargo", "close other", "escort", "truce". See README.md
 */
void fake_net_command(const char *command);

/** What comes after "goals " and after "society " */
void fake_goals_command(const char *command);
void fake_society_command(const char *command);

#endif // TEST_ONLINE_FAKE_NET_H
