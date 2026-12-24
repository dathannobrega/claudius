//! `messages.txt` is the memory of the protocol: everything that travels, and since which version. A game that nobody updated and a new
//! server can only talk because nothing in it changes. New things come at the end of an enum, with a new version.
//!
//! `UPDATE_MESSAGES=1 cargo test -p claudius-protocol --test messages` writes down what is new. `.ci_scripts/messages_check.sh` compares the list with
//! that of the last release, because a version that the players already have can not get anything else.

use claudius_protocol::{
    encode, ClientMessage, GoodbyeReason, Hello, ServerMessage, OLDEST_PROTOCOL, PROTOCOL_VERSION,
};
use quote::ToTokens;
use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use syn::{Fields, Item};

const HEADER: &str = "\
# Everything that travels between the games and the server, and since which version of the protocol.
# Written by: UPDATE_MESSAGES=1 cargo test -p claudius-protocol --test messages. See tests/messages.rs
";

fn tokens(value: &impl ToTokens) -> String {
    value.to_token_stream().to_string().replace(' ', "")
}

fn fields(fields: &Fields) -> String {
    let list = |fields: &syn::punctuated::Punctuated<syn::Field, syn::Token![,]>| {
        let field = |field: &syn::Field| {
            check_attributes(&field.attrs);
            let name = field.ident.as_ref().map(|name| format!("{name}: ")).unwrap_or_default();
            name + &tokens(&field.ty)
        };
        fields.iter().map(field).collect::<Vec<_>>().join(", ")
    };
    match fields {
        Fields::Named(all) => format!(" {{ {} }}", list(&all.named)),
        Fields::Unnamed(all) => format!("({})", list(&all.unnamed)),
        Fields::Unit => String::new(),
    }
}

fn check_attributes(attributes: &[syn::Attribute]) {
    let is_plain = attributes.iter().all(|attribute| !attribute.path().is_ident("serde"));
    assert!(is_plain, "`#[serde]` changes what travels, and this test does not understand it");
}

fn is_message(attributes: &[syn::Attribute]) -> bool {
    check_attributes(attributes);
    attributes.iter().any(|attribute| attribute.path().is_ident("derive") && tokens(attribute).contains("Serialize"))
}

/// By their names: it does not matter in which file they are.
fn read_sources() -> Vec<String> {
    let mut all: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut add = |name: String, lines: Vec<String>| {
        assert!(all.insert(name.clone(), lines).is_none(), "there are two {name}");
    };
    for entry in std::fs::read_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/src")).unwrap() {
        let path = entry.unwrap().path();
        let file = syn::parse_file(&std::fs::read_to_string(&path).unwrap()).unwrap();
        for item in file.items {
            match item {
                Item::Enum(item) if is_message(&item.attrs) => {
                    let line = |variant: &syn::Variant| {
                        check_attributes(&variant.attrs);
                        format!("{}::{}{}", item.ident, variant.ident, fields(&variant.fields))
                    };
                    add(item.ident.to_string(), item.variants.iter().map(line).collect());
                }
                Item::Struct(item) if is_message(&item.attrs) => {
                    let line = format!("struct {}{}", item.ident, fields(&item.fields));
                    add(item.ident.to_string(), vec![line]);
                }
                Item::Type(item) if matches!(item.vis, syn::Visibility::Public(_)) => {
                    add(item.ident.to_string(), vec![format!("type {} = {}", item.ident, tokens(&item.ty))]);
                }
                // whoever receives more than this drops the connection
                Item::Const(item) if item.ident.to_string().starts_with("MAX_") => {
                    add(item.ident.to_string(), vec![format!("const {} = {}", item.ident, tokens(&item.expr))]);
                }
                _ => {}
            }
        }
    }
    all.into_values().flatten().collect()
}

fn list() -> PathBuf {
    concat!(env!("CARGO_MANIFEST_DIR"), "/messages.txt").into()
}

/// In the order of the file.
fn read_list() -> Vec<(u16, String)> {
    let text = std::fs::read_to_string(list()).unwrap_or_default();
    let entry = |line: &str| {
        let (version, what) = line.split_once(' ').expect("a version and a message");
        (version.parse().expect("a version"), what.to_owned())
    };
    text.lines().filter(|line| !line.starts_with('#') && !line.is_empty()).map(entry).collect()
}

#[test]
fn everything_says_since_when_it_exists() {
    let sources = read_sources();
    assert!(sources.len() > 200, "the sources are not where they were");
    let old = read_list();
    let since: HashMap<&str, u16> = old.iter().map(|(version, what)| (&what[..], *version)).collect();

    let gone: Vec<_> =
        old.iter().filter(|(version, what)| *version < PROTOCOL_VERSION && !sources.contains(what)).collect();
    assert!(
        gone.is_empty() || OLDEST_PROTOCOL == PROTOCOL_VERSION,
        "games of older versions know this as it was, and they would be thrown out: {gone:#?}\nAdd something new instead, or raise \
         OLDEST_PROTOCOL too, and then everybody has to be updated on the same day."
    );
    let new: Vec<(u16, String)> =
        sources.into_iter().map(|what| (since.get(&what[..]).copied().unwrap_or(PROTOCOL_VERSION), what)).collect();
    let mut last = ("", 0);
    for (version, what) in &new {
        assert!(*version <= PROTOCOL_VERSION, "{what} is of version {version}, and this is {PROTOCOL_VERSION}");
        let Some((name, _)) = what.split_once("::") else { continue };
        assert!(
            last.0 != name || last.1 <= *version,
            "{what} is before something newer: a variant is known by its place, so new ones go at the end"
        );
        last = (name, *version);
    }
    if std::env::var_os("UPDATE_MESSAGES").is_some() {
        let lines: String = new.iter().map(|(version, what)| format!("{version} {what}\n")).collect();
        return std::fs::write(list(), HEADER.to_owned() + &lines).unwrap();
    }
    let missing: Vec<_> = new.iter().filter(|(_, what)| !since.contains_key(&what[..])).collect();
    let extra: Vec<_> = old.iter().filter(|entry| !new.contains(entry)).collect();
    assert!(
        old == new,
        "messages.txt is not up to date.\nNew: {missing:#?}\nGone: {extra:#?}\nIf the players already have version {PROTOCOL_VERSION}, \
         PROTOCOL_VERSION grows by one. Then: UPDATE_MESSAGES=1 cargo test -p claudius-protocol --test messages"
    );
}

/// Two programs that do not understand each other at all can still say so.
#[test]
fn the_first_and_the_last_words_never_change() {
    let hello = Hello { protocol: 10, sim_build: "ab".into(), public_key: [7; 32], name: "Ann".into() };
    let mut bytes = vec![0, 10, 2, b'a', b'b'];
    bytes.extend([7; 32]);
    bytes.extend([3, b'A', b'n', b'n']);
    assert_eq!(encode(&ClientMessage::Hello(hello)), bytes);
    let goodbye = |reason| encode(&ServerMessage::Goodbye { reason, detail: "x".into() });
    assert_eq!(goodbye(GoodbyeReason::ProtocolMismatch), [2, 0, 1, b'x']);
    assert_eq!(goodbye(GoodbyeReason::SimulationMismatch), [2, 1, 1, b'x']);
}
