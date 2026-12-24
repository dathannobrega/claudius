//! Windows that the realm describes and the game only shows: a new one needs no new game. See "Panels" in
//! docs/online/ARCHITECTURE.md, and `online/config/panels.toml` for what can be in them.
//!
//! What a button does is said here and never travels. It ends in a [`ClientMessage`] that every game can send by itself, and goes
//! through the same rules: a panel can do nothing that its player could not do.

#[cfg(test)]
mod tests;

use crate::economy;
use crate::empire::Unit;
use anyhow::{anyhow, ensure, Context, Result};
use claudius_protocol::{
    AccountId, CityId, ClientMessage, Panel, PanelAct, PanelButton, PanelNumber, PanelPart, PanelRequest, PanelScreen,
    RequestError, Resource, SealedPanel, Side, Words, WorkRequest, WorldUpdate, MAX_PANELS,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// `[panels]` in the configuration file.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct PanelsConfig {
    /// Empty: there are none.
    pub file: PathBuf,
    /// What [`read`] found in it.
    #[serde(skip)]
    pub shown: Vec<Shown>,
}

/// It comes with the server.
const DEFAULT_FILE: &str = "online/config/panels.toml";

impl Default for PanelsConfig {
    fn default() -> Self {
        PanelsConfig { file: DEFAULT_FILE.into(), shown: Vec::new() }
    }
}

/// A panel that everybody sees, and what the server does when one of its buttons is pressed.
#[derive(Clone, Debug, PartialEq)]
pub struct Shown {
    pub panel: Panel,
    sealed: SealedPanel,
    deeds: BTreeMap<String, Deed>,
}

#[derive(Clone, Debug, PartialEq)]
enum Deed {
    GiveToWork { resource: Resource, quantity: Quantity },
    TradeWithRome { side: Side, resource: Resource, quantity: Quantity },
}

/// How much: always the same, or the name of a number that the player chooses.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(untagged)]
enum Quantity {
    Fixed(i32),
    Chosen(String),
}

// ---------------------------------------------------------------- the file

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    #[serde(default)]
    panel: Vec<PanelText>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PanelText {
    name: String,
    enabled: bool,
    title: Text,
    part: Vec<Part>,
    #[serde(default)]
    button: Vec<Button>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Text {
    en: String,
    es: String,
    pt: String,
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
enum Part {
    Paragraph { text: Text },
    Product { product: String, text: Text },
    Bar { text: Text, percent: u8 },
    Row { text: Text, value: Text },
    Number { name: String, text: Text, min: i32, max: i32, step: i32, start: i32 },
}

#[derive(Deserialize)]
#[serde(tag = "does", rename_all = "snake_case", deny_unknown_fields)]
enum Button {
    Close { name: String, text: Text, why_not: Option<Text> },
    Open { name: String, text: Text, why_not: Option<Text>, screen: Screen },
    GiveToWork { name: String, text: Text, why_not: Option<Text>, product: String, quantity: Quantity },
    BuyFromRome { name: String, text: Text, why_not: Option<Text>, product: String, quantity: Quantity },
    SellToRome { name: String, text: Text, why_not: Option<Text>, product: String, quantity: Quantity },
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Screen {
    Map,
    Market,
    Requests,
    GreatWork,
    Diplomacy,
    Defence,
}

impl From<Text> for Words {
    fn from(Text { en, es, pt }: Text) -> Words {
        Words { en, es, pt }
    }
}

impl From<Screen> for PanelScreen {
    fn from(screen: Screen) -> PanelScreen {
        match screen {
            Screen::Map => PanelScreen::Map,
            Screen::Market => PanelScreen::Market,
            Screen::Requests => PanelScreen::Requests,
            Screen::GreatWork => PanelScreen::GreatWork,
            Screen::Diplomacy => PanelScreen::Diplomacy,
            Screen::Defence => PanelScreen::Defence,
        }
    }
}

/// The panels that are enabled. The others are looked at too: nobody finds out that one is wrong on the day when it is needed.
pub fn read(file: &Path) -> Result<Vec<Shown>> {
    // settings that were written before the panels do not name a file: an update never keeps a realm from starting
    if file.as_os_str().is_empty() || (file == Path::new(DEFAULT_FILE) && !file.exists()) {
        return Ok(Vec::new());
    }
    let text = std::fs::read_to_string(file)
        .with_context(|| format!("reading the panels in {}. panels.file = \"\" does without them", file.display()))?;
    parse(&text).with_context(|| format!("in {}", file.display()))
}

/// For the owner of the server.
pub fn names(shown: &[Shown]) -> String {
    let names: Vec<&str> = shown.iter().map(|shown| &shown.panel.name[..]).collect();
    if names.is_empty() {
        "none".into()
    } else {
        names.join(", ")
    }
}

fn parse(text: &str) -> Result<Vec<Shown>> {
    let File { panel: panels } = toml::from_str(text)?;
    let mut shown: Vec<Shown> = Vec::new();
    let mut names = Vec::new();
    for panel in panels {
        let (name, is_enabled) = (panel.name.clone(), panel.enabled);
        let panel = understand(panel).with_context(|| format!("the panel `{name}`"))?;
        ensure!(!names.contains(&name), "two panels are called `{name}`");
        names.push(name);
        if is_enabled {
            shown.push(panel);
        }
    }
    ensure!(shown.len() <= MAX_PANELS, "{} panels are enabled, and {MAX_PANELS} is the most", shown.len());
    Ok(shown)
}

fn understand(text: PanelText) -> Result<Shown> {
    let parts = text.part.into_iter().map(understand_part).collect::<Result<_>>()?;
    let mut deeds = BTreeMap::new();
    let mut buttons = Vec::new();
    for button in text.button {
        let (button, deed) = understand_button(button)?;
        if let Some(deed) = deed {
            deeds.insert(button.name.clone(), deed);
        }
        buttons.push(button);
    }
    let panel = Panel { name: text.name, title: text.title.into(), parts, buttons };
    let sealed = SealedPanel::new(&panel).map_err(|fault| anyhow!(fault))?;
    for (button, deed) in &deeds {
        check_quantity(&panel, deed).with_context(|| format!("the button `{button}`"))?;
    }
    Ok(Shown { panel, sealed, deeds })
}

fn understand_part(part: Part) -> Result<PanelPart> {
    Ok(match part {
        Part::Paragraph { text } => PanelPart::Paragraph { text: text.into() },
        Part::Product { product, text } => PanelPart::Product { resource: resource(&product)?, text: text.into() },
        Part::Bar { text, percent } => PanelPart::Bar { text: text.into(), percent },
        Part::Row { text, value } => PanelPart::Row { text: text.into(), value: value.into() },
        Part::Number { name, text, min, max, step, start } => {
            PanelPart::Number { name, text: text.into(), min, max, step, start }
        }
    })
}

fn understand_button(button: Button) -> Result<(PanelButton, Option<Deed>)> {
    let ask = |product: &str, deed: &dyn Fn(Resource) -> Deed| anyhow::Ok(Some(deed(resource(product)?)));
    let (name, text, why_not, act, deed) = match button {
        Button::Close { name, text, why_not } => (name, text, why_not, PanelAct::Close, None),
        Button::Open { name, text, why_not, screen } => (name, text, why_not, PanelAct::Open(screen.into()), None),
        Button::GiveToWork { name, text, why_not, product, quantity } => {
            let deed = ask(&product, &|resource| Deed::GiveToWork { resource, quantity: quantity.clone() })?;
            (name, text, why_not, PanelAct::Ask, deed)
        }
        Button::BuyFromRome { name, text, why_not, product, quantity } => {
            ensure!(product != DENARII, "nobody buys denarii");
            let trade = |resource| Deed::TradeWithRome { side: Side::Buy, resource, quantity: quantity.clone() };
            (name, text, why_not, PanelAct::Ask, ask(&product, &trade)?)
        }
        Button::SellToRome { name, text, why_not, product, quantity } => {
            ensure!(product != DENARII, "nobody sells denarii");
            let trade = |resource| Deed::TradeWithRome { side: Side::Sell, resource, quantity: quantity.clone() };
            (name, text, why_not, PanelAct::Ask, ask(&product, &trade)?)
        }
    };
    Ok((PanelButton { name, text: text.into(), act, why_not: why_not.map(Words::from) }, deed))
}

const DENARII: &str = "denarii";

fn resource(name: &str) -> Result<Resource> {
    let good = economy::GOODS.iter().find(|good| good.name == name).map(|good| good.id);
    good.or((name == DENARII).then_some(economy::DENARII)).with_context(|| {
        let names: Vec<&str> = economy::GOODS.iter().map(|good| good.name).chain([DENARII]).collect();
        format!("there is no product `{name}`. These are all: {}", names.join(", "))
    })
}

fn check_quantity(panel: &Panel, deed: &Deed) -> Result<()> {
    let (Deed::GiveToWork { quantity, .. } | Deed::TradeWithRome { quantity, .. }) = deed;
    match quantity {
        Quantity::Fixed(quantity) => ensure!(*quantity > 0, "its quantity is {quantity}, and 1 is the least"),
        Quantity::Chosen(name) => {
            let is_known = panel.numbers().any(|number| number == name);
            ensure!(is_known, "its quantity is `{name}`, and the panel has no number with this name");
        }
    }
    Ok(())
}

// ---------------------------------------------------------------- in the empire

static SHOWN: OnceLock<Vec<Shown>> = OnceLock::new();

/// Called once by the server, before anything else. There are none if it never is.
pub fn configure(config: PanelsConfig) {
    let _ = SHOWN.set(config.shown);
}

fn shown() -> &'static [Shown] {
    SHOWN.get().map_or(&[], Vec::as_slice)
}

/// The same for everybody, sent when connecting. They only change when the server starts again.
pub fn snapshot() -> Vec<WorldUpdate> {
    shown().iter().map(|shown| WorldUpdate::Panel(shown.sealed.clone())).collect()
}

/// What the player asks for with a button. The caller does it as if the game had sent it.
pub async fn on_press(
    unit: &Unit,
    account: AccountId,
    request: u32,
    what: &PanelRequest,
) -> Result<Result<ClientMessage, RequestError>> {
    // the oldest one, as the game does
    let city = unit.cities_of(account).await?.first().map(|city| city.id);
    Ok(understand_press(shown(), city, request, what))
}

/// Nothing that comes from the game is trusted: it may show a panel of before, or not be our game at all.
fn understand_press(
    shown: &[Shown],
    city: Option<CityId>,
    request: u32,
    what: &PanelRequest,
) -> Result<ClientMessage, RequestError> {
    let PanelRequest::Press { panel, button, numbers } = what;
    let Shown { panel, deeds, .. } =
        shown.iter().find(|shown| shown.panel.name == *panel).ok_or(RequestError::NotFound)?;
    let deed = deeds.get(button).ok_or(RequestError::NotFound)?;
    if panel.buttons.iter().any(|other| other.name == *button && other.why_not.is_some()) {
        return Err(RequestError::Refused);
    }
    let is_chosen = |part: &PanelPart| match part {
        PanelPart::Number { name, .. } => numbers.iter().any(|number| number.name == *name && part.takes(number.value)),
        _ => true,
    };
    if numbers.len() != panel.numbers().count() || !panel.parts.iter().all(is_chosen) {
        return Err(RequestError::Invalid);
    }
    let city = city.ok_or(RequestError::Refused)?;
    match *deed {
        Deed::GiveToWork { resource, ref quantity } => {
            let quantity = quantity.of(numbers).ok_or(RequestError::Invalid)?;
            Ok(ClientMessage::Works { request, what: WorkRequest::Give { city, resource, quantity } })
        }
        Deed::TradeWithRome { side, resource, ref quantity } => {
            let quantity = quantity.of(numbers).ok_or(RequestError::Invalid)?;
            Ok(ClientMessage::TradeWithRome { request, city, side, resource, quantity })
        }
    }
}

impl Quantity {
    fn of(&self, numbers: &[PanelNumber]) -> Option<i32> {
        match self {
            Quantity::Fixed(quantity) => Some(*quantity),
            Quantity::Chosen(name) => numbers.iter().find(|number| number.name == *name).map(|number| number.value),
        }
    }
}
