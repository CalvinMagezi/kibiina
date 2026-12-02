//! The recovery card (spec 06): one page, made when the circle is created,
//! that lets someone who was not there get the data back. Plain words.

/// What goes on the card.
pub struct Card<'a> {
    /// What this circle is, in the owner's words.
    pub circle_name: &'a str,
    /// Where the shared folder or store is, in the owner's words.
    pub store_hint: &'a str,
    /// The recovery phrase: the secret part.
    pub words: &'a [String],
}

const STEPS: [&str; 5] = [
    "Get a phone or computer that has Kibiina on it. Ask the person who looks after it if you are not sure.",
    "Open the folder named under \"Where it is kept\" above, so this device can reach it.",
    "In Kibiina choose \"Get my records back\" (on the command line: kibiina restore --folder <that folder>).",
    "Type the eight words, in order, when asked. Only the first four letters of each word are needed.",
    "Wait. When it says it is done, your records are here. Tell the person who looks after the circle, so they can remove the lost device.",
];

/// The card as plain text for a terminal or a message.
pub fn card_text(c: &Card) -> String {
    let mut s = String::new();
    s.push_str("KIBIINA RECOVERY CARD\n");
    s.push_str("=====================\n\n");
    s.push_str(&format!("What this is: {}\n", c.circle_name));
    s.push_str(&format!("Where it is kept: {}\n\n", c.store_hint));
    s.push_str("THE EIGHT WORDS (secret: keep this part away from the folder, and do not photograph it)\n\n");
    for (i, w) in c.words.iter().enumerate() {
        s.push_str(&format!("  {}. {w}\n", i + 1));
    }
    s.push_str("\nIf you lose every device AND this card, nothing can bring the records back.\n");
    s.push_str("Anyone who has the words and can reach the folder can read everything.\n\n");
    s.push_str("TO GET YOUR RECORDS BACK\n\n");
    for (i, step) in STEPS.iter().enumerate() {
        s.push_str(&format!("  {}. {step}\n", i + 1));
    }
    s
}

fn esc(t: &str) -> String {
    t.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// A page to print: large type, the words separate from the instructions so
/// the page can be cut in two and the halves kept apart.
pub fn card_html(c: &Card) -> String {
    let words: String = c
        .words
        .iter()
        .enumerate()
        .map(|(i, w)| format!("<li><span>{}</span> {}</li>", i + 1, esc(w)))
        .collect();
    let steps: String = STEPS
        .iter()
        .map(|s| format!("<li>{}</li>", esc(s)))
        .collect();
    format!(
        "<!doctype html><html lang=\"en\"><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width,initial-scale=1\"><title>Kibiina recovery card</title>\
<style>body{{font:18px/1.5 system-ui,sans-serif;max-width:40rem;margin:2rem auto;padding:0 1rem;color:#111;background:#fff}}\
h1{{font-size:1.6rem}}.words{{columns:2;font-size:1.6rem;font-weight:700;padding:1rem 1rem 1rem 2.5rem;border:3px solid #111;list-style:none;margin:1rem 0}}\
.words span{{display:inline-block;width:2rem;color:#555;font-weight:400}}.cut{{border-top:2px dashed #888;margin:2rem 0;text-align:center;color:#555;font-size:.9rem}}\
@media print{{body{{margin:0}}}}</style></head><body>\
<h1>Recovery card: {name}</h1><p><b>Where it is kept:</b> {hint}</p>\
<p><b>The eight words.</b> Secret. Keep this part somewhere safe and away from the folder. Do not photograph it.</p>\
<ol class=\"words\">{words}</ol>\
<p>If you lose every device and this card, nothing can bring the records back. Anyone with the words who can reach the folder can read everything.</p>\
<div class=\"cut\">cut here: the instructions below are not secret</div>\
<h2>To get your records back</h2><ol>{steps}</ol></body></html>\n",
        name = esc(c.circle_name),
        hint = esc(c.store_hint),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_card_names_every_word_and_escapes_the_owners_text() {
        let words: Vec<String> = (1..=8).map(|i| format!("word{i}")).collect();
        let card = Card {
            circle_name: "Farm <records> & more",
            store_hint: "the \"Drive\" folder",
            words: &words,
        };
        let t = card_text(&card);
        assert!(t.contains("8. word8") && t.contains("TO GET YOUR RECORDS BACK"));
        let h = card_html(&card);
        assert!(h.contains("Farm &lt;records&gt; &amp; more") && h.contains("&quot;Drive&quot;"));
        assert!(!h.contains("<records>"));
        assert_eq!(h.matches("<li><span>").count(), 8);
    }
}
