use serde_json::{json, Value};
use timebox_core::{Kind, NewItem, State, Store, Who};

use crate::Server;

fn server() -> Server {
    let mut s = Server::new(Store::in_memory().unwrap());
    let hello = json!({ "id": 1, "method": "initialize", "params": { "protocolVersion": "2025-06-18", "clientInfo": { "name": "claude-ai" } } });
    let answer = s.answer(&hello).unwrap();
    assert_eq!(answer["result"]["protocolVersion"], "2025-06-18");
    s
}

fn call(s: &mut Server, name: &str, args: Value) -> Result<Value, String> {
    let ask =
        json!({ "id": 7, "method": "tools/call", "params": { "name": name, "arguments": args } });
    let r = s.answer(&ask).unwrap()["result"].clone();
    let text = r["content"][0]["text"].as_str().unwrap().to_string();
    if r["isError"] == true {
        return Err(text);
    }
    Ok(serde_json::from_str(&text).unwrap())
}

#[test]
fn a_question_goes_to_the_person_and_the_reply_comes_back_once() {
    let mut s = server();
    let made = call(&mut s, "add_task", json!({ "title": "Pick a logo", "ask": "Which one?", "project": "Site", "options": ["A", "B"], "due": "2027-01-08" })).unwrap();
    let id = made["id"].as_str().unwrap().to_string();
    let i = s.store.item(&id).unwrap();
    assert_eq!((i.kind, i.state, i.all_day), (Kind::Ai, State::Open, true));
    assert_eq!((i.service.as_str(), i.from.as_str()), ("claude", "Claude"));
    assert_eq!(i.options, ["A", "B"]);
    let none = call(&mut s, "read_replies", json!({})).unwrap();
    assert_eq!(none["tasks"], json!([]));

    s.store.reply(&id, "B, but bigger").unwrap();
    assert_eq!(s.store.item(&id).unwrap().state, State::Working);
    let r = call(&mut s, "read_replies", json!({ "project": "site" })).unwrap();
    assert_eq!(r["tasks"][0]["replies"][0]["text"], "B, but bigger");
    let other = call(&mut s, "read_replies", json!({ "project": "Else" })).unwrap();
    assert_eq!(other["tasks"], json!([]));

    call(
        &mut s,
        "update_task",
        json!({ "id": id, "note": "Made B bigger", "ask": "Good now?" }),
    )
    .unwrap();
    let i = s.store.item(&id).unwrap();
    assert_eq!(
        (i.state, i.ask.as_str(), i.options.len()),
        (State::Open, "Good now?", 0)
    );
    s.store.reply(&id, "Yes").unwrap();
    let r = call(&mut s, "read_replies", json!({})).unwrap();
    assert_eq!(r["tasks"][0]["replies"].as_array().unwrap().len(), 1);
    call(
        &mut s,
        "update_task",
        json!({ "id": id, "note": "Done", "done": true }),
    )
    .unwrap();
    assert_eq!(s.store.item(&id).unwrap().state, State::Done);
    let r = call(&mut s, "read_replies", json!({})).unwrap();
    assert_eq!(r["tasks"], json!([]));
}

#[test]
fn a_plain_to_do_is_the_persons_own() {
    let mut s = server();
    let made = call(
        &mut s,
        "add_task",
        json!({ "title": "Renew the domain", "due": "2027-01-08T15:00", "important": true }),
    )
    .unwrap();
    let i = s.store.item(made["id"].as_str().unwrap()).unwrap();
    assert_eq!((i.kind, i.priority, i.all_day), (Kind::Own, 1, false));
    let open = call(&mut s, "list_tasks", json!({ "search": "DOMAIN" })).unwrap();
    assert_eq!(open["tasks"][0]["due"], "2027-01-08T15:00");
    let bad = call(&mut s, "add_task", json!({ "title": "x", "due": "Friday" }));
    assert!(bad.unwrap_err().contains("2027-01-08"));
    assert!(call(
        &mut s,
        "add_task",
        json!({ "title": "x", "url": "file:///etc/passwd" })
    )
    .is_err());
    assert_eq!(s.store.items().unwrap().len(), 1);
}

#[test]
fn the_text_of_emails_is_never_given() {
    let mut s = server();
    let mail = NewItem {
        kind: Kind::Mail,
        service: "gmail".into(),
        reference: "r".into(),
        ..NewItem::own("Your order")
    };
    let id = s.store.put(&mail).unwrap().id;
    s.store
        .import_entry(&id, "m1", 5, Who::Other, "Dana", "The secret plan")
        .unwrap();
    let got = call(&mut s, "get_task", json!({ "id": id })).unwrap();
    assert_eq!(got["history"][0]["who"], "Dana");
    assert!(!got.to_string().contains("secret"));
}

#[test]
fn talks_line_by_line_and_survives_nonsense() {
    let input = "{\"jsonrpc\":\"2.0\",\"method\":\"notifications/initialized\"}\n\nnonsense\n{\"id\":2,\"method\":\"nope\"}\n{\"id\":3,\"method\":\"tools/list\"}\n";
    let mut out = vec![];
    Server::new(Store::in_memory().unwrap())
        .run(input.as_bytes(), &mut out)
        .unwrap();
    let lines: Vec<Value> = String::from_utf8(out)
        .unwrap()
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    assert_eq!(lines.len(), 3);
    assert_eq!(
        (
            lines[0]["error"]["code"].as_i64(),
            lines[1]["error"]["code"].as_i64()
        ),
        (Some(-32700), Some(-32601))
    );
    assert_eq!(lines[2]["result"]["tools"].as_array().unwrap().len(), 5);
}
