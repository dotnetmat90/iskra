//! What Whisper writes, made into what the user meant: hesitations ("hm", "yyy", "ooh", "um")
//! and the sentences Whisper makes up from silence or noise ("Dziękuję za obejrzenie", "Thanks for
//! watching", subtitle credits) go. With `keep_fillers` only the made-up sentences go.

/// Whole sentences Whisper invents from silence, learnt from subtitled videos.
const MADE_UP: [&str; 12] = [
    "dziękuję za uwagę",
    "dziękuję za obejrzenie",
    "dzięki za obejrzenie",
    "dziękuję",
    "napisy stworzone przez społeczność amara.org",
    "napisy wykonane przez",
    "zapraszam na kolejny odcinek",
    "thank you for watching",
    "thanks for watching",
    "thank you",
    "please subscribe",
    "subtitles by the amara.org community",
];

pub fn clean(text: &str, keep_fillers: bool) -> String {
    let sentences = split_sentences(text);
    // A made-up sentence alone is all Whisper heard; among others it is real ("dziękuję" in a mail).
    let alone = sentences.len() == 1;
    let kept: Vec<&str> = sentences
        .into_iter()
        .filter(|s| {
            let plain = plain(s);
            !(plain.contains("amara.org") || (alone && MADE_UP.contains(&plain.as_str())) || plain.is_empty())
        })
        .collect();
    let text = kept.join(" ");
    if keep_fillers {
        return text;
    }
    drop_fillers(&text)
}

/// Lowercase, without the punctuation around words.
fn plain(s: &str) -> String {
    s.to_lowercase().trim_matches(|c: char| !c.is_alphanumeric()).replace(['!', '?', ','], "")
}

fn split_sentences(text: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut start = 0;
    let chars: Vec<(usize, char)> = text.char_indices().collect();
    for (k, &(i, c)) in chars.iter().enumerate() {
        let end_here = matches!(c, '.' | '!' | '?' | '…') && chars.get(k + 1).is_none_or(|&(_, n)| n.is_whitespace());
        if end_here {
            out.push(text[start..i + c.len_utf8()].trim());
            start = i + c.len_utf8();
        }
    }
    if !text[start..].trim().is_empty() {
        out.push(text[start..].trim());
    }
    out.into_iter().filter(|s| !s.is_empty()).collect()
}

/// "hmmm" → "hm", "ooooh" → "oh": the word with each run of a letter made one; and whether any
/// letter was repeated.
fn squeeze(word: &str) -> (String, bool) {
    let mut out = String::new();
    let mut repeated = false;
    for c in word.chars() {
        if out.ends_with(c) {
            repeated = true;
        } else {
            out.push(c);
        }
    }
    (out, repeated)
}

fn is_filler(word: &str) -> bool {
    let w = word.to_lowercase();
    let w = w.trim_matches(|c: char| !c.is_alphanumeric());
    if w.is_empty() {
        return false;
    }
    let (s, repeated) = squeeze(w);
    // Always hesitation, in Polish or English.
    const ALWAYS: [&str; 16] = ["hm", "m", "um", "uhm", "uh", "erm", "er", "eh", "ehm", "e", "y", "ym", "yhm", "yh", "mhm", "hmm"];
    // Words when said once ("a", "o", "oh", "ah"), hesitation when drawn out ("aaa", "ooh").
    const DRAWN_OUT: [&str; 6] = ["a", "o", "oh", "ah", "aa", "eh"];
    ALWAYS.contains(&s.as_str()) || (repeated && DRAWN_OUT.contains(&s.as_str()))
}

fn drop_fillers(text: &str) -> String {
    let mut words: Vec<String> = Vec::new();
    // Whether the next kept word starts a sentence (so takes a capital letter).
    let mut sentence_start = true;
    let mut capitalize = false;
    for word in text.split_whitespace() {
        if is_filler(word) {
            let ends = word.ends_with(['.', '!', '?', '…']);
            if ends {
                // "...so. Hmm." keeps the full stop on the word before.
                if let Some(last) = words.last_mut() {
                    let trimmed = last.trim_end_matches([',', ';', ':']).to_string();
                    *last = if trimmed.ends_with(['.', '!', '?', '…']) { trimmed } else { trimmed + "." };
                }
                sentence_start = true;
            }
            capitalize |= sentence_start;
            continue;
        }
        let mut w = word.to_string();
        if capitalize {
            let mut cs = w.chars();
            if let Some(first) = cs.next() {
                w = first.to_uppercase().chain(cs).collect();
            }
            capitalize = false;
        }
        sentence_start = w.ends_with(['.', '!', '?', '…']);
        words.push(w);
    }
    words.join(" ")
}

#[cfg(test)]
mod tests {
    use super::clean;

    #[test]
    fn drops_hesitation() {
        assert_eq!(clean("Hmm, so I think we should go.", false), "So I think we should go.");
        assert_eq!(clean("Yyy, wyślij to jutro. Eee.", false), "Wyślij to jutro.");
        assert_eq!(clean("Ooh, I see, um, that works.", false), "I see, that works.");
        assert_eq!(clean("Mmm... no dobrze.", false), "No dobrze.");
        // Real words stay: "a", "o", "oh" said once.
        assert_eq!(clean("Kot a pies. Oh, nice.", false), "Kot a pies. Oh, nice.");
        assert_eq!(clean("Hmm, um, ok", true), "Hmm, um, ok");
    }

    #[test]
    fn drops_what_whisper_makes_up_from_silence() {
        assert_eq!(clean("Dziękuję za obejrzenie!", false), "");
        assert_eq!(clean(" Thanks for watching.", false), "");
        assert_eq!(clean("Napisy stworzone przez społeczność Amara.org", true), "");
        assert_eq!(clean("Wyślij to. Napisy stworzone przez społeczność Amara.org", false), "Wyślij to.");
        // Among other sentences it is what was said.
        assert_eq!(clean("Dziękuję. Do zobaczenia jutro.", false), "Dziękuję. Do zobaczenia jutro.");
    }
}
