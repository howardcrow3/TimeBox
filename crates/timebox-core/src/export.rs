//! Everything in the list as a table that Excel, Numbers and Google Sheets open.
use std::collections::HashMap;

use crate::{Store, StoreError};

const HEAD: [&str; 12] = [
    "Task",
    "What it needs",
    "State",
    "List",
    "Due",
    "Repeats",
    "Important",
    "Steps",
    "From",
    "Added",
    "Finished",
    "History",
];

impl Store {
    pub fn export(&self) -> Result<String, StoreError> {
        let lists: HashMap<String, String> =
            self.lists()?.into_iter().map(|l| (l.id, l.name)).collect();
        let time = |ms: i64, how: &str| {
            let clock = self.zone().clock(ms);
            clock.map_or(String::new(), |t| t.format(how).to_string())
        };
        let minute = |ms| time(ms, "%Y-%m-%d %H:%M");
        // The mark tells Excel that the text is UTF-8.
        let mut out = format!("\u{feff}{}\r\n", HEAD.join(","));
        for i in self.items()? {
            let steps = i.steps.iter().map(|s| {
                let mark = if s.done { "x" } else { " " };
                format!("[{mark}] {}", s.title)
            });
            let history = self.history(&i.id)?.into_iter();
            let history = history.map(|e| format!("{} {}: {}", minute(e.at), e.name, e.text));
            let due = |d| {
                time(
                    d,
                    if i.all_day {
                        "%Y-%m-%d"
                    } else {
                        "%Y-%m-%d %H:%M"
                    },
                )
            };
            let row = [
                i.title.clone(),
                i.ask.clone(),
                i.state.as_str().into(),
                i.list
                    .as_ref()
                    .and_then(|l| lists.get(l))
                    .cloned()
                    .unwrap_or_default(),
                i.due.map(due).unwrap_or_default(),
                i.repeat.map_or("", |r| r.as_str()).into(),
                if i.priority == 1 { "yes" } else { "" }.into(),
                steps.collect::<Vec<_>>().join("\n"),
                [i.project.as_str(), i.from.as_str(), i.service.as_str()]
                    .into_iter()
                    .find(|s| !s.is_empty())
                    .unwrap_or_default()
                    .into(),
                minute(i.created_at),
                i.done_at.map(minute).unwrap_or_default(),
                history.collect::<Vec<_>>().join("\n\n"),
            ];
            out.push_str(&row.map(|c| cell(&c)).join(","));
            out.push_str("\r\n");
        }
        Ok(out)
    }
}

/// An email can be named like a formula. The quote mark in front makes a spreadsheet show it as text.
fn cell(text: &str) -> String {
    let formula = text.starts_with(['=', '+', '-', '@', '\t', '\r']);
    let mark = if formula { "'" } else { "" };
    format!("\"{mark}{}\"", text.replace('"', "\"\""))
}

#[cfg(test)]
mod tests {
    use crate::{NewItem, Store, Zone};

    #[test]
    fn a_task_is_one_row_with_its_steps_and_history() {
        let mut s = Store::in_memory().unwrap();
        s.set_zone(Zone::named("America/Los_Angeles").unwrap());
        let due = Some(1_800_000_000_000);
        let i = s
            .put(&NewItem {
                due,
                ..NewItem::own("Buy \"blue\" paint, 2 l")
            })
            .unwrap();
        s.add_step(&i.id, "Measure").unwrap();
        s.reply(&i.id, "The matt one").unwrap();
        s.finish(&i.id).unwrap();
        let out = s.export().unwrap();
        assert!(out.starts_with("\u{feff}Task,What it needs,State,"));
        assert!(out.contains("\r\n\"Buy \"\"blue\"\" paint, 2 l\",\"\",\"done\",\"\",\"2027-01-15 00:00\",\"\",\"\",\"[ ] Measure\","));
        assert!(out.contains("You: The matt one"));
    }

    #[test]
    fn a_title_is_never_a_formula() {
        let s = Store::in_memory().unwrap();
        s.put(&NewItem::own("=HYPERLINK(\"x\")")).unwrap();
        assert!(s
            .export()
            .unwrap()
            .contains("\r\n\"'=HYPERLINK(\"\"x\"\")\","));
    }
}
