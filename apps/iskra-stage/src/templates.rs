//! The five starting decks: school project, family album, report, lesson and pitch. Each is a theme
//! and a few slides made from the built-in layouts, with prompts to type over.

use crate::i18n::tr;
use crate::model::*;

pub struct Template {
    pub name: &'static str,
    /// 0 dark, 1 light, 2 paper.
    pub theme: usize,
    slides: fn() -> Vec<(usize, Vec<String>)>,
}

pub const TEMPLATES: [Template; 5] = [
    Template { name: "School project", theme: 1, slides: school_project },
    Template { name: "Family album", theme: 2, slides: family_album },
    Template { name: "Report", theme: 1, slides: report },
    Template { name: "Lesson", theme: 2, slides: lesson },
    Template { name: "Pitch", theme: 0, slides: pitch },
];

fn school_project() -> Vec<(usize, Vec<String>)> {
    vec![
        (0, vec![tr("Project title").to_string(), tr("Your name · class · date").to_string()]),
        (1, vec![tr("What I wanted to find out").to_string(), [tr("My question"), tr("Why it matters"), tr("What I expected")].join("\n").to_string()]),
        (3, vec![tr("What I did").to_string(), [tr("Method"), tr("Materials")].join("\n").to_string(), [tr("Results"), tr("What I saw")].join("\n").to_string()]),
        (2, vec![tr("Conclusion").to_string(), tr("What I learned").to_string()]),
    ]
}

fn family_album() -> Vec<(usize, Vec<String>)> {
    vec![
        (0, vec![tr("Our album").to_string(), tr("Summer together").to_string()]),
        (4, vec![tr("A day to remember").to_string(), String::new(), tr("Write a few words about this photo.").to_string()]),
        (4, vec![tr("Together").to_string(), String::new(), tr("Who was there, and where?").to_string()]),
        (2, vec![tr("More memories").to_string(), tr("Add your pictures here").to_string()]),
    ]
}

fn report() -> Vec<(usize, Vec<String>)> {
    vec![
        (0, vec![tr("Report title").to_string(), tr("Author · date").to_string()]),
        (1, vec![tr("Summary").to_string(), [tr("Key finding"), tr("What it means"), tr("What to do next")].join("\n").to_string()]),
        (3, vec![tr("Findings").to_string(), [tr("What we measured"), tr("How we measured it")].join("\n").to_string(), [tr("What changed"), tr("What stayed the same")].join("\n").to_string()]),
        (1, vec![tr("Next steps").to_string(), [tr("Decision needed"), tr("Owner"), tr("Deadline")].join("\n").to_string()]),
    ]
}

fn lesson() -> Vec<(usize, Vec<String>)> {
    vec![
        (0, vec![tr("Lesson title").to_string(), tr("Subject · class").to_string()]),
        (1, vec![tr("Today we will learn").to_string(), [tr("Goal one"), tr("Goal two"), tr("Goal three")].join("\n").to_string()]),
        (2, vec![tr("Let's practise").to_string(), tr("Work in pairs").to_string()]),
        (1, vec![tr("Homework").to_string(), [tr("The task"), tr("The deadline")].join("\n").to_string()]),
    ]
}

fn pitch() -> Vec<(usize, Vec<String>)> {
    vec![
        (0, vec![tr("Product name").to_string(), tr("One sentence that says what it does").to_string()]),
        (1, vec![tr("The problem").to_string(), [tr("Who has it"), tr("Why it hurts today")].join("\n").to_string()]),
        (1, vec![tr("Our solution").to_string(), [tr("What it does"), tr("Why it is better")].join("\n").to_string()]),
        (2, vec![tr("The ask").to_string(), tr("What we need from you").to_string()]),
    ]
}

impl Template {
    /// The deck: its slides' placeholders get the template's text, in the layout's order.
    pub fn deck(&self) -> Deck {
        let mut d = Deck::new(self.theme);
        d.slides.clear();
        for (layout, texts) in (self.slides)() {
            let mut s = d.new_slide(layout);
            let mut it = texts.into_iter();
            for sh in s.shapes.iter_mut().filter(|sh| sh.ph.is_some()) {
                match (it.next(), sh.text.as_mut()) {
                    (Some(t), Some(tb)) if !t.is_empty() => tb.set_plain(&t),
                    _ => {}
                }
            }
            d.slides.push(s);
        }
        d.history = History::default();
        d.version = 0;
        d.saved_version = 0;
        d
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_template_makes_a_deck_with_its_text() {
        for t in &TEMPLATES {
            let d = t.deck();
            assert!(d.slides.len() >= 4, "{}", t.name);
            assert!(!d.modified());
            let title = d.slides[0].shapes.iter().find(|s| s.ph.is_some()).and_then(|s| s.text.as_ref()).map(|t| t.plain()).unwrap_or_default();
            assert!(!title.is_empty(), "{} has no title text", t.name);
            // It saves and opens again.
            let bytes = crate::io::write::save(&d).unwrap();
            let d2 = crate::io::pptx::open(&bytes).unwrap();
            assert_eq!(d2.slides.len(), d.slides.len());
        }
    }

    #[test]
    fn the_three_themes_differ_and_keep_text_readable() {
        let bg = |i: usize| {
            let d = Deck::new(i);
            let ctx = crate::layout::Ctx { deck: &d, slide: &d.slides[0] };
            (ctx.scheme("bg1").unwrap(), ctx.scheme("tx1").unwrap())
        };
        let lum = |c: u32| ((c >> 16 & 255) * 299 + (c >> 8 & 255) * 587 + (c & 255) * 114) / 1000;
        for i in 0..3 {
            let (b, t) = bg(i);
            assert!(lum(b).abs_diff(lum(t)) > 150, "theme {i}: text on background");
        }
        assert!(lum(bg(0).0) < 60 && lum(bg(1).0) > 240 && lum(bg(2).0) > 220);
    }
}
