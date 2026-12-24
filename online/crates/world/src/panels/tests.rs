use super::*;
use claudius_protocol::PROTOCOL_VERSION;

const EVERYTHING: &str = r#"
    [[panel]]
    name = "everything"
    enabled = true
    title = { en = "Title", es = "Título", pt = "Título" }
    [[panel.part]]
    kind = "paragraph"
    text = { en = "Text", es = "Texto", pt = "Texto" }
    [[panel.part]]
    kind = "product"
    product = "timber"
    text = { en = "Timber", es = "Madera", pt = "Madeira" }
    [[panel.part]]
    kind = "bar"
    percent = 40
    text = { en = "Ready", es = "Listo", pt = "Pronto" }
    [[panel.part]]
    kind = "row"
    text = { en = "Prize", es = "Premio", pt = "Prêmio" }
    value = { en = "1,500 Dn", es = "1.500 Dn", pt = "1.500 Dn" }
    [[panel.part]]
    kind = "number"
    name = "loads"
    text = { en = "Loads", es = "Cargas", pt = "Cargas" }
    min = 5
    max = 50
    step = 5
    start = 10
    [[panel.button]]
    name = "sell"
    does = "sell_to_rome"
    product = "timber"
    quantity = "loads"
    text = { en = "Sell", es = "Vender", pt = "Vender" }
    [[panel.button]]
    name = "give"
    does = "give_to_work"
    product = "denarii"
    quantity = 500
    text = { en = "Give", es = "Dar", pt = "Dar" }
    [[panel.button]]
    name = "map"
    does = "open"
    screen = "map"
    text = { en = "Map", es = "Mapa", pt = "Mapa" }
"#;

fn fault(from: &str, to: &str) -> String {
    assert!(EVERYTHING.contains(from), "{from}");
    let error = parse(&EVERYTHING.replacen(from, to, 1)).unwrap_err();
    format!("{error:#}")
}

fn press(button: &str, numbers: &[(&str, i32)]) -> PanelRequest {
    let numbers = numbers.iter().map(|&(name, value)| PanelNumber { name: name.into(), value }).collect();
    PanelRequest::Press { panel: "everything".into(), button: button.into(), numbers }
}

fn example() -> String {
    std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../config/panels.toml")).unwrap()
}

#[test]
fn the_example_is_good_and_nobody_sees_it() {
    let text = example();
    assert_eq!(parse(&text).unwrap(), []);
    assert_eq!(names(&parse(&text).unwrap()), "none");
    let shown = parse(&text.replace("enabled = false", "enabled = true")).unwrap();
    assert_eq!(names(&shown), "notice, great-work");
    assert!(shown.iter().all(|shown| shown.sealed.open().unwrap() == shown.panel));
}

/// The file says so to whoever writes another one.
#[test]
fn the_example_names_everything_that_there_is() {
    let text = example();
    for line in EVERYTHING.lines().map(str::trim) {
        if line.starts_with("kind") || line.starts_with("does") {
            assert!(text.contains(&line.replace("\"open\"", "\"open\"  ")[..]), "{line}");
        }
    }
    for screen in ["map", "market", "requests", "great_work", "diplomacy", "defence"] {
        assert!(text.contains(&format!("\"{screen}\"")), "{screen}");
        parse(&EVERYTHING.replace("screen = \"map\"", &format!("screen = \"{screen}\""))).unwrap();
    }
    use claudius_protocol as limits;
    let line = |kind: &str| text.lines().find(|line| line.contains(kind)).unwrap().to_owned();
    for (kind, limit) in [
        ("title     up to", limits::MAX_PANEL_TITLE),
        ("kind = \"paragraph\" ", limits::MAX_PANEL_PARAGRAPH),
        ("kind = \"product\" ", limits::MAX_PANEL_LINE),
        ("kind = \"bar\" ", limits::MAX_PANEL_LINE),
        ("kind = \"row\" ", limits::MAX_PANEL_VALUE),
        ("kind = \"number\" ", limits::MAX_PANEL_LINE),
        ("[[panel.part]], from", limits::MAX_PANEL_PARTS),
        ("[[panel.button]], ", limits::MAX_PANEL_BUTTONS),
        ("Each has a name and a text", limits::MAX_PANEL_LABEL),
        ("the button is off", limits::MAX_PANEL_REASON),
        ("everybody has it", MAX_PANELS),
    ] {
        assert!(line(kind).contains(&limit.to_string()), "{kind}: {limit}");
    }
}

#[test]
fn says_where_the_mistake_is() {
    // the parser of TOML adds the line
    assert!(fault("\"bar\"", "\"graph\"").contains("unknown variant `graph`, expected one of `paragraph`, `product`"));
    assert!(fault("\"sell_to_rome\"", "\"run\"").contains("unknown variant `run`"));
    assert!(fault("screen = \"map\"", "screen = \"file\"").contains("unknown variant `file`"));
    assert!(fault(", pt = \"Texto\"", "").contains("missing field `pt`"));
    assert!(fault("es = \"Texto\"", "fr = \"Texte\"").contains("unknown field `fr`"));
    assert!(fault("percent = 40", "percent = 40\n x = 10").contains("unknown field `x`"));
    let timber = fault("product = \"timber\"", "product = \"wood\"");
    assert!(timber.starts_with("the panel `everything`: there is no product `wood`. These are all: wheat"), "{timber}");
    let lonely = fault("quantity = \"loads\"", "quantity = \"cargo\"");
    assert_eq!(
        lonely,
        "the panel `everything`: the button `sell`: its quantity is `cargo`, and the panel has no number with this name"
    );
    assert!(fault("quantity = 500", "quantity = 0").contains("1 is the least"));
    assert!(fault("percent = 40", "percent = 140").contains("part 3: a bar goes from 0 to 100"));
    assert!(fault("en = \"Text\"", "en = \"See example.org\"").contains("part 1: the text, in `en`: a point"));
    assert!(fault("product = \"timber\"\n    quantity", "product = \"denarii\"\n    quantity").contains("nobody sells"));
    let twice = format!("{}", parse(&(EVERYTHING.to_owned() + EVERYTHING)).unwrap_err());
    assert_eq!(twice, "two panels are called `everything`");
    let many: String =
        (0..=MAX_PANELS).map(|i| EVERYTHING.replace("\"everything\"", &format!("\"panel-{i}\""))).collect();
    assert_eq!(parse(&many).unwrap_err().to_string(), "9 panels are enabled, and 8 is the most");
    assert!(parse(&EVERYTHING.replace("enabled = true", "enabled = false").replace("40", "140")).is_err());

    let missing = format!("{:#}", read(Path::new("no/such/file.toml")).unwrap_err());
    assert!(missing.contains("no/such/file.toml") && missing.contains("panels.file"), "{missing}");
    assert_eq!(read(Path::new("")).unwrap(), []);
}

#[test]
fn a_button_does_what_the_player_could_do_by_himself() {
    let shown = parse(EVERYTHING).unwrap();
    let sale = ClientMessage::TradeWithRome { request: 9, city: 4, side: Side::Sell, resource: 7, quantity: 15 };
    assert_eq!(understand_press(&shown, Some(4), 9, &press("sell", &[("loads", 15)])), Ok(sale));
    let gift = ClientMessage::Works { request: 9, what: WorkRequest::Give { city: 4, resource: 0, quantity: 500 } };
    assert_eq!(understand_press(&shown, Some(4), 9, &press("give", &[("loads", 5)])), Ok(gift));
}

#[test]
fn what_the_game_sends_is_looked_at_again() {
    let shown = parse(EVERYTHING).unwrap();
    let refusal = |what: &PanelRequest| understand_press(&shown, Some(4), 9, what).unwrap_err();
    // a panel or a button of before, and one that is only for the game
    let other = PanelRequest::Press { panel: "other".into(), button: "sell".into(), numbers: vec![] };
    assert_eq!(refusal(&other), RequestError::NotFound);
    assert_eq!(refusal(&press("buy", &[("loads", 15)])), RequestError::NotFound);
    assert_eq!(refusal(&press("map", &[("loads", 15)])), RequestError::NotFound);
    for value in [0, 4, 7, 55, -5, i32::MIN, i32::MAX] {
        assert_eq!(refusal(&press("sell", &[("loads", value)])), RequestError::Invalid, "{value}");
    }
    for numbers in [&[][..], &[("cargo", 15)], &[("loads", 15), ("loads", 20)], &[("loads", 15), ("cargo", 15)]] {
        assert_eq!(refusal(&press("sell", numbers)), RequestError::Invalid, "{numbers:?}");
    }
    let nobody = understand_press(&shown, None, 9, &press("sell", &[("loads", 15)]));
    assert_eq!(nobody, Err(RequestError::Refused));
    let off = EVERYTHING.replacen(
        "does = \"sell_to_rome\"",
        "does = \"sell_to_rome\"\n why_not = { en = \"No\", es = \"No\", pt = \"Não\" }",
        1,
    );
    let off = parse(&off).unwrap();
    assert_eq!(understand_press(&off, Some(4), 9, &press("sell", &[("loads", 15)])), Err(RequestError::Refused));
}

#[test]
fn a_game_of_today_can_read_all_of_it() {
    let dialect = claudius_protocol::Dialect::default();
    for shown in parse(EVERYTHING).unwrap() {
        assert!(dialect.since(&WorldUpdate::Panel(shown.sealed)) <= PROTOCOL_VERSION);
    }
}

/// The tests run where there is no `online/config`, like a server that is started from another directory.
#[test]
fn settings_of_before_the_panels_start_the_server() {
    assert!(!Path::new(DEFAULT_FILE).exists());
    assert_eq!(read(&PanelsConfig::default().file).unwrap(), []);
    assert_eq!(read(Path::new("")).unwrap(), []);
    let error = format!("{:#}", read(Path::new("config/panels.tom")).unwrap_err());
    assert!(error.contains("config/panels.tom") && error.contains("does without them"), "{error}");
}
