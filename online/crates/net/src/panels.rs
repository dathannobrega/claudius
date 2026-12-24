//! The windows that the server describes, ready to be drawn. Whatever is wrong in one was found before: [`SealedPanel::open`].

use crate::abi::{CnPanel, CnPanelButton, CnPanelPart, EventType, Language, PanelActCode, PanelPartKind};
use crate::client::Event;
use crate::text::to_c;
use claudius_protocol::{Panel, PanelAct, PanelPart, PanelScreen, SealedPanel, Words, MAX_PANELS};

#[derive(Default)]
pub struct Panels {
    /// Each one with a number that is another one if anything in it changes.
    all: Vec<(i64, Panel)>,
}

impl Panels {
    /// A panel that this game can not show is as if it had not come.
    pub fn apply(&mut self, sealed: &SealedPanel) {
        let Ok(panel) = sealed.open() else { return };
        let new = (fingerprint(sealed.bytes()), panel);
        match self.all.iter().position(|(_, old)| old.name == new.1.name) {
            Some(index) => self.all[index] = new,
            None if self.all.len() < MAX_PANELS => self.all.push(new),
            None => {}
        }
    }

    pub fn count(&self) -> usize {
        self.all.len()
    }

    pub fn panel(&self, index: usize, language: Language) -> Option<CnPanel> {
        let (content, panel) = self.all.get(index)?;
        Some(CnPanel {
            content: *content,
            num_parts: panel.parts.len() as i32,
            num_buttons: panel.buttons.len() as i32,
            name: to_c(&panel.name),
            title: to_c(words(&panel.title, language)),
        })
    }

    pub fn part(&self, panel: usize, index: usize, language: Language) -> Option<CnPanelPart> {
        let empty = |kind: PanelPartKind, text: &Words| CnPanelPart {
            kind: kind as i32,
            resource: 0,
            value: 0,
            min: 0,
            max: 0,
            step: 0,
            name: to_c(""),
            text: to_c(words(text, language)),
            right: to_c(""),
        };
        Some(match self.all.get(panel)?.1.parts.get(index)? {
            PanelPart::Paragraph { text } => empty(PanelPartKind::Paragraph, text),
            PanelPart::Product { resource, text } => {
                CnPanelPart { resource: (*resource).into(), ..empty(PanelPartKind::Product, text) }
            }
            PanelPart::Bar { text, percent } => {
                CnPanelPart { value: (*percent).into(), ..empty(PanelPartKind::Bar, text) }
            }
            PanelPart::Row { text, value } => {
                CnPanelPart { right: to_c(words(value, language)), ..empty(PanelPartKind::Row, text) }
            }
            PanelPart::Number { name, text, min, max, step, start } => CnPanelPart {
                value: *start,
                min: *min,
                max: *max,
                step: *step,
                name: to_c(name),
                ..empty(PanelPartKind::Number, text)
            },
        })
    }

    pub fn button(&self, panel: usize, index: usize, language: Language) -> Option<CnPanelButton> {
        let button = self.all.get(panel)?.1.buttons.get(index)?;
        let (act, screen) = match button.act {
            PanelAct::Close => (PanelActCode::Close, PanelScreen::Map),
            PanelAct::Open(screen) => (PanelActCode::Open, screen),
            PanelAct::Ask => (PanelActCode::Ask, PanelScreen::Map),
        };
        Some(CnPanelButton {
            act: act as i32,
            screen: screen as i32,
            name: to_c(&button.name),
            text: to_c(words(&button.text, language)),
            why_not: to_c(button.why_not.as_ref().map_or("", |why_not| words(why_not, language))),
        })
    }
}

fn words(words: &Words, language: Language) -> &str {
    match language {
        Language::English => &words.en,
        Language::Spanish => &words.es,
        Language::Portuguese => &words.pt,
    }
}

/// FNV-1a. It only has to tell apart what one server sends.
fn fingerprint(bytes: &[u8]) -> i64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| (hash ^ u64::from(*byte)).wrapping_mul(0x0100_0000_01b3))
        as i64
}

/// For the log of the game. The player can not do anything about it.
pub fn ignored_event(sealed: &SealedPanel) -> Option<Event> {
    let fault = sealed.open().err()?;
    Some(Event { text: fault, ..Event::new(EventType::PanelIgnored) })
}

#[cfg(test)]
mod tests {
    use super::*;
    use claudius_protocol::{PanelButton, MAX_PANEL_PARAGRAPH};

    fn sealed(name: &str, text: &str) -> SealedPanel {
        let words = |text: &str| Words { en: text.into(), es: format!("es {text}"), pt: format!("pt {text}") };
        let button = |name: &str, act| PanelButton { name: name.into(), text: words(name), act, why_not: None };
        let panel = Panel {
            name: name.into(),
            title: words("Title"),
            parts: vec![
                PanelPart::Paragraph { text: words(text) },
                PanelPart::Number { name: "loads".into(), text: words("Loads"), min: 5, max: 50, step: 5, start: 10 },
                PanelPart::Row { text: words("Prize"), value: words("5 Dn") },
            ],
            buttons: vec![
                button("open", PanelAct::Open(PanelScreen::Defence)),
                PanelButton { why_not: Some(words("Never")), ..button("give", PanelAct::Ask) },
            ],
        };
        SealedPanel::new(&panel).unwrap()
    }

    fn text(bytes: &[u8]) -> &str {
        std::str::from_utf8(bytes.split(|byte| *byte == 0).next().unwrap()).unwrap()
    }

    #[test]
    fn everything_is_there_in_the_language_of_the_player() {
        let mut panels = Panels::default();
        panels.apply(&sealed("notice", "It rains"));
        let panel = panels.panel(0, Language::Spanish).unwrap();
        assert_eq!(
            (panel.num_parts, panel.num_buttons, text(&panel.name), text(&panel.title)),
            (3, 2, "notice", "es Title")
        );
        let part = |index, language| panels.part(0, index, language).unwrap();
        assert_eq!(text(&part(0, Language::English).text), "It rains");
        assert_eq!(text(&part(0, Language::Portuguese).text), "pt It rains");
        let number = part(1, Language::English);
        assert_eq!((number.min, number.max, number.step, number.value, text(&number.name)), (5, 50, 5, 10, "loads"));
        assert_eq!(text(&part(2, Language::Portuguese).right), "pt 5 Dn");
        let button = |index| panels.button(0, index, Language::English).unwrap();
        assert_eq!((button(0).act, button(0).screen), (PanelActCode::Open as i32, PanelScreen::Defence as i32));
        assert_eq!((text(&button(0).why_not), text(&button(1).why_not)), ("", "Never"));
        assert!(panels.part(0, 3, Language::English).is_none() && panels.part(1, 0, Language::English).is_none());
    }

    #[test]
    fn the_number_changes_with_the_content() {
        let mut panels = Panels::default();
        let content = |panels: &Panels| panels.panel(0, Language::English).unwrap().content;
        panels.apply(&sealed("notice", "It rains"));
        let before = content(&panels);
        panels.apply(&sealed("notice", "It rains"));
        assert_eq!((panels.count(), content(&panels)), (1, before));
        panels.apply(&sealed("notice", "It snows"));
        assert_eq!(panels.count(), 1);
        assert_ne!(content(&panels), before);
    }

    #[test]
    fn a_bad_panel_and_too_many_of_them_are_left_out() {
        let mut panels = Panels::default();
        for index in 0..100 {
            panels.apply(&sealed(&format!("panel-{index}"), &"á".repeat(MAX_PANEL_PARAGRAPH - 3)));
        }
        assert_eq!(panels.count(), MAX_PANELS);
        // the longest text that there can be is not cut
        let longest = panels.part(0, 0, Language::Portuguese).unwrap();
        assert_eq!(text(&longest.text).chars().count(), MAX_PANEL_PARAGRAPH);
        let bad = SealedPanel::from_bytes(vec![1, 2, 3]);
        assert!(ignored_event(&bad).is_some() && ignored_event(&sealed("good", "Good")).is_none());
        let mut panels = Panels::default();
        panels.apply(&bad);
        assert_eq!(panels.count(), 0);
    }
}
