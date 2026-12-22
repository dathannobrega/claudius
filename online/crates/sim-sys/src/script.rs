//! Cities from a text file: one command per line, `tick type arg arg...`, applied before that tick runs.
//!
//! ```text
//! # comment
//! 1    CONSTRUCT ROAD 40 50 60 50
//! 1    CONSTRUCT FORT_LEGIONARIES 40 51 40 51 0 0 1 0
//! 200  TAX_RATE 9 0
//! 200  STORAGE_RESOURCE 0 @44,51 WHEAT 2 -1
//! ```
//!
//! The type is a name of [`commands::ALL`](crate::commands::ALL) or a number. An argument is a number (also `0x1f`), a
//! tile `@x,y` (its grid offset), a building or a resource: the name in the C enum without `BUILDING_` or `RESOURCE_`,
//! or with it if both have the name. In CONSTRUCT the arguments after the tiles may be left out.

use crate::commands::{self, command};
use crate::inspect::Map;
use crate::RawInput;
use std::collections::HashMap;

const BUILDING_TYPES: &str = include_str!("../../../../src/building/type.h");
const RESOURCES: &str = include_str!("../../../../src/game/resource.h");
const CONSTRUCT_DEFAULTS: [i32; 4] = [0, 0, 1, 0];

/// The values of the enums of the engine by name.
pub struct Symbols(HashMap<String, i32>);

impl Default for Symbols {
    fn default() -> Self {
        let mut symbols = HashMap::new();
        // the resources go last: RESOURCE_WINE is more useful than a building of this name would be
        for (source, prefix) in [(BUILDING_TYPES, "BUILDING_"), (RESOURCES, "RESOURCE_")] {
            for (name, value) in parse_enum(source, prefix) {
                symbols.insert(name[prefix.len()..].to_string(), value);
                symbols.insert(name, value);
            }
        }
        Symbols(symbols)
    }
}

impl Symbols {
    pub fn get(&self, name: &str) -> Option<i32> {
        self.0.get(name).copied()
    }

    /// Panics if the engine has no such building or resource.
    pub fn id(&self, name: &str) -> i32 {
        self.get(name).unwrap_or_else(|| panic!("unknown name {name}"))
    }

    /// Name and type of everything that may be a building, in the order of the types.
    pub fn buildings(&self) -> Vec<(String, i32)> {
        let mut types = parse_enum(BUILDING_TYPES, "BUILDING_");
        types.retain(|(name, kind)| {
            *kind > 0 && !["BUILDING_CLEAR_LAND", "BUILDING_REPAIR_LAND", "BUILDING_TYPE_MAX"].contains(&name.as_str())
        });
        types.sort_by_key(|(_, kind)| *kind);
        types.dedup_by_key(|(_, kind)| *kind);
        types
    }
}

/// The enumerators that start with `prefix` in a C header.
pub fn parse_enum(source: &str, prefix: &str) -> Vec<(String, i32)> {
    let mut found: Vec<(String, i32)> = Vec::new();
    let mut next = 0;
    let mut in_comment = false;
    let mut code = String::new();
    for line in source.lines() {
        let line = line.split("//").next().unwrap_or("");
        for part in line.split_inclusive("*/") {
            if in_comment {
                in_comment = !part.ends_with("*/");
            } else if let Some((before, comment)) = part.split_once("/*") {
                code.push_str(before);
                in_comment = !comment.ends_with("*/");
            } else {
                code.push_str(part);
            }
        }
        code.push('\n');
    }
    for block in code.split("enum").skip(1) {
        let Some(body) = block.split_once('{').and_then(|(_, rest)| rest.split_once('}')).map(|(body, _)| body) else {
            continue;
        };
        for item in body.split(',').map(str::trim).filter(|item| !item.is_empty()) {
            let (name, value) = item.split_once('=').map_or((item, None), |(name, value)| (name.trim(), Some(value)));
            if let Some(value) = value.and_then(|v| evaluate(v, &found)) {
                next = value;
            } else if value.is_some() {
                continue;
            }
            found.push((name.to_string(), next));
            next += 1;
        }
        next = 0;
    }
    found.retain(|(name, _)| name.starts_with(prefix));
    found
}

fn evaluate(expression: &str, known: &[(String, i32)]) -> Option<i32> {
    expression.split('+').map(str::trim).try_fold(0, |sum, term| {
        parse_number(term).or_else(|| known.iter().rev().find(|(name, _)| name == term).map(|k| k.1)).map(|v| sum + v)
    })
}

fn parse_number(text: &str) -> Option<i32> {
    match text.strip_prefix("0x") {
        Some(hex) => i32::from_str_radix(hex, 16).ok(),
        None => text.parse().ok(),
    }
}

/// The commands of a script with the tick that they go before, in the order of the file.
pub fn parse(text: &str, map: &Map) -> Result<Vec<(u32, RawInput)>, String> {
    let symbols = Symbols::default();
    let mut script = Vec::new();
    for (number, line) in text.lines().enumerate() {
        let words: Vec<&str> = line.split('#').next().unwrap_or("").split_whitespace().collect();
        if words.is_empty() {
            continue;
        }
        let parsed = parse_line(&words, map, &symbols).map_err(|e| format!("line {}: {e}", number + 1))?;
        if script.last().is_some_and(|(tick, _)| *tick > parsed.0) {
            return Err(format!("line {}: the ticks must not go back", number + 1));
        }
        script.push(parsed);
    }
    Ok(script)
}

fn parse_line(words: &[&str], map: &Map, symbols: &Symbols) -> Result<(u32, RawInput), String> {
    let [tick, kind, args @ ..] = words else {
        return Err("tick and type expected".into());
    };
    let tick = tick.parse().map_err(|_| format!("bad tick {tick}"))?;
    let kind = commands::ALL
        .iter()
        .find(|(name, _)| name == kind)
        .map(|c| c.1)
        .or_else(|| parse_number(kind).and_then(|n| u16::try_from(n).ok()))
        .ok_or_else(|| format!("unknown command {kind}"))?;
    let mut values = Vec::new();
    for arg in args {
        let value = if let Some((x, y)) = arg.strip_prefix('@').and_then(|tile| tile.split_once(',')) {
            x.parse().ok().zip(y.parse().ok()).map(|(x, y)| map.grid_offset(x, y))
        } else {
            parse_number(arg).or_else(|| symbols.get(arg))
        };
        values.push(value.ok_or_else(|| format!("bad argument {arg}"))?);
    }
    if kind == commands::CONSTRUCT && (5..9).contains(&values.len()) {
        values.extend_from_slice(&CONSTRUCT_DEFAULTS[values.len() - 5..]);
    }
    if values.len() > crate::MAX_ARGS {
        return Err("too many arguments".into());
    }
    Ok((tick, command(kind, &values)))
}

#[cfg(test)]
mod tests {
    use super::*;

    const MAP: Map = Map { width: 100, height: 100, start_offset: 5000, entry_x: 0, entry_y: 0, exit_x: 0, exit_y: 0 };

    #[test]
    fn enums_of_the_engine() {
        let symbols = Symbols::default();
        assert_eq!(symbols.id("ROAD"), 5);
        assert_eq!(symbols.id("BUILDING_HOUSE_SMALL_TENT"), 10);
        assert_eq!(symbols.id("WHEAT"), 1);
        assert_eq!(symbols.id("BRICKS"), 21);
        assert_eq!(symbols.id("RESOURCE_MAX"), 22);
    }

    #[test]
    fn lines() {
        let script = parse("# roads\n\n3 CONSTRUCT ROAD 1 2 3 4 # a road\n9 0x200 @2,1 -1\n", &MAP).expect("script");
        assert_eq!(script[0], (3, command(commands::CONSTRUCT, &[5, 1, 2, 3, 4, 0, 0, 1, 0])));
        assert_eq!(script[1], (9, command(commands::TAX_RATE, &[5000 + 162 + 2, -1])));
    }

    #[test]
    fn mistakes() {
        for text in ["1", "x TAX_RATE 1 0", "1 NOTHING 1", "1 TAX_RATE nine 0", "5 TAX_RATE 1 0\n4 TAX_RATE 1 0"] {
            assert!(parse(text, &MAP).is_err(), "{text}");
        }
        assert!(parse(&format!("1 TAX_RATE {}", "1 ".repeat(17)), &MAP).is_err());
    }
}
