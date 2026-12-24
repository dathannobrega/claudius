#include "war.h"

#include "building/building.h"
#include "building/properties.h"
#include "core/calc.h"
#include "figure/movement.h"
#include "figure/properties.h"
#include "map/building.h"
#include "map/routing_terrain.h"
#include "online/war_internal.h"

#include <limits.h>
#include <stdlib.h>

/**
 * @file
 * How the fights of a siege differ from all the other ones. The same soldiers with the same virtues, but there is time to
 * see what happens and to give an order that still matters.
 */

/* The names are those of `[war.fights]` in the configuration of the server */
static const struct {
    const char *name;
    int usual;
    int min;
    int max;
} NUMBERS[SIM_WAR_NUMBER_MAX] = {
    /*
     * In the first minute they arrive and get their orders. The camp of the invaders may be beside a fort: without this its
     * legion would die before its commander, who has just been told that there is a siege, sees where it is
     */
    [SIM_WAR_TRUCE_TICKS] = { "truce_ticks", 1200, 0, 12000 },
    /* Percentage of the speed in the other battles */
    [SIM_WAR_MARCH_SPEED] = { "march_speed", 55, 10, 100 },
    /*
     * What a blow or a missile takes, in thousandths of what it is in the other battles. With them two equal armies fight for
     * about ten minutes. Whoever defends waits in formation, close to where he recovers and with the courage of a mess hall
     * behind him: if both sides got the same, of two equal armies the one that attacks would win one time of five
     */
    [SIM_WAR_DAMAGE_TO_ATTACKERS] = { "damage_to_attackers", 160, 10, 1000 },
    [SIM_WAR_DAMAGE_TO_CITY] = { "damage_to_city", 215, 10, 1000 },
    /* The same for the bolts of the towers. In the other battles each one kills, and eight towers win without any soldier */
    [SIM_WAR_DAMAGE_OF_BOLTS] = { "damage_of_bolts", 30, 0, 1000 },
    /* A soldier takes one point of what is in his way after so many blows, and a blow takes these ticks */
    [SIM_WAR_WALL_BLOW_TICKS] = { "wall_blow_ticks", 4, 1, 100 },
    [SIM_WAR_WALL_BLOWS_OF_HEAVY_INFANTRY] = { "wall_blows_of_heavy_infantry", 16, 1, 1000 },
    [SIM_WAR_WALL_BLOWS_OF_OTHERS] = { "wall_blows_of_others", 32, 1, 1000 },
    /* Points of a tower. In the other battles it falls after ten, much earlier than the wall beside it */
    [SIM_WAR_TOWER_STRENGTH] = { "tower_strength", 150, 1, 200 },
    /*
     * A legion that withdraws: nobody but horses catches it for so long, it can do it again so many ticks after it began, and
     * loses this courage
     */
    [SIM_WAR_WITHDRAWAL_TICKS] = { "withdrawal_ticks", 100, 0, 1200 },
    [SIM_WAR_WITHDRAWAL_WAIT_TICKS] = { "withdrawal_wait_ticks", 300, 0, 12000 },
    [SIM_WAR_WITHDRAWAL_MORALE] = { "withdrawal_morale", 5, 0, 50 },
    /*
     * What a blow takes from a legion that holds its place, in percent of the usual, and what it takes if it comes from behind.
     * With them three legions that hold their line win two of five battles against four. Whoever attacks has to leave his line
     * again and again, so it helps him less often and it is worth more when it does
     */
    [SIM_WAR_DAMAGE_IN_LINE_OF_ATTACKERS] = { "damage_in_line_of_attackers", 70, 10, 100 },
    [SIM_WAR_DAMAGE_IN_LINE_OF_CITY] = { "damage_in_line_of_city", 85, 10, 100 },
    [SIM_WAR_DAMAGE_BEHIND_LINE] = { "damage_behind_line", 125, 100, 500 },
};

typedef char assert_place_for_all_numbers[SIM_WAR_NUMBER_MAX <= WAR_PLACES_FOR_NUMBERS ? 1 : -1];

#define MAX_TILES_HIT 64

/* Tiles that already lost strength in this tick. Empty between ticks, so there is nothing to save */
static struct {
    int tiles[MAX_TILES_HIT];
    int count;
} hits;

void war_rules_end_tick(void)
{
    hits.count = 0;
}

int war_number(sim_war_number number)
{
    return (int) number < war.numbers.count ? war.numbers.values[number] : NUMBERS[number].usual;
}

void war_reset_numbers(void)
{
    war.numbers.count = SIM_WAR_NUMBER_MAX;
    for (int i = 0; i < SIM_WAR_NUMBER_MAX; i++) {
        war.numbers.values[i] = NUMBERS[i].usual;
    }
}

static int can_be(int number, int value)
{
    return number >= 0 && number < SIM_WAR_NUMBER_MAX && value >= NUMBERS[number].min && value <= NUMBERS[number].max;
}

int war_set_numbers(const sim_input *input)
{
    const int32_t *args = input->args;
    if (input->argc < 4 || input->argc % 2) {
        return SIM_ERR_BAD_ARGS;
    }
    if (war.battle.phase != WAR_PHASE_PREPARING || args[0] != war.battle.ref_lo || args[1] != war.battle.ref_hi) {
        return SIM_ERR_NOT_ALLOWED;
    }
    for (int i = 2; i < input->argc; i += 2) {
        if (!can_be(args[i], args[i + 1])) {
            return SIM_ERR_BAD_ARGS;
        }
    }
    for (int i = 2; i < input->argc; i += 2) {
        war.numbers.values[args[i]] = args[i + 1];
    }
    return SIM_OK;
}

int war_are_valid_numbers(const war_numbers *numbers)
{
    if (numbers->count < 0 || numbers->count > SIM_WAR_NUMBER_MAX) {
        return 0;
    }
    for (int i = 0; i < WAR_PLACES_FOR_NUMBERS; i++) {
        if (i < numbers->count ? !can_be(i, numbers->values[i]) : numbers->values[i]) {
            return 0;
        }
    }
    return 1;
}

int war_describe_number(int number, const char **name, int *usual, int *min, int *max)
{
    if (number < 0 || number >= SIM_WAR_NUMBER_MAX) {
        return 0;
    }
    *name = NUMBERS[number].name;
    *usual = NUMBERS[number].usual;
    *min = NUMBERS[number].min;
    *max = NUMBERS[number].max;
    return 1;
}

static int is_in_siege(const figure *f)
{
    return war_is_fighting() && (figure_is_invader(f) || figure_is_legion(f));
}

static int is_running(const figure *f)
{
    return f->action_state == FIGURE_ACTION_148_FLEEING && (f->x != f->destination_x || f->y != f->destination_y);
}

int war_get_truce_ticks_left(void)
{
    int ticks = war_is_fighting() ? war_number(SIM_WAR_TRUCE_TICKS) - war.battle.ticks : 0;
    return ticks > 0 ? ticks : 0;
}

int war_is_truce(void)
{
    return war_get_truce_ticks_left() > 0;
}

int war_can_catch(const figure *f, const figure *opponent)
{
    if (war_is_truce() && is_in_siege(f) && is_in_siege(opponent)) {
        return 0;
    }
    if (!war_is_fighting()) {
        return 1;
    }
    if (is_running(f) || war_is_withdrawing(f->formation_id)) {
        return 0;
    }
    // only horses run after those who run
    return f->type == FIGURE_FORT_MOUNTED || (!is_running(opponent) && !war_is_withdrawing(opponent->formation_id));
}

int war_find_target(const figure *f, int max_distance)
{
    int is_invader = figure_is_invader(f);
    int closest = 0;
    int min_distance = INT_MAX;
    for (unsigned int i = 1; i < figure_count(); i++) {
        figure *target = figure_get(i);
        if (figure_is_dead(target) || target->is_ghost || map_routing_is_fort(target->grid_offset) ||
            !(is_invader ? figure_is_legion(target) : figure_is_enemy(target))) {
            continue;
        }
        int distance = calc_maximum_distance(f->x, f->y, target->x, target->y);
        if (distance > max_distance || !war_can_catch(f, target)) {
            continue;
        }
        if (target->targeted_by_figure_id) {
            distance *= 2;
        }
        if (distance < min_distance) {
            min_distance = distance;
            closest = i;
        }
    }
    return closest;
}

int war_march_speed(const figure *f, int speed)
{
    if (!is_in_siege(f) || (f->action_state != FIGURE_ACTION_83_SOLDIER_GOING_TO_STANDARD &&
        f->action_state != FIGURE_ACTION_86_SOLDIER_MOPPING_UP)) {
        return speed;
    }
    // whoever leaves his fight runs, and whoever wants him marches
    return war_is_withdrawing(f->formation_id) ? speed : speed * war_number(SIM_WAR_MARCH_SPEED) / 100;
}

/** The rest of the division is not lost: it is one point more in as many blows as it says */
static int take_thousandths(const figure *target, int damage, int thousandths)
{
    return (damage * thousandths + (war.battle.ticks * 37 + (int) target->id * 611) % 1000) / 1000;
}

static int get_damage(const figure *target, int damage, int percentage)
{
    int thousandths = war_number(figure_is_invader(target) ? SIM_WAR_DAMAGE_TO_ATTACKERS : SIM_WAR_DAMAGE_TO_CITY);
    return take_thousandths(target, damage, thousandths * percentage / 100);
}

int war_blow_damage(const figure *f, const figure *target, int damage)
{
    return is_in_siege(target) ? get_damage(target, damage, war_blow_percentage(f, target)) : damage;
}

int war_missile_damage(const figure *missile, const figure *target, int damage)
{
    if (!is_in_siege(target)) {
        return damage;
    }
    return missile->type == FIGURE_BOLT ? take_thousandths(target, damage, war_number(SIM_WAR_DAMAGE_OF_BOLTS)) :
        get_damage(target, damage, 100);
}

int war_first_image_of_blow(const figure *f, int offset)
{
    return is_in_siege(f) ? 0 : offset;
}

int war_does_breach(const figure *f, int grid_offset, int *strength)
{
    if (map_routing_get_destroyable(grid_offset) == DESTROYABLE_BUILDING &&
        building_get(map_building_at(grid_offset))->type == BUILDING_TOWER) {
        *strength = war_number(SIM_WAR_TOWER_STRENGTH);
    }
    int ticks = war_number(SIM_WAR_WALL_BLOW_TICKS);
    int turn = war.battle.ticks / ticks + f->id;
    int turns = war_number(f->type == FIGURE_FORT_LEGIONARY || f->type == FIGURE_FORT_INFANTRY ?
        SIM_WAR_WALL_BLOWS_OF_HEAVY_INFANTRY : SIM_WAR_WALL_BLOWS_OF_OTHERS);
    if (war.battle.ticks % ticks || turn % turns || hits.count >= MAX_TILES_HIT) {
        return 0;
    }
    for (int i = 0; i < hits.count; i++) {
        if (hits.tiles[i] == grid_offset) {
            return 0;
        }
    }
    hits.tiles[hits.count++] = grid_offset;
    if (war_is_wall(grid_offset)) {
        war.siege.wall_x = map_grid_offset_to_x(grid_offset);
        war.siege.wall_y = map_grid_offset_to_y(grid_offset);
        war.siege.wall_ticks = war.battle.ticks;
    }
    return 1;
}
