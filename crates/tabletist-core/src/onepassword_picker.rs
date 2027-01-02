//! Browsing 1Password for a place to read a password from: the account,
//! then a vault, an item and one of its concealed fields. Each list is
//! asked for only once the person chose the row before it, and each
//! question after the first names the account chosen.
//!
//! An item's JSON holds its secrets. What is read of any answer is the
//! ids and the names below (`RawField` has no value to keep), every id
//! is checked before it is used, and an answer about another vault or
//! item than the one asked for is refused whole. Choosing a field gives
//! its place, a reference made of ids, and nothing else.
//!
//! A new connection starts from a Database item the same way ([`item`]).

use std::collections::{HashMap, HashSet};

use serde::Deserialize;

use crate::backend::RequestId;
use crate::connections::onepassword::{Account, OnePassword, Reference};
use crate::onepassword_cli::{Cli, Failure};

pub mod item;

use item::{Draft, Refusal};

/// The length of the ids 1Password gives vaults and items.
const ID_LENGTH: usize = 26;

/// The type of a field whose value 1Password hides, in an item's JSON.
const CONCEALED: &str = "CONCEALED";

/// A vault's or an item's id: 26 letters and digits, so that none can be
/// read as an option of `op` or as more than one part of a reference.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Id(String);

impl Id {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl TryFrom<String> for Id {
    type Error = Failure;

    fn try_from(text: String) -> Result<Self, Failure> {
        let valid =
            text.len() == ID_LENGTH && text.bytes().all(|byte| byte.is_ascii_alphanumeric());
        if valid {
            Ok(Self(text))
        } else {
            Err(Failure::Unreadable)
        }
    }
}

#[derive(Deserialize)]
struct RawAccount {
    account_uuid: String,
    /// Whose sign-in it is, to tell two people of one account apart.
    #[serde(default)]
    user_uuid: String,
    #[serde(default)]
    url: String,
    #[serde(default)]
    email: String,
}

#[derive(Deserialize)]
struct RawVault {
    id: String,
    #[serde(default)]
    name: String,
}

/// The vault an item says it is in.
#[derive(Deserialize)]
struct RawIn {
    id: String,
}

#[derive(Deserialize)]
struct RawItem {
    id: String,
    #[serde(default)]
    title: String,
    #[serde(default)]
    category: String,
    vault: RawIn,
}

/// An item in full, less its values.
#[derive(Deserialize)]
struct RawDetails {
    id: String,
    vault: RawIn,
    #[serde(default)]
    fields: Vec<RawField>,
}

/// A field's place and names. Its value is not named here, so it goes
/// with the text it was read from.
#[derive(Deserialize)]
struct RawField {
    #[serde(default)]
    id: String,
    #[serde(rename = "type", default)]
    kind: String,
    #[serde(default)]
    label: String,
    section: Option<RawSection>,
}

#[derive(Deserialize)]
struct RawSection {
    #[serde(default)]
    id: String,
    #[serde(default)]
    label: String,
}

/// A row to choose: what it stands for, and how it is shown.
#[derive(Clone, PartialEq, Eq)]
pub struct Entry<T> {
    pub id: T,
    pub name: String,
    /// What tells it from one of the same name: an account's email, a
    /// field's section.
    pub detail: String,
    /// It cannot be chosen: several people are signed in to this account,
    /// and its UUID does not say which of them is asked.
    pub shared: bool,
}

impl<T> Entry<T> {
    /// `name` on one line, its hidden characters written out: a vault can
    /// be shared by others, who chose the names in it. One without a name
    /// shows `id`.
    fn new(id: T, name: &str, detail: &str, shown_id: &str) -> Self {
        let line = |text: &str| crate::format::one_line(text.trim()).into_owned();
        let name = line(name);
        Self {
            id,
            name: if name.is_empty() {
                shown_id.to_owned()
            } else {
                name
            },
            detail: line(detail),
            shared: false,
        }
    }
}

/// What `op` is asked for. Each names what was chosen before it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Ask {
    Accounts,
    Vaults {
        account: Account,
    },
    Items {
        account: Account,
        vault: Id,
    },
    Fields {
        account: Account,
        vault: Id,
        item: Id,
    },
    /// The vault's Database items.
    Databases {
        account: Account,
        vault: Id,
    },
    /// One of them, as the start of a connection.
    Database {
        account: Account,
        vault: Id,
        item: Id,
    },
}

/// Which of the lists it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    Account,
    Vault,
    Item,
    Field,
}

/// The rows an [`Ask`] came back with.
#[derive(Clone, PartialEq, Eq)]
pub enum Found {
    Accounts(Vec<Entry<Account>>),
    Vaults(Vec<Entry<Id>>),
    Items(Vec<Entry<Id>>),
    Fields {
        fields: Vec<Entry<Reference>>,
        /// Whether a concealed field is not listed, as no reference made
        /// of ids names it and it alone.
        left_out: bool,
    },
    /// What a connection starts from, and the row of its password: none
    /// where the item has no password.
    Draft {
        draft: Draft,
        password: Vec<Entry<Reference>>,
    },
    /// An item no connection starts from.
    Refused(Refusal),
}

/// Only how many: the names are the person's own.
impl std::fmt::Debug for Found {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Found({:?}, {} rows)", self.step(), self.len())
    }
}

impl Found {
    fn step(&self) -> Step {
        match self {
            Self::Accounts(_) => Step::Account,
            Self::Vaults(_) => Step::Vault,
            Self::Items(_) => Step::Item,
            Self::Fields { .. } | Self::Draft { .. } | Self::Refused(_) => Step::Field,
        }
    }

    /// Whether it answers [`Ask::Database`].
    fn drafts(&self) -> bool {
        matches!(self, Self::Draft { .. } | Self::Refused(_))
    }

    fn len(&self) -> usize {
        match self {
            Self::Accounts(rows) => rows.len(),
            Self::Vaults(rows) | Self::Items(rows) => rows.len(),
            Self::Fields { fields, .. } => fields.len(),
            Self::Draft { password, .. } => password.len(),
            Self::Refused(_) => 0,
        }
    }

    /// Every row, in order.
    fn shown(&self) -> Vec<Row<'_>> {
        fn each<T>(rows: &[Entry<T>]) -> Vec<Row<'_>> {
            rows.iter()
                .enumerate()
                .map(|(index, row)| Row {
                    index,
                    name: &row.name,
                    detail: &row.detail,
                    shared: row.shared,
                })
                .collect()
        }
        match self {
            Self::Accounts(rows) => each(rows),
            Self::Vaults(rows) | Self::Items(rows) => each(rows),
            Self::Fields { fields, .. } => each(fields),
            Self::Draft { password, .. } => each(password),
            Self::Refused(_) => Vec::new(),
        }
    }
}

impl Ask {
    pub fn step(&self) -> Step {
        match self {
            Self::Accounts => Step::Account,
            Self::Vaults { .. } => Step::Vault,
            Self::Items { .. } | Self::Databases { .. } => Step::Item,
            Self::Fields { .. } | Self::Database { .. } => Step::Field,
        }
    }

    /// Asks `op`, once. Dropping it stops the program.
    pub async fn answer(&self, cli: &Cli) -> Result<Found, Failure> {
        match self {
            Self::Accounts => {
                let read = cli.json(None, &["account", "list"]).await?;
                accounts(read)
            }
            Self::Vaults { account } => {
                let read = cli.json(Some(account), &["vault", "list"]).await?;
                vaults(read)
            }
            Self::Items { account, vault } => {
                let words = ["item", "list", "--vault", vault.as_str()];
                items(cli.json(Some(account), &words).await?, vault)
            }
            Self::Fields {
                account,
                vault,
                item,
            } => {
                let words = ["item", "get", item.as_str(), "--vault", vault.as_str()];
                fields(&cli.json(Some(account), &words).await?, vault, item)
            }
            Self::Databases { account, vault } => {
                let words = [
                    "item",
                    "list",
                    "--categories",
                    "Database",
                    "--vault",
                    vault.as_str(),
                ];
                databases(cli.json(Some(account), &words).await?, vault)
            }
            Self::Database {
                account,
                vault,
                item,
            } => {
                let words = ["item", "get", item.as_str(), "--vault", vault.as_str()];
                let read = cli.json(Some(account), &words).await?;
                item::draft(&read, account, vault, item)
            }
        }
    }
}

/// A row for each person signed in. A connection keeps the account's UUID
/// alone, and `op` told only that could answer as any of several people of
/// one account: those rows are shown and cannot be chosen
/// ([`Entry::shared`]).
fn accounts(read: Vec<RawAccount>) -> Result<Found, Failure> {
    let mut rows: Vec<Entry<Account>> = Vec::new();
    // The rows of each account, and the people seen: both by what 1Password
    // compares without regard to case.
    let mut of: HashMap<String, Vec<usize>> = HashMap::new();
    let mut seen: HashSet<(String, String)> = HashSet::new();
    for raw in read {
        let id = Account::try_from(raw.account_uuid).map_err(|_| Failure::Unreadable)?;
        let account = id.as_str().to_lowercase();
        // The same person twice is one row. One who is not named is not
        // known to be the same.
        let person = raw.user_uuid.to_lowercase();
        if !person.is_empty() && !seen.insert((account.clone(), person)) {
            continue;
        }
        of.entry(account).or_default().push(rows.len());
        let shown = id.as_str().to_owned();
        rows.push(Entry::new(id, &raw.url, &raw.email, &shown));
    }
    for shared in of.into_values().filter(|rows| rows.len() > 1) {
        for at in shared {
            rows[at].shared = true;
        }
    }
    Ok(Found::Accounts(by_name(rows)))
}

/// `rows`, by name, unless two have ids that a reference does not tell
/// apart: 1Password compares them without regard to case.
fn told_apart(rows: Vec<Entry<Id>>) -> Result<Vec<Entry<Id>>, Failure> {
    let mut seen = HashSet::with_capacity(rows.len());
    if rows
        .iter()
        .all(|row| seen.insert(row.id.as_str().to_lowercase()))
    {
        Ok(by_name(rows))
    } else {
        Err(Failure::Unreadable)
    }
}

fn vaults(read: Vec<RawVault>) -> Result<Found, Failure> {
    let rows = read
        .into_iter()
        .map(|raw| {
            let id = Id::try_from(raw.id)?;
            let shown = id.as_str().to_owned();
            Ok(Entry::new(id, &raw.name, "", &shown))
        })
        .collect::<Result<_, Failure>>()?;
    Ok(Found::Vaults(told_apart(rows)?))
}

fn items(read: Vec<RawItem>, vault: &Id) -> Result<Found, Failure> {
    let rows = read
        .into_iter()
        .map(|raw| {
            if raw.vault.id != vault.as_str() {
                return Err(Failure::Unreadable);
            }
            let id = Id::try_from(raw.id)?;
            let shown = id.as_str().to_owned();
            Ok(Entry::new(id, &raw.title, "", &shown))
        })
        .collect::<Result<Vec<_>, Failure>>()?;
    let mut rows = told_apart(rows)?;
    tell_apart(&mut rows);
    Ok(Found::Items(rows))
}

/// The items of a list that was asked for Database items alone.
fn databases(read: Vec<RawItem>, vault: &Id) -> Result<Found, Failure> {
    if read.iter().any(|raw| raw.category != item::DATABASE) {
        return Err(Failure::Unreadable);
    }
    items(read, vault)
}

/// Shows its id beside each row whose name another has too.
fn tell_apart(rows: &mut [Entry<Id>]) {
    let mut named: HashMap<String, usize> = HashMap::new();
    for row in rows.iter() {
        *named.entry(row.name.to_lowercase()).or_default() += 1;
    }
    for row in rows {
        if named.get(&row.name.to_lowercase()).is_some_and(|n| *n > 1) {
            row.detail = row.id.as_str().to_owned();
        }
    }
}

/// What of a reference names a field within its item: the section, where
/// there is one, and the field, in lower case.
type Path = (Option<String>, String);

impl RawField {
    /// Every path that 1Password would take for this field: its section
    /// and it, each by its id or by its label.
    fn paths(&self) -> Vec<Path> {
        let words = |id: &str, label: &str| {
            let (id, label) = (id.to_lowercase(), label.to_lowercase());
            if id == label {
                vec![id]
            } else {
                vec![id, label]
            }
        };
        let sections = match &self.section {
            None => vec![None],
            Some(section) => words(&section.id, &section.label)
                .into_iter()
                .map(Some)
                .collect(),
        };
        let fields = words(&self.id, &self.label);
        sections
            .iter()
            .flat_map(|section| fields.iter().map(|field| (section.clone(), field.clone())))
            .collect()
    }
}

/// The concealed fields of `read` that a reference names.
fn fields(read: &RawDetails, vault: &Id, item: &Id) -> Result<Found, Failure> {
    if read.id != item.as_str() || read.vault.id != vault.as_str() {
        return Err(Failure::Unreadable);
    }
    let (fields, left_out) = references(read.fields.iter(), vault, item);
    Ok(Found::Fields { fields, left_out })
}

/// The concealed ones of an item's `fields`, in the item's own order, each
/// by a reference of ids that names it and no other field of the item, of
/// whatever type; and whether one was left out, as none does.
fn references<'a>(
    fields: impl Iterator<Item = &'a RawField> + Clone,
    vault: &Id,
    item: &Id,
) -> (Vec<Entry<Reference>>, bool) {
    // How many fields each path would be taken for.
    let mut named: HashMap<Path, usize> = HashMap::new();
    for path in fields.clone().flat_map(RawField::paths) {
        *named.entry(path).or_default() += 1;
    }
    let mut left_out = false;
    let mut rows: Vec<Entry<Reference>> = Vec::new();
    for field in fields.filter(|field| field.kind == CONCEALED) {
        let section = field.section.as_ref();
        let section_id = section.map(|section| section.id.as_str());
        let path = (section_id.map(str::to_lowercase), field.id.to_lowercase());
        let reference = Reference::of(vault.as_str(), item.as_str(), section_id, &field.id);
        match reference {
            Ok(reference) if named.get(&path) == Some(&1) => {
                let section = section.map_or("", |section| section.label.as_str());
                rows.push(Entry::new(reference, &field.label, section, &field.id));
            }
            _ => left_out = true,
        }
    }
    (rows, left_out)
}

fn by_name<T>(mut rows: Vec<Entry<T>>) -> Vec<Entry<T>> {
    rows.sort_by_cached_key(|row| (row.name.to_lowercase(), row.detail.to_lowercase()));
    rows
}

/// What the picker is asked by its view. A row is named with the list it
/// is of, so that one pressed as the list went chooses nothing of the
/// next.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Browse {
    /// Opens it, over the connection dialog, and asks for the accounts.
    Open,
    /// The same over a new connection's, to start it from an item.
    OpenDatabases,
    /// Puts the highlight on a row, by its place in the list unsearched.
    Light { step: Step, index: usize },
    /// Opens an account, a vault or an item, or takes a field.
    Choose { step: Step, index: usize },
    /// Goes back to the list before, giving up what is asked.
    Back,
    /// Asks again after a failure.
    Retry,
    /// Closes it and gives up what is asked: the form is as it was.
    Close,
}

/// How a list stands.
#[derive(Debug, PartialEq, Eq)]
pub enum State {
    Loading(RequestId),
    Found(Found),
    Failed(Failure),
}

/// One list, and those before it stay under it to go back to.
#[derive(Debug)]
struct Level {
    ask: Ask,
    state: State,
    search: String,
    /// The row the person put the highlight on.
    lit: Option<usize>,
    /// The name of the row chosen in it, once one was.
    chosen: String,
}

impl Level {
    fn new(ask: Ask, request: RequestId) -> Self {
        Self {
            ask,
            state: State::Loading(request),
            search: String::new(),
            lit: None,
            chosen: String::new(),
        }
    }
}

/// What came of choosing a row.
#[derive(Debug, PartialEq, Eq)]
pub enum Chosen {
    /// The next list is to be asked for.
    Ask(Ask),
    /// The person took a field: its place, for the form.
    Place(OnePassword),
    /// The person took an item to start a connection from.
    Draft(Box<Draft>),
}

/// What the picker is open for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Purpose {
    /// The place of a connection's password.
    Password,
    /// A new connection, from a Database item.
    Draft,
}

/// The picker while it is open. It knows nothing of the form it is over.
#[derive(Debug)]
pub struct Picker {
    purpose: Purpose,
    /// Never empty: the last is the list that shows.
    levels: Vec<Level>,
    /// The search takes the keyboard on the next frame: a list opened.
    pub focus_search: bool,
}

/// A row as it is drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Row<'a> {
    /// Its place in the list unsearched.
    pub index: usize,
    pub name: &'a str,
    pub detail: &'a str,
    /// Shown and not to be chosen ([`Entry::shared`]).
    pub shared: bool,
}

impl Picker {
    /// The picker at its first list, whose [`Ask`] is `Accounts`.
    pub fn new(purpose: Purpose, request: RequestId) -> Self {
        Self {
            purpose,
            levels: vec![Level::new(Ask::Accounts, request)],
            focus_search: true,
        }
    }

    fn level(&self) -> &Level {
        self.levels.last().expect("a picker has a list")
    }

    fn level_mut(&mut self) -> &mut Level {
        self.levels.last_mut().expect("a picker has a list")
    }

    pub fn purpose(&self) -> Purpose {
        self.purpose
    }

    pub fn step(&self) -> Step {
        self.level().ask.step()
    }

    pub fn state(&self) -> &State {
        &self.level().state
    }

    /// The text its search holds, for the field that edits it.
    pub fn search_mut(&mut self) -> &mut String {
        &mut self.level_mut().search
    }

    /// The request it waits for: any other answer is late.
    pub fn waits_for(&self) -> Option<RequestId> {
        match self.level().state {
            State::Loading(request) => Some(request),
            State::Found(_) | State::Failed(_) => None,
        }
    }

    /// The names chosen so far: an account's, a vault's, an item's.
    pub fn path(&self) -> impl Iterator<Item = &str> {
        let before = self.levels.len() - 1;
        self.levels[..before]
            .iter()
            .map(|level| level.chosen.as_str())
    }

    /// Carry the same names shown in the picker back to the open form.
    pub fn field_label(&self, reference: &Reference) -> Option<String> {
        let State::Found(Found::Fields { fields, .. }) = self.state() else {
            return None;
        };
        let field = fields.iter().find(|field| &field.id == reference)?;
        let mut parts = self.path().collect::<Vec<_>>();
        if !field.detail.is_empty() {
            parts.push(&field.detail);
        }
        parts.push(&field.name);
        Some(parts.join(" › "))
    }

    /// Whether the list came with no rows, whatever is searched for.
    pub fn is_empty(&self) -> bool {
        matches!(self.state(), State::Found(found) if found.len() == 0)
    }

    pub fn can_go_back(&self) -> bool {
        self.levels.len() > 1
    }

    /// The rows every word of the search is in, in any case.
    pub fn rows(&self) -> Vec<Row<'_>> {
        let level = self.level();
        let State::Found(found) = &level.state else {
            return Vec::new();
        };
        let search = level.search.to_lowercase();
        let words: Vec<&str> = search.split_whitespace().collect();
        found
            .shown()
            .into_iter()
            .filter(|row| {
                let text = format!("{} {}", row.name, row.detail).to_lowercase();
                words.iter().all(|word| text.contains(word))
            })
            .collect()
    }

    /// Where in `rows` the highlight is: the row it was put on, or the
    /// first where the search took that one away.
    pub fn lit_in(&self, rows: &[Row<'_>]) -> usize {
        let lit = self.level().lit;
        rows.iter()
            .position(|row| Some(row.index) == lit)
            .unwrap_or(0)
    }

    pub fn light(&mut self, step: Step, index: usize) {
        if step == self.step() {
            self.level_mut().lit = Some(index);
        }
    }

    /// Takes the answer to `request`, unless it is late.
    pub fn take(&mut self, request: RequestId, result: Result<Found, Failure>) {
        if self.waits_for() != Some(request) {
            return;
        }
        let step = self.step();
        let drafts = matches!(self.level().ask, Ask::Database { .. });
        self.level_mut().state = match result {
            Ok(found) if found.step() == step && found.drafts() == drafts => State::Found(found),
            Ok(_) => State::Failed(Failure::Unreadable),
            Err(failure) => State::Failed(failure),
        };
    }

    /// Chooses the row `index` of the list of `step`: the next list, asked
    /// for as `request`, or a field's place.
    pub fn choose(&mut self, step: Step, index: usize, request: RequestId) -> Option<Chosen> {
        if step != self.step() {
            return None;
        }
        let level = self.level();
        let State::Found(found) = &level.state else {
            return None;
        };
        let (ask, name) = match (found, &level.ask) {
            (Found::Accounts(rows), Ask::Accounts) => {
                let row = rows.get(index).filter(|row| !row.shared)?;
                let account = row.id.clone();
                (Ask::Vaults { account }, row.name.clone())
            }
            (Found::Vaults(rows), Ask::Vaults { account }) => {
                let row = rows.get(index)?;
                let (account, vault) = (account.clone(), row.id.clone());
                let ask = match self.purpose {
                    Purpose::Password => Ask::Items { account, vault },
                    Purpose::Draft => Ask::Databases { account, vault },
                };
                (ask, row.name.clone())
            }
            (Found::Items(rows), Ask::Databases { account, vault }) => {
                let row = rows.get(index)?;
                let ask = Ask::Database {
                    account: account.clone(),
                    vault: vault.clone(),
                    item: row.id.clone(),
                };
                (ask, row.name.clone())
            }
            (Found::Draft { draft, password }, Ask::Database { .. }) => {
                let place = password.get(index).map(|row| row.id.clone());
                // An item without a password is taken as it is.
                if place.is_none() && !(password.is_empty() && index == 0) {
                    return None;
                }
                return Some(Chosen::Draft(Box::new(Draft {
                    password: place,
                    ..draft.clone()
                })));
            }
            (Found::Items(rows), Ask::Items { account, vault }) => {
                let row = rows.get(index)?;
                let ask = Ask::Fields {
                    account: account.clone(),
                    vault: vault.clone(),
                    item: row.id.clone(),
                };
                (ask, row.name.clone())
            }
            (Found::Fields { fields, .. }, Ask::Fields { account, .. }) => {
                return Some(Chosen::Place(OnePassword {
                    account: account.clone(),
                    reference: fields.get(index)?.id.clone(),
                }));
            }
            _ => return None,
        };
        let level = self.level_mut();
        level.lit = Some(index);
        level.chosen = name;
        self.levels.push(Level::new(ask.clone(), request));
        self.focus_search = true;
        Some(Chosen::Ask(ask))
    }

    /// Goes back to the list before, as it was left.
    pub fn back(&mut self) {
        if self.can_go_back() {
            self.levels.pop();
            self.focus_search = true;
        }
    }

    /// Asks again for the list that failed, as `request`.
    pub fn retry(&mut self, request: RequestId) -> Option<Ask> {
        let level = self.level_mut();
        let State::Failed(_) = level.state else {
            return None;
        };
        level.state = State::Loading(request);
        let ask = level.ask.clone();
        self.focus_search = true;
        Some(ask)
    }
}

/// The Bookshop's 1Password, for tests: made-up ids, and no secret.
#[cfg(any(test, feature = "testing"))]
pub mod fixture {
    use super::*;

    pub const ACCOUNT: &str = "BOOKSHOPBOOKSHOPBOOKSHOP22";
    pub const VAULT: &str = "vaultbookshopvaultbookshop";
    pub const ITEM: &str = "itembookshopitembookshop22";

    pub fn id(text: &str) -> Id {
        Id::try_from(text.to_owned()).expect("a fixture's id is 26 letters and digits")
    }

    fn account() -> Account {
        Account::try_from(ACCOUNT.to_owned()).expect("the fixture's account is a UUID")
    }

    /// Two, of which the Bookshop's is the first.
    pub fn accounts() -> Found {
        let raw = |uuid: &str, url: &str, email: &str| RawAccount {
            account_uuid: uuid.into(),
            user_uuid: format!("user of {uuid}"),
            url: url.into(),
            email: email.into(),
        };
        super::accounts(vec![
            raw("LIBRARYLIBRARYLIBRARYLIB33", "library.example.com", ""),
            raw(ACCOUNT, "bookshop.example.com", "ada@example.com"),
        ])
        .expect("the fixture's list is one op writes")
    }

    /// The Bookshop's twice, of two people, and the library's.
    pub fn shared_accounts() -> Found {
        let raw = |uuid: &str, user: &str, email: &str| RawAccount {
            account_uuid: uuid.into(),
            user_uuid: user.into(),
            url: "bookshop.example.com".into(),
            email: email.into(),
        };
        super::accounts(vec![
            raw(ACCOUNT, "ada", "ada@example.com"),
            raw(ACCOUNT, "bob", "bob@example.com"),
            raw("LIBRARYLIBRARYLIBRARYLIB33", "ada", "library@example.com"),
        ])
        .expect("the fixture's list is one op writes")
    }

    /// Bookshop, then Reading room.
    pub fn vaults() -> Found {
        let raw = |id: &str, name: &str| RawVault {
            id: id.into(),
            name: name.into(),
        };
        super::vaults(vec![
            raw("readingroomreadingroom2222", "Reading room"),
            raw(VAULT, "Bookshop"),
        ])
        .expect("the fixture's list is one op writes")
    }

    /// `count` items named "Shelf {n}", and Orders database, first.
    pub fn items(count: usize) -> Found {
        let raw = |id: String, title: String| RawItem {
            id,
            title,
            category: item::DATABASE.into(),
            vault: RawIn { id: VAULT.into() },
        };
        let mut all: Vec<RawItem> = (0..count)
            .map(|at| raw(format!("shelf{at:021}"), format!("Shelf {at:03}")))
            .collect();
        all.push(raw(ITEM.into(), "Orders database".into()));
        super::items(all, &id(VAULT)).expect("the fixture's items are of its vault")
    }

    /// The item's password, and the reader's in a section.
    pub fn fields() -> Found {
        let raw = |id: &str, label: &str, section: Option<(&str, &str)>| RawField {
            id: id.into(),
            kind: CONCEALED.into(),
            label: label.into(),
            section: section.map(|(id, label)| RawSection {
                id: id.into(),
                label: label.into(),
            }),
        };
        let read = RawDetails {
            id: ITEM.into(),
            vault: RawIn { id: VAULT.into() },
            fields: vec![
                raw("password", "password", None),
                raw("reader1", "password", Some(("Section_reader", "Reader"))),
            ],
        };
        super::fields(&read, &id(VAULT), &id(ITEM)).expect("the fixture's fields are its item's")
    }

    /// The fields of the Bookshop's Database item, as `op` writes them.
    pub const DATABASE_FIELDS: &str = r#"
        {"id":"notesPlain","type":"STRING","purpose":"NOTES","label":"notesPlain"},
        {"id":"database_type","type":"MENU","label":"type","value":"postgresql"},
        {"id":"hostname","type":"STRING","label":"server","value":"db.example.com"},
        {"id":"port","type":"STRING","label":"port","value":"5433"},
        {"id":"database","type":"STRING","label":"database","value":"bookshop"},
        {"id":"username","type":"STRING","label":"username","value":"reader"},
        {"id":"password","type":"CONCEALED","label":"password","value":"s3cret"},
        {"id":"options","type":"STRING","label":"connection options"}"#;

    /// The Bookshop's Database item with `fields`, as `op` writes it.
    pub fn database(fields: &str) -> String {
        format!(
            r#"{{"id":"{ITEM}","title":"Orders database","version":3,"category":"DATABASE",
            "vault":{{"id":"{VAULT}"}},"fields":[{fields}]}}"#
        )
    }

    /// What `fields` of a Database item come to.
    pub fn drafted(fields: &str) -> Found {
        let read = serde_json::from_str(&database(fields)).expect("the fields given are JSON");
        item::draft(&read, &account(), &id(VAULT), &id(ITEM))
            .expect("the item is the one asked for")
    }

    /// The place of the second of [`fields`].
    pub fn reader() -> OnePassword {
        OnePassword {
            account: account(),
            reference: Reference::try_from(format!("op://{VAULT}/{ITEM}/Section_reader/reader1"))
                .expect("the fixture's ids make a reference"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::fixture::{ACCOUNT, ITEM, VAULT, id};
    use super::*;

    const FIRST: RequestId = RequestId(1);

    fn names(picker: &Picker) -> Vec<&str> {
        picker.rows().iter().map(|row| row.name).collect()
    }

    /// The picker with the field list open, asked for as request 4.
    fn at_fields() -> Picker {
        let mut picker = Picker::new(Purpose::Password, FIRST);
        picker.take(FIRST, Ok(fixture::accounts()));
        picker.choose(Step::Account, 0, RequestId(2)).unwrap();
        picker.take(RequestId(2), Ok(fixture::vaults()));
        picker.choose(Step::Vault, 0, RequestId(3)).unwrap();
        picker.take(RequestId(3), Ok(fixture::items(3)));
        picker.choose(Step::Item, 0, RequestId(4)).unwrap();
        picker
    }

    #[test]
    fn each_choice_asks_for_the_next_list_within_it() {
        let account = Account::try_from(ACCOUNT.to_owned()).unwrap();
        let mut picker = Picker::new(Purpose::Password, FIRST);
        assert_eq!(picker.waits_for(), Some(FIRST));
        assert_eq!(
            picker.choose(Step::Account, 0, RequestId(2)),
            None,
            "nothing is listed"
        );
        picker.take(FIRST, Ok(fixture::accounts()));
        assert_eq!(
            picker.waits_for(),
            None,
            "an account is chosen, never taken"
        );
        assert_eq!(
            names(&picker),
            ["bookshop.example.com", "library.example.com"]
        );
        assert_eq!(picker.choose(Step::Account, 9, RequestId(2)), None);
        assert_eq!(
            picker.choose(Step::Account, 0, RequestId(2)),
            Some(Chosen::Ask(Ask::Vaults {
                account: account.clone()
            }))
        );
        // The same press again is of a list that went.
        assert_eq!(picker.choose(Step::Account, 0, RequestId(9)), None);
        picker.take(RequestId(2), Ok(fixture::vaults()));
        assert_eq!(picker.choose(Step::Account, 0, RequestId(9)), None);
        assert_eq!(
            picker.choose(Step::Vault, 0, RequestId(3)),
            Some(Chosen::Ask(Ask::Items {
                account: account.clone(),
                vault: id(VAULT)
            }))
        );
        picker.take(RequestId(3), Ok(fixture::items(0)));
        assert_eq!(
            picker.choose(Step::Item, 0, RequestId(4)),
            Some(Chosen::Ask(Ask::Fields {
                account,
                vault: id(VAULT),
                item: id(ITEM)
            }))
        );
        picker.take(RequestId(4), Ok(fixture::fields()));
        let path: Vec<&str> = picker.path().collect();
        assert_eq!(
            path,
            ["bookshop.example.com", "Bookshop", "Orders database"]
        );
        assert_eq!(
            picker.choose(Step::Field, 1, RequestId(5)),
            Some(Chosen::Place(fixture::reader()))
        );
    }

    /// The same way through the lists, to a draft: with its password's
    /// place, without one, and not from an item that is refused.
    #[test]
    fn a_draft_is_taken_from_a_database_item_alone() {
        let to = |found: Found| {
            let mut picker = Picker::new(Purpose::Draft, FIRST);
            picker.take(FIRST, Ok(fixture::accounts()));
            picker.choose(Step::Account, 0, RequestId(2)).unwrap();
            picker.take(RequestId(2), Ok(fixture::vaults()));
            let asked = picker.choose(Step::Vault, 0, RequestId(3));
            assert!(matches!(asked, Some(Chosen::Ask(Ask::Databases { .. }))));
            picker.take(RequestId(3), Ok(fixture::items(0)));
            let asked = picker.choose(Step::Item, 0, RequestId(4));
            assert!(matches!(asked, Some(Chosen::Ask(Ask::Database { .. }))));
            picker.take(RequestId(4), Ok(found));
            assert_eq!(picker.choose(Step::Field, 1, RequestId(5)), None);
            picker.choose(Step::Field, 0, RequestId(5))
        };
        let password = |chosen| match chosen {
            Some(Chosen::Draft(draft)) => Some(draft.password.is_some()),
            None => None,
            other => panic!("{other:?}"),
        };
        let whole = fixture::drafted(fixture::DATABASE_FIELDS);
        assert_eq!(password(to(whole)), Some(true));
        let bare = r#"{"id":"database_type","type":"MENU","value":"mysql"}"#;
        assert_eq!(password(to(fixture::drafted(bare))), Some(false));
        assert_eq!(password(to(fixture::drafted(""))), None);
        // An item's fields are no draft.
        assert_eq!(password(to(fixture::fields())), None);
    }

    #[test]
    fn a_late_answer_changes_nothing_and_back_gives_the_list_as_it_was() {
        let mut picker = at_fields();
        *picker.search_mut() = "pass".into();
        picker.take(RequestId(3), Ok(fixture::items(0)));
        picker.take(FIRST, Err(Failure::Refused));
        assert_eq!(picker.waits_for(), Some(RequestId(4)));
        picker.back();
        assert_eq!(picker.waits_for(), None);
        assert_eq!((picker.step(), picker.rows().len()), (Step::Item, 4));
        // What was given up answers after all.
        picker.take(RequestId(4), Ok(fixture::fields()));
        assert_eq!((picker.step(), picker.rows().len()), (Step::Item, 4));
        for _ in 0..5 {
            picker.back();
        }
        assert_eq!(picker.step(), Step::Account);
        assert_eq!(picker.rows().len(), 2);
    }

    #[test]
    fn a_failure_is_asked_again_and_an_answer_of_another_list_is_one() {
        let mut picker = at_fields();
        assert_eq!(picker.retry(RequestId(5)), None, "it still loads");
        picker.take(RequestId(4), Ok(fixture::vaults()));
        assert_eq!(picker.state(), &State::Failed(Failure::Unreadable));
        let again = picker.retry(RequestId(5)).unwrap();
        assert_eq!(again.step(), Step::Field);
        assert_eq!(picker.waits_for(), Some(RequestId(5)));
    }

    #[test]
    fn the_search_is_of_every_word_and_moves_the_highlight_only_off_a_row_it_hides() {
        let mut picker = at_fields();
        picker.back();
        let lit = |picker: &Picker| {
            let rows = picker.rows();
            rows.get(picker.lit_in(&rows))
                .map(|row| row.name.to_owned())
        };
        picker.light(Step::Item, 2);
        picker.light(Step::Vault, 0);
        assert_eq!(lit(&picker).as_deref(), Some("Shelf 001"));
        *picker.search_mut() = " 00  SHELF ".into();
        assert_eq!(names(&picker), ["Shelf 000", "Shelf 001", "Shelf 002"]);
        assert_eq!(lit(&picker).as_deref(), Some("Shelf 001"));
        *picker.search_mut() = "2".into();
        assert_eq!(lit(&picker).as_deref(), Some("Shelf 002"));
        *picker.search_mut() = "nothing".into();
        assert_eq!(lit(&picker), None);
    }

    /// Two people of one account are two rows, and neither is chosen: the
    /// account's UUID, which is all a connection keeps, is both of theirs.
    #[test]
    fn an_account_of_two_people_is_shown_and_not_chosen() {
        let mut picker = Picker::new(Purpose::Password, FIRST);
        picker.take(FIRST, Ok(fixture::shared_accounts()));
        let shown: Vec<_> = picker
            .rows()
            .iter()
            .map(|row| (row.detail.to_owned(), row.shared))
            .collect();
        assert_eq!(
            shown,
            [
                ("ada@example.com".to_owned(), true),
                ("bob@example.com".to_owned(), true),
                ("library@example.com".to_owned(), false)
            ]
        );
        for index in [0, 1] {
            assert_eq!(picker.choose(Step::Account, index, RequestId(2)), None);
        }
        assert!(picker.choose(Step::Account, 2, RequestId(2)).is_some());

        let raw = |uuid: &str, user: &str| RawAccount {
            account_uuid: uuid.into(),
            user_uuid: user.into(),
            url: String::new(),
            email: String::new(),
        };
        // The same person twice is one row; two who are not named are not
        // taken for one, nor are accounts that differ in case for two.
        for (user, other, uuid, shared) in [
            ("ada", "ada", ACCOUNT.to_owned(), vec![false]),
            ("", "", ACCOUNT.to_owned(), vec![true, true]),
            ("ada", "bob", ACCOUNT.to_lowercase(), vec![true, true]),
        ] {
            let read = vec![raw(ACCOUNT, user), raw(&uuid, other)];
            let Ok(Found::Accounts(rows)) = accounts(read) else {
                panic!("it is read");
            };
            let found: Vec<bool> = rows.iter().map(|row| row.shared).collect();
            assert_eq!(found, shared, "{user:?} and {other:?}");
        }
    }

    /// Ids that a reference does not tell apart are refused with the list.
    #[test]
    fn vaults_whose_ids_differ_in_case_alone_are_refused() {
        let raw = |id: String| RawVault {
            id,
            name: String::new(),
        };
        let read = vec![raw(VAULT.into()), raw(VAULT.to_uppercase())];
        assert_eq!(vaults(read), Err(Failure::Unreadable));
    }

    /// An item as long as its JSON may be is gone through once a field.
    #[test]
    fn a_great_many_fields_are_each_looked_up_not_compared() {
        let fields = (0..50_000).map(|at| RawField {
            id: format!("field{}", at / 2),
            kind: CONCEALED.into(),
            label: String::new(),
            section: None,
        });
        let read = RawDetails {
            id: ITEM.into(),
            vault: RawIn { id: VAULT.into() },
            fields: fields.collect(),
        };
        let found = super::fields(&read, &id(VAULT), &id(ITEM)).unwrap();
        assert_eq!(
            found,
            Found::Fields {
                fields: Vec::new(),
                left_out: true
            }
        );
    }

    #[test]
    fn an_id_is_no_option_and_no_path() {
        assert!(Id::try_from(VAULT.to_owned()).is_ok());
        for wrong in [
            "",
            "Bookshop",
            "--vault=bookshopbookshop22",
            "vaultbookshop/aultbookshop",
            "vaultbookshopvaultbooksho\n",
            "vaultbookshopvaultbookshop2",
        ] {
            assert!(Id::try_from(wrong.to_owned()).is_err(), "{wrong:?}");
        }
    }

    /// Through a stand-in for `op`, as the app asks it.
    #[cfg(unix)]
    mod asked {
        use super::*;
        use crate::onepassword_cli::fake::Fake;

        fn account() -> Account {
            Account::try_from(ACCOUNT.to_owned()).unwrap()
        }

        /// What `ask` comes to when `op` prints `json`, and the words it
        /// was given.
        async fn asks(ask: Ask, json: &str) -> (Result<Found, Failure>, String) {
            let fake = Fake::new("printf '%s ' \"$@\" > args; cat json");
            fake.write("json", json);
            let found = ask.answer(&fake.cli()).await;
            (found, fake.text("args"))
        }

        fn item() -> Ask {
            Ask::Fields {
                account: account(),
                vault: id(VAULT),
                item: id(ITEM),
            }
        }

        fn details(fields: &str) -> String {
            format!(
                r#"{{"id":"{ITEM}","title":"Orders database","vault":{{"id":"{VAULT}"}},
                "fields":[{fields}]}}"#
            )
        }

        /// Only the vault's Database items are asked for, and one of another
        /// category among them is not what was asked.
        #[tokio::test]
        async fn a_draft_asks_for_database_items_alone() {
            let ask = || Ask::Databases {
                account: account(),
                vault: id(VAULT),
            };
            let item = |id: &str, category: &str| {
                format!(
                    r#"{{"id":"{id}","title":"Orders database","category":"{category}",
                    "vault":{{"id":"{VAULT}"}}}}"#
                )
            };
            let first = item(ITEM, "DATABASE");
            let same_name = item("otherbookshopotherbookshop", "DATABASE");
            let (found, words) = asks(ask(), &format!("[{first},{same_name}]")).await;
            assert_eq!(
                words,
                format!(
                    "--cache=false --format=json --account {ACCOUNT} item list \
                     --categories Database --vault {VAULT} "
                )
            );
            let Ok(Found::Items(rows)) = found else {
                panic!("{found:?}");
            };
            let details: Vec<&str> = rows.iter().map(|row| row.detail.as_str()).collect();
            assert_eq!(
                details,
                [ITEM, "otherbookshopotherbookshop"],
                "two of one name show their ids"
            );
            let login = item("otherbookshopotherbookshop", "LOGIN");
            let (found, _) = asks(ask(), &format!("[{first},{login}]")).await;
            assert_eq!(found, Err(Failure::Unreadable));

            let ask = Ask::Database {
                account: account(),
                vault: id(VAULT),
                item: id(ITEM),
            };
            let json = fixture::database(fixture::DATABASE_FIELDS);
            let (found, words) = asks(ask, &json).await;
            assert!(!format!("{found:?}").contains("s3cret"));
            assert_eq!(found, Ok(fixture::drafted(fixture::DATABASE_FIELDS)));
            assert_eq!(
                words,
                format!(
                    "--cache=false --format=json --account {ACCOUNT} item get {ITEM} \
                     --vault {VAULT} "
                )
            );
        }

        #[tokio::test]
        async fn every_question_after_the_first_names_the_account_and_the_vault() {
            let flags = "--cache=false --format=json";
            let (found, words) = asks(
                Ask::Accounts,
                &format!(
                    r#"[{{"url":"bookshop.example.com","email":"ada@example.com",
                    "user_uuid":"USERUSERUSERUSERUSERUSER22","account_uuid":"{ACCOUNT}"}}]"#
                ),
            )
            .await;
            assert_eq!(words, format!("{flags} account list "));
            let Ok(Found::Accounts(rows)) = found else {
                panic!("{found:?}");
            };
            assert_eq!(rows[0].id, account());
            assert_eq!(rows[0].detail, "ada@example.com");
            assert!(!rows[0].shared);

            let (found, words) = asks(
                Ask::Vaults { account: account() },
                &format!(r#"[{{"id":"{VAULT}","name":"Book\nshop\u202e","items":3}}]"#),
            )
            .await;
            assert_eq!(words, format!("{flags} --account {ACCOUNT} vault list "));
            let Ok(Found::Vaults(rows)) = found else {
                panic!("{found:?}");
            };
            assert_eq!(rows[0].name, "Book shop<U+202E>");

            let (found, words) = asks(
                Ask::Items {
                    account: account(),
                    vault: id(VAULT),
                },
                &format!(
                    r#"[{{"id":"{ITEM}","title":"","category":"DATABASE",
                    "additional_information":"hunter2","vault":{{"id":"{VAULT}"}}}}]"#
                ),
            )
            .await;
            assert_eq!(
                words,
                format!("{flags} --account {ACCOUNT} item list --vault {VAULT} ")
            );
            let Ok(Found::Items(rows)) = found else {
                panic!("{found:?}");
            };
            assert_eq!(rows[0].name, ITEM, "an item without a title shows its id");
            assert!(rows[0].detail.is_empty());

            let (_, words) = asks(item(), &details("")).await;
            assert_eq!(
                words,
                format!("{flags} --account {ACCOUNT} item get {ITEM} --vault {VAULT} ")
            );
        }

        /// The concealed fields alone, by ids, and no value of any field.
        #[tokio::test]
        async fn an_item_gives_the_places_of_its_concealed_fields_and_no_value() {
            let (found, _) = asks(
                item(),
                &details(
                    r#"{"id":"username","type":"STRING","label":"username","value":"ada"},
                    {"id":"password","type":"CONCEALED","purpose":"PASSWORD",
                     "label":"password","value":"hunter2","reference":"op://Other/Item/hunter2"},
                    {"id":"r1","type":"CONCEALED","label":"password","value":"hunter3",
                     "section":{"id":"Section_reader","label":"Reader"}},
                    {"id":"add more","type":"CONCEALED","label":"","value":"hunter4",
                     "section":{"id":"add more"}},
                    {"id":"new","type":"SOMETHING NEW","label":"new","value":"hunter5"}"#,
                ),
            )
            .await;
            assert!(!format!("{found:?}").contains("hunter"));
            let Ok(Found::Fields { fields, left_out }) = found else {
                panic!("{found:?}");
            };
            assert!(!left_out);
            let shown: Vec<_> = fields
                .iter()
                .map(|row| (row.id.as_str(), row.name.as_str(), row.detail.as_str()))
                .collect();
            let start = format!("op://{VAULT}/{ITEM}");
            assert_eq!(
                shown,
                [
                    (format!("{start}/password").as_str(), "password", ""),
                    (
                        format!("{start}/Section_reader/r1").as_str(),
                        "password",
                        "Reader"
                    ),
                    (
                        format!("{start}/add more/add more").as_str(),
                        "add more",
                        ""
                    ),
                ]
            );
        }

        /// One no reference names alone is not offered, and that is said.
        #[tokio::test]
        async fn a_field_without_a_place_of_its_own_is_left_out() {
            for odd in [
                r#"{"id":"a/b","type":"CONCEALED","label":"odd"}"#,
                r#"{"id":"a?attribute=otp","type":"CONCEALED","label":"odd"}"#,
                // Two fields 1Password would not tell apart, of any type.
                r#"{"id":"Key","type":"CONCEALED","label":"odd"},
                   {"id":"kEY","type":"CONCEALED","label":"odd too"}"#,
                r#"{"id":"key","type":"CONCEALED","label":"odd"},
                   {"id":"KEY","type":"STRING","label":"not hidden"}"#,
                r#"{"id":"key","type":"CONCEALED","label":"odd"},
                   {"id":"x1","type":"STRING","label":"Key"}"#,
                r#"{"id":"a","type":"CONCEALED","label":"","section":{"id":"S"}},
                   {"id":"a","type":"CONCEALED","label":"","section":{"id":"s"}}"#,
                r#"{"id":"a","type":"CONCEALED","label":"","section":{"id":"b/c"}}"#,
                r#"{"type":"CONCEALED","label":"odd"}"#,
                r#"{"id":"a","type":"CONCEALED","label":"odd","section":{"label":"S"}}"#,
                r#"{"id":"a","type":"CONCEALED","label":"odd"},
                   {"id":"a","type":"CONCEALED","label":"odd too"}"#,
            ] {
                let json = details(&format!(
                    r#"{odd},{{"id":"password","type":"CONCEALED","label":"password"}}"#
                ));
                let (found, _) = asks(item(), &json).await;
                let Ok(Found::Fields { fields, left_out }) = found else {
                    panic!("{found:?}");
                };
                assert!(left_out, "{odd}");
                assert_eq!(fields.len(), 1, "{odd}");
                assert_eq!(fields[0].name, "password");
            }
        }

        /// An answer about something else, or with an id that is none, is
        /// refused whole and not quoted.
        #[tokio::test]
        async fn an_answer_that_is_not_of_what_was_asked_is_refused() {
            const OTHER: &str = "otherbookshopotherbookshop";
            let items = Ask::Items {
                account: account(),
                vault: id(VAULT),
            };
            let good = details(r#"{"id":"password","type":"CONCEALED","value":"hunter2"}"#);
            for (ask, json) in [
                (Ask::Accounts, r#"[{"account_uuid":"hunter2"}]"#.to_owned()),
                (Ask::Accounts, r#"[{"url":"hunter2"}]"#.to_owned()),
                (
                    Ask::Vaults { account: account() },
                    r#"[{"id":"--hunter2"}]"#.to_owned(),
                ),
                (
                    items.clone(),
                    format!(r#"[{{"id":"{ITEM}","title":"hunter2","vault":{{"id":"{OTHER}"}}}}]"#),
                ),
                (items, format!(r#"[{{"id":"{ITEM}","title":"hunter2"}}]"#)),
                (item(), good.replace(ITEM, OTHER)),
                (item(), good.replace(VAULT, OTHER)),
                (item(), "hunter2".to_owned()),
            ] {
                let (found, _) = asks(ask, &json).await;
                assert_eq!(found, Err(Failure::Unreadable), "{json}");
            }
        }
    }
}
