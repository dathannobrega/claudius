#ifndef ONLINE_SIM_RULES_H
#define ONLINE_SIM_RULES_H

#include <stddef.h>

/**
 * @file
 * The rules of an online city: every setting that influences the simulation, imposed by the server.
 *
 * Format: text, one `key=value` per line, integers only, `#` starts a comment.
 * Keys are the `gameplay_*` names of augustus.ini plus:
 *   difficulty        0 (very easy) to 4 (very hard)
 *   gods_enabled      0 or 1
 *   npc_trade         0 or 1: whether the cities of the scenario's empire map still trade
 *   scenario_invasions 0 or 1: whether the scenario's own invasions happen
 *   starting_treasury initial denarii, -1 keeps the value of the map
 *   rock_clearing_cost  denarii for each tile of rock that is cleared, see online/rock_clearing.h
 *   rock_clearing_days  days of work until it is gone
 *   rock_clearing_tiles how many are worked on at the same time. With 0 rocks stay for ever
 *   legion_upkeep     hundredths of a load of weapons that a complete legion uses per year, see online/upkeep.h. 0: nothing
 *   monument_upkeep   hundredths of a load of marble that each great monument uses per year. 0: nothing
 *   upkeep_grace_years how many years of a new city are free of both
 * Unknown keys are ignored with a warning, missing keys use the default.
 */

#define SIM_RULES_MAX_UPKEEP 1200 // a load per month

/** Replaces the current rules. NULL or empty selects the defaults. @return 1 if the text is valid */
int sim_rules_set(const char *text);

/** Writes the current rules in canonical form (every key, fixed order), so equal rules give equal bytes. */
size_t sim_rules_write(char *out, size_t max);

int sim_rules_npc_trade(void);
int sim_rules_scenario_invasions(void);
int sim_rules_starting_treasury(void);
int sim_rules_rock_clearing_cost(void);
int sim_rules_rock_clearing_days(void);
int sim_rules_rock_clearing_tiles(void);
int sim_rules_legion_upkeep(void);
int sim_rules_monument_upkeep(void);
int sim_rules_upkeep_grace_years(void);

#endif // ONLINE_SIM_RULES_H
