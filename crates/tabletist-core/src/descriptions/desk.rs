//! The descriptions on screen: the Structure view's part, the form that
//! edits a description or a guidance, and the form that shares one. Data
//! only: the interface draws them and the app makes the changes.

use crate::approvals::{Audience, Shaped, Subject};
use crate::connections::target::Target;
use crate::descriptions::{Guidance, Key, Standing, Words};
use crate::model::ConnTabId;

/// What the description form edits.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Describing {
    /// The table's own description.
    Table,
    /// A column's.
    Column(String),
    /// A guidance: a new one (`base` `None`) or the one the file had.
    Guidance {
        id: String,
        base: Option<Box<Guidance>>,
    },
}

/// The form that edits a description of the table `key` of `tab`'s
/// connection, or a guidance about it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DescribeForm {
    /// This form's own id: a save's answer is taken only by the form
    /// that sent it.
    pub form: u64,
    pub tab: ConnTabId,
    pub connection: String,
    pub key: Key,
    /// The table's name as the view shows it.
    pub table: String,
    pub what: Describing,
    /// A guidance's title.
    pub title: String,
    pub text: String,
    /// A guidance's objects, one a line: `schema.table` or
    /// `schema.table.column`.
    pub about: String,
    /// The text the file had when the form opened: a save is made over it
    /// only.
    pub base: String,
    pub message: Option<String>,
}

/// Why a description cannot be shared now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Blocked {
    /// The approvals are not read yet.
    NotRead,
    /// The connection reaches nothing programs may be given.
    NoTarget,
    /// The table is in another database than the one programs reach.
    OtherDatabase,
    /// The shape of an object is not known yet: its columns are read.
    Waiting,
    /// An object a guidance names is not found.
    NotFound,
    /// A connection it attaches is no longer saved: what the window
    /// reaches is not what an approval would name.
    Unattached,
    /// The window reached the connection as it was before a change: the
    /// shapes it read are of another target. Opened again, it reads them
    /// for this one.
    Reopen,
}

/// The form that shares a description: its exact words, where it goes,
/// and a box for each audience.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShareForm {
    pub tab: ConnTabId,
    /// The object tab it was opened from.
    pub object: crate::model::TabId,
    pub connection: String,
    /// The connection's name, for the words.
    pub connection_name: String,
    pub subject: Subject,
    /// What it describes, as the view shows it: `orders`, `orders.total`,
    /// or a guidance's title.
    pub described: String,
    pub words: Words,
    /// Each object's shape now; `None` while one is read.
    pub shape: Option<Vec<Shaped>>,
    pub target: Option<Target>,
    pub programs: bool,
    pub ask: bool,
    pub was: [(Audience, Standing); 2],
    /// Whether the connection is at Read for programs now: elsewhere a
    /// description shared with programs waits.
    pub read: bool,
    pub blocked: Option<Blocked>,
    /// What it shows changed since it was opened, or since Save was last
    /// pressed: Save shares nothing until it is pressed again over what
    /// it shows now.
    pub changed: bool,
}

impl ShareForm {
    /// Whether `other` shows the same: the words, where they go and what
    /// they are bound to. Two forms that do approve the same.
    pub fn shows_as(&self, other: &ShareForm) -> bool {
        self.connection == other.connection
            && self.connection_name == other.connection_name
            && self.subject == other.subject
            && self.described == other.described
            && self.words == other.words
            && self.shape == other.shape
            && self.target == other.target
            && self.read == other.read
            && self.blocked == other.blocked
            && self.was == other.was
    }

    /// Takes what `now` shows, keeping the boxes as they were ticked.
    pub fn take(&mut self, now: ShareForm) {
        let (programs, ask) = (self.programs, self.ask);
        *self = ShareForm {
            programs,
            ask,
            changed: true,
            ..now
        };
    }

    /// How it stands with `audience` now.
    pub fn standing(&self, audience: Audience) -> Standing {
        self.was
            .iter()
            .find(|(of, _)| *of == audience)
            .map_or(Standing::Private, |(_, standing)| *standing)
    }
}

/// One description or guidance as the Structure view lists it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NoteLine {
    pub subject: Subject,
    /// A column's name, or a guidance's title.
    pub name: String,
    pub text: String,
    /// A guidance's objects, written.
    pub about: Vec<String>,
    pub programs: Standing,
    pub ask: Standing,
    /// A column that is not in the table now: its description is never
    /// sent.
    pub gone: bool,
}

/// The Structure view's descriptions of one table.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NotesView {
    /// Why nothing can be described now: the file did not read.
    pub unreadable: Option<String>,
    /// Whether the view offers to describe at all (a table of a connection
    /// with SQL, its structure read).
    pub offered: bool,
    pub table: Option<NoteLine>,
    pub columns: Vec<NoteLine>,
    pub guidance: Vec<NoteLine>,
}
