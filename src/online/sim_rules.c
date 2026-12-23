#include "sim_rules.h"

#include "core/config.h"
#include "core/log.h"
#include "game/settings.h"

#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#define MAX_LINE 200

enum {
    RULE_DIFFICULTY,
    RULE_GODS_ENABLED,
    RULE_NPC_TRADE,
    RULE_SCENARIO_INVASIONS,
    RULE_STARTING_TREASURY,
    RULE_ROCK_CLEARING_COST,
    RULE_ROCK_CLEARING_DAYS,
    RULE_ROCK_CLEARING_TILES,
    RULE_LEGION_UPKEEP,
    RULE_MONUMENT_UPKEEP,
    RULE_UPKEEP_GRACE_YEARS,
    RULE_MAX
};

static const struct {
    const char *name;
    int default_value;
    int min;
    int max;
} RULES[RULE_MAX] = {
    [RULE_DIFFICULTY] = { "difficulty", 2, 0, 4 },
    [RULE_GODS_ENABLED] = { "gods_enabled", 1, 0, 1 },
    [RULE_NPC_TRADE] = { "npc_trade", 0, 0, 1 },
    [RULE_SCENARIO_INVASIONS] = { "scenario_invasions", 0, 0, 1 },
    [RULE_STARTING_TREASURY] = { "starting_treasury", -1, -1, 1000000 },
    [RULE_ROCK_CLEARING_COST] = { "rock_clearing_cost", 60, 1, 10000 },
    [RULE_ROCK_CLEARING_DAYS] = { "rock_clearing_days", 48, 1, 10000 },
    [RULE_ROCK_CLEARING_TILES] = { "rock_clearing_tiles", 4, 0, 100 },
    [RULE_LEGION_UPKEEP] = { "legion_upkeep", 25, 0, SIM_RULES_MAX_UPKEEP },
    [RULE_MONUMENT_UPKEEP] = { "monument_upkeep", 25, 0, SIM_RULES_MAX_UPKEEP },
    [RULE_UPKEEP_GRACE_YEARS] = { "upkeep_grace_years", 3, 0, 1000 },
};

static int rules[RULE_MAX];

static int set_rule(const char *name, int value)
{
    for (int i = 0; i < RULE_MAX; i++) {
        if (strcmp(RULES[i].name, name) == 0) {
            if (value < RULES[i].min || value > RULES[i].max) {
                log_error("Rule out of range:", name, value);
                return 0;
            }
            rules[i] = value;
            return 1;
        }
    }
    if (!config_impose_gameplay_value(name, value)) {
        log_info("Ignoring unknown rule:", name, value);
    }
    return 1;
}

static int parse_line(char *line)
{
    char *start = line + strspn(line, " \t\r");
    if (!*start || *start == '#') {
        return 1;
    }
    char *separator = strchr(start, '=');
    if (!separator) {
        return 0;
    }
    char *name_end = separator;
    while (name_end > start && (name_end[-1] == ' ' || name_end[-1] == '\t')) {
        name_end--;
    }
    char *end;
    long value = strtol(separator + 1, &end, 10);
    if (end == separator + 1 || end[strspn(end, " \t\r")]) {
        return 0;
    }
    *name_end = 0;
    return set_rule(start, (int) value);
}

int sim_rules_set(const char *text)
{
    for (int i = 0; i < RULE_MAX; i++) {
        rules[i] = RULES[i].default_value;
    }
    config_impose_gameplay_defaults();

    int valid = 1;
    while (text && *text) {
        size_t length = strcspn(text, "\n");
        char line[MAX_LINE];
        if (length >= MAX_LINE) {
            valid = 0;
        } else {
            memcpy(line, text, length);
            line[length] = 0;
            valid &= parse_line(line);
        }
        text += length;
        if (*text) {
            text++;
        }
    }
    // the worker and the clients must never write autosaves of an online city
    config_impose_gameplay_value("gameplay_change_yearly_autosave", 0);
    setting_impose_rules(rules[RULE_DIFFICULTY], rules[RULE_GODS_ENABLED]);
    return valid;
}

size_t sim_rules_write(char *out, size_t max)
{
    size_t size = 0;
    for (int i = 0; i < RULE_MAX && size < max; i++) {
        size += snprintf(out + size, max - size, "%s=%d\n", RULES[i].name, rules[i]);
    }
    for (int i = 0; i < CONFIG_MAX_ENTRIES && size < max; i++) {
        const char *name = config_get_gameplay_name(i);
        if (name) {
            size += snprintf(out + size, max - size, "%s=%d\n", name, config_get(i));
        }
    }
    return size < max ? size : 0;
}

int sim_rules_npc_trade(void)
{
    return rules[RULE_NPC_TRADE];
}

int sim_rules_scenario_invasions(void)
{
    return rules[RULE_SCENARIO_INVASIONS];
}

int sim_rules_starting_treasury(void)
{
    return rules[RULE_STARTING_TREASURY];
}

int sim_rules_rock_clearing_cost(void)
{
    return rules[RULE_ROCK_CLEARING_COST];
}

int sim_rules_rock_clearing_days(void)
{
    return rules[RULE_ROCK_CLEARING_DAYS];
}

int sim_rules_rock_clearing_tiles(void)
{
    return rules[RULE_ROCK_CLEARING_TILES];
}

int sim_rules_legion_upkeep(void)
{
    return rules[RULE_LEGION_UPKEEP];
}

int sim_rules_monument_upkeep(void)
{
    return rules[RULE_MONUMENT_UPKEEP];
}

int sim_rules_upkeep_grace_years(void)
{
    return rules[RULE_UPKEEP_GRACE_YEARS];
}
