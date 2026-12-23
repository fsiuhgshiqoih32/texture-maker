//! The guide that teaches an AI (or a person) the material language. Built from the same tables
//! that run the language, so it cannot fall behind.

use crate::run::{FUNCTIONS, PRELUDE};

pub fn text() -> String {
    let mut functions = String::new();
    for (group, list) in FUNCTIONS {
        functions += &format!("**{group}**\n");
        let quiet: Vec<&str> = list.iter().filter(|s| s.2.is_empty()).map(|s| s.0).collect();
        for s in list.iter().filter(|s| !s.2.is_empty()) {
            functions += &format!("- `{}({})` {}\n", s.0, s.1, s.2);
        }
        if !quiet.is_empty() {
            functions += &format!("- As usual: {}\n", quiet.iter().map(|q| format!("`{q}`")).collect::<Vec<_>>().join(" "));
        }
        functions.push('\n');
    }
    let mut patterns = String::new();
    let mut about: Vec<&str> = vec![];
    for line in PRELUDE.lines() {
        if let Some(c) = line.strip_prefix("// ") {
            about.push(c);
            continue;
        }
        if let Some(rest) = line.strip_prefix("fn ") {
            let head = rest.split(" {").next().unwrap().split(") =").next().unwrap().trim_end_matches(')');
            patterns += &format!("- `{head})` {}\n", about.join(" "));
        }
        about.clear();
    }
    include_str!("../materials/guide.md").replace("{{functions}}", functions.trim_end()).replace("{{patterns}}", patterns.trim_end())
}
