//! What the player is told that still fits in his city is what the city takes in, and asking for it changes nothing.

mod common;

use claudius_sim_sys::map_path;
use common::*;

const IMPORT: u16 = 0x8003;
const IMPORTED: u16 = 0x102;

#[test]
fn what_fits_is_known_before_it_comes() {
    with_city(|sim| {
        sim.new_city(&map_path("land:coast").unwrap(), "", 15).unwrap();
        assert_eq!(sim.room(7), 0, "there are no warehouses");
        system(sim, RAISE_TOWN, &[800, 0, 1, 0, 0]).unwrap();
        for _ in 0..200 {
            sim.before_test_tick(false);
            sim.step();
            poll(sim);
        }
        let mut reference = 0;
        let mut has_been_full = 0;
        // wheat, timber, iron, pottery, and wheat again: food also fits in the granaries
        for resource in [1, 7, 10, 15, 1] {
            loop {
                let (hash, report) = (sim.hash(), sim.hash_report());
                let room = sim.room(resource);
                assert_eq!((sim.hash(), sim.hash_report()), (hash, report), "asking changed something");
                reference += 1;
                system(sim, IMPORT, &[reference, 0, resource, 23, 0]).unwrap();
                let taken = of_kind(&poll(sim), IMPORTED)[0][4];
                assert_eq!(taken, room.min(23), "of the resource {resource}");
                if taken < 23 {
                    assert_eq!(sim.room(resource), 0);
                    has_been_full += 1;
                    break;
                }
            }
            // makes room for the next one
            reference += 1;
            system(sim, 0x8002, &[reference, 0, resource, 60, 0]).unwrap();
            poll(sim);
        }
        assert!(has_been_full == 5 && reference > 15, "{reference}");
        assert_eq!([-1, 0, 64, 5000].map(|resource| sim.room(resource)), [0; 4]);
    });
}
