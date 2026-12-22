//! What can be traded. Copied from `src/game/resource.{h,c}`; a test compares them.

use claudius_protocol::Resource;

pub const DENARII: Resource = 0;

pub struct Good {
    pub id: Resource,
    /// As in the files of the game and in our configuration.
    pub name: &'static str,
    /// What the traders of the original game ask for a load, and what they pay.
    pub price: i32,
    pub price_paid: i32,
    /// Food or raw material: its producer can lose a part of it in a war.
    pub from_land: bool,
}

impl Good {
    /// Never 0.
    pub fn at(&self, percent: i32) -> i32 {
        part(self.price, percent)
    }
}

pub fn part(price: i32, percent: i32) -> i32 {
    (i64::from(price) * i64::from(percent) / 100).clamp(1, i32::MAX.into()) as i32
}

/// Loads of these goods that are worth so many denarii together, each of them the same.
pub fn worth(goods: &[Resource], denarii: i32) -> Vec<(Resource, i32)> {
    let goods: Vec<&Good> = goods.iter().filter_map(|&id| find(id)).collect();
    let each = denarii / goods.len().max(1) as i32;
    goods.iter().map(|good| (good.id, each / good.price)).collect()
}

const fn good(id: Resource, name: &'static str, price: i32, price_paid: i32, from_land: bool) -> Good {
    Good { id, name, price, price_paid, from_land }
}

/// Everything that a warehouse can store. Concrete cannot be stored, denarii and troops are no goods.
pub const GOODS: [Good; 20] = [
    good(1, "wheat", 28, 22, true),
    good(2, "vegetables", 38, 30, true),
    good(3, "fruit", 38, 30, true),
    good(4, "meat", 44, 36, true),
    good(5, "fish", 44, 36, true),
    good(6, "clay", 40, 30, true),
    good(7, "timber", 50, 35, true),
    good(8, "olives", 42, 34, true),
    good(9, "vines", 44, 36, true),
    good(10, "iron", 60, 40, true),
    good(11, "marble", 200, 140, true),
    good(12, "gold", 350, 250, true),
    good(13, "sand", 30, 24, true),
    good(14, "stone", 40, 30, true),
    good(15, "pottery", 180, 140, false),
    good(16, "furniture", 200, 150, false),
    good(17, "oil", 180, 140, false),
    good(18, "wine", 215, 160, false),
    good(19, "weapons", 250, 180, false),
    good(21, "bricks", 200, 150, false),
];

/// `None` if it cannot be traded.
pub fn find(resource: Resource) -> Option<&'static Good> {
    GOODS.iter().find(|good| good.id == resource)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn after<'a>(text: &'a str, start: &str) -> Option<&'a str> {
        text.split_once(start).map(|(_, rest)| rest)
    }

    #[test]
    fn the_engine_has_the_same_goods() {
        let engine = concat!(env!("CARGO_MANIFEST_DIR"), "/../../../src/game/");
        let header = std::fs::read_to_string(format!("{engine}resource.h")).unwrap();
        let source = std::fs::read_to_string(format!("{engine}resource.c")).unwrap();
        let names = after(&header, "RESOURCE_NONE = 0,").and_then(|rest| rest.split("// helper").next()).unwrap();
        let mut names: Vec<&str> = names.split(',').map(str::trim).filter(|name| !name.is_empty()).collect();
        names.insert(0, "RESOURCE_NONE");
        let table = after(&source, "resource_info_defaults[RESOURCE_ALL] = {").unwrap();
        let chains = after(&source, "SUPPLY_CHAIN[RESOURCE_SUPPLY_CHAIN_MAX_SIZE] = {").unwrap();
        let chains = chains.split("};").next().unwrap();

        let mut found = 0;
        for (id, name) in names.iter().enumerate().skip(1) {
            let line = table.lines().find(|line| line.trim_start().starts_with(&format!("[{name}]"))).unwrap();
            let flags = after(line, ".flags = ").and_then(|rest| rest.split(',').next()).unwrap_or_default();
            let is_storable = flags.contains("STORABLE") || flags.contains("INVENTORY");
            let ours = find(id as Resource);
            assert_eq!(ours.is_some(), is_storable, "{name}");
            let Some(ours) = ours else { continue };
            found += 1;
            let xml_name = after(line, ".xml_attr_name = \"").and_then(|rest| rest.split(['"', '|']).next()).unwrap();
            let prices = after(line, ".default_trade_price = {").and_then(|rest| rest.split('}').next()).unwrap();
            let prices: Vec<i32> = prices.split(',').map(|price| price.trim().parse().unwrap()).collect();
            let is_made = chains.contains(&format!(".good = {name} "));
            assert_eq!((ours.name, ours.price, ours.price_paid), (xml_name, prices[0], prices[1]));
            assert_eq!(ours.from_land, !is_made, "{name}");
        }
        assert_eq!(found, GOODS.len());
    }
}
