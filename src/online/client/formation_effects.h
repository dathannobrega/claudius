#ifndef ONLINE_CLIENT_FORMATION_EFFECTS_H
#define ONLINE_CLIENT_FORMATION_EFFECTS_H

/**
 * @file
 * What a formation gives to each kind of soldier, for the player who chooses one.
 *
 * The simulation has these numbers in the middle of the calculation of a blow (figure/combat.c) and of a missile
 * (figuretype/missile.c), and cannot be asked for them. So here is a copy, and test/online/formations_test.c gives the blows
 * and throws the missiles of the simulation to see that it says the truth.
 */

typedef struct {
    int attack;               /**< Points of a blow, whatever the formation */
    int defence;              /**< Points that it takes from the blows of others */
    int standing_attack;      /**< The whole legion stands, and he fights towards where it looks */
    int standing_defence;
    int turned_attack;        /**< The whole legion stands, but he has to turn to another side to fight */
    int turned_defence;
    int charge_bonus;         /**< Points of attack that are added when the legion has marched five tiles or more */
    int missile_defence;      /**< Points that it takes from an arrow or a javelin */
    int usual_missile_defence; /**< The same in the other formations */
    int is_shield_wall;       /**< Standing, each missile does only one point of damage */
    int javelin_range;        /**< Tiles at which they throw javelins only because of this formation, 0 if they do not */
} online_formation_effect;

/** @param figure_type One of the FIGURE_FORT_* @param layout FORMATION_* */
void online_formation_effect_get(int figure_type, int layout, online_formation_effect *effect);

/** @return 1 if such soldiers can ever learn the layout. A column needs a military academy too */
int online_formation_is_for(int figure_type, int layout);

#endif // ONLINE_CLIENT_FORMATION_EFFECTS_H
