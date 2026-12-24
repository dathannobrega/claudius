//! What somebody who commands an army can do in a siege. A plan gives its orders as a person with a mouse does: it looks at the
//! battle every two seconds, and has time for two orders each time. `examples/battles.rs` measures what each one is worth.
#![allow(dead_code)]

use crate::common::*;
use claudius_sim_sys::testkit::Whereabouts;
use claudius_sim_sys::{Sim, SimError, FACTION_ATTACKER, FACTION_CITY};
use std::collections::HashMap;

/// The computer plays as in any other siege, and the others stand in line. What each one does besides that is here.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Plan {
    pub name: &'static str,
    has_commander: bool,
    /// One legion waits behind the line until another one loses its courage.
    has_reserve: bool,
    /// One legion goes round the line and falls on the enemies from behind.
    has_flank: bool,
    /// Who loses his courage, or is alone against several, leaves the fight and comes back later.
    withdraws: bool,
    /// All of them hold their places by themselves, so the commander only says where the line is. When the computer commands this is
    /// what the governor chose for his defence, and means nothing for an attacker.
    holds: bool,
    /// The governor also chose where each one stands in his defence, in one line.
    has_places: bool,
}

const LINE: Plan = Plan {
    name: "formation",
    has_commander: true,
    has_reserve: false,
    has_flank: false,
    withdraws: false,
    holds: false,
    has_places: false,
};
const ABSENT: Plan = Plan { name: "computer", has_commander: false, ..LINE };

const HOLD: i32 = 1;

pub const PLANS: [Plan; 12] = [
    ABSENT,
    LINE,
    Plan { name: "reserve", has_reserve: true, ..LINE },
    Plan { name: "flank", has_flank: true, ..LINE },
    Plan { name: "both", has_reserve: true, has_flank: true, ..LINE },
    Plan { name: "withdraw", withdraws: true, ..LINE },
    Plan { name: "all", has_reserve: true, has_flank: true, withdraws: true, ..LINE },
    Plan { name: "hold", holds: true, ..LINE },
    Plan { name: "hold-flank", holds: true, has_flank: true, ..LINE },
    Plan { name: "absent-hold", holds: true, ..ABSENT },
    Plan { name: "absent-places", has_places: true, ..ABSENT },
    Plan { name: "absent-line", has_places: true, holds: true, ..ABSENT },
];

impl Plan {
    /// Its place in `PLANS`.
    pub fn by_name(name: &str) -> usize {
        PLANS
            .iter()
            .position(|plan| plan.name == name)
            .unwrap_or_else(|| panic!("there is no plan {name:?}: {PLANS:?}"))
    }

    /// The computer that attacks does not ask anybody.
    pub fn only_defends(&self) -> bool {
        !self.has_commander
    }

    pub fn control(&self) -> i32 {
        if self.has_commander {
            HUMAN
        } else {
            AI
        }
    }
}

const TICKS_BETWEEN_LOOKS: u32 = 40;
const ORDERS_PER_LOOK: usize = 2;

/// Tiles between the enemies and an army that marches when it forms up, and when it marches on.
const CONTACT: i32 = 12;
const NO_CONTACT: i32 = 22;
/// Without a fight for so long the line goes on towards the enemies.
const TICKS_TO_GO_ON: u32 = 400;
/// Fewer than these are not a fight: somebody met a wolf, or one of them is late.
const SOLDIERS_IN_FIGHT: i32 = 4;
const WIDTH_OF_LEGION: i32 = 8;
const RESERVE_MORALE: i32 = 60;
/// With this courage a legion leaves the fight, and with this one it is ready for the next. Somebody waits so long for it.
const TIRED_MORALE: i32 = 54;
const RESTED_MORALE: i32 = 65;
const TICKS_TO_REST: u32 = 1500;
const DISTANCE_TO_REST: i32 = 14;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Duty {
    Line,
    Reserve,
    Flank,
}

#[derive(Clone, Copy, Debug)]
struct Post {
    duty: Duty,
    x: i32,
    y: i32,
    layout: i32,
    /// It left its post to attack somebody.
    is_away: bool,
    /// Since when it has been resting, 0 if it is not.
    rests_since: u32,
}

#[derive(Clone, Copy, Debug)]
struct Unit {
    id: i32,
    kind: i32,
    morale: i32,
    layout: i32,
    is_broken: bool,
    at: Whereabouts,
}

impl Unit {
    fn is_ranged(&self) -> bool {
        self.kind == JAVELIN || self.kind == ARCHER
    }

    fn distance(&self, x: i32, y: i32) -> i32 {
        (self.at.x - x).abs().max((self.at.y - y).abs())
    }
}

fn look(sim: &mut Sim, side: u8) -> Vec<Unit> {
    let of_battle = sim.battle_legions(side);
    let legions = sim.legions();
    let mut units = Vec::new();
    for l in of_battle.iter().filter(|l| l.formation_id != 0 && l.alive > 0 && l.is_retreating == 0) {
        let layout =
            legions.iter().find(|other| other.formation_id == l.formation_id).map_or(DOUBLE_LINE, |l| l.layout);
        let at = sim.look_at_legion(l.formation_id);
        if at.alive > 0 {
            let is_broken = l.is_broken != 0;
            units.push(Unit { id: l.formation_id, kind: l.figure_type, morale: l.morale, layout, is_broken, at });
        }
    }
    units
}

fn closest(units: &[Unit], x: i32, y: i32) -> Option<&Unit> {
    units.iter().filter(|unit| !unit.is_broken).min_by_key(|unit| unit.distance(x, y))
}

pub struct Commander {
    side: u8,
    plan: Plan,
    posts: HashMap<i32, Post>,
    /// Since when the line stands without a fight.
    quiet_since: u32,
    orders: usize,
    /// All those that it gave.
    pub given: u32,
}

impl Commander {
    pub fn new(side: u8, plan: Plan) -> Commander {
        Commander { side, plan, posts: HashMap::new(), quiet_since: 0, orders: 0, given: 0 }
    }

    fn give(&mut self, sim: &mut Sim, kind: u16, args: &[i32]) -> Result<(), SimError> {
        let result = send(sim, self.side, kind, args);
        self.given += u32::from(result.is_ok());
        result
    }

    /// Call it before every tick.
    pub fn act(&mut self, sim: &mut Sim, tick: u32) {
        if !self.plan.has_commander && self.side == FACTION_CITY && self.posts.is_empty() {
            return self.leave_instructions(sim);
        }
        if !self.plan.has_commander || !tick.is_multiple_of(TICKS_BETWEEN_LOOKS) {
            return;
        }
        let battle = info(sim);
        if battle.is_fighting == 0 {
            return;
        }
        let is_attacker = self.side == FACTION_ATTACKER;
        let own = look(sim, self.side);
        let enemies = look(sim, if is_attacker { FACTION_CITY } else { FACTION_ATTACKER });
        self.orders = if battle.truce_ticks_left > 0 { usize::MAX } else { ORDERS_PER_LOOK };
        if own.iter().all(|unit| unit.is_broken) {
            return;
        }
        if is_attacker {
            if battle.truce_ticks_left > 0 {
                return self.march(sim);
            }
            let distance = own.iter().filter(|unit| !unit.is_broken);
            let distance =
                distance.filter_map(|u| closest(&enemies, u.at.x, u.at.y).map(|e| e.distance(u.at.x, u.at.y)));
            let distance = distance.min().unwrap_or(i32::MAX);
            if distance > if self.posts.is_empty() { CONTACT } else { NO_CONTACT } {
                return self.march(sim);
            }
        }
        if self.posts.is_empty() {
            let place = if is_attacker { None } else { Some((battle.objective_x + 1, battle.objective_y + 1)) };
            self.form_up(sim, &own, &enemies, place, tick);
        }
        self.command(sim, &own, &enemies, tick);
    }

    /// What a governor who will not be there has chosen before.
    fn leave_instructions(&mut self, sim: &mut Sim) {
        if !self.plan.holds && !self.plan.has_places {
            return;
        }
        let battle = info(sim);
        let (own, enemies) = (look(sim, self.side), look(sim, FACTION_ATTACKER));
        if battle.is_fighting != 0 && !enemies.is_empty() {
            self.form_up(sim, &own, &enemies, Some((battle.objective_x + 1, battle.objective_y + 1)), 0);
        }
    }

    /// The computer leads the army to the enemies: how it marches is not what these plans are about.
    fn march(&mut self, sim: &mut Sim) {
        self.posts.clear();
        if info(sim).attacker_control != AI {
            system(sim, CONTROL, &[self.side.into(), AI]).expect("control");
        }
    }

    /// All of them side by side in front of the enemies, those who throw behind the others.
    fn form_up(&mut self, sim: &mut Sim, own: &[Unit], enemies: &[Unit], place: Option<(i32, i32)>, tick: u32) {
        if self.side == FACTION_ATTACKER {
            system(sim, CONTROL, &[self.side.into(), HUMAN]).expect("control");
        }
        self.orders = usize::MAX;
        self.quiet_since = tick;
        self.posts.clear();
        let ready: Vec<&Unit> = own.iter().filter(|unit| !unit.is_broken).collect();
        let count = ready.len() as i32;
        let middle =
            (ready.iter().map(|u| u.at.x).sum::<i32>() / count, ready.iter().map(|u| u.at.y).sum::<i32>() / count);
        let (x, y) = place.unwrap_or(middle);
        let Some(enemy) = closest(enemies, x, y) else { return };
        let (dx, dy) = (enemy.at.x - x, enemy.at.y - y);
        // where they look, and where the line goes
        let is_wide = dx.abs() < dy.abs();
        let front = if is_wide { (0, dy.signum()) } else { (dx.signum(), 0) };
        let mut melee: Vec<&Unit> = ready.iter().copied().filter(|unit| !unit.is_ranged()).collect();
        melee.sort_by_key(|unit| (unit.kind != LEGIONARY, unit.kind == MOUNTED, unit.id));
        let mut duties = Vec::new();
        if self.plan.has_flank && melee.len() > 1 {
            duties.push((melee.pop().expect("a legion"), Duty::Flank));
        }
        if self.plan.has_reserve && melee.len() > 1 {
            duties.push((melee.pop().expect("a legion"), Duty::Reserve));
        }
        duties.extend(melee.into_iter().map(|unit| (unit, Duty::Line)));
        duties.extend(ready.iter().copied().filter(|unit| unit.is_ranged()).map(|unit| (unit, Duty::Line)));
        let mut places = [0; 2];
        for (unit, duty) in duties {
            let is_ranged = unit.is_ranged();
            let index = &mut places[usize::from(is_ranged || duty != Duty::Line)];
            let aside = (*index + 1) / 2 * WIDTH_OF_LEGION * if *index % 2 == 0 { 1 } else { -1 };
            *index += 1;
            let behind = if duty == Duty::Line { 4 * i32::from(is_ranged) } else { 8 };
            let layout = match (is_ranged, is_wide) {
                (false, true) => 1,
                (false, false) => 2,
                (true, true) => 3,
                (true, false) => 4,
            };
            let (x, y) = if is_wide { (x + aside, y - front.1 * behind) } else { (x - front.0 * behind, y + aside) };
            let place = if self.plan.has_commander {
                self.order_place(sim, x, y, |[x, y]| (MOVE, vec![unit.id, x, y]))
            } else if self.plan.has_places {
                self.order_place(sim, x, y, |[x, y]| (RALLY, vec![unit.id, x, y, layout]))
            } else {
                Some((x, y))
            };
            if self.plan.holds && duty != Duty::Flank {
                self.give(sim, STANCE, &[unit.id, HOLD]).expect("a stance");
            }
            if let Some((x, y)) = place {
                if self.plan.has_commander {
                    self.order_layout(sim, unit.id, layout);
                }
                self.posts.insert(unit.id, Post { duty, x, y, layout, is_away: false, rests_since: 0 });
            }
        }
        self.orders = 0;
    }

    fn order_move(&mut self, sim: &mut Sim, id: i32, x: i32, y: i32) -> Option<(i32, i32)> {
        self.order_place(sim, x, y, |[x, y]| (MOVE, vec![id, x, y]))
    }

    /// The same order with the closest place where they can go.
    fn order_place(
        &mut self,
        sim: &mut Sim,
        x: i32,
        y: i32,
        order: impl Fn([i32; 2]) -> (u16, Vec<i32>),
    ) -> Option<(i32, i32)> {
        for radius in 0..7i32 {
            for dy in -radius..=radius {
                for dx in -radius..=radius {
                    let (kind, args) = order([x + dx, y + dy]);
                    if dx.abs().max(dy.abs()) == radius && self.give(sim, kind, &args).is_ok() {
                        self.orders = self.orders.saturating_sub(1);
                        return Some((x + dx, y + dy));
                    }
                }
            }
        }
        None
    }

    fn order_layout(&mut self, sim: &mut Sim, id: i32, layout: i32) {
        // a legion that broke in this moment does not obey
        let _ = self.give(sim, LAYOUT, &[id, layout]);
    }

    fn attack(&mut self, sim: &mut Sim, unit: &Unit) {
        self.orders = self.orders.saturating_sub(1);
        self.order_layout(sim, unit.id, MOP_UP);
        if let Some(post) = self.posts.get_mut(&unit.id) {
            post.is_away = true;
        }
    }

    fn has_to_withdraw(&self, own: &[Unit], enemies: &[Unit], unit: &Unit) -> bool {
        let near = |units: &[Unit], distance: i32| {
            let is_near = |other: &&Unit| !other.is_broken && other.distance(unit.at.x, unit.at.y) <= distance;
            units.iter().filter(is_near).count()
        };
        let friends = own.iter().filter(|friend| friend.id != unit.id && !friend.is_broken).count();
        friends > 0 && (unit.morale <= TIRED_MORALE || (near(enemies, 6) > 1 && near(own, 10) < 2))
    }

    /// To where the enemies are the furthest.
    fn withdraw(&mut self, sim: &mut Sim, enemies: &[Unit], unit: &Unit, tick: u32) {
        let mut places: Vec<(i32, i32)> = Vec::new();
        for (dx, dy) in [(1, 0), (1, 1), (0, 1), (-1, 1), (-1, 0), (-1, -1), (0, -1), (1, -1)] {
            places.push((unit.at.x + dx * DISTANCE_TO_REST, unit.at.y + dy * DISTANCE_TO_REST));
        }
        places.sort_by_key(|&(x, y)| -closest(enemies, x, y).map_or(0, |enemy| enemy.distance(x, y)));
        for (x, y) in places {
            if self.give(sim, WITHDRAW, &[unit.id, x, y]).is_ok() {
                self.orders = self.orders.saturating_sub(1);
                self.posts.get_mut(&unit.id).expect("a post").rests_since = tick;
                return;
            }
        }
    }

    fn command(&mut self, sim: &mut Sim, own: &[Unit], enemies: &[Unit], tick: u32) {
        if own.iter().map(|unit| unit.at.fighting).sum::<i32>() >= SOLDIERS_IN_FIGHT {
            self.quiet_since = tick;
        } else if tick - self.quiet_since > TICKS_TO_GO_ON && self.side == FACTION_ATTACKER {
            let middle = own.iter().find(|unit| !unit.is_broken).expect("a legion that obeys");
            if let Some(enemy) = closest(enemies, middle.at.x, middle.at.y) {
                return self.form_up(sim, own, enemies, Some((enemy.at.x, enemy.at.y)), tick);
            }
        }
        for unit in own.iter().filter(|unit| !unit.is_broken) {
            if self.orders == 0 {
                return;
            }
            let Some(&post) = self.posts.get(&unit.id) else { continue };
            if self.plan.holds && post.duty != Duty::Flank {
                continue;
            }
            let enemy = closest(enemies, unit.at.x, unit.at.y).copied();
            let distance = enemy.map_or(i32::MAX, |enemy| enemy.distance(unit.at.x, unit.at.y));
            if post.rests_since > 0 {
                if unit.morale >= RESTED_MORALE || distance <= 5 || tick - post.rests_since > TICKS_TO_REST {
                    self.order_move(sim, unit.id, post.x, post.y);
                    self.order_layout(sim, unit.id, post.layout);
                    self.posts.insert(unit.id, Post { is_away: false, rests_since: 0, ..post });
                }
                continue;
            }
            if self.plan.withdraws && unit.at.fighting > 0 && self.has_to_withdraw(own, enemies, unit) {
                self.withdraw(sim, enemies, unit, tick);
                continue;
            }
            if post.is_away {
                // done, back to its place
                if distance > 14 || (unit.at.fighting == 0 && unit.distance(post.x, post.y) > 25) {
                    self.order_move(sim, unit.id, post.x, post.y);
                    self.order_layout(sim, unit.id, post.layout);
                    self.posts.insert(unit.id, Post { is_away: false, ..post });
                }
                continue;
            }
            if unit.at.fighting > 0 || unit.is_ranged() {
                continue;
            }
            let has_to_go = match post.duty {
                // nobody stands still under the missiles of somebody who is alone
                Duty::Line => {
                    let is_annoyed = enemy.is_some_and(|enemy| enemy.is_ranged()) && distance <= 13;
                    let close = |e: &&Unit| !e.is_broken && !e.is_ranged() && e.distance(unit.at.x, unit.at.y) <= 14;
                    is_annoyed && enemies.iter().filter(close).count() == 0
                }
                Duty::Reserve => {
                    let needs_help = |friend: &&Unit| friend.id != unit.id && friend.morale < RESERVE_MORALE;
                    distance <= 8 || (own.iter().any(|friend| needs_help(&friend)) && distance <= 18)
                }
                Duty::Flank => distance <= 5,
            };
            if has_to_go {
                self.attack(sim, unit);
                continue;
            }
            if post.duty == Duty::Flank {
                // whoever fights against the line has his back to somewhere
                let engaged = own.iter().filter(|friend| friend.id != unit.id && friend.at.fighting >= 3);
                let engaged = engaged.min_by_key(|friend| friend.distance(unit.at.x, unit.at.y));
                let Some((friend, target)) =
                    engaged.and_then(|friend| Some((friend, *closest(enemies, friend.at.x, friend.at.y)?)))
                else {
                    continue;
                };
                let (dx, dy) = ((target.at.x - friend.at.x).signum(), (target.at.y - friend.at.y).signum());
                let (x, y) = (target.at.x + dx * 6, target.at.y + dy * 6);
                if unit.distance(x, y) <= 4 {
                    self.attack(sim, unit);
                } else if unit.distance(target.at.x, target.at.y) < 30 {
                    let standard =
                        sim.legions().iter().find(|l| l.formation_id == unit.id).map_or((0, 0), |l| (l.x, l.y));
                    if (standard.0 - x).abs().max((standard.1 - y).abs()) > 4 {
                        self.order_move(sim, unit.id, x, y);
                    }
                }
            }
        }
    }
}
