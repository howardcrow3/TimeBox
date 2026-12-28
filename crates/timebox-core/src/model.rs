use serde::{Deserialize, Serialize};

macro_rules! text_enum {
    ($(#[$m:meta])* $name:ident { $($var:ident = $text:literal),+ $(,)? }) => {
        $(#[$m])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
        #[serde(rename_all = "lowercase")]
        pub enum $name { $($var),+ }
        impl $name {
            pub fn as_str(self) -> &'static str { match self { $(Self::$var => $text),+ } }
            pub fn parse(s: &str) -> Option<Self> { match s { $($text => Some(Self::$var),)+ _ => None } }
        }
    };
}

text_enum!(
    /// What sort of place a task came from.
    Kind { Mail = "mail", Ai = "ai", Own = "own" }
);
text_enum!(
    /// `Working` means an AI has the task and the person has nothing to do on it.
    State { Open = "open", Working = "working", Done = "done" }
);
text_enum!(
    /// Who wrote a line of history.
    Who { You = "you", Ai = "ai", Other = "other" }
);

text_enum!(
    /// How often a finished task comes back.
    Repeat { Daily = "daily", Weekdays = "weekdays", Weekly = "weekly", Monthly = "monthly", Yearly = "yearly" }
);

/// An email or message written for the person to check. It is never sent without them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Draft {
    pub service: String,
    pub to: String,
    pub body: String,
}

/// All times are milliseconds since 1970.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Item {
    pub id: String,
    pub title: String,
    /// What the person needs to do.
    pub ask: String,
    pub kind: Kind,
    /// The connector it came from, such as `gmail`. Empty for the person's own tasks.
    pub service: String,
    /// The connector's own id for it, such as a mail thread. One task per service and reference.
    pub reference: String,
    pub project: String,
    pub from: String,
    pub url: String,
    pub icon: String,
    pub state: State,
    /// 1 is most urgent, 3 least. A starred task is 1.
    pub priority: u8,
    pub due: Option<i64>,
    /// Due some time that day. `due` is then the end of the day.
    pub all_day: bool,
    pub repeat: Option<Repeat>,
    /// The person's own list it is on, if any.
    pub list: Option<String>,
    pub steps: Vec<Step>,
    pub snooze_until: Option<i64>,
    pub options: Vec<String>,
    pub draft: Option<Draft>,
    pub created_at: i64,
    pub activity_at: i64,
    pub done_at: Option<i64>,
    /// AI services the person let in can see it from elsewhere.
    pub shared: bool,
}

/// Someone who shares the tasks. `keys` is for the sync client.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Member {
    pub id: String,
    /// `device`, `recovery` or `ai`.
    pub role: String,
    pub name: String,
    pub keys: String,
    pub since: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Step {
    pub id: String,
    pub title: String,
    pub done: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct List {
    pub id: String,
    pub name: String,
}

/// A mailbox or other service the person signed in to. Its password or token is in the system
/// keychain, never here.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Account {
    pub id: String,
    pub service: String,
    pub address: String,
    /// When it was last read without a problem.
    pub checked_at: Option<i64>,
    pub problem: String,
}

/// Everything the person can change about a task in one go.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Edit {
    pub title: String,
    pub priority: u8,
    pub due: Option<i64>,
    pub all_day: bool,
    pub repeat: Option<Repeat>,
    pub list: Option<String>,
}

/// What a connector, or the person, gives to make a task.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NewItem {
    pub title: String,
    pub ask: String,
    pub kind: Kind,
    #[serde(default)]
    pub service: String,
    #[serde(default)]
    pub reference: String,
    #[serde(default)]
    pub project: String,
    #[serde(default)]
    pub from: String,
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub icon: String,
    #[serde(default = "normal_priority")]
    pub priority: u8,
    #[serde(default)]
    pub due: Option<i64>,
    #[serde(default)]
    pub all_day: bool,
    #[serde(default)]
    pub options: Vec<String>,
    #[serde(default)]
    pub draft: Option<Draft>,
}

fn normal_priority() -> u8 {
    2
}

impl NewItem {
    pub fn own(title: &str) -> Self {
        Self {
            title: title.into(),
            ask: String::new(),
            kind: Kind::Own,
            service: String::new(),
            reference: String::new(),
            project: String::new(),
            from: String::new(),
            url: String::new(),
            icon: String::new(),
            priority: 3,
            due: None,
            all_day: false,
            options: vec![],
            draft: None,
        }
    }
}

/// One line of a task's history.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Entry {
    pub id: String,
    pub at: i64,
    pub who: Who,
    pub name: String,
    pub text: String,
    /// Read from the service the task came from, not written in TimeBox.
    pub imported: bool,
}
