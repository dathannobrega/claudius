//! Windows that the server describes, so that a new one does not need a new game. See "Panels" in docs/online/ARCHITECTURE.md.
//!
//! A panel is data from a closed set: what the game does not know can not be in it, and nothing in it is code, an address or a file.
//! It is the only place where the server sends sentences instead of codes, and it sends them in every language of the game.
//!
//! [`Panel::check`] is the same on both sides: the server does not start with a bad panel, and the game does not trust the server.

use crate::codec::{Limits, Validate};
use crate::{Resource, MAX_RESOURCES};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::collections::BTreeSet;

pub const MAX_PANELS: usize = 8;
pub const MAX_PANEL_PARTS: usize = 16;
pub const MAX_PANEL_NUMBERS: usize = 4;
pub const MAX_PANEL_BUTTONS: usize = 3;
/// Of a name, that nobody reads: small letters, digits, `-` and `_`.
pub const MAX_PANEL_NAME: usize = 32;
/// In letters, not in bytes.
pub const MAX_PANEL_TITLE: usize = 40;
pub const MAX_PANEL_PARAGRAPH: usize = 400;
pub const MAX_PANEL_LINE: usize = 44;
pub const MAX_PANEL_VALUE: usize = 20;
pub const MAX_PANEL_LABEL: usize = 32;
/// Why a button is off.
pub const MAX_PANEL_REASON: usize = 120;
/// Of what the player can choose.
pub const MAX_PANEL_NUMBER: i32 = 1_000_000;
/// In bytes, when it travels.
pub const MAX_PANEL_SIZE: usize = 16 * 1024;

/// The same text in each language of the game.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Words {
    pub en: String,
    pub es: String,
    pub pt: String,
}

/// From top to bottom. The game decides where each thing goes, and divides into pages what does not fit in the screen.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Panel {
    /// Never seen by the player. Another panel with the same name takes its place.
    pub name: String,
    pub title: Words,
    pub parts: Vec<PanelPart>,
    /// The game adds one that closes the window if there is none.
    pub buttons: Vec<PanelButton>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum PanelPart {
    Paragraph {
        text: Words,
    },
    /// Beside the picture of a product that the game has. 0: denarii.
    Product {
        resource: Resource,
        text: Words,
    },
    Bar {
        text: Words,
        percent: u8,
    },
    /// A line of a list: the value is at the right.
    Row {
        text: Words,
        value: Words,
    },
    /// Something to choose, with `-` and `+`. It goes to the server with the button that is pressed.
    Number {
        name: String,
        text: Words,
        min: i32,
        max: i32,
        step: i32,
        start: i32,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PanelButton {
    pub name: String,
    pub text: Words,
    pub act: PanelAct,
    /// If it can not be pressed, what the player reads instead.
    pub why_not: Option<Words>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum PanelAct {
    Close,
    /// Something that the game already has.
    Open(PanelScreen),
    /// The server knows what it does, and the game does not have to.
    Ask,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum PanelScreen {
    Map,
    Market,
    /// What Rome asks for.
    Requests,
    GreatWork,
    Diplomacy,
    Defence,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum PanelRequest {
    /// A button that says [`PanelAct::Ask`]. The server looks at everything again: the panel may be another one by now.
    Press { panel: String, button: String, numbers: Vec<PanelNumber> },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PanelNumber {
    pub name: String,
    pub value: i32,
}

impl Validate for PanelRequest {
    fn validate(&self, limits: &mut Limits) {
        let PanelRequest::Press { panel, button, numbers } = self;
        limits.at_most(numbers.len(), MAX_PANEL_NUMBERS);
        for name in [panel, button].into_iter().chain(numbers.iter().map(|number| &number.name)) {
            limits.at_most(name.len(), MAX_PANEL_NAME);
        }
    }
}

/// A panel on its way. For the message that has it, it is a list of bytes: whatever is wrong inside, the message can still be read,
/// and only this panel is lost.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SealedPanel(Vec<u8>);

impl Serialize for SealedPanel {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        // postcard is not for people. `Dialect` is not either, but it wants to know what is in it
        match self.open() {
            Ok(panel) if serializer.is_human_readable() => panel.serialize(serializer),
            _ => self.0.serialize(serializer),
        }
    }
}

impl<'de> Deserialize<'de> for SealedPanel {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Vec::deserialize(deserializer).map(SealedPanel)
    }
}

impl SealedPanel {
    /// Fails, with what has to be corrected, if the games would ignore it.
    pub fn new(panel: &Panel) -> Result<Self, String> {
        panel.check()?;
        let bytes = postcard::to_stdvec(panel).map_err(|error| error.to_string())?;
        if bytes.len() > MAX_PANEL_SIZE {
            return Err(format!("all its texts together take {} bytes, and {MAX_PANEL_SIZE} is the most", bytes.len()));
        }
        Ok(SealedPanel(bytes))
    }

    /// Whatever arrives, as it is: for the tests of the other side.
    pub fn from_bytes(bytes: Vec<u8>) -> Self {
        SealedPanel(bytes)
    }

    pub fn bytes(&self) -> &[u8] {
        &self.0
    }

    pub fn open(&self) -> Result<Panel, String> {
        if self.0.len() > MAX_PANEL_SIZE {
            return Err(format!("{} bytes, and {MAX_PANEL_SIZE} is the most", self.0.len()));
        }
        // something that this version does not know is an error here too
        let (panel, rest): (Panel, _) = postcard::take_from_bytes(&self.0).map_err(|error| error.to_string())?;
        if !rest.is_empty() {
            return Err(format!("{} bytes are left over", rest.len()));
        }
        panel.check().map_err(|fault| format!("`{}`: {fault}", shown(&panel.name)))?;
        Ok(panel)
    }
}

impl Words {
    /// With the name of each language, for whoever reads what is wrong.
    pub fn all(&self) -> [(&'static str, &str); 3] {
        [("en", &self.en), ("es", &self.es), ("pt", &self.pt)]
    }

    fn check(&self, what: &str, most: usize) -> Result<(), String> {
        self.all().into_iter().try_for_each(|(language, text)| {
            check_text(text, most).map_err(|fault| format!("{what}, in `{language}`: {fault}"))
        })
    }
}

impl Panel {
    /// What has to be corrected, in English: nobody but the owner of a server reads it.
    pub fn check(&self) -> Result<(), String> {
        check_name(&self.name)?;
        self.title.check("the title", MAX_PANEL_TITLE)?;
        check_count("parts", self.parts.len(), 1, MAX_PANEL_PARTS)?;
        check_count("buttons", self.buttons.len(), 0, MAX_PANEL_BUTTONS)?;
        for (index, part) in self.parts.iter().enumerate() {
            part.check().map_err(|fault| format!("part {}: {fault}", index + 1))?;
        }
        let numbers: Vec<_> = self.numbers().collect();
        check_count("numbers", numbers.len(), 0, MAX_PANEL_NUMBERS)?;
        check_all_different("numbers", numbers.into_iter())?;
        for (index, button) in self.buttons.iter().enumerate() {
            button.check().map_err(|fault| format!("button {}: {fault}", index + 1))?;
        }
        check_all_different("buttons", self.buttons.iter().map(|button| &button.name[..]))
    }

    /// The names of what the player can choose.
    pub fn numbers(&self) -> impl Iterator<Item = &str> {
        self.parts.iter().filter_map(|part| match part {
            PanelPart::Number { name, .. } => Some(&name[..]),
            _ => None,
        })
    }
}

impl PanelPart {
    fn check(&self) -> Result<(), String> {
        match self {
            PanelPart::Paragraph { text } => text.check("the text", MAX_PANEL_PARAGRAPH),
            PanelPart::Product { resource, text } => {
                if usize::from(*resource) >= MAX_RESOURCES {
                    return Err(format!("there is no product {resource}"));
                }
                text.check("the text", MAX_PANEL_LINE)
            }
            PanelPart::Bar { text, percent } => {
                if *percent > 100 {
                    return Err(format!("a bar goes from 0 to 100, and not to {percent}"));
                }
                text.check("the text", MAX_PANEL_LINE)
            }
            PanelPart::Row { text, value } => {
                text.check("the text", MAX_PANEL_LINE)?;
                value.check("the value", MAX_PANEL_VALUE)
            }
            PanelPart::Number { name, text, .. } => {
                check_name(name)?;
                text.check("the text", MAX_PANEL_LINE)?;
                self.check_range()
            }
        }
    }

    fn check_range(&self) -> Result<(), String> {
        let PanelPart::Number { min, max, step, start, .. } = *self else { return Ok(()) };
        if min < 0 || max > MAX_PANEL_NUMBER || min > max {
            return Err(format!("from {min} to {max} is not a range between 0 and {MAX_PANEL_NUMBER}"));
        }
        if step < 1 || (max - min) % step != 0 {
            return Err(format!("nobody gets from {min} to exactly {max} in steps of {step}"));
        }
        if !self.takes(start) {
            return Err(format!("it starts at {start}, that can not be chosen"));
        }
        Ok(())
    }

    /// Whether the player can choose this value.
    pub fn takes(&self, value: i32) -> bool {
        match *self {
            PanelPart::Number { min, max, step, .. } => {
                (min..=max).contains(&value) && step > 0 && (value - min) % step == 0
            }
            _ => false,
        }
    }
}

impl PanelButton {
    fn check(&self) -> Result<(), String> {
        check_name(&self.name)?;
        self.text.check("the text", MAX_PANEL_LABEL)?;
        match &self.why_not {
            Some(why_not) => why_not.check("why it is off", MAX_PANEL_REASON),
            None => Ok(()),
        }
    }
}

fn check_count(what: &str, count: usize, least: usize, most: usize) -> Result<(), String> {
    if (least..=most).contains(&count) {
        return Ok(());
    }
    Err(format!("it has {count} {what}, and it can have from {least} to {most}"))
}

fn check_all_different<'a>(what: &str, mut names: impl Iterator<Item = &'a str>) -> Result<(), String> {
    let mut seen = BTreeSet::new();
    match names.find(|name| !seen.insert(*name)) {
        Some(name) => Err(format!("two {what} are called `{name}`")),
        None => Ok(()),
    }
}

fn check_name(name: &str) -> Result<(), String> {
    let is_good = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_';
    if (1..=MAX_PANEL_NAME).contains(&name.len()) && name.chars().all(is_good) {
        return Ok(());
    }
    Err(format!("`{}` is not a name: 1 to {MAX_PANEL_NAME} small letters, digits, `-` and `_`", shown(name)))
}

/// What the letters of the game have, without the signs that addresses, paths and programs are made of.
fn is_letter(c: char) -> bool {
    let is_latin = ('À'..='ÿ').contains(&c) && !matches!(c, 'Ð' | '×' | 'Þ' | 'ð' | '÷' | 'þ');
    c.is_ascii_alphanumeric() || is_latin || matches!(c, 'Œ' | 'œ') || " .,;:!?'\"()-+%¡¿°".contains(c)
}

fn check_text(text: &str, most: usize) -> Result<(), String> {
    if text.trim() != text || text.is_empty() {
        return Err("it is empty, or has spaces around it".into());
    }
    if let Some(c) = text.chars().find(|c| !is_letter(*c)) {
        return Err(format!("the game does not write {c:?}. Letters, digits and . , ; : ! ? ' \" ( ) - + % are fine"));
    }
    let count = text.chars().count();
    if count > most {
        return Err(format!("it has {count} letters, and {most} is the most here"));
    }
    // "claudius.example": somebody would type it, and the server is not trusted with that
    let letters: Vec<char> = text.chars().collect();
    let is_address = |three: &[char]| three[0].is_alphanumeric() && three[1] == '.' && three[2].is_alphabetic();
    if letters.windows(3).any(is_address) {
        return Err("a point in the middle of a word looks like an address".into());
    }
    Ok(())
}

/// Of a name that may be anything.
fn shown(name: &str) -> String {
    name.chars().filter(|c| !c.is_control()).take(MAX_PANEL_NAME).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{decode, encode, Dialect, ServerMessage, WorldUpdate, PROTOCOL_VERSION};

    fn words(text: &str) -> Words {
        Words { en: text.into(), es: text.into(), pt: text.into() }
    }

    fn number(min: i32, max: i32, step: i32, start: i32) -> PanelPart {
        PanelPart::Number { name: "loads".into(), text: words("Loads"), min, max, step, start }
    }

    fn button(name: &str, act: PanelAct) -> PanelButton {
        PanelButton { name: name.into(), text: words("Good"), act, why_not: None }
    }

    /// One of everything.
    fn panel() -> Panel {
        Panel {
            name: "notice".into(),
            title: Words { en: "News".into(), es: "¿Qué hay de nuevo?".into(), pt: "Recado: atenção!".into() },
            parts: vec![
                PanelPart::Paragraph { text: words("It rains.") },
                PanelPart::Product { resource: 7, text: words("Timber") },
                PanelPart::Bar { text: words("How far"), percent: 40 },
                PanelPart::Row { text: words("Prize"), value: words("1.500 Dn") },
                number(5, 50, 5, 10),
            ],
            buttons: vec![
                button("give", PanelAct::Ask),
                button("market", PanelAct::Open(PanelScreen::Market)),
                PanelButton { why_not: Some(words("Not today.")), ..button("close", PanelAct::Close) },
            ],
        }
    }

    fn fault(change: impl FnOnce(&mut Panel)) -> String {
        let mut panel = panel();
        change(&mut panel);
        SealedPanel::new(&panel).unwrap_err()
    }

    #[test]
    fn arrives_as_it_left() {
        let sealed = SealedPanel::new(&panel()).unwrap();
        assert_eq!(sealed.open().unwrap(), panel());
        let message = ServerMessage::World(vec![WorldUpdate::Panel(sealed)]);
        assert_eq!(decode::<ServerMessage>(&encode(&message)).unwrap(), message);
    }

    #[test]
    fn whatever_is_inside_the_message_can_be_read() {
        let good = SealedPanel::new(&panel()).unwrap();
        for length in 0..good.bytes().len() {
            let cut = SealedPanel::from_bytes(good.bytes()[..length].to_vec());
            assert!(cut.open().is_err(), "{length} bytes of it are not a panel");
            let message = ServerMessage::World(vec![WorldUpdate::Panel(cut), WorldUpdate::SyncDone]);
            assert_eq!(decode::<ServerMessage>(&encode(&message)).unwrap(), message);
        }
        // whatever is changed is refused or is a panel that the game can show, and nothing panics
        for index in 0..good.bytes().len() {
            for value in [0, 1, 5, 127, 128, 255] {
                let mut bytes = good.bytes().to_vec();
                bytes[index] = value;
                if let Ok(panel) = SealedPanel::from_bytes(bytes).open() {
                    panel.check().unwrap();
                }
            }
        }
        assert!(SealedPanel::from_bytes(vec![0; MAX_PANEL_SIZE + 1]).open().is_err());
    }

    /// The part is one that this version does not have yet.
    #[test]
    fn an_unknown_part_spoils_only_its_panel() {
        let only = Panel { parts: vec![PanelPart::Bar { text: words("a"), percent: 1 }], ..panel() };
        let mut bytes = SealedPanel::new(&only).unwrap().bytes().to_vec();
        let part = [2, 1, b'a', 1, b'a', 1, b'a', 1];
        let place = bytes.windows(part.len()).position(|window| window == part).unwrap();
        bytes[place] = 99;
        assert!(SealedPanel::from_bytes(bytes).open().is_err());
    }

    #[test]
    fn says_what_has_to_be_corrected() {
        let paragraph = |text: &str| fault(|panel| panel.parts[0] = PanelPart::Paragraph { text: words(text) });
        assert_eq!(paragraph(""), "part 1: the text, in `en`: it is empty, or has spaces around it");
        assert!(paragraph(&"a".repeat(MAX_PANEL_PARAGRAPH + 1)).contains("401 letters"));
        for bad in ["http://a", "a\\b", "<b>", "a\nb", "a_b", "{1:a|b}", "日", "me@home", "\u{202e}x", "a’b", "×"] {
            assert!(paragraph(bad).contains("the game does not write"), "{bad}");
        }
        for bad in ["www.example", "go to claudius.example now", "a.b"] {
            assert!(paragraph(bad).contains("looks like an address"), "{bad}");
        }
        let part = |part: PanelPart| fault(|panel| panel.parts[4] = part);
        assert!(part(number(1, 10, 2, 1)).contains("steps of 2"));
        assert!(part(number(1, 10, 0, 1)).contains("steps of 0"));
        assert!(part(number(10, 1, 1, 1)).contains("not a range"));
        assert!(part(number(-1, 1, 1, 1)).contains("not a range"));
        assert!(part(number(i32::MIN, i32::MAX, 1, 1)).contains("not a range"));
        assert!(part(number(0, 10, 5, 3)).contains("starts at 3"));
        assert!(part(PanelPart::Bar { text: words("a"), percent: 101 }).contains("0 to 100"));
        assert!(part(PanelPart::Product { resource: 64, text: words("a") }).contains("no product 64"));
        assert!(fault(|panel| panel.parts.push(number(1, 2, 1, 1))).contains("two numbers are called `loads`"));
        assert!(fault(|panel| panel.parts.clear()).contains("0 parts"));
        assert!(fault(|panel| panel.buttons.push(button("d", PanelAct::Close))).contains("4 buttons"));
        assert!(fault(|panel| panel.buttons[1].name = "give".into()).contains("two buttons are called `give`"));
        assert!(fault(|panel| panel.name = "../a".into()).contains("is not a name"));
        assert!(fault(|panel| panel.title.pt = "á".repeat(41)).contains("the title, in `pt`: it has 41 letters"));
        let long = PanelPart::Paragraph { text: words(&"á".repeat(400)) };
        assert!(fault(|panel| panel.parts = vec![long; 8]).contains("16384 is the most"));
    }

    #[test]
    fn a_game_that_does_not_know_a_part_does_not_get_the_panel() {
        let update = |parts| WorldUpdate::Panel(SealedPanel::new(&Panel { parts, ..panel() }).unwrap());
        let (plain, with_bar) = (update(vec![panel().parts[0].clone()]), update(panel().parts));
        let dialect = Dialect::of_the_future(&[("PanelPart", "Bar")]);
        let message = ServerMessage::World(vec![with_bar.clone(), plain.clone()]);
        assert_eq!(dialect.translate(message.clone(), PROTOCOL_VERSION), Some(ServerMessage::World(vec![plain])));
        assert_eq!(dialect.translate(message.clone(), PROTOCOL_VERSION + 1), Some(message));
    }
}
