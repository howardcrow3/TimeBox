use chrono::{DateTime, NaiveDate, NaiveDateTime, NaiveTime, Utc};
use serde_json::{json, Value};
use timebox_core::{Edit, Item, Kind, NewItem, State, Store, StoreError, Who, Zone};

use crate::Client;

type Answer = Result<Value, String>;

const MOST: usize = 100;

pub fn list() -> Value {
    let text = |about: &str| json!({ "type": "string", "description": about });
    let due = text(
        "When it is due, in the person's own time: 2027-01-08, or 2027-01-08T15:00 with a time.",
    );
    let options = json!({ "type": "array", "items": { "type": "string" }, "maxItems": 4, "description": "Short answers the person can press." });
    let id = text("The task's id.");
    let tool = |name: &str,
                title: &str,
                about: &str,
                reads: bool,
                props: Value,
                required: &[&str]| {
        json!({
            "name": name, "title": title, "description": about,
            "inputSchema": { "type": "object", "properties": props, "required": required },
            "annotations": { "readOnlyHint": reads, "destructiveHint": false, "openWorldHint": false },
        })
    };
    json!([
        tool("add_task", "Add a task", "Adds a task to the person's list. Give `ask` when you need something from them before you can go on; leave it out for a plain to-do of their own.", false, json!({
            "title": text("Short, starting with what to do: Renew the domain."),
            "ask": text("What you need from the person, in one or two sentences they can answer."),
            "context": text("What they need to know to answer or do it. Kept as the start of the task's history."),
            "project": text("The Claude project or piece of work it belongs to."),
            "url": text("An https link to the conversation or thing it is about."),
            "due": due, "options": options,
            "important": { "type": "boolean" },
        }), &["title"]),
        tool("read_replies", "Read replies", "What the person has answered to tasks you or another AI asked them about, and nobody has acted on yet.", true, json!({
            "project": text("Only this project."),
        }), &[]),
        tool("update_task", "Update a task", "Adds a line to a task's history and says where it stands. Use it after acting on a reply.", false, json!({
            "id": id,
            "note": text("What you did or found out."),
            "ask": text("A new question. The task goes back to the person's list."),
            "options": options, "due": due,
            "done": { "type": "boolean", "description": "true when nothing is left to do for anyone." },
        }), &["id"]),
        tool("list_tasks", "List tasks", "The person's tasks, most recent first.", true, json!({
            "show": { "type": "string", "enum": ["open", "with_ai", "snoozed", "done"], "description": "open (the default) is what the person has to do now. with_ai is what they handed back." },
            "search": text("Only tasks with these words in them."),
        }), &[]),
        tool("get_task", "Read a task", "One task with its steps and history. The text of emails is left out.", true, json!({ "id": id }), &["id"]),
    ])
}

pub fn call(store: &Store, client: &Client, name: &str, args: &Value) -> Answer {
    match name {
        "add_task" => add(store, client, args),
        "read_replies" => replies(store, args),
        "update_task" => update(store, client, args),
        "list_tasks" => tasks(store, args),
        "get_task" => task(store, args),
        _ => Err(format!("There is no tool called {name}.")),
    }
}

fn say(e: StoreError) -> String {
    e.to_string()
}

fn arg<'a>(args: &'a Value, name: &str) -> &'a str {
    args[name].as_str().unwrap_or_default().trim()
}

fn options(args: &Value) -> Vec<String> {
    let given = args["options"].as_array().into_iter().flatten();
    let given = given.filter_map(|o| o.as_str().map(str::trim));
    given
        .filter(|o| !o.is_empty())
        .take(4)
        .map(str::to_string)
        .collect()
}

/// When, and whether that is a whole day, which a task is due at the end of.
fn due(zone: Zone, args: &Value) -> Result<Option<(i64, bool)>, String> {
    let given = arg(args, "due");
    if given.is_empty() {
        return Ok(None);
    }
    let end = NaiveTime::from_hms_milli_opt(23, 59, 59, 999).unwrap_or_default();
    let day = NaiveDate::parse_from_str(given, "%Y-%m-%d").map(|d| (d.and_time(end), true));
    let time = |f| NaiveDateTime::parse_from_str(given, f).map(|t| (t, false));
    if let Ok((at, whole)) = day
        .or_else(|_| time("%Y-%m-%dT%H:%M"))
        .or_else(|_| time("%Y-%m-%dT%H:%M:%S"))
    {
        return Ok(zone.at(at).map(|at| (at, whole)));
    }
    DateTime::parse_from_rfc3339(given)
        .map(|at| Some((at.timestamp_millis(), false)))
        .map_err(|_| format!("`due` should look like 2027-01-08 or 2027-01-08T15:00, not {given}."))
}

fn add(store: &Store, client: &Client, args: &Value) -> Answer {
    let (ask, url) = (arg(args, "ask"), arg(args, "url"));
    if !url.is_empty() && !url.starts_with("https://") {
        return Err("`url` has to start with https://.".into());
    }
    let due = due(store.zone(), args)?;
    let important = args["important"] == true;
    let mut new = NewItem {
        project: arg(args, "project").into(),
        url: url.into(),
        due: due.map(|d| d.0),
        all_day: due.is_some_and(|d| d.1),
        ..NewItem::own(arg(args, "title"))
    };
    if !ask.is_empty() {
        new.kind = Kind::Ai;
        new.service = client.service.clone();
        new.from = client.name.clone();
        new.ask = ask.into();
        new.options = options(args);
        new.priority = 2;
    }
    if important {
        new.priority = 1;
    }
    let item = store.put(&new).map_err(say)?;
    store.share(&item.id, true).map_err(say)?;
    let context = match arg(args, "context") {
        "" => "Added this task.",
        c => c,
    };
    store
        .add_entry(&item.id, Who::Ai, &client.name, context)
        .map_err(say)?;
    Ok(json!({ "id": item.id }))
}

fn replies(store: &Store, args: &Value) -> Answer {
    let project = arg(args, "project").to_lowercase();
    let mut out = vec![];
    for i in store.items().map_err(say)? {
        let theirs = i.kind == Kind::Ai && i.state == State::Working;
        if !theirs || (!project.is_empty() && i.project.to_lowercase() != project) {
            continue;
        }
        let history = store.history(&i.id).map_err(say)?;
        let mut said: Vec<_> = history
            .iter()
            .rev()
            .take_while(|e| e.who != Who::Ai)
            .filter(|e| e.who == Who::You)
            .map(|e| json!({ "at": time(store.zone(), e.at), "text": e.text }))
            .collect();
        if said.is_empty() {
            continue;
        }
        said.reverse();
        out.push(json!({ "id": i.id, "title": i.title, "project": i.project, "asked": i.ask, "replies": said }));
    }
    Ok(json!({ "tasks": out }))
}

fn update(store: &Store, client: &Client, args: &Value) -> Answer {
    let id = arg(args, "id");
    let (note, ask) = (arg(args, "note"), arg(args, "ask"));
    let (due, done) = (due(store.zone(), args)?, args["done"] == true);
    if note.is_empty() && ask.is_empty() && due.is_none() && !done {
        return Err("Give a note, an ask, a due date or done.".into());
    }
    if !ask.is_empty() && done {
        return Err("A task that asks something is not done. Give one or the other.".into());
    }
    let item = store.item(id).map_err(say)?;
    if !ask.is_empty() && item.kind == Kind::Mail {
        return Err("This task is about an email. Add a task of your own to ask something.".into());
    }
    if let Some((at, all_day)) = due {
        let edit = Edit {
            title: item.title,
            priority: item.priority,
            due: Some(at),
            all_day,
            repeat: item.repeat,
            list: item.list,
        };
        store.edit(id, &edit).map_err(say)?;
    }
    if !note.is_empty() {
        store
            .add_entry(id, Who::Ai, &client.name, note)
            .map_err(say)?;
    }
    if !ask.is_empty() {
        store
            .ask(id, &client.service, &client.name, ask, &options(args))
            .map_err(say)?;
    }
    if done {
        store.finish(id).map_err(say)?;
    }
    Ok(json!({ "id": id, "state": store.item(id).map_err(say)?.state }))
}

fn tasks(store: &Store, args: &Value) -> Answer {
    let now = Utc::now().timestamp_millis();
    let show = match arg(args, "show") {
        "" => "open",
        s => s,
    };
    let search = arg(args, "search").to_lowercase();
    let found: Vec<Value> = store
        .items()
        .map_err(say)?
        .iter()
        .filter(|i| {
            let place = match i.state {
                State::Done => "done",
                _ if i.snooze_until.is_some_and(|s| s > now) => "snoozed",
                State::Working => "with_ai",
                State::Open => "open",
            };
            let words = [&i.title, &i.ask, &i.from, &i.project].map(|w| w.to_lowercase());
            place == show && words.iter().any(|w| w.contains(&search))
        })
        .map(|i| brief(store.zone(), i))
        .collect();
    let left = found.len().saturating_sub(MOST);
    let found: Vec<Value> = found.into_iter().take(MOST).collect();
    Ok(json!({ "tasks": found, "not_shown": left }))
}

fn task(store: &Store, args: &Value) -> Answer {
    let item = store.item(arg(args, "id")).map_err(say)?;
    let mut out = brief(store.zone(), &item);
    out["steps"] = item
        .steps
        .iter()
        .map(|s| json!({ "title": s.title, "done": s.done }))
        .collect();
    out["history"] = store
        .history(&item.id)
        .map_err(say)?
        .iter()
        .map(|e| {
            let text = if e.imported && item.kind == Kind::Mail {
                "(an email, which TimeBox keeps to itself)"
            } else {
                &e.text
            };
            json!({ "at": time(store.zone(), e.at), "who": e.name, "text": text })
        })
        .collect();
    Ok(out)
}

fn brief(zone: Zone, i: &Item) -> Value {
    let mut out = json!({ "id": i.id, "title": i.title, "added": time(zone, i.created_at) });
    for (name, value) in [
        ("ask", &i.ask),
        ("from", &i.from),
        ("project", &i.project),
        ("url", &i.url),
    ] {
        if !value.is_empty() {
            out[name] = json!(value);
        }
    }
    if let Some(due) = i.due {
        let day = time(zone, due);
        out["due"] = json!(if i.all_day { &day[..10] } else { &day });
    }
    if i.priority == 1 {
        out["important"] = json!(true);
    }
    out
}

fn time(zone: Zone, ms: i64) -> String {
    zone.clock(ms)
        .map(|t| t.format("%Y-%m-%dT%H:%M").to_string())
        .unwrap_or_else(|| "0000-00-00".into())
}
