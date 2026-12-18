//! "Draft slides": the AI answers with JSON, `[{layout, title, bullets[], notes}]`, and slides are
//! made from that JSON only, never from free text. The question goes through iskra-agent's
//! `ai_ask` (`json=true`), which applies the user's provider and the European-AI-only switch.

use crate::ai::Answer;
use crate::model::*;
use serde_json::Value;

#[derive(Clone, Debug, PartialEq, Default)]
pub struct DraftSlide {
    /// Index into the deck's layouts (see `themes::layout_names`).
    pub layout: usize,
    pub title: String,
    pub bullets: Vec<String>,
    pub notes: String,
}

pub const PROMPT: &str = "Turn the text into the slides of a short presentation, in the language of the text. \
Reply with a JSON array and nothing else. Each element is {\"layout\": one of \"title\", \"content\", \"two\", \"section\", \"picture\", \"blank\", \
\"title\": a short heading, \"bullets\": an array of short lines (at most 5, each under 12 words), \"notes\": what the speaker says, one or two sentences}. \
Start with a \"title\" slide (its bullets hold the subtitle). Use \"content\" for most slides, \"two\" to compare two things, \
\"section\" to open a new part, \"picture\" where a photo belongs (its bullets hold the caption). 4 to 12 slides.";

/// The layout named by the answer (a word or an index); unknown words mean "content".
pub fn layout_of(v: &Value) -> usize {
    match v {
        Value::Number(n) => n.as_u64().map_or(1, |n| (n as usize).min(5)),
        Value::String(s) => match s.trim().to_lowercase().as_str() {
            "title" | "title slide" => 0,
            "section" | "section header" => 2,
            "two" | "two content" | "two_content" | "comparison" => 3,
            "picture" | "picture with caption" | "image" => 4,
            "blank" => 5,
            _ => 1,
        },
        _ => 1,
    }
}

/// The slides in the answer: an array, or an object with a `slides` array. Anything else is an
/// error, so the user sees that the AI did not answer in the shape asked.
pub fn parse(a: &Answer) -> Result<Vec<DraftSlide>, String> {
    let mut v = a.json.clone();
    if v.is_null() {
        // A model that wrapped the array in prose.
        if let (Some(i), Some(j)) = (a.text.find('['), a.text.rfind(']')) {
            v = serde_json::from_str(&a.text[i..=j]).unwrap_or(Value::Null);
        }
    }
    let arr = match &v {
        Value::Array(a) => a.clone(),
        Value::Object(o) => o.get("slides").and_then(Value::as_array).cloned().unwrap_or_default(),
        _ => vec![],
    };
    let slides: Vec<DraftSlide> = arr
        .iter()
        .filter_map(|s| {
            let s = s.as_object()?;
            let str_of = |k: &str| s.get(k).and_then(Value::as_str).unwrap_or("").trim().to_string();
            let bullets = match s.get("bullets") {
                Some(Value::Array(b)) => b.iter().filter_map(Value::as_str).map(|b| b.trim().to_string()).filter(|b| !b.is_empty()).collect(),
                Some(Value::String(b)) => b.lines().map(|b| b.trim().to_string()).filter(|b| !b.is_empty()).collect(),
                _ => vec![],
            };
            let d = DraftSlide { layout: s.get("layout").map_or(1, layout_of), title: str_of("title"), bullets, notes: str_of("notes") };
            (!d.title.is_empty() || !d.bullets.is_empty()).then_some(d)
        })
        .collect();
    if slides.is_empty() {
        return Err(crate::i18n::tr("The AI did not answer with slides.").into());
    }
    Ok(slides)
}

/// The text of a deck as an outline: each slide's title, then its other text as lines.
pub fn outline(deck: &Deck) -> String {
    let mut out = String::new();
    for p in &deck.slides {
        for (i, s) in p.shapes.iter().filter_map(|s| s.text.as_ref()).map(|t| t.plain()).filter(|t| !t.trim().is_empty()).enumerate() {
            out += &if i == 0 { format!("# {s}\n") } else { format!("- {}\n", s.replace('\n', "\n- ")) };
        }
    }
    out
}

/// Asks, and reads the answer. `ask` is `ai::ask` with `json=true`; tests pass a stub.
pub fn run(source: &str, ask: impl FnOnce(&str, &str) -> Result<Answer, String>) -> Result<Vec<DraftSlide>, String> {
    if source.trim().is_empty() {
        return Err(crate::i18n::tr("There is no text to make slides from.").into());
    }
    parse(&ask(PROMPT, source)?)
}

/// A slide page for the draft, its placeholders filled in the layout's order.
pub fn page(deck: &mut Deck, d: &DraftSlide) -> Page {
    let mut p = deck.new_slide(d.layout);
    let half = d.bullets.len().div_ceil(2);
    let texts: Vec<String> = match d.layout {
        0 | 2 => vec![d.title.clone(), d.bullets.join(" · ")],
        3 => vec![d.title.clone(), d.bullets[..half].join("\n"), d.bullets[half..].join("\n")],
        4 => vec![d.title.clone(), String::new(), d.bullets.join(" ")],
        5 => vec![],
        _ => vec![d.title.clone(), d.bullets.join("\n")],
    };
    let mut it = texts.into_iter();
    for sh in p.shapes.iter_mut().filter(|sh| sh.ph.is_some()) {
        if let (Some(t), Some(tb)) = (it.next(), sh.text.as_mut()) {
            if !t.is_empty() {
                tb.set_plain(&t);
            }
        }
    }
    p.notes = Notes { part: None, text: d.notes.clone(), orig: String::new() };
    p
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// What the stub provider answers.
    fn stub() -> Result<Answer, String> {
        let j = json!([
            {"layout": "title", "title": "Our trip to Kraków", "bullets": ["Summer 2026"], "notes": "Welcome everyone."},
            {"layout": "content", "title": "Day one", "bullets": ["Old Town", "Wawel castle", "Dinner at Kazimierz"], "notes": "We arrived early."},
            {"layout": "two", "title": "Food", "bullets": ["Pierogi", "Obwarzanek", "Zapiekanka", "Żurek"], "notes": ""},
            {"layout": "nonsense", "title": "Thanks", "bullets": [], "notes": "Questions?"},
        ]);
        Ok(Answer { text: j.to_string(), json: j })
    }

    #[test]
    fn the_stub_providers_json_makes_the_expected_slides() {
        let mut seen = (String::new(), String::new());
        let drafts = run("A trip to Kraków, in summer.", |p, t| {
            seen = (p.to_string(), t.to_string());
            stub()
        })
        .unwrap();
        assert_eq!(seen.0, PROMPT);
        assert_eq!(seen.1, "A trip to Kraków, in summer.");
        assert_eq!(drafts.iter().map(|d| d.layout).collect::<Vec<_>>(), [0, 1, 3, 1]);

        let mut deck = Deck::new(0);
        deck.slides.clear();
        for d in &drafts {
            let p = page(&mut deck, d);
            deck.slides.push(p);
        }
        let text = |i: usize, k: usize| deck.slides[i].shapes.iter().filter(|s| s.ph.is_some()).nth(k).and_then(|s| s.text.as_ref()).map(|t| t.plain()).unwrap_or_default();
        assert_eq!((text(0, 0).as_str(), text(0, 1).as_str()), ("Our trip to Kraków", "Summer 2026"));
        assert_eq!((text(1, 0).as_str(), text(1, 1).as_str()), ("Day one", "Old Town\nWawel castle\nDinner at Kazimierz"));
        assert_eq!((text(2, 1).as_str(), text(2, 2).as_str()), ("Pierogi\nObwarzanek", "Zapiekanka\nŻurek"));
        assert_eq!(deck.slides[0].notes.text, "Welcome everyone.");
        assert_eq!(deck.slides.len(), 4);
        // They save and open again with their notes.
        let back = crate::io::pptx::open(&crate::io::write::save(&deck).unwrap()).unwrap();
        assert_eq!(back.slides.len(), 4);
        assert_eq!(back.slides[3].notes.text, "Questions?");
    }

    #[test]
    fn free_text_is_not_turned_into_slides() {
        let free = Answer { text: "Here are some slides: first, intro. Second, details.".into(), json: Value::Null };
        assert!(parse(&free).is_err());
        let empty = Answer { text: "[]".into(), json: json!([]) };
        assert!(parse(&empty).is_err());
        assert!(run("  ", |_, _| unreachable!()).is_err());
        // An answer that is an object holding the array, or an array inside prose, is read.
        let wrapped = Answer { text: String::new(), json: json!({"slides": [{"title": "A", "bullets": "x\ny"}]}) };
        assert_eq!(parse(&wrapped).unwrap()[0].bullets, ["x", "y"]);
        let prose = Answer { text: "Sure! [{\"title\": \"B\"}] Hope it helps.".into(), json: Value::Null };
        assert_eq!(parse(&prose).unwrap()[0].title, "B");
        // The AI's error goes through as it is (no key, European AI only).
        assert_eq!(run("text", |_, _| Err("European AI only is on".into())).unwrap_err(), "European AI only is on");
    }
}
