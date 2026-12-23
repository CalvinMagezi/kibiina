//! The tables of `docs/app/ENGINE_CONTRACT.md`, written from the contract, so
//! the page cannot say something the code does not.

use std::fmt::Write;

use crate::contract::{
    ATTENTION, COMMANDS, DOCTOR_CHECKS, DOCTOR_FIXES, ERRORS, EVENTS, Field, SKIP_REASONS, STEPS,
    Type,
};

/// The markers around the generated part of the page.
pub const BEGIN: &str =
    "<!-- begin generated: KIBIINA_UPDATE_DOCS=1 cargo test -p kibiina-engine -->";
pub const END: &str = "<!-- end generated -->";

fn type_name(ty: Type) -> String {
    match ty {
        Type::Str => "string".into(),
        Type::Uint => "number".into(),
        Type::Bool => "true or false".into(),
        Type::Strs => "list of strings".into(),
        Type::OneOf(words) => words
            .iter()
            .map(|w| format!("`{w}`"))
            .collect::<Vec<_>>()
            .join(", "),
        Type::Obj(f) => format!("object of {}", fields(f)),
        Type::List(f) => format!("list of objects of {}", fields(f)),
    }
}

/// `name: type` for each field. A `?` marks one that may be left out, and a
/// `*` one that is secret.
fn fields(list: &[Field]) -> String {
    if list.is_empty() {
        return "nothing".into();
    }
    let parts: Vec<String> = list
        .iter()
        .map(|f| {
            format!(
                "`{}{}{}` ({})",
                f.name,
                if f.required { "" } else { "?" },
                if f.secret { "*" } else { "" },
                type_name(f.ty)
            )
        })
        .collect();
    parts.join(", ")
}

fn words(list: &[&str]) -> String {
    list.iter()
        .map(|w| format!("`{w}`"))
        .collect::<Vec<_>>()
        .join(", ")
}

/// The whole generated part.
pub fn tables() -> String {
    let mut s = String::new();
    s.push_str("## Commands\n\n`?` marks a value that may be left out. `*` marks a secret.\n\n");
    for c in COMMANDS {
        let _ = writeln!(s, "### `{}`\n\n{}\n", c.name, c.about);
        let _ = writeln!(s, "- Sends: {}", fields(c.params));
        let _ = writeln!(s, "- Gets: {}", fields(c.result));
        if !c.events.is_empty() {
            let _ = writeln!(s, "- Meanwhile: {}", words(c.events));
        }
        s.push('\n');
    }
    s.push_str("## Events\n\n");
    for e in EVENTS {
        let _ = writeln!(
            s,
            "- `{}`: {} Carries {}.",
            e.name,
            e.about,
            fields(e.params)
        );
    }
    s.push_str("\n## Error codes\n\n");
    for e in ERRORS {
        let params = if e.params.is_empty() {
            String::new()
        } else {
            format!(" Carries {}.", words(e.params))
        };
        let _ = writeln!(s, "- `{}`: {}{params}", e.code, e.about);
    }
    let _ = writeln!(s, "\n## Attention codes\n\n{}.", words(ATTENTION));
    let _ = writeln!(s, "\n## Progress steps\n\n{}.", words(STEPS));
    let _ = writeln!(
        s,
        "\n## Why a file was left out\n\n{}.",
        words(SKIP_REASONS)
    );
    let _ = writeln!(s, "\n## Doctor checks\n\n{}.", words(DOCTOR_CHECKS));
    let _ = writeln!(s, "\n## Doctor fixes\n\n{}.", words(DOCTOR_FIXES));
    s
}
