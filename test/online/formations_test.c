/*
 * What the hints of the battle say about each formation is what the fight does. The numbers are part of the code that
 * calculates a blow and a missile, and no function gives them: here soldiers strike each other, for each troop and
 * formation, and what they lose has to be what online_formation_effect_get() says.
 *
 * cc -std=c11 -Isrc test/online/formations_test.c src/online/client/formation_effects.c src/figure/combat.c \
 *     src/figuretype/missile.c src/figure/properties.c src/core/calc.c -lm -o formations_test && ./formations_test
 *
 * It is run from the directory of the repository: two numbers are looked up in the source.
 */
#include "assets/assets.h"
#include "city/figures.h"
#include "city/view.h"
#include "core/config.h"
#include "core/image.h"
#include "figure/action.h"
#include "figure/combat.h"
#include "figure/formation.h"
#include "figure/movement.h"
#include "figure/properties.h"
#include "figure/route.h"
#include "figure/sound.h"
#include "figuretype/missile.h"
#include "game/difficulty.h"
#include "map/figure.h"
#include "map/point.h"
#include "map/routing_terrain.h"
#include "online/client/battle_info.h"
#include "online/client/formation_effects.h"
#include "online/sim_types.h"
#include "online/war.h"
#include "sound/effect.h"

#include <stdio.h>
#include <string.h>

enum { NOBODY, SOLDIER, ENEMY, MISSILE, NUM_FIGURES };
enum { NO_LEGION, OWN_LEGION, ENEMY_LEGION, NUM_FORMATIONS };

#define FORWARD DIR_0_TOP
#define SIDEWAYS DIR_2_RIGHT

static int num_checks;
static int num_failures;

static figure figures[NUM_FIGURES];
static formation formations[NUM_FORMATIONS];

/* ---- What the game does otherwise ---- */

figure *figure_get(unsigned int id) { return &figures[id]; }
unsigned int figure_count(void) { return NUM_FIGURES; }
formation *formation_get(int id) { return &formations[id]; }
int figure_is_dead(const figure *f) { return f->state != FIGURE_STATE_ALIVE; }
int figure_is_invader(const figure *f) { return f->faction_id == FIGURE_FACTION_INVADER; }
int figure_is_enemy(const figure *f) { return figure_is_invader(f); }
int figure_is_legion(const figure *f) { return f->type >= FIGURE_FORT_JAVELIN && f->type <= FIGURE_FORT_LEGIONARY; }
int figure_is_herd(const figure *f) { return 0; }
figure_category figure_get_category(const figure *f) { return figure_properties_for_type(f->type)->category; }
int map_figure_foreach_until(int grid_offset, int (*callback)(figure *f)) { return callback(&figures[SOLDIER]); }

int war_blow_damage(const figure *f, const figure *target, int damage) { return damage; }
int war_missile_damage(const figure *missile, const figure *target, int damage) { return damage; }
int war_first_image_of_blow(const figure *f, int offset) { return offset; }
int war_can_catch(const figure *f, const figure *opponent) { return 1; }
int war_is_truce(void) { return 0; }

int formation_has_low_morale(const formation *m) { return 0; }
void formation_record_missile_attack(formation *m, int from_formation_id) {}
void formation_update_morale_after_death(formation *m) {}
int difficulty_adjust_wolf_attack(int attack) { return attack; }
int city_figures_soldiers(void) { return 0; }
int city_view_orientation(void) { return 0; }
int config_get(config_key key) { return 0; }
figure *figure_create(figure_type type, int x, int y, direction_type dir) { return &figures[NOBODY]; }
void figure_movement_advance_attack(figure *f) {}
int figure_movement_can_launch_cross_country_missile(int x_src, int y_src, int x_dst, int y_dst) { return 1; }
int figure_movement_move_ticks_cross_country(figure *f, int num_ticks) { return 0; }
void figure_movement_set_cross_country_direction(figure *f, int x_src, int y_src, int x_dst, int y_dst, int is_missile) {}
void figure_play_die_sound(const figure *f) {}
void figure_play_hit_sound(figure_type type) {}
void figure_route_remove(figure *f) {}
int image_group(int group) { return 0; }
int assets_get_image_id(const char *assetlist_name, const char *image_name) { return 0; }
unsigned int map_figure_at(int grid_offset) { return 0; }
int map_routing_is_fort(int grid_offset) { return 0; }
void map_point_store_result(int x, int y, map_point *point) {}
void sound_effect_play(sound_effect_type effect) {}

/* ---- The test ---- */

static void check(int value, int expected, const char *what, int type, int layout)
{
    num_checks++;
    if (value != expected) {
        num_failures++;
        printf("FAILED: %s of troop %d in formation %d: the hint says %d, the fight %d\n", what, type, layout, expected,
            value);
    }
}

static void place(int id, int formation_id, figure_type type, int layout, int faction)
{
    figure *f = &figures[id];
    memset(f, 0, sizeof(figure));
    f->id = id;
    f->state = FIGURE_STATE_ALIVE;
    f->action_state = FIGURE_ACTION_150_ATTACK;
    f->type = type;
    f->faction_id = faction;
    f->formation_id = formation_id;
    formation *m = &formations[formation_id];
    memset(m, 0, sizeof(formation));
    m->id = formation_id;
    m->in_use = 1;
    m->is_legion = 1;
    m->figure_type = type;
    m->layout = layout;
    m->direction = FORWARD;
}

/** @return What the opponent loses with one blow */
static int strike(int attacker, int opponent)
{
    figure *f = &figures[attacker];
    f->opponent_id = opponent;
    figures[opponent].opponent_id = attacker;
    f->num_attackers = 1;
    f->attack_image_offset = 24;
    figures[opponent].damage = 0;
    figure_combat_handle_attack(f);
    return figures[opponent].damage;
}

typedef struct {
    int is_halted;
    int is_charging;
    int direction;
} situation;

/** An opponent without any formation, who stands in front of the soldier */
static void fight(figure_type type, int layout, situation now, int *attack, int *defence)
{
    const figure_type opponent = FIGURE_FORT_JAVELIN;
    const figure_properties *props = figure_properties_for_type(opponent);
    place(SOLDIER, OWN_LEGION, type, layout, FIGURE_FACTION_INVADER);
    place(ENEMY, ENEMY_LEGION, opponent, FORMATION_MOP_UP, SIM_FACTION_CITY);
    formations[OWN_LEGION].is_halted = now.is_halted;
    formations[OWN_LEGION].is_charging = now.is_charging;
    figures[SOLDIER].attack_direction = now.direction;
    figures[ENEMY].attack_direction = (now.direction + 4) % 8;
    *attack = strike(SOLDIER, ENEMY) + props->defense_value;
    // whoever strikes is strong enough here to show also a defence that is better than most attacks
    const figure_type strong = FIGURE_FORT_LEGIONARY;
    place(ENEMY, ENEMY_LEGION, strong, FORMATION_MOP_UP, SIM_FACTION_CITY);
    figures[ENEMY].attack_direction = (now.direction + 4) % 8;
    *defence = figure_properties_for_type(strong)->attack_value - strike(ENEMY, SOLDIER);
}

/** @return What an arrow takes */
static int shoot(figure_type type, int layout, int is_halted)
{
    place(SOLDIER, OWN_LEGION, type, layout, SIM_FACTION_CITY);
    figures[SOLDIER].action_state = FIGURE_ACTION_84_SOLDIER_AT_STANDARD;
    formations[OWN_LEGION].is_halted = is_halted;
    place(MISSILE, NO_LEGION, FIGURE_FRIENDLY_ARROW, 0, FIGURE_FACTION_INVADER);
    figure_friendly_arrow_action(&figures[MISSILE]);
    return figures[SOLDIER].damage;
}

static void check_formation(figure_type type, int layout)
{
    const situation standing = { 1, 0, FORWARD };
    const situation turned = { 1, 0, SIDEWAYS };
    const situation moving = { 0, 0, FORWARD };
    const situation charging = { 0, 1, FORWARD };
    online_formation_effect effect;
    online_formation_effect_get(type, layout, &effect);
    int attack, defence;
    fight(type, layout, moving, &attack, &defence);
    check(attack, effect.attack, "attack on the move", type, layout);
    check(defence, effect.defence, "defence on the move", type, layout);
    fight(type, layout, standing, &attack, &defence);
    check(attack, effect.standing_attack, "attack", type, layout);
    check(defence, effect.standing_defence, "defence", type, layout);
    fight(type, layout, turned, &attack, &defence);
    check(attack, effect.turned_attack, "attack to the side", type, layout);
    check(defence, effect.turned_defence, "defence from the side", type, layout);
    fight(type, layout, charging, &attack, &defence);
    check(attack, effect.attack + effect.charge_bonus, "attack of a charge", type, layout);

    int arrow = figure_properties_for_type(FIGURE_FRIENDLY_ARROW)->missile_attack_value;
    int usual = arrow - effect.missile_defence;
    check(shoot(type, layout, 0), usual < 0 ? 0 : usual, "loss by an arrow on the move", type, layout);
    check(shoot(type, layout, 1), effect.is_shield_wall ? 1 : usual < 0 ? 0 : usual, "loss by an arrow", type, layout);
    check(figure_properties_for_type(type)->missile_defense_value, effect.usual_missile_defence,
        "usual defence from arrows", type, layout);
}

/** @param texts They come one after the other in the file
 *  @return The number that is written after the last one, -1 if it is not there */
static int find_in_source(const char *path, const char *const *texts, int num_texts)
{
    FILE *file = fopen(path, "r");
    char line[300];
    int number = -1;
    while (file && num_texts && fgets(line, sizeof(line), file)) {
        const char *found = strstr(line, *texts);
        if (found) {
            sscanf(found + strlen(*texts), "%d", &number);
            texts++;
            num_texts--;
        }
    }
    if (file) {
        fclose(file);
    }
    return num_texts ? -1 : number;
}

int main(void)
{
    const figure_type troops[] = { FIGURE_FORT_LEGIONARY, FIGURE_FORT_INFANTRY, FIGURE_FORT_MOUNTED, FIGURE_FORT_JAVELIN,
        FIGURE_FORT_ARCHER };
    const int layouts[] = { FORMATION_COLUMN, FORMATION_DOUBLE_LINE_1, FORMATION_DOUBLE_LINE_2, FORMATION_SINGLE_LINE_1,
        FORMATION_SINGLE_LINE_2, FORMATION_MOP_UP };
    for (int i = 0; i < (int) (sizeof(troops) / sizeof(troops[0])); i++) {
        for (int j = 0; j < (int) (sizeof(layouts) / sizeof(layouts[0])); j++) {
            check_formation(troops[i], layouts[j]);
        }
    }
    const char *const morale[] = { "#define WAR_BREAKING_MORALE " };
    check(find_in_source("src/online/war_internal.h", morale, 1), ONLINE_BREAKING_MORALE, "morale at which it breaks", 0, 0);
    online_formation_effect effect;
    online_formation_effect_get(FIGURE_FORT_LEGIONARY, FORMATION_DOUBLE_LINE_1, &effect);
    // he looks for somebody who is nearer than that, and not as far as that
    const char *const range[] = { "soldier_launch_missile(", "FIGURE_FORT_LEGIONARY", " range = " };
    check(find_in_source("src/figuretype/soldier.c", range, 3) - 1, effect.javelin_range, "reach of the javelins",
        FIGURE_FORT_LEGIONARY, FORMATION_DOUBLE_LINE_1);
    printf("%d checks, %d failures\n", num_checks, num_failures);
    return num_failures != 0;
}
